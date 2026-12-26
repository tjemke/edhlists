//! Wizards of the Coast's Commander Brackets, one definition per revision of the system.
//!
//! WotC gives the brackets no version number: each change comes as a dated "Commander Brackets
//! Beta Update" article, and the system was still called beta at its last revision. Each article
//! is a [`Revision`]; the ones that only changed the Game Changers or the wording of the
//! expectations leave the names and rules alone. A [`System`] is one set of names and rules, and
//! is named after the revision it is scored as, the same way WotC names its updates:
//!
//! * [`System::Dec2026`] (the default, [`System::LATEST`]): the December 14, 2026 overhaul.
//!   Exhibition, Battlecruiser, Clash, High-Power, Unlimited; fast-mana Game Changers are limited
//!   on their own; no two-card combos below bracket 4; mass land denial only in bracket 5.
//! * [`System::Feb2026`]: the brackets introduced on February 11, 2025, as they stood after their
//!   last revision, of February 9, 2026 (rules as of October 21, 2025; 53 Game Changers).
//!   Exhibition, Core, Upgraded, Optimized, cEDH. Everything edh-scout scored before version
//!   0.4.0 was scored under it.
//!
//! Pure data, no I/O. How a deck is *measured* against these rules (which cards take extra turns,
//! which combos count) is up to whoever estimates brackets: `edhpl` does it the way
//! EDHPowerLevel does.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

mod game_changers;
mod range;

use game_changers::GAME_CHANGERS_INITIAL;
pub use game_changers::{GAME_CHANGERS_FEB_2026, GameChangerCategory};
pub use range::{Bracket, BracketRange, ParseError};

/// One version of the Commander Brackets: the names and rules of its five brackets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum System {
    /// Introduced February 11, 2025, as last revised on February 9, 2026.
    Feb2026,
    /// The Commander Brackets Beta Update of December 14, 2026.
    #[default]
    Dec2026,
}

/// One of WotC's articles that changed the brackets or the Game Changers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    /// `YYYY-MM-DD`.
    pub date: &'static str,
    pub title: &'static str,
    pub url: &'static str,
    /// What changed, in a few words.
    pub summary: &'static str,
    /// The system it belongs to: the one whose names and rules were in force after it.
    pub system: System,
    /// Cards the revision put on the Game Changers list (the first: the whole first list).
    pub game_changers_added: &'static [&'static str],
    pub game_changers_removed: &'static [&'static str],
}

/// Every revision, oldest first.
pub const REVISIONS: &[Revision] = &[
    Revision {
        date: "2025-02-11",
        title: "Introducing Commander Brackets Beta",
        url: "https://magic.wizards.com/en/news/announcements/introducing-commander-brackets-beta",
        summary: "five brackets and the first 40 Game Changers",
        system: System::Feb2026,
        game_changers_added: GAME_CHANGERS_INITIAL,
        game_changers_removed: &[],
    },
    Revision {
        date: "2025-04-22",
        title: "Commander Brackets Beta Update – April 22, 2025",
        url: "https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-april-22-2025",
        summary: "Game Changers only: 2 out, 23 in (5 of them unbanned)",
        system: System::Feb2026,
        game_changers_added: &[
            "Teferi's Protection",
            "Humility",
            "Narset, Parter of Veils",
            "Intuition",
            "Consecrated Sphinx",
            "Necropotence",
            "Orcish Bowmasters",
            "Notion Thief",
            "Deflecting Swat",
            "Gamble",
            "Worldly Tutor",
            "Crop Rotation",
            "Seedborn Muse",
            "Natural Order",
            "Food Chain",
            "Aura Shards",
            "Field of the Dead",
            "Mishra's Workshop",
            "Braids, Cabal Minion",
            "Coalition Victory",
            "Gifts Ungiven",
            "Panoptic Mirror",
            "Sway of the Stars",
        ],
        game_changers_removed: &["Trouble in Pairs", "Trinisphere"],
    },
    Revision {
        date: "2025-10-21",
        title: "Commander Brackets Beta Update – October 21, 2025",
        url: "https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-october-21-2025",
        summary: "turn expectations added, tutor guidance dropped, 10 Game Changers out",
        system: System::Feb2026,
        game_changers_added: &[],
        game_changers_removed: &[
            "Expropriate",
            "Jin-Gitaxias, Core Augur",
            "Sway of the Stars",
            "Vorinclex, Voice of Hunger",
            "Kinnan, Bonder Prodigy",
            "Urza, Lord High Artificer",
            "Winota, Joiner of Forces",
            "Yuriko, the Tiger's Shadow",
            "Deflecting Swat",
            "Food Chain",
        ],
    },
    Revision {
        date: "2026-02-09",
        title: "Commander Brackets Beta Update – February 9, 2026",
        url: "https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-february-9-2026",
        summary: "Game Changers only: Farewell and the unbanned Biorhythm in",
        system: System::Feb2026,
        game_changers_added: &["Farewell", "Biorhythm"],
        game_changers_removed: &[],
    },
    Revision {
        date: "2026-12-14",
        title: "Commander Brackets Beta Update – December 14, 2026",
        url: "https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-december-14-2026",
        summary: "brackets renamed, a new High-Power bracket 4, old 4 and 5 merged into Unlimited, \
                  fast-mana Game Changers limited, 10 Game Changers in (2 of them unbanned) and 4 out",
        system: System::Dec2026,
        game_changers_added: &[
            "Griselbrand",
            "Sylvan Primordial",
            "Entomb",
            "Demonic Consultation",
            "Tainted Pact",
            "Displacer Kitten",
            "Mana Drain",
            "Mox Opal",
            "Mox Amber",
            "Gemstone Caverns",
        ],
        game_changers_removed: &["Biorhythm", "Coalition Victory", "Consecrated Sphinx", "Panoptic Mirror"],
    },
];

