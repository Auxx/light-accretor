//! Small helpers around rs-vips 0.8.0: metadata fields, fresh copies,
//! pixel buffers, the loader whitelist and libvips' log.
//!
//! Metadata is only ever changed on a fresh [`copy`], never on an
//! operation's result, which may be a shared, cached image (D-1.6, RV-2).

use std::ffi::{CStr, CString, c_char, c_void};

use rs_vips::VipsImage;
use rs_vips::bindings;
use rs_vips::enums::{BandFormat, Interpretation};
use rs_vips::voption::{Setter, VOption};

use crate::{Error, Result};

/// Turns an rs-vips error into the libvips message alone, and clears
/// libvips' error buffer so that the next error starts empty.
pub(crate) fn take_error(rs_vips_message: &str) -> String {
    rs_vips::Vips::error_clear();
    // "vips error: OperationError - <what rs-vips says>. <libvips' buffer>"
    let text = rs_vips_message
        .split_once(" - ")
        .map(|(_, rest)| rest)
        .unwrap_or(rs_vips_message);
    let text = match text.split_once(". ") {
        Some((generic, detail)) if !detail.trim().is_empty() && generic.len() < 60 => detail,
        _ => text,
    };
    // libvips' buffer has one line per message, often repeated per thread.
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines.join("; ")
}

/// The type of a metadata field, or `None` when the image has no such field.
pub fn has(image: &VipsImage, name: &str) -> bool {
    matches!(image.get_typeof(name), Ok(t) if t != 0)
}

pub fn int(image: &VipsImage, name: &str) -> Option<i32> {
    if has(image, name) {
        image.get_int(name).ok()
    } else {
        None
    }
}

pub fn double(image: &VipsImage, name: &str) -> Option<f64> {
    if has(image, name) {
        image.get_double(name).ok()
    } else {
        None
    }
}

pub fn blob(image: &VipsImage, name: &str) -> Option<Vec<u8>> {
    if has(image, name) {
        image.get_blob(name).ok()
    } else {
        None
    }
}

/// A field as libvips prints it (for strings and enums).
pub fn string(image: &VipsImage, name: &str) -> Option<String> {
    if !has(image, name) {
        return None;
    }
    let c = CString::new(name).ok()?;
    let mut out: *mut c_char = std::ptr::null_mut();
    // SAFETY: the image pointer is valid while `image` lives; libvips
    // allocates `out`, which is freed below.
    unsafe {
        if bindings::vips_image_get_as_string(image.as_mut_ptr(), c.as_ptr(), &mut out) != 0 {
            rs_vips::Vips::error_clear();
            return None;
        }
        let s = CStr::from_ptr(out).to_string_lossy().into_owned();
        bindings::g_free(out as *mut c_void);
        Some(s)
    }
}

/// Every metadata field of the image (rs-vips can't list them, RV-1).
pub fn fields(image: &VipsImage) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: libvips returns a NULL-terminated array of strings, which is
    // freed with g_strfreev.
    unsafe {
        let list = bindings::vips_image_get_fields(image.as_mut_ptr());
        if list.is_null() {
            return out;
        }
        let mut i = 0;
        while !(*list.add(i)).is_null() {
            out.push(CStr::from_ptr(*list.add(i)).to_string_lossy().into_owned());
            i += 1;
        }
        bindings::g_strfreev(list);
    }
    out
}

/// A fresh copy, whose metadata can be changed without touching anyone
/// else's image (D-1.6).
pub fn copy(image: &VipsImage) -> Result<VipsImage> {
    Ok(image.copy()?)
}

/// A fresh copy with another interpretation.
pub fn with_interpretation(image: &VipsImage, interpretation: Interpretation) -> Result<VipsImage> {
    Ok(image.copy_with_opts(VOption::new().set("interpretation", interpretation as i32))?)
}

/// Removes a field from a fresh copy (the caller made it).
pub fn remove(image: &mut VipsImage, name: &str) {
    if has(image, name) {
        let _ = image.remove(name);
    }
}

