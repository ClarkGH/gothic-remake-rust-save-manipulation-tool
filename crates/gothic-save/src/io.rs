use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use crate::Result;
use crate::error::Error;

/// Reads at most `limit` bytes, refusing larger files before and during the read.
pub fn read_capped(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let too_big = |len: u64| {
        Error::InvalidFormat(format!(
            "{} is {len} bytes; the limit is {limit}",
            path.display()
        ))
    };
    let len = fs::metadata(path)?.len();
    if len > limit as u64 {
        return Err(too_big(len));
    }
    let mut data = Vec::with_capacity(len as usize);
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(too_big(data.len() as u64));
    }
    Ok(data)
}

/// Writes `bytes` to a temp file beside `path`, then renames it into place, so a
/// failure never leaves a half-written file. Refuses symlinks, and existing files
/// unless `force`.
pub fn write_new(path: &Path, bytes: &[u8], force: bool) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(Error::Output(format!(
                "{} is a symlink; refusing to write through it",
                path.display()
            )));
        }
        Ok(m) if m.is_dir() => {
            return Err(Error::Output(format!("{} is a directory", path.display())));
        }
        Ok(_) if !force => {
            return Err(Error::Output(format!(
                "{} already exists; pass --force to overwrite",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }

    let name = path
        .file_name()
        .ok_or_else(|| Error::Output(format!("{} is not a file path", path.display())))?;
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));

    // create_new fails on any existing entry, symlinks included, so it never clobbers.
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gothic-save-io-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entries(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn writes_new_file_and_leaves_no_temp() {
        let dir = scratch("new");
        let out = dir.join("a.sav");
        write_new(&out, b"data", false).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"data");
        assert_eq!(entries(&dir), 1);
    }

    #[test]
    fn refuses_existing_file_without_force() {
        let dir = scratch("exists");
        let out = dir.join("a.sav");
        fs::write(&out, b"old").unwrap();
        assert!(
            write_new(&out, b"new", false)
                .unwrap_err()
                .to_string()
                .contains("--force")
        );
        assert_eq!(fs::read(&out).unwrap(), b"old");
        write_new(&out, b"new", true).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"new");
        assert_eq!(entries(&dir), 1);
    }

    #[test]
    fn refuses_symlink_even_with_force() {
        let dir = scratch("link");
        let target = dir.join("target");
        fs::write(&target, b"keep").unwrap();
        let link = dir.join("out.sav");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(
            write_new(&link, b"x", true)
                .unwrap_err()
                .to_string()
                .contains("symlink")
        );
        assert_eq!(fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn read_capped_refuses_large_files() {
        let dir = scratch("cap");
        let f = dir.join("big");
        fs::write(&f, [0u8; 11]).unwrap();
        assert!(read_capped(&f, 10).is_err());
        assert_eq!(read_capped(&f, 11).unwrap().len(), 11);
    }
}
