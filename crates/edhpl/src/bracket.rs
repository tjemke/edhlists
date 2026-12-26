//! The Commander bracket, as the site's `bracketHelper` computes it, under each bracket system.

use std::collections::HashSet;
use std::sync::LazyLock;

use edh_brackets::{Bracket, Combos, ExtraTurns, Rules, System};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{Combo, DeckCard, Quirks, bracket_from_level};

/// JavaScript's `.`: anything but a line terminator. (The regex crate's `.` only stops at `\n`.)
macro_rules! dot {
    () => {
        r"[^\n\r\x{2028}\x{2029}]"
    };
}
macro_rules! give_keywords {
    () => {
        r"(lifelink|indestructible|deathtouch|vigilance|persist|undying|trample|double strike|defender)\."
    };
}

// Translated from JavaScript: `\w` is ASCII-only, `{\d}` is literal there, `^` means start of the
// text (no `m` flag) and `\b` is an ASCII word boundary. The December 2026 rules add the `i` flag
// to these, which changes nothing: the texts are lowercased first, by both the site and us.
static TURNS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(take an extra turn|target player takes an extra turn|target player takes [A-Za-z0-9_]* extra turns)")
        .unwrap()
});
// So "Noncreature spells cost {1} more" only counts as a face's first line.
const DENIAL: &str = concat!(
    r"(^(noncreature|creature|red|white|blue|black|green) spells|^spells your opponents cast) cost \{\d\} more to cast",
    r"|each player sacrifices [A-Za-z0-9_]* (lands|land for each)",
    r"|destroy all (lands|islands|mountains|forests|swamps|plains)",
    r"|destroy all ([A-Za-z0-9_]*, )*and lands",
    r"|untap (only|more than) [A-Za-z0-9_]* (land|permanent|nonbasic)",
    r"|(islands|mountains|forests|swamps|plains|[A-Za-z0-9_]* lands) don't untap",
    r"|nonbasic lands are (mountains|islands)",
);
static DENIAL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(DENIAL).unwrap());
/// [`DENIAL_RE`] without its first alternative, the taxes ("… spells cost {1} more to cast").
static DENIAL_NO_TAXES_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(DENIAL.split_once("|each player").map(|(_, rest)| format!("each player{rest}")).unwrap().as_str())
        .unwrap()
});
static TUTOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"search your library for (an*|up to [A-Za-z0-9_]*) (creature |artifact |enchantment |aura |equipment |",
        r"planeswalker |instant |sorcery |permanent |[A-Za-z0-9_]* creature |[A-Za-z0-9_]* permanent)*",
        r"(or [A-Za-z0-9_]* )*card",
    ))
    .unwrap()
});
/// December 2026: effects that copy a spell (an extra turn, say). The site's regex has a fourth
/// alternative with a lookahead the regex crate lacks: [`copies_the_spell_cast`] does that one.
static COPY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        "copy",
        dot!(),
        "*(sorcery|target) spell",
        "|sorcery spell",
        dot!(),
        "*into your hand instead of into your graveyard",
        "|sorcery spells?",
        dot!(),
        "*(have|has) (storm|rebound)",
    ))
    .unwrap()
});
static COPY_IT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(copy|player copies) (it|that spell)").unwrap());
/// December 2026: effects that bring a card back from the graveyard (an extra turn, say).
static RECUR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?-u:\b)(target|of|sorcery|nonland) cards?",
        dot!(),
        r"*(from|in) your graveyard( to your hand| on top of your library|\.",
        dot!(),
        "*you may cast",
        dot!(),
        r"*copy| gains flashback)(?-u:\b)",
    ))
    .unwrap()
});

/// The site's `(you|player|next) casts?.*(sorcery|second|a) spell(?!.*that targets).*(copy|player
/// copies) (it|that spell)`, without the lookahead: some "… spell" after a cast, on the same line,
/// with no "that targets" anywhere after it on that line and a "copy it" (or the like) there.
fn copies_the_spell_cast(text: &str) -> bool {
    text.split(['\n', '\r', '\u{2028}', '\u{2029}']).any(|line| {
        let Some(after_cast) =
            ["you cast", "player cast", "next cast"].iter().filter_map(|w| line.find(w).map(|i| i + w.len())).min()
        else {
            return false;
        };
        (after_cast..line.len()).filter(|&i| line.is_char_boundary(i)).any(|i| {
            ["sorcery spell", "second spell", "a spell"].iter().any(|spell| {
                line[i..]
                    .strip_prefix(spell)
                    .is_some_and(|rest| !rest.contains("that targets") && COPY_IT_RE.is_match(rest))
            })
        })
    })
}

fn copies_spells(text: &str) -> bool {
    COPY_RE.is_match(text) || copies_the_spell_cast(text)
}

