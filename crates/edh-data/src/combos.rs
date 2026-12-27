//! Commander Spellbook combos, from the full variants dump downloaded by `sync`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::cards::CardDb;
use crate::storage::{open_maybe_gz, read_json_gz, write_json_gz};

/// 2: the templates a combo requires are kept by name and Scryfall query ([`ComboDb::templates`]).
pub const COMBOS_SCHEMA: u32 = 2;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ComboCard {
    pub name: String,
    /// Spellbook zone letters: B(attlefield), H(and), G(raveyard), C(ommand zone), L(ibrary), E(xile).
    pub zones: String,
    #[serde(default)]
    pub must_be_commander: bool,
}

/// A combo piece Spellbook leaves generic, "any card like this" ([`ComboDb::templates`]), and how
/// many such cards the combo needs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Requirement {
    pub template: u32,
    pub quantity: u32,
}

/// A Spellbook template: "Instant or Sorcery that untaps a Creature", and the Scryfall search for
/// the cards that fit it, when Spellbook gives one (162 of its 186 templates, in December 2026).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Template {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Combo {
    pub id: String,
    pub cards: Vec<ComboCard>,
    #[serde(default)]
    pub requires: Vec<Requirement>,
    /// Feature ids; names live in [`ComboDb::features`].
    pub produces: Vec<u32>,
    pub mana_value_needed: f64,
    #[serde(default)]
    pub notable_prerequisites: String,
    /// Spellbook's own bracket tag: E(xhibition), C(ore), O(ddball), P(owerful), S(picy), R(uthless), B(anned).
    /// Empty once Spellbook drops the tags for [`Combo::bracket`].
    pub bracket_tag: String,
    /// The lowest bracket Spellbook allows the combo in under WotC's brackets of December 14, 2026
    /// (or leaves to a judgement call). Spellbook plans this field to replace the tags
    /// (commander-spellbook-backend PR #1341, open as of 2026-12-26).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket: Option<u8>,
    #[serde(default)]
    pub popularity: Option<u64>,
}

impl Combo {
    pub fn card_names(&self) -> impl Iterator<Item = &str> {
        self.cards.iter().map(|c| c.name.as_str())
    }
}

#[derive(Serialize, Deserialize)]
pub struct ComboDb {
    pub schema: u32,
    pub built: u64,
    pub source_timestamp: String,
    pub features: BTreeMap<u32, String>,
    /// The templates combos require ([`Combo::requires`]), by id: every one a combo requires is
    /// here ([`ComboDb::new`] and [`ComboDb::load`] check).
    #[serde(default)]
    pub templates: BTreeMap<u32, Template>,
    pub combos: Vec<Combo>,
    /// Each combo under one of its cards: the one that appears in the fewest combos.
    #[serde(skip)]
    by_card: HashMap<String, Vec<usize>>,
}

impl ComboDb {
    /// A database of `combos`, built now. An error if a combo requires a template `templates`
    /// doesn't have.
    pub fn new(
        source_timestamp: String,
        features: BTreeMap<u32, String>,
        templates: BTreeMap<u32, Template>,
        combos: Vec<Combo>,
    ) -> Result<Self> {
        let built = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let db = Self {
            schema: COMBOS_SCHEMA,
            built,
            source_timestamp,
            features,
            templates,
            combos,
            by_card: HashMap::new(),
        };
        db.finish()
    }

    /// What every database needs, built or read: each template a combo requires is there, and the
    /// combos are indexed.
    fn finish(mut self) -> Result<Self> {
        for c in &self.combos {
            if let Some(r) = c.requires.iter().find(|r| !self.templates.contains_key(&r.template)) {
                bail!("combo {} requires template {}, which the combo database doesn't have", c.id, r.template);
            }
        }
        self.reindex();
        Ok(self)
    }

