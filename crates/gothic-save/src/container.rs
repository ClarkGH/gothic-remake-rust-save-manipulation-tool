pub const CHUNK: usize = 0x20_000;              // 128 KiB — same as CHUNK_SIZE in limits.rs
pub const MAGIC_NUMBER: [u8; 4] = [0xc1, 0x83, 0x2a, 0x9e]; // "Oodle"

pub struct Container {
    /// Full original container data bytes
    data: Vec<u8>,

    /// Byte offset of the ASCII "Oodle" marker
    oo_str: usize,

    /// Total uncompressed size from header
    total: i64,

    /// Byte offset where the chunk table starts
    rec0: usize,

    /// *compressed* and *uncompressed* sizes per chunk
    recs: Vec<(i64, i64)>,

    /// Byte offset where the compressed chunks start
    data_start: usize,

    /// Start of trailer first byte
    data_end: usize,
}