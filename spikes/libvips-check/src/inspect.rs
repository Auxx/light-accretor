//! `inspect`: what libvips sees in a file. Uses the libvips C API through
//! `rs_vips::bindings`, because rs-vips 0.8.0 can't list an image's
//! metadata fields.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rs_vips::{Vips, bindings};

use crate::icc;

/// An owned `VipsImage*`, unreferenced on drop.
struct Image(*mut bindings::VipsImage);

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { bindings::g_object_unref(self.0 as *mut c_void) };
    }
}

impl Image {
    fn open(path: &str) -> Result<Image> {
        let c = CString::new(path)?;
        let p = unsafe { bindings::vips_image_new_from_file(c.as_ptr(), std::ptr::null::<c_char>()) };
        if p.is_null() {
            let e = Vips::error_buffer().unwrap_or_default();
            Vips::error_clear();
            bail!("{}", e.trim());
        }
        Ok(Image(p))
    }

    fn fields(&self) -> Vec<String> {
        let mut out = Vec::new();
        unsafe {
            let list = bindings::vips_image_get_fields(self.0);
            let mut i = 0;
            while !(*list.add(i)).is_null() {
                out.push(CStr::from_ptr(*list.add(i)).to_string_lossy().into_owned());
                i += 1;
            }
            bindings::g_strfreev(list);
        }
        out
    }

    fn type_name(&self, field: &str) -> String {
        let c = CString::new(field).unwrap();
        unsafe {
            let t = bindings::vips_image_get_typeof(self.0, c.as_ptr());
            if t == 0 {
                return String::new();
            }
            CStr::from_ptr(bindings::g_type_name(t)).to_string_lossy().into_owned()
        }
    }

    fn int(&self, field: &str) -> Option<i32> {
        if self.type_name(field) != "gint" {
            return None;
        }
        let c = CString::new(field).unwrap();
        let mut v = 0;
        unsafe { (bindings::vips_image_get_int(self.0, c.as_ptr(), &mut v) == 0).then_some(v) }
    }

    fn has(&self, field: &str) -> bool {
        !self.type_name(field).is_empty()
    }

    fn blob(&self, field: &str) -> Option<Vec<u8>> {
        let c = CString::new(field).unwrap();
        let mut data: *const c_void = std::ptr::null();
        let mut len: usize = 0;
        unsafe {
            if bindings::vips_image_get_blob(self.0, c.as_ptr(), &mut data, &mut len as *mut usize as _) != 0 {
                Vips::error_clear();
                return None;
            }
            Some(std::slice::from_raw_parts(data as *const u8, len).to_vec())
        }
    }

    fn as_string(&self, field: &str) -> Option<String> {
        let c = CString::new(field).unwrap();
        let mut out: *mut c_char = std::ptr::null_mut();
        unsafe {
            if bindings::vips_image_get_as_string(self.0, c.as_ptr(), &mut out) != 0 {
                Vips::error_clear();
                return None;
            }
            let s = CStr::from_ptr(out).to_string_lossy().into_owned();
            bindings::g_free(out as *mut c_void);
            Some(s)
        }
    }

    /// A field as a short, printable value.
    fn value(&self, field: &str) -> String {
        let t = self.type_name(field);
        if t == "VipsBlob" {
            let b = self.blob(field).unwrap_or_default();
            return format!("<{} bytes>", b.len());
        }
        let s = self.as_string(field).unwrap_or_else(|| "?".into());
        let s = s.replace(['\n', '\r'], " ");
        if s.chars().count() > 100 {
            format!("{}…", s.chars().take(100).collect::<String>())
        } else {
            s
        }
    }

    fn enum_nick(&self, gtype: bindings::GType, value: i32) -> String {
        unsafe { CStr::from_ptr(bindings::vips_enum_nick(gtype, value)) }
            .to_string_lossy()
            .into_owned()
    }

    fn gainmap(&self) -> Option<Image> {
        // Transfer full: the caller owns the reference (rs-vips also wraps
        // it as an owned image).
        let p = unsafe { bindings::vips_image_get_gainmap(self.0) };
        (!p.is_null()).then(|| Image(p))
    }