impl System {
    /// What a deck is scored against unless asked otherwise.
    pub const LATEST: System = System::Dec2026;
    /// Oldest first.
    pub const ALL: [System; 2] = [System::Feb2026, System::Dec2026];

    /// The date of the revision the system is scored as, which also names it: `2026-12-14`,
    /// `2026-02-09`.
    pub fn id(self) -> &'static str {
        self.revisions().last().map_or("", |r| r.date)
    }

    /// The date its names and rules first took effect: `2025-02-11` for [`System::Feb2026`].
    pub fn introduced(self) -> &'static str {
        self.revisions().first().map_or("", |r| r.date)
    }

    /// A short name to show next to a bracket: "Dec 2026", "Feb 2026".
    pub fn short(self) -> &'static str {
        match self {
            System::Feb2026 => "Feb 2026",
            System::Dec2026 => "Dec 2026",
        }
    }

    /// A name that says what it is: "Commander Brackets as of Dec 14, 2026 (beta)", "Commander
    /// Brackets as of Feb 9, 2026 (beta, introduced Feb 11, 2025)".
    pub fn title(self) -> String {
        let introduced = if self.introduced() == self.id() {
            String::new()
        } else {
            format!(", introduced {}", us_date(self.introduced()))
        };
        format!("Commander Brackets as of {} (beta{introduced})", us_date(self.id()))
    }

    /// What to put after something given in this system for a reader who assumes `assumed`:
    /// " (Feb 2026)", or nothing when they are the same.
    pub fn qualifier(self, assumed: System) -> String {
        if self == assumed { String::new() } else { format!(" ({})", self.short()) }
    }

    /// WotC's articles that made the system what it is, oldest first. The first introduced it.
    pub fn revisions(self) -> &'static [Revision] {
        let first = REVISIONS.iter().position(|r| r.system == self).unwrap_or(0);
        let n = REVISIONS.iter().filter(|r| r.system == self).count();
        &REVISIONS[first..first + n]
    }

    /// The article to read for this system's rules (its latest revision).
    pub fn source(self) -> &'static str {
        self.revisions().last().map_or("", |r| r.url)
    }

    /// The system in force on `date` (`YYYY-MM-DD`; any later text is ignored, so a timestamp
    /// works). `None` before the brackets existed.
    pub fn in_force_on(date: &str) -> Option<System> {
        let day = date.get(..10).unwrap_or(date);
        System::ALL.into_iter().rev().find(|s| day >= s.introduced())
    }

    /// The five bracket names, bracket 1 first.
    pub fn names(self) -> [&'static str; 5] {
        match self {
            System::Feb2026 => ["Exhibition", "Core", "Upgraded", "Optimized", "cEDH"],
            System::Dec2026 => ["Exhibition", "Battlecruiser", "Clash", "High-Power", "Unlimited"],
        }
    }

    /// A bracket's name in this system ("Clash"); "?" outside 1 to 5.
    pub fn name(self, b: Bracket) -> &'static str {
        b.index().map_or("?", |i| self.names()[i])
    }

    /// "B3 Clash".
    pub fn label(self, b: Bracket) -> String {
        format!("{b} {}", self.name(b))
    }

    /// What a bracket allows, as WotC wrote it down.
    pub fn rules(self, b: Bracket) -> Rules {
        let i = b.index().unwrap_or(4);
        match self {
            System::Feb2026 => RULES_FEB_2026[i],
            System::Dec2026 => RULES_DEC_2026[i],
        }
    }

    /// The Game Changers as the system left them, for a system that no longer gets updates
    /// (names as Scryfall writes them, front face only). `None` for one still kept up to date,
    /// whose list comes from current card data (Scryfall's `game_changer`).
    pub fn frozen_game_changers(self) -> Option<&'static [&'static str]> {
        match self {
            System::Feb2026 => Some(GAME_CHANGERS_FEB_2026),
            System::Dec2026 => None,
        }
    }

    /// Whether the system limits fast-mana Game Changers on their own.
    pub fn limits_fast_mana(self) -> bool {
        Bracket::ALL.iter().any(|&b| {
            let r = self.rules(b);
            r.fast_mana_game_changers.is_some() && r.fast_mana_game_changers != r.game_changers
        })
    }

    /// Read a system from what a user types: its id (`2026-12-14`), the month (`2026-12`,
    /// `dec-2026`), `latest`/`current`, or for the one before, `previous` and `2025`.
    pub fn parse(s: &str) -> Result<System, ParseError> {
        let key: String = s.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let found = match key.as_str() {
            "latest" | "current" | "default" | "20261214" | "202612" | "dec2026" | "december2026" => System::Dec2026,
            "20260209" | "202602" | "feb2026" | "february2026" | "previous" | "2025" | "legacy" => System::Feb2026,
            _ => {
                let known = System::ALL.map(|s| format!("{} ({})", s.id(), s.short())).join(", ");
                return Err(ParseError(format!("'{}' is not a bracket system; known: {known}, or latest", s.trim())));
            }
        };
        Ok(found)
    }
}

