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

/// The category the December 14, 2026 update gave a card (front face name, as Scryfall writes
/// it); `None` if it isn't on that list.
pub fn dec_2026_category(name: &str) -> Option<GameChangerCategory> {
    let front = name.split(" // ").next().unwrap_or(name);
    GAME_CHANGERS_DEC_2026.iter().find(|(n, _)| *n == front).map(|(_, c)| *c)
}

impl fmt::Display for GameChangerCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The first Game Changers list, of February 11, 2025 (40 cards). Names as Scryfall writes them.
pub const GAME_CHANGERS_INITIAL: &[&str] = &[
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

/// The Game Changers after every revision up to and including `date` (`YYYY-MM-DD`), sorted;
/// empty before the first.
pub fn game_changers_after(date: &str) -> Vec<&'static str> {
    let mut list: Vec<&'static str> = Vec::new();
    for r in crate::REVISIONS.iter().filter(|r| r.date <= date) {
        list.retain(|c| !r.game_changers_removed.contains(c));
        list.extend(r.game_changers_added.iter().filter(|c| !list.contains(c)).collect::<Vec<_>>());
    }
    list.sort_unstable();
    list
}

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

/// The Game Changers as the December 14, 2026 update published them (59 cards), with their
/// categories. Current card data (Scryfall's `game_changer` and `game_changer_category`) is the
/// source of truth and follows later changes to the list; this one fills in for card data older
/// than the update.
pub const GAME_CHANGERS_DEC_2026: &[(&str, GameChangerCategory)] = {
    use GameChangerCategory::*;
    &[
        ("Aura Shards", Disruption),
        ("Braids, Cabal Minion", Disruption),
        ("Cyclonic Rift", Disruption),
        ("Drannith Magistrate", Disruption),
        ("Farewell", Disruption),
        ("Fierce Guardianship", Disruption),
        ("Force of Will", Disruption),
        ("Glacial Chasm", Disruption),
        ("Grand Arbiter Augustin IV", Disruption),
        ("Humility", Disruption),
        ("Narset, Parter of Veils", Disruption),
        ("Notion Thief", Disruption),
        ("Opposition Agent", Disruption),
        ("Orcish Bowmasters", Disruption),
        ("Teferi's Protection", Disruption),
        ("Tergrid, God of Fright", Disruption),
        ("The Tabernacle at Pendrell Vale", Disruption),
        ("Crop Rotation", Tutor),
        ("Demonic Consultation", Tutor),
        ("Demonic Tutor", Tutor),
        ("Enlightened Tutor", Tutor),
        ("Entomb", Tutor),
        ("Gamble", Tutor),
        ("Gifts Ungiven", Tutor),
        ("Imperial Seal", Tutor),
        ("Intuition", Tutor),
        ("Mystical Tutor", Tutor),
        ("Natural Order", Tutor),
        ("Survival of the Fittest", Tutor),
        ("Tainted Pact", Tutor),
        ("Vampiric Tutor", Tutor),
        ("Worldly Tutor", Tutor),
        ("Bolas's Citadel", Advantage),
        ("Field of the Dead", Advantage),
        ("Griselbrand", Advantage),
        ("Jeska's Will", Advantage),
        ("Mana Drain", Advantage),
        ("Necropotence", Advantage),
        ("Rhystic Study", Advantage),
        ("Seedborn Muse", Advantage),
        ("Smothering Tithe", Advantage),
        ("Sylvan Primordial", Advantage),
        ("The One Ring", Advantage),
        ("Ancient Tomb", FastMana),
        ("Chrome Mox", FastMana),
        ("Gaea's Cradle", FastMana),
        ("Gemstone Caverns", FastMana),
        ("Grim Monolith", FastMana),
        ("Lion's Eye Diamond", FastMana),
        ("Mana Vault", FastMana),
        ("Mishra's Workshop", FastMana),
        ("Mox Amber", FastMana),
        ("Mox Diamond", FastMana),
        ("Mox Opal", FastMana),
        ("Serra's Sanctum", FastMana),
        ("Ad Nauseam", Combo),
        ("Displacer Kitten", Combo),
        ("Thassa's Oracle", Combo),
        ("Underworld Breach", Combo),
    ]
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_lists_are_the_published_counts() {
        assert_eq!(GAME_CHANGERS_FEB_2026.len(), 53);
        assert_eq!(GAME_CHANGERS_DEC_2026.len(), 59);
        let count = |c| GAME_CHANGERS_DEC_2026.iter().filter(|(_, k)| *k == c).count();
        use GameChangerCategory::*;
        assert_eq!([Disruption, Tutor, Advantage, FastMana, Combo].map(count), [17, 15, 11, 12, 4]);
        assert!(!GAME_CHANGERS_DEC_2026.iter().any(|(n, _)| *n == "Sol Ring"));
    }

    #[test]
    fn december_2026_added_ten_and_removed_four() {
        let old: BTreeSet<&str> = GAME_CHANGERS_FEB_2026.iter().copied().collect();
        let new: BTreeSet<&str> = GAME_CHANGERS_DEC_2026.iter().map(|(n, _)| *n).collect();
        assert_eq!(new.len(), 59, "no name twice");
        let added: Vec<&str> = new.difference(&old).copied().collect();
        let removed: Vec<&str> = old.difference(&new).copied().collect();
        assert_eq!(
            added,
            [
                "Demonic Consultation",
                "Displacer Kitten",
                "Entomb",
                "Gemstone Caverns",
                "Griselbrand",
                "Mana Drain",
                "Mox Amber",
                "Mox Opal",
                "Sylvan Primordial",
                "Tainted Pact"
            ]
        );
        assert_eq!(removed, ["Biorhythm", "Coalition Victory", "Consecrated Sphinx", "Panoptic Mirror"]);
    }

    #[test]
    fn each_revision_leaves_the_list_it_published() {
        let count = |date| game_changers_after(date).len();
        assert_eq!(count("2025-02-10"), 0);
        assert_eq!(count("2025-02-11"), 40);
        assert_eq!(count("2025-04-22"), 61);
        assert_eq!(count("2025-10-21"), 51);
        let mut feb: Vec<&str> = GAME_CHANGERS_FEB_2026.to_vec();
        feb.sort_unstable();
        assert_eq!(game_changers_after("2026-02-09"), feb, "the revisions add up to the frozen list");
        let mut dec: Vec<&str> = GAME_CHANGERS_DEC_2026.iter().map(|(n, _)| *n).collect();
        dec.sort_unstable();
        assert_eq!(game_changers_after("2026-12-14"), dec, "and to the December list");
    }

    #[test]
    fn categories_read_scryfall_names() {
        for c in GameChangerCategory::ALL {
            assert_eq!(GameChangerCategory::from_id(c.id()), Some(c));
        }
        assert_eq!(GameChangerCategory::from_id("fastmana"), Some(GameChangerCategory::FastMana));
        assert_eq!(GameChangerCategory::from_id("salt"), None);
        assert_eq!(serde_json::to_string(&GameChangerCategory::FastMana).unwrap(), "\"fastmana\"");
        assert_eq!(
            dec_2026_category("Tergrid, God of Fright // Tergrid's Lantern"),
            Some(GameChangerCategory::Disruption)
        );
        assert_eq!(dec_2026_category("Sol Ring"), None);
    }
}