const MASS_LAND_DENIAL_2025: &[&str] = &[
    "Vorinclex, Voice of Hunger",
    "Hall of Gemstone",
    "Contamination",
    "Cataclysm",
    "Dimensional Breach",
    "Epicenter",
    "Global Ruin",
    "Hokori, Dust Drinker",
    "Razia's Purification",
    "Rising Waters",
    "Soulscour",
    "Sunder",
    "Apocalypse",
    "Bearer of the Heavens",
    "Conversion",
    "Glaciers",
    "Pox",
    "Death Cloud",
    "Tangle Wire",
    "Restore Balance",
    "Realm Razer",
    "Spreading Algae",
    "Numot, the Devastator",
    "Kudzu",
    "Demonic Hordes",
    "Urza's Sylex",
    "Infernal Darkness",
    "Trinisphere",
    "Worldfire",
    "Worldslayer",
    "Gilt-Leaf Archdruid",
    "Worldpurge",
    "Stasis",
];
/// The 2025 list plus Mana Breach.
const MASS_LAND_DENIAL_DEC_2026: &[&str] = &[
    "Vorinclex, Voice of Hunger",
    "Hall of Gemstone",
    "Contamination",
    "Cataclysm",
    "Dimensional Breach",
    "Epicenter",
    "Global Ruin",
    "Hokori, Dust Drinker",
    "Razia's Purification",
    "Rising Waters",
    "Soulscour",
    "Sunder",
    "Apocalypse",
    "Bearer of the Heavens",
    "Conversion",
    "Glaciers",
    "Pox",
    "Death Cloud",
    "Tangle Wire",
    "Restore Balance",
    "Realm Razer",
    "Spreading Algae",
    "Numot, the Devastator",
    "Mana Breach",
    "Kudzu",
    "Demonic Hordes",
    "Urza's Sylex",
    "Infernal Darkness",
    "Trinisphere",
    "Worldfire",
    "Worldslayer",
    "Gilt-Leaf Archdruid",
    "Worldpurge",
    "Stasis",
];
const MLD_WHITELIST: &[&str] = &["Charitable Levy"];
/// The site's `extraTurns`: extra-turn cards "easiest to chain", not allowed below bracket 4.
const CHAINABLE_EXTRA_TURNS_2025: &[&str] = &[
    "Time Warp",
    "Temporal Manipulation",
    "Walk the Aeons",
    "Capture of Jingzhou",
    "Expropriate",
    "Time Stretch",
    "Nexus of Fate",
    "Timestream Navigator",
    "Sage of Hours",
    "Lighthouse Chronologist",
    "Time Sieve",
    "Magosi, the Waterveil",
];
/// December 2026's `extraTurns`, "multiple use" extra-turn cards, still not allowed below bracket
/// 4. Time Warp and its kind moved to [`RECURRING_EXTRA_TURNS`]; Expropriate left.
const CHAINABLE_EXTRA_TURNS_DEC_2026: &[&str] = &[
    "Time Stretch",
    "Nexus of Fate",
    "Timestream Navigator",
    "Sage of Hours",
    "Lighthouse Chronologist",
    "Time Sieve",
    "Magosi, the Waterveil",
    // quirk: Scryfall writes "Magistrate's Scepter", so this one never matches
    "Magistrates Scepter",
    "Ichormoon Gauntlet",
    "Teferi, Master of Time",
    "Beacon of Tomorrows",
];
/// December 2026's `recuringExtraTurns`: recursion effects only count with one of these in the deck.
const RECURRING_EXTRA_TURNS: &[&str] = &["Time Warp", "Temporal Manipulation", "Walk the Aeons", "Capture of Jingzhou"];

/// Spellbook feature ids that don't make a combo "game-defining" on their own (infinite mana etc.).
const PRODUCER_FEATURES_2025: &[u32] = &[7, 4, 3, 6, 17, 77, 60, 79, 325, 110, 505, 1111, 227, 87, 547, 2742, 2617];
const PRODUCER_FEATURES_DEC_2026: &[u32] =
    &[7, 4, 3, 6, 17, 77, 60, 79, 325, 110, 505, 1111, 227, 87, 547, 2742, 2617, 249];
/// The site's `requirements`: templates that keep a combo from counting, it seems (see
/// [`Quirks::template_combos`]). 28 is "Instant or Sorcery that untaps a Creature".
const EXCUSED_TEMPLATES: &[u32] = &[28];
/// Notable prerequisites: `Some(mana)` adds to the combo's mana; `None` disqualifies it.
type Prereqs = LazyLock<Vec<(Regex, Option<f64>)>>;
static PREREQS_2025: Prereqs = LazyLock::new(|| {
    vec![
        (Regex::new(r"walking ballista has at least two \+1/\+1 counters on it\.").unwrap(), Some(4.0)),
        (Regex::new(concat!("you have a way to give (", dot!(), r"+) ", give_keywords!())).unwrap(), None),
    ]
});
static PREREQS_DEC_2026: Prereqs = LazyLock::new(|| {
    vec![
        (Regex::new(r"(creatures you control|creature that) can tap to produce").unwrap(), None),
        (Regex::new(concat!("you have a way to give (", dot!(), r"+) ", give_keywords!())).unwrap(), None),
    ]
});

/// Per-bracket maximums (index = bracket - 1) for one rule; `NO_LIMIT` where the bracket allows any.
type Maxes = [usize; 5];
const NO_LIMIT: usize = usize::MAX;

/// The most of something each bracket allows, read from Wizards' rules as edh-brackets has them
/// (`None`: no limit).
fn maxes(system: System, limit: impl Fn(Rules) -> Option<usize>) -> Maxes {
    Bracket::ALL.map(|b| limit(system.rules(b)).unwrap_or(NO_LIMIT))
}

/// The first bracket (as an index) whose rules allow something: a card on one of the site's
/// restricted lists puts a deck at least there.
fn first_allowing(system: System, allows: impl Fn(Rules) -> bool) -> usize {
    Bracket::ALL.iter().position(|&b| allows(system.rules(b))).unwrap_or(4)
}

fn game_changer_maxes(system: System) -> Maxes {
    maxes(system, |r| r.game_changers.map(usize::from))
}

fn fast_mana_maxes(system: System) -> Maxes {
    maxes(system, |r| r.fast_mana_game_changers.map(usize::from))
}

fn denial_maxes(system: System) -> Maxes {
    maxes(system, |r| (!r.mass_land_denial).then_some(0))
}

/// Early (`early`) or any 2-card combos. December 2026 doesn't tell them apart, so there only
/// "none" and "any" are read.
fn combo_maxes(system: System, early: bool) -> Maxes {
    maxes(system, |r| match r.two_card_combos {
        Combos::None => Some(0),
        Combos::LateOnly if early => Some(0),
        Combos::LateOnly | Combos::Any => None,
    })
}

/// The site's reading of "no chained extra turns" (February 2025): up to 2 extra-turn cards in
/// bracket 2, 3 in bracket 3. Wizards gave no number.
const SITE_NOT_CHAINED: Maxes = [0, 2, 3, 3, 3];

fn turn_maxes(system: System) -> Maxes {
    let mut out = [0; 5];
    for (i, b) in Bracket::ALL.into_iter().enumerate() {
        out[i] = match system.rules(b).extra_turns {
            ExtraTurns::None => 0,
            ExtraTurns::NotChained => SITE_NOT_CHAINED[i],
            ExtraTurns::AtMostOne => 1,
            ExtraTurns::Any => NO_LIMIT,
        };
    }
    out
}

