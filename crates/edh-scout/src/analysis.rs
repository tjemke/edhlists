//! Everything we know about one deck: EDHPowerLevel score and bracket, structure, synergy, salt, combos.

use std::collections::{HashMap, HashSet};

use edh_brackets::System;
use edh_data::cards::{Card, CardDb};
use edh_data::combos::{self as spellbook, ComboDb, bracket_tag_name};
use edh_data::deck::{Bracket, Deck};
use edh_data::edhrec::{CommanderPage, EdhrecCombo};
use edh_data::flags::Flag;
use edh_data::text::{fold, front_face};
use edhpl::{BracketReport, PowerLevel, Quirks};
use serde::{Deserialize, Serialize};

use crate::filters::Matched;
use crate::roles::{self, Entry, Structure};
use crate::templates::Templates;

/// Shared, per-commander inputs for analysing many decks.
pub struct Context<'a> {
    pub cards: &'a CardDb,
    pub combos: &'a ComboDb,
    /// The cards that fit the combos' generic pieces.
    pub templates: &'a Templates<'a>,
    pub commander: Option<&'a CommanderPage>,
    /// Top-salt cards, by front-face name.
    pub salt: &'a HashMap<String, f64>,
    pub edhrec_combos: &'a [EdhrecCombo],
    /// What a land in this commander's decks is worth on average, if that's known.
    pub lands: Option<LandBase>,
    /// The Commander Brackets the bracket is worked out under.
    pub system: System,
}

/// What a land is worth on average in a commander's decks (EDHPowerLevel's impact), and where
/// that comes from: `Power*` scores each of a deck's lands at this instead of its own.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LandBase {
    pub per_land: f64,
    pub from: LandSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LandSource {
    /// This many of the commander's stored decks, the newest (at most [`LAND_BASE_MAX_DECKS`]).
    Stored(usize),
    /// EDHREC's average deck for the commander.
    EdhrecAverage,
    /// This many of Wizards' Commander precons of the commander's colour identity.
    Precons(usize),
}

/// Which lands `Power*` prices a deck's against (`--lands`, `[search] lands`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LandChoice {
    /// The commander's stored decks once there are 100, EDHREC's average deck until then.
    #[default]
    Auto,
    /// The commander's stored decks, however few.
    Stored,
    /// EDHREC's average deck for the commander.
    Edhrec,
    /// Wizards' Commander precons of the commander's colour identity (`sync` downloads them).
    Precon,
}

impl LandChoice {
    /// Whether EDHREC's average deck is needed, with this many of the commander's decks stored.
    pub fn wants_average_deck(self, stored: usize) -> bool {
        match self {
            LandChoice::Auto => stored < LAND_BASE_MIN_DECKS,
            LandChoice::Edhrec => true,
            LandChoice::Stored | LandChoice::Precon => false,
        }
    }
}

/// Stored decks it takes before their lands stand in for EDHREC's average deck: the average land
/// of 100 random Tom Bombadil decks is within 0.26 impact of all 17,615 nine times in ten, about
/// 0.1 power.
pub const LAND_BASE_MIN_DECKS: usize = 100;
/// Stored decks the average is taken over, the newest first: plenty, and quick to read.
pub const LAND_BASE_MAX_DECKS: usize = 1000;

impl LandBase {
    /// Where the average comes from, for the details and report.
    pub fn describe(&self) -> String {
        match self.from {
            LandSource::Stored(n) => format!("the average land of {n} stored decks"),
            LandSource::EdhrecAverage => "the average land of EDHREC's average deck".into(),
            LandSource::Precons(1) => "the average land of its colours' precon".into(),
            LandSource::Precons(n) => format!("the average land of its colours' {n} precons"),
        }
    }
}

