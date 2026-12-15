//! Compares this platform's results with another platform's out folder
//! (Task 10): the round-trip tables row by row, the text tables by the
//! numbers in them, and the Markdown reports line by line. Writes
//! out/compare.md.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

type Table = (Vec<String>, BTreeMap<String, Vec<String>>);

/// Reads a TSV into (header, rows by key), the key being the given columns.
fn read_tsv(path: &Path, key: &[usize]) -> Result<Table> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut lines = text.lines();
    let header: Vec<String> = lines.next().unwrap_or_default().split('\t').map(String::from).collect();
    let mut rows = BTreeMap::new();
    for line in lines {
        let cols: Vec<String> = line.split('\t').map(String::from).collect();
        let k = key.iter().map(|&i| cols.get(i).cloned().unwrap_or_default()).collect::<Vec<_>>().join(" | ");
        rows.insert(k, cols);
    }
    Ok((header, rows))
}

fn num(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

/// The numbers in a piece of text, in order.
fn numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() || (ch == '.' && !cur.is_empty()) || (ch == '-' && cur.is_empty()) {
            cur.push(ch);
        } else {
            if let Ok(v) = cur.trim_end_matches('.').parse::<f64>() {
                out.push(v);
            }
            cur.clear();
        }
    }
    out
}

/// Whether two numbers differ by more than `rel` relative and `abs` absolute.
fn differs(a: f64, b: f64, rel: f64, abs: f64) -> bool {
    let d = (a - b).abs();
    d > abs && d > rel * a.abs().max(b.abs())
}

fn missing(md: &mut String, a: &Table, b: &Table, la: &str, lb: &str) {
    for k in a.1.keys().filter(|k| !b.1.contains_key(*k)) {
        let _ = writeln!(md, "- Only on {la}: {k}");
    }
    for k in b.1.keys().filter(|k| !a.1.contains_key(*k)) {
        let _ = writeln!(md, "- Only on {lb}: {k}");
    }
}

/// Round-trip tables: ΔE, clipping, method and tags per row; file sizes per
/// format.
fn roundtrip_table(md: &mut String, name: &str, a_dir: &Path, b_dir: &Path, la: &str, lb: &str) -> Result<()> {
    let a = read_tsv(&a_dir.join(name), &[0, 1])?;
    let b = read_tsv(&b_dir.join(name), &[0, 1])?;
    let _ = writeln!(md, "## {name}\n\n{} rows on {la}, {} on {lb}.\n", a.1.len(), b.1.len());
    missing(md, &a, &b, la, lb);

    let mut rows = String::new();
    let mut n = 0;
    let mut sizes: BTreeMap<String, (f64, f64, usize)> = BTreeMap::new();
    for (k, ra) in &a.1 {
        let Some(rb) = b.1.get(k) else { continue };
        let g = |r: &Vec<String>, i: usize| r.get(i).cloned().unwrap_or_default();
        if let (Some(sa), Some(sb)) = (num(&g(ra, 6)), num(&g(rb, 6))) {
            let e = sizes.entry(format!("{} {} {}", g(ra, 2), g(ra, 3), g(ra, 5))).or_default();
            e.0 += sa;
            e.1 += sb;
            e.2 += 1;
        }
        let mut why = Vec::new();
        for (i, label, abs) in [(9, "ΔE max", 0.5), (10, "ΔE p99", 0.3), (11, "ΔE mean", 0.2), (12, "clipped %", 0.1)] {
            match (num(&g(ra, i)), num(&g(rb, i))) {
                (Some(x), Some(y)) if differs(x, y, 0.0, abs) => why.push(format!("{label} {x} → {y}")),
                (Some(_), Some(_)) => {}
                (x, y) if x.is_some() != y.is_some() => why.push(format!("{label} {} → {}", g(ra, i), g(rb, i))),
                _ => {}
            }
        }
        for (i, label) in [(7, "method"), (14, "tags")] {
            if g(ra, i) != g(rb, i) {
                why.push(format!("{label} `{}` → `{}`", g(ra, i), g(rb, i)));
            }
        }
        if !why.is_empty() {
            n += 1;
            let _ = writeln!(rows, "| {k} | {} |", why.join("; ").replace('|', "/"));
        }
    }
    if n == 0 {
        md.push_str("\nNo row differs by more than ΔE ITP 0.5 (max), 0.3 (p99), 0.2 (mean) or 0.1% clipped, and method and tags match.\n\n");
    } else {
        let _ = writeln!(md, "\n{n} rows differ ({la} → {lb}):\n\n| Row | Difference |\n| --- | --- |\n{rows}");
    }
    let _ = writeln!(md, "File sizes, total per format, bit depth and mode ({lb} / {la}):\n\n| Format | Rows | {la} | {lb} | Ratio |\n| --- | --- | --- | --- | --- |");
    for (k, (sa, sb, c)) in sizes {
        let _ = writeln!(md, "| {k} | {c} | {:.0} KB | {:.0} KB | {:.3} |", sa / 1024.0, sb / 1024.0, sb / sa);
    }
    md.push('\n');
    Ok(())
}

