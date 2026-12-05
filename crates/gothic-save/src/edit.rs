//! `export` and `pack`: turn a save into the editable TOML and apply it back.
//! Edits resolve keys by re-scanning the original payload; nothing in the TOML is an offset.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use sha2::{Digest, Sha256};

use crate::Result;
use crate::attributes::{self, Attribute};
use crate::container::Container;
use crate::error::{Error, StageExt};
use crate::inventory::{self, MAX_COUNT, Slot};
use crate::oodle::Oodle;
use crate::ops::apply_ops;
use crate::passages::{self, MAX_VALUE, MIN_VALUE, Passage};
use crate::quests::{self, ENUM_PREFIX, EQUEST_STATES, Quest};
use crate::sidecar::{FORMAT, Sidecar};

pub fn sha256_hex(bytes: &[u8]) -> String {
    use fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

struct Scan {
    attributes: Vec<Attribute>,
    inventory: Vec<Slot>,
    quests: Vec<Quest>,
    passages: Vec<Passage>,
}

impl Scan {
    fn of(b: &[u8]) -> Result<Self> {
        Ok(Self {
            attributes: attributes::list_player_attributes(b)?,
            inventory: inventory::find_player_inventory(b)?,
            quests: quests::list_quests(b),
            passages: passages::list_passages(b)?,
        })
    }
}

/// Repeats get `#2`, `#3`… in payload order.
fn numbered<'a, T>(
    section: &str,
    items: &'a [T],
    key: impl Fn(&'a T) -> &'a str,
) -> Result<BTreeMap<String, &'a T>> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut out = BTreeMap::new();
    for item in items {
        let k = key(item);
        let n = seen.entry(k).or_insert(0);
        *n += 1;
        let name = if *n == 1 {
            k.to_string()
        } else {
            format!("{k}#{n}")
        };
        if out.insert(name.clone(), item).is_some() {
            return Err(Error::Edit(format!(
                "{section}.{name} appears twice in the save"
            )));
        }
    }
    Ok(out)
}

fn is_numbered(key: &str) -> bool {
    key.rsplit_once('#')
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

struct Keyed<'a> {
    attributes: BTreeMap<String, &'a Attribute>,
    inventory: BTreeMap<String, &'a Slot>,
    quests: BTreeMap<String, &'a Quest>,
    passages: BTreeMap<String, &'a Passage>,
}

impl<'a> Keyed<'a> {
    fn new(scan: &'a Scan) -> Result<Self> {
        Ok(Self {
            attributes: numbered("attributes", &scan.attributes, |a| &a.name)?,
            inventory: numbered("inventory", &scan.inventory, |s| &s.item)?,
            quests: numbered("quests", &scan.quests, |q| &q.key)?,
            passages: scan.passages.iter().map(|p| (p.name.clone(), p)).collect(),
        })
    }

    fn values(&self) -> Values {
        Values {
            attributes: self
                .attributes
                .iter()
                .map(|(k, a)| (k.clone(), Bits(a.value.to_bits())))
                .collect(),
            inventory: self
                .inventory
                .iter()
                .map(|(k, s)| (k.clone(), s.count))
                .collect(),
            quests: self
                .quests
                .iter()
                .map(|(k, q)| (k.clone(), q.state.clone()))
                .collect(),
            passages: self
                .passages
                .iter()
                .map(|(k, p)| (k.clone(), p.offs.iter().map(|o| o.1).collect()))
                .collect(),
        }
    }
}

/// Compares floats by bits, so an untouched NaN still matches itself.
#[derive(Clone, Copy, PartialEq)]
struct Bits(u32);

impl fmt::Debug for Bits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", f32::from_bits(self.0))
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Values {
    attributes: BTreeMap<String, Bits>,
    inventory: BTreeMap<String, i32>,
    quests: BTreeMap<String, String>,
    passages: BTreeMap<String, Vec<i32>>,
}

fn first_diff<V: PartialEq + fmt::Debug>(
    section: &str,
    want: &BTreeMap<String, V>,
    got: &BTreeMap<String, V>,
) -> Option<String> {
    for (k, w) in want {
        match got.get(k) {
            None => return Some(format!("{section}.{k} disappeared")),
            Some(g) if g != w => return Some(format!("{section}.{k} reads {g:?}, expected {w:?}")),
            _ => {}
        }
    }
    got.keys()
        .find(|k| !want.contains_key(*k))
        .map(|k| format!("{section}.{k} appeared"))
}

