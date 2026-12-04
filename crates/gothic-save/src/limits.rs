pub const MAX_DECOMPRESSED_CHUNK: usize = 0x20_000; // 128 KiB per chunk
pub const CHUNK_SIZE: usize = MAX_DECOMPRESSED_CHUNK;
pub const MAX_DECOMPRESSED_PAYLOAD: usize = 64 * 1024 * 1024; // tune as needed
pub const MAX_COMPRESSED_PAYLOAD: usize = 16 * 1024 * 1024; // 16 MiB