/// The first bracket allowing any number of extra turns, where a chainable one puts a deck.
fn turns_restricted_under(system: System) -> usize {
    first_allowing(system, |r| r.extra_turns == ExtraTurns::Any)
}

/// The first bracket allowing mass land denial, where a listed card puts a deck.
fn denial_restricted_under(system: System) -> usize {
    first_allowing(system, |r| r.mass_land_denial)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ComboHit {
    pub id: String,
    pub cards: Vec<String>,
    /// Mana needed including the battlefield pieces. Under [`System::Feb2026`], > 7 makes the
    /// combo "late"; December 2026 no longer looks at it.
    pub mana: f64,
}

fn system_before_it_was_stored() -> System {
    System::Feb2026
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BracketReport {
    /// The rules the deck was measured against. A report stored before there was a choice was
    /// measured against [`System::Feb2026`].
    #[serde(default = "system_before_it_was_stored")]
    pub system: System,
    /// What the site shows: max(rules floor, bracket implied by the power level).
    pub bracket: u8,
    /// The rules alone.
    pub floor: u8,
    /// The power level alone.
    pub from_level: u8,
    pub extra_turns: Vec<String>,
    /// Extra-turn cards on the site's restricted list (`extraTurns`): bracket 4 and up.
    pub extra_turns_chainable: Vec<String>,
    /// December 2026: extra-turn cards on the list whose recursion counts (`recuringExtraTurns`).
    #[serde(default)]
    pub extra_turns_recurring: Vec<String>,
    /// December 2026: cards that copy spells, when they count (the deck has an extra-turn card).
    #[serde(default)]
    pub extra_turn_copies: Vec<String>,
    /// December 2026: cards that recur cards from the graveyard, when they count (the deck has one
    /// of [`BracketReport::extra_turns_recurring`]).
    #[serde(default)]
    pub extra_turn_recursion: Vec<String>,
    pub land_denial: Vec<String>,
    pub land_denial_listed: Vec<String>,
    pub game_changers: Vec<String>,
    /// December 2026: the Game Changers filed under Permanent Fast Mana.
    #[serde(default)]
    pub fast_mana: Vec<String>,
    /// December 2026: every 2-card combo that counts, early or late.
    #[serde(default)]
    pub combos: Vec<ComboHit>,
    /// [`System::Feb2026`]: 2-card combos needing at most 7 mana. Empty under December 2026.
    pub early_combos: Vec<ComboHit>,
    /// [`System::Feb2026`]: 2-card combos needing more. Empty under December 2026.
    pub late_combos: Vec<ComboHit>,
    /// Informational only: the site defines a tutor rule but never feeds it any matches.
    pub tutors: Vec<String>,
}

impl BracketReport {
    /// Extra turns as December 2026 counts them: the extra-turn cards, plus one for each copy or
    /// recursion effect beyond the first (the first is "incidental"). Just the cards under
    /// [`System::Feb2026`], which has no copy or recursion effects.
    pub fn effective_extra_turns(&self) -> usize {
        let cards = self.extra_turns.len();
        let effects = self.extra_turn_copies.len() + self.extra_turn_recursion.len();
        // quirk: the effects only add once the deck has an extra-turn card, and only past the first
        if cards > 0 && effects > 1 { cards + effects - 1 } else { cards }
    }

    /// Human-readable reasons the rules floor is where it is: what raised it, or is restricted.
    pub fn reasons(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.game_changers.is_empty() {
            out.push(format!("{} Game Changer(s)", self.game_changers.len()));
        }
        match self.system {
            System::Feb2026 => {
                if !self.extra_turns.is_empty() {
                    out.push(format!("{} extra-turn card(s)", self.extra_turns.len()));
                }
            }
            System::Dec2026 => {
                if !self.fast_mana.is_empty() {
                    out.push(format!("{} fast-mana Game Changer(s)", self.fast_mana.len()));
                }
                if self.extra_turns.len() > turn_maxes(System::Dec2026)[0] {
                    out.push(format!("{} extra-turn cards", self.extra_turns.len()));
                }
                if self.effective_extra_turns() > self.extra_turns.len() {
                    out.push("extra turns copied or recurred".into());
                }
            }
        }
        if !self.extra_turns_chainable.is_empty() {
            out.push("chainable extra turns".into());
        }
        if !self.land_denial.is_empty() || !self.land_denial_listed.is_empty() {
            out.push("mass land denial".into());
        }
        if !self.combos.is_empty() {
            out.push(format!("{} two-card combo(s)", self.combos.len()));
        }
        if !self.early_combos.is_empty() {
            out.push(format!("{} early 2-card combo(s)", self.early_combos.len()));
        }
        if !self.late_combos.is_empty() {
            out.push(format!("{} late 2-card combo(s)", self.late_combos.len()));
        }
        out
    }
}

fn rule_level(matches: usize, maxes: &[usize; 5], restricted: usize, under_bracket: usize) -> usize {
    let mut h = 0;
    for (i, &m) in maxes.iter().enumerate() {
        if matches > m {
            h = i + 1;
        }
    }
    if restricted > 0 && h < under_bracket {
        h = under_bracket;
    }
    h
}

fn push_unique(v: &mut Vec<String>, name: &str) {
    if !v.iter().any(|x| x == name) {
        v.push(name.to_string());
    }
}

fn listed(list: &[&str], name: &str) -> bool {
    list.contains(&name) || list.contains(&name.split(" // ").next().unwrap_or(name))
}

/// The Commander Spellbook combos (Spellbook's "included") the site counts as 2-card combos under
/// `system`, with the mana each needs.
pub fn two_card_combos(cards: &[DeckCard], included: &[Combo], system: System, quirks: Quirks) -> Vec<ComboHit> {
    let (producers, prereqs) = match system {
        System::Feb2026 => (PRODUCER_FEATURES_2025, &PREREQS_2025),
        System::Dec2026 => (PRODUCER_FEATURES_DEC_2026, &PREREQS_DEC_2026),
    };
    let mut hits = Vec::new();
    for combo in included {
        let mut w = combo.cards.len() as u32;
        let la = combo.produces.iter().any(|f| !producers.contains(&f.id));
        let mut ba = combo.requires.is_empty();
        for r in &combo.requires {
            w += r.quantity;
            if !EXCUSED_TEMPLATES.contains(&r.template.id) {
                ba = true;
            }
            // quirk: runs after the line above, so a combo needing any template never counts
            if w < 3 {
                ba = false;
            }
        }
        if !quirks.template_combos {
            // Read like `producers`: a template on the list (`requirements`) keeps a combo out, any
            // other is a piece like a card.
            w = combo.cards.len() as u32 + combo.requires.iter().map(|r| r.quantity).sum::<u32>();
            ba = !combo.requires.iter().any(|r| EXCUSED_TEMPLATES.contains(&r.template.id));
        }
        let mut da = true;
        let mut ka = 0.0;
        if !combo.notable_prerequisites.is_empty() {
            for line in combo.notable_prerequisites.split('\n') {
                let lower = line.to_lowercase();
                for (re, add) in prereqs.iter() {
                    if re.is_match(&lower) {
                        match add {
                            Some(a) => ka += a,
                            None => da = false,
                        }
                    }
                }
            }
        }
        if la && ba && da && w < 3 {
            let ya: f64 = combo
                .cards
                .iter()
                .filter(|c| c.zone.iter().any(|z| z == "B"))
                .map(|c| cards.iter().find(|d| d.name == c.name).map(DeckCard::effective_cmc).unwrap_or(0.0))
                .sum();
            hits.push(ComboHit {
                id: combo.id.clone(),
                cards: combo.cards.iter().map(|c| c.name.clone()).collect(),
                mana: combo.mv + ya + ka,
            });
        }
    }
    hits
}

/// Sort Spellbook's "included" combos into early and late 2-card combos, as the site did under
/// [`System::Feb2026`].
pub fn classify_combos(cards: &[DeckCard], included: &[Combo], quirks: Quirks) -> (Vec<ComboHit>, Vec<ComboHit>) {
    two_card_combos(cards, included, System::Feb2026, quirks).into_iter().partition(|h| h.mana <= 7.0)
}

/// The bracket the site would show for this deck under `system`, repeating its mistakes or not.
/// `included` are the Commander Spellbook combos whose cards are all in the deck (what
/// Spellbook's find-my-combos calls "included"); `level` is the deck's power level.
pub fn bracket(cards: &[DeckCard], included: &[Combo], level: f64, system: System, quirks: Quirks) -> BracketReport {
    let mut r = match system {
        System::Feb2026 => rules_2025(cards, included, quirks),
        System::Dec2026 => rules_dec_2026(cards, included, quirks),
    };
    r.system = system;
    r.from_level = bracket_from_level(level, quirks);
    r.bracket = r.from_level.max(r.floor);
    r
}

/// The site from February 2025 (as ported from `main-C1lbqCDd.js`).
fn rules_2025(cards: &[DeckCard], included: &[Combo], quirks: Quirks) -> BracketReport {
    const S: System = System::Feb2026;
    let denial: &Regex = if quirks.denial_taxes { &DENIAL_RE } else { &DENIAL_NO_TAXES_RE };
    let mut r = BracketReport::default();
    let mut seen = HashSet::new();
    for card in cards {
        if !seen.insert(card.name.as_str()) {
            continue;
        }
        for text in &card.oracle_text {
            let w = text.to_lowercase();
            if TURNS_RE.is_match(&w) {
                push_unique(&mut r.extra_turns, &card.name);
            }
            if denial.is_match(&w) && !listed(MLD_WHITELIST, &card.name) {
                push_unique(&mut r.land_denial, &card.name);
            }
            if card.game_changer.is_game_changer() {
                push_unique(&mut r.game_changers, &card.name);
            }
            if listed(CHAINABLE_EXTRA_TURNS_2025, &card.name) {
                push_unique(&mut r.extra_turns_chainable, &card.name);
            }
            if listed(MASS_LAND_DENIAL_2025, &card.name) {
                push_unique(&mut r.land_denial_listed, &card.name);
            }
            if !card.is_land() && TUTOR_RE.is_match(&w) {
                push_unique(&mut r.tutors, &card.name);
            }
        }
    }
    let (early, late) = classify_combos(cards, included, quirks);
    r.early_combos = early;
    r.late_combos = late;
    let na = [
        rule_level(r.early_combos.len(), &combo_maxes(S, true), 0, 0),
        rule_level(r.late_combos.len(), &combo_maxes(S, false), 0, 0),
        rule_level(r.extra_turns.len(), &turn_maxes(S), r.extra_turns_chainable.len(), turns_restricted_under(S)),
        rule_level(r.land_denial.len(), &denial_maxes(S), r.land_denial_listed.len(), denial_restricted_under(S)),
        rule_level(r.game_changers.len(), &game_changer_maxes(S), 0, 0),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    r.floor = na as u8 + 1;
    r
}

/// The site since its December 17/18, 2026 update (`main-CpuLeVuN.js`).
fn rules_dec_2026(cards: &[DeckCard], included: &[Combo], quirks: Quirks) -> BracketReport {
    const S: System = System::Dec2026;
    let denial: &Regex = if quirks.denial_taxes { &DENIAL_RE } else { &DENIAL_NO_TAXES_RE };
    let mut r = BracketReport::default();
    let (mut copies, mut recursion) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    for card in cards {
        if !seen.insert(card.name.as_str()) {
            continue;
        }
        // quirk: like every rule here, the lists are only checked for a card with oracle text
        for text in &card.oracle_text {
            let w = text.to_lowercase();
            if RECUR_RE.is_match(&w) {
                push_unique(&mut recursion, &card.name);
            }
            if copies_spells(&if quirks.copy_triggers { w.clone() } else { w.replace("cast or copy", "cast") }) {
                push_unique(&mut copies, &card.name);
            }
            if TURNS_RE.is_match(&w) && !r.extra_turns.contains(&card.name) {
                r.extra_turns.push(card.name.clone());
                if listed(RECURRING_EXTRA_TURNS, &card.name) {
                    r.extra_turns_recurring.push(card.name.clone());
                }
            }
            if denial.is_match(&w) && !listed(MLD_WHITELIST, &card.name) {
                push_unique(&mut r.land_denial, &card.name);
            }
            if card.game_changer.is_game_changer() {
                push_unique(&mut r.game_changers, &card.name);
            }
            if card.game_changer.is_fast_mana() {
                push_unique(&mut r.fast_mana, &card.name);
            }
            if listed(CHAINABLE_EXTRA_TURNS_DEC_2026, &card.name)
                || (!quirks.scepter && card.name == "Magistrate's Scepter")
            {
                push_unique(&mut r.extra_turns_chainable, &card.name);
            }
            if listed(MASS_LAND_DENIAL_DEC_2026, &card.name) {
                push_unique(&mut r.land_denial_listed, &card.name);
            }
            if !card.is_land() && TUTOR_RE.is_match(&w) {
                push_unique(&mut r.tutors, &card.name);
            }
        }
    }
    // quirk: recursion counts only with an extra-turn card on the recurring list, but copies count
    // with any extra-turn card (any card the turns regex matched, restricted or not)
    if !r.extra_turns_recurring.is_empty() || (!quirks.recursion_list && !r.extra_turns.is_empty()) {
        r.extra_turn_recursion = recursion;
    }
    if !r.extra_turns.is_empty() {
        r.extra_turn_copies = copies;
    }
    r.combos = two_card_combos(cards, included, System::Dec2026, quirks);
    let na = [
        rule_level(r.combos.len(), &combo_maxes(S, false), 0, 0),
        rule_level(r.effective_extra_turns(), &turn_maxes(S), r.extra_turns_chainable.len(), turns_restricted_under(S)),
        rule_level(r.land_denial.len(), &denial_maxes(S), r.land_denial_listed.len(), denial_restricted_under(S)),
        rule_level(r.game_changers.len(), &game_changer_maxes(S), 0, 0),
        rule_level(r.fast_mana.len(), &fast_mana_maxes(S), 0, 0),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    r.floor = na as u8 + 1;
    r
}

#[cfg(test)]
mod tests {
    use edh_brackets::GameChangerCategory;

    use super::*;
    use crate::GameChanger;

    #[test]
    fn denial_regex_matches_like_javascript() {
        assert!(DENIAL_RE.is_match("noncreature spells cost {1} more to cast."));
        assert!(!DENIAL_RE.is_match("first strike\nnoncreature spells cost {1} more to cast."));
        assert!(DENIAL_RE.is_match("destroy all lands."));
        assert!(DENIAL_RE.is_match(
            "as long as winter orb is untapped, players can't untap more than one land during their untap steps."
        ));
        assert!(TURNS_RE.is_match("take an extra turn after this one."));
    }

    #[test]
    fn taxes_are_not_land_denial_once_put_right() {
        let thorn = vec![spell("Thorn of Amethyst", "Noncreature spells cost {1} more to cast.")];
        let armageddon = vec![spell("Armageddon", "Destroy all lands.")];
        let site = |d: &[DeckCard]| bracket(d, &[], 1.0, System::Dec2026, Quirks::SITE).floor;
        let ours = |d: &[DeckCard]| bracket(d, &[], 1.0, System::Dec2026, Quirks::EDH_SCOUT).floor;
        assert_eq!(site(&thorn), 5, "the site takes a tax for mass land denial");
        assert_eq!(ours(&thorn), 1);
        assert_eq!(ours(&armageddon), 5, "destroying all lands still is");
    }

    #[test]
    fn magecraft_does_not_copy_spells_once_put_right() {
        const EMERITUS: &str = "Magecraft — Whenever you cast or copy an instant or sorcery spell, draw a card.";
        let deck = vec![
            spell("Time Warp", TIME_WARP),
            spell("Archmage Emeritus", EMERITUS),
            spell("Archmage of Echoes", EMERITUS),
        ];
        let site = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!(site.extra_turn_copies.len(), 2, "the site takes magecraft for copying");
        let ours = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::EDH_SCOUT);
        assert!(ours.extra_turn_copies.is_empty(), "{:?}", ours.extra_turn_copies);
        assert_eq!(ours.floor, 1);
        let twincast = vec![spell("Time Warp", TIME_WARP), spell("Twincast", TWINCAST), spell("Reverberate", TWINCAST)];
        assert_eq!(bracket(&twincast, &[], 1.0, System::Dec2026, Quirks::EDH_SCOUT).floor, 4, "real copies count");
    }

    #[test]
    fn magistrates_scepter_is_restricted_once_put_right() {
        let deck = vec![spell("Magistrate's Scepter", "{4}, {T}: Put a charge counter on this artifact.")];
        assert_eq!(bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE).floor, 1);
        assert_eq!(bracket(&deck, &[], 1.0, System::Dec2026, Quirks::EDH_SCOUT).floor, 4);
    }

    #[test]
    fn the_limits_read_from_wizards_rules_are_the_ones_the_site_uses() {
        // As written in the site's code (`main-C1lbqCDd.js`, `main-CpuLeVuN.js`), 100 for "any".
        let site = |m: Maxes| m.map(|n| n.min(100));
        let feb = System::Feb2026;
        assert_eq!(site(turn_maxes(feb)), [0, 2, 3, 100, 100], "2025 extra turns");
        assert_eq!(site(denial_maxes(feb)), [0, 0, 0, 100, 100], "2025 land denial");
        assert_eq!(site(game_changer_maxes(feb)), [0, 0, 3, 100, 100], "2025 Game Changers");
        assert_eq!(site(combo_maxes(feb, true)), [0, 0, 0, 100, 100], "2025 early combos");
        assert_eq!(site(combo_maxes(feb, false)), [0, 0, 100, 100, 100], "2025 late combos");
        assert_eq!((turns_restricted_under(feb), denial_restricted_under(feb)), (3, 3), "2025 restricted lists");
        let dec = System::Dec2026;
        assert_eq!(site(turn_maxes(dec)), [1, 1, 1, 100, 100], "extra turns");
        assert_eq!(site(denial_maxes(dec)), [0, 0, 0, 0, 100], "land denial");
        assert_eq!(site(game_changer_maxes(dec)), [0, 0, 3, 6, 100], "Game Changers");
        assert_eq!(site(fast_mana_maxes(dec)), [0, 0, 0, 3, 100], "fast mana");
        assert_eq!(site(combo_maxes(dec, false)), [0, 0, 0, 100, 100], "combos");
        assert_eq!((turns_restricted_under(dec), denial_restricted_under(dec)), (3, 4), "restricted lists");
    }

    #[test]
    fn rule_levels() {
        let gcs = game_changer_maxes(System::Feb2026);
        assert_eq!(rule_level(0, &gcs, 0, 0), 0);
        assert_eq!(rule_level(1, &gcs, 0, 0), 2);
        assert_eq!(rule_level(4, &gcs, 0, 0), 3);
        let turns = turn_maxes(System::Feb2026);
        assert_eq!(rule_level(1, &turns, 0, 3), 1);
        assert_eq!(rule_level(1, &turns, 1, 3), 3);
    }

    fn two_card(id: &str, a: &str, b: &str, produces: u32) -> Combo {
        Combo {
            id: id.into(),
            mv: 0.0,
            cards: [a, b].iter().map(|n| crate::ComboCard { name: n.to_string(), zone: vec!["B".into()] }).collect(),
            produces: vec![crate::Feature { id: produces }],
            requires: vec![],
            notable_prerequisites: String::new(),
        }
    }

    fn creature(name: &str, cmc: f64) -> DeckCard {
        DeckCard {
            name: name.into(),
            quantity: 1,
            cmc,
            layout: "normal".into(),
            type_line: "Creature".into(),
            oracle_text: vec![String::new()],
            ..Default::default()
        }
    }

    fn spell(name: &str, text: &str) -> DeckCard {
        DeckCard { type_line: "Sorcery".into(), oracle_text: vec![text.into()], ..creature(name, 3.0) }
    }

    fn game_changer(name: &str, gc: impl Into<GameChanger>) -> DeckCard {
        DeckCard { game_changer: gc.into(), ..creature(name, 2.0) }
    }

    fn floor(deck: &[DeckCard], combos: &[Combo], system: System) -> u8 {
        bracket(deck, combos, 1.0, system, Quirks::SITE).floor
    }

    const TIME_WARP: &str = "Target player takes an extra turn after this one.";
    const TEMPORAL_MASTERY: &str = "Take an extra turn after this one. Exile Temporal Mastery.\nMiracle {1}{U} (You may cast this card for \
         its miracle cost when you draw it if it's the first card you drew this turn.)";
    const TWINCAST: &str = "Copy target instant or sorcery spell. You may choose new targets for the copy.";
    const REGROWTH: &str = "Return target card from your graveyard to your hand.";
    const ARCHAEOMANCER: &str =
        "When this creature enters, return target instant or sorcery card from your graveyard to your hand.";

    #[test]
    fn a_card_and_a_generic_piece_count_as_a_2_card_combo_once_put_right() {
        let needing = |id: &str, card: &str, template: u32| Combo {
            requires: vec![crate::Requirement { template: crate::Template { id: template }, quantity: 1 }],
            cards: vec![crate::ComboCard { name: card.into(), zone: vec!["B".into()] }],
            ..two_card(id, "", "", 999)
        };
        let deck = vec![creature("A", 3.0), creature("B", 3.0)];
        let generic = [needing("1", "A", 1)];
        let untapper = [needing("2", "B", 28)];
        let fixed = Quirks::EDH_SCOUT;
        assert!(two_card_combos(&deck, &generic, System::Dec2026, Quirks::SITE).is_empty(), "the site's quirk");
        assert_eq!(two_card_combos(&deck, &generic, System::Dec2026, fixed).len(), 1, "a piece like a card");
        assert!(
            two_card_combos(&deck, &untapper, System::Dec2026, fixed).is_empty(),
            "the site's `requirements` (template 28) keep a combo out"
        );
        let two_cards_and_a_template = [Combo { cards: two_card("3", "A", "B", 999).cards, ..needing("3", "A", 1) }];
        assert!(two_card_combos(&deck, &two_cards_and_a_template, System::Dec2026, fixed).is_empty(), "3 pieces");
    }

    #[test]
    fn early_late_and_mana_only_combos() {
        let deck = vec![creature("A", 2.0), creature("B", 3.0), creature("C", 5.0), creature("D", 5.0)];
        let early = two_card("1", "A", "B", 999);
        let late = two_card("2", "C", "D", 999);
        let mana_only = two_card("3", "A", "C", 7); // feature 7 is in the producer list
        let (e, l) = classify_combos(&deck, &[early, late, mana_only], Quirks::SITE);
        assert_eq!(e.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["1"]);
        assert_eq!(l.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["2"]);
        let r = bracket(&deck, &[two_card("1", "A", "B", 999)], 6.0, System::Feb2026, Quirks::SITE);
        assert_eq!((r.floor, r.from_level, r.bracket), (4, 2, 4));
    }

    #[test]
    fn any_two_card_combo_is_bracket_4_even_a_late_one() {
        let deck = vec![creature("C", 5.0), creature("D", 5.0)];
        let late = [two_card("2", "C", "D", 999)];
        assert_eq!(floor(&deck, &late, System::Feb2026), 3, "2025: a late combo was fine in bracket 3");
        let r = bracket(&deck, &late, 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!(r.floor, 4, "December 2026: no two-card combos below bracket 4");
        assert_eq!(r.combos.len(), 1);
        assert_eq!(r.combos[0].mana, 10.0, "the mana is still worked out, for display");
        assert!(r.early_combos.is_empty() && r.late_combos.is_empty(), "no early/late split any more");
        assert_eq!(r.reasons(), ["1 two-card combo(s)"]);
    }

    #[test]
    fn feature_249_no_longer_makes_a_combo_count() {
        let deck = vec![creature("A", 2.0), creature("B", 3.0)];
        let combo = [two_card("1", "A", "B", 249)];
        assert_eq!(floor(&deck, &combo, System::Feb2026), 4);
        assert_eq!(floor(&deck, &combo, System::Dec2026), 1);
    }

    #[test]
    fn creatures_tapping_for_mana_disqualify_a_combo_and_walking_ballista_adds_no_mana() {
        let deck = vec![creature("A", 2.0), creature("B", 3.0)];
        let needs = |prereq: &str| Combo { notable_prerequisites: prereq.into(), ..two_card("1", "A", "B", 999) };
        let tapper = [needs("Some creatures you control can tap to produce mana.")];
        assert_eq!(two_card_combos(&deck, &tapper, System::Feb2026, Quirks::SITE).len(), 1);
        assert!(two_card_combos(&deck, &tapper, System::Dec2026, Quirks::SITE).is_empty());
        let ballista = [needs("Walking Ballista has at least two +1/+1 counters on it.")];
        assert_eq!(two_card_combos(&deck, &ballista, System::Feb2026, Quirks::SITE)[0].mana, 9.0);
        assert_eq!(two_card_combos(&deck, &ballista, System::Dec2026, Quirks::SITE)[0].mana, 5.0);
    }

    #[test]
    fn a_fast_mana_game_changer_lifts_an_otherwise_bracket_3_deck_to_4() {
        use GameChangerCategory::*;
        let deck = |vault: GameChanger| {
            vec![
                game_changer("Rhystic Study", Advantage),
                game_changer("Demonic Tutor", Tutor),
                game_changer("Mana Vault", vault),
            ]
        };
        assert_eq!(
            floor(&deck(GameChanger::Yes), &[], System::Dec2026),
            3,
            "three Game Changers are fine in bracket 3"
        );
        let r = bracket(&deck(FastMana.into()), &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!(r.floor, 4, "but not a fast-mana one");
        assert_eq!(r.fast_mana, ["Mana Vault"]);
        assert_eq!(r.reasons(), ["3 Game Changer(s)", "1 fast-mana Game Changer(s)"]);
        assert_eq!(floor(&deck(FastMana.into()), &[], System::Feb2026), 3, "2025 had no fast-mana rule");
    }

    #[test]
    fn only_a_fastmana_category_counts_as_fast_mana() {
        let deck = vec![game_changer("Mana Vault", true), creature("A", 2.0)];
        let r = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert!(r.fast_mana.is_empty(), "card data without categories has no fast mana: {:?}", r.fast_mana);
        assert_eq!(r.floor, 3);
    }

    #[test]
    fn four_fast_mana_game_changers_are_bracket_5_and_three_are_4() {
        let vaults = |n: usize| -> Vec<DeckCard> {
            (0..n).map(|i| game_changer(&format!("Mox {i}"), GameChangerCategory::FastMana)).collect()
        };
        assert_eq!(floor(&vaults(3), &[], System::Dec2026), 4);
        assert_eq!(floor(&vaults(4), &[], System::Dec2026), 5);
        assert_eq!(floor(&vaults(4), &[], System::Feb2026), 4, "2025 had no limit beyond 3 Game Changers");
    }

    #[test]
    fn seven_game_changers_are_bracket_5_and_six_are_4() {
        let gcs = |n: usize| -> Vec<DeckCard> { (0..n).map(|i| game_changer(&format!("GC {i}"), true)).collect() };
        assert_eq!(floor(&gcs(6), &[], System::Dec2026), 4);
        assert_eq!(floor(&gcs(7), &[], System::Dec2026), 5);
        assert_eq!(floor(&gcs(7), &[], System::Feb2026), 4);
    }

    #[test]
    fn one_extra_turn_card_is_allowed_everywhere_and_two_are_bracket_4() {
        let one = vec![spell("Temporal Mastery", TEMPORAL_MASTERY)];
        assert_eq!(floor(&one, &[], System::Dec2026), 1);
        assert!(
            bracket(&one, &[], 1.0, System::Dec2026, Quirks::SITE).reasons().is_empty(),
            "one extra turn raises nothing"
        );
        assert_eq!(floor(&one, &[], System::Feb2026), 2);
        let two = vec![spell("Temporal Mastery", TEMPORAL_MASTERY), spell("Time Warp", TIME_WARP)];
        let r = bracket(&two, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!(r.floor, 4);
        assert_eq!(r.reasons(), ["2 extra-turn cards"]);
        assert!(r.extra_turns_chainable.is_empty(), "Time Warp is no longer restricted");
        assert_eq!(floor(&two, &[], System::Feb2026), 4, "2025: Time Warp was on the restricted list");
    }

    #[test]
    fn copies_of_an_extra_turn_count_beyond_the_first() {
        let mut deck = vec![spell("Temporal Mastery", TEMPORAL_MASTERY), spell("Twincast", TWINCAST)];
        let r = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!((r.floor, r.effective_extra_turns()), (1, 1), "one copy effect is incidental");
        assert_eq!(r.extra_turn_copies, ["Twincast"]);
        deck.push(spell("Reverberate", TWINCAST));
        let r = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!((r.floor, r.effective_extra_turns()), (4, 2), "the second copy effect is another extra turn");
        assert_eq!(r.reasons(), ["extra turns copied or recurred"]);
        assert_eq!(floor(&deck, &[], System::Feb2026), 2, "2025 didn't look for copies");
    }

    #[test]
    fn copy_effects_without_an_extra_turn_card_count_for_nothing() {
        let deck = vec![spell("Twincast", TWINCAST), spell("Reverberate", TWINCAST), spell("Regrowth", REGROWTH)];
        let r = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!(r.floor, 1);
        assert!(r.extra_turn_copies.is_empty() && r.extra_turn_recursion.is_empty(), "{r:?}");
    }

    #[test]
    fn recursion_counts_only_with_an_extra_turn_card_on_the_recurring_list() {
        let recursion = [spell("Regrowth", REGROWTH), spell("Archaeomancer", ARCHAEOMANCER)];
        let mut warp = vec![spell("Time Warp", TIME_WARP)];
        warp.extend(recursion.iter().cloned());
        let r = bracket(&warp, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!(r.extra_turns_recurring, ["Time Warp"]);
        assert_eq!(r.extra_turn_recursion, ["Regrowth", "Archaeomancer"]);
        assert_eq!((r.floor, r.effective_extra_turns()), (4, 2));
        let mut mastery = vec![spell("Temporal Mastery", TEMPORAL_MASTERY)];
        mastery.extend(recursion.iter().cloned());
        let r = bracket(&mastery, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert!(r.extra_turn_recursion.is_empty(), "quirk: Temporal Mastery isn't on the recurring list");
        assert_eq!(r.floor, 1);
    }

    #[test]
    fn recursion_counts_with_any_extra_turn_card_once_the_recurring_list_is_put_aside() {
        let deck = vec![
            spell("Temporal Mastery", TEMPORAL_MASTERY),
            spell("Regrowth", REGROWTH),
            spell("Archaeomancer", ARCHAEOMANCER),
        ];
        let r = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::EDH_SCOUT);
        assert!(r.extra_turn_recursion.is_empty(), "edh-scout keeps the site's recurring list");
        let any_card = Quirks { recursion_list: false, ..Quirks::EDH_SCOUT };
        let r = bracket(&deck, &[], 1.0, System::Dec2026, any_card);
        assert_eq!(r.extra_turn_recursion, ["Regrowth", "Archaeomancer"]);
        assert_eq!(r.floor, 4);
    }

    #[test]
    fn copies_and_recursion_add_up() {
        let deck = vec![spell("Time Warp", TIME_WARP), spell("Twincast", TWINCAST), spell("Regrowth", REGROWTH)];
        let r = bracket(&deck, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert_eq!((r.floor, r.effective_extra_turns()), (4, 2));
    }

    #[test]
    fn restricted_extra_turn_cards_are_bracket_4_even_without_extra_turn_text() {
        let nexus = vec![spell("Nexus of Fate", "Take an extra turn after this one.")];
        assert_eq!(floor(&nexus, &[], System::Dec2026), 4);
        // Its "−10: Take two extra turns after this one." isn't what the turns regex looks for.
        let teferi = vec![spell("Teferi, Master of Time", "−10: Take two extra turns after this one.")];
        let r = bracket(&teferi, &[], 1.0, System::Dec2026, Quirks::SITE);
        assert!(r.extra_turns.is_empty());
        assert_eq!((r.floor, r.reasons()), (4, vec!["chainable extra turns".to_string()]));
        let scepter = vec![spell("Magistrate's Scepter", "Remove three charge counters: Take an extra turn.")];
        assert_eq!(floor(&scepter, &[], System::Dec2026), 1, "quirk: the list spells it without the apostrophe");
        let no_text = vec![DeckCard { oracle_text: vec![], ..spell("Nexus of Fate", "") }];
        assert_eq!(floor(&no_text, &[], System::Dec2026), 1, "quirk: a card without oracle text isn't looked up");
    }

    #[test]
    fn mass_land_denial_is_bracket_5() {
        let armageddon = vec![spell("Armageddon", "Destroy all lands.")];
        assert_eq!(floor(&armageddon, &[], System::Dec2026), 5);
        assert_eq!(floor(&armageddon, &[], System::Feb2026), 4);
        let breach = vec![spell("Mana Breach", "Whenever a player casts a spell, that player returns a land.")];
        assert_eq!(floor(&breach, &[], System::Dec2026), 5, "Mana Breach joined the list");
        assert_eq!(floor(&breach, &[], System::Feb2026), 1);
        let levy = vec![spell("Charitable Levy", "Noncreature spells cost {1} more to cast.")];
        assert_eq!(floor(&levy, &[], System::Dec2026), 1, "still whitelisted");
    }

    #[test]
    fn copy_regex_matches_like_javascript() {
        let yes = [
            "copy target instant or sorcery spell. you may choose new targets for the copy.",
            "whenever you cast your first instant or sorcery spell each turn, copy that spell.",
            "when you cast your next instant or sorcery spell this turn, copy that spell.",
            "whenever you cast an instant or sorcery spell, you may copy it.",
            "you cast a spell that targets a creature or a sorcery spell, copy it",
            "the next sorcery spell you cast this turn has storm.",
            "if a sorcery spell would be put into your graveyard, put it into your hand instead of into your graveyard.",
        ];
        for t in yes {
            assert!(copies_spells(t), "should match: {t}");
        }
        let no = [
            "whenever you cast an instant or sorcery spell that targets only this creature, copy that spell.",
            "whenever you cast a spell, draw a card.\ncopy it.",
            "you cast a spell\u{2028}copy it",
            "draw a card.",
        ];
        for t in no {
            assert!(!copies_spells(t), "should not match: {t:?}");
        }
    }

    #[test]
    fn recur_regex_matches_like_javascript() {
        assert!(RECUR_RE.is_match(&REGROWTH.to_lowercase()));
        assert!(RECUR_RE.is_match(&ARCHAEOMANCER.to_lowercase()));
        assert!(RECUR_RE.is_match(
            "when this land enters untapped, you may put target instant or sorcery card from your graveyard on top of \
             your library."
        ));
        assert!(RECUR_RE.is_match("target sorcery card in your graveyard gains flashback until end of turn."));
        assert!(!RECUR_RE.is_match("subtarget card from your graveyard to your hand"), "\\b before the word");
        assert!(!RECUR_RE.is_match("target card from your graveyard to your handy"), "\\b after the word");
        assert!(RECUR_RE.is_match("é target card from your graveyard to your hand"), "\\b is ASCII-only");
        assert!(!RECUR_RE.is_match("target card\nfrom your graveyard to your hand"), "no match across lines");
    }
}