/// The colour fields that a result never inherits from its source (LV-13,
/// LV-20): the ICC profile, CICP, light levels and gain map.
pub fn remove_colour_metadata(image: &mut VipsImage) {
    for name in fields(image) {
        if name == "icc-profile-data"
            || name.starts_with("cicp-")
            || name.starts_with("clli-")
            || name.starts_with("gainmap")
        {
            let _ = image.remove(&name);
        }
    }
}

/// The image's pixels as `f32`, band-interleaved (casting if needed).
pub fn floats(image: &VipsImage) -> Result<Vec<f32>> {
    let image = if image.get_format()? == BandFormat::Float {
        image.copy()?
    } else {
        image.cast(BandFormat::Float)?
    };
    let bytes = image.write_to_memory();
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_ne_bytes(*b))
        .collect())
}

/// The image's pixels as `u16`, band-interleaved; the image must be ushort.
pub fn ushorts(image: &VipsImage) -> Result<Vec<u16>> {
    if image.get_format()? != BandFormat::Ushort {
        return Err(Error::Vips("expected a 16-bit image".into()));
    }
    let bytes = image.write_to_memory();
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_ne_bytes(*b))
        .collect())
}

/// An image from `f32` pixels, band-interleaved.
pub fn from_floats(
    data: &[f32],
    width: usize,
    height: usize,
    bands: usize,
    interpretation: Interpretation,
) -> Result<VipsImage> {
    crate::init()?;
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let image = VipsImage::new_from_memory_copy(
        &bytes,
        width as i32,
        height as i32,
        bands as i32,
        BandFormat::Float,
    )?;
    with_interpretation(&image, interpretation)
}

/// Blocks every libvips loader except `allowed` (and their subclasses).
pub(crate) fn block_loaders(allowed: &[&str]) {
    let set = |name: &str, state: bool| {
        let c = CString::new(name).unwrap();
        // SAFETY: plain C call with a valid string.
        unsafe { bindings::vips_operation_block_set(c.as_ptr(), state as i32) };
    };
    set("VipsForeignLoad", true);
    for name in allowed {
        set(name, false);
    }
}

/// The libvips loader that would open the file, or `None`.
pub fn find_loader(path: &str) -> Option<String> {
    let c = CString::new(path).ok()?;
    // SAFETY: the returned string is static in libvips.
    unsafe {
        let p = bindings::vips_foreign_find_load(c.as_ptr());
        if p.is_null() {
            rs_vips::Vips::error_clear();
            None
        } else {
            Some(CStr::from_ptr(p).to_string_lossy().into_owned())
        }
    }
}

/// Routes libvips' log messages (domain "VIPS") to the `log` crate, so that
/// per-tile warnings don't reach stderr (LV-12).
pub(crate) fn route_log() {
    unsafe extern "C" fn handler(
        domain: *const c_char,
        level: bindings::GLogLevelFlags,
        message: *const c_char,
        _user: *mut c_void,
    ) {
        // SAFETY: glib passes valid strings (or NULL).
        let text = |p: *const c_char| {
            if p.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
            }
        };
        let (domain, message) = (text(domain), text(message));
        // GLogLevelFlags is i32 on Windows and u32 on Linux.
        #[allow(clippy::unnecessary_cast)]
        let level = level as u32;
        const ERROR: u32 = 1 << 2 | 1 << 3; // G_LOG_LEVEL_ERROR | CRITICAL
        const WARNING: u32 = 1 << 4;
        if level & ERROR != 0 {
            log::error!(target: "libvips", "{domain}: {message}");
        } else if level & WARNING != 0 {
            log::warn!(target: "libvips", "{domain}: {message}");
        } else {
            log::debug!(target: "libvips", "{domain}: {message}");
        }
    }
    let domain = CString::new("VIPS").unwrap();
    // Every level but the fatal flags.
    let levels = 0xFF & !0b11;
    // SAFETY: the handler is a plain function that lives forever; glib
    // copies the domain string.
    unsafe {
        bindings::g_log_set_handler(
            domain.as_ptr(),
            levels as bindings::GLogLevelFlags,
            Some(handler),
            std::ptr::null_mut(),
        );
    }
}
