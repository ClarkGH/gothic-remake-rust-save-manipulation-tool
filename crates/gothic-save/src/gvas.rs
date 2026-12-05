//! Tagged-property reader for the decompressed payload. Port of the "structural reader"
//! in upstream `g1r.py`; stricter than Python: out-of-range reads are errors, not short slices.

use crate::Result;
use crate::error::Error;

/// A real save nests type parameters a few levels deep; this only stops crafted input.
const MAX_TYPE_DEPTH: usize = 32;

const SCALARS: &[&str] = &[
    "IntProperty",
    "Int64Property",
    "Int32Property",
    "UInt32Property",
    "UInt64Property",
    "Int16Property",
    "UInt16Property",
    "Int8Property",
    "ByteProperty",
    "FloatProperty",
    "DoubleProperty",
    "StrProperty",
    "NameProperty",
    "ObjectProperty",
    "SoftObjectProperty",
    "EnumProperty",
    "TextProperty",
];

const CONTAINERS: &[&str] = &[
    "StructProperty",
    "MapProperty",
    "ArrayProperty",
    "SetProperty",
];

fn bad(msg: impl Into<String>) -> Error {
    Error::InvalidFormat(msg.into())
}

pub(crate) fn read_i32(b: &[u8], o: usize) -> Result<i32> {
    let end = o.checked_add(4).ok_or_else(|| bad("i32 offset overflow"))?;
    let bytes = b
        .get(o..end)
        .ok_or_else(|| bad(format!("i32 read out of bounds at {o}")))?;
    let arr: [u8; 4] = bytes
        .try_into()
        .map_err(|_| bad("invalid i32 byte width"))?;
    Ok(i32::from_le_bytes(arr))
}

/// Returns (data byte length, is UTF-16) for the FString whose length prefix is at `o`.
fn fstr_span(b: &[u8], o: usize) -> Result<(usize, bool)> {
    let n = read_i32(b, o)?;
    if n >= 0 {
        return Ok((n as usize, false));
    }
    let chars = n
        .checked_neg()
        .ok_or_else(|| bad(format!("FString length i32::MIN at {o}")))?;
    Ok((chars as usize * 2, true))
}

pub(crate) fn fstr_end(b: &[u8], o: usize) -> Result<usize> {
    let (len, _) = fstr_span(b, o)?;
    let end = o + 4 + len;
    if end > b.len() {
        return Err(bad(format!("FString at {o} runs past end of payload")));
    }
    Ok(end)
}

pub(crate) fn fstr(b: &[u8], o: usize) -> Result<(String, usize)> {
    let (_, wide) = fstr_span(b, o)?;
    let end = fstr_end(b, o)?;
    let raw = &b[o + 4..end];

    let s = if wide {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units[..units.len().saturating_sub(1)])
    } else {
        let keep = raw.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
        String::from_utf8_lossy(&raw[..keep]).into_owned()
    };
    Ok((s, end))
}

/// Type name plus its nested type parameters; returns (name, offset past them).
pub(crate) fn typename(b: &[u8], o: usize) -> Result<(String, usize)> {
    typename_at(b, o, 0)
}

fn typename_at(b: &[u8], o: usize, depth: usize) -> Result<(String, usize)> {
    if depth >= MAX_TYPE_DEPTH {
        return Err(bad(format!(
            "type parameters nested deeper than {MAX_TYPE_DEPTH} at {o}"
        )));
    }
    let (name, mut o) = fstr(b, o)?;
    let nparam = read_i32(b, o)?;
    let nparam = usize::try_from(nparam)
        .map_err(|_| bad(format!("negative type parameter count at {o}")))?;
    o += 4;
    for _ in 0..nparam {
        (_, o) = typename_at(b, o, depth + 1)?;
    }
    Ok((name, o))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TypeName {
    pub name: String,
    pub params: Vec<TypeName>,
}

impl TypeName {
    pub fn first_param_is(&self, name: &str) -> bool {
        self.params.first().is_some_and(|p| p.name == name)
    }
}

/// Like `typename`, but keeps the nested parameters.
pub(crate) fn typename_tree(b: &[u8], o: usize) -> Result<(TypeName, usize)> {
    typename_tree_at(b, o, 0)
}

fn typename_tree_at(b: &[u8], o: usize, depth: usize) -> Result<(TypeName, usize)> {
    if depth >= MAX_TYPE_DEPTH {
        return Err(bad(format!(
            "type parameters nested deeper than {MAX_TYPE_DEPTH} at {o}"
        )));
    }
    let (name, mut o) = fstr(b, o)?;
    let nparam = read_i32(b, o)?;
    let nparam = usize::try_from(nparam)
        .map_err(|_| bad(format!("negative type parameter count at {o}")))?;
    o += 4;
    let mut params = Vec::new();
    for _ in 0..nparam {
        let (p, next) = typename_tree_at(b, o, depth + 1)?;
        params.push(p);
        o = next;
    }
    Ok((TypeName { name, params }, o))
}

pub(crate) fn read_f32(b: &[u8], o: usize) -> Result<f32> {
    Ok(f32::from_bits(read_i32(b, o)? as u32))
}

pub(crate) fn write_i32(b: &mut [u8], o: usize, v: i32) -> Result<()> {
    let end = o.checked_add(4).ok_or_else(|| bad("i32 offset overflow"))?;
    b.get_mut(o..end)
        .ok_or_else(|| bad(format!("i32 write out of bounds at {o}")))?
        .copy_from_slice(&v.to_le_bytes());
    Ok(())
}

pub(crate) fn write_f32(b: &mut [u8], o: usize, v: f32) -> Result<()> {
    write_i32(b, o, v.to_bits() as i32)
}

/// UTF-8 FString encoding, as Python's `_fstring_bytes`.
pub(crate) fn fstring_bytes(s: &str) -> Vec<u8> {
    let mut v = ((s.len() + 1) as i32).to_le_bytes().to_vec();
    v.extend_from_slice(s.as_bytes());
    v.push(0);
    v
}

/// First `needle` wholly inside `b[from..to]`, like Python's `bytes.find(needle, from, to)`.
pub(crate) fn find(b: &[u8], needle: &[u8], from: usize, to: usize) -> Option<usize> {
    let to = to.min(b.len());
    b.get(from..to)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| from + i)
}

