//! Builds small GVAS payloads shaped like the parts of a real save each scanner looks for.

pub fn fs(s: &str) -> Vec<u8> {
    let mut v = ((s.len() + 1) as i32).to_le_bytes().to_vec();
    v.extend_from_slice(s.as_bytes());
    v.push(0);
    v
}

pub fn ty(name: &str, params: &[Vec<u8>]) -> Vec<u8> {
    let mut v = fs(name);
    v.extend_from_slice(&(params.len() as i32).to_le_bytes());
    for p in params {
        v.extend_from_slice(p);
    }
    v
}

pub fn prop(name: &str, typ: Vec<u8>, value: &[u8]) -> Vec<u8> {
    let mut v = fs(name);
    v.extend(typ);
    v.extend_from_slice(&(value.len() as i32).to_le_bytes());
    v.push(0);
    v.extend_from_slice(value);
    v
}

pub fn body(props: &[Vec<u8>]) -> Vec<u8> {
    let mut v = props.concat();
    v.extend(fs("None"));
    v
}

pub fn map(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut v = 0i32.to_le_bytes().to_vec();
    v.extend_from_slice(&(entries.len() as i32).to_le_bytes());
    for (k, val) in entries {
        v.extend_from_slice(k);
        v.extend_from_slice(val);
    }
    v
}

pub fn array(elems: &[Vec<u8>]) -> Vec<u8> {
    let mut v = (elems.len() as i32).to_le_bytes().to_vec();
    for e in elems {
        v.extend_from_slice(e);
    }
    v
}

pub fn payload(props: &[Vec<u8>]) -> Vec<u8> {
    let mut v = fs("/Script/G1R.SaveGame");
    v.push(0);
    v.extend(body(props));
    v.extend_from_slice(&[0; 4]);
    v
}

fn t(name: &str) -> Vec<u8> {
    ty(name, &[])
}

fn struct_of(name: &str) -> Vec<u8> {
    ty("StructProperty", &[t(name)])
}

fn float_prop(name: &str, v: f32) -> Vec<u8> {
    prop(name, t("FloatProperty"), &v.to_le_bytes())
}

fn int_prop(name: &str, v: i32) -> Vec<u8> {
    prop(name, t("IntProperty"), &v.to_le_bytes())
}

fn attr(name: &str, v: f32) -> (Vec<u8>, Vec<u8>) {
    (
        fs(name),
        body(&[float_prop("BaseValue", v), float_prop("CurrentValue", v)]),
    )
}

fn attr_set(set: &str, attrs: &[(Vec<u8>, Vec<u8>)]) -> (Vec<u8>, Vec<u8>) {
    let typ = ty(
        "MapProperty",
        &[t("NameProperty"), struct_of("GameplayAttributeData")],
    );
    (
        fs(&format!("/Script/G1R.AttributeSet_{set}")),
        body(&[prop("Attributes", typ, &map(attrs))]),
    )
}

fn slot(item: &str, count: i32, id: i32) -> Vec<u8> {
    body(&[
        prop(
            "m_ItemDefinition",
            t("ObjectProperty"),
            &fs(&format!("/Script/Angelscript.{item}")),
        ),
        int_prop("m_ItemCount", count),
        int_prop("m_Id", id),
    ])
}

fn slots(name: &str, items: &[(&str, i32)]) -> Vec<u8> {
    let elems: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, &(it, n))| slot(it, n, i as i32))
        .collect();
    prop(
        name,
        ty("ArrayProperty", &[struct_of("ItemSlot")]),
        &array(&elems),
    )
}

fn story(flags: &[(&str, i32)]) -> Vec<u8> {
    let entries: Vec<_> = flags
        .iter()
        .map(|&(n, v)| (fs(n), v.to_le_bytes().to_vec()))
        .collect();
    prop(
        "StoryPropertyValues",
        ty("MapProperty", &[t("NameProperty"), t("IntProperty")]),
        &map(&entries),
    )
}

fn quest_state(state: &str) -> Vec<u8> {
    let typ = ty(
        "EnumProperty",
        &[ty("EQuestState", &[t("/Script/G1R")]), t("ByteProperty")],
    );
    body(&[prop(
        "CurrentState",
        typ,
        &fs(&format!("EQuestState::{state}")),
    )])
}