/// The average land in these decklists, by EDHPowerLevel's impact (MDFCs aside: they're spells
/// too, and `Power*` leaves them be); `None` without any lands the card database knows.
pub fn average_land<'a>(
    decks: impl IntoIterator<Item = impl IntoIterator<Item = (&'a str, u32)>>,
    cards: &CardDb,
) -> Option<f64> {
    let mut impact: HashMap<&str, Option<f64>> = HashMap::new();
    let (mut total, mut n) = (0.0, 0u32);
    for deck in decks {
        for (name, qty) in deck {
            let per = *impact.entry(name).or_insert_with(|| {
                let card = cards.get(name).filter(|c| c.is_land() && !c.is_mdfc())?;
                Some(edhpl::power_level(&[edhpl_card(card, 1, false, System::LATEST)], QUIRKS).land_impact)
            });
            if let Some(per) = per {
                total += per * f64::from(qty);
                n += qty;
            }
        }
    }
    (n > 0).then(|| total / f64::from(n))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Synergy {
    /// Mean EDHREC synergy over the deck's nonland cards (unlisted cards count as 0).
    pub average: f64,
    /// Cards notably more common with this commander than elsewhere (synergy >= 0.15).
    pub signature: Vec<(String, f64)>,
    /// How many of the nonland cards the average is over are on the commander's EDHREC page: the
    /// rest count as 0, so a deck on another plan than the page reads as about 0% with few listed.
    #[serde(default)]
    pub listed: u32,
    /// The nonland cards the average is over (commanders left out).
    #[serde(default)]
    pub cards: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ComboInfo {
    pub cards: Vec<String>,
    /// The generic pieces it needs besides its cards (Spellbook's templates), and how many cards
    /// in the deck fit each.
    #[serde(default)]
    pub needs: Vec<Need>,
    pub results: Vec<String>,
    /// Commander Spellbook's tag (Exhibition ... Ruthless).
    pub tag: String,
    /// EDHREC community vote on which bracket the combo belongs in, if anyone voted.
    pub vote: Option<String>,
}

/// A generic combo piece: "an instant/sorcery that untaps a creature".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub what: String,
    /// How many of the deck's other cards fit it; `None` when that can't be checked.
    pub in_deck: Option<u32>,
}

impl Need {
    /// What a combo line says after it: "(3 in deck)", "(not checked)".
    pub fn count_label(&self) -> String {
        match self.in_deck {
            Some(n) => format!("({n} in deck)"),
            None => "(not checked)".into(),
        }
    }
}

impl ComboInfo {
    /// Its cards and generic pieces: "Stella Lee, Wild Card + an instant/sorcery that untaps a
    /// creature (3 in deck)".
    pub fn pieces(&self) -> String {
        let needs = self.needs.iter().map(|n| format!("{} {}", n.what, n.count_label()));
        self.cards.iter().cloned().chain(needs).collect::<Vec<_>>().join(" + ")
    }

    /// EDHREC's community vote, saying which brackets it was cast under when that isn't
    /// `system`: "voted B4-5", "voted B4-5 (Feb 2026)".
    pub fn vote_label(&self, system: System) -> Option<String> {
        let v = self.vote.as_ref()?;
        Some(format!("voted B{v}{}", edh_data::edhrec::COMBO_VOTE_BRACKETS.qualifier(system)))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub power: PowerLevel,
    pub bracket: BracketReport,
    pub structure: Structure,
    pub synergy: Option<Synergy>,
    pub salt: Option<f64>,
    pub salty_cards: Vec<(String, f64)>,
    pub combos: Vec<ComboInfo>,
    /// Names the card database doesn't know; they are left out of every score.
    pub unknown: Vec<String>,
    pub card_count: u32,
    /// A commander changes how many cards the deck may have (Whtz, the Bibliophile's Rulebreaker),
    /// so its count is worth showing even at 100.
    #[serde(default)]
    pub sets_deck_size: bool,
    /// Per `-T` card filter: how many of the deck's cards count, and which.
    #[serde(default)]
    pub matches: Vec<Matched>,
    /// What `Power*` scored the deck's lands at, if anything.
    #[serde(default)]
    pub lands: Option<LandBase>,
    /// The bracket under the Commander Brackets in force when the deck was saved, where that is
    /// another system than [`Analysis::bracket`]'s: what its owner built against.
    #[serde(default)]
    pub saved_under: Option<BracketReport>,
    /// The bracket EDHPowerLevel's own page shows, where its mistakes put it elsewhere (see
    /// [`QUIRKS`]).
    #[serde(default)]
    pub site: Option<BracketReport>,
    /// The power level EDHPowerLevel's page shows, with [`Analysis::site`].
    #[serde(default)]
    pub site_power: f64,
}

/// The mistakes of EDHPowerLevel's that edh-scout repeats: see [`Quirks::EDH_SCOUT`].
pub const QUIRKS: Quirks = Quirks::EDH_SCOUT;

impl Analysis {
    /// Why EDHPowerLevel's page shows another bracket: "EDHPowerLevel shows B5: it takes Thorn of
    /// Amethyst for mass land denial". `None` when only a power level just across a threshold
    /// tells them apart (less than [`SITE_POWER_NOTICE`]).
    pub fn site_note(&self) -> Option<String> {
        let site = self.site.as_ref()?;
        let why = site_differences((site, self.site_power), (&self.bracket, self.power.level));
        if why.is_empty() {
            return None;
        }
        Some(format!("EDHPowerLevel shows {}: it {}", site.system.label(site.bracket), why.join(", ")))
    }

    /// When the bracket moved since the deck was saved: "was B3 Upgraded under the Feb 2026
    /// brackets it was saved under (2026-05-31), floor from 1 late 2-card combo(s)".
    pub fn saved_under_note(&self, savedate: Option<&str>) -> Option<String> {
        let then = self.saved_under.as_ref().filter(|r| r.bracket != self.bracket.bracket)?;
        let when = savedate.map(|d| format!(" ({})", d.get(..10).unwrap_or(d))).unwrap_or_default();
        let reasons = then.reasons();
        let why = if reasons.is_empty() { String::new() } else { format!(", floor from {}", reasons.join(", ")) };
        Some(format!(
            "was {} under the {} brackets it was saved under{when}{why}",
            then.system.label(then.bracket),
            then.system.short()
        ))
    }

    /// `Power*`: the power level with each land worth the commander's average land.
    pub fn power_star(&self) -> Option<f64> {
        self.lands.map(|b| self.power.with_lands_at(b.per_land))
    }
}

/// The site's "bracket 0" for a power level past the top of its curve ([`Quirks::top_power`]).
const NO_BRACKET: Bracket = Bracket(0);

/// How far EDHPowerLevel's power level must be from ours to be worth a word. Its curves' jumps
/// (`Quirks::curve_steps`) make up the difference: on 24.7k stored decks, of the 362 whose power
/// lands in another bracket than the site's, half differ by less than 0.02 and 4 by 0.1 or more.
pub const SITE_POWER_NOTICE: f64 = 0.1;

/// What EDHPowerLevel reads differently from edh-scout, as "it …" clauses: "takes Thorn of
/// Amethyst for mass land denial", "doesn't count Anzrag, the Quake-Mole and a generic piece as a
/// 2-card combo".
fn site_differences((site, site_power): (&BracketReport, f64), (ours, power): (&BracketReport, f64)) -> Vec<String> {
    let missing = |theirs: &[String], ours: &[String]| -> Vec<String> {
        theirs.iter().filter(|c| !ours.contains(c)).cloned().collect()
    };
    let mut why = Vec::new();
    let denial = missing(&site.land_denial, &ours.land_denial);
    if !denial.is_empty() {
        why.push(format!("takes {} for mass land denial", denial.join(", ")));
    }
    let copies = missing(&site.extra_turn_copies, &ours.extra_turn_copies);
    if !copies.is_empty() {
        why.push(format!("takes {} for copying spells", copies.join(", ")));
    }
    let restricted = missing(&ours.extra_turns_chainable, &site.extra_turns_chainable);
    if !restricted.is_empty() {
        why.push(format!("misses {} on its restricted list", restricted.join(", ")));
    }
    // Only a combo with a generic piece (a Spellbook template) is ours and not the site's: what
    // it lists is the one card besides that piece.
    fn combos(r: &BracketReport) -> impl Iterator<Item = &edhpl::ComboHit> {
        r.combos.iter().chain(&r.early_combos).chain(&r.late_combos)
    }
    for c in combos(ours).filter(|c| !combos(site).any(|s| s.id == c.id)) {
        why.push(format!("doesn't count {} and a generic piece as a 2-card combo", c.cards.join(" and ")));
    }
    if site.from_level == NO_BRACKET && ours.from_level != NO_BRACKET {
        why.push("puts power 10 in no bracket".into());
    } else if site.from_level != ours.from_level && (site_power - power).abs() >= SITE_POWER_NOTICE {
        // Two decimals: the difference is small, and both sit near a bracket threshold.
        let label = |l: f64| if l >= 10.0 { "10+".to_string() } else { format!("{l:.2}") };
        why.push(format!(
            "scores power {}, not {}, its price and popularity curves jumping at each step",
            label(site_power),
            label(power)
        ));
    }
    why
}

/// Bump when a change to scoring (here, in `roles.rs` or in `edhpl`) changes any deck's [`Score`]:
/// scores the deck database kept from an older version are then worked out again. The
/// `scores_are_pinned_to_the_scorer_version` test fails when a change goes unnoticed.
pub const SCORER_VERSION: u32 = 4;

/// What a [`Score`] depends on besides the deck itself: the scorer, the card and combo databases
/// (prices, Game Changers, Tagger roles and combos all move with `sync`) and the bracket system,
/// so scores kept under one system are worked out again under another.
pub fn score_epoch(cards: &CardDb, combos: &ComboDb, system: System) -> i64 {
    let numbers = [u64::from(SCORER_VERSION), cards.built, combos.built];
    fingerprint(numbers.iter().flat_map(|n| n.to_le_bytes()).chain(system.id().bytes()))
}

/// What synergy depends on besides the deck: the commander's EDHREC page, refreshed weekly
/// (0 without one).
pub fn synergy_source(page: Option<&CommanderPage>) -> i64 {
    let Some(page) = page else { return 0 };
    let mut cards: Vec<(&String, f64)> = page.cards.iter().map(|(n, s)| (n, s.synergy)).collect();
    cards.sort_by(|a, b| a.0.cmp(b.0));
    let bytes = page.num_decks.to_le_bytes().into_iter().chain(
        cards
            .into_iter()
            .flat_map(|(n, syn)| n.bytes().chain([0]).chain(syn.to_bits().to_le_bytes()).collect::<Vec<u8>>()),
    );
    fingerprint(bytes)
}

/// FNV-1a over `bytes`: stable across runs and builds, unlike the standard library's hasher.
fn fingerprint(bytes: impl IntoIterator<Item = u8>) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    // Never 0, which stands for "no commander page".
    (h | 1) as i64
}

/// What the deck list, the ranking and the deck database keep for every deck: a few numbers.
/// The rest of an [`Analysis`] (reasons, card lists, combos) is worked out again, in about a
/// millisecond, when a deck is opened or exported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Score {
    /// EDHPowerLevel's 0-10 power level.
    pub power: f64,
    /// `Power*`: the power level with each land worth what a land in this commander's decks is on
    /// average, so what the mana base cost doesn't count; `None` when that average isn't known.
    /// Not kept in the deck database: the average changes as decks are stored, so it's worked
    /// out again with [`power_level`].
    #[serde(default)]
    pub power_star: Option<f64>,
    pub bracket: Bracket,
    /// The bracket EDHPowerLevel's rules alone set.
    pub floor: Bracket,
    /// Closeness to the deckbuilding template, 0-1.
    pub structure: f64,
    /// Average EDHREC synergy with the commander, when its page was there to compare with.
    pub synergy: Option<f64>,
    /// EDHREC's deck salt.
    pub salt: Option<f64>,
    /// The bracket under the Commander Brackets in force when the deck was saved, where that
    /// differs from [`Score::bracket`] (see [`Analysis::saved_under`]).
    #[serde(default)]
    pub saved_under: Option<Bracket>,
}

