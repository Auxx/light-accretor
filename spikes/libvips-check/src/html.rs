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
    let rows: Vec<Row> = tsv.lines().skip(1).map(|l| Row { f: l.split('\t').collect() }).collect();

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

    let refs_names = ["ramp", "patches"];
    h.push_str("<nav>");
    for r in refs_names {
        let _ = write!(h, "<a href=\"#{r}\">{r}</a>");
    }
    h.push_str("</nav>");

    let labels: String = refs::patch_list()
        .iter()
        .map(|(l, _, _)| format!("<span>{}</span>", esc(l)))
        .collect();

    for r in refs_names {
        let _ = write!(h, "<h2 id=\"{r}\">{r}</h2>");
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
                "<div class=\"pair\"><img loading=\"lazy\" src=\"{}\" alt=\"result\">\
                 <img loading=\"lazy\" src=\"refs/{r}-pq.png\" alt=\"reference\"></div></div>",
                esc(row.get(1))
            );
        }
    }
    h.push_str("</body></html>\n");
    let path = out.join("index.html");
    std::fs::write(&path, h)?;
    println!("{}", path.display());
    Ok(())
}