impl Values {
    fn first_diff(&self, got: &Values) -> Option<String> {
        first_diff("attributes", &self.attributes, &got.attributes)
            .or_else(|| first_diff("inventory", &self.inventory, &got.inventory))
            .or_else(|| first_diff("quests", &self.quests, &got.quests))
            .or_else(|| first_diff("passages", &self.passages, &got.passages))
    }
}

fn lookup<'a, T>(map: &BTreeMap<String, &'a T>, section: &str, key: &str) -> Result<&'a T> {
    map.get(key)
        .copied()
        .ok_or_else(|| Error::Edit(format!("{section}.{key} is not in this save")))
}

struct Plan<'a> {
    attributes: Vec<(&'a Attribute, f32)>,
    inventory: Vec<(&'a Slot, i32)>,
    passages: Vec<(&'a Passage, i32)>,
    quests: Vec<(&'a Quest, String)>,
    expected: Values,
    changes: Vec<String>,
}

/// Collects only the entries whose value differs from the save, checking each one.
fn plan<'a>(keyed: &Keyed<'a>, side: &Sidecar, same_save: bool) -> Result<Plan<'a>> {
    let mut p = Plan {
        attributes: Vec::new(),
        inventory: Vec::new(),
        passages: Vec::new(),
        quests: Vec::new(),
        expected: keyed.values(),
        changes: Vec::new(),
    };
    let guard = |section: &str, key: &str| {
        if !same_save && is_numbered(key) {
            return Err(Error::Edit(format!(
                "{section}.{key}: numbered keys only match the save they were exported from"
            )));
        }
        Ok(())
    };

    for (key, &v) in &side.attributes {
        let a = lookup(&keyed.attributes, "attributes", key)?;
        let new = v as f32;
        if new.to_bits() == a.value.to_bits() || (new.is_nan() && a.value.is_nan()) {
            continue;
        }
        if !new.is_finite() {
            return Err(Error::Edit(format!(
                "attributes.{key}: {v} is not a finite 32-bit number"
            )));
        }
        guard("attributes", key)?;
        p.expected
            .attributes
            .insert(key.clone(), Bits(new.to_bits()));
        p.changes
            .push(format!("attributes.{key}: {} -> {new}", a.value));
        p.attributes.push((a, new));
    }

    for (key, &v) in &side.inventory {
        let s = lookup(&keyed.inventory, "inventory", key)?;
        if v == i64::from(s.count) {
            continue;
        }
        if !(0..=MAX_COUNT).contains(&v) {
            return Err(Error::Edit(format!(
                "inventory.{key}: {v} is outside 0..={MAX_COUNT}"
            )));
        }
        guard("inventory", key)?;
        let v = v as i32;
        p.expected.inventory.insert(key.clone(), v);
        p.changes
            .push(format!("inventory.{key}: {} -> {v}", s.count));
        p.inventory.push((s, v));
    }

    for (key, &v) in &side.passages {
        let f = lookup(&keyed.passages, "passages", key)?;
        if v == i64::from(f.value()) {
            continue;
        }
        if !(MIN_VALUE..=MAX_VALUE).contains(&v) {
            return Err(Error::Edit(format!(
                "passages.{key}: {v} is outside {MIN_VALUE}..={MAX_VALUE}"
            )));
        }
        let v = v as i32;
        p.expected
            .passages
            .insert(key.clone(), vec![v; f.offs.len()]);
        p.changes
            .push(format!("passages.{key}: {} -> {v}", f.value()));
        p.passages.push((f, v));
    }

    for (key, v) in &side.quests {
        let q = lookup(&keyed.quests, "quests", key)?;
        if *v == q.state {
            continue;
        }
        if !EQUEST_STATES.contains(&v.as_str()) {
            return Err(Error::Edit(format!(
                "quests.{key}: {v:?} is not one of {}",
                EQUEST_STATES.join(", ")
            )));
        }
        guard("quests", key)?;
        p.expected.quests.insert(key.clone(), v.clone());
        p.changes.push(format!("quests.{key}: {} -> {v}", q.state));
        p.quests.push((q, v.clone()));
    }

    Ok(p)
}

fn only_touched(before: &[u8], after: &[u8], touched: &[usize]) -> Result<()> {
    let stray = before
        .iter()
        .zip(after)
        .enumerate()
        .find(|(i, (a, b))| a != b && !touched.iter().any(|t| (*t..*t + 4).contains(i)));
    match stray {
        Some((i, _)) => Err(Error::Edit(format!(
            "byte {i} changed but no edit targets it; refused"
        ))),
        None => Ok(()),
    }
}

/// Re-lists the edited payload: every edited entry must read back its new value and
/// nothing else may change. The only guard against a scanner picking the wrong bytes.
fn recheck(edited: &[u8], expected: &Values) -> Result<()> {
    let scan = Scan::of(edited)?;
    let got = Keyed::new(&scan)?.values();
    match expected.first_diff(&got) {
        Some(why) => Err(Error::Edit(format!(
            "re-export check failed: {why}; nothing was written"
        ))),
        None => Ok(()),
    }
}

pub(crate) struct Edited {
    pub payload: Vec<u8>,
    pub changes: Vec<String>,
}

/// Applies `side` to a decompressed payload in the upstream order: attributes,
/// inventory, passages, then quests.
pub(crate) fn edit_payload(payload: &[u8], side: &Sidecar, same_save: bool) -> Result<Edited> {
    let scan = Scan::of(payload)?;
    let keyed = Keyed::new(&scan)?;
    let plan = plan(&keyed, side, same_save)?;

    let mut out = payload.to_vec();
    let mut touched = Vec::new();
    for &(a, v) in &plan.attributes {
        attributes::apply(&mut out, a, v)?;
        touched.extend([a.base_off, a.current_off]);
    }
    for &(s, v) in &plan.inventory {
        inventory::apply(&mut out, s, v)?;
        touched.push(s.count_off);
    }
    for &(f, v) in &plan.passages {
        passages::apply(&mut out, f, v)?;
        touched.extend(f.offs.iter().map(|o| o.0));
    }
    only_touched(payload, &out, &touched)?;

    if !plan.quests.is_empty() {
        let replaces: Vec<_> = plan
            .quests
            .iter()
            .map(|(q, v)| (q.val_off, format!("{ENUM_PREFIX}{v}")))
            .collect();
        out = apply_ops(&out, &replaces)?;
    }

    recheck(&out, &plan.expected)?;
    Ok(Edited {
        payload: out,
        changes: plan.changes,
    })
}

pub(crate) fn sidecar_for(
    payload: &[u8],
    source: &str,
    sha: &str,
    slot: Option<String>,
) -> Result<Sidecar> {
    let scan = Scan::of(payload)?;
    let keyed = Keyed::new(&scan)?;
    // f32 Display is the shortest text that reads back as the same f32.
    let as_f64 = |v: f32| v.to_string().parse::<f64>().unwrap_or(f64::from(v));
    Ok(Sidecar {
        format: FORMAT,
        source: source.to_string(),
        source_sha256: sha.to_string(),
        slot,
        attributes: keyed
            .attributes
            .iter()
            .map(|(k, a)| (k.clone(), as_f64(a.value)))
            .collect(),
        inventory: keyed
            .inventory
            .iter()
            .map(|(k, s)| (k.clone(), i64::from(s.count)))
            .collect(),
        quests: keyed
            .quests
            .iter()
            .map(|(k, q)| (k.clone(), q.state.clone()))
            .collect(),
        passages: keyed
            .passages
            .iter()
            .map(|(k, f)| (k.clone(), i64::from(f.value())))
            .collect(),
    })
}

fn open(save: &[u8], oodle: &Oodle) -> Result<(Container, Vec<u8>)> {
    let container = Container::parse(save).stage("parse")?;
    let payload = container.decompress_payload(oodle).stage("decompress")?;
    crate::validate(&payload).stage("validate")?;
    Ok((container, payload))
}

/// Builds the TOML edit file for a compressed save. `source` is only a label.
pub fn export(save: &[u8], source: &str, oodle: &Oodle) -> Result<String> {
    let (container, payload) = open(save, oodle)?;
    let side =
        sidecar_for(&payload, source, &sha256_hex(save), container.slot_name()).stage("export")?;
    side.to_toml()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PackOptions {
    pub ignore_source_hash: bool,
}

pub struct Packed {
    pub save: Vec<u8>,
    pub changes: Vec<String>,
}

/// Applies an edit file to the original compressed save and returns the new save.
pub fn pack(save: &[u8], sidecar: &str, opts: PackOptions, oodle: &Oodle) -> Result<Packed> {
    let side = Sidecar::parse(sidecar).stage("parse")?;
    let actual = sha256_hex(save);
    let same_save = actual.eq_ignore_ascii_case(side.source_sha256.trim());
    if !same_save && !opts.ignore_source_hash {
        return Err(Error::SourceHashMismatch {
            expected: side.source_sha256.clone(),
            actual,
        });
    }

    let (container, payload) = open(save, oodle)?;
    let edited = edit_payload(&payload, &side, same_save).stage("edit")?;
    crate::validate(&edited.payload).stage("validate")?;

    let rebuilt = container
        .rebuild(oodle, &edited.payload)
        .stage("compress")?;
    let read_back = Container::parse(&rebuilt)
        .and_then(|c| c.decompress_payload(oodle))
        .stage("compress")?;
    if read_back != edited.payload {
        return Err(Error::Rebuild(
            "the new save does not read back identically".into(),
        ))
        .stage("compress");
    }
    Ok(Packed {
        save: rebuilt,
        changes: edited.changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sample_payload;

    fn exported() -> (Vec<u8>, Sidecar) {
        let p = sample_payload();
        let side = sidecar_for(&p, "test.sav", "hash", None).unwrap();
        (p, side)
    }

    fn edit(p: &[u8], side: &Sidecar) -> Result<Edited> {
        edit_payload(p, side, true)
    }

    fn err(r: Result<Edited>) -> String {
        match r {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn exports_numbered_keys() {
        let (_, s) = exported();
        let keys = |m: Vec<&String>| m.into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(
            keys(s.attributes.keys().collect()),
            ["Health", "Level", "Level#2", "MaxHealth", "Strength"]
        );
        assert_eq!(s.attributes["Level#2"], 2.0);
        assert_eq!(
            keys(s.inventory.keys().collect()),
            ["ItFo_Apple", "ItFo_Apple#2", "ItMi_Oldcoin_01"]
        );
        assert_eq!(s.inventory["ItFo_Apple#2"], 5);
        assert_eq!(s.quests["(unknown)"], "Available");
        assert_eq!(s.quests["(unknown)#3"], "Failed");
        assert_eq!(s.passages["GuardPassageWarning_SC"], 0);
    }

    #[test]
    fn unchanged_sidecar_changes_nothing() {
        let (p, s) = exported();
        let out = edit(&p, &s).unwrap();
        assert_eq!(out.payload, p);
        assert!(out.changes.is_empty());
    }

    #[test]
    fn every_section_applies_and_reads_back() {
        let (p, mut s) = exported();
        s.attributes.insert("Level#2".into(), 7.25);
        s.inventory.insert("ItFo_Apple#2".into(), 50);
        s.passages.insert("GuardPassageWarning_SC".into(), 1);
        s.quests.insert("Mod_A.OBJ_Find".into(), "Succeeded".into());
        s.quests.insert("(unknown)#3".into(), "Running".into());
        let out = edit(&p, &s).unwrap();
        assert_eq!(out.changes.len(), 5);
        crate::validate(&out.payload).unwrap();

        let again = sidecar_for(&out.payload, "test.sav", "hash", None).unwrap();
        assert_eq!(again, s);
    }

    #[test]
    fn floats_round_trip_through_shortest_text() {
        let (p, mut s) = exported();
        s.attributes.insert("Strength".into(), 0.1);
        let out = edit(&p, &s).unwrap();
        let again = sidecar_for(&out.payload, "x", "x", None).unwrap();
        assert_eq!(again.attributes["Strength"], 0.1);
        assert!(edit(&out.payload, &again).unwrap().changes.is_empty());
    }

    #[test]
    fn leaving_keys_out_leaves_them_alone() {
        let (p, mut s) = exported();
        s.attributes.clear();
        s.quests.clear();
        s.inventory = [("ItMi_Oldcoin_01".to_string(), 100)].into();
        let out = edit(&p, &s).unwrap();
        assert_eq!(out.changes, ["inventory.ItMi_Oldcoin_01: 250 -> 100"]);
    }

    #[test]
    fn lowering_below_an_npc_stack_is_allowed() {
        let (p, mut s) = exported();
        s.inventory.insert("ItMi_Oldcoin_01".into(), 0);
        assert_eq!(
            edit(&p, &s).unwrap().changes,
            ["inventory.ItMi_Oldcoin_01: 250 -> 0"]
        );
    }

    #[test]
    fn rejects_unknown_keys() {
        let (p, mut s) = exported();
        s.inventory.insert("ItMi_Gold".into(), 1);
        assert!(err(edit(&p, &s)).contains("inventory.ItMi_Gold is not in this save"));
    }

    #[test]
    fn rejects_bad_values() {
        let (p, s) = exported();
        let mut bad = s.clone();
        bad.quests.insert("Mod_A.OBJ_Find".into(), "Done".into());
        assert!(err(edit(&p, &bad)).contains("is not one of"));

        let mut bad = s.clone();
        bad.inventory.insert("ItFo_Apple".into(), -1);
        assert!(err(edit(&p, &bad)).contains("outside"));

        let mut bad = s.clone();
        bad.passages
            .insert("GuardPassageWarning_SC".into(), 3_000_000_000);
        assert!(err(edit(&p, &bad)).contains("outside"));

        for v in [f64::NAN, f64::INFINITY, 1e300] {
            let mut bad = s.clone();
            bad.attributes.insert("Strength".into(), v);
            assert!(err(edit(&p, &bad)).contains("finite"), "{v}");
        }
    }

    #[test]
    fn other_save_refuses_numbered_keys_only() {
        let (p, mut s) = exported();
        s.inventory.insert("ItMi_Oldcoin_01".into(), 100);
        assert!(edit_payload(&p, &s, false).is_ok());
        s.inventory.insert("ItFo_Apple#2".into(), 1);
        assert!(err(edit_payload(&p, &s, false)).contains("numbered keys"));
    }

    #[test]
    fn recheck_catches_a_wrong_offset() {
        let (p, s) = exported();
        let scan = Scan::of(&p).unwrap();
        let keyed = Keyed::new(&scan).unwrap();
        let mut want = s.clone();
        want.inventory.insert("ItFo_Apple".into(), 9);
        let plan = plan(&keyed, &want, true).unwrap();

        let mut wrong = p.clone();
        inventory::apply(&mut wrong, keyed.inventory["ItFo_Apple#2"], 9).unwrap();
        let e = recheck(&wrong, &plan.expected).unwrap_err().to_string();
        assert!(
            e.contains("inventory.ItFo_Apple reads 3, expected 9"),
            "{e}"
        );
    }

    #[test]
    fn stray_byte_changes_are_refused() {
        let p = sample_payload();
        let mut q = p.clone();
        q[100] ^= 1;
        assert!(only_touched(&p, &q, &[]).is_err());
        assert!(only_touched(&p, &q, &[98]).is_ok());
    }

    #[test]
    fn numbered_key_detection() {
        assert!(is_numbered("ItFo_Apple#2"));
        assert!(is_numbered("(unknown)#10"));
        assert!(!is_numbered("ItFo_Apple"));
        assert!(!is_numbered("A#"));
        assert!(!is_numbered("A#x"));
    }

    fn oodle() -> Option<Oodle> {
        Oodle::load().map_err(|e| eprintln!("skipping: {e}")).ok()
    }

    /// A container around the sample payload, compressed by the real library.
    fn sample_save(oodle: &Oodle) -> Vec<u8> {
        let mut d = b"GSAV\0\0\0\0\0".to_vec();
        d.extend_from_slice(&100i64.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(b"Oodle\0");
        d.extend_from_slice(&crate::container::MAGIC_NUMBER);
        d.extend_from_slice(&1i64.to_le_bytes());
        d.extend_from_slice(&100i64.to_le_bytes());
        d.extend_from_slice(&1i64.to_le_bytes());
        d.extend_from_slice(&100i64.to_le_bytes());
        d.push(0);
        d.extend_from_slice(b"TRAILER");
        Container::parse(&d)
            .unwrap()
            .rebuild(oodle, &sample_payload())
            .unwrap()
    }

    #[test]
    fn export_then_pack_end_to_end() {
        let Some(oodle) = oodle() else { return };
        let save = sample_save(&oodle);
        let text = export(&save, "G1R-001.sav", &oodle).unwrap();

        let unchanged = pack(&save, &text, PackOptions::default(), &oodle).unwrap();
        assert!(unchanged.changes.is_empty());

        let edited_text = text
            .replace("ItMi_Oldcoin_01 = 250", "ItMi_Oldcoin_01 = 5000")
            .replace(
                "\"Mod_A.OBJ_Return\" = \"None\"",
                "\"Mod_A.OBJ_Return\" = \"Succeeded\"",
            );
        let packed = pack(&save, &edited_text, PackOptions::default(), &oodle).unwrap();
        assert_eq!(packed.changes.len(), 2);

        let re = Sidecar::parse(&export(&packed.save, "x", &oodle).unwrap()).unwrap();
        assert_eq!(re.inventory["ItMi_Oldcoin_01"], 5000);
        assert_eq!(re.quests["Mod_A.OBJ_Return"], "Succeeded");
    }

    #[test]
    fn pack_refuses_a_different_save() {
        let Some(oodle) = oodle() else { return };
        let save = sample_save(&oodle);
        let text = export(&save, "a.sav", &oodle).unwrap();
        let mut other = save.clone();
        other.push(0);
        let e = pack(&other, &text, PackOptions::default(), &oodle)
            .err()
            .unwrap();
        assert!(matches!(e, Error::SourceHashMismatch { .. }), "{e}");
        let opts = PackOptions {
            ignore_source_hash: true,
        };
        assert!(pack(&other, &text, opts, &oodle).is_ok());
    }
}
