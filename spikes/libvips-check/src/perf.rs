//! `perf`: speed and memory on S13 (7360×4912, 36 MP, PQ BT.2020 JPEG XL).
//!
//! Load once, produce three outputs the way the core would:
//! - a thumbnail AVIF (long edge 1024, mitchell, PQ BT.2020 10 bit, YCbCr);
//! - a full-size JPEG XL (PQ BT.2020 16 bit, lossy Q 90);
//! - a gain map JPEG with our own base image (knee tone map at 0.75 into
//!   Display P3, 8 bit) and a 3-band gain map at half resolution.
//!
//! Each configuration (libvips concurrency × whether the decoded image is
//! kept in memory) runs in its own child process, so that the process's
//! peak memory belongs to that configuration only.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result};
use rs_vips::enums::{BandFormat, ForeignHeifCompression, Interpretation, Kernel};
use rs_vips::voption::{Setter, VOption};
use rs_vips::{Vips, VipsImage};

use crate::colour::{self, BT709, P3};
use crate::roundtrip;
use crate::tonemap::{Curve, Mapper};

// ------------------------------------------------------------ memory

#[cfg(windows)]
mod mem {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged_pool: usize,
        quota_paged_pool: usize,
        quota_peak_non_paged_pool: usize,
        quota_non_paged_pool: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(p: *mut std::ffi::c_void, c: *mut Counters, cb: u32) -> i32;
    }
    /// (peak working set, peak commit) in bytes.
    pub fn peak() -> (usize, usize) {
        let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
        unsafe {
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
        }
        (c.peak_working_set, c.peak_pagefile_usage)
    }
}

#[cfg(not(windows))]
mod mem {
    /// (peak resident set, peak virtual) in bytes, from /proc.
    pub fn peak() -> (usize, usize) {
        let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let get = |k: &str| {
            s.lines()
                .find(|l| l.starts_with(k))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                * 1024
        };
        (get("VmHWM:"), get("VmPeak:"))
    }
}

fn mb(b: usize) -> f64 {
    b as f64 / (1024.0 * 1024.0)
}

// ------------------------------------------------------------ driver

