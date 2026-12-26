//! EDHPowerLevel's Commander power level and bracket, computed locally.
//!
//! [edhpowerlevel.com](https://edhpowerlevel.com) has no API, but its scoring is plain client-side
//! JavaScript. This crate ports that code (bundle `main-CpuLeVuN.js`, checked 2026-12-26).
//! `reference/edhpl_reference.js` holds the same logic transcribed from the bundle, and the golden
//! files in `tests/data/` tie the two together — see this crate's README.
//!
//! * [`power_level`]: each card's impact comes from its price and EDHREC popularity rank; the total
//!   is scaled by an efficiency factor from the mana curve and read off a power curve (0-10).
//! * [`bracket`]: the larger of a rules floor and the bracket the power level maps to via the
//!   site's `bracketCurve`, under either bracket [`System`]:
//!   - [`System::Dec2026`], the site since its December 17/18, 2026 update: extra turns (at most
//!     one, counting copy and recursion effects, plus a restricted list), mass land denial (only in
//!     bracket 5), Game Changers (up to 3 in B3, 6 in B4), fast-mana Game Changers (none in B3, 3
//!     in B4) and any 2-card combo (B4 and up).
//!   - [`System::Feb2026`], the site as ported from `main-C1lbqCDd.js` (2026-11-06): extra turns,
//!     land denial, Game Changers, and early and late 2-card combos.
//! * [`edhpowerlevel_url`]: a link that opens a list on the site, prefilled.
//!
//! Inputs use the site's own data shapes ([`DeckCard`], [`Combo`]), so the JavaScript reference and
//! the Rust tests can read the very same fixture. Quirks of the original are reproduced on purpose
//! and marked "quirk"; [`power_level_with`] and [`bracket_with`] can put them right ([`Quirks`]).

mod bracket;
mod link;
mod power;

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use bracket::{BracketReport, ComboHit, bracket, bracket_with, classify_combos, two_card_combos};
pub use edh_brackets::{GameChangerCategory, System};
pub use link::edhpowerlevel_url;
pub use power::{PowerLevel, js_to_fixed2, power_level, power_level_with};

/// The site's mistakes: each is repeated (`true`, as [`Quirks::SITE`]) or put right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quirks {
    /// The curves scale only the stop index by their step, not the way between stops: a card's
    /// price impact jumps at each price stop, its popularity impact drops at each rank stop.
    pub curve_steps: bool,
    /// A value exactly on a curve's last stop scores 0: a card at exactly $100 adds no price
    /// impact, a deck scoring exactly 1000 has power 0.
    pub last_stop: bool,
    /// Power 10 (any deck past the top of the power curve) maps to "bracket 0", so the deck gets
    /// just its rules floor instead of B5.
    pub top_power: bool,
    /// A combo needing any Spellbook template ("any instant or sorcery that untaps a creature")
    /// never counts as a 2-card combo. Put right, a template is a piece like a card, and a combo
    /// needing one of the site's `requirements` (template 28) never counts.
    pub template_combos: bool,
    /// The land-denial regex counts taxes ("noncreature spells cost {1} more to cast", Thorn of
    /// Amethyst, God-Pharaoh's Statue) as mass land denial, though only as a face's first line
    /// (so Glowrider counts, Thalia doesn't). Wizards' definition is about lands.
    pub denial_taxes: bool,
    /// The copy regex takes "whenever you cast or copy an instant or sorcery spell" (magecraft:
    /// Archmage Emeritus, Storm-Kiln Artist) for an effect that copies spells.
    pub copy_triggers: bool,
    /// Recursion makes extra turns count only alongside Time Warp, Temporal Manipulation, Walk the
    /// Aeons or Capture of Jingzhou; copies count alongside any extra-turn card.
    pub recursion_list: bool,
    /// The restricted extra-turn list spells "Magistrates Scepter", which no card is named.
    pub scepter: bool,
}