/// Tables whose last column is text with numbers in it.
fn text_table(md: &mut String, name: &str, key: &[usize], a_dir: &Path, b_dir: &Path, la: &str, lb: &str) -> Result<()> {
    let a = read_tsv(&a_dir.join(name), key)?;
    let b = read_tsv(&b_dir.join(name), key)?;
    let _ = writeln!(md, "## {name}\n\n{} rows on {la}, {} on {lb}.\n", a.1.len(), b.1.len());
    missing(md, &a, &b, la, lb);
    let mut n = 0;
    for (k, ra) in &a.1 {
        let Some(rb) = b.1.get(k) else { continue };
        let ta = ra[key.len()..].join(" ");
        let tb = rb[key.len()..].join(" ");
        let (na, nb) = (numbers(&ta), numbers(&tb));
        let changed = na.len() != nb.len() || na.iter().zip(&nb).any(|(x, y)| differs(*x, *y, 0.02, 0.01));
        let words = |s: &str| s.chars().filter(|c| c.is_alphabetic()).collect::<String>();
        if changed || words(&ta) != words(&tb) {
            n += 1;
            let _ = writeln!(md, "- **{k}**\n  - {la}: {}\n  - {lb}: {}", ta.replace('|', "/"), tb.replace('|', "/"));
        }
    }
    if n == 0 {
        md.push_str("\nEvery row matches (numbers within 2% or 0.01).\n");
    }
    md.push('\n');
    Ok(())
}

/// Markdown reports: the lines whose numbers or words differ.
fn md_report(md: &mut String, name: &str, a_dir: &Path, b_dir: &Path, la: &str, lb: &str) -> Result<()> {
    let ta = std::fs::read_to_string(a_dir.join(name))?;
    let tb = std::fs::read_to_string(b_dir.join(name))?;
    let (la_lines, lb_lines): (Vec<_>, Vec<_>) = (ta.lines().collect(), tb.lines().collect());
    let _ = writeln!(md, "## {name}\n");
    if la_lines.len() != lb_lines.len() {
        let _ = writeln!(md, "{} lines on {la}, {} on {lb}; compared up to the shorter.\n", la_lines.len(), lb_lines.len());
    }
    let mut n = 0;
    for (x, y) in la_lines.iter().zip(&lb_lines) {
        let (nx, ny) = (numbers(x), numbers(y));
        let words = |s: &str| s.chars().filter(|c| c.is_alphabetic()).collect::<String>();
        let changed = nx.len() != ny.len() || nx.iter().zip(&ny).any(|(p, q)| differs(*p, *q, 0.02, 0.01));
        if changed || words(x) != words(y) {
            n += 1;
            let _ = writeln!(md, "- {la}: `{x}`\n  {lb}: `{y}`");
        }
    }
    if n == 0 {
        md.push_str("Every line matches (numbers within 2% or 0.01).\n");
    }
    md.push('\n');
    Ok(())
}

pub fn run(out: &Path, other: &Path, la: &str, lb: &str) -> Result<()> {
    let mut md = format!(
        "# {la} vs {lb}\n\n{la}: `{}`. {lb}: `{}`.\n\n",
        out.display(),
        other.display()
    );
    roundtrip_table(&mut md, "roundtrip.tsv", out, other, la, lb)?;
    roundtrip_table(&mut md, "samples.tsv", out, other, la, lb)?;
    text_table(&mut md, "orientation.tsv", &[0, 1], out, other, la, lb)?;
    text_table(&mut md, "gainmap.tsv", &[0, 1], out, other, la, lb)?;
    text_table(&mut md, "tonemap.tsv", &[0, 1], out, other, la, lb)?;
    for name in ["resize.md", "metadata.md"] {
        md_report(&mut md, name, out, other, la, lb)?;
    }
    let path = out.join("compare.md");
    std::fs::write(&path, md)?;
    println!("wrote {}", path.display());
    Ok(())
}