impl Score {
    pub fn of(a: &Analysis) -> Self {
        Self {
            power: a.power.level,
            power_star: a.power_star(),
            bracket: a.bracket.bracket,
            floor: a.bracket.floor,
            structure: a.structure.score,
            synergy: a.synergy.as_ref().map(|s| s.average),
            salt: a.salt,
            saved_under: a.saved_under.as_ref().map(|r| r.bracket).filter(|&b| b != a.bracket.bracket),
        }
    }

    /// The bracket with an arrow when it moved since the deck was saved: "B4↑", "B3↓", "B3".
    pub fn bracket_label(&self) -> String {
        match self.saved_under {
            Some(then) if then < self.bracket => format!("{}↑", self.bracket),
            Some(then) if then > self.bracket => format!("{}↓", self.bracket),
            _ => self.bracket.to_string(),
        }
    }

    /// The power level as EDHPowerLevel shows it ("6.2", "10+").
    pub fn power_label(&self) -> String {
        level_label(self.power)
    }

    /// [`Score::power_star`], shown like the power level ("–" when it isn't known).
    pub fn power_star_label(&self) -> String {
        self.power_star.map_or("–".into(), level_label)
    }
}

/// A 0-10 level as EDHPowerLevel shows it ("6.2", "10+").
pub fn level_label(level: f64) -> String {
    if level >= 10.0 { "10+".into() } else { format!("{level:.1}") }
}

