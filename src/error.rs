//! The core's errors. Each says what went wrong in the glossary's terms, so
//! that the CLI (and later the app) can show it as it is.

/// Why a source image or an output failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file isn't one of the supported formats (REQ-FMT-001). The text
    /// names the format when the core can tell it from the file's signature.
    #[error("not supported: {0}")]
    NotSupported(String),

    /// The file is a supported format but can't be decoded: truncated or
    /// otherwise damaged (REQ-FMT-001). The text is the decoder's reason.
    #[error("damaged: {0}")]
    Damaged(String),

    /// An output setting is unknown, missing or outside its range
    /// (REQ-FMT-008, REQ-SIZE-001, REQ-CLI-002).
    #[error("output \"{output}\": {key}: {message}")]
    Setting {
        output: String,
        key: String,
        message: String,
    },

    /// A profile name, an output name or a file name pattern breaks a rule
    /// of REQ-PROF-002 or REQ-BATCH-002. The text names the rule.
    #[error("{0}")]
    Name(String),

    /// A change a profile's rules don't allow (REQ-PROF-002, 003); the text
    /// says why.
    #[error("{0}")]
    Profile(String),

    /// The result would be larger than its format allows (REQ-FMT-005).
    #[error("the result is {width}×{height}, but {format} allows at most {limit} pixels on a side")]
    TooLarge {
        format: &'static str,
        width: i32,
        height: i32,
        limit: i32,
    },

    /// A conversion that a later part of the core adds.
    #[error("not implemented yet: {0}")]
    NotImplemented(String),

    /// libvips failed; the text is its error message.
    #[error("libvips: {0}")]
    Vips(String),

    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}

impl Error {
    pub(crate) fn setting(output: &str, key: &str, message: impl Into<String>) -> Error {
        Error::Setting {
            output: output.to_string(),
            key: key.to_string(),
            message: message.into(),
        }
    }
}

impl From<rs_vips::error::Error> for Error {
    fn from(e: rs_vips::error::Error) -> Self {
        Error::Vips(crate::vips::take_error(&e.to_string()))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
