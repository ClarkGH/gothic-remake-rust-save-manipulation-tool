pub const MAX_DECOMPRESSED_CHUNK: usize = 0x20_000; // 128 KiB per chunk
pub const CHUNK_SIZE: usize = MAX_DECOMPRESSED_CHUNK;
// About 4x the first real save measured (G1R-007: 2 MB compressed, 100 MiB uncompressed).
pub const MAX_DECOMPRESSED_PAYLOAD: usize = 400 * 1024 * 1024;
pub const MAX_COMPRESSED_PAYLOAD: usize = 16 * 1024 * 1024; // 16 MiB
pub const MAX_SIDECAR_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_SECTION_ENTRIES: usize = 100_000;