/// The deck's EDHPowerLevel power level alone, for a score the deck database kept: about a tenth
/// of a full analysis, without the combos.
pub fn power_level(deck: &Deck, cards: &CardDb) -> PowerLevel {
    let (entries, _) = resolve(deck, cards);
    // The power level doesn't look at Game Changers, so any system will do.
    let pl_cards: Vec<edhpl::DeckCard> =
        entries.iter().map(|e| edhpl_card(e.card, e.qty, e.commander, System::LATEST)).collect();
    edhpl::power_level(&pl_cards, QUIRKS)
}

/// A card record in the shape EDHPowerLevel's scorer takes, a Game Changer or not as `system` has
/// it.
pub fn edhpl_card(card: &Card, quantity: u32, is_commander: bool, system: System) -> edhpl::DeckCard {
    edhpl::DeckCard {
        name: card.name.clone(),
        quantity,
        is_commander,
        cmc: card.mv,
        price: card.usd,
        edhrec_rank: card.rank,
        reserved: card.reserved,
        // EDHPowerLevel reads colours as Scryfall writes them; it only asks which and how many.
        colors: card.colors.map(|set| set.iter().map(|c| c.to_string()).collect()),
        layout: card.layout.code().to_string(),
        type_line: card.type_line.clone(),
        oracle_text: card.oracle.clone(),
        game_changer: game_changer_under(card, system),
    }
}

/// Whether `card` is a Game Changer under `system`, as EDHPowerLevel reads it: a system no longer
/// kept up to date has its own list ([`System::frozen_game_changers`]); the current one goes by
/// card data, with the category where Scryfall gives one.
fn game_changer_under(card: &Card, system: System) -> edhpl::GameChanger {
    match (system.frozen_game_changers(), card.game_changer_category) {
        (Some(list), _) => list.contains(&front_face(&card.name)).into(),
        (None, Some(c)) if card.game_changer => c.into(),
        (None, _) => card.game_changer.into(),
    }
}

/// A Spellbook combo in the shape EDHPowerLevel's bracket rules take.
pub fn edhpl_combo(c: &spellbook::Combo) -> edhpl::Combo {
    edhpl::Combo {
        id: c.id.clone(),
        mv: c.mana_value_needed,
        cards: c
            .cards
            .iter()
            .map(|cc| edhpl::ComboCard { name: cc.name.clone(), zone: cc.zones.chars().map(String::from).collect() })
            .collect(),
        produces: c.produces.iter().map(|&id| edhpl::Feature { id }).collect(),
        requires: c
            .requires
            .iter()
            .map(|r| edhpl::Requirement { template: edhpl::Template { id: r.template }, quantity: r.quantity })
            .collect(),
        notable_prerequisites: c.notable_prerequisites.clone(),
    }
}

