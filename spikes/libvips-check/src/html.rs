//! `html`: out/index.html with every round-trip result next to its
//! reference, for checking in Chrome on an HDR display.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use crate::refs;

struct Row<'a> {
    f: Vec<&'a str>,
}

impl<'a> Row<'a> {
    fn get(&self, i: usize) -> &'a str {
        self.f.get(i).copied().unwrap_or("")
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn grade(de: &str) -> &'static str {
    match de.parse::<f64>() {
        Ok(v) if v < 2.0 => "ok",
        Ok(v) if v < 10.0 => "warn",
        Ok(_) => "bad",
        Err(_) => "bad",
    }
}

pub fn run(out: &Path) -> Result<()> {
    let tsv = std::fs::read_to_string(out.join("roundtrip.tsv")).context("run `roundtrip` first")?;
    let samples_tsv = std::fs::read_to_string(out.join("samples.tsv")).unwrap_or_default();
    let orient_tsv = std::fs::read_to_string(out.join("orientation.tsv")).unwrap_or_default();
    let rows: Vec<Row> = tsv
        .lines()
        .skip(1)
        .chain(samples_tsv.lines().skip(1))
        .map(|l| Row { f: l.split('\t').collect() })
        .collect();

    let mut h = String::new();
    h.push_str(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>libvips round trips</title>
<style>
:root { color-scheme: dark; --bg: #1e1e1e; --fg: #ddd; --muted: #999; --line: #333;
        --ok: #6c6; --warn: #db5; --bad: #e66; }
body { background: var(--bg); color: var(--fg); font: 14px/1.4 system-ui, sans-serif; margin: 16px; }
h1 { font-size: 20px; } h2 { font-size: 17px; margin-top: 32px; } h3 { font-size: 15px; color: var(--muted); }
p, li { max-width: 70em; }
.result { border-top: 1px solid var(--line); padding: 8px 0; }
.meta { display: flex; flex-wrap: wrap; gap: 4px 16px; margin-bottom: 4px; }
.meta b { font-weight: 600; }
.muted { color: var(--muted); }
.ok { color: var(--ok); } .warn { color: var(--warn); } .bad { color: var(--bad); }
.pair { display: flex; flex-direction: column; gap: 2px; }
.pair img { display: block; max-width: 100%; image-rendering: pixelated; }
.label { font-size: 12px; color: var(--muted); }
.labels { display: flex; font-size: 11px; color: var(--muted); }
.labels span { width: 64px; text-align: center; overflow: hidden; white-space: nowrap; }
nav a { color: var(--fg); margin-right: 12px; }
.pair.sample img { width: min(100%, 800px); }
.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 16px; }
figure { margin: 0; font-size: 12px; }
img.orient { display: block; max-width: 100%; max-height: 240px; }
img.kernel { display: block; width: 231px; image-rendering: pixelated; }
.grid.tm { grid-template-columns: repeat(auto-fill, minmax(380px, 1fr)); }
.grid.tm img { display: block; width: 100%; }
</style></head><body>
<h1>libvips 8.19.0 round trips</h1>
<p>Open in Chrome on Windows with HDR on. Each result (top) sits on the reference
(bottom: a 16-bit PQ BT.2020 PNG written by the spike itself, not by libvips).
HDR results should match the reference, including the highlights above SDR white.
SDR results should look normal, with everything above SDR white clipped to white,
and colours outside the target's gamut clipped.</p>
<p>ΔE ITP (the maximum counts pixels of at least 1 nit only) compares the decoded file with what it <i>should</i> hold (the reference clipped to
the target's gamut and range), so expected clipping isn't counted as an error. About 1 is
just noticeable. <span class="ok">green</span> &lt; 2, <span class="warn">amber</span> &lt; 10,
<span class="bad">red</span> ≥ 10 or failed.</p>
"#,
    );

    let mut refs_names: Vec<&str> = Vec::new();
    for row in &rows {
        if !refs_names.contains(&row.get(0)) {
            refs_names.push(row.get(0));
        }
    }
    let id = |r: &str| r.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
    h.push_str("<nav>");
    for r in &refs_names {
        let _ = write!(h, "<a href=\"#{}\">{}</a>", id(r), esc(r));
    }
    if !orient_tsv.is_empty() {
        h.push_str("<a href=\"#orientation\">orientation</a>");
    }
    let gm_tsv = std::fs::read_to_string(out.join("gainmap.tsv")).unwrap_or_default();
    if !gm_tsv.is_empty() {
        h.push_str("<a href=\"#gainmap\">gain maps</a>");
    }
    if out.join("rs/highlights-lanczos3.png").exists() {
        h.push_str("<a href=\"#kernels\">resize kernels</a>");
    }
    let tm_tsv = std::fs::read_to_string(out.join("tonemap.tsv")).unwrap_or_default();
    if !tm_tsv.is_empty() {
        h.push_str("<a href=\"#tonemap\">tone mapping</a>");
    }
    h.push_str("</nav>");

    let labels: String = refs::patch_list()
        .iter()
        .map(|(l, _, _)| format!("<span>{}</span>", esc(l)))
        .collect();

    for r in refs_names.iter().copied() {
        let sample = r != "ramp" && r != "patches";
        let _ = write!(h, "<h2 id=\"{}\">{}</h2>", id(r), esc(r));
        if sample {
            h.push_str(
                "<p class=\"muted\">Real sample: each result (top) sits on the original file (bottom); \
                 they should look the same. Compared with the first decode of the original.</p>",
            );
        }
        if r == "patches" {
            h.push_str("<p class=\"muted\">Top row: largest channel at SDR white. Bottom row: at 4× SDR white.</p>");
        }
        let mut current = "";
        for row in rows.iter().filter(|x| x.get(0) == r) {
            let format = row.get(2);
            if format != current {
                let _ = write!(h, "<h3>{}</h3>", esc(format));
                current = format;
            }
            // columns: 8 max_lin, 9 de_max, 10 de_p99, 11 de_mean, 12 clip, 13 note, 14 tags
            let de = row.get(9);
            let g = if row.get(13).starts_with("ERROR") { "bad" } else { grade(de) };
            let _ = write!(
                h,
                "<div class=\"result\"><div class=\"meta\"><b>{} bit, {}, {}</b>\
                 <span class=\"{g}\">ΔE ITP max {} / p99 {} / mean {}</span>\
                 <span>clipped as expected: {}%</span><span>max linear error {}</span>\
                 <span class=\"muted\">{} bytes · decoded via {} · tags: {}</span>\
                 <span class=\"muted\">{}</span></div>",
                esc(row.get(3)),
                esc(row.get(4)),
                esc(row.get(5)),
                if de.is_empty() { "–" } else { de },
                if row.get(10).is_empty() { "–" } else { row.get(10) },
                if row.get(11).is_empty() { "–" } else { row.get(11) },
                row.get(12),
                row.get(8),
                row.get(6),
                esc(row.get(7)),
                esc(row.get(14)),
                esc(row.get(13)),
            );
            if r == "patches" {
                let _ = write!(h, "<div class=\"labels\">{labels}</div>");
            }
            let _ = write!(
                h,
                "<div class=\"pair{}\"><img loading=\"lazy\" src=\"{}\" alt=\"result\">\
                 <img loading=\"lazy\" src=\"{}\" alt=\"reference\"></div></div>",
                if sample { " sample" } else { "" },
                esc(row.get(1)),
                esc(row.get(15))
            );
        }
    }
    if !orient_tsv.is_empty() {
        h.push_str(
            "<h2 id=\"orientation\">Orientation (S10 with EXIF orientation 6)</h2>\
             <p>Every image here should look the same as the original at the top: the photo turned 90° \
             clockwise, in landscape. <i>As loaded</i> files keep orientation 6 in their metadata; \
             <i>after autorot</i> files have the pixels rotated and orientation 1.</p>\
             <figure><img class=\"orient\" src=\"../../../samples/generated/android2-rotated.jpg\" alt=\"original\">\
             <figcaption class=\"muted\">Original (JPEG, orientation 6)</figcaption></figure><div class=\"grid\">",
        );
        for line in orient_tsv.lines().skip(1) {
            let f: Vec<&str> = line.split('\t').collect();
            let g = |i: usize| f.get(i).copied().unwrap_or("");
            let cls = if g(7).contains('✅') { "ok" } else { "bad" };
            let _ = write!(
                h,
                "<figure><img class=\"orient\" loading=\"lazy\" src=\"{}\" alt=\"{}\">\
                 <figcaption><b>{}</b>, {}<br><span class=\"muted\">loads {} · orientation field {} · {}</span>\
                 <br><span class=\"{cls}\">libvips + autorot: {}</span></figcaption></figure>",
                esc(g(2)),
                esc(g(0)),
                esc(g(0)),
                esc(g(1)),
                esc(g(4)),
                esc(g(5)),
                esc(g(6)),
                esc(g(7)),
            );
        }
        h.push_str("</div>");
    }
    if !gm_tsv.is_empty() {
        h.push_str(
            "<h2 id=\"gainmap\">Gain map JPEGs</h2>\
             <p>Check twice: on an HDR display (the gain map should brighten the highlights to look like \
             the reference) and with HDR off or on an SDR display (the base image alone should look like a \
             normal SDR picture). Each result (top) sits on its reference (bottom).</p>",
        );
        let mut section = "";
        for line in gm_tsv.lines().skip(1) {
            let f: Vec<&str> = line.split('\t').collect();
            let g = |i: usize| f.get(i).copied().unwrap_or("");
            if g(0) != section {
                let _ = write!(h, "<h3>{}</h3>", esc(g(0)));
                section = g(0);
            }
            let cls = if g(4).contains("ERROR") { "bad" } else { "muted" };
            let _ = write!(
                h,
                "<div class=\"result\"><div class=\"meta\"><b>{}</b><span class=\"{cls}\">{}</span></div>\
                 <div class=\"pair sample\"><img loading=\"lazy\" src=\"{}\" alt=\"result\">\
                 <img loading=\"lazy\" src=\"{}\" alt=\"reference\"></div></div>",
                esc(g(1)),
                esc(g(4)),
                esc(g(2)),
                esc(g(3)),
            );
        }
    }
    let kernels = ["nearest", "linear", "cubic", "mitchell", "lanczos2", "lanczos3", "mks2013", "mks2021"];
    if out.join("rs/highlights-lanczos3.png").exists() {
        h.push_str(
            "<h2 id=\"kernels\">Resize kernels around HDR highlights</h2>\
             <p>An 8×8 square and a 1-pixel line at 10× SDR white on mid grey, shrunk to 0.3 in linear light \
             with each kernel, shown at 3× with no smoothing (PQ PNGs written by the spike). Look for dark \
             rings (undershoot, clipped to black in the file) and bright fringes around the highlights.</p>\
             <figure><img class=\"kernel\" style=\"width:768px\" src=\"rs/highlights-pq.png\" alt=\"original\">\
             <figcaption class=\"muted\">Original (256×256, shown at 3×)</figcaption></figure><div class=\"grid\">",
        );
        for k in kernels {
            let _ = write!(
                h,
                "<figure><img class=\"kernel\" src=\"rs/highlights-{k}.png\" alt=\"{k}\"><figcaption>{k}</figcaption></figure>"
            );
        }
        h.push_str("</div>");
    }
    if !tm_tsv.is_empty() {
        h.push_str(
            "<h2 id=\"tonemap\">Tone mapping (HDR → SDR)</h2>\
             <p>Check with HDR off or on an SDR display: which SDR version looks most like a good SDR \
             rendering of the HDR source (shown last, as PQ, for a look with HDR on)? All curves work on \
             max(R,G,B), keeping hue; colours outside sRGB are clipped.</p>",
        );
        let mut source = "";
        for line in tm_tsv.lines().skip(1) {
            let f: Vec<&str> = line.split('\t').collect();
            let g = |i: usize| f.get(i).copied().unwrap_or("");
            if g(0) != source {
                if !source.is_empty() {
                    h.push_str("</div>");
                }
                let _ = write!(h, "<h3>{}</h3><div class=\"grid tm\">", esc(g(0)));
                source = g(0);
            }
            let _ = write!(
                h,
                "<figure><img loading=\"lazy\" src=\"{}\" alt=\"{}\"><figcaption><b>{}</b><br>\
                 <span class=\"muted\">{}</span></figcaption></figure>",
                esc(g(2)),
                esc(g(1)),
                esc(g(1)),
                esc(g(3))
            );
        }
        if !source.is_empty() {
            h.push_str("</div>");
        }
    }
    h.push_str("</body></html>\n");
    let path = out.join("index.html");
    std::fs::write(&path, h)?;
    println!("{}", path.display());
    Ok(())
}