    fn reindex(&mut self) {
        // A combo is only included when all its cards are, so it's enough to look at it once,
        // under its card that appears in the fewest combos. Filing it under every card made a
        // deck with Sol Ring re-check thousands of combos it can't have.
        let mut uses: HashMap<&str, usize> = HashMap::new();
        for c in &self.combos {
            for name in c.card_names().collect::<HashSet<_>>() {
                *uses.entry(name).or_default() += 1;
            }
        }
        let mut by_card: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, c) in self.combos.iter().enumerate() {
            if let Some(rarest) = c.card_names().min_by_key(|n| (uses[n], *n)) {
                by_card.entry(rarest.to_string()).or_default().push(i);
            }
        }
        self.by_card = by_card;
    }

    /// The database `save` wrote; an error if it's incomplete (see [`ComboDb::new`]), which
    /// `sync` takes as missing and builds again.
    pub fn load(path: &Path) -> Result<Self> {
        let db: ComboDb = read_json_gz(path)?;
        db.finish().with_context(|| format!("checking {}", path.display()))
    }

    pub fn empty() -> Self {
        Self::new(String::new(), BTreeMap::new(), BTreeMap::new(), Vec::new())
            .expect("no combos, so none is incomplete")
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_json_gz(path, self)
    }

    pub fn age_days(&self) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        now.saturating_sub(self.built) / 86_400
    }

    /// A template, by the id a [`Requirement`] gives.
    pub fn template(&self, id: u32) -> Option<&Template> {
        self.templates.get(&id)
    }

    pub fn feature_name(&self, id: u32) -> &str {
        self.features.get(&id).map(String::as_str).unwrap_or("?")
    }

    /// Combos whose every card is in the deck — what Spellbook's find-my-combos calls "included".
    /// `deck` and `commanders` hold canonical card names; templates are not checked, exactly like
    /// the site, and cards that must be the commander have to be one.
    pub fn included(&self, deck: &HashSet<String>, commanders: &HashSet<String>) -> Vec<&Combo> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for name in deck {
            for &i in self.by_card.get(name).into_iter().flatten() {
                if !seen.insert(i) {
                    continue;
                }
                let c = &self.combos[i];
                let ok = c
                    .cards
                    .iter()
                    .all(|cc| deck.contains(&cc.name) && (!cc.must_be_commander || commanders.contains(&cc.name)));
                if ok {
                    out.push(c);
                }
            }
        }
        out.sort_by(|a, b| a.cards.len().cmp(&b.cards.len()).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// [`ComboDb::included`] the slow way, checking every combo (for tests).
    #[cfg(test)]
    fn included_by_scanning(&self, deck: &HashSet<String>, commanders: &HashSet<String>) -> Vec<&Combo> {
        let mut out: Vec<&Combo> = self
            .combos
            .iter()
            .filter(|c| {
                c.cards
                    .iter()
                    .all(|cc| deck.contains(&cc.name) && (!cc.must_be_commander || commanders.contains(&cc.name)))
            })
            .collect();
        out.sort_by(|a, b| a.cards.len().cmp(&b.cards.len()).then_with(|| a.id.cmp(&b.id)));
        out
    }
}

// --- building from the Spellbook dump -------------------------------------------------------------