/// Resolve a deck against the card DB: known entries, plus the names it doesn't know.
pub fn resolve<'a>(deck: &Deck, cards: &'a CardDb) -> (Vec<Entry<'a>>, Vec<String>) {
    let mut unknown = Vec::new();
    let mut entries = Vec::with_capacity(deck.cards.len() + 2);
    for (name, qty, commander) in deck.entries() {
        match cards.get(name) {
            Some(card) => entries.push(Entry { card, qty, commander }),
            None => unknown.push(name.to_string()),
        }
    }
    (entries, unknown)
}

/// The Spellbook combos whose cards are all in the deck, as the site finds them: their generic
/// pieces aren't checked.
pub fn included_combos<'a>(entries: &[Entry], combos: &'a ComboDb) -> Vec<&'a spellbook::Combo> {
    let names: HashSet<String> = entries.iter().map(|e| e.card.name.clone()).collect();
    let commanders: HashSet<String> = entries.iter().filter(|e| e.commander).map(|e| e.card.name.clone()).collect();
    combos.included(&names, &commanders)
}

/// How many of the deck's cards fit each of `combo`'s generic pieces, its own named cards left
/// out: one count per [`spellbook::Combo::requires`], `None` where that can't be checked.
pub fn template_counts(combo: &spellbook::Combo, entries: &[Entry], templates: &Templates) -> Vec<Option<u32>> {
    combo
        .requires
        .iter()
        .map(|r| {
            let fits = templates.cards(r.template)?;
            let others = entries.iter().filter(|e| !combo.card_names().any(|n| n == e.card.name));
            Some(others.filter(|e| fits.contains(&e.card.name)).map(|e| e.qty).sum())
        })
        .collect()
}

/// Whether the deck has enough cards for each of a combo's generic pieces that can be checked.
fn has_pieces(combo: &spellbook::Combo, counts: &[Option<u32>]) -> bool {
    combo.requires.iter().zip(counts).all(|(r, n)| n.is_none_or(|n| n >= r.quantity))
}

fn combo_key<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = names.map(|n| fold(front_face(n))).collect();
    v.sort();
    v
}

/// Whether a commander changes the deck's size: "A deck with this commander has no maximum deck
/// size." Companions that speak of deck size (Yorion) set a condition, not the size, and don't say
/// "this commander".
fn sets_deck_size(commander: &Card) -> bool {
    commander.oracle.iter().any(|t| {
        let t = t.to_lowercase();
        t.contains("this commander") && t.contains("deck size")
    })
}

pub fn analyze(deck: &Deck, ctx: &Context) -> Analysis {
    let (entries, unknown) = resolve(deck, ctx.cards);
    // The site counts a combo once its named cards are in; we also want a card for each of its
    // generic pieces, where that can be checked.
    let site_included = included_combos(&entries, ctx.combos);
    let included: Vec<(&spellbook::Combo, Vec<Option<u32>>)> = site_included
        .iter()
        .map(|&c| (c, template_counts(c, &entries, ctx.templates)))
        .filter(|(c, counts)| has_pieces(c, counts))
        .collect();

    let pl_cards_under = |system| -> Vec<edhpl::DeckCard> {
        entries.iter().map(|e| edhpl_card(e.card, e.qty, e.commander, system)).collect()
    };
    let pl_cards = pl_cards_under(ctx.system);
    let pl_combos: Vec<edhpl::Combo> = included.iter().map(|(c, _)| edhpl_combo(c)).collect();
    let site_combos: Vec<edhpl::Combo> = site_included.iter().map(|c| edhpl_combo(c)).collect();
    let power = edhpl::power_level(&pl_cards, QUIRKS);
    let bracket = edhpl::bracket(&pl_cards, &pl_combos, power.level, ctx.system, QUIRKS);
    let site_power = edhpl::power_level(&pl_cards, Quirks::SITE).level;
    let site = Some(edhpl::bracket(&pl_cards, &site_combos, site_power, ctx.system, Quirks::SITE))
        .filter(|s| s.bracket != bracket.bracket);
    let saved_under = saved_under(deck, ctx.system)
        .map(|then| edhpl::bracket(&pl_cards_under(then), &pl_combos, power.level, then, QUIRKS));
    let structure = roles::structure(&entries);

    let synergy = ctx.commander.map(|page| {
        let mut sum = 0.0;
        let mut n = 0u32;
        let mut listed = 0u32;
        let mut signature = Vec::new();
        for e in entries.iter().filter(|e| !e.commander && !e.card.is_land()) {
            let stat = page.cards.get(front_face(&e.card.name));
            let syn = stat.map(|s| s.synergy).unwrap_or(0.0);
            sum += syn * f64::from(e.qty);
            n += e.qty;
            listed += if stat.is_some() { e.qty } else { 0 };
            if syn >= 0.15 {
                signature.push((front_face(&e.card.name).to_string(), syn));
            }
        }
        signature.sort_by(|a, b| b.1.total_cmp(&a.1));
        Synergy { average: if n > 0 { sum / f64::from(n) } else { 0.0 }, signature, listed, cards: n }
    });

    let mut salty_cards: Vec<(String, f64)> = entries
        .iter()
        .filter_map(|e| {
            let face = front_face(&e.card.name);
            ctx.salt.get(face).or_else(|| ctx.salt.get(&e.card.name)).map(|s| (face.to_string(), *s))
        })
        .collect();
    salty_cards.sort_by(|a, b| b.1.total_cmp(&a.1));

    let votes: HashMap<Vec<String>, &EdhrecCombo> =
        ctx.edhrec_combos.iter().map(|c| (combo_key(c.cards.iter().map(String::as_str)), c)).collect();
    let combos = included
        .iter()
        .map(|(c, counts)| ComboInfo {
            cards: c.cards.iter().map(|cc| front_face(&cc.name).to_string()).collect(),
            needs: c
                .requires
                .iter()
                .zip(counts)
                .map(|(r, &in_deck)| Need { what: ctx.templates.phrase(r.template, r.quantity), in_deck })
                .collect(),
            results: c.produces.iter().take(2).map(|id| ctx.combos.feature_name(*id).to_string()).collect(),
            tag: match c.bracket {
                Some(b) => format!("{}+", Bracket(b)),
                None => bracket_tag_name(&c.bracket_tag).to_string(),
            },
            vote: votes.get(&combo_key(c.card_names())).and_then(|v| v.vote_bracket.clone()),
        })
        .collect();

    Analysis {
        power,
        bracket,
        structure,
        synergy,
        salt: deck.meta.salt,
        salty_cards,
        combos,
        unknown,
        card_count: deck.card_count(),
        sets_deck_size: entries.iter().any(|e| e.commander && sets_deck_size(e.card)),
        matches: Vec::new(),
        lands: ctx.lands,
        saved_under,
        site,
        site_power,
    }
}