/// `2026-02-09` as "Feb 9, 2026".
fn us_date(date: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<usize>().unwrap_or(0));
    let (year, month, day) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    format!("{} {day}, {year}", MONTHS.get(month.wrapping_sub(1)).unwrap_or(&"?"))
}

impl fmt::Display for System {
    /// The id, `2026-12-14`, which [`System::parse`] reads back.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl FromStr for System {
    type Err = ParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        System::parse(s)
    }
}

impl Serialize for System {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

impl<'de> Deserialize<'de> for System {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        System::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// Two-card combos a bracket allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combos {
    None,
    /// Only ones that can't come together early ("no early-game two-card combos", 2025).
    LateOnly,
    Any,
}

/// Extra turns a bracket allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraTurns {
    /// No extra-turn cards at all (2025's bracket 1).
    None,
    /// Extra turns, but not chained one after another (2025's brackets 2 and 3).
    NotChained,
    /// No intent to take more than one: about one extra-turn card (Dec 2026, brackets 1 to 3).
    AtMostOne,
    Any,
}

/// What one bracket allows, as WotC wrote it down. Every limit holds "unless players agree
/// otherwise", and WotC stresses intent and expectations over counting cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// About how many turns of setup a deck expects before it can lose; `None`: any turn.
    pub turns: Option<u8>,
    /// Most Game Changers; `None`: no limit.
    pub game_changers: Option<u8>,
    /// Most fast-mana Game Changers (those WotC files under Permanent Fast Mana); `None`: no limit
    /// of their own.
    pub fast_mana_game_changers: Option<u8>,
    pub two_card_combos: Combos,
    pub extra_turns: ExtraTurns,
    pub mass_land_denial: bool,
}

