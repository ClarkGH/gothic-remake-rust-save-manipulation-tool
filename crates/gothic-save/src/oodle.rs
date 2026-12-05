use std::ffi::c_void;
use std::path::{Path, PathBuf};

use libloading::Library;

use crate::Result;
use crate::error::Error;
use crate::limits::CHUNK_SIZE;

const KRAKEN: i32 = 8;
const LEVEL_NORMAL: i32 = 4;
const LIB_NAME: &str = "liboo2corelinux64.so.9";

type DecompressFn = unsafe extern "C" fn(
    comp_buf: *const u8,
    comp_len: isize,
    raw_buf: *mut u8,
    raw_len: isize,
    fuzz_safe: i32,
    check_crc: i32,
    verbosity: i32,
    dec_buf: *mut c_void,
    dec_buf_size: isize,
    fp_callback: *mut c_void,
    callback_user_data: *mut c_void,
    decoder_memory: *mut c_void,
    thread_phase: isize,
    thread_module: i32,
) -> isize;

type CompressFn = unsafe extern "C" fn(
    compressor: i32,
    raw_buf: *const u8,
    raw_len: isize,
    comp_buf: *mut u8,
    level: i32,
    p1: *mut c_void,
    p2: *mut c_void,
    p3: *mut c_void,
    p4: *mut c_void,
    thread_module: isize,
) -> isize;

fn resolve_library_path() -> Result<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(path) = std::env::var("OODLE_LIB") {
        candidates.push(PathBuf::from(path));
    }

    if let Some(config_dir) = dirs_config_path() {
        candidates.push(config_dir.join(LIB_NAME));
    }

    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(Error::OodleNotFound)
}

fn dirs_config_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("gothic-save"))
}

/// Safety: `decompress` and `compress` are only called while `_lib` is alive.
pub struct Oodle {
    _lib: Library,
    decompress_fn: DecompressFn,
    compress_fn: CompressFn,
    path: PathBuf,
}

impl Oodle {
    /// The library `load` would open, canonicalized. Does not load it.
    pub fn locate() -> Result<PathBuf> {
        Ok(std::fs::canonicalize(resolve_library_path()?)?)
    }

    pub fn load() -> Result<Self> {
        let path = resolve_library_path()?;
        Self::load_from_path(&path)
    }

    fn load_from_path(path: &Path) -> Result<Self> {
        let canonical = std::fs::canonicalize(path)?;

        // SAFETY: Path from resolve_library_path only; trusted Oodle .so
        let lib = unsafe { Library::new(&canonical) }.map_err(|source| Error::OodleLoad {
            path: canonical.display().to_string(),
            source,
        })?;

        let decompress_fn = unsafe {
            *lib.get::<DecompressFn>(b"OodleLZ_Decompress\0")
                .map_err(|source| Error::OodleLoad {
                    path: canonical.display().to_string(),
                    source,
                })?
        };

        let compress_fn = unsafe {
            *lib.get::<CompressFn>(b"OodleLZ_Compress\0")
                .map_err(|source| Error::OodleLoad {
                    path: canonical.display().to_string(),
                    source,
                })?
        };

        Ok(Self {
            _lib: lib,
            decompress_fn,
            compress_fn,
            path: canonical,
        })
    }

    pub fn library_path(&self) -> &Path {
        &self.path
    }

    pub fn decompress(&self, compressed: &[u8], uncompressed_len: usize) -> Result<Vec<u8>> {
        if uncompressed_len > CHUNK_SIZE {
            return Err(Error::InvalidFormat(format!(
                "chunk uncompressed size {uncompressed_len} exceeds {CHUNK_SIZE}"
            )));
        }
        if compressed.is_empty() {
            return Err(Error::InvalidFormat("empty compressed chunk".into()));
        }

        // Kraken may write slightly past raw_len; Python pads by 64 too.
        let mut out = vec![0u8; uncompressed_len + 64];

        let got = unsafe {
            (self.decompress_fn)(
                compressed.as_ptr(),
                compressed.len() as isize,
                out.as_mut_ptr(),
                uncompressed_len as isize,
                1, // fuzz_safe
                0, // check_crc
                0, // verbosity
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                3, // thread_module
            )
        };

        if got != uncompressed_len as isize {
            return Err(Error::OodleDecompress {
                got,
                expected: uncompressed_len,
            });
        }

        out.truncate(uncompressed_len);
        Ok(out)
    }

    pub fn compress(&self, raw: &[u8]) -> Result<Vec<u8>> {
        if raw.is_empty() {
            return Err(Error::InvalidFormat("empty raw chunk".into()));
        }
        if raw.len() > CHUNK_SIZE {
            return Err(Error::InvalidFormat(format!(
                "chunk raw size {} exceeds {CHUNK_SIZE}",
                raw.len()
            )));
        }

        let cap = raw.len() + 0x10_000;
        let mut out = vec![0u8; cap];

        let n = unsafe {
            (self.compress_fn)(
                KRAKEN,
                raw.as_ptr(),
                raw.len() as isize,
                out.as_mut_ptr(),
                LEVEL_NORMAL,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };

        if n <= 0 {
            return Err(Error::OodleCompress);
        }

        out.truncate(n as usize);

        Ok(out)
    }
}