fn instanced(inner: Vec<u8>) -> Vec<u8> {
    let mut v = fs("/Script/G1R.QuestObjective");
    v.extend_from_slice(&(inner.len() as i32).to_le_bytes());
    v.extend(inner);
    v
}

/// `m_SavedPlayers` with one player whose `m_Inventory` holds `inventory`.
fn saved_player(inventory: Vec<u8>) -> Vec<u8> {
    let player = body(&[prop(
        "m_Inventory",
        struct_of("ReplicatedInventoryMap"),
        &body(&[inventory]),
    )]);
    prop(
        "m_SavedPlayers",
        ty("ArrayProperty", &[struct_of("PlayerSaveData")]),
        &array(&[player]),
    )
}

/// Item slots with no `m_SavedPlayers`, so only upstream's biggest-stack guess applies.
pub fn legacy_payload() -> Vec<u8> {
    payload(&[
        slots(
            "HeroInventory",
            &[("ItMi_Oldcoin_01", 250), ("ItFo_Apple", 3)],
        ),
        prop("Filler", t("StrProperty"), &fs(&"x".repeat(0x5000))),
        slots("NpcInventory", &[("ItMi_Oldcoin_01", 40)]),
    ])
}

/// Everything v0 edits, with the awkward cases: a stat name in two sets, a hidden stat,
/// an item class in two slots, an NPC cluster, a flag in two maps, and quests reached
/// through a struct, a map, an InstancedStruct and keyless arrays.
pub fn sample_payload() -> Vec<u8> {
    let sets = map(&[
        attr_set(
            "Strength",
            &[
                attr("Strength", 10.0),
                attr("Critical_Fists", 5.0),
                attr("Level", 1.0),
            ],
        ),
        attr_set(
            "Health",
            &[
                attr("Health", 40.0),
                attr("MaxHealth", 40.0),
                attr("Level", 2.0),
            ],
        ),
    ]);
    let sets_typ = ty(
        "MapProperty",
        &[t("StrProperty"), struct_of("AttributeSet")],
    );
    let hero = body(&[prop("AttributeSetsByClass", sets_typ, &sets)]);
    let characters = prop(
        "Characters",
        ty(
            "MapProperty",
            &[t("StrProperty"), struct_of("CharacterState")],
        ),
        &map(&[(fs("Hero"), hero)]),
    );

    let objectives = prop(
        "Objectives",
        ty(
            "MapProperty",
            &[t("StrProperty"), struct_of("QuestObjective")],
        ),
        &map(&[
            (fs("Mod_A.OBJ_Find"), quest_state("Running")),
            (fs("Mod_A.OBJ_Return"), quest_state("None")),
        ]),
    );
    let quest_log = prop("QuestLog", struct_of("QuestLog"), &body(&[objectives]));
    let inst = prop(
        "InstancedObjectives",
        ty(
            "MapProperty",
            &[t("StrProperty"), struct_of("InstancedStruct")],
        ),
        &map(&[(fs("Mod_B.OBJ_Inst"), instanced(quest_state("Available")))]),
    );
    let journal = |name: &str, state: &str| {
        prop(
            name,
            ty("ArrayProperty", &[struct_of("JournalEntry")]),
            &array(&[quest_state(state)]),
        )
    };

    payload(&[
        characters,
        saved_player(slots(
            "m_Slots",
            &[
                ("ItMi_Oldcoin_01", 250),
                ("ItFo_Apple", 3),
                ("ItFo_Apple", 5),
                ("ItMw_NoWeapon", 1),
            ],
        )),
        prop("Filler", t("StrProperty"), &fs(&"x".repeat(0x5000))),
        slots(
            "NpcInventory",
            &[("ItMi_Oldcoin_01", 40), ("ItFo_Apple", 1)],
        ),
        story(&[
            ("GuardPassageWarning_SC", 0),
            ("SwampCampTemple_Permision", 1),
        ]),
        prop(
            "Area2",
            struct_of("AreaMemory"),
            &body(&[story(&[("GuardPassageWarning_SC", 0)])]),
        ),
        quest_log,
        inst,
        journal("JournalA", "Running"),
        journal("JournalB", "Failed"),
    ])
}
