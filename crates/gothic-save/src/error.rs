use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to read save file: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid or unsupported save format: {0}")]
    InvalidFormat(String),

    #[error("Oodle library not found; set OODLE_LIB or place liboo2corelinux64.so.9 in ./ or ~/.config/gothic-save/")]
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
}