impl Rules {
    /// The rules in a few words each, the restrictive ones first: "up to 3 Game Changers, none
    /// fast mana", "no two-card combos", ….
    pub fn summary(&self) -> Vec<String> {
        let mut out = Vec::new();
        match (self.game_changers, self.fast_mana_game_changers) {
            (Some(0), _) => out.push("no Game Changers".to_string()),
            (Some(n), Some(0)) => out.push(format!("up to {n} Game Changers, none fast mana")),
            (Some(n), Some(f)) if f < n => out.push(format!("up to {n} Game Changers, {f} of them fast mana")),
            (Some(n), _) => out.push(format!("up to {n} Game Changers")),
            (None, _) => {}
        }
        match self.two_card_combos {
            Combos::None => out.push("no two-card combos".into()),
            Combos::LateOnly => out.push("no early two-card combos".into()),
            Combos::Any => {}
        }
        match self.extra_turns {
            ExtraTurns::None => out.push("no extra turns".into()),
            ExtraTurns::NotChained => out.push("no chained extra turns".into()),
            ExtraTurns::AtMostOne => out.push("at most one extra turn".into()),
            ExtraTurns::Any => {}
        }
        if !self.mass_land_denial {
            out.push("no mass land denial".into());
        }
        if out.is_empty() {
            out.push("no restrictions".into());
        }
        if let Some(t) = self.turns {
            out.push(format!("about {t} turns before losing"));
        }
        out
    }
}

const fn rules(
    turns: Option<u8>,
    game_changers: Option<u8>,
    fast_mana_game_changers: Option<u8>,
    two_card_combos: Combos,
    extra_turns: ExtraTurns,
    mass_land_denial: bool,
) -> Rules {
    Rules { turns, game_changers, fast_mana_game_changers, two_card_combos, extra_turns, mass_land_denial }
}

// As of the October 21, 2025 revision, which added the turn expectations ("at least 9 turns" …).
const RULES_FEB_2026: [Rules; 5] = [
    rules(Some(9), Some(0), Some(0), Combos::None, ExtraTurns::None, false),
    rules(Some(8), Some(0), Some(0), Combos::None, ExtraTurns::NotChained, false),
    rules(Some(6), Some(3), None, Combos::LateOnly, ExtraTurns::NotChained, false),
    rules(Some(4), None, None, Combos::Any, ExtraTurns::Any, true),
    rules(None, None, None, Combos::Any, ExtraTurns::Any, true),
];

