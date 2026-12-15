//! Throwaway spike: what libvips 8.19.0 through rs-vips 0.8.0 can do for
//! Light Accretor. See docs/superpowers/plans/2026-12-15-libvips-feasibility.md.

use std::ffi::{CStr, CString, c_char, c_int};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use rs_vips::{Vips, VipsImage, bindings};

mod colour;
mod compare;
mod gainmap;
mod gmres;
mod html;
mod icc;
mod inspect;
mod metadata;
mod perf;
mod refs;
mod resizing;
mod roundtrip;
mod samples;
mod tonemap;

#[derive(Parser)]
#[command(about = "libvips feasibility checks for Light Accretor")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the libvips version, build configuration and the codecs we need
    Probe,
    /// Load a file and decode every pixel; report the loader or the error
    Load { file: PathBuf },
    /// Print what libvips sees in each file: format, metadata, gain map
    Inspect {
        /// Files or folders (searched recursively)
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Print every metadata field, not only the summary
        #[arg(long)]
        all: bool,
    },
    /// Write the synthetic reference images to out/refs
    MakeRefs,
    /// Save the references in every format and combination, load, compare
    Roundtrip {
        /// Only results whose file name contains this
        #[arg(long)]
        only: Option<String>,
    },
    /// Round-trip the real samples; check transparency and orientation
    Samples {
        /// Only samples whose file name contains this (or with this ID)
        #[arg(long)]
        only: Option<String>,
    },
    /// Gain map JPEGs: read, resize, create, convert to PQ/HLG
    Gainmap,
    /// Gain map resolution and filtering (for REQ-HDR)
    GainmapRes,
    /// Resizing HDR images: kernels, thumbnail vs resize, fits
    Resize,
    /// HDR → SDR tone mapping: libvips, libultrahdr, BT.2390 prototype
    Tonemap,
    /// Metadata: keep, DPI, GPS, orientation, gain map XMP
    Metadata,
    /// Speed and memory on S13, per libvips concurrency (runs perf-child)
    Perf,
    /// One perf configuration (run by `perf` in a fresh process)
    #[command(hide = true)]
    PerfChild {
        #[arg(long)]
        concurrency: usize,
        #[arg(long)]
        mode: String,
    },
    /// Write out/index.html from out/roundtrip.tsv and out/samples.tsv
    Html,
    /// Compare out/ with another platform's out folder; writes out/compare.md
    Compare {
        /// The other platform's out folder
        other: PathBuf,
        /// Name of this platform in the report
        #[arg(long, default_value = "this")]
        name: String,
        /// Name of the other platform in the report
        #[arg(long, default_value = "other")]
        other_name: String,
    },
}

/// spikes/libvips-check/out
fn out_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("out")
}

fn samples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples")
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    Vips::init("libvips-check").context("vips_init failed")?;
    let result = match cli.command {
        Command::Probe => probe(),
        Command::Load { file } => load(&file),
        Command::Inspect { paths, all } => inspect::run(&paths, all),
        Command::MakeRefs => refs::run(&out_dir()),
        Command::Roundtrip { only } => roundtrip::run(&out_dir(), &samples_dir(), only.as_deref()),
        Command::Samples { only } => samples::run(&out_dir(), &samples_dir(), only.as_deref()),
        Command::Gainmap => gainmap::run(&out_dir(), &samples_dir()),
        Command::GainmapRes => gmres::run(&out_dir(), &samples_dir()),
        Command::Resize => resizing::run(&out_dir(), &samples_dir()),
        Command::Tonemap => tonemap::run(&out_dir(), &samples_dir()),
        Command::Metadata => metadata::run(&out_dir(), &samples_dir()),
        Command::Perf => perf::run(&out_dir(), &samples_dir()),
        Command::PerfChild { concurrency, mode } => perf::child(&out_dir(), &samples_dir(), concurrency, &mode),
        Command::Html => html::run(&out_dir()),
        Command::Compare { other, name, other_name } => compare::run(&out_dir(), &other, &name, &other_name),
    };
    Vips::shutdown();
    result
}

// ---------------------------------------------------------------- probe

/// Operations Light Accretor needs, grouped by format.
const OPERATIONS: &[(&str, &[&str])] = &[
    ("PNG", &["pngload", "pngsave"]),
    ("JPEG", &["jpegload", "jpegsave"]),
    ("Gain map JPEG", &["uhdrload", "uhdrsave", "UHDR2scRGB"]),
    ("JPEG XL", &["jxlload", "jxlsave"]),
    ("AVIF (libheif)", &["heifload", "heifsave"]),
    ("WebP", &["webpload", "webpsave"]),
    ("Colour", &["CICP2scRGB", "scRGB2CICP", "sRGB2scRGB", "scRGB2sRGB", "icc_transform"]),
    ("Resize", &["thumbnail", "thumbnail_image", "resize"]),
];

