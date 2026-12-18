//! Processing a source image with outputs: decode once, then per output
//! resize, encode and write the result (the pipeline of the architecture
//! decisions). A result is written to a temporary file next to its place
//! and renamed when it's complete, so that a failure never leaves a
//! partial result.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::batch::naming;
use crate::encode::{self, Resolved};
use crate::hdr::gainmap;
use crate::hdr::peak::{self, Peak};
use crate::metadata;
use crate::settings::Output;
use crate::sizing;
use crate::source::{Encoding, Source, Working};
use crate::vips;
use crate::{Error, Result};

/// A result that was written.
#[derive(Clone, Debug)]
pub struct Processed {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// The file's size in bytes.
    pub bytes: u64,
    pub resolved: Resolved,
    pub elapsed: Duration,
}

/// The result's file name: the output's pattern (default `{name}-{output}`)
/// and the format's extension (REQ-CLI-003, REQ-BATCH-002). The size for
/// `{width}` and `{height}` comes from the source's header.
pub fn result_name(source: &Source, output: &Output) -> Result<String> {
    let (w, h) = source.upright_size();
    naming::file_name(&source.path, (w.max(0) as u32, h.max(0) as u32), output)
}

/// Encodes one result of a source in memory: resolves the output against
/// the source's encoding, resizes, encodes and saves. Returns the file's
/// bytes.
pub fn encode_result(
    source: &Source,
    working: &Working,
    output: &Output,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    encode_result_cached(source, working, output, &SourceCache::new())
}

/// What is found at most once for all of a source's outputs: its peak
/// (REQ-HDR-003) and, for a gain map JPEG, its HDR rendition (REQ-HDR-005).
#[derive(Default)]
pub struct SourceCache {
    peak: OnceCell<Peak>,
    rendition: OnceCell<Working>,
}

impl SourceCache {
    pub fn new() -> SourceCache {
        SourceCache::default()
    }

    /// The peak, if it has been found.
    pub fn get(&self) -> Option<&Peak> {
        self.peak.get()
    }

    pub fn get_or_init(&self, f: impl FnOnce() -> Peak) -> &Peak {
        self.peak.get_or_init(f)
    }
}

/// [`encode_result`] that finds the source's peak, when an output needs it,
/// only if `cache` doesn't hold it yet. `working` is the full-size decode.
/// A PQ or HLG result of a gain map JPEG is made from its HDR rendition
/// instead of `working`, its base image (REQ-HDR-005).
pub fn encode_result_cached(
    source: &Source,
    working: &Working,
    output: &Output,
    cache: &SourceCache,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    let mut from_rendition = false;
    if source.encoding.gain_map {
        let resolved = encode::resolve(output, &source.encoding)?;
        // A gain map JPEG to a gain map JPEG keeps its own base image and
        // gain map, resized together (REQ-HDR-006), without decoding.
        if resolved.gain_map {
            return encode_gain_map(source, output, resolved).map_err(|e| damaged_or(source, e));
        }
        from_rendition = resolved.target.is_hdr();
    }
    let working = if from_rendition {
        if cache.rendition.get().is_none() {
            let r = gainmap::rendition(source).map_err(|e| damaged_or(source, e))?;
            let _ = cache.rendition.set(r);
        }
        cache.rendition.get().unwrap_or(working)
    } else {
        working
    };
    encode_with(&source.encoding, working, output, Some(source), || {
        if let Some(p) = cache.get() {
            return Ok(*p);
        }
        let p = peak::of_source(source, working)?;
        Ok(*cache.get_or_init(|| p))
    })
    .map_err(|e| damaged_or(source, e))
}

/// A gain map JPEG source's gain map JPEG result: the loaded image is
/// resized and cropped with its gain map by `thumbnail_image`, then saved
/// again at the output's quality with the source's own profile and gain map
/// metadata (REQ-HDR-006, REQ-SIZE-006).
fn encode_gain_map(
    source: &Source,
    output: &Output,
    resolved: Resolved,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    crate::init()?;
    let (w, h) = source.upright_size();
    let plan = sizing::plan(w as u32, h as u32, output.fit, output.anchor);
    let (pw, ph) = plan.size();
    encode::check_size(resolved.format, pw as i32, ph as i32)?;
    // The image carries the source's own fields: the preset starts from none
    // (REQ-META-001), on a fresh copy (D-1.6).
    let mut image = vips::copy(&sizing::thumbnail_gain_map(
        &source.image,
        &plan,
        output.anchor,
    )?)?;
    let meta = metadata::for_result(source, output, &resolved, plan.size())?;
    meta.apply(&mut image)?;
    let options = encode::saver_options_keep(&resolved, Some(meta.keep));
    let bytes = meta.finish(encode::save(&image, &options)?)?;
    Ok((bytes, resolved, plan.size()))
}