const RULES_DEC_2026: [Rules; 5] = [
    rules(Some(9), Some(0), Some(0), Combos::None, ExtraTurns::AtMostOne, false),
    rules(Some(8), Some(0), Some(0), Combos::None, ExtraTurns::AtMostOne, false),
    rules(Some(7), Some(3), Some(0), Combos::None, ExtraTurns::AtMostOne, false),
    rules(Some(5), Some(6), Some(3), Combos::Any, ExtraTurns::Any, false),
    rules(None, None, None, Combos::Any, ExtraTurns::Any, true),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_system_is_the_default() {
        assert_eq!(System::default(), System::LATEST);
        assert_eq!(System::LATEST, *System::ALL.last().unwrap(), "ALL is oldest first and ends with the latest");
    }

    #[test]
    fn systems_are_named_by_the_revision_they_are_scored_as() {
        assert_eq!(System::Dec2026.id(), "2026-12-14");
        assert_eq!(System::Feb2026.id(), "2026-02-09");
        assert_eq!(System::Feb2026.introduced(), "2025-02-11", "its names and rules date from the first article");
        assert_eq!(System::Dec2026.title(), "Commander Brackets as of Dec 14, 2026 (beta)");
        assert_eq!(System::Feb2026.title(), "Commander Brackets as of Feb 9, 2026 (beta, introduced Feb 11, 2025)");
        assert_eq!(System::Feb2026.qualifier(System::Dec2026), " (Feb 2026)", "named where it isn't assumed");
        assert_eq!(System::Dec2026.qualifier(System::Dec2026), "", "and not where it is");
        for s in System::ALL {
            assert_eq!(System::parse(&s.to_string()), Ok(s), "{s} reads back");
            assert_eq!(System::parse(s.short()), Ok(s), "its short name '{}' reads back", s.short());
            let json = serde_json::to_string(&s).unwrap();
            assert_eq!(json, format!("\"{}\"", s.id()), "stored as its id");
            assert_eq!(serde_json::from_str::<System>(&json).unwrap(), s);
        }
    }

    #[test]
    fn users_can_name_a_system_loosely() {
        for s in ["latest", "Dec 2026", "dec-2026", "2026-12", "2026-12-14", "December 2026"] {
            assert_eq!(System::parse(s), Ok(System::Dec2026), "{s}");
        }
        for s in ["2025", "previous", "2026-02-09", "feb 2026", "2026-02"] {
            assert_eq!(System::parse(s), Ok(System::Feb2026), "{s}");
        }
        let err = System::parse("2027").unwrap_err().to_string();
        assert!(err.contains("2026-12-14") && err.contains("2026-02-09"), "the error lists what exists: {err}");
    }

    #[test]
    fn a_date_falls_under_the_system_then_in_force() {
        assert_eq!(System::in_force_on("2024-12-31"), None);
        assert_eq!(System::in_force_on("2025-02-11"), Some(System::Feb2026));
        assert_eq!(System::in_force_on("2026-12-13T23:00:00"), Some(System::Feb2026));
        assert_eq!(System::in_force_on("2026-12-14"), Some(System::Dec2026));
    }

    #[test]
    fn revisions_are_in_order_and_link_to_wizards() {
        let dates: Vec<&str> = REVISIONS.iter().map(|r| r.date).collect();
        assert!(dates.windows(2).all(|w| w[0] < w[1]), "revisions oldest first: {dates:?}");
        assert_eq!(
            System::ALL.map(|s| s.revisions().len()).iter().sum::<usize>(),
            REVISIONS.len(),
            "each in one system"
        );
        for s in System::ALL {
            let dates: Vec<&str> = s.revisions().iter().map(|r| r.date).collect();
            assert!(dates.windows(2).all(|w| w[0] < w[1]), "{s}: revisions oldest first: {dates:?}");
            assert!(s.revisions().iter().all(|r| r.url.starts_with("https://magic.wizards.com/")));
        }
        assert!(System::Feb2026.revisions().last().unwrap().date < System::Dec2026.id());
    }

    #[test]
    fn december_2026_renamed_four_brackets() {
        let label = |s: System| Bracket::ALL.map(|b| s.label(b)).join(", ");
        assert_eq!(label(System::Dec2026), "B1 Exhibition, B2 Battlecruiser, B3 Clash, B4 High-Power, B5 Unlimited");
        assert_eq!(label(System::Feb2026), "B1 Exhibition, B2 Core, B3 Upgraded, B4 Optimized, B5 cEDH");
    }

    #[test]
    fn december_2026_rules_are_the_articles() {
        let r = |b| System::Dec2026.rules(Bracket(b));
        assert_eq!(
            r(3).summary(),
            [
                "up to 3 Game Changers, none fast mana",
                "no two-card combos",
                "at most one extra turn",
                "no mass land denial",
                "about 7 turns before losing"
            ]
        );
        assert_eq!(
            r(4).summary(),
            ["up to 6 Game Changers, 3 of them fast mana", "no mass land denial", "about 5 turns before losing"]
        );
        assert_eq!(r(5).summary(), ["no restrictions"]);
        assert!(System::Dec2026.limits_fast_mana());
        assert!(!System::Feb2026.limits_fast_mana());
    }

    #[test]
    fn the_2025_rules_allowed_late_combos_in_bracket_3_and_anything_in_4() {
        let r = |b| System::Feb2026.rules(Bracket(b));
        assert_eq!(r(3).two_card_combos, Combos::LateOnly);
        assert_eq!(r(3).game_changers, Some(3));
        assert!(r(4).mass_land_denial && r(4).game_changers.is_none());
        assert_eq!(r(1).extra_turns, ExtraTurns::None);
    }

    #[test]
    fn only_the_old_system_has_a_frozen_game_changer_list() {
        assert_eq!(System::Feb2026.frozen_game_changers().map(<[_]>::len), Some(53));
        assert!(System::Dec2026.frozen_game_changers().is_none(), "the current list comes from card data");
    }
}
