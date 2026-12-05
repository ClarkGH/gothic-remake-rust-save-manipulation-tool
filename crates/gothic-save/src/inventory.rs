//! Port of `find_player_inventory` / `apply_inventory_edits` from upstream `g1r.py`.

use crate::Result;
use crate::gvas::{find, find_all, fstr, read_i32, typename, value_end, write_i32};

const ITEM_DEF: &[u8] = b"m_ItemDefinition\x00\x0f\x00\x00\x00ObjectProperty\x00";
const ITEM_CNT: &[u8] = b"m_ItemCount\x00\x0c\x00\x00\x00IntProperty\x00";
const SAVED_PLAYERS: &[u8] = b"\x0f\x00\x00\x00m_SavedPlayers\x00";
const INVENTORY: &[u8] = b"\x0c\x00\x00\x00m_Inventory\x00";
const INV_DROP: &[&str] = &[
    "NoWeapon",
    "WatchFight",
    "_Climbing",
    "_Swimming",
    "_WaterWalking",
];

pub const MAX_COUNT: i64 = 2_000_000_000;

#[derive(Debug, Clone)]
pub(crate) struct Slot {
    pub item: String,
    pub count: i32,
    pub count_off: usize,
}

struct RawSlot {
    def_at: usize,
    slot: Slot,
}

fn all_item_slots(b: &[u8]) -> Result<Vec<RawSlot>> {
    let mut slots = Vec::new();
    for m in find_all(b, ITEM_DEF, 0, b.len()) {
        // arrayIndex i32, size i32, hasGuid u8, then the FString value.
        let o = m + ITEM_DEF.len();
        let vo = o + 9;
        let n = read_i32(b, vo)?;
        if !(0 < n && n < 200) {
            continue;
        }
        let s = (vo + 4).min(b.len());
        let e = (vo + 3 + n as usize).clamp(s, b.len());
        let path = String::from_utf8_lossy(&b[s..e]);
        let item = path.rsplit('.').next().unwrap_or_default().to_string();
        let Some(ci) = find(b, ITEM_CNT, o, o + 240) else {
            continue;
        };
        let count_off = ci + ITEM_CNT.len() + 9;
        let count = read_i32(b, count_off)?;
        slots.push(RawSlot {
            def_at: m,
            slot: Slot {
                item,
                count,
                count_off,
            },
        });
    }
    Ok(slots)
}

/// The value span of the property whose name FString starts at `at`.
fn prop_value(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let (_, o2) = fstr(b, at).ok()?;
    let (root, o3) = typename(b, o2).ok()?;
    let (vstart, vend, _) = value_end(b, o3, &root).ok()?;
    Some((vstart, vend))
}

/// The hero's `m_Inventory`, found by structure: `m_SavedPlayers` holding exactly one
/// player. None when the save is laid out differently or has several players.
fn hero_inventory_span(b: &[u8]) -> Option<(usize, usize)> {
    let players_at = find(b, SAVED_PLAYERS, 0, b.len())?;
    let (pstart, pend) = prop_value(b, players_at)?;
    if read_i32(b, pstart).ok()? != 1 {
        return None;
    }
    let inv_at = find(b, INVENTORY, pstart, pend)?;
    prop_value(b, inv_at).filter(|&(_, end)| end <= pend)
}

/// Upstream's guess: the cluster (slots within 16 KiB of each other) holding the biggest
/// stack. Picks an NPC once one out-stacks the hero, so it is only a fallback.
fn biggest_stack_cluster(slots: &[RawSlot]) -> &[RawSlot] {
    let Some(first) = slots.first() else {
        return &[];
    };

    let mut clusters: Vec<(usize, usize)> = vec![(0, 0)];
    let mut last_at = first.def_at;
    for (i, s) in slots.iter().enumerate().skip(1) {
        if s.def_at - last_at > 0x4000 {
            clusters.push((i, i));
        }
        if let Some(c) = clusters.last_mut() {
            c.1 = i;
        }
        last_at = s.def_at;
    }

    // Python's max() keeps the first of equal stacks.
    let mut biggest = 0;
    for (i, s) in slots.iter().enumerate() {
        if s.slot.count > slots[biggest].slot.count {
            biggest = i;
        }
    }
    match clusters
        .iter()
        .find(|(lo, hi)| (*lo..=*hi).contains(&biggest))
    {
        Some(&(lo, hi)) => &slots[lo..=hi],
        None => &[],
    }
}

pub(crate) fn find_player_inventory(b: &[u8]) -> Result<Vec<Slot>> {
    let slots = all_item_slots(b)?;
    let hero: Vec<&RawSlot> = match hero_inventory_span(b) {
        Some((start, end)) => slots
            .iter()
            .filter(|s| (start..end).contains(&s.def_at))
            .collect(),
        None => biggest_stack_cluster(&slots).iter().collect(),
    };
    Ok(hero
        .into_iter()
        .filter(|s| !INV_DROP.iter().any(|d| s.slot.item.contains(d)))
        .map(|s| s.slot.clone())
        .collect())
}

pub(crate) fn apply(b: &mut [u8], slot: &Slot, count: i32) -> Result<()> {
    write_i32(b, slot.count_off, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{legacy_payload, sample_payload};

    #[test]
    fn picks_the_hero_cluster_and_drops_pseudo_items() {
        let p = sample_payload();
        let inv = find_player_inventory(&p).unwrap();
        let got: Vec<_> = inv.iter().map(|s| (s.item.as_str(), s.count)).collect();
        assert_eq!(
            got,
            [
                ("ItMi_Oldcoin_01", 250),
                ("ItFo_Apple", 3),
                ("ItFo_Apple", 5)
            ]
        );
    }

    #[test]
    fn apply_sets_the_count() {
        let mut p = sample_payload();
        let slot = find_player_inventory(&p).unwrap().remove(1);
        apply(&mut p, &slot, 77).unwrap();
        assert_eq!(find_player_inventory(&p).unwrap()[1].count, 77);
        crate::validate(&p).unwrap();
    }

    #[test]
    fn a_richer_npc_does_not_take_over() {
        let mut p = sample_payload();
        let npc_coins = all_item_slots(&p).unwrap()[4].slot.clone();
        apply(&mut p, &npc_coins, 9999).unwrap();
        let inv = find_player_inventory(&p).unwrap();
        assert_eq!(inv[0].count, 250);
    }

    #[test]
    fn falls_back_to_biggest_stack_without_saved_players() {
        let p = legacy_payload();
        assert!(hero_inventory_span(&p).is_none());
        let got: Vec<_> = find_player_inventory(&p)
            .unwrap()
            .into_iter()
            .map(|s| s.count)
            .collect();
        assert_eq!(got, [250, 3]);
    }
}
