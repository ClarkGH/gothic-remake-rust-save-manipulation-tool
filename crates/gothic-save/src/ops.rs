//! Length-changing edits: port of `_Descender`, `_chain` and `apply_ops` (replaces only)
//! from upstream `g1r.py`. Growing a value means growing every enclosing size field.

use std::collections::BTreeMap;

use crate::Result;
use crate::error::Error;
use crate::gvas::{
    TypeName, fstr, fstr_end, fstring_bytes, read_i32, typename_tree, value_end, walk_body,
    write_i32,
};

/// Same cap as type nesting; real saves nest a handful of levels.
const MAX_DESCENT: usize = 32;

const STRINGISH: &[&str] = &[
    "StrProperty",
    "NameProperty",
    "ObjectProperty",
    "SoftObjectProperty",
    "EnumProperty",
    "TextProperty",
];

fn width(root: &str) -> Option<usize> {
    Some(match root {
        "IntProperty" | "Int32Property" | "UInt32Property" | "FloatProperty" => 4,
        "Int64Property" | "UInt64Property" | "DoubleProperty" => 8,
        "Int16Property" | "UInt16Property" => 2,
        "Int8Property" | "ByteProperty" | "BoolProperty" => 1,
        _ => return None,
    })
}

fn bad(msg: impl Into<String>) -> Error {
    Error::InvalidFormat(msg.into())
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Link {
    pub size_off: usize,
    pub kind: String,
}

/// Follows the single path of containers enclosing `target`, recording each size field.
struct Descender<'a> {
    b: &'a [u8],
    target: usize,
    chain: Vec<Link>,
}