    fn shape(&self) -> String {
        unsafe {
            format!(
                "{}×{}, {} bands, {}, {}",
                bindings::vips_image_get_width(self.0),
                bindings::vips_image_get_height(self.0),
                bindings::vips_image_get_bands(self.0),
                self.enum_nick(bindings::vips_band_format_get_type(), bindings::vips_image_get_format(self.0)),
                self.enum_nick(
                    bindings::vips_interpretation_get_type(),
                    bindings::vips_image_get_interpretation(self.0)
                ),
            )
        }
    }
}

/// All metadata field names libvips sets when loading a file.
pub(crate) fn field_names(path: &str) -> Result<Vec<String>> {
    Ok(Image::open(path)?.fields())
}

/// One row of the summary table.
struct Row {
    file: String,
    loader: String,
    shape: String,
    cicp: String,
    icc: String,
    gainmap: String,
    hdr_by: String,
}

pub fn run(paths: &[PathBuf], all: bool) -> Result<()> {
    let mut files = Vec::new();
    for p in paths {
        collect(p, &mut files)?;
    }
    let base = common_base(&files);
    let mut rows = Vec::new();
    let mut skipped = Vec::new();
    for file in &files {
        let name = file
            .strip_prefix(&base)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        match inspect_file(file, &name, all)? {
            Some(row) => rows.push(row),
            None => skipped.push(name),
        }
    }

    println!("## Summary\n");
    println!("| File | Loader | Image | CICP (P/T/M/range) | ICC profile | Gain map | HDR signalled by |");
    println!("| --- | --- | --- | --- | --- | --- | --- |");
    for r in &rows {
        println!(
            "| `{}` | {} | {} | {} | {} | {} | {} |",
            r.file, r.loader, r.shape, r.cicp, r.icc, r.gainmap, r.hdr_by
        );
    }
    if !skipped.is_empty() {
        println!("\nNo libvips loader (skipped): {}", skipped.join(", "));
    }
    Ok(())
}

fn collect(p: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if p.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(p)
            .with_context(|| p.display().to_string())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for e in entries {
            collect(&e, out)?;
        }
    } else {
        out.push(p.to_path_buf());
    }
    Ok(())
}

fn common_base(files: &[PathBuf]) -> PathBuf {
    let mut base = match files.first().and_then(|f| f.parent()) {
        Some(p) => p.to_path_buf(),
        None => return PathBuf::new(),
    };
    while !files.iter().all(|f| f.starts_with(&base)) {
        if !base.pop() {
            break;
        }
    }
    base
}

