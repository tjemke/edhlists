//! The lands of Wizards' Commander precons, from [MTGJSON](https://mtgjson.com)'s deck files:
//! what `Power*` can price a deck's lands against when asked to (`--lands precon`).
//!
//! `sync` keeps `precon-lands.json.gz`, the land list of every Commander precon with its
//! commanders' colour identity. MTGJSON's deck list says which decks there are; only decks the
//! database hasn't seen yet are downloaded (about 170 KB each, gzipped), so a later `sync` costs a
//! request or two.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::http::{Http, ensure_online};
use crate::mana::ColorSet;
use crate::progress::Progress;
use crate::storage::{read_json_gz, write_json_gz};

pub const MTGJSON_DECK_LIST: &str = "https://mtgjson.com/api/v5/DeckList.json";
/// Bump when [`PreconDeck`] changes: an older database is then read from scratch on `sync`.
pub const PRECONS_SCHEMA: u32 = 1;

/// MTGJSON's deck types that are Commander precons.
const COMMANDER_TYPES: [&str; 2] = ["Commander Deck", "MTGO Commander Deck"];

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PreconDb {
    pub schema: u32,
    /// Unix seconds when this database was last brought up to date.
    pub built: i64,
    pub decks: Vec<PreconDeck>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreconDeck {
    /// MTGJSON's file name for the deck (`DraconicDomination_C17`): how a later `sync` knows it.
    pub file: String,
    pub name: String,
    pub set: String,
    pub released: String,
    pub commanders: Vec<String>,
    /// The commanders' colour identity, together, in WUBRG order ("" for colourless).
    pub identity: String,
    /// The main deck's lands (by the front face's type), one entry per name.
    pub lands: Vec<(String, u32)>,
}

impl PreconDb {
    pub fn load(path: &Path) -> Result<Self> {
        read_json_gz(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json_gz(path, self)
    }

    /// The precons of exactly this colour identity, each land list once: a reprint or Collector's
    /// Edition with the same lands as an earlier deck doesn't count twice.
    pub fn of_identity(&self, identity: &ColorSet) -> Vec<&PreconDeck> {
        let identity = identity.to_string();
        let mut seen = HashSet::new();
        self.decks.iter().filter(|d| d.identity == identity && seen.insert(&d.lands)).collect()
    }
}

/// One deck file's precon, if it's a Commander deck with a commander.
pub fn parse_deck(v: &Value, file: &str) -> Option<PreconDeck> {
    let data = &v["data"];
    let commanders: Vec<&Value> = data["commander"].as_array()?.iter().collect();
    if commanders.is_empty() {
        return None;
    }
    let identity: ColorSet = ColorSet::from_codes(
        commanders.iter().flat_map(|c| c["colorIdentity"].as_array().into_iter().flatten()).filter_map(Value::as_str),
    );
    let mut lands: BTreeMap<String, u32> = BTreeMap::new();
    for card in data["mainBoard"].as_array().into_iter().flatten() {
        let is_land = card["types"].as_array().into_iter().flatten().any(|t| t.as_str() == Some("Land"));
        let Some(name) = card["name"].as_str() else { continue };
        if is_land {
            *lands.entry(name.to_string()).or_default() += card["count"].as_u64().unwrap_or(1) as u32;
        }
    }
    Some(PreconDeck {
        file: file.to_string(),
        name: data["name"].as_str().unwrap_or(file).to_string(),
        set: data["code"].as_str().unwrap_or_default().to_string(),
        released: data["releaseDate"].as_str().unwrap_or_default().to_string(),
        commanders: commanders.iter().filter_map(|c| c["name"].as_str().map(String::from)).collect(),
        identity: identity.to_string(),
        lands: lands.into_iter().collect(),
    })
}

/// MTGJSON's Commander decks in its deck list: (file name, deck name).
pub fn commander_decks(list: &Value) -> Vec<(String, String)> {
    list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["type"].as_str().is_some_and(|t| COMMANDER_TYPES.contains(&t)))
        .filter_map(|d| Some((d["fileName"].as_str()?.to_string(), d["name"].as_str().unwrap_or_default().to_string())))
        .collect()
}

/// Bring the precon database at `path` up to date: download the decks it doesn't have yet.
pub fn sync_precons(http: &Http, path: &Path, progress: &dyn Progress) -> Result<PreconDb> {
    ensure_online(http, "downloading MTGJSON's precons")?;
    let mut db = match PreconDb::load(path) {
        Ok(db) if db.schema == PRECONS_SCHEMA => db,
        _ => PreconDb { schema: PRECONS_SCHEMA, ..Default::default() },
    };
    progress.step("downloading MTGJSON's deck list");
    let list: Value = serde_json::from_slice(&http.get_bytes(MTGJSON_DECK_LIST)?).context("MTGJSON's deck list")?;
    let known: HashSet<String> = db.decks.iter().map(|d| d.file.clone()).collect();
    let new: Vec<(String, String)> = commander_decks(&list).into_iter().filter(|(f, _)| !known.contains(f)).collect();
    if !new.is_empty() {
        progress.step(&format!("downloading {} Commander precons from MTGJSON (~170 KB each)", new.len()));
    }
    for (file, name) in &new {
        let url = format!("https://mtgjson.com/api/v5/decks/{file}.json.gz");
        let mut json = String::new();
        flate2::read::GzDecoder::new(&http.get_bytes(&url)?[..])
            .read_to_string(&mut json)
            .with_context(|| format!("MTGJSON's {name}"))?;
        let v: Value = serde_json::from_str(&json).with_context(|| format!("MTGJSON's {name}"))?;
        if let Some(deck) = parse_deck(&v, file) {
            db.decks.push(deck);
        }
    }
    db.decks.sort_by(|a, b| (&a.released, &a.file).cmp(&(&b.released, &b.file)));
    db.built = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    db.save(path)?;
    progress.note(&format!("  {} Commander precons ({} new)", db.decks.len(), new.len()));
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck_file() -> Value {
        serde_json::json!({"data": {
        "name": "Draconic Domination", "code": "C17", "releaseDate": "2017-08-25",
        "commander": [{"name": "The Ur-Dragon", "colorIdentity": ["W", "U", "B", "R", "G"]}],
        "mainBoard": [
            {"name": "Forest", "count": 3, "types": ["Land"]},
            {"name": "Forest", "count": 2, "types": ["Land"]},
            {"name": "Crumbling Necropolis", "count": 1, "types": ["Land"]},
            {"name": "Dragonlord's Servant", "count": 1, "types": ["Creature"]},
            {"name": "Dryad Arbor", "count": 1, "types": ["Land", "Creature"]}
        ]}})
    }

    #[test]
    fn a_precon_keeps_its_lands_once_per_name_and_its_commanders_identity() {
        let deck = parse_deck(&deck_file(), "DraconicDomination_C17").unwrap();
        assert_eq!(deck.identity, "WUBRG");
        assert_eq!((deck.name.as_str(), deck.set.as_str()), ("Draconic Domination", "C17"));
        let want = [("Crumbling Necropolis", 1), ("Dryad Arbor", 1), ("Forest", 5)];
        assert_eq!(deck.lands, want.map(|(n, q)| (n.to_string(), q)), "printings of a land should add up");
    }

    #[test]
    fn only_commander_decks_are_listed_and_a_reprint_counts_once() {
        let list = serde_json::json!({"data": [
            {"fileName": "A_C17", "name": "A", "type": "Commander Deck"},
            {"fileName": "B_M3C", "name": "B", "type": "Commander Deck"},
            {"fileName": "Old_TD0", "name": "Old", "type": "MTGO Commander Deck"},
            {"fileName": "Brawl_ELD", "name": "Brawl", "type": "Brawl Deck"},
            {"fileName": "Theme_M20", "name": "Theme", "type": "Theme Deck"}
        ]});
        let files: Vec<String> = commander_decks(&list).into_iter().map(|(f, _)| f).collect();
        assert_eq!(files, ["A_C17", "B_M3C", "Old_TD0"]);

        let deck = parse_deck(&deck_file(), "A_C17").unwrap();
        let reprint = PreconDeck { file: "A_CMA".into(), set: "CMA".into(), ..deck.clone() };
        let db = PreconDb { decks: vec![deck, reprint], ..Default::default() };
        assert_eq!(db.of_identity(&ColorSet::all()).len(), 1, "a reprint with the same lands should count once");
        assert!(db.of_identity(&ColorSet::from_codes(["G"])).is_empty());
    }
}
