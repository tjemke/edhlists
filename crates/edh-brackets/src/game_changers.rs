//! The Game Changers lists, as WotC published them.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The categories the December 14, 2026 update sorted Game Changers into. WotC files each card
/// under one; only [`GameChangerCategory::FastMana`] has limits of its own. Scryfall carries the
/// category on each card (`game_changer_category`) under the names [`GameChangerCategory::id`]
/// returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GameChangerCategory {
    Disruption,
    Tutor,
    /// Resource Advantage.
    Advantage,
    /// Permanent Fast Mana. Sol Ring is "not a Game Changer and is not counted as Permanent Fast
    /// Mana".
    FastMana,
    /// Combo Pieces.
    Combo,
}

impl GameChangerCategory {
    pub const ALL: [GameChangerCategory; 5] = [
        GameChangerCategory::Disruption,
        GameChangerCategory::Tutor,
        GameChangerCategory::Advantage,
        GameChangerCategory::FastMana,
        GameChangerCategory::Combo,
    ];

    /// Scryfall's name for it: `fastmana`, `tutor`, ….
    pub fn id(self) -> &'static str {
        match self {
            GameChangerCategory::Disruption => "disruption",
            GameChangerCategory::Tutor => "tutor",
            GameChangerCategory::Advantage => "advantage",
            GameChangerCategory::FastMana => "fastmana",
            GameChangerCategory::Combo => "combo",
        }
    }

    /// WotC's name for it: "Permanent Fast Mana", ….
    pub fn name(self) -> &'static str {
        match self {
            GameChangerCategory::Disruption => "Disruption",
            GameChangerCategory::Tutor => "Tutors",
            GameChangerCategory::Advantage => "Resource Advantage",
            GameChangerCategory::FastMana => "Permanent Fast Mana",
            GameChangerCategory::Combo => "Combo Pieces",
        }
    }

    /// From Scryfall's name; `None` for one this code doesn't know.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }
}