impl Quirks {
    /// What edh-scout uses: the site with its mistakes put right, where its own code or Wizards'
    /// rules say what was meant. Kept is [`Quirks::recursion_list`], a short list rather than a
    /// misread (to be extended: see TODO.md).
    pub const EDH_SCOUT: Self = Self {
        curve_steps: false,
        last_stop: false,
        top_power: false,
        template_combos: false,
        denial_taxes: false,
        copy_triggers: false,
        recursion_list: true,
        scepter: false,
    };
    /// The site as it is.
    pub const SITE: Self = Self {
        curve_steps: true,
        last_stop: true,
        top_power: true,
        template_combos: true,
        denial_taxes: true,
        copy_triggers: true,
        recursion_list: true,
        scepter: true,
    };
    /// Every mistake put right.
    pub const NONE: Self = Self {
        curve_steps: false,
        last_stop: false,
        top_power: false,
        template_combos: false,
        denial_taxes: false,
        copy_triggers: false,
        recursion_list: false,
        scepter: false,
    };
}

impl Default for Quirks {
    fn default() -> Self {
        Self::SITE
    }
}

#[cfg(test)]
mod quirk_tests {
    use super::*;

    #[test]
    fn a_deck_past_the_top_of_the_power_curve_is_bracket_5_once_put_right() {
        assert_eq!(bracket_from_level_with(10.0, Quirks::SITE), 0, "the site's \"bracket 0\"");
        assert_eq!(bracket_from_level_with(10.0, Quirks::EDH_SCOUT), 5);
        assert_eq!(bracket_from_level_with(9.3, Quirks::EDH_SCOUT), 5);
    }

    #[test]
    fn a_card_at_exactly_100_dollars_has_the_top_price_impact_once_put_right() {
        let step = 1.0 + FAVOR_PRICE;
        assert_eq!(curve_with(100.0, &PRICE_CURVE, step, Quirks::SITE), 0.0, "the site's quirk");
        assert_eq!(curve_with(100.0, &PRICE_CURVE, step, Quirks::EDH_SCOUT), curve(100.01, &PRICE_CURVE, step));
    }

    #[test]
    fn curve_steps_scale_the_way_between_stops_once_put_right() {
        let step = 1.0 - FAVOR_PRICE;
        let fixed = Quirks { curve_steps: false, ..Quirks::SITE };
        let below = POP_CURVE[2] - 1.0;
        assert!(curve(below, &POP_CURVE, step) > curve(POP_CURVE[2], &POP_CURVE, step), "the site: a drop at the stop");
        assert!(curve_with(below, &POP_CURVE, step, fixed) < curve_with(POP_CURVE[2], &POP_CURVE, step, fixed));
    }
}

pub const LAND: f64 = 0.6;
pub const RESERVED: f64 = 0.2;
pub const FAVOR_PRICE: f64 = 0.25;
pub const CMC_FLOOR: f64 = 1.75;
pub const CMC_CEILING: f64 = 6.0;
pub const EFFICIENCY_LIMITS: (f64, f64) = (0.65, 1.1);
pub const PRICE_CURVE: [f64; 11] = [0.0, 0.5, 1.5, 3.5, 6.0, 10.0, 15.0, 25.0, 40.0, 65.0, 100.0];
pub const POP_CURVE: [f64; 11] =
    [0.0, 8500.0, 13600.0, 17100.0, 19800.0, 21900.0, 23700.0, 25300.0, 26200.0, 26700.0, 27000.0];
pub const POWER_CURVE: [f64; 11] = [0.0, 250.0, 320.0, 350.0, 380.0, 420.0, 470.0, 560.0, 760.0, 890.0, 1000.0];
/// Power level -> bracket: `ceil(curve(level, BRACKET_CURVE))`. B2 is (4.7, 6.7], B3 is (6.7, 7.7].
pub const BRACKET_CURVE: [f64; 6] = [0.0, 4.7, 6.7, 7.7, 9.25, 10.0];