impl Descender<'_> {
    fn holds(&self, start: usize, end: usize) -> bool {
        start <= self.target && self.target < end
    }

    fn raw_end(&mut self, o: usize, t: &TypeName) -> Result<usize> {
        if let Some(w) = width(&t.name) {
            return Ok(o + w);
        }
        if STRINGISH.contains(&t.name.as_str()) {
            return fstr_end(self.b, o);
        }
        if t.name == "StructProperty" {
            if t.first_param_is("InstancedStruct") {
                return Ok(self.inst_end(o, false)?.0);
            }
            return walk_body(self.b, o, self.b.len());
        }
        Err(bad(format!("cannot size raw {} at {o}", t.name)))
    }

    /// Returns (end, data start) of an InstancedStruct: path FString, i32 size, data.
    fn inst_end(&mut self, o: usize, record: bool) -> Result<(usize, usize)> {
        let (_, o2) = fstr(self.b, o)?;
        let size = read_i32(self.b, o2)?;
        let size =
            usize::try_from(size).map_err(|_| bad(format!("negative struct size at {o2}")))?;
        let data = o2 + 4;
        let end = data + size;
        if end > self.b.len() {
            return Err(bad(format!(
                "InstancedStruct at {o} runs past end of payload"
            )));
        }
        if record && self.holds(data, end) {
            self.chain.push(Link {
                size_off: o2,
                kind: "InstancedStruct".into(),
            });
        }
        Ok((end, data))
    }

    fn descend_body(&mut self, mut o: usize, end: usize, depth: usize) -> Result<()> {
        if depth >= MAX_DESCENT {
            return Err(bad(format!(
                "containers nested deeper than {MAX_DESCENT} at {o}"
            )));
        }
        while o < end {
            let (name, o2) = fstr(self.b, o)?;
            if name == "None" || name.is_empty() {
                return Ok(());
            }
            let (t, o3) = typename_tree(self.b, o2)?;
            let (vstart, vend, _) = value_end(self.b, o3, &t.name)?;
            if self.holds(vstart, vend) {
                self.chain.push(Link {
                    size_off: o3,
                    kind: t.name.clone(),
                });
                return match t.name.as_str() {
                    "StructProperty" => self.descend_body(vstart, vend, depth + 1),
                    "MapProperty" => self.descend_map(vstart, vend, &t, depth + 1),
                    "ArrayProperty" | "SetProperty" => {
                        self.descend_array(vstart, vend, &t, depth + 1)
                    }
                    _ => Ok(()),
                };
            }
            o = vend;
        }
        Ok(())
    }

    fn descend_map(
        &mut self,
        vstart: usize,
        vend: usize,
        t: &TypeName,
        depth: usize,
    ) -> Result<()> {
        let [key_t, val_t, ..] = t.params.as_slice() else {
            return Err(bad(format!(
                "MapProperty without key and value types at {vstart}"
            )));
        };
        let mut o = vstart + 4; // numToRemove
        let count = read_i32(self.b, o)?;
        o += 4;
        for _ in 0..count.max(0) {
            if o >= vend {
                break;
            }
            o = self.raw_end(o, key_t)?;
            let start = o;
            if val_t.name == "StructProperty" && val_t.first_param_is("InstancedStruct") {
                let (end, data) = self.inst_end(o, true)?;
                if self.holds(data, end) {
                    return self.descend_body(data, end, depth);
                }
                o = end;
            } else {
                o = self.raw_end(o, val_t)?;
                if self.holds(start, o) {
                    if val_t.name == "StructProperty" {
                        self.descend_body(start, o, depth)?;
                    }
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn descend_array(
        &mut self,
        vstart: usize,
        vend: usize,
        t: &TypeName,
        depth: usize,
    ) -> Result<()> {
        let Some(elem_t) = t.params.first() else {
            return Err(bad(format!(
                "{} without an element type at {vstart}",
                t.name
            )));
        };
        let mut o = vstart;
        let count = read_i32(self.b, o)?;
        o += 4;
        for _ in 0..count.max(0) {
            if o >= vend {
                break;
            }
            let start = o;
            o = self.raw_end(o, elem_t)?;
            if self.holds(start, o) {
                if elem_t.name == "StructProperty" {
                    self.descend_body(start, o, depth)?;
                }
                return Ok(());
            }
        }
        Ok(())
    }
}

/// Every size field enclosing `target`, outermost first.
pub(crate) fn chain(b: &[u8], target: usize) -> Result<Vec<Link>> {
    let (_, o) = fstr(b, 0)?;
    let mut d = Descender {
        b,
        target,
        chain: Vec::new(),
    };
    d.descend_body(o + 1, b.len(), 0)?;
    if d.chain.is_empty() {
        return Err(bad(format!(
            "could not resolve the container chain for offset {target}"
        )));
    }
    Ok(d.chain)
}

/// Rewrites FString values at the given offsets (all resolved on `b`), adjusts every
/// enclosing size field, and refuses the result unless it validates.
pub(crate) fn apply_ops(b: &[u8], replaces: &[(usize, String)]) -> Result<Vec<u8>> {
    let mut size_delta: BTreeMap<usize, i64> = BTreeMap::new();
    let mut regions: Vec<(usize, usize, Vec<u8>)> = Vec::new();

    for (off, text) in replaces {
        let (cur, _) = fstr(b, *off)?;
        let old = fstring_bytes(&cur);
        let new = fstring_bytes(text);
        if b.get(*off..*off + old.len()) != Some(&old[..]) {
            return Err(Error::Edit(format!(
                "value at {off} is not a plain UTF-8 string; refusing"
            )));
        }
        let delta = new.len() as i64 - old.len() as i64;
        for link in chain(b, *off)? {
            *size_delta.entry(link.size_off).or_default() += delta;
        }
        regions.push((*off, old.len(), new));
    }

    regions.sort_by_key(|r| r.0);
    if regions.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) {
        return Err(Error::Edit("two edits overlap the same value".into()));
    }

    let mut d = b.to_vec();
    for (so, delta) in size_delta {
        let v = i64::from(read_i32(&d, so)?) + delta;
        let v =
            i32::try_from(v).map_err(|_| Error::Edit(format!("size field at {so} overflows")))?;
        write_i32(&mut d, so, v)?;
    }
    for (start, old_len, new) in regions.into_iter().rev() {
        d.splice(start..start + old_len, new);
    }

    crate::validate(&d).map_err(|e| {
        Error::Edit(format!(
            "edit produced an inconsistent structure; refused ({e})"
        ))
    })?;
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quests::list_quests;
    use crate::testkit::sample_payload;

    fn quest_off(p: &[u8], i: usize) -> usize {
        list_quests(p)[i].val_off
    }

    #[test]
    fn chain_reaches_through_struct_and_map() {
        let p = sample_payload();
        let kinds: Vec<_> = chain(&p, quest_off(&p, 0))
            .unwrap()
            .into_iter()
            .map(|l| l.kind)
            .collect();
        assert_eq!(kinds, ["StructProperty", "MapProperty", "EnumProperty"]);
    }

    #[test]
    fn chain_records_instanced_struct_size() {
        let p = sample_payload();
        let kinds: Vec<_> = chain(&p, quest_off(&p, 2))
            .unwrap()
            .into_iter()
            .map(|l| l.kind)
            .collect();
        assert_eq!(kinds, ["MapProperty", "InstancedStruct", "EnumProperty"]);
    }

    #[test]
    fn chain_reaches_into_arrays() {
        let p = sample_payload();
        let kinds: Vec<_> = chain(&p, quest_off(&p, 3))
            .unwrap()
            .into_iter()
            .map(|l| l.kind)
            .collect();
        assert_eq!(kinds, ["ArrayProperty", "EnumProperty"]);
    }

    #[test]
    fn replaces_grow_and_shrink_and_stay_valid() {
        let p = sample_payload();
        let edits: Vec<_> = [(0, "Succeeded"), (2, "None"), (3, "Failed"), (4, "Running")]
            .iter()
            .map(|&(i, s)| (quest_off(&p, i), format!("EQuestState::{s}")))
            .collect();
        let out = apply_ops(&p, &edits).unwrap();
        let states: Vec<_> = list_quests(&out).into_iter().map(|q| q.state).collect();
        assert_eq!(states, ["Succeeded", "None", "None", "Failed", "Running"]);
    }

    #[test]
    fn refuses_overlapping_edits() {
        let p = sample_payload();
        let off = quest_off(&p, 0);
        let err = apply_ops(&p, &[(off, "a".into()), (off, "b".into())]).unwrap_err();
        assert!(err.to_string().contains("overlap"));
    }

    #[test]
    fn refuses_offset_outside_any_property() {
        let p = sample_payload();
        assert!(chain(&p, p.len() - 2).is_err());
    }

    #[test]
    fn descent_depth_is_capped() {
        use crate::testkit::{body, fs, payload, prop, ty};
        let mut nested = prop("Leaf", ty("IntProperty", &[]), &[1, 0, 0, 0]);
        for _ in 0..MAX_DESCENT {
            nested = prop("S", ty("StructProperty", &[ty("X", &[])]), &body(&[nested]));
        }
        let p = payload(&[nested]);
        crate::validate(&p).unwrap();
        let leaf = crate::gvas::find(&p, &fs("Leaf"), 0, p.len()).unwrap();
        assert!(
            chain(&p, leaf)
                .unwrap_err()
                .to_string()
                .contains("nested deeper")
        );
    }
}