#[derive(Deserialize)]
struct RawDump {
    #[serde(default)]
    timestamp: String,
    variants: Vec<RawVariant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawVariant {
    id: String,
    status: String,
    uses: Vec<RawUse>,
    #[serde(default)]
    requires: Vec<RawRequire>,
    #[serde(default)]
    produces: Vec<RawProduce>,
    #[serde(default)]
    mana_value_needed: Option<f64>,
    #[serde(default)]
    notable_prerequisites: Option<String>,
    #[serde(default)]
    bracket_tag: Option<String>,
    #[serde(default)]
    bracket: Option<u8>,
    #[serde(default)]
    popularity: Option<u64>,
    #[serde(default)]
    legalities: HashMap<String, bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUse {
    card: RawNamed,
    #[serde(default)]
    zone_locations: Vec<String>,
    #[serde(default)]
    must_be_commander: bool,
}

#[derive(Deserialize)]
struct RawNamed {
    name: String,
}

#[derive(Deserialize)]
struct RawRequire {
    template: RawTemplate,
    #[serde(default)]
    quantity: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTemplate {
    id: u32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    scryfall_query: Option<String>,
}

#[derive(Deserialize)]
struct RawProduce {
    feature: RawFeature,
}

#[derive(Deserialize)]
struct RawFeature {
    id: u32,
    name: String,
}

pub fn build_from_dump(path: &Path, cards: Option<&CardDb>) -> Result<ComboDb> {
    let reader = open_maybe_gz(path)?;
    let dump: RawDump = serde_json::from_reader(reader).context("parsing the Commander Spellbook dump")?;
    let mut features = BTreeMap::new();
    let mut templates = BTreeMap::new();
    let mut combos = Vec::with_capacity(dump.variants.len());
    let canon = |n: &str| -> String {
        cards.and_then(|db| db.canonical(n)).map(str::to_string).unwrap_or_else(|| n.to_string())
    };
    for v in dump.variants {
        // find-my-combos only ever returns OK variants, and the site only considers commander-legal ones.
        if v.status != "OK" || v.legalities.get("commander") == Some(&false) {
            continue;
        }
        let produces = v
            .produces
            .into_iter()
            .map(|p| {
                features.entry(p.feature.id).or_insert(p.feature.name);
                p.feature.id
            })
            .collect();
        combos.push(Combo {
            id: v.id,
            cards: v
                .uses
                .into_iter()
                .map(|u| ComboCard {
                    name: canon(&u.card.name),
                    zones: u.zone_locations.concat(),
                    must_be_commander: u.must_be_commander,
                })
                .collect(),
            requires: v
                .requires
                .into_iter()
                .map(|r| {
                    let RawTemplate { id, name, scryfall_query } = r.template;
                    let query = scryfall_query.filter(|q| !q.trim().is_empty());
                    templates.entry(id).or_insert(Template { name, query });
                    Requirement { template: id, quantity: r.quantity.unwrap_or(1) }
                })
                .collect(),
            produces,
            mana_value_needed: v.mana_value_needed.unwrap_or(0.0),
            notable_prerequisites: v.notable_prerequisites.unwrap_or_default(),
            // Without a tag or a bracket, assume the worst, as Spellbook's own "R" default does.
            bracket_tag: v.bracket_tag.unwrap_or_else(|| if v.bracket.is_some() { String::new() } else { "R".into() }),
            bracket: v.bracket,
            popularity: v.popularity,
        });
    }
    ComboDb::new(dump.timestamp, features, templates, combos)
}

pub fn bracket_tag_name(tag: &str) -> &'static str {
    match tag {
        "E" => "Exhibition",
        "C" => "Core",
        "O" => "Oddball",
        "P" => "Powerful",
        "S" => "Spicy",
        "R" => "Ruthless",
        "B" => "Banned",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(id: &str, cards: &[(&str, bool)]) -> Combo {
        Combo {
            id: id.into(),
            cards: cards
                .iter()
                .map(|(n, cmdr)| ComboCard { name: n.to_string(), zones: "B".into(), must_be_commander: *cmdr })
                .collect(),
            produces: vec![1],
            bracket_tag: "S".into(),
            ..Default::default()
        }
    }

    #[test]
    fn included_needs_every_card_and_commander_roles() {
        let db = ComboDb::new(
            String::new(),
            BTreeMap::from([(1, "Infinite mana".to_string())]),
            BTreeMap::new(),
            vec![
                combo("a", &[("A", false), ("B", false)]),
                combo("b", &[("A", true), ("C", false)]),
                combo("c", &[("A", false), ("D", false)]),
            ],
        )
        .unwrap();
        let deck: HashSet<String> = ["A", "B", "C"].iter().map(|s| s.to_string()).collect();
        let none = HashSet::new();
        let ids: Vec<_> = db.included(&deck, &none).iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, vec!["a"]);
        let cmdr: HashSet<String> = ["A".to_string()].into();
        let ids: Vec<_> = db.included(&deck, &cmdr).iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn included_finds_what_checking_every_combo_finds() {
        // "Common" is in every combo; each other card in only a few. Combos are filed under their
        // rarest card, so decks with and without that card must still get exactly the combos a
        // full scan would find.
        let mut combos = Vec::new();
        for i in 0..40 {
            let a = format!("Rare {}", i % 7);
            let b = format!("Rare {}", (i * 3 + 1) % 11);
            combos.push(combo(&format!("c{i}"), &[("Common", i % 13 == 0), (&a, false), (&b, false)]));
        }
        combos.push(combo("pair", &[("Common", false), ("Rare 3", false)]));
        let db = ComboDb::new(String::new(), BTreeMap::new(), BTreeMap::new(), combos).unwrap();
        let names = |v: &[&str]| -> HashSet<String> { v.iter().map(|s| s.to_string()).collect() };
        let ids = |v: Vec<&Combo>| -> Vec<String> { v.into_iter().map(|c| c.id.clone()).collect() };
        let decks = [
            names(&["Common", "Rare 1", "Rare 3", "Rare 4", "Rare 6"]),
            names(&["Common", "Rare 0", "Rare 1", "Rare 2", "Rare 3", "Rare 5", "Rare 7", "Rare 10"]),
            names(&["Rare 0", "Rare 1", "Rare 2", "Rare 3"]),
            names(&["Common"]),
        ];
        for commanders in [HashSet::new(), names(&["Common"])] {
            for deck in &decks {
                let found = ids(db.included(deck, &commanders));
                assert_eq!(found, ids(db.included_by_scanning(deck, &commanders)), "{deck:?}");
            }
        }
        assert!(ids(db.included(&decks[0], &HashSet::new())).contains(&"pair".to_string()));
        assert!(db.included(&decks[3], &HashSet::new()).is_empty());
    }

    #[test]
    fn dumps_with_bracket_tags_or_brackets_both_read() {
        // Today's dump has `bracketTag`; Spellbook's planned one (PR #1341) has `bracket` instead.
        let dump = r#"{"timestamp": "t", "variants": [
            {"id": "old", "status": "OK", "uses": [{"card": {"name": "A"}}], "bracketTag": "S"},
            {"id": "new", "status": "OK", "uses": [{"card": {"name": "A"}}], "bracket": 4},
            {"id": "neither", "status": "OK", "uses": [{"card": {"name": "A"}}]}
        ]}"#;
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), dump).unwrap();
        let db = build_from_dump(file.path(), None).unwrap();
        let got: Vec<(&str, &str, Option<u8>)> =
            db.combos.iter().map(|c| (c.id.as_str(), c.bracket_tag.as_str(), c.bracket)).collect();
        assert_eq!(got, [("old", "S", None), ("new", "", Some(4)), ("neither", "R", None)]);
    }

    #[test]
    fn a_combo_requiring_a_template_the_database_lacks_is_an_error_built_or_loaded() {
        let needing = |template: u32| Combo {
            requires: vec![Requirement { template, quantity: 1 }],
            ..combo("5534--28", &[("Stella Lee, Wild Card", false)])
        };
        let untapper =
            BTreeMap::from([(28, Template { name: "Instant or Sorcery that untaps a Creature".into(), query: None })]);
        let build = |templates: BTreeMap<u32, Template>| {
            ComboDb::new(String::new(), BTreeMap::new(), templates, vec![needing(28)])
        };
        assert!(build(untapper.clone()).is_ok(), "every template the combo requires is there");
        let e = build(BTreeMap::new()).err().expect("the combo's template is missing").to_string();
        assert!(
            e.contains("5534--28") && e.contains("template 28"),
            "the error should name the combo and the template: {e}"
        );

        // A file without it (written by a build that lost it, or edited) doesn't load, so that sync
        // takes it as missing and builds it again, rather than every combo naming "a generic piece".
        let mut db = build(untapper).unwrap();
        db.templates.clear();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("combos.json.gz");
        db.save(&path).unwrap();
        let e = format!("{:#}", ComboDb::load(&path).err().expect("an incomplete file should not load"));
        assert!(e.contains("template 28"), "loading should say what's missing: {e}");
    }

    #[test]
    fn templates_keep_their_name_and_scryfall_query() {
        let dump = r#"{"timestamp": "t", "variants": [
            {"id": "5534--28", "status": "OK", "uses": [{"card": {"name": "Stella Lee, Wild Card"}}],
             "requires": [{"template": {"id": 28, "name": "Instant or Sorcery that untaps a Creature",
                 "scryfallQuery": "(t:instant or t:sorcery) otag:untapper-creature"}, "quantity": 1}]},
            {"id": "5881--101", "status": "OK", "uses": [{"card": {"name": "Anzrag, the Quake-Mole"}}],
             "requires": [{"template": {"id": 101, "name": "Card Preventing Combat Damage Dealt To/By a Creature",
                 "scryfallQuery": null}, "quantity": 2}]}
        ]}"#;
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), dump).unwrap();
        let db = build_from_dump(file.path(), None).unwrap();
        let untapper = db.template(28).expect("template 28 should be kept with its combo");
        assert_eq!(untapper.name, "Instant or Sorcery that untaps a Creature");
        assert_eq!(untapper.query.as_deref(), Some("(t:instant or t:sorcery) otag:untapper-creature"));
        assert_eq!(db.template(101).map(|t| t.query.clone()), Some(None), "a template without a query has none");
        assert_eq!(db.combos[1].requires, [Requirement { template: 101, quantity: 2 }]);
    }
}
