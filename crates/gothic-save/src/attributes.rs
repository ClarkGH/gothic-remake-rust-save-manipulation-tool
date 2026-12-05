//! Port of `list_player_attributes` / `apply_attribute_edits` from upstream `g1r.py`.

use crate::Result;
use crate::gvas::{find, find_all, read_f32, read_i32, write_f32};

const PLAYER_ANCHOR: &[u8] = b"\x05\x00\x00\x00Hero\x00\x15\x00\x00\x00AttributeSetsByClass\x00";
const BASE_PAT: &[u8] =
    b"\x0a\x00\x00\x00BaseValue\x00\x0e\x00\x00\x00FloatProperty\x00\x00\x00\x00\x00\x04\x00\x00\x00\x00";
const CUR_PAT: &[u8] =
    b"\x0d\x00\x00\x00CurrentValue\x00\x0e\x00\x00\x00FloatProperty\x00\x00\x00\x00\x00\x04\x00\x00\x00\x00";
const SET_PREFIX: &[u8] = b"/Script/G1R.AttributeSet_";

const HIDE_ATTRS: &[&str] = &[
    "MagicianLevel",
    "Resistance_Blunt",
    "Resistance_Edge",
    "Resistance_Point",
    "Resistance_Fire",
    "Resistance_Energy",
    "Resistance_Ice",
    "Resistance_Wind",
    "Resistance_Falling",
    "Critical_Fists",
    "Critical_OneHand",
    "Critical_TwoHand",
    "Critical_Orc",
    "CriticalLevelPercent",
    "Fatigue",
    "MaxFatigue",
    "LockpickDurability",
    "LockpickPrecision",
    "PickPocketing",
    "Oxygen",
    "MaxOxygen",
    "OxygenDepletionRate",
    "OxygenRecoveryRate",
    "SleepTime",
    "MaxSleepTime",
    "MaxRestTime",
    "SleepTimeRecoveryAmount",
    "SleepTimeRecoveryPeriod",
    "Alcohol",
    "MaxAlcohol",
    "AlcoholDepletionRate",
    "Swampweed",
    "MaxSwampweed",
    "SwampweedDepletionRate",
    "FillRatio",
    "FillRatioPeriod",
    "MaxThresholdIndex",
];

#[derive(Debug, Clone)]
pub(crate) struct Attribute {
    #[allow(dead_code)]
    pub set: String,
    pub name: String,
    pub value: f32,
    pub base_off: usize,
    pub current_off: usize,
}

/// Python's `_name_before`: the ASCII FString that ends exactly at `o`.
fn name_before(b: &[u8], o: usize) -> Option<String> {
    if o < 5 {
        return None;
    }
    let lo = o.saturating_sub(64);
    for kp in ((lo + 1)..=(o - 5)).rev() {
        let n = read_i32(b, kp).ok()?;
        if n > 0 && kp + 4 + n as usize == o {
            let raw = &b[kp + 4..o - 1];
            return raw
                .is_ascii()
                .then(|| String::from_utf8_lossy(raw).into_owned());
        }
    }
    None
}

/// `/Script/G1R.AttributeSet_<letters>\0` matches inside `[start, end)`.
fn attribute_sets(b: &[u8], start: usize, end: usize) -> Vec<(usize, String)> {
    let mut sets = Vec::new();
    for at in find_all(b, SET_PREFIX, start, end) {
        let rest = &b[at + SET_PREFIX.len()..end];
        let n = rest.iter().take_while(|c| c.is_ascii_alphabetic()).count();
        if n > 0 && rest.get(n) == Some(&0) {
            sets.push((at, String::from_utf8_lossy(&rest[..n]).into_owned()));
        }
    }
    sets
}

pub(crate) fn list_player_attributes(b: &[u8]) -> Result<Vec<Attribute>> {
    let Some(anchor) = find(b, PLAYER_ANCHOR, 0, b.len()) else {
        return Ok(Vec::new());
    };
    let start = anchor + 9;
    let end = (start + 0x20000).min(b.len());
    let sets = attribute_sets(b, start, end);
    let curs: Vec<(usize, usize)> = find_all(b, CUR_PAT, start, end)
        .into_iter()
        .map(|s| (s, s + CUR_PAT.len()))
        .collect();

    let mut attrs = Vec::new();
    let mut prev = start;
    for m in find_all(b, BASE_PAT, start, end) {
        // A long gap means the scan has left the Hero block.
        if !attrs.is_empty() && m.saturating_sub(prev) > 0x1000 {
            break;
        }
        prev = m + BASE_PAT.len();
        let base_off = prev;
        let Some(name) = name_before(b, m).filter(|n| !n.is_empty()) else {
            continue;
        };
        if HIDE_ATTRS.contains(&name.as_str()) {
            continue;
        }
        let set = sets
            .iter()
            .take_while(|(so, _)| *so < m)
            .last()
            .map_or("?", |(_, s)| s);
        let Some(&(_, current_off)) = curs.iter().find(|(cs, _)| *cs > base_off) else {
            continue;
        };
        attrs.push(Attribute {
            set: set.to_string(),
            name,
            value: read_f32(b, base_off)?,
            base_off,
            current_off,
        });
    }
    Ok(attrs)
}

/// Sets both the base and current value, as the game shows the current one.
pub(crate) fn apply(b: &mut [u8], a: &Attribute, value: f32) -> Result<()> {
    write_f32(b, a.base_off, value)?;
    write_f32(b, a.current_off, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::sample_payload;

    #[test]
    fn lists_hero_attributes_without_hidden_ones() {
        let p = sample_payload();
        let attrs = list_player_attributes(&p).unwrap();
        let got: Vec<_> = attrs
            .iter()
            .map(|a| (a.set.as_str(), a.name.as_str(), a.value))
            .collect();
        assert_eq!(
            got,
            [
                ("Strength", "Strength", 10.0),
                ("Strength", "Level", 1.0),
                ("Health", "Health", 40.0),
                ("Health", "MaxHealth", 40.0),
                ("Health", "Level", 2.0),
            ]
        );
    }

    #[test]
    fn apply_writes_base_and_current() {
        let mut p = sample_payload();
        let a = list_player_attributes(&p).unwrap().remove(0);
        apply(&mut p, &a, 99.5).unwrap();
        assert_eq!(read_f32(&p, a.base_off).unwrap(), 99.5);
        assert_eq!(read_f32(&p, a.current_off).unwrap(), 99.5);
        crate::validate(&p).unwrap();
    }

    #[test]
    fn no_hero_means_no_attributes() {
        assert!(list_player_attributes(b"nothing here").unwrap().is_empty());
    }
}