/// The Commander Brackets in force when `deck` was saved, if that isn't `system`. A deck from
/// before the brackets counts as saved under the first ones: they are what it was scored under
/// before the next came. Without a save date (a local list), `None`.
pub fn saved_under(deck: &Deck, system: System) -> Option<System> {
    let date = deck.meta.savedate.as_deref()?;
    let then = System::in_force_on(date).unwrap_or(System::ALL[0]);
    (then != system).then_some(then)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edh_data::mana::{Color, ColorSet};

    fn card(name: &str, mv: f64, usd: f64, rank: u32, type_line: &str, oracle: &str) -> Card {
        Card {
            name: name.into(),
            mv,
            usd,
            rank: Some(rank),
            type_line: type_line.into(),
            oracle: vec![oracle.into()],
            colors: Some(ColorSet::of(Color::G)),
            identity: ColorSet::of(Color::G),
            ..Default::default()
        }
    }

    #[test]
    fn a_combo_with_a_generic_piece_needs_a_card_in_the_deck_that_fits_it() {
        use std::collections::BTreeMap;

        use edh_data::combos::{Combo, ComboCard, Requirement, Template};
        let stella = "Stella Lee, Wild Card";
        let cards = CardDb::new(vec![
            card(stella, 3.0, 1.0, 900, "Legendary Creature — Human Rogue", "Copy it."),
            card("Untap One", 1.0, 1.0, 900, "Instant", "Untap target creature."),
            card("Untap Two", 1.0, 1.0, 900, "Sorcery", "Untap target creature."),
            card("Forest", 0.0, 0.1, 1, "Basic Land — Forest", ""),
        ]);
        let needing = |id: &str, template: u32| Combo {
            id: id.into(),
            cards: vec![ComboCard { name: stella.into(), zones: "B".into(), must_be_commander: false }],
            requires: vec![Requirement { template, quantity: 1 }],
            produces: vec![1],
            mana_value_needed: 0.0,
            notable_prerequisites: String::new(),
            bracket_tag: "S".into(),
            bracket: None,
            popularity: None,
        };
        let mut combos = ComboDb::new(
            String::new(),
            BTreeMap::from([(1, "Infinite magecraft triggers".to_string())]),
            vec![needing("5534--28", 28), needing("5534--101", 101)],
        );
        combos.templates = BTreeMap::from([
            (
                28,
                Template {
                    name: "Instant or Sorcery that untaps a Creature".into(),
                    query: Some(r#"(t:instant or t:sorcery) o:"untap target creature""#.into()),
                },
            ),
            (101, Template { name: "Card Preventing Combat Damage Dealt To/By a Creature".into(), query: None }),
        ]);
        let templates = Templates::new(&cards, &combos, &edh_data::tags::NO_TAGS);
        let salt = HashMap::new();
        let ctx = Context {
            cards: &cards,
            combos: &combos,
            templates: &templates,
            commander: None,
            salt: &salt,
            edhrec_combos: &[],
            lands: None,
            system: System::LATEST,
        };
        let shown = |others: &[&str]| -> Vec<String> {
            let mut list: Vec<(String, u32)> = others.iter().map(|n| (n.to_string(), 1)).collect();
            list.push(("Forest".into(), 30));
            let deck =
                Deck { commanders: vec![stella.into()], cards: list.into_iter().collect(), ..Default::default() };
            analyze(&deck, &ctx).combos.iter().map(ComboInfo::pieces).collect()
        };
        let unchecked = format!("{stella} + a card preventing combat damage dealt to/by a creature (not checked)");
        assert_eq!(
            shown(&[]),
            std::slice::from_ref(&unchecked),
            "without an untapper the combo should be left out, and a piece that can't be checked kept"
        );
        assert_eq!(
            shown(&["Untap One", "Untap Two"]),
            [unchecked, format!("{stella} + an instant/sorcery that untaps a creature (2 in deck)")],
            "with untappers the combo should name its generic piece and count the cards that fit it"
        );
    }

    #[test]
    fn synergy_says_how_many_of_the_deck_s_cards_the_page_lists() {
        use edh_data::edhrec::CardStat;
        let cards = CardDb::new(vec![
            card("Omnath, Locus of Mana", 3.0, 1.5, 2000, "Legendary Creature — Elemental", ""),
            card("Llanowar Elves", 1.0, 0.3, 80, "Creature — Elf Druid", "{T}: Add {G}."),
            card("Time Warp", 5.0, 9.0, 600, "Sorcery", ""),
            card("Forest", 0.0, 0.1, 1, "Basic Land — Forest", ""),
        ]);
        let stat = |synergy: f64| CardStat { synergy, ..Default::default() };
        let page = CommanderPage {
            cards: HashMap::from([("Llanowar Elves".to_string(), stat(0.4)), ("Forest".to_string(), stat(0.1))]),
            ..Default::default()
        };
        let (combos, salt) = (ComboDb::empty(), HashMap::new());
        let templates = Templates::new(&cards, &combos, &edh_data::tags::NO_TAGS);
        let ctx = Context {
            cards: &cards,
            combos: &combos,
            templates: &templates,
            commander: Some(&page),
            salt: &salt,
            edhrec_combos: &[],
            lands: None,
            system: System::LATEST,
        };
        let deck = Deck {
            commanders: vec!["Omnath, Locus of Mana".into()],
            cards: [("Llanowar Elves".to_string(), 2), ("Time Warp".to_string(), 1), ("Forest".to_string(), 30)].into(),
            ..Default::default()
        };
        let syn = analyze(&deck, &ctx).synergy.expect("a commander page gives a synergy");
        assert_eq!(
            (syn.listed, syn.cards),
            (2, 3),
            "two Elves of three nonland cards are on the page; the commander and lands aren't counted"
        );
        assert!((syn.average - 0.8 / 3.0).abs() < 1e-9, "unlisted Time Warp still counts as 0, got {}", syn.average);
    }

    /// If this fails after a change to scoring, bump [`SCORER_VERSION`] (so stored scores are
    /// worked out again) and update the numbers here.
    #[test]
    fn only_a_commander_that_changes_the_deck_size_is_said_to() {
        let leads = |oracle: &str| sets_deck_size(&card("X", 3.0, 1.0, 1, "Legendary Creature", oracle));
        assert!(leads("Rulebreaker — A deck with this commander has no maximum deck size."), "Whtz changes it");
        assert!(
            !leads("Companion — Your starting deck contains at least twenty cards more than the minimum deck size."),
            "Yorion's companion condition doesn't make it a deck-size commander"
        );
        assert!(
            !leads("Rulebreaker — A deck with this commander can have any land cards."),
            "other Rulebreakers leave the size alone"
        );
    }

    #[test]
    fn scores_are_pinned_to_the_scorer_version() {
        let mut ramp =
            card("Cultivate", 3.0, 0.4, 120, "Sorcery", "Search your library for up to two basic land cards");
        ramp.roles = edh_data::tags::Role::Ramp.into();
        ramp.tagged = true;
        let mut gc = card("Mana Vault", 1.0, 55.0, 900, "Artifact", "{T}: Add {C}{C}{C}.");
        gc.game_changer = true;
        gc.game_changer_category = Some(edh_brackets::GameChangerCategory::FastMana);
        let cards = CardDb::new(vec![
            card("Omnath, Locus of Mana", 3.0, 1.5, 2000, "Legendary Creature — Elemental", "Green mana doesn't empty"),
            ramp,
            gc,
            card("Llanowar Elves", 1.0, 0.3, 80, "Creature — Elf Druid", "{T}: Add {G}."),
            card("Time Warp", 5.0, 9.0, 600, "Sorcery", "Target player takes an extra turn after this one."),
            card("Forest", 0.0, 0.1, 1, "Basic Land — Forest", ""),
        ]);
        let combos = ComboDb::empty();
        let salt = HashMap::new();
        let templates = Templates::new(&cards, &combos, &edh_data::tags::NO_TAGS);
        let ctx = Context {
            cards: &cards,
            combos: &combos,
            templates: &templates,
            commander: None,
            salt: &salt,
            edhrec_combos: &[],
            lands: None,
            system: System::LATEST,
        };
        let deck = Deck {
            commanders: vec!["Omnath, Locus of Mana".into()],
            cards: [
                ("Cultivate".to_string(), 1),
                ("Mana Vault".to_string(), 1),
                ("Llanowar Elves".to_string(), 1),
                ("Forest".to_string(), 30),
            ]
            .into(),
            ..Default::default()
        };
        let score = |system| Score::of(&analyze(&deck, &Context { system, ..ctx }));
        let (new, old) = (score(System::Dec2026), score(System::Feb2026));
        assert_eq!(SCORER_VERSION, 4, "update the pinned scores below along with the version");
        // Under the Feb 2026 brackets one Game Changer is fine in B3; under Dec 2026 a fast-mana one isn't.
        let pinned = [
            (new, (0.410_382_781_862_745_1, Bracket(4), Bracket(4), 0.066_666_666_666_666_65)),
            (old, (0.410_382_781_862_745_1, Bracket(3), Bracket(3), 0.066_666_666_666_666_65)),
        ];
        for (s, pinned) in pinned {
            assert!(
                (s.power - pinned.0).abs() < 1e-9
                    && s.bracket == pinned.1
                    && s.floor == pinned.2
                    && (s.structure - pinned.3).abs() < 1e-9,
                "scores changed: bump SCORER_VERSION and pin the new score: {s:?}"
            );
        }
    }

    #[test]
    fn a_deck_counts_as_saved_under_the_brackets_then_in_force() {
        let saved = |date: Option<&str>, system| {
            let deck = Deck {
                meta: edh_data::deck::DeckMeta { savedate: date.map(String::from), ..Default::default() },
                ..Default::default()
            };
            saved_under(&deck, system)
        };
        assert_eq!(saved(Some("2026-05-31"), System::Dec2026), Some(System::Feb2026));
        assert_eq!(
            saved(Some("2024-11-14"), System::Dec2026),
            Some(System::Feb2026),
            "older decks: the first brackets"
        );
        assert_eq!(saved(Some("2026-12-20"), System::Dec2026), None, "saved under the brackets it's scored under");
        assert_eq!(saved(Some("2026-12-20"), System::Feb2026), Some(System::Dec2026), "and the other way round");
        assert_eq!(saved(None, System::Dec2026), None, "a local list has no date to go by");
    }

    #[test]
    fn a_moved_bracket_shows_an_arrow_and_an_unmoved_one_none() {
        let score =
            |then: Option<u8>| Score { bracket: Bracket(4), saved_under: then.map(Bracket), ..Default::default() };
        assert_eq!(score(Some(3)).bracket_label(), "B4↑");
        assert_eq!(score(Some(5)).bracket_label(), "B4↓");
        assert_eq!(score(None).bracket_label(), "B4");
    }

    #[test]
    fn the_site_note_says_what_edhpowerlevel_reads_differently() {
        let anzrag = edhpl::ComboHit { id: "1".into(), cards: vec!["Anzrag, the Quake-Mole".into()], mana: 3.0 };
        let site = BracketReport {
            land_denial: vec!["Thorn of Amethyst".into()],
            from_level: NO_BRACKET,
            ..Default::default()
        };
        let ours = BracketReport { combos: vec![anzrag], from_level: Bracket(5), ..Default::default() };
        assert_eq!(
            site_differences((&site, 10.0), (&ours, 9.8)),
            [
                "takes Thorn of Amethyst for mass land denial",
                "doesn't count Anzrag, the Quake-Mole and a generic piece as a 2-card combo",
                "puts power 10 in no bracket",
            ]
        );
        let from = |b| BracketReport { from_level: Bracket(b), ..Default::default() };
        assert_eq!(
            site_differences((&from(3), 6.84), (&from(2), 6.68)),
            ["scores power 6.84, not 6.68, its price and popularity curves jumping at each step"]
        );
        assert!(
            site_differences((&from(3), 6.71), (&from(2), 6.69)).is_empty(),
            "a power just across a threshold isn't worth a word"
        );
        assert!(
            site_differences((&ours, 9.8), (&ours, 9.8)).is_empty(),
            "nothing to say when both read the deck alike"
        );
    }

    #[test]
    fn epochs_and_synergy_sources_are_stable_and_tell_inputs_apart() {
        use edh_data::edhrec::CardStat;
        let page = |syn: f64| CommanderPage {
            num_decks: 10,
            commander_salt: None,
            cards: HashMap::from([("Sol Ring".to_string(), CardStat { synergy: syn, ..Default::default() })]),
        };
        assert_eq!(synergy_source(None), 0);
        assert_eq!(synergy_source(Some(&page(0.1))), synergy_source(Some(&page(0.1))));
        assert_ne!(synergy_source(Some(&page(0.1))), synergy_source(Some(&page(0.2))));
        assert_ne!(synergy_source(Some(&page(0.1))), 0);
        let (cards, combos) = (CardDb::new(vec![]), ComboDb::empty());
        assert_eq!(score_epoch(&cards, &combos, System::LATEST), score_epoch(&cards, &combos, System::LATEST));
        assert_ne!(
            score_epoch(&cards, &combos, System::Dec2026),
            score_epoch(&cards, &combos, System::Feb2026),
            "a score kept under one bracket system isn't reused under another"
        );
    }
}
