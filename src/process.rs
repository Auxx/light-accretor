//! Processing a source image with outputs: decode once, then per output
//! resize, encode and write the result (the pipeline of the architecture
//! decisions). A result is written to a temporary file next to its place
//! and renamed when it's complete, so that a failure never leaves a
//! partial result.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::encode::{self, Resolved};
use crate::settings::Output;
use crate::sizing;
use crate::source::{Encoding, Source, Working};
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

/// The result's file name: `<source name without extension>-<output
/// name>.<extension>` (REQ-CLI-003).
pub fn result_name(source: &Path, output: &Output) -> String {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{stem}-{}.{}", output.name, output.format.extension())
}

/// Encodes one result of a source in memory: resolves the output against
/// the source's encoding, resizes, encodes and saves. Returns the file's
/// bytes.
pub fn encode_result(
    source: &Source,
    working: &Working,
    output: &Output,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    encode_working(&source.encoding, working, output).map_err(|e| damaged_or(source, e))
}

/// [`encode_result`] for any working image and encoding (the check's
/// references have no source file).
pub fn encode_working(
    encoding: &Encoding,
    working: &Working,
    output: &Output,
) -> Result<(Vec<u8>, Resolved, (u32, u32))> {
    crate::init()?;
    let resolved = encode::resolve(output, encoding)?;
    let plan = sizing::plan(
        working.width() as u32,
        working.height() as u32,
        output.fit,
        output.anchor,
    );
    let sized = sizing::apply(working, &plan)?;
    let image = encode::encode(&sized, &resolved)?;
    let options = encode::saver_options(&resolved);
    let bytes = encode::save(&image, &options)?;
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
    let start = Instant::now();
    let (bytes, resolved, (width, height)) = encode_result(source, working, output)?;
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
            let msg = e.to_string();
            return outputs.iter().map(|_| Err(clone_error(&e, &msg))).collect();
        }
    };
    outputs
        .iter()
        .map(|o| {
            let path = folder.join(result_name(&source.path, o));
            process_output(source, &working, o, &path)
        })
        .collect()
}

fn clone_error(e: &Error, msg: &str) -> Error {
    match e {
        Error::NotSupported(m) => Error::NotSupported(m.clone()),
        Error::Damaged(m) => Error::Damaged(m.clone()),
        Error::NotImplemented(m) => Error::NotImplemented(m.clone()),
        _ => Error::Vips(msg.to_string()),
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