/// Non-overlapping matches, like Python's `re.finditer` on a literal pattern.
pub(crate) fn find_all(b: &[u8], needle: &[u8], from: usize, to: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut o = from;
    while let Some(i) = find(b, needle, o, to) {
        out.push(i);
        o = i + needle.len();
    }
    out
}

/// Given offset `o` at the i32 size field, returns (value start, value end, size).
pub(crate) fn value_end(b: &[u8], o: usize, root: &str) -> Result<(usize, usize, usize)> {
    let size = read_i32(b, o)?;
    let size = usize::try_from(size).map_err(|_| bad(format!("negative property size at {o}")))?;
    let body = o + 4;

    let (vstart, vend) = if root == "BoolProperty" {
        // size is 0; a single value byte follows, with no guid flag.
        (body, body + 1)
    } else if SCALARS.contains(&root) || CONTAINERS.contains(&root) {
        (body + 1, body + 1 + size)
    } else {
        return Err(bad(format!("unknown property type {root:?} at {o}")));
    };

    if vend > b.len() {
        return Err(bad(format!("{root} value at {o} runs past end of payload")));
    }
    Ok((vstart, vend, size))
}

/// Skips tagged properties until "None" (or `end`); returns the offset past "None".
pub(crate) fn walk_body(b: &[u8], mut o: usize, end: usize) -> Result<usize> {
    while o < end {
        let (name, o2) = fstr(b, o)?;
        if name == "None" || name.is_empty() {
            return Ok(o2);
        }
        let (root, o3) = typename(b, o2)?;
        let (_, vend, _) = value_end(b, o3, &root)?;
        // Every step reads at least a name, a type and a size, so `o` always advances.
        o = vend;
    }
    Ok(o)
}