/// Stored as Scryfall's name.
impl Serialize for GameChangerCategory {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

impl<'de> Deserialize<'de> for GameChangerCategory {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::from_id(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown Game Changer category '{s}'")))
    }
}

impl fmt::Display for GameChangerCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The first Game Changers list, of February 11, 2025 (40 cards). Names as Scryfall writes them.
pub(crate) const GAME_CHANGERS_INITIAL: &[&str] = &[
    "Drannith Magistrate",
    "Enlightened Tutor",
    "Serra's Sanctum",
    "Smothering Tithe",
    "Trouble in Pairs",
    "Cyclonic Rift",
    "Expropriate",
    "Force of Will",
    "Fierce Guardianship",
    "Rhystic Study",
    "Thassa's Oracle",
    "Urza, Lord High Artificer",
    "Mystical Tutor",
    "Jin-Gitaxias, Core Augur",
    "Bolas's Citadel",
    "Demonic Tutor",
    "Imperial Seal",
    "Opposition Agent",
    "Tergrid, God of Fright",
    "Vampiric Tutor",
    "Ad Nauseam",
    "Jeska's Will",
    "Underworld Breach",
    "Survival of the Fittest",
    "Vorinclex, Voice of Hunger",
    "Gaea's Cradle",
    "Kinnan, Bonder Prodigy",
    "Yuriko, the Tiger's Shadow",
    "Winota, Joiner of Forces",
    "Grand Arbiter Augustin IV",
    "Ancient Tomb",
    "Chrome Mox",
    "The One Ring",
    "The Tabernacle at Pendrell Vale",
    "Trinisphere",
    "Grim Monolith",
    "Lion's Eye Diamond",
    "Mox Diamond",
    "Mana Vault",
    "Glacial Chasm",
];

/// The Game Changers as the February 9, 2026 revision left them (53 cards): the last list before
/// the December 2026 overhaul. Names as Scryfall writes them, front face only.
pub const GAME_CHANGERS_FEB_2026: &[&str] = &[
    "Ad Nauseam",
    "Ancient Tomb",
    "Aura Shards",
    "Biorhythm",
    "Bolas's Citadel",
    "Braids, Cabal Minion",
    "Chrome Mox",
    "Coalition Victory",
    "Consecrated Sphinx",
    "Crop Rotation",
    "Cyclonic Rift",
    "Demonic Tutor",
    "Drannith Magistrate",
    "Enlightened Tutor",
    "Farewell",
    "Field of the Dead",
    "Fierce Guardianship",
    "Force of Will",
    "Gaea's Cradle",
    "Gamble",
    "Gifts Ungiven",
    "Glacial Chasm",
    "Grand Arbiter Augustin IV",
    "Grim Monolith",
    "Humility",
    "Imperial Seal",
    "Intuition",
    "Jeska's Will",
    "Lion's Eye Diamond",
    "Mana Vault",
    "Mishra's Workshop",
    "Mox Diamond",
    "Mystical Tutor",
    "Narset, Parter of Veils",
    "Natural Order",
    "Necropotence",
    "Notion Thief",
    "Opposition Agent",
    "Orcish Bowmasters",
    "Panoptic Mirror",
    "Rhystic Study",
    "Seedborn Muse",
    "Serra's Sanctum",
    "Smothering Tithe",
    "Survival of the Fittest",
    "Teferi's Protection",
    "Tergrid, God of Fright",
    "Thassa's Oracle",
    "The One Ring",
    "The Tabernacle at Pendrell Vale",
    "Underworld Breach",
    "Vampiric Tutor",
    "Worldly Tutor",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The Game Changers after every revision up to and including `date` (`YYYY-MM-DD`), sorted;
    /// empty before the first.
    fn game_changers_after(date: &str) -> Vec<&'static str> {
        let mut list: Vec<&'static str> = Vec::new();
        for r in crate::REVISIONS.iter().filter(|r| r.date <= date) {
            list.retain(|c| !r.game_changers_removed.contains(c));
            list.extend(r.game_changers_added.iter().filter(|c| !list.contains(c)).collect::<Vec<_>>());
        }
        list.sort_unstable();
        list
    }

    #[test]
    fn each_revision_leaves_the_list_it_published() {
        let count = |date| game_changers_after(date).len();
        assert_eq!(count("2025-02-10"), 0);
        assert_eq!(count("2025-02-11"), 40);
        assert_eq!(count("2025-04-22"), 61);
        assert_eq!(count("2025-10-21"), 51);
        assert_eq!(GAME_CHANGERS_FEB_2026.len(), 53);
        let mut feb: Vec<&str> = GAME_CHANGERS_FEB_2026.to_vec();
        feb.sort_unstable();
        assert_eq!(game_changers_after("2026-02-09"), feb, "the revisions add up to the frozen list");
        assert_eq!(count("2026-12-14"), 59, "and to the December list");
        assert!(!game_changers_after("2026-12-14").contains(&"Sol Ring"));
    }

    #[test]
    fn each_revision_removes_only_listed_cards_and_adds_only_unlisted_ones() {
        let mut before = "0000-00-00";
        for r in crate::REVISIONS {
            let list = game_changers_after(before);
            for c in r.game_changers_removed {
                assert!(list.contains(c), "{}: {c} was not a Game Changer to remove", r.date);
            }
            for c in r.game_changers_added {
                assert!(!list.contains(c), "{}: {c} was a Game Changer already", r.date);
            }
            before = r.date;
        }
    }

    #[test]
    fn categories_read_scryfall_names() {
        for c in GameChangerCategory::ALL {
            assert_eq!(GameChangerCategory::from_id(c.id()), Some(c));
        }
        assert_eq!(GameChangerCategory::from_id("fastmana"), Some(GameChangerCategory::FastMana));
        assert_eq!(GameChangerCategory::from_id("salt"), None);
        assert_eq!(serde_json::to_string(&GameChangerCategory::FastMana).unwrap(), "\"fastmana\"");
    }
}
