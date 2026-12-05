use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid or unsupported save format: {0}")]
    InvalidFormat(String),

    #[error(
        "Oodle library not found; set OODLE_LIB or place liboo2corelinux64.so.9 in ~/.config/gothic-save/"
    )]
    OodleNotFound,

    #[error("failed to load Oodle library at {path}: {source}")]
    OodleLoad {
        path: String,
        #[source]
        source: libloading::Error,
    },

    #[error("OodleLZ_Decompress returned {got}, expected {expected}")]
    OodleDecompress { got: isize, expected: usize },

    #[error("OodleLZ_Compress failed")]
    OodleCompress,

    #[error("decompressed size {size} exceeds limit {limit}")]
    DecompressedTooLarge { size: usize, limit: usize },

    #[error("failed to rebuild save: {0}")]
    Rebuild(String),

    #[error("edit file: {0}")]
    Sidecar(String),

    #[error(
        "edit file was exported from a different save (expected sha256 {expected}, got {actual}); \
         pass --ignore-source-hash to apply it anyway"
    )]
    SourceHashMismatch { expected: String, actual: String },

    #[error("{0}")]
    Edit(String),

    #[error("{0}")]
    Output(String),

    #[error("{stage}: {inner}")]
    Stage {
        stage: &'static str,
        inner: Box<Error>,
    },
}

pub(crate) trait StageExt<T> {
    fn stage(self, stage: &'static str) -> Result<T, Error>;
}

impl<T> StageExt<T> for Result<T, Error> {
    fn stage(self, stage: &'static str) -> Result<T, Error> {
        self.map_err(|e| Error::Stage {
            stage,
            inner: Box::new(e),
        })
    }
}
