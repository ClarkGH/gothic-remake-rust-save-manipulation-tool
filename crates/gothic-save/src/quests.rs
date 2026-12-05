//! Port of `list_quests` and the quest half of `apply_ops` from upstream `g1r.py`.

use crate::Result;
use crate::error::Error;
use crate::gvas::{find, fstr, fstr_end, read_i32};
use crate::text::is_printable;

pub const EQUEST_STATES: [&str; 5] = ["None", "Available", "Running", "Succeeded", "Failed"];
pub const ENUM_PREFIX: &str = "EQuestState::";
pub const UNKNOWN_KEY: &str = "(unknown)";

const NEEDLE: &[u8] = b"\x0d\x00\x00\x00CurrentState\x00";

#[derive(Debug, Clone)]
pub(crate) struct Quest {
    pub key: String,
    pub state: String,
    pub val_off: usize,
}

pub(crate) fn list_quests(b: &[u8]) -> Vec<Quest> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(m) = find(b, NEEDLE, pos, b.len()) {
        pos = m + 1;
        let Ok((_, val_off)) = parse_prop(b, m) else {
            continue;
        };
        let Ok((val, _)) = fstr(b, val_off) else {
            continue;
        };
        let Some(state) = val.strip_prefix(ENUM_PREFIX) else {
            continue;
        };
        out.push(Quest {
            key: key_before(b, m).unwrap_or_else(|| UNKNOWN_KEY.to_string()),
            state: state.to_string(),
            val_off,
        });
    }
    out
}

/// The type name's bytes without its NUL, sliced the way Python does.
fn type_tag(b: &[u8], p: usize) -> Result<&[u8]> {
    let n = read_i32(b, p)?;
    let len = usize::try_from(n.saturating_sub(1)).unwrap_or(0);
    b.get(p + 4..p + 4 + len)
        .ok_or_else(|| Error::InvalidFormat(format!("type name out of bounds at {p}")))
}

fn skip_fstrs(b: &[u8], mut p: usize, n: usize) -> Result<usize> {
    for _ in 0..n {
        p = fstr_end(b, p + 4)?;
    }
    Ok(p)
}

/// Python's `_parse_prop`: returns (size field offset, value offset) of the tag at `p0`.
fn parse_prop(b: &[u8], p0: usize) -> Result<(usize, usize)> {
    let mut p = fstr_end(b, p0)?;
    let tag = type_tag(b, p)?;
    p = fstr_end(b, p)?;
    p = match tag {
        b"EnumProperty" => skip_fstrs(b, p, 3)?,
        b"MapProperty" => {
            let p = skip_typedesc(b, p + 4)?;
            skip_typedesc(b, p + 4)?
        }
        b"StructProperty" => skip_fstrs(b, p, 2)?,
        b"ArrayProperty" => skip_typedesc(b, p + 4)?,
        _ => p,
    };
    Ok((p + 4, p + 9))
}

fn skip_typedesc(b: &[u8], p: usize) -> Result<usize> {
    let after = fstr_end(b, p)?;
    match type_tag(b, p)? {
        b"StructProperty" => skip_fstrs(b, after, 2),
        b"EnumProperty" => skip_fstrs(b, after, 3),
        _ => Ok(after),
    }
}

/// Python's `_key_before`: the map key FString that ends exactly at `m`.
fn key_before(b: &[u8], m: usize) -> Option<String> {
    if m < 5 {
        return None;
    }
    let lo = m.saturating_sub(400);
    for kp in ((lo + 1)..=(m - 5)).rev() {
        let n = read_i32(b, kp).ok()?;
        if n > 0 && kp + 4 + n as usize == m {
            let s = std::str::from_utf8(&b[kp + 4..m - 1]).ok()?;
            if !s.is_empty() && s.chars().all(is_printable) {
                return Some(s.to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sample_payload;

    #[test]
    fn finds_quests_through_every_container_kind() {
        let p = sample_payload();
        let got: Vec<_> = list_quests(&p)
            .into_iter()
            .map(|q| (q.key, q.state))
            .collect();
        let want = [
            ("Mod_A.OBJ_Find", "Running"),
            ("Mod_A.OBJ_Return", "None"),
            // The InstancedStruct path and size sit between key and tag, so no key: as upstream.
            (UNKNOWN_KEY, "Available"),
            (UNKNOWN_KEY, "Running"),
            (UNKNOWN_KEY, "Failed"),
        ];
        let want: Vec<_> = want
            .iter()
            .map(|(k, s)| (k.to_string(), s.to_string()))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn ignores_non_enum_current_state() {
        let mut p = b"junk".to_vec();
        p.extend_from_slice(NEEDLE);
        p.extend_from_slice(b"\x02\x00\x00\x00");
        assert!(list_quests(&p).is_empty());
    }
}
