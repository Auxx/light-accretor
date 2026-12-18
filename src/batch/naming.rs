//! Names and folders of results (REQ-BATCH-002, REQ-BATCH-003): an output's
//! file name pattern and folder, applied to a source image. Only paths are
//! worked out here; creating folders belongs to the run.

use std::path::{Path, PathBuf};

use crate::settings::{self, Output};
use crate::sizing;
use crate::{Error, Result};

/// The longest result's file name, in bytes (REQ-BATCH-002): the 255 that file
/// systems accept, less the `.part` of the temporary file (REQ-BATCH-005).
const MAX_NAME_BYTES: usize = 255 - ".part".len();

/// The result's file name, with its extension, for a source image of upright
/// size `size` (REQ-BATCH-002). `{width}` and `{height}` are the result's
/// size, which REQ-SIZE-002 gives.
pub fn file_name(source: &Path, size: (u32, u32), output: &Output) -> Result<String> {
    settings::check_pattern(&output.pattern)?;
    let (width, height) = sizing::plan(size.0, size.1, output.fit, output.anchor).size();
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    // One pass, so that a `{` in the source's name isn't read as a token.
    let mut base = String::new();
    let mut rest = output.pattern.as_str();
    while let Some(open) = rest.find('{') {
        base.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        // `check_pattern` guarantees a closing brace.
        let close = after.find('}').unwrap_or(after.len());
        match &after[..close] {
            "name" => base.push_str(&stem),
            "output" => base.push_str(&output.name),
            "width" => base.push_str(&width.to_string()),
            "height" => base.push_str(&height.to_string()),
            _ => {}
        }
        rest = after.get(close + 1..).unwrap_or("");
    }
    base.push_str(rest);

    let name = format!("{base}.{}", output.format.extension());
    let shown = name.as_str();
    if base.is_empty() {
        return Err(Error::Name(format!(
            "{shown:?}: the file name is empty before its extension"
        )));
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(Error::Name(format!(
            "{shown:?}: the file name is {} bytes, more than the {MAX_NAME_BYTES} a file name may have",
            name.len()
        )));
    }
    if base.ends_with(['.', ' ']) {
        return Err(Error::Name(format!(
            "{shown:?}: a file name may not end with a dot or a space"
        )));
    }
    Ok(name)
}

