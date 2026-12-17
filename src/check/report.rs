//! `report.md` and `index.html` for a check run (REQ-CLI-005). The page
//! opens from the output folder without a web server.

use std::fmt::Write as _;
use std::path::Path;

use super::{RowResult, SECTIONS};
use crate::{Error, Result};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The report's line for a result.
fn line(r: &RowResult) -> String {
    let ev = &r.evaluation;
    let mut parts = Vec::new();
    if let Some(c) = ev.class {
        parts.push(format!("{} ({})", c.name(), c.limit_text()));
    }
    if let Some(s) = &ev.stats {
        parts.push(s.to_string());
    }
    if let Some(t) = &ev.tags {
        parts.push(format!("tags: {t}"));
    }
    if let Some(m) = &ev.metadata {
        parts.push(format!("metadata: {m}"));
    }
    if r.bytes > 0 {
        parts.push(format!(
            "{}×{}, {}",
            r.width,
            r.height,
            super::file_size(r.bytes)
        ));
    }
    parts.join("; ")
}

pub fn write(out: &Path, results: &[RowResult]) -> Result<()> {
    let failed = results.iter().filter(|r| !r.passed()).count();
    let mut md = format!(
        "# Conversion check\n\n{} results, {} failed. libvips {}.\n",
        results.len(),
        failed,
        crate::libvips_version()
    );
    let mut html = String::from(HEAD);
    let _ = write!(
        html,
        "<p>{} results, <span class=\"{}\">{} failed</span>. libvips {}.</p><nav>",
        results.len(),
        if failed == 0 { "ok" } else { "bad" },
        failed,
        crate::libvips_version()
    );
    for (i, (section, _)) in SECTIONS.iter().enumerate() {
        let _ = write!(html, "<a href=\"#s{i}\">{}</a>", esc(section));
    }
    html.push_str("</nav>");

    for (i, (section, look)) in SECTIONS.iter().enumerate() {
        let rows: Vec<&RowResult> = results
            .iter()
            .filter(|r| r.row.section == *section)
            .collect();
        if rows.is_empty() {
            continue;
        }
        let _ = writeln!(
            md,
            "\n## {section}\n\n| Source | Output | Result | Class | ΔE ITP max (≥ 1 nit) | p99 (≥ 1 nit) | mean (≥ 1 nit) | Tags | Pass |\n| --- | --- | --- | --- | ---: | ---: | ---: | --- | --- |"
        );
        let _ = write!(
            html,
            "<h2 id=\"s{i}\">{}</h2><p class=\"look\">Browser check: {}</p>",
            esc(section),
            esc(look)
        );
        for r in rows {
            let ev = &r.evaluation;
            let (max, p99, mean) = match &ev.stats {
                Some(s) => (
                    format!("{:.2}", s.max),
                    format!("{:.2}", s.p99_bright),
                    format!("{:.3}", s.mean_bright),
                ),
                None => ("–".into(), "–".into(), "–".into()),
            };
            let verdict = if r.passed() {
                "pass".to_string()
            } else {
                format!("**FAIL**: {}", ev.problems.join("; "))
            };
            let _ = writeln!(
                md,
                "| {} | {} | `{}` | {} | {max} | {p99} | {mean} | {} | {} |",
                r.row.input.label(),
                r.row.output.name,
                r.file.as_deref().unwrap_or("–"),
                ev.class.map(|c| c.name()).unwrap_or_else(|| "–".into()),
                {
                    let tags = ev
                        .tags
                        .as_ref()
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "–".into());
                    match &ev.metadata {
                        Some(m) => format!("{tags}; metadata: {m}"),
                        None => tags,
                    }
                },
                verdict.replace('|', "/")
            );

            let _ = write!(
                html,
                "<div class=\"result\"><div class=\"meta\"><b>{}</b> → {} <span class=\"{}\">{}</span></div><div class=\"muted\">{}</div>",
                esc(&r.row.input.label()),
                esc(&r.row.output.name),
                if r.passed() { "ok" } else { "bad" },
                if r.passed() { "pass" } else { "FAIL" },
                esc(&line(r))
            );
            if !r.passed() {
                let _ = write!(
                    html,
                    "<div class=\"bad\">{}</div>",
                    esc(&ev.problems.join("; "))
                );
            }
            // The Metadata section has nothing to look at (REQ-CLI-005).
            if r.row.section == super::METADATA_SECTION {
                html.push_str("</div>");
                continue;
            }
            html.push_str("<div class=\"pair\">");
            if let Some(f) = &r.file {
                let _ = write!(
                    html,
                    "<figure><img class=\"check\" src=\"{0}\" loading=\"lazy\"><figcaption>result: {0}</figcaption></figure>",
                    esc(f)
                );
            }
            if let Some(f) = &r.reference_file {
                let _ = write!(
                    html,
                    "<figure><img src=\"{0}\" loading=\"lazy\"><figcaption>reference: {0}</figcaption></figure>",
                    esc(f)
                );
            }
            if let Some(f) = &r.beside_file {
                let _ = write!(
                    html,
                    "<figure><img src=\"{0}\" loading=\"lazy\"><figcaption>beside it: {0}</figcaption></figure>",
                    esc(f)
                );
            }
            html.push_str("</div></div>");
        }
    }
    html.push_str("</body></html>\n");
    let write = |name: &str, text: &str| {
        let p = out.join(name);
        std::fs::write(&p, text).map_err(|e| Error::Io {
            path: p.display().to_string(),
            source: e,
        })
    };
    write("report.md", &md)?;
    write("index.html", &html)?;
    Ok(())
}

const HEAD: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Conversion check</title>
<style>
:root { color-scheme: dark; --bg: #1e1e1e; --fg: #ddd; --muted: #999; --line: #333;
        --ok: #6c6; --bad: #e66; }
body { background: var(--bg); color: var(--fg); font: 14px/1.4 system-ui, sans-serif; margin: 16px; }
h1 { font-size: 20px; } h2 { font-size: 17px; margin-top: 32px; }
p { max-width: 70em; }
nav a { color: var(--fg); margin-right: 12px; }
.look { color: var(--muted); font-style: italic; }
.result { border-top: 1px solid var(--line); padding: 8px 0; }
.meta { margin-bottom: 2px; }
.muted { color: var(--muted); font-size: 12px; }
.ok { color: var(--ok); } .bad { color: var(--bad); }
.pair { display: flex; flex-direction: column; gap: 6px; margin-top: 6px; }
figure { margin: 0; }
figcaption { font-size: 11px; color: var(--muted); }
img { display: block; max-width: min(100%, 1000px); max-height: 600px; }
img.check { background: repeating-conic-gradient(#888 0% 25%, #555 0% 50%) 0 0 / 16px 16px; }
</style></head><body>
<h1>Conversion check</h1>
<p>Open in Chrome on an HDR display (Windows with HDR on) and on an SDR display. Each
result sits above its reference: the SDR sample itself where the browser shows it
correctly, otherwise a 16-bit PQ BT.2020 PNG written by the check's own code, not by
libvips. ΔE ITP compares the decoded result with the reference clipped to the
result's gamut and range; its maximum counts pixels of at least 1 nit only.</p>
"#;