fn inspect_file(file: &Path, name: &str, all: bool) -> Result<Option<Row>> {
    let path = file.to_str().context("path is not UTF-8")?;
    let c_path = CString::new(path)?;
    let loader = unsafe { bindings::vips_foreign_find_load(c_path.as_ptr()) };
    if loader.is_null() {
        Vips::error_clear();
        return Ok(None);
    }
    let loader = unsafe { CStr::from_ptr(loader) }.to_string_lossy().into_owned();

    println!("## `{name}`\n");
    let image = match Image::open(path) {
        Ok(i) => i,
        Err(e) => {
            println!("open failed: {e}\n");
            return Ok(Some(Row {
                file: name.into(),
                loader,
                shape: format!("open failed: {e}"),
                cicp: String::new(),
                icc: String::new(),
                gainmap: String::new(),
                hdr_by: String::new(),
            }));
        }
    };
    let vips_loader = image.as_string("vips-loader").unwrap_or_default();
    let shape = image.shape();
    println!("- loader: {vips_loader} ({loader})");
    println!("- image: {shape}");
    unsafe {
        println!(
            "- orientation: {}, resolution: {:.3}×{:.3} px/mm ({:.1}×{:.1} DPI)",
            bindings::vips_image_get_orientation(image.0),
            bindings::vips_image_get_xres(image.0),
            bindings::vips_image_get_yres(image.0),
            bindings::vips_image_get_xres(image.0) * 25.4,
            bindings::vips_image_get_yres(image.0) * 25.4,
        );
    }

    // CICP, as libvips reports it.
    let cicp_fields: Vec<String> = image
        .fields()
        .into_iter()
        .filter(|f| f.to_ascii_lowercase().contains("cicp"))
        .collect();
    let cicp = cicp_fields
        .iter()
        .map(|f| image.value(f))
        .collect::<Vec<_>>()
        .join("/");
    for f in &cicp_fields {
        println!("- {f}: {}", image.value(f));
    }

    let cicp_primaries = image.int("cicp-colour-primaries");
    let cicp_transfer = image.int("cicp-transfer-characteristics");

    // ICC profile.
    let parsed = image.blob("icc-profile-data").map(|b| icc::parse(&b));
    let icc_cicp = parsed.as_ref().and_then(|p| p.as_ref()).and_then(|s| s.cicp);
    let icc = match parsed {
        None => "none".to_string(),
        Some(None) => "unparsable".to_string(),
        Some(Some(s)) => {
            let cicp_tag = s
                .cicp
                .map(|c| format!(", `cicp` tag {}/{}/{}/{}", c[0], c[1], c[2], c[3]))
                .unwrap_or_default();
            println!(
                "- ICC: v{} {} {}, \"{}\"{cicp_tag}; tags: {}",
                s.version,
                s.class,
                s.colour_space,
                s.description.as_deref().unwrap_or("?"),
                s.tags.join(" ")
            );
            format!("v{} \"{}\"{cicp_tag}", s.version, s.description.as_deref().unwrap_or("?"))
        }
    };

    // Metadata blocks.
    let fields = image.fields();
    let exif = fields.iter().filter(|f| f.starts_with("exif-ifd")).count();
    let xmp = image.blob("xmp-data");
    let hdrgm = xmp
        .as_ref()
        .map(|x| String::from_utf8_lossy(x).contains("hdrgm:"))
        .unwrap_or(false);
    println!(
        "- EXIF: {}, XMP: {}{}, IPTC: {}",
        if image.has("exif-data") { format!("yes ({exif} fields)") } else { "no".into() },
        xmp.as_ref().map(|x| format!("{} bytes", x.len())).unwrap_or_else(|| "no".into()),
        if hdrgm { " (has hdrgm)" } else { "" },
        if image.has("iptc-data") { "yes" } else { "no" },
    );
    let gps: Vec<&String> = fields.iter().filter(|f| f.contains("GPS")).collect();
    if !gps.is_empty() {
        println!("- GPS fields: {}", gps.len());
    }

    // Gain map.
    let gm_fields: Vec<&String> = fields.iter().filter(|f| f.starts_with("gainmap")).collect();
    for f in &gm_fields {
        println!("- {f}: {}", image.value(f));
    }
    let gainmap = match image.gainmap() {
        Some(g) => {
            let s = g.shape();
            println!("- get_gainmap(): {s}");
            format!("yes, {s}")
        }
        None => {
            println!("- get_gainmap(): none");
            "none".to_string()
        }
    };

    // Everything else.
    let others: Vec<&String> = fields
        .iter()
        .filter(|f| !f.starts_with("exif-ifd") && !f.starts_with("gainmap") && !f.to_ascii_lowercase().contains("cicp"))
        .collect();
    if all {
        println!("- all fields:");
        for f in &fields {
            println!("  - {f} ({}): {}", image.type_name(f), image.value(f));
        }
    } else {
        println!("- other fields: {}", others.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));
    }
    println!();

    // How libvips (and so a pipeline built on its fields) can tell this is
    // HDR, and what it can tell about the primaries.
    let is_hdr = |t: i32| t == 16 || t == 18;
    let mut hdr_by = Vec::new();
    match (cicp_transfer, icc_cicp) {
        (Some(t), _) if is_hdr(t) => hdr_by.push(format!("CICP fields ({})", transfer_name(t))),
        (_, Some(c)) if is_hdr(c[1] as i32) => hdr_by.push(format!(
            "**only** the ICC `cicp` tag ({}); no CICP fields",
            transfer_name(c[1] as i32)
        )),
        _ => {}
    }
    if gainmap != "none" || !gm_fields.is_empty() {
        hdr_by.push("gain map".into());
    }
    if hdr_by.is_empty() {
        hdr_by.push("nothing (SDR)".into());
    }
    if cicp_primaries == Some(2) {
        hdr_by.push("CICP primaries unspecified (2): only the ICC profile has them".into());
    }
    if cicp_transfer == Some(2) {
        hdr_by.push("CICP transfer unspecified (2): only the ICC profile has it".into());
    }
    Ok(Some(Row {
        file: name.into(),
        loader: format!("`{vips_loader}`"),
        shape,
        cicp: if cicp.is_empty() { "–".into() } else { cicp },
        icc,
        gainmap,
        hdr_by: hdr_by.join("; "),
    }))
}

fn transfer_name(t: i32) -> &'static str {
    match t {
        16 => "PQ",
        18 => "HLG",
        13 => "sRGB",
        _ => "other",
    }
}