/// One deck entry, shaped like the card objects edhpowerlevel.com builds internally.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DeckCard {
    pub name: String,
    pub quantity: u32,
    #[serde(rename = "isCommander", default)]
    pub is_commander: bool,
    pub cmc: f64,
    /// Market price in USD.
    pub price: f64,
    /// `None` means "no rank" (the site's `false`), which scores no popularity.
    pub edhrec_rank: Option<u32>,
    #[serde(default)]
    pub reserved: bool,
    /// `None` means the card has no colors at all; the site treats that differently from `[]`.
    pub colors: Option<Vec<String>>,
    pub layout: String,
    pub type_line: String,
    /// Oracle text per face.
    #[serde(default)]
    pub oracle_text: Vec<String>,
    #[serde(rename = "gamechanger", default)]
    pub game_changer: GameChanger,
}

/// Whether a card is a Game Changer, as the site's card data says: `false`, `true`, or (since
/// December 2026) the card's category, Scryfall's `game_changer_category` (`"fastmana"`, …).
///
/// Read the way the site reads it: an empty string is not a Game Changer, any other string is
/// one (a category this crate doesn't know reads as [`GameChanger::Yes`]), and only `"fastmana"`
/// makes a card fast mana too. Anything else (`null`, a number) is not a Game Changer. Written back
/// as `false`, `true` or the category's id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GameChanger {
    #[default]
    No,
    /// A Game Changer of no known category.
    Yes,
    Category(GameChangerCategory),
}

impl GameChanger {
    /// What the site makes of a string in the `gamechanger` field.
    pub fn from_site_str(s: &str) -> Self {
        match GameChangerCategory::from_id(s) {
            Some(c) => GameChanger::Category(c),
            None if s.is_empty() => GameChanger::No,
            None => GameChanger::Yes,
        }
    }
    pub fn is_game_changer(&self) -> bool {
        *self != GameChanger::No
    }
    pub fn category(&self) -> Option<GameChangerCategory> {
        match self {
            GameChanger::Category(c) => Some(*c),
            _ => None,
        }
    }
    /// A Game Changer WotC files under Permanent Fast Mana.
    pub fn is_fast_mana(&self) -> bool {
        self.category() == Some(GameChangerCategory::FastMana)
    }
}

impl From<bool> for GameChanger {
    fn from(b: bool) -> Self {
        if b { GameChanger::Yes } else { GameChanger::No }
    }
}

impl From<GameChangerCategory> for GameChanger {
    fn from(c: GameChangerCategory) -> Self {
        GameChanger::Category(c)
    }
}

impl Serialize for GameChanger {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            GameChanger::No => s.serialize_bool(false),
            GameChanger::Yes => s.serialize_bool(true),
            GameChanger::Category(c) => s.serialize_str(c.id()),
        }
    }
}

impl<'de> Deserialize<'de> for GameChanger {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Site;
        impl serde::de::Visitor<'_> for Site {
            type Value = GameChanger;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a boolean or a Game Changer category")
            }
            fn visit_bool<E>(self, b: bool) -> Result<GameChanger, E> {
                Ok(b.into())
            }
            fn visit_str<E>(self, s: &str) -> Result<GameChanger, E> {
                Ok(GameChanger::from_site_str(s))
            }
            fn visit_unit<E>(self) -> Result<GameChanger, E> {
                Ok(GameChanger::No)
            }
            fn visit_none<E>(self) -> Result<GameChanger, E> {
                Ok(GameChanger::No)
            }
            fn visit_i64<E>(self, _: i64) -> Result<GameChanger, E> {
                Ok(GameChanger::No)
            }
            fn visit_u64<E>(self, _: u64) -> Result<GameChanger, E> {
                Ok(GameChanger::No)
            }
            fn visit_f64<E>(self, _: f64) -> Result<GameChanger, E> {
                Ok(GameChanger::No)
            }
        }
        d.deserialize_any(Site)
    }
}