/// [`encode_result`] for any working image and encoding (the check's
/// references have no source file): the peak, when needed, is measured on
/// `working`.
pub fn encode_working(
    encoding: &Encoding,
    working: &Working,
    output: &Output,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    encode_with(encoding, working, output, None, || peak::measure(working))
}

fn encode_with(
    encoding: &Encoding,
    working: &Working,
    output: &Output,
    source: Option<&Source>,
    find_peak: impl FnOnce() -> Result<Peak>,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    crate::init()?;
    let resolved = encode::resolve(output, encoding)?;
    // The peak is of the full-size image, before resizing (REQ-HDR-003).
    let peak = match resolved.tone_map {
        Some(_) => Some(find_peak()?.value),
        None => None,
    };
    let plan = sizing::plan(
        working.width() as u32,
        working.height() as u32,
        output.fit,
        output.anchor,
    );
    let sized = sizing::apply(working, &plan)?;
    let mut image = encode::encode(&sized, &resolved, peak)?;
    // A result with a source carries the metadata its preset asks for
    // (REQ-META-001); one without (the check's references) only its colour.
    let meta = match source {
        Some(source) => {
            let meta = metadata::for_result(source, output, &resolved, plan.size())?;
            meta.apply(&mut image)?;
            Some(meta)
        }
        None => None,
    };
    let options = encode::saver_options_keep(&resolved, meta.as_ref().map(|m| m.keep));
    let mut bytes = encode::save(&image, &options)?;
    // A gain map JPEG gets its XMP from the core (REQ-META-008).
    if let Some(meta) = &meta {
        bytes = meta.finish(bytes)?;
    }
    Ok((bytes, resolved, plan.size()))
}

/// A libvips error while writing may come from a damaged source, whose
/// pixels are only decoded then (REQ-FMT-001).
fn damaged_or(source: &Source, e: Error) -> Error {
    match e {
        Error::Vips(msg) => match source.damage() {
            Some(reason) => Error::Damaged(reason),
            None => Error::Vips(msg),
        },
        e => e,
    }
}

/// Writes one result of `source` for `output` to `path`.
pub fn process_output(
    source: &Source,
    working: &Working,
    output: &Output,
    path: &Path,
) -> Result<Processed> {
    process_output_cached(source, working, output, path, &SourceCache::new())
}

/// [`process_output`] with a peak shared by the outputs of one source.
pub fn process_output_cached(
    source: &Source,
    working: &Working,
    output: &Output,
    path: &Path,
    cache: &SourceCache,
) -> Result<Processed> {
    let start = Instant::now();
    let (bytes, resolved, (width, height)) = encode_result_cached(source, working, output, cache)?;
    write_atomically(path, &bytes)?;
    Ok(Processed {
        path: path.to_path_buf(),
        width,
        height,
        bytes: bytes.len() as u64,
        resolved,
        elapsed: start.elapsed(),
    })
}

/// Processes a source with every output, writing the results into
/// `folder` (REQ-CLI-003's naming). One result per output, in order.
pub fn process(source: &Source, outputs: &[Output], folder: &Path) -> Vec<Result<Processed>> {
    let working = match source.decode() {
        Ok(w) => w,
        Err(e) => {
            return outputs.iter().map(|_| Err(clone_error(&e))).collect();
        }
    };
    let cache = SourceCache::new();
    outputs
        .iter()
        .map(|o| {
            let path = folder.join(result_name(source, o)?);
            process_output_cached(source, &working, o, &path, &cache)
        })
        .collect()
}

/// A copy of `e`, for each result of a source image that failed once:
/// `Error` isn't `Clone`, because `std::io::Error` isn't. An I/O error keeps
/// its kind and its message.
pub(crate) fn clone_error(e: &Error) -> Error {
    match e {
        Error::NotSupported(m) => Error::NotSupported(m.clone()),
        Error::Damaged(m) => Error::Damaged(m.clone()),
        Error::Setting {
            output,
            key,
            message,
        } => Error::Setting {
            output: output.clone(),
            key: key.clone(),
            message: message.clone(),
        },
        Error::Name(m) => Error::Name(m.clone()),
        Error::Profile(m) => Error::Profile(m.clone()),
        Error::TooLarge {
            format,
            width,
            height,
            limit,
        } => Error::TooLarge {
            format,
            width: *width,
            height: *height,
            limit: *limit,
        },
        Error::NotImplemented(m) => Error::NotImplemented(m.clone()),
        Error::Vips(m) => Error::Vips(m.clone()),
        Error::Io { path, source } => Error::Io {
            path: path.clone(),
            source: std::io::Error::new(source.kind(), source.to_string()),
        },
    }
}

/// Writes `bytes` to a temporary file next to `path`, then renames it.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let io = |e: std::io::Error| Error::Io {
        path: path.display().to_string(),
        source: e,
    };
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(e));
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io(e)
    })
}
