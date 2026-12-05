//! Port of `list_passages` / `apply_passage_edits` from upstream `g1r.py`: story script
//! flags in `StoryPropertyValues` maps (Name -> Int).

use std::collections::BTreeMap;

use crate::Result;
use crate::gvas::{find_all, fstr, read_i32, typename, value_end, write_i32};

const STORY_MAP: &[u8] = b"StoryPropertyValues\x00";

pub const MIN_VALUE: i64 = -2_000_000_000;
pub const MAX_VALUE: i64 = 2_000_000_000;

#[derive(Debug, Clone)]
pub(crate) struct Passage {
    pub name: String,
    /// Every (offset, value) of this flag; a name can appear in several area maps.
    pub offs: Vec<(usize, i32)>,
}

impl Passage {
    pub fn value(&self) -> i32 {
        self.offs[0].1
    }
}

/// Python's `_FLAG_ID`: `^[A-Za-z][A-Za-z0-9_]{2,62}$`.
fn is_flag_id(s: &[u8]) -> bool {
    (3..=63).contains(&s.len())
        && s[0].is_ascii_alphabetic()
        && s.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn read_flag_name(b: &[u8], o: usize) -> Option<(String, usize)> {
    let n = read_i32(b, o).ok()?;
    let n = usize::try_from(n).ok().filter(|n| (1..=64).contains(n))?;
    let end = o + 4 + n;
    if end > b.len() || b[end - 1] != 0 {
        return None;
    }
    let name = &b[o + 4..end - 1];
    is_flag_id(name).then(|| (String::from_utf8_lossy(name).into_owned(), end))
}

fn story_map_value(b: &[u8], name_at: usize) -> Result<Option<(usize, usize)>> {
    let (_, o2) = fstr(b, name_at)?;
    let (root, o3) = typename(b, o2)?;
    if root != "MapProperty" {
        return Ok(None);
    }
    let (vstart, vend, _) = value_end(b, o3, &root)?;
    Ok(Some((vstart, vend)))
}

fn scan_flags(b: &[u8]) -> Result<Vec<(usize, String, i32)>> {
    let mut out = Vec::new();
    for hm in find_all(b, STORY_MAP, 0, b.len()) {
        let Some(np) = hm.checked_sub(4) else {
            continue;
        };
        if read_i32(b, np).ok() != Some(STORY_MAP.len() as i32) {
            continue;
        }
        let Ok(Some((vstart, vend))) = story_map_value(b, np) else {
            continue;
        };
        // Skip the map's numToRemove and count header, as Python does by probing.
        let mut p = [vstart + 8, vstart + 4, vstart]
            .into_iter()
            .find(|&c| read_flag_name(b, c).is_some());
        while let Some(at) = p.filter(|&at| at < vend) {
            let Some((name, e)) = read_flag_name(b, at) else {
                break;
            };
            out.push((e, name, read_i32(b, e)?));
            p = Some(e + 4);
        }
    }
    Ok(out)
}

pub(crate) fn list_passages(b: &[u8]) -> Result<Vec<Passage>> {
    let mut by_name: BTreeMap<String, Passage> = BTreeMap::new();
    for (off, name, value) in scan_flags(b)? {
        by_name
            .entry(name.clone())
            .or_insert_with(|| Passage {
                name,
                offs: Vec::new(),
            })
            .offs
            .push((off, value));
    }
    let mut out: Vec<Passage> = by_name.into_values().collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    Ok(out)
}

pub(crate) fn apply(b: &mut [u8], passage: &Passage, value: i32) -> Result<()> {
    for &(off, _) in &passage.offs {
        write_i32(b, off, value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sample_payload;

    #[test]
    fn groups_a_flag_across_maps() {
        let p = sample_payload();
        let flags = list_passages(&p).unwrap();
        let got: Vec<_> = flags
            .iter()
            .map(|f| (f.name.as_str(), f.value(), f.offs.len()))
            .collect();
        assert_eq!(
            got,
            [
                ("GuardPassageWarning_SC", 0, 2),
                ("SwampCampTemple_Permision", 1, 1)
            ]
        );
    }

    #[test]
    fn apply_updates_every_offset() {
        let mut p = sample_payload();
        let flag = list_passages(&p).unwrap().remove(0);
        apply(&mut p, &flag, 1).unwrap();
        let after = list_passages(&p).unwrap().remove(0);
        assert!(after.offs.iter().all(|&(_, v)| v == 1));
        crate::validate(&p).unwrap();
    }

    #[test]
    fn flag_id_rules() {
        assert!(is_flag_id(b"Abc"));
        assert!(is_flag_id(b"Guard_Passage_1"));
        assert!(!is_flag_id(b"Ab"));
        assert!(!is_flag_id(b"1bc"));
        assert!(!is_flag_id(b"Ab-c"));
        assert!(!is_flag_id(&[b'a'; 64]));
    }
}
