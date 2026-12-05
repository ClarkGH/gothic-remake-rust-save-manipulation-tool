//! Needs the Oodle library (OODLE_LIB or ~/.config/gothic-save/); each test skips without it.

use std::path::PathBuf;

use gothic_save::{Container, Error, Oodle};

const CHUNK: usize = 0x20_000;
const MAGIC: [u8; 4] = [0xc1, 0x83, 0x2a, 0x9e];

fn oodle() -> Option<Oodle> {
    match Oodle::load() {
        Ok(o) => Some(o),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

/// Minimal container with one placeholder chunk; `rebuild` replaces the chunks wholesale.
fn shell(trailer: &[u8]) -> Container {
    let total: i64 = 100;
    let mut d = b"GSAV\0\0\0\0\0".to_vec();
    d.extend_from_slice(&total.to_le_bytes());
    d.extend_from_slice(&[0; 4]);
    d.extend_from_slice(b"Oodle\0");
    d.extend_from_slice(&MAGIC);
    d.extend_from_slice(&1i64.to_le_bytes());
    d.extend_from_slice(&total.to_le_bytes());
    d.extend_from_slice(&1i64.to_le_bytes());
    d.extend_from_slice(&total.to_le_bytes());
    d.push(0);
    d.extend_from_slice(trailer);
    Container::parse(&d).expect("shell parses")
}

/// Compressible but not trivially repetitive.
fn payload(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| ((i / 7) % 251) as u8 ^ ((i % 13) as u8))
        .collect()
}

fn noise(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

#[test]
fn rebuild_round_trips_multi_chunk_payload() {
    let Some(oodle) = oodle() else { return };
    let data = payload(CHUNK * 2 + 1234);

    let rebuilt = shell(b"TRAILER").rebuild(&oodle, &data).unwrap();
    let c = Container::parse(&rebuilt).unwrap();

    assert_eq!(c.total(), data.len());
    assert_eq!(c.chunk_count(), 3);
    assert_eq!(c.trailer(), b"TRAILER");
    assert_eq!(c.decompress_payload(&oodle).unwrap(), data);
}

#[test]
fn rebuild_handles_length_change() {
    let Some(oodle) = oodle() else { return };
    let shell = shell(b"T");

    let first = Container::parse(&shell.rebuild(&oodle, &payload(5000)).unwrap()).unwrap();
    let longer = payload(9000);
    let second = Container::parse(&first.rebuild(&oodle, &longer).unwrap()).unwrap();

    assert_eq!(second.total(), 9000);
    assert_eq!(second.decompress_payload(&oodle).unwrap(), longer);
}

#[test]
fn rebuild_refuses_incompressible_chunk() {
    let Some(oodle) = oodle() else { return };
    let err = shell(b"").rebuild(&oodle, &noise(4096)).unwrap_err();
    assert!(matches!(err, Error::Rebuild(_)), "got {err}");
}

#[test]
fn rebuild_refuses_empty_payload() {
    let Some(oodle) = oodle() else { return };
    let err = shell(b"").rebuild(&oodle, &[]).unwrap_err();
    assert!(matches!(err, Error::Rebuild(_)), "got {err}");
}

#[test]
fn decompress_rejects_corrupt_chunk() {
    let Some(oodle) = oodle() else { return };
    let data = payload(5000);
    let mut rebuilt = shell(b"").rebuild(&oodle, &data).unwrap();
    let c = Container::parse(&rebuilt).unwrap();
    let start = rebuilt.len() - c.trailer().len() - 10;
    for b in &mut rebuilt[start..start + 10] {
        *b ^= 0xa5;
    }
    let corrupt = Container::parse(&rebuilt).unwrap();
    // check_crc is off, so Oodle may decode garbage of the right length instead of failing.
    if let Ok(out) = corrupt.decompress_payload(&oodle) {
        assert_ne!(out, data);
    }
}

/// Real saves in tests/fixtures/ (gitignored). Skips when there are none.
#[test]
fn real_saves_round_trip() {
    let Some(oodle) = oodle() else { return };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipping: no {}", dir.display());
        return;
    };

    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "sav") {
            continue;
        }
        let original = Container::from_path(&path).unwrap();
        let data = original.decompress_payload(&oodle).unwrap();
        let rebuilt = Container::parse(&original.rebuild(&oodle, &data).unwrap()).unwrap();
        assert_eq!(
            rebuilt.decompress_payload(&oodle).unwrap(),
            data,
            "{}",
            path.display()
        );
        assert_eq!(rebuilt.trailer(), original.trailer(), "{}", path.display());
    }
}

/// Exporting a real save and packing it back unchanged must reproduce the same payload.
#[test]
fn real_saves_export_and_pack_unchanged() {
    let Some(oodle) = oodle() else { return };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };

    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "sav") {
            continue;
        }
        let save = std::fs::read(&path).unwrap();
        let text = gothic_save::export(&save, "fixture.sav", &oodle).unwrap();
        let packed =
            gothic_save::pack(&save, &text, gothic_save::PackOptions::default(), &oodle).unwrap();
        assert!(packed.changes.is_empty(), "{}", path.display());
        let before = Container::parse(&save)
            .unwrap()
            .decompress_payload(&oodle)
            .unwrap();
        let after = Container::parse(&packed.save)
            .unwrap()
            .decompress_payload(&oodle)
            .unwrap();
        assert!(before == after, "{}", path.display());
    }
}
