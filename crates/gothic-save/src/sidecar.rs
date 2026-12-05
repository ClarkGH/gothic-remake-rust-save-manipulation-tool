use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::error::Error;
use crate::limits::{MAX_SECTION_ENTRIES, MAX_SIDECAR_BYTES};

pub const FORMAT: i64 = 1;

const HEADER: &str = "\
# Gothic 1 Remake save edits. Change values, then build a new save with:
#   gothic-save pack <save.sav> <this file> -o <new.sav>
# Delete any line you don't want to touch; missing entries are left as they are.
# Quest states: None, Available, Running, Succeeded, Failed.
# Keys ending in #2, #3... are repeats, numbered in save order, so this file only
# works with the save it was exported from (see source_sha256).

";

/// The editable TOML file. Sections map in-game ids to values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    pub format: i64,
    #[serde(default)]
    pub source: String,
    pub source_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    #[serde(default)]
    pub attributes: BTreeMap<String, f64>,
    #[serde(default)]
    pub inventory: BTreeMap<String, i64>,
    #[serde(default)]
    pub quests: BTreeMap<String, String>,
    #[serde(default)]
    pub passages: BTreeMap<String, i64>,
}

fn sidecar_err(e: impl std::fmt::Display) -> Error {
    Error::Sidecar(e.to_string())
}

impl Sidecar {
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > MAX_SIDECAR_BYTES {
            return Err(sidecar_err(format!(
                "{} bytes exceeds the limit of {MAX_SIDECAR_BYTES}",
                text.len()
            )));
        }

        // Check the version first, so a newer file says so instead of naming an unknown field.
        #[derive(Deserialize)]
        struct Version {
            format: Option<toml::Value>,
        }
        let version: Version = toml::from_str(text).map_err(sidecar_err)?;
        match version.format {
            Some(toml::Value::Integer(FORMAT)) => {}
            Some(other) => {
                return Err(sidecar_err(format!(
                    "unsupported format {other}; expected {FORMAT}"
                )));
            }
            None => return Err(sidecar_err("missing `format`")),
        }

        let s: Sidecar = toml::from_str(text).map_err(sidecar_err)?;
        for (section, n) in [
            ("attributes", s.attributes.len()),
            ("inventory", s.inventory.len()),
            ("quests", s.quests.len()),
            ("passages", s.passages.len()),
        ] {
            if n > MAX_SECTION_ENTRIES {
                return Err(sidecar_err(format!(
                    "[{section}] has {n} entries; the limit is {MAX_SECTION_ENTRIES}"
                )));
            }
        }
        Ok(s)
    }

    pub fn to_toml(&self) -> Result<String> {
        let body = toml::to_string(self).map_err(sidecar_err)?;
        Ok(format!("{HEADER}{body}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Sidecar {
        Sidecar {
            format: FORMAT,
            source: "G1R-001.sav".into(),
            source_sha256: "ab".repeat(32),
            slot: Some("Slot 1".into()),
            attributes: [("Strength".into(), 10.5)].into(),
            inventory: [("ItFo_Apple#2".into(), 5)].into(),
            quests: [("Mod_A.OBJ_Find".into(), "Running".into())].into(),
            passages: [("GuardPassageWarning_SC".into(), 0)].into(),
        }
    }

    fn err(text: &str) -> String {
        Sidecar::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn round_trips_through_toml() {
        let text = sample().to_toml().unwrap();
        assert!(text.contains("\"Mod_A.OBJ_Find\" = \"Running\""), "{text}");
        assert!(text.contains("\"ItFo_Apple#2\" = 5"), "{text}");
        assert_eq!(Sidecar::parse(&text).unwrap(), sample());
    }

    #[test]
    fn missing_sections_mean_no_edits() {
        let s = Sidecar::parse("format = 1\nsource_sha256 = \"x\"\n").unwrap();
        assert!(s.attributes.is_empty() && s.quests.is_empty());
    }

    #[test]
    fn integer_attribute_values_are_accepted() {
        let s = Sidecar::parse("format = 1\nsource_sha256 = \"x\"\n[attributes]\nStrength = 42\n")
            .unwrap();
        assert_eq!(s.attributes["Strength"], 42.0);
    }

    #[test]
    fn rejects_other_formats() {
        assert!(
            err("format = 2\nsource_sha256 = \"x\"\nnew_thing = 1\n")
                .contains("unsupported format 2")
        );
        assert!(err("format = \"1\"\nsource_sha256 = \"x\"\n").contains("unsupported format"));
        assert!(err("source_sha256 = \"x\"\n").contains("missing `format`"));
    }

    #[test]
    fn rejects_unknown_fields_and_bad_types() {
        assert!(err("format = 1\nsource_sha256 = \"x\"\nskills = 1\n").contains("skills"));
        assert!(
            Sidecar::parse("format = 1\nsource_sha256 = \"x\"\n[inventory]\nA = 1.5\n").is_err()
        );
        assert!(
            Sidecar::parse("format = 1\nsource_sha256 = \"x\"\n[quests]\nA.B = \"Running\"\n")
                .is_err()
        );
    }

    #[test]
    fn rejects_oversize_text() {
        let text = format!("format = 1\n#{}\n", "x".repeat(MAX_SIDECAR_BYTES));
        assert!(err(&text).contains("exceeds the limit"));
    }

    #[test]
    fn rejects_too_many_entries() {
        let mut text = String::from("format = 1\nsource_sha256 = \"x\"\n[passages]\n");
        for i in 0..=MAX_SECTION_ENTRIES {
            text.push_str(&format!("F{i} = 0\n"));
        }
        assert!(err(&text).contains("limit is"));
    }
}