pub fn run(out: &Path, samples: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8);
    let mut configs: Vec<(usize, &str)> = Vec::new();
    for n in [1, 2, 4, 8, cpus] {
        configs.push((n, "lazy"));
    }
    for n in [1, 4, cpus] {
        configs.push((n, "memory"));
    }
    configs.dedup();
    let mut md = String::from(
        "## Speed and memory on S13 (7360×4912, 36 MP)\n\n\
         *lazy*: each output reads from the lazily decoded image; *memory*: the decoded scRGB image is \
         copied to memory once (`copy_memory`) and the outputs read from that. Rust threads (tone map, \
         gain map) use the same count as libvips. Peak working set and peak commit from the OS for the \
         whole child process; *libvips* is libvips' own allocation high-water mark.\n\n\
         | Concurrency | Mode | Load + decode | Thumbnail AVIF | Full JPEG XL | Gain map JPEG | Total | Peak working set | Peak commit | libvips high water |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    let mut sizes = String::new();
    for (n, mode) in configs {
        eprintln!("perf: concurrency {n}, {mode}");
        let o = Command::new(&exe)
            .args(["perf-child", "--concurrency", &n.to_string(), "--mode", mode])
            .output()
            .context("running the child")?;
        let text = String::from_utf8_lossy(&o.stdout);
        let Some(line) = text.lines().find(|l| l.starts_with("RESULT")) else {
            let _ = writeln!(md, "| {n} | {mode} | failed: {} |", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
            continue;
        };
        let kv: std::collections::HashMap<&str, &str> = line.split_whitespace().skip(1).filter_map(|p| p.split_once('=')).collect();
        let g = |k: &str| kv.get(k).copied().unwrap_or("?");
        let _ = writeln!(
            md,
            "| {n} | {mode} | {} s | {} s | {} s | {} s | {} s | {} MB | {} MB | {} MB |",
            g("load"),
            g("thumb"),
            g("jxl"),
            g("gainmap"),
            g("total"),
            g("peak_ws"),
            g("peak_commit"),
            g("vips_hw")
        );
        if sizes.is_empty() {
            sizes = format!(
                "\nOutput sizes: thumbnail AVIF {} KB, full JPEG XL {} KB, gain map JPEG {} KB.\n",
                g("thumb_kb"),
                g("jxl_kb"),
                g("gainmap_kb")
            );
        }
    }
    md.push_str(&sizes);
    let _ = writeln!(md, "\nMachine: {cpus} logical CPUs. Source file: {} MB.", std::fs::metadata(samples.join("lr/sample-large.jxl")).map(|m| m.len() / 1_000_000).unwrap_or(0));
    std::fs::write(out.join("perf.md"), &md)?;
    println!("{md}");
    Ok(())
}

// ------------------------------------------------------------ child

pub fn child(out: &Path, samples: &Path, concurrency: usize, mode: &str) -> Result<()> {
    Vips::concurrency_set(concurrency as i32);
    let dir = out.join("perf");
    std::fs::create_dir_all(&dir)?;
    let total = Instant::now();

    let t = Instant::now();
    let src = VipsImage::new_from_file(samples.join("lr/sample-large.jxl").to_str().unwrap())?;
    let mut lin = roundtrip::decode(&src)?.image;
    // The decoded image keeps the source's CICP and ICC (LV-13): start clean.
    lin = lin.copy()?;
    for f in ["icc-profile-data", "cicp-colour-primaries", "cicp-transfer-characteristics", "cicp-matrix-coefficients", "cicp-full-range-flag", "exif-data", "xmp-data"] {
        let _ = lin.remove(f);
    }
    if mode == "memory" {
        lin = lin.copy_memory()?;
    }
    let t_load = t.elapsed().as_secs_f64();

    // a) thumbnail AVIF
    let t = Instant::now();
    let s = 1024.0 / lin.get_width().max(lin.get_height()) as f64;
    let thumb = lin.resize_with_opts(s, VOption::new().set("kernel", Kernel::Mitchell as i32))?;
    let mut enc = thumb
        .scRGB2CICP_with_opts(VOption::new().set("colour_primaries", 9).set("transfer_characteristics", 16).set("depth", 16))?
        .copy()?;
    enc.set_int("cicp-matrix-coefficients", 9)?;
    let p_thumb = dir.join(format!("thumb-{concurrency}-{mode}.avif"));
    enc.heifsave_with_opts(
        p_thumb.to_str().unwrap(),
        VOption::new()
            .set("compression", ForeignHeifCompression::Av1 as i32)
            .set("encoder", rs_vips::enums::ForeignHeifEncoder::Aom as i32)
            .set("bitdepth", 10)
            .set("Q", 60),
    )?;
    let t_thumb = t.elapsed().as_secs_f64();

    // b) full-size JPEG XL
    let t = Instant::now();
    let enc = lin.scRGB2CICP_with_opts(VOption::new().set("colour_primaries", 9).set("transfer_characteristics", 16).set("depth", 16))?;
    let p_jxl = dir.join(format!("full-{concurrency}-{mode}.jxl"));
    enc.jxlsave_with_opts(p_jxl.to_str().unwrap(), VOption::new().set("Q", 90))?;
    let t_jxl = t.elapsed().as_secs_f64();

    // c) gain map JPEG, our own base and gain map
    let t = Instant::now();
    let p_gm = dir.join(format!("gainmap-{concurrency}-{mode}.jpg"));
    gain_map_jpeg(&lin, &p_gm, concurrency, samples)?;
    let t_gm = t.elapsed().as_secs_f64();

    let (ws, commit) = mem::peak();
    let hw = unsafe { rs_vips::bindings::vips_tracked_get_mem_highwater() };
    let kb = |p: &Path| std::fs::metadata(p).map(|m| m.len() / 1024).unwrap_or(0);
    println!(
        "RESULT load={t_load:.2} thumb={t_thumb:.2} jxl={t_jxl:.2} gainmap={t_gm:.2} total={:.2} peak_ws={:.0} peak_commit={:.0} vips_hw={:.0} thumb_kb={} jxl_kb={} gainmap_kb={}",
        total.elapsed().as_secs_f64(),
        mb(ws),
        mb(commit),
        mb(hw as usize),
        kb(&p_thumb),
        kb(&p_jxl),
        kb(&p_gm)
    );
    Ok(())
}

/// Knee tone map into Display P3 (8-bit base, sRGB curve) plus a 3-band
/// gain map at half resolution, in f32/u8 buffers, multithreaded.
fn gain_map_jpeg(lin: &VipsImage, path: &Path, threads: usize, samples: &Path) -> Result<()> {
    let (w, h) = (lin.get_width() as usize, lin.get_height() as usize);
    let hdr = roundtrip::floats(lin)?; // BT.709 linear, w*h*3
    let to = colour::convert(&BT709, &P3);
    let to = to.map(|r| r.map(|v| v as f32));
    // Source peak: 99.9th percentile of max(R,G,B), from a sparse sample.
    let mut sample: Vec<f32> = hdr.chunks_exact(3).step_by(97).map(|p| p[0].max(p[1]).max(p[2])).collect();
    sample.sort_by(|a, b| a.total_cmp(b));
    let peak = (sample[sample.len() * 999 / 1000] as f64).max(1.0);
    let mapper = Mapper::new(Curve::Knee(0.75, peak));
    // Base: P3 linear, tone-mapped, sRGB-encoded u8.
    let srgb_oetf = |v: f32| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    let lut: Vec<f32> = (0..256)
        .map(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        })
        .collect();
    let mut base = vec![0u8; w * h * 3];
    let k = 1.0f32 / 64.0;
    let (gw, gh) = (w.div_ceil(2), h.div_ceil(2));
    let mut gain = vec![0f32; gw * gh * 3];
    let rows = h.div_ceil(threads.max(1));
    std::thread::scope(|s| {
        // Split by row bands; gain rows are every other image row.
        let mut base_rest: &mut [u8] = &mut base;
        let mut gain_rest: &mut [f32] = &mut gain;
        let mut y0 = 0;
        while y0 < h {
            let y1 = (y0 + rows.max(2) / 2 * 2).min(h);
            let (b, br) = base_rest.split_at_mut((y1 - y0) * w * 3);
            let grow = (y1 - y0).div_ceil(2);
            let (g, gr) = gain_rest.split_at_mut(grow * gw * 3);
            base_rest = br;
            gain_rest = gr;
            let (hdr, to, mapper, lut) = (&hdr, &to, &mapper, &lut);
            s.spawn(move || {
                for y in y0..y1 {
                    for x in 0..w {
                        let i = y * w + x;
                        let px = [hdr[3 * i], hdr[3 * i + 1], hdr[3 * i + 2]];
                        let p3 = [0, 1, 2].map(|r| (to[r][0] * px[0] + to[r][1] * px[1] + to[r][2] * px[2]).max(0.0));
                        let m = p3[0].max(p3[1]).max(p3[2]);
                        let f = if m > 0.0 { (mapper.map(m as f64) / m as f64) as f32 } else { 0.0 };
                        let o = 3 * ((y - y0) * w + x);
                        let mut sdr = [0f32; 3];
                        for c in 0..3 {
                            let q = (srgb_oetf((p3[c] * f).clamp(0.0, 1.0)) * 255.0).round() as u8;
                            b[o + c] = q;
                            sdr[c] = lut[q as usize];
                        }
                        if y % 2 == 0 && x % 2 == 0 {
                            let go = 3 * (((y - y0) / 2) * gw + x / 2);
                            for c in 0..3 {
                                g[go + c] = ((p3[c] + k) / (sdr[c] + k)).log2();
                            }
                        }
                    }
                }
            });
            y0 = y1;
        }
    });
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in gain.chunks_exact(3) {
        for c in 0..3 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    for c in 0..3 {
        if hi[c] - lo[c] < 1e-3 {
            hi[c] = lo[c] + 1e-3;
        }
    }
    let gm: Vec<u8> = gain
        .chunks_exact(3)
        .flat_map(|p| [0, 1, 2].map(|c| (((p[c] - lo[c]) / (hi[c] - lo[c])) * 255.0).round().clamp(0.0, 255.0) as u8))
        .collect();
    drop(gain);
    drop(hdr);

    let p3_icc = VipsImage::new_from_file(samples.join("lr/sample-sdr2.jpg").to_str().unwrap())?.get_blob("icc-profile-data")?;
    let mut img = VipsImage::new_from_memory_copy(&base, w as i32, h as i32, 3, BandFormat::Uchar)?
        .copy_with_opts(VOption::new().set("interpretation", Interpretation::Srgb as i32))?;
    drop(base);
    let gm_img = VipsImage::new_from_memory_copy(&gm, gw as i32, gh as i32, 3, BandFormat::Uchar)?
        .copy_with_opts(VOption::new().set("interpretation", Interpretation::Srgb as i32))?;
    drop(gm);
    let max_boost = hi.map(|v| (v as f64).exp2());
    let min_boost = lo.map(|v| (v as f64).exp2());
    img.set_blob_copy("icc-profile-data", &p3_icc)?;
    img.set_array_double("gainmap-max-content-boost", &max_boost)?;
    img.set_array_double("gainmap-min-content-boost", &min_boost)?;
    img.set_array_double("gainmap-gamma", &[1.0, 1.0, 1.0])?;
    img.set_array_double("gainmap-offset-sdr", &[k as f64; 3])?;
    img.set_array_double("gainmap-offset-hdr", &[k as f64; 3])?;
    img.set_double("gainmap-hdr-capacity-min", 1.0)?;
    img.set_double("gainmap-hdr-capacity-max", max_boost.iter().cloned().fold(1.0, f64::max))?;
    img.set_int("gainmap-use-base-cg", 1)?;
    img.set_image("gainmap", &gm_img)?;
    img.uhdrsave_with_opts(path.to_str().unwrap(), VOption::new().set("Q", 90))?;
    Ok(())
}