/// The structural oracle: a valid payload parses to exactly 4 bytes before its end.
pub fn validate(payload: &[u8]) -> Result<()> {
    let (_, o) = fstr(payload, 0)?;
    let end = walk_body(payload, o + 1, payload.len())?;
    if payload.len().checked_sub(end) != Some(4) {
        return Err(bad(format!(
            "payload parsed to byte {end} of {}; expected a 4-byte footer",
            payload.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(s: &str) -> Vec<u8> {
        let mut v = ((s.len() + 1) as i32).to_le_bytes().to_vec();
        v.extend_from_slice(s.as_bytes());
        v.push(0);
        v
    }

    fn fs16(s: &str) -> Vec<u8> {
        let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
        let mut v = (-(units.len() as i32)).to_le_bytes().to_vec();
        for u in units {
            v.extend_from_slice(&u.to_le_bytes());
        }
        v
    }

    fn ty(name: &str, params: &[Vec<u8>]) -> Vec<u8> {
        let mut v = fs(name);
        v.extend_from_slice(&(params.len() as i32).to_le_bytes());
        for p in params {
            v.extend_from_slice(p);
        }
        v
    }

    fn prop(name: &str, typ: Vec<u8>, value: &[u8]) -> Vec<u8> {
        let mut v = fs(name);
        v.extend(typ);
        v.extend_from_slice(&(value.len() as i32).to_le_bytes());
        v.push(0);
        v.extend_from_slice(value);
        v
    }

    fn bool_prop(name: &str, value: bool) -> Vec<u8> {
        let mut v = fs(name);
        v.extend(ty("BoolProperty", &[]));
        v.extend_from_slice(&0i32.to_le_bytes());
        v.push(value as u8);
        v
    }

    fn payload(props: &[Vec<u8>]) -> Vec<u8> {
        let mut v = fs("/Script/G1R.SaveGame");
        v.push(0);
        for p in props {
            v.extend_from_slice(p);
        }
        v.extend(fs("None"));
        v.extend_from_slice(&[0; 4]);
        v
    }

    fn sample() -> Vec<u8> {
        payload(&[
            prop("Level", ty("IntProperty", &[]), &7i32.to_le_bytes()),
            prop("Name", ty("StrProperty", &[]), &fs("Hero")),
            bool_prop("Dead", false),
            prop(
                "Items",
                ty("ArrayProperty", &[ty("IntProperty", &[])]),
                &[1, 0, 0, 0, 9, 0, 0, 0],
            ),
            prop(
                "Stats",
                ty("StructProperty", &[ty("Attributes", &[])]),
                b"opaque struct bytes are skipped by size",
            ),
        ])
    }

    fn err(r: Result<impl std::fmt::Debug>) -> String {
        r.expect_err("expected an error").to_string()
    }

    #[test]
    fn valid_payload_passes() {
        validate(&sample()).unwrap();
    }

    #[test]
    fn rejects_wrong_footer_length() {
        let mut p = sample();
        p.push(0);
        assert!(err(validate(&p)).contains("4-byte footer"));
        p.truncate(p.len() - 2);
        assert!(err(validate(&p)).contains("4-byte footer"));
    }

    #[test]
    fn rejects_empty_payload() {
        assert!(err(validate(&[])).contains("out of bounds"));
    }

    #[test]
    fn reads_utf8_and_trims_trailing_nulls() {
        let mut b = 6i32.to_le_bytes().to_vec();
        b.extend_from_slice(b"abc\0\0\0");
        assert_eq!(fstr(&b, 0).unwrap(), ("abc".into(), 10));
    }

    #[test]
    fn reads_utf16() {
        let b = fs16("Hé");
        assert_eq!(fstr(&b, 0).unwrap(), ("Hé".into(), b.len()));
    }

    #[test]
    fn zero_length_fstring_is_empty() {
        assert_eq!(fstr(&[0, 0, 0, 0], 0).unwrap(), (String::new(), 4));
    }

    #[test]
    fn rejects_i32_min_length() {
        let b = i32::MIN.to_le_bytes();
        assert!(err(fstr(&b, 0)).contains("i32::MIN"));
    }

    #[test]
    fn rejects_fstring_past_end() {
        let mut b = 50i32.to_le_bytes().to_vec();
        b.extend_from_slice(b"short");
        assert!(err(fstr(&b, 0)).contains("past end"));
    }

    #[test]
    fn rejects_negative_size() {
        let mut v = fs("Level");
        v.extend(ty("IntProperty", &[]));
        v.extend_from_slice(&(-8i32).to_le_bytes());
        v.extend_from_slice(&[0; 16]);
        assert!(err(validate(&payload(&[v]))).contains("negative property size"));
    }

    #[test]
    fn rejects_unknown_type() {
        let p = payload(&[prop("X", ty("MysteryProperty", &[]), &[1, 2])]);
        assert!(err(validate(&p)).contains("unknown property type"));
    }

    #[test]
    fn rejects_negative_type_parameter_count() {
        let mut t = fs("ArrayProperty");
        t.extend_from_slice(&(-1i32).to_le_bytes());
        assert!(err(typename(&t, 0)).contains("negative type parameter"));
    }

    #[test]
    fn type_nesting_is_capped() {
        let nest = |depth: usize| {
            let mut t = ty("IntProperty", &[]);
            for _ in 1..depth {
                t = ty("ArrayProperty", &[t]);
            }
            t
        };
        typename(&nest(MAX_TYPE_DEPTH), 0).unwrap();
        assert!(err(typename(&nest(MAX_TYPE_DEPTH + 1), 0)).contains("nested deeper"));
    }

    #[test]
    fn rejects_value_past_end() {
        let mut p = sample();
        let tail = p.len() - 20;
        p.truncate(tail);
        assert!(validate(&p).is_err());
    }

    #[test]
    fn every_truncation_fails_without_panicking() {
        let p = sample();
        for len in 0..p.len() {
            assert!(
                validate(&p[..len]).is_err(),
                "truncated to {len} bytes passed"
            );
        }
    }

    #[test]
    fn random_input_never_panics() {
        let base = sample();
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..5000 {
            let mut p = base.clone();
            for _ in 0..(next() % 6 + 1) {
                let i = (next() as usize) % p.len();
                p[i] = next() as u8;
            }
            let _ = validate(&p);
        }
        for len in 0..256 {
            let p: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            let _ = validate(&p);
        }
    }
}