impl DeckCard {
    /// The front face's type ("Legendary Creature — Elf // ..." -> "Legendary Creature").
    pub fn front_type(&self) -> &str {
        let front = self.type_line.split(" // ").next().unwrap_or("");
        front.split(" — ").next().unwrap_or(front)
    }
    pub fn is_land(&self) -> bool {
        self.front_type().contains("Land")
    }
    pub fn is_mdfc(&self) -> bool {
        self.layout == "modal_dfc"
    }
    /// The cmc the site works with: after its overrides, and 0 for lands and MDFCs.
    pub fn effective_cmc(&self) -> f64 {
        if self.is_land() || self.is_mdfc() {
            return 0.0;
        }
        overrides(&self.name).and_then(|o| o.cmc).unwrap_or(self.cmc)
    }
}

/// A Commander Spellbook combo, shaped like the site's mapped combo objects (`rl()` in the bundle).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Combo {
    pub id: String,
    /// Spellbook's `manaValueNeeded`.
    pub mv: f64,
    pub cards: Vec<ComboCard>,
    pub produces: Vec<Feature>,
    #[serde(default)]
    pub requires: Vec<Requirement>,
    #[serde(rename = "notablePrerequisites", default)]
    pub notable_prerequisites: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ComboCard {
    pub name: String,
    /// Spellbook zone letters, e.g. `["B"]` for battlefield.
    pub zone: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Feature {
    pub id: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Requirement {
    pub template: Template,
    pub quantity: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Template {
    pub id: u32,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Override {
    pub price: Option<f64>,
    pub cmc: Option<f64>,
    pub impact: Option<f64>,
    #[serde(rename = "commanderImpact")]
    pub commander_impact: Option<f64>,
}

/// The site's per-card override table, extracted from the bundle.
static OVERRIDES: LazyLock<HashMap<String, Override>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/overrides.json")).expect("valid overrides json"));

/// Exact-name lookup, as the site does (`ne(Ba, "name", U.name)`).
pub(crate) fn overrides(name: &str) -> Option<&'static Override> {
    OVERRIDES.get(name)
}

/// Piecewise-linear position of `value` on `curve`. Quirks: only the stop index is scaled by
/// `step`, not the interpolated fraction; a value exactly on the last stop returns 0.
pub fn curve(value: f64, curve: &[f64], step: f64) -> f64 {
    curve_with(value, curve, step, Quirks::SITE)
}

/// [`curve`], repeating the site's mistakes or not.
pub fn curve_with(value: f64, curve: &[f64], step: f64, quirks: Quirks) -> f64 {
    if value <= curve[0] {
        return 0.0;
    }
    let last = curve.len() - 1;
    if value > curve[last] || (!quirks.last_stop && value == curve[last]) {
        return last as f64 * step;
    }
    for p in 0..last {
        if value < curve[p + 1] && value >= curve[p] {
            let between = (value - curve[p]) / (curve[p + 1] - curve[p]);
            return if quirks.curve_steps { p as f64 * step + between } else { (p as f64 + between) * step };
        }
    }
    0.0
}

/// The bracket a power level maps to on its own (the site's `X`).
pub fn bracket_from_level(level: f64) -> u8 {
    bracket_from_level_with(level, Quirks::SITE)
}

/// [`bracket_from_level`], repeating the site's mistakes or not.
pub fn bracket_from_level_with(level: f64, quirks: Quirks) -> u8 {
    if level <= 0.0 {
        return 5;
    }
    if !quirks.top_power && level >= BRACKET_CURVE[BRACKET_CURVE.len() - 1] {
        return 5;
    }
    curve(level, &BRACKET_CURVE, 1.0).ceil() as u8
}

/// The power-level interval `(lo, hi]` that maps to brackets `from..=to`.
pub fn level_band(from: u8, to: u8) -> (f64, f64) {
    let from = from.clamp(1, 5) as usize;
    let to = to.clamp(1, 5) as usize;
    let lo = BRACKET_CURVE[from - 1];
    let hi = if to >= 5 { f64::INFINITY } else { BRACKET_CURVE[to] };
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_to_bracket() {
        assert_eq!(bracket_from_level(4.7), 1);
        assert_eq!(bracket_from_level(4.71), 2);
        assert_eq!(bracket_from_level(6.7), 2);
        assert_eq!(bracket_from_level(7.5), 3);
        assert_eq!(bracket_from_level(8.0), 4);
        assert_eq!(bracket_from_level(9.5), 5);
        assert_eq!(bracket_from_level(0.0), 5); // quirk: no score -> the site assumes the worst
        assert_eq!(bracket_from_level(10.0), 0); // quirk: exactly on the last stop
        assert_eq!(level_band(2, 3), (4.7, 7.7));
    }

    #[test]
    fn overrides_load() {
        assert_eq!(overrides("Sol Ring").and_then(|o| o.price), Some(8.0));
        assert_eq!(overrides("Fierce Guardianship").and_then(|o| o.cmc), Some(0.0));
        assert!(overrides("Grizzly Bears").is_none());
        assert_eq!(
            overrides("Kaalia of the Vast").and_then(|o| o.commander_impact),
            Some(3.0),
            "added in December 2026"
        );
    }

    #[test]
    fn game_changer_reads_what_the_site_stores() {
        let read = |json: &str| serde_json::from_str::<GameChanger>(json).unwrap();
        assert_eq!(read("false"), GameChanger::No);
        assert_eq!(read("true"), GameChanger::Yes);
        assert_eq!(read("\"fastmana\""), GameChanger::Category(GameChangerCategory::FastMana));
        assert_eq!(read("\"tutor\""), GameChanger::Category(GameChangerCategory::Tutor));
        assert_eq!(read("\"salt\""), GameChanger::Yes, "a category the site doesn't know still counts");
        assert_eq!(read("\"\""), GameChanger::No, "an empty string doesn't count");
        assert_eq!(read("null"), GameChanger::No);
        for gc in [GameChanger::No, GameChanger::Yes, GameChanger::Category(GameChangerCategory::Combo)] {
            assert_eq!(read(&serde_json::to_string(&gc).unwrap()), gc, "{gc:?} reads back");
        }
        assert_eq!(
            serde_json::to_string(&GameChanger::Category(GameChangerCategory::FastMana)).unwrap(),
            "\"fastmana\""
        );
    }

    #[test]
    fn only_fastmana_makes_a_game_changer_fast_mana() {
        assert!(GameChanger::from_site_str("fastmana").is_fast_mana());
        assert!(GameChanger::from_site_str("fastmana").is_game_changer());
        assert!(!GameChanger::Yes.is_fast_mana());
        assert!(!GameChanger::from_site_str("advantage").is_fast_mana());
        assert!(!GameChanger::No.is_game_changer());
    }

    #[test]
    fn deck_cards_from_before_categories_still_load() {
        let card: DeckCard = serde_json::from_str(
            r#"{"name":"Mana Vault","quantity":1,"cmc":1,"price":90,"edhrec_rank":155,"colors":[],
                "layout":"normal","type_line":"Artifact","gamechanger":true}"#,
        )
        .unwrap();
        assert_eq!(card.game_changer, GameChanger::Yes);
        let card: DeckCard = serde_json::from_str(
            r#"{"name":"Opt","quantity":1,"cmc":1,"price":0.1,"edhrec_rank":null,"colors":["U"],
                "layout":"normal","type_line":"Instant"}"#,
        )
        .unwrap();
        assert_eq!(card.game_changer, GameChanger::No, "no field: not a Game Changer");
    }
}