/// The result's path for a source image of upright size `size`
/// (REQ-BATCH-002, REQ-BATCH-003): the output's folder, relative to the
/// source image's own folder or absolute, and the file name.
pub fn result_path(source: &Path, size: (u32, u32), output: &Output) -> Result<PathBuf> {
    let name = file_name(source, size, output)?;
    let own = source.parent().unwrap_or_else(|| Path::new(""));
    let folder = if output.folder.is_empty() {
        own.to_path_buf()
    } else {
        // `join` keeps an absolute folder and appends a relative one.
        own.join(&output.folder)
    };
    Ok(folder.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::samples_dir;
    use crate::settings::{Fit, Format};
    use crate::source::Source;

    fn thumb() -> Output {
        let mut o = Output::new("thumb", Format::Avif);
        o.fit = Fit::LongEdge(1000);
        o
    }

    fn upright(file: &str) -> (u32, u32) {
        crate::init().expect("libvips starts");
        let s = Source::open(&samples_dir().join(file)).expect("the sample opens");
        let (w, h) = s.upright_size();
        (w as u32, h as u32)
    }

    fn with_pattern(pattern: &str) -> Output {
        let mut o = thumb();
        o.pattern = pattern.to_string();
        o
    }

    #[test]
    fn ac_batch_002_1_default_pattern_gives_name_and_output() {
        let size = upright("fh.png");
        let name = file_name(Path::new("fh.png"), size, &thumb()).unwrap();
        assert_eq!(name, "fh-thumb.avif");
    }

    #[test]
    fn ac_batch_002_1_size_tokens_give_the_results_size() {
        let size = upright("fh.png");
        let o = with_pattern("{name}_{width}x{height}");
        assert_eq!(
            file_name(Path::new("fh.png"), size, &o).unwrap(),
            "fh_1000x563.avif"
        );
    }

    #[test]
    fn ac_batch_002_1_pattern_with_a_slash_is_an_error() {
        let size = upright("fh.png");
        let o = with_pattern("{output}/{name}_{width}x{height}");
        assert!(matches!(
            file_name(Path::new("fh.png"), size, &o),
            Err(Error::Name(_))
        ));
        assert!(matches!(
            result_path(Path::new("fh.png"), size, &o),
            Err(Error::Name(_))
        ));
    }

    #[test]
    fn ac_batch_002_2_size_tokens_are_the_upright_size() {
        let size = upright("generated/android2-rotated.jpg");
        let o = with_pattern("{width}x{height}");
        assert_eq!(
            file_name(Path::new("android2-rotated.jpg"), size, &o).unwrap(),
            "1000x753.avif"
        );
    }

    #[test]
    fn ac_batch_002_4_name_keeps_the_dots_but_the_last_extension() {
        let o = with_pattern("{name}");
        assert_eq!(
            file_name(Path::new("photo.final.png"), (100, 100), &o).unwrap(),
            "photo.final.avif"
        );
    }

    #[test]
    fn ac_batch_002_name_over_250_bytes_is_an_error() {
        let o = with_pattern("{name}");
        // 246 + ".avif" is 251 bytes: with ".part", 256.
        let long = format!("{}.png", "a".repeat(246));
        let e = file_name(Path::new(&long), (100, 100), &o).unwrap_err();
        assert!(matches!(e, Error::Name(_)), "{e}");
        // 245 + ".avif" is exactly 250 bytes: with ".part", 255.
        let ok = format!("{}.png", "a".repeat(245));
        assert_eq!(
            file_name(Path::new(&ok), (100, 100), &o).unwrap().len(),
            250
        );
    }

    #[test]
    fn ac_batch_002_length_counts_bytes_not_characters() {
        let o = with_pattern("{name}");
        // 2 bytes each: 126 × 2 + ".avif" = 257 bytes, 131 characters.
        let long = format!("{}.png", "é".repeat(126));
        assert!(matches!(
            file_name(Path::new(&long), (100, 100), &o),
            Err(Error::Name(_))
        ));
    }

    #[test]
    fn ac_batch_002_name_ending_with_a_dot_or_a_space_is_an_error() {
        let o = with_pattern("{name}");
        for source in ["photo..png", "photo .png"] {
            let e = file_name(Path::new(source), (100, 100), &o).unwrap_err();
            assert!(matches!(e, Error::Name(_)), "{source}: {e}");
        }
        let o = with_pattern("{name}.");
        assert!(file_name(Path::new("photo.png"), (100, 100), &o).is_err());
        let o = with_pattern("{name} ");
        assert!(file_name(Path::new("photo.png"), (100, 100), &o).is_err());
    }

    #[test]
    fn ac_batch_002_empty_name_is_an_error() {
        let o = with_pattern("{name}");
        let e = file_name(Path::new(".png"), (100, 100), &o);
        // ".png" is a file name without an extension: its stem is ".png".
        assert!(e.is_ok(), "{e:?}");
        let e = file_name(Path::new(""), (100, 100), &o).unwrap_err();
        assert!(matches!(e, Error::Name(_)), "{e}");
    }

    #[test]
    fn ac_batch_002_a_name_is_not_expanded_again() {
        let o = with_pattern("{name}");
        assert_eq!(
            file_name(Path::new("{width}.png"), (100, 100), &o).unwrap(),
            "{width}.avif"
        );
    }

    #[test]
    fn ac_batch_003_1_relative_folder_is_relative_to_the_sources_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("a").join("fh.png");
        let mut o = thumb();
        o.folder = "web/thumbs".to_string();
        let path = result_path(&source, upright("fh.png"), &o).unwrap();
        assert_eq!(
            path,
            tmp.path()
                .join("a")
                .join("web/thumbs")
                .join("fh-thumb.avif")
        );
    }

    #[test]
    fn ac_batch_003_1_relative_folder_may_go_up() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("a").join("fh.png");
        let mut o = thumb();
        o.folder = "../export".to_string();
        let path = result_path(&source, (100, 100), &o).unwrap();
        assert_eq!(
            path,
            tmp.path().join("a").join("../export").join("fh-thumb.avif")
        );
    }

    #[test]
    fn ac_batch_003_2_empty_folder_is_the_sources_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("a").join("fh.png");
        let path = result_path(&source, upright("fh.png"), &thumb()).unwrap();
        assert_eq!(path, tmp.path().join("a").join("fh-thumb.avif"));
    }

    #[test]
    fn ac_batch_003_3_absolute_folder_is_the_same_for_every_source() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        let mut o = thumb();
        o.folder = out.to_string_lossy().into_owned();
        let a = result_path(&tmp.path().join("a").join("fh.png"), (100, 100), &o).unwrap();
        let b = result_path(&tmp.path().join("b").join("fh.png"), (100, 100), &o).unwrap();
        assert_eq!(a, out.join("fh-thumb.avif"));
        assert_eq!(b, out.join("fh-thumb.avif"));
    }
}