fn probe() -> Result<()> {
    println!("libvips version: {}", Vips::version_string()?);
    println!();
    println!("VIPS_CONFIG (from vips/version.h at build time):");
    for line in env!("SPIKE_VIPS_CONFIG").split('|') {
        println!("  {line}");
    }

    println!();
    println!("Operations:");
    for (group, names) in OPERATIONS {
        let found: Vec<String> = names
            .iter()
            .map(|name| format!("{name} {}", if has_operation(name) { "yes" } else { "NO" }))
            .collect();
        println!("  {group:<16} {}", found.join(", "));
    }

    println!();
    heif::print_codecs();
    Ok(())
}

fn has_operation(nickname: &str) -> bool {
    let base = CString::new("VipsOperation").unwrap();
    let nick = CString::new(nickname).unwrap();
    unsafe { bindings::vips_type_find(base.as_ptr(), nick.as_ptr()) != 0 }
}

// ---------------------------------------------------------------- load

fn load(file: &PathBuf) -> Result<()> {
    let path = file.to_str().context("path is not UTF-8")?;
    let c_path = CString::new(path)?;
    let loader = unsafe { bindings::vips_foreign_find_load(c_path.as_ptr()) };
    if loader.is_null() {
        println!("loader: none ({})", Vips::error_buffer().unwrap_or_default().trim());
        Vips::error_clear();
    } else {
        println!("loader: {}", unsafe { CStr::from_ptr(loader) }.to_string_lossy());
    }

    let image = match VipsImage::new_from_file(path) {
        Ok(image) => image,
        Err(e) => {
            println!("open: error: {e}");
            return Ok(());
        }
    };
    println!(
        "open: {}x{}, {} bands, {:?}",
        image.get_width(),
        image.get_height(),
        image.get_bands(),
        image.get_format()?
    );
    // Header loading is lazy; force a full decode.
    match image.avg() {
        Ok(avg) => println!("decode: ok (average {avg:.3})"),
        Err(e) => println!("decode: error: {e}"),
    }
    Ok(())
}

// ---------------------------------------------------------------- libheif

/// Asks libheif directly which encoders and decoders it has, since libvips
/// doesn't say. The build ships no libheif headers, so the few functions we
/// need are declared here (stable public API, libheif/heif.h).
mod heif {
    use super::*;

    #[repr(C)]
    pub struct Descriptor {
        _private: [u8; 0],
    }

    // enum heif_compression_format
    const HEVC: c_int = 1;
    const AV1: c_int = 4;

    unsafe extern "C" {
        fn heif_get_version() -> *const c_char;
        fn heif_have_decoder_for_format(format: c_int) -> c_int;
        fn heif_have_encoder_for_format(format: c_int) -> c_int;
        fn heif_get_encoder_descriptors(
            format: c_int,
            name_filter: *const c_char,
            out: *mut *const Descriptor,
            count: c_int,
        ) -> c_int;
        fn heif_get_decoder_descriptors(
            format: c_int,
            out: *mut *const Descriptor,
            count: c_int,
        ) -> c_int;
        fn heif_encoder_descriptor_get_name(d: *const Descriptor) -> *const c_char;
        fn heif_encoder_descriptor_get_id_name(d: *const Descriptor) -> *const c_char;
        fn heif_decoder_descriptor_get_name(d: *const Descriptor) -> *const c_char;
        fn heif_decoder_descriptor_get_id_name(d: *const Descriptor) -> *const c_char;
    }

    fn text(p: *const c_char) -> String {
        if p.is_null() {
            String::from("?")
        } else {
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    }

    pub fn print_codecs() {
        // libvips has already called heif_init() while registering heifload.
        unsafe {
            println!("libheif {}", text(heif_get_version()));
            for (label, format) in [("AV1", AV1), ("HEVC", HEVC)] {
                println!(
                    "  {label}: decoder {}, encoder {}",
                    yes_no(heif_have_decoder_for_format(format)),
                    yes_no(heif_have_encoder_for_format(format))
                );
                let mut list = [std::ptr::null(); 32];
                let n = heif_get_decoder_descriptors(format, list.as_mut_ptr(), 32);
                for d in &list[..n.max(0) as usize] {
                    println!(
                        "    decoder {:<10} {}",
                        text(heif_decoder_descriptor_get_id_name(*d)),
                        text(heif_decoder_descriptor_get_name(*d))
                    );
                }
                let n = heif_get_encoder_descriptors(format, std::ptr::null(), list.as_mut_ptr(), 32);
                for d in &list[..n.max(0) as usize] {
                    println!(
                        "    encoder {:<10} {}",
                        text(heif_encoder_descriptor_get_id_name(*d)),
                        text(heif_encoder_descriptor_get_name(*d))
                    );
                }
            }
        }
    }

    fn yes_no(v: c_int) -> &'static str {
        if v != 0 { "yes" } else { "no" }
    }
}
