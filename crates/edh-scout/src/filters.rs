//! Deck filters on how many cards of a kind a deck runs: `-T WHAT=RANGE`.
//!
//! One syntax, two kinds of count:
//! * EDHREC's own per-deck type counts (`planeswalkers=10+`, `creatures=..5`) come with the deck
//!   table, so they cost nothing and apply before any deck is fetched ([`TypeFilter`]);
//! * everything else is counted in the decklist once it's fetched ([`CardFilter`]): a type-line
//!   word (`equipment=10+` is short for `t:equipment`), a structural role (`ramp=15+`, counted the
//!   way the Structure section counts it) or a Scryfall-style search (`'o:"create a treasure"=6+'`,
//!   see [`edh_query`]).
//!
//! Like EDHREC's counts, card counts cover the 99: commanders don't count, quantities do. A card
//! filter without a range (`-T equipment`) only counts, it doesn't filter.
//!
//! EDHREC's counts are counted in the decklist too, its way (each card under its front face's main
//! type), so that every `-T` shows the same way: a count column, the cards in the details, marks in
//! the decklist. That count never rejects a deck: EDHREC's already picked it.
//!
//! Before a deck is fetched, a card filter can still use the deck table ([`Prior`]): its cards can
//! only sit in some of EDHREC's type columns, which bounds the count and says which decks are
//! likeliest to match.

use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;

use anyhow::{Result, anyhow, bail};
use edh_data::cards::{Card, CardDb};
use edh_data::deck::Deck;
use edh_data::edhrec::{ListedCommander, TableRow, Theme};
use edh_data::flags::EnumSet;
use edh_data::tags::Tags;
use edh_data::text::{slugify, strip_reminder};
use edh_data::types::CardType;
use edh_query::Query;
use serde::{Deserialize, Serialize};

use crate::package::{Candidate, Package};
use crate::roles::{Role, roles};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeField {
    Creatures,
    Instants,
    Sorceries,
    /// Instants + sorceries.
    Spells,
    Artifacts,
    Enchantments,
    Planeswalkers,
    Battles,
    Lands,
}

impl TypeField {
    pub fn count(self, r: &TableRow) -> u32 {
        match self {
            TypeField::Creatures => r.creature,
            TypeField::Instants => r.instant,
            TypeField::Sorceries => r.sorcery,
            TypeField::Spells => r.instant + r.sorcery,
            TypeField::Artifacts => r.artifact,
            TypeField::Enchantments => r.enchantment,
            TypeField::Planeswalkers => r.planeswalker,
            TypeField::Battles => r.battle,
            TypeField::Lands => r.land,
        }
    }

    /// The search that counts the same type from a decklist's type lines.
    pub fn type_query(self) -> &'static str {
        match self {
            TypeField::Creatures => "t:creature",
            TypeField::Instants => "t:instant",
            TypeField::Sorceries => "t:sorcery",
            TypeField::Spells => "(t:instant or t:sorcery)",
            TypeField::Artifacts => "t:artifact",
            TypeField::Enchantments => "t:enchantment",
            TypeField::Planeswalkers => "t:planeswalker",
            TypeField::Battles => "t:battle",
            TypeField::Lands => "t:land",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TypeField::Creatures => "creatures",
            TypeField::Instants => "instants",
            TypeField::Sorceries => "sorceries",
            TypeField::Spells => "spells",
            TypeField::Artifacts => "artifacts",
            TypeField::Enchantments => "enchantments",
            TypeField::Planeswalkers => "planeswalkers",
            TypeField::Battles => "battles",
            TypeField::Lands => "lands",
        }
    }

    /// [`name`](Self::name), short enough for a column header.
    pub fn short_name(self) -> &'static str {
        match self {
            TypeField::Creatures => "creats",
            TypeField::Enchantments => "enchants",
            TypeField::Planeswalkers => "walkers",
            other => other.name(),
        }
    }

    /// Does EDHREC count `card` here? It files each card under its front face's main type
    /// ([`Card::primary_type`]): an artifact creature is a creature, not an artifact.
    pub fn holds(self, card: &Card) -> bool {
        let Some(t) = card.primary_type() else { return false };
        match self {
            TypeField::Creatures => t == CardType::Creature,
            TypeField::Instants => t == CardType::Instant,
            TypeField::Sorceries => t == CardType::Sorcery,
            TypeField::Spells => t == CardType::Instant || t == CardType::Sorcery,
            TypeField::Artifacts => t == CardType::Artifact,
            TypeField::Enchantments => t == CardType::Enchantment,
            TypeField::Planeswalkers => t == CardType::Planeswalker,
            TypeField::Battles => t == CardType::Battle,
            TypeField::Lands => t == CardType::Land,
        }
    }
}

impl FromStr for TypeField {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.trim().to_lowercase().as_str() {
            "creature" | "creatures" => TypeField::Creatures,
            "instant" | "instants" => TypeField::Instants,
            "sorcery" | "sorceries" => TypeField::Sorceries,
            "spell" | "spells" => TypeField::Spells,
            "artifact" | "artifacts" => TypeField::Artifacts,
            "enchantment" | "enchantments" => TypeField::Enchantments,
            "planeswalker" | "planeswalkers" | "walkers" => TypeField::Planeswalkers,
            "battle" | "battles" => TypeField::Battles,
            "land" | "lands" => TypeField::Lands,
            other => bail!(
                "unknown card type '{other}' (use creatures, instants, sorceries, spells, artifacts, \
                 enchantments, planeswalkers, battles or lands)"
            ),
        })
    }
}

/// `10+`, `..5`, `25-40` or `36`.
fn parse_range(range: &str, whole: &str) -> Result<(Option<u32>, Option<u32>)> {
    let num = |x: &str| {
        x.trim().parse::<u32>().map_err(|_| {
            anyhow!("'{}' in '{whole}' isn't a count (ranges look like 10+, ..5, 25-40 or 36)", range.trim())
        })
    };
    let range = range.trim();
    Ok(if let Some(lo) = range.strip_suffix('+') {
        (Some(num(lo)?), None)
    } else if let Some(hi) = range.strip_prefix("..") {
        (None, Some(num(hi)?))
    } else if let Some((lo, hi)) = range.split_once('-') {
        let (lo, hi) = (num(lo)?, num(hi)?);
        (Some(lo.min(hi)), Some(lo.max(hi)))
    } else {
        let n = num(range)?;
        (Some(n), Some(n))
    })
}

/// A range as `-T` takes it: `10+`, `..5`, `25-40`, `36`; `None` for no range.
fn range_arg(min: Option<u32>, max: Option<u32>) -> Option<String> {
    match (min, max) {
        (Some(lo), None) => Some(format!("{lo}+")),
        (None, Some(hi)) => Some(format!("..{hi}")),
        (Some(lo), Some(hi)) if lo == hi => Some(lo.to_string()),
        (Some(lo), Some(hi)) => Some(format!("{lo}-{hi}")),
        (None, None) => None,
    }
}

fn in_range(n: u32, min: Option<u32>, max: Option<u32>) -> bool {
    min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m)
}

/// `15+`, `≤2`, `3–5`, `36`; `None` for no range.
fn range_text(min: Option<u32>, max: Option<u32>) -> Option<String> {
    match (min, max) {
        (Some(lo), None) => Some(format!("{lo}+")),
        (None, Some(hi)) => Some(format!("≤{hi}")),
        (Some(lo), Some(hi)) if lo == hi => Some(lo.to_string()),
        (Some(lo), Some(hi)) => Some(format!("{lo}–{hi}")),
        (None, None) => None,
    }
}

fn fmt_range(f: &mut fmt::Formatter<'_>, min: Option<u32>, max: Option<u32>, name: &str) -> fmt::Result {
    match (min, max) {
        (Some(lo), None) => write!(f, "{lo}+ {name}"),
        (None, Some(hi)) => write!(f, "≤{hi} {name}"),
        (Some(lo), Some(hi)) if lo == hi => write!(f, "{lo} {name}"),
        (Some(lo), Some(hi)) => write!(f, "{lo}–{hi} {name}"),
        (None, None) => write!(f, "any {name}"),
    }
}

/// A count EDHREC's deck table has: `planeswalkers=10+`, `creatures=..5`, `spells=25-40`, `lands=36`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeFilter {
    pub field: TypeField,
    pub min: Option<u32>,
    pub max: Option<u32>,
}

impl TypeFilter {
    pub fn matches(&self, r: &TableRow) -> bool {
        in_range(self.field.count(r), self.min, self.max)
    }

    /// The range as `-T` takes it: `10+`, `..5`, `25-40`, `36`.
    pub fn range_arg(&self) -> String {
        range_arg(self.min, self.max).unwrap_or_else(|| "0+".to_string())
    }

    /// The one count it lets through, if its range has only one (`lands=36`).
    pub fn exact(&self) -> Option<u32> {
        let lo = self.min.unwrap_or(0);
        (self.max == Some(lo)).then_some(lo)
    }
}

impl FromStr for TypeFilter {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        let (field, range) =
            s.split_once('=').ok_or_else(|| anyhow!("expected TYPE=RANGE like planeswalkers=10+, got '{s}'"))?;
        let field: TypeField = field.parse()?;
        let (min, max) = parse_range(range, s)?;
        Ok(TypeFilter { field, min, max })
    }
}

impl fmt::Display for TypeFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_range(f, self.min, self.max, self.field.name())
    }
}

/// What a [`CardFilter`] counts.
#[derive(Clone, Debug)]
pub enum Counted {
    Query(Query),
    Role(Role),
    /// One of EDHREC's counts, the way EDHREC counts it. The [`TypeFilter`] already picked the
    /// deck from the deck table; this only shows the count, so the filter itself has no range.
    Table(TypeFilter),
}

/// A count taken from the decklist: `equipment=10+`, `ramp=15+`, `'o:"create a treasure"=6+'`.
#[derive(Clone, Debug)]
pub struct CardFilter {
    /// What was typed left of the `=`.
    pub label: String,
    pub counted: Counted,
    /// For a type-line word, other spellings to try if it matches no card (`sagas` -> `saga`).
    alternatives: Vec<Query>,
    pub min: Option<u32>,
    pub max: Option<u32>,
    /// Asked to stay out of the way (`=1q`, `=1quiet`): no column, no line in the details. It
    /// still filters, marks its cards in the decklist, and the header names it when there's room.
    pub quiet: bool,
}

fn role_named(word: &str) -> Option<Role> {
    Some(match word.to_lowercase().as_str() {
        "ramp" => Role::Ramp,
        "draw" | "card-draw" | "carddraw" => Role::Draw,
        "removal" | "interaction" => Role::Removal,
        "wipe" | "wipes" | "boardwipe" | "boardwipes" | "board-wipe" | "board-wipes" => Role::Wipe,
        _ => return None,
    })
}

/// A plain word (no search syntax): `equipment`, `half-elf`.
fn is_word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_alphabetic() || c == '-' || c == '\'')
}

/// Singular forms to try for a type-line word that matches nothing as typed.
fn singulars(word: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(stem) = word.strip_suffix("ies") {
        out.push(format!("{stem}y"));
    }
    if let Some(stem) = word.strip_suffix("ves") {
        out.push(format!("{stem}f"));
    }
    if let Some(stem) = word.strip_suffix("es") {
        out.push(stem.to_string());
    }
    if let Some(stem) = word.strip_suffix('s') {
        out.push(stem.to_string());
    }
    out.retain(|s| !s.is_empty());
    out
}

impl CardFilter {
    pub fn passes(&self, n: u32) -> bool {
        in_range(n, self.min, self.max)
    }

    pub fn needs_tags(&self) -> bool {
        matches!(&self.counted, Counted::Query(q) if q.needs_tags())
    }

    /// Does it ask for a minimum (and so pick themes and commanders when searching)?
    pub fn wants_many(&self) -> bool {
        self.min.is_some_and(|m| m > 0)
    }

    /// Does it filter at all, or only count?
    pub fn has_range(&self) -> bool {
        self.min.is_some() || self.max.is_some()
    }

    /// The one count it lets through, if its range has only one (`=0`, `=4`, `=..0`); for one of
    /// EDHREC's counts, the one its range lets through.
    pub fn exact(&self) -> Option<u32> {
        if let Counted::Table(t) = &self.counted {
            return t.exact();
        }
        let lo = self.min.unwrap_or(0);
        (self.max == Some(lo)).then_some(lo)
    }

    /// Count `t`'s type in the decklist, without filtering (see [`Counted::Table`]).
    pub fn table_count(t: TypeFilter) -> Self {
        CardFilter {
            label: t.field.name().to_string(),
            counted: Counted::Table(t),
            alternatives: vec![],
            min: None,
            max: None,
            quiet: false,
        }
    }

    /// Check every card in the database once. An `otag:` needs Scryfall Tagger's tag tree; a
    /// filter that matches no card at all is an error (usually a typo).
    pub fn compile(mut self, cards: &CardDb, tags: &Tags) -> Result<CompiledFilter> {
        let scan = |q: &Query| cards.cards.iter().map(|c| q.matches(c)).collect::<Vec<bool>>();
        let matching = match &mut self.counted {
            Counted::Role(role) => cards.cards.iter().map(|c| roles(c).contains(role)).collect(),
            Counted::Table(t) => cards.cards.iter().map(|c| t.field.holds(c)).collect(),
            Counted::Query(q) => {
                q.resolve(cards, tags)?;
                let mut matching = scan(q);
                if !matching.contains(&true) {
                    for alt in std::mem::take(&mut self.alternatives) {
                        let m = scan(&alt);
                        if m.contains(&true) {
                            *q = alt;
                            matching = m;
                            break;
                        }
                    }
                }
                if !matching.contains(&true) {
                    let hint = if let Some(phrase) = q.unquoted_phrase() {
                        let range = range_arg(self.min, self.max).map(|r| format!("={r}")).unwrap_or_default();
                        format!(
                            " (without quotes around the phrase, each word after the first searches card \
                             names, as on Scryfall; to search for the phrase, quote the whole argument for the \
                             shell: -T '{phrase}{range}')"
                        )
                    } else if is_word(&self.label) {
                        format!(
                            " (as a type: no card has '{0}' on its type line; for card names use name:{0})",
                            self.label
                        )
                    } else {
                        " (check the spelling; the count goes after the last '=')".to_string()
                    };
                    bail!("'{}' matches no card in the card database{hint}", self.label);
                }
                matching
            }
        };
        let hits: Vec<usize> = matching.iter().enumerate().filter(|(_, m)| **m).map(|(i, _)| i).collect();
        let names_only = matches!(&self.counted, Counted::Query(q) if q.names_only());
        let name_list = (names_only && (2..=PACKAGE_MAX).contains(&hits.len())).then_some(hits);
        Ok(CompiledFilter { filter: self, matching, name_list })
    }

    /// Words an EDHREC theme built around this might be named after.
    fn words(&self) -> Vec<String> {
        match &self.counted {
            Counted::Role(Role::Ramp) => vec!["ramp".into()],
            Counted::Role(Role::Draw) => vec!["card-draw".into()],
            Counted::Role(Role::Removal) => vec!["removal".into()],
            Counted::Role(Role::Wipe) => vec!["board-wipes".into(), "wipes".into()],
            Counted::Query(q) => q.words(),
            Counted::Table(_) => vec![],
        }
    }
}

impl fmt::Display for CardFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_range(f, self.min, self.max, &self.label)
    }
}

/// Search keys that compare (`mv=3`, `c=rg`): an `=` after one is part of the search, not a range.
const COMPARING_KEYS: [&str; 32] = [
    "mv",
    "cmc",
    "manavalue",
    "usd",
    "eur",
    "tix",
    "edhrec",
    "edhrecrank",
    "c",
    "color",
    "colour",
    "id",
    "identity",
    "ci",
    "m",
    "mana",
    "devotion",
    "produces",
    "pow",
    "power",
    "tou",
    "toughness",
    "pt",
    "powtou",
    "loy",
    "loyalty",
    "def",
    "defense",
    "r",
    "rarity",
    "year",
    "date",
];

/// One `-T` argument.
#[derive(Clone, Debug)]
pub enum Filter {
    /// One of EDHREC's counts, and whether it was asked to be quiet.
    Table(TypeFilter, bool),
    Cards(CardFilter),
}

impl FromStr for Filter {
    type Err = anyhow::Error;
    /// `WHAT=RANGE`, or just `WHAT` to count without filtering; `q` or `quiet` after the range
    /// keeps it out of the columns and details (`=1q`). The range is whatever follows the
    /// last `=` (a range never contains one, a search may), unless that `=` belongs to the search
    /// (`mv<=2`, `mv=3`, `c=rg`). `WHAT` is one of EDHREC's nine counts, a role (`ramp`, `draw`,
    /// `removal`, `wipes`), a type-line word, or a Scryfall-style search.
    fn from_str(s: &str) -> Result<Self> {
        let split = s.rsplit_once('=').filter(|(what, _)| {
            let what = what.trim_end();
            // The term the `=` follows: `c` in `c>=wu c=3`, `mv` in `(t:creature or -mv=3`.
            let last = what.rsplit(char::is_whitespace).next().unwrap_or("").trim_start_matches(['(', '-']);
            !what.ends_with(['<', '>', '!']) && !COMPARING_KEYS.contains(&last.to_lowercase().as_str())
        });
        let (what, range) = match split {
            Some((what, range)) => (what.trim(), Some(range.trim())),
            None => (s.trim(), None),
        };
        if what.is_empty() {
            bail!("nothing to count in '{s}' (expected WHAT=RANGE like equipment=10+)");
        }
        let quiet = range.and_then(|r| r.strip_suffix("quiet").or_else(|| r.strip_suffix('q')));
        if quiet.is_some_and(|r| r.trim().is_empty()) {
            bail!("'{s}': quiet needs a range before it, like {what}=1q");
        }
        let (range, quiet) = match quiet {
            Some(r) => (Some(r), true),
            None => (range, false),
        };
        let (min, max) = match range {
            Some(r) => match parse_range(r, s) {
                Ok(range) => range,
                // Not a range after all: maybe an `=` inside a search (`o:"x=y"`).
                Err(e) => return Self::cards(s.trim(), None, None).map_err(|q| q.context(e)),
            },
            None => (None, None),
        };
        if let Ok(field) = what.parse::<TypeField>() {
            if range.is_none() {
                bail!("EDHREC's {} count needs a range, like {}=10+", field.name(), field.name());
            }
            return Ok(Filter::Table(TypeFilter { field, min, max }, quiet));
        }
        let mut filter = Self::cards(what, min, max)?;
        if let Filter::Cards(c) = &mut filter {
            c.quiet = quiet;
        }
        Ok(filter)
    }
}

impl Filter {
    fn cards(what: &str, min: Option<u32>, max: Option<u32>) -> Result<Self> {
        let (counted, alternatives) = if let Some(role) = role_named(what) {
            (Counted::Role(role), vec![])
        } else if is_word(what) {
            let typed = |w: &str| Query::parse(&format!("t:{w}"));
            (Counted::Query(typed(what)?), singulars(what).iter().map(|w| typed(w)).collect::<Result<_>>()?)
        } else {
            (Counted::Query(what.parse()?), vec![])
        };
        Ok(Filter::Cards(CardFilter { label: what.to_string(), counted, alternatives, min, max, quiet: false }))
    }
}

/// Split parsed `-T` arguments into table counts and decklist counts. Every argument is counted in
/// the decklist, in the order given (for the columns and details), EDHREC's counts included: they
/// count there without filtering, since the deck table filters on them.
pub fn split(filters: Vec<Filter>) -> (Vec<TypeFilter>, Vec<CardFilter>) {
    let mut table = Vec::new();
    let mut cards = Vec::new();
    for f in filters {
        match f {
            Filter::Table(t, quiet) => {
                table.push(t);
                cards.push(CardFilter { quiet, ..CardFilter::table_count(t) });
            }
            Filter::Cards(c) => cards.push(c),
        }
    }
    (table, cards)
}

/// What to tell the user about `-T` arguments that only count though they look like filters:
/// in `c=w` or `mv<=2` the `=` is part of the search, so there's no range, and like `-T equipment`
/// it adds a column and lets every deck through. `None` when there are none.
pub fn count_only_notice<'f>(filters: impl IntoIterator<Item = &'f CardFilter>) -> Option<String> {
    let quiet: Vec<&str> =
        filters.into_iter().filter(|f| !f.has_range() && f.label.contains('=')).map(|f| f.label.as_str()).collect();
    let first = quiet.first()?;
    let named = quiet.iter().map(|l| format!("-T {l}")).collect::<Vec<_>>().join(", ");
    let (counts, it) = if quiet.len() == 1 { ("only counts", "it doesn't") } else { ("only count", "they don't") };
    let example = if first.contains('\'') { format!("{first}=1+") } else { format!("'{first}=1+'") };
    Some(format!(
        "{named} {counts}, {it} filter: the = is part of the search. To require some, give a range: -T {example}"
    ))
}

/// How many cards of one filter a deck has, and which.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Matched {
    pub label: String,
    pub count: u32,
    /// (name as the decklist has it, quantity), in decklist order.
    pub cards: Vec<(String, u32)>,
    /// The filter's range (`15+`, `≤2`), if it has one.
    pub wanted: Option<String>,
    /// Is the count within that range? (Always, without one.)
    pub passes: bool,
    /// Does a deck that passes the filter learn nothing from its line? See
    /// [`CompiledFilter::quiet`].
    #[serde(default)]
    pub quiet: bool,
    /// For a filter that's only a list of card names (see [`CompiledFilter::count`]): how many it
    /// names, and those the deck lacks (in the card database's order).
    #[serde(default)]
    pub of: Option<u32>,
    #[serde(default)]
    pub lacks: Vec<String>,
}

impl Matched {
    /// Worth showing for this deck: anything but a quiet filter it passes.
    pub fn tells(&self) -> bool {
        !(self.quiet && self.passes)
    }
}

/// A [`CardFilter`] checked against every card in the database.
#[derive(Clone, Debug)]
pub struct CompiledFilter {
    pub filter: CardFilter,
    /// Per [`CardDb`] position: does that card count?
    matching: Vec<bool>,
    /// The positions of the cards it names, if it's only a list of 2 to [`PACKAGE_MAX`] card names
    /// (`!"Bribery" or !"Acquire"`): a deck's line then says which it has and which it lacks. Not
    /// the same as [`CompiledFilter::package`], which any filter matching a few cards is.
    name_list: Option<Vec<usize>>,
}

impl CompiledFilter {
    /// The deck's matching cards among the 99. Cards the database doesn't know never count.
    pub fn count(&self, deck: &Deck, cards: &CardDb) -> Matched {
        let f = &self.filter;
        let mut m = Matched {
            label: f.label.clone(),
            wanted: range_text(f.min, f.max),
            quiet: self.quiet(),
            ..Default::default()
        };
        let mut present = HashSet::new();
        for (name, &qty) in &deck.cards {
            if let Some(i) = cards.position(name).filter(|&i| self.matching.get(i) == Some(&true)) {
                m.count += qty;
                m.cards.push((name.clone(), qty));
                present.insert(i);
            }
        }
        if let Some(listed) = &self.name_list {
            // A list of names counts the cards it names a deck has, each once: three Forests
            // aren't three of `Forest, Sol Ring, Arcane Signet`, nor are seven Seven Dwarves, or
            // a card listed under both its names.
            m.count = present.len() as u32;
            m.of = Some(listed.len() as u32);
            m.lacks = listed.iter().filter(|i| !present.contains(*i)).map(|&i| cards.cards[i].name.clone()).collect();
        }
        m.passes = f.passes(m.count);
        m
    }

    /// Would its line tell a deck that passes it nothing? So if asked to be quiet (`=1q`), or with
    /// a single count let through and no cards to name: none (`sagas=0`), or only the one card the
    /// search can match (`name:"urza's saga"=1`). `sagas=2` still says which sagas.
    pub fn quiet(&self) -> bool {
        if self.filter.quiet {
            return true;
        }
        match self.filter.exact() {
            Some(0) => true,
            Some(_) => {
                !matches!(self.filter.counted, Counted::Table(_)) && self.matching.iter().filter(|m| **m).count() == 1
            }
            None => false,
        }
    }

    /// The cards this filter asks for some of, if it matches no more than [`PACKAGE_MAX`]
    /// (`name:aetherspark=1`, `'!"Bribery" or !"Acquire" or …=5+'`): EDHREC's page for each card
    /// lists the commanders that play it (see [`crate::package`]).
    pub fn package(&self, cards: &CardDb) -> Option<Package> {
        let min = self.filter.min.filter(|m| *m > 0)?;
        if matches!(self.filter.counted, Counted::Table(_)) {
            return None;
        }
        let names: Vec<String> = cards
            .cards
            .iter()
            .zip(&self.matching)
            .filter(|(_, m)| **m)
            .map(|(c, _)| c.name.clone())
            .take(PACKAGE_MAX + 1)
            .collect();
        (names.len() <= PACKAGE_MAX).then_some(Package { cards: names, min })
    }

    /// The cards it names, if it asks for some of a list of exact card names (`!"Bribery"=1`,
    /// `'!"Bribery" or !"Acquire"=2+'`): the browser's picks, from which it can be picked again.
    pub fn named_cards(&self, cards: &CardDb) -> Option<Vec<String>> {
        let names_only = matches!(&self.filter.counted, Counted::Query(q) if q.names_only());
        if !names_only || self.filter.min.is_none_or(|m| m == 0) {
            return None;
        }
        self.package(cards).map(|p| p.cards)
    }

    /// What the deck table can say about this filter before fetching; `None` without a minimum.
    pub fn prior(&self, cards: &CardDb) -> Option<Prior> {
        let min = self.filter.min.filter(|m| *m > 0)?;
        let mut possible = [false; 8];
        let (mut hits, mut all) = ([0.0f64; 8], [0.0f64; 8]);
        for (card, &matches) in cards.cards.iter().zip(&self.matching) {
            let col = edhrec_column(card);
            // Zipf: a card's share of deck slots falls off roughly as 1/rank.
            let weight = card.rank.map_or(0.0, |r| 1.0 / f64::from(r.max(1)));
            if let Some(c) = col {
                all[c] += weight;
            }
            if !matches {
                continue;
            }
            let on_faces = card.face_types().fold(EnumSet::empty(), |all, t| all | t.types);
            let types: Vec<usize> = (0..8).filter(|&c| on_faces.contains(COLUMNS[c])).collect();
            if types.is_empty() {
                possible = [true; 8]; // no main type we know of: it could be counted anywhere
            }
            types.into_iter().for_each(|c| possible[c] = true);
            if let Some(c) = col {
                hits[c] += weight;
            }
        }
        let rate = std::array::from_fn(|c| if all[c] > 0.0 { hits[c] / all[c] } else { 0.0 });
        Some(Prior { min, possible, rate })
    }
}

/// EDHREC's per-deck type columns, in [`columns`] order.
const COLUMNS: [CardType; 8] = [
    CardType::Creature,
    CardType::Instant,
    CardType::Sorcery,
    CardType::Artifact,
    CardType::Enchantment,
    CardType::Battle,
    CardType::Planeswalker,
    CardType::Land,
];

fn columns(r: &TableRow) -> [u32; 8] {
    [r.creature, r.instant, r.sorcery, r.artifact, r.enchantment, r.battle, r.planeswalker, r.land]
}

/// The column EDHREC counts a card in: its front face's main type, land before creature before
/// the rest ("Artifact Creature" is a creature, "Artifact Land" a land), as its deck pages file them.
fn edhrec_column(card: &Card) -> Option<usize> {
    let t = card.primary_type()?;
    COLUMNS.iter().position(|c| *c == t)
}

/// A `-T` for decks playing `min`+ of these cards, by their exact names: what picking cards in the
/// browser searches for. Quotes in a name are left out: exact names ignore punctuation.
pub fn names_filter(cards: &[String], min: u32) -> String {
    let names: Vec<String> = cards.iter().map(|c| format!("!\"{}\"", c.replace('"', ""))).collect();
    format!("{}={min}+", names.join(" or "))
}

/// The most cards a filter can match and still be searched as a package: a card page each.
pub const PACKAGE_MAX: usize = 20;

/// What the deck table says about a card filter's minimum before a deck is fetched.
#[derive(Clone, Debug)]
pub struct Prior {
    min: u32,
    /// Columns a matching card could be counted in: any main type on any of its faces.
    possible: [bool; 8],
    /// Per column: the share of the cards decks play there that match, by EDHREC popularity.
    rate: [f64; 8],
}

impl Prior {
    /// Could the deck reach the minimum at all? False only when the columns its matching cards
    /// could sit in hold fewer cards than that, so skipping it never loses a match.
    pub fn possible(&self, r: &TableRow) -> bool {
        let cols = columns(r);
        (0..8).filter(|&c| self.possible[c]).map(|c| cols[c]).sum::<u32>() >= self.min
    }

    /// Expected matching cards as a share of the minimum: higher means likelier to pass.
    pub fn score(&self, r: &TableRow) -> f64 {
        let cols = columns(r);
        (0..8).map(|c| self.rate[c] * f64::from(cols[c])).sum::<f64>() / f64::from(self.min)
    }
}

/// What the card filters that ask for many look for in type lines and rules text ("equipment",
/// "create a treasure"): what a commander built for them is likely to mention.
pub fn mention_texts(filters: &[CompiledFilter]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in filters.iter().filter(|f| f.filter.wants_many()) {
        if let Counted::Query(q) = &f.filter.counted {
            out.extend(q.texts().into_iter().filter(|t| !out.contains(t)).collect::<Vec<_>>());
        }
    }
    out
}

/// Single commanders whose own rules text mentions one of `texts` (Wyleth's "Aura or Equipment
/// spell" for "equipment"), most popular first, up to `limit`. Free: read from the card database.
pub fn mentioning_commanders(texts: &[String], cards: &CardDb, limit: usize) -> Vec<ListedCommander> {
    if texts.is_empty() {
        return vec![];
    }
    // At the start of a word, so "aura" doesn't find "Laura" (plurals still match), and not about
    // itself or in the negative ("exile this Saga", "the token isn't legendary").
    let mentions = |text: &str, t: &str| {
        text.match_indices(t).any(|(i, _)| {
            let before = &text[..i];
            before.chars().next_back().is_none_or(|c| !c.is_alphanumeric())
                && !["this ", "isn't ", "not "].iter().any(|p| before.ends_with(p))
        })
    };
    cards
        .commanders()
        .into_iter()
        .filter(|c| c.rank.is_some())
        .filter(|c| {
            let text = strip_reminder(&c.oracle_joined().to_lowercase());
            texts.iter().any(|t| mentions(&text, t))
        })
        .take(limit)
        .map(|c| ListedCommander { name: c.name.clone(), slug: slugify(&c.name), ..Default::default() })
        .collect()
}

/// The commanders to search, at most `limit`. `playing` are those EDHREC's card pages list for
/// the packages the filters ask for ([`CompiledFilter::package`]), likeliest to pass first (see
/// [`crate::package`]). `suggested` are the theme and rules-text candidates, in their own order.
/// Commanders on both lists come first; then the rest of each, taken in turn, so neither crowds
/// the other out: the card pages leave out smaller commanders that play the cards, and the themes
/// cover what the other filters ask for.
pub fn merge_candidates(playing: &[Candidate], suggested: &[ListedCommander], limit: usize) -> Vec<Candidate> {
    let suggested_slugs: HashSet<&str> = suggested.iter().map(|c| c.slug.as_str()).collect();
    let playing_slugs: HashSet<&str> = playing.iter().map(|c| c.commander.slug.as_str()).collect();
    let (both, only_playing): (Vec<Candidate>, Vec<Candidate>) =
        playing.iter().cloned().partition(|c| suggested_slugs.contains(c.commander.slug.as_str()));
    let mut out = both;
    let mut a = only_playing.into_iter();
    let mut b = suggested
        .iter()
        .filter(|c| !playing_slugs.contains(c.slug.as_str()))
        .map(|c| Candidate { commander: c.clone(), prior: None });
    while out.len() < limit {
        match (a.next(), b.next()) {
            (None, None) => break,
            (x, y) => out.extend(x.into_iter().chain(y)),
        }
    }
    out.truncate(limit);
    out
}

/// The filters, as the title says them (EDHREC's counts once, with their range).
pub fn describe(table: &[TypeFilter], cards: &[CompiledFilter]) -> String {
    join_parts(title_parts(table, cards).iter().map(|p| p.full.as_str()))
}

fn join_parts<'s>(parts: impl Iterator<Item = &'s str>) -> String {
    parts.collect::<Vec<_>>().join(", ")
}

/// The title for `lead` (the commanders) narrowed by these filters.
pub fn title(lead: &str, table: &[TypeFilter], cards: &[CompiledFilter]) -> String {
    heading(lead, " · ", table, cards).full()
}

/// What the browser's header says the decks are, in pieces it can shorten one at a time: `lead`
/// (`Alpha One`, `decks with`), then after `joiner` each filter (see [`TitlePart`]).
pub fn heading(lead: &str, joiner: &str, table: &[TypeFilter], cards: &[CompiledFilter]) -> Heading {
    Heading { lead: lead.to_string(), joiner: joiner.to_string(), parts: title_parts(table, cards) }
}

/// The browser header's title: see [`heading`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heading {
    pub lead: String,
    pub joiner: String,
    pub parts: Vec<TitlePart>,
}

impl Heading {
    /// Just this, without filters (a local list, the favorites).
    pub fn plain(lead: impl Into<String>) -> Self {
        Self { lead: lead.into(), ..Default::default() }
    }

    /// Every filter in full.
    pub fn full(&self) -> String {
        if self.parts.is_empty() {
            return self.lead.clone();
        }
        format!("{}{}{}", self.lead, self.joiner, join_parts(self.parts.iter().map(|p| p.full.as_str())))
    }
}

/// One filter as the header names it: in full (`6+ !"Bribery" or !"Acquire"`), or, short of room,
/// by its count column's header (`6+ Q1`), in the column's colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitlePart {
    pub full: String,
    /// The range and the count column's header, if it has a column and that's shorter.
    pub short: Option<String>,
    /// Its card filter's index, which picks the column's colour, if it has a column.
    pub column: Option<usize>,
    /// Lets only one count through, or asked to be quiet: every deck shown passes it the same
    /// way, so the header can leave it out.
    pub exact: bool,
}

/// `15+ name`, `≤2 name`, `3–5 name`, `36 name`, `any name`.
fn ranged(min: Option<u32>, max: Option<u32>, name: &str) -> String {
    range_text(min, max).map_or_else(|| format!("any {name}"), |r| format!("{r} {name}"))
}

/// The card names in a list of them (`!"Sol Ring" or !"Arcane Signet"`), if that's all it is.
fn listed_names(label: &str) -> Option<Vec<&str>> {
    label.split(" or ").map(|n| n.strip_prefix("!\"")?.strip_suffix('"')).collect()
}

/// A list of card names with a range, in words: `Sol Ring`, `both Sol Ring and Arcane Signet`,
/// `all of A; B; C`, `at least 2 of A; B; C`; `None` for another filter or range.
fn names_phrase(label: &str, min: Option<u32>, max: Option<u32>) -> Option<String> {
    let names = listed_names(label)?;
    let n = names.len() as u32;
    let min = min.filter(|m| *m > 0)?;
    if max.is_some_and(|m| m != min && m < n) {
        return None;
    }
    // Names can hold commas (Chimil, the Inner Sun): semicolons keep them apart.
    let list = names.join("; ");
    Some(match (min, n) {
        (_, 1) => names[0].to_string(),
        (2, 2) => format!("both {} and {}", names[0], names[1]),
        (m, n) if m >= n => format!("all of {list}"),
        (m, _) if max == Some(m) => format!("exactly {m} of {list}"),
        (m, _) => format!("at least {m} of {list}"),
    })
}

/// The filters as the title says them, EDHREC's counts first. A filter has a column, and so a short
/// form, unless it's exact or quiet (see [`count_columns`]).
fn title_parts(table: &[TypeFilter], cards: &[CompiledFilter]) -> Vec<TitlePart> {
    let part = |full: String, min, max, at: Option<usize>, exact: bool| {
        let column = at.filter(|_| !exact);
        let short = column
            .map(|i| ranged(min, max, &short_label(&cards[i].filter.label, i)))
            .filter(|short| short.chars().count() < full.chars().count());
        TitlePart { full, short, column, exact }
    };
    let tables = table.iter().map(|t| {
        // Counted in the decklist too, where its quietness is kept.
        let at = cards.iter().position(|c| matches!(&c.filter.counted, Counted::Table(x) if x == t));
        let exact = t.exact().is_some() || at.is_some_and(|i| cards[i].filter.quiet);
        part(t.to_string(), t.min, t.max, at, exact)
    });
    let decklist =
        cards.iter().enumerate().filter(|(_, c)| !matches!(c.filter.counted, Counted::Table(_))).map(|(i, c)| {
            let f = &c.filter;
            let full = names_phrase(&f.label, f.min, f.max).unwrap_or_else(|| f.to_string());
            part(full, f.min, f.max, Some(i), f.exact().is_some() || f.quiet)
        });
    tables.chain(decklist).collect()
}

/// A count column in the deck tables: the card filter it shows (its index in
/// [`Analysis::matches`](crate::analysis::Analysis)) and its header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountColumn {
    pub filter: usize,
    pub label: String,
}

impl CountColumn {
    /// The cell for a deck's matches: its count, or `–` if the deck wasn't counted.
    pub fn cell(&self, matches: &[Matched]) -> String {
        matches.get(self.filter).map_or("–".to_string(), |m| m.count.to_string())
    }
}

/// The deck tables' count columns: one per `-T`, EDHREC's counts included, except those that let
/// only one count through (`sagas=2`, `lands=36`), since every deck shown has that count, and the
/// quiet ones (`=10+q`).
pub fn count_columns(filters: &[CompiledFilter]) -> Vec<CountColumn> {
    filters
        .iter()
        .enumerate()
        .filter(|(_, f)| f.filter.exact().is_none() && !f.filter.quiet)
        .map(|(i, f)| CountColumn { filter: i, label: short_label(&f.filter.label, i) })
        .collect()
}

/// A column header / detail label for the `i`th card filter: a short name for EDHREC's counts
/// (`walkers`) and for a few common words (`equip`), else the label itself if it is short, else the
/// value of a single `key:value` term (shortened the same way), `cards` for a list of card names
/// (`!"Bribery" or !"Acquire"`, as the browser's picks make), else `Q1`, `Q2`, ...
pub fn short_label(label: &str, i: usize) -> String {
    const MAX: usize = 9;
    if listed_names(label).is_some() {
        return "cards".into();
    }
    if let Ok(field) = label.parse::<TypeField>() {
        return field.short_name().to_string();
    }
    if let Some(short) = short_word(label) {
        return short.to_string();
    }
    if label.chars().count() <= MAX {
        return label.to_string();
    }
    if !label.contains(' ')
        && let Some((_, value)) = label.split_once(':')
    {
        let value = value.trim_matches('"');
        if let Some(short) = short_word(value) {
            return short.to_string();
        }
        if !value.is_empty() && value.chars().count() <= MAX {
            return value.to_string();
        }
    }
    format!("Q{}", i + 1)
}

/// Shorter headers for common type-line words that take up a wide column.
fn short_word(word: &str) -> Option<&'static str> {
    match word.to_lowercase().as_str() {
        "equipment" => Some("equip"),
        _ => None,
    }
}

/// The EDHREC themes whose commanders are worth searching for these table filters (empty: no
/// theme fits).
pub fn themes(filters: &[TypeFilter]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for f in filters {
        let wants_many = f.min.is_some_and(|m| m > 0);
        let wants_few = f.max.is_some() && f.min.is_none_or(|m| m == 0);
        let theme = match f.field {
            TypeField::Planeswalkers if wants_many => Some("planeswalkers"),
            TypeField::Spells | TypeField::Instants | TypeField::Sorceries if wants_many => Some("spellslinger"),
            TypeField::Artifacts if wants_many => Some("artifacts"),
            TypeField::Enchantments if wants_many => Some("enchantress"),
            TypeField::Lands if wants_many => Some("lands-matter"),
            TypeField::Creatures if wants_few => Some("creatureless"),
            _ => None,
        };
        if let Some(t) = theme
            && !out.contains(&t)
        {
            out.push(t);
        }
    }
    out
}

/// The EDHREC themes (from `known`, EDHREC's theme list) named after what these card filters ask
/// for many of: `equipment` -> equipment, `saga` -> sagas, `legendary` -> legends, `ramp` -> ramp.
pub fn card_themes(filters: &[CardFilter], known: &[Theme]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in filters.iter().filter(|f| f.wants_many()) {
        for word in f.words() {
            let w = word.to_lowercase();
            let mut names = vec![w.clone(), format!("{w}s"), format!("{w}es")];
            if let Some(stem) = w.strip_suffix('y') {
                names.push(format!("{stem}ies"));
            }
            if let Some(stem) = w.strip_suffix('f').or_else(|| w.strip_suffix("fe")) {
                names.push(format!("{stem}ves"));
            }
            if matches!(w.as_str(), "legendary" | "legend") {
                names.push("legends".into());
            }
            for t in known.iter().filter(|t| names.contains(&t.slug)) {
                if !out.contains(&t.slug) {
                    out.push(t.slug.clone());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use edh_data::cards::Card;
    use edh_data::tags::NO_TAGS;

    fn row(creature: u32, instant: u32, sorcery: u32, planeswalker: u32) -> TableRow {
        TableRow { creature, instant, sorcery, planeswalker, land: 36, ..Default::default() }
    }

    #[test]
    fn parsing_and_matching() {
        let f: TypeFilter = "planeswalkers=10+".parse().unwrap();
        assert_eq!((f.field, f.min, f.max), (TypeField::Planeswalkers, Some(10), None));
        assert!(f.matches(&row(20, 5, 5, 12)) && !f.matches(&row(20, 5, 5, 9)));
        let few: TypeFilter = "Creature=..5".parse().unwrap();
        assert!(few.matches(&row(3, 20, 20, 0)) && !few.matches(&row(6, 20, 20, 0)));
        let spells: TypeFilter = "spells=40-25".parse().unwrap();
        assert_eq!((spells.min, spells.max), (Some(25), Some(40)));
        assert!(spells.matches(&row(10, 15, 15, 0)));
        assert_eq!("lands=36".parse::<TypeFilter>().unwrap().to_string(), "36 lands");
        assert_eq!(few.to_string(), "≤5 creatures");
        assert!("goblins=5+".parse::<TypeFilter>().is_err());
        assert!("planeswalkers".parse::<TypeFilter>().is_err());
        assert!("planeswalkers=lots".parse::<TypeFilter>().is_err());
    }

    #[test]
    fn filters_pick_themes() {
        let p = |s: &[&str]| themes(&s.iter().map(|x| x.parse().unwrap()).collect::<Vec<_>>());
        assert_eq!(p(&["planeswalkers=10+"]), vec!["planeswalkers"]);
        assert_eq!(p(&["instants=15+", "sorceries=10+"]), vec!["spellslinger"]);
        assert_eq!(p(&["creatures=..5"]), vec!["creatureless"]);
        assert_eq!(p(&["creatures=40+"]), Vec::<&str>::new()); // no theme: most-built commanders
        assert_eq!(p(&["planeswalkers=8+", "spells=25+"]), vec!["planeswalkers", "spellslinger"]);
    }

    fn card(name: &str, type_line: &str, oracle: &str) -> Card {
        Card {
            name: name.into(),
            oracle_id: name.into(),
            type_line: type_line.into(),
            oracle: vec![oracle.into()],
            tagged: true,
            ..Default::default()
        }
    }

    fn db() -> CardDb {
        let mut signet = card("Arcane Signet", "Artifact", "{T}: Add one mana of any color.");
        signet.roles = Role::Ramp.into();
        CardDb::new(vec![
            card("Bonesplitter", "Artifact — Equipment", "Equipped creature gets +2/+0."),
            card("Lizard Blades", "Artifact Creature — Equipment Lizard", "Double strike"),
            card("History of Benalia", "Enchantment — Saga", "I, II — Create a 2/2 white Knight."),
            card("Krenko, Mob Boss", "Legendary Creature — Goblin Warrior", "Create X 1/1 red Goblin tokens."),
            card("Mountain", "Basic Land — Mountain", "({T}: Add {R}.)"),
            card("Smothering Tithe", "Enchantment", "Whenever an opponent draws a card, create a Treasure token."),
            signet,
        ])
    }

    fn cards_filter(s: &str) -> CardFilter {
        match s.parse::<Filter>().unwrap() {
            Filter::Cards(c) => c,
            Filter::Table(t, _) => panic!("{s} parsed as the table count {t}"),
        }
    }

    #[test]
    fn what_left_of_the_last_equals_means() {
        assert!(matches!("artifacts=10+".parse::<Filter>().unwrap(), Filter::Table(_, false)));
        assert!(matches!("Creature=..5".parse::<Filter>().unwrap(), Filter::Table(_, false)));
        assert!(matches!(cards_filter("ramp=15+").counted, Counted::Role(Role::Ramp)));
        assert!(matches!(cards_filter("wipes=3+").counted, Counted::Role(Role::Wipe)));
        let eq = cards_filter("equipment=10+");
        assert!(matches!(&eq.counted, Counted::Query(q) if q.source() == "t:equipment"));
        assert_eq!(eq.to_string(), "10+ equipment");
        let q = cards_filter("t:equipment mv<=2=8+");
        assert!(matches!(&q.counted, Counted::Query(q) if q.source() == "t:equipment mv<=2"));
        assert_eq!((q.min, q.max), (Some(8), None));
        let q = cards_filter(r#"o:"x=y"=..3"#);
        assert!(matches!(&q.counted, Counted::Query(q) if q.source() == r#"o:"x=y""#));
        assert_eq!(q.to_string(), r#"≤3 o:"x=y""#);
        for bad in ["=5", "equipment=lots", "cn:5=5+", "t:saga or=2", "artifacts", "creatures=..x"] {
            assert!(bad.parse::<Filter>().is_err(), "should reject {bad:?}");
        }
        assert!("equipment=lots".parse::<Filter>().unwrap_err().to_string().contains("isn't a count"));
    }

    #[test]
    fn without_a_range_a_filter_only_counts() {
        let only = |s: &str, query: &str| {
            let f = cards_filter(s);
            assert!(matches!(&f.counted, Counted::Query(q) if q.source() == query), "{s}");
            assert!(!f.has_range() && f.passes(0) && f.passes(99), "{s}");
        };
        only("equipment", "t:equipment");
        only("mv=3", "mv=3"); // the '=' belongs to the search: a bare key never takes a range
        only("c=rg", "c=rg");
        only("t:equipment mv<=2", "t:equipment mv<=2");
        only(r#"o:"x=y""#, r#"o:"x=y""#);
        assert!(!cards_filter("ramp").has_range());
        let ranged = cards_filter("mv=3=10+");
        assert!(matches!(&ranged.counted, Counted::Query(q) if q.source() == "mv=3"));
        assert_eq!((ranged.min, ranged.max), (Some(10), None));
        let t: TypeFilter = "spells=25-40".parse().unwrap();
        assert_eq!((t.range_arg(), t.field.type_query()), ("25-40".to_string(), "(t:instant or t:sorcery)"));
    }

    fn deck(cards: &[(&str, u32)]) -> Deck {
        Deck {
            commanders: vec!["Krenko, Mob Boss".into()],
            cards: cards.iter().map(|(n, q)| (n.to_string(), *q)).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn counting_covers_the_99_with_quantities() {
        let db = db();
        let d = deck(&[
            ("Bonesplitter", 1),
            ("Lizard Blades", 1),
            ("Mountain", 30),
            ("Arcane Signet", 1),
            ("Not A Card", 1),
            ("History of Benalia", 1),
        ]);
        let count = |s: &str| cards_filter(s).compile(&db, &NO_TAGS).unwrap().count(&d, &db);
        let eq = count("equipment=2+");
        assert_eq!(eq.count, 2);
        assert_eq!(eq.cards, vec![("Bonesplitter".to_string(), 1), ("Lizard Blades".to_string(), 1)]);
        assert_eq!(count("t:mountain=30").count, 30);
        assert_eq!(count("legendary=1+").count, 0, "the commander doesn't count");
        assert_eq!(count("sagas=1+").count, 1, "plural words fall back to the singular");
        assert_eq!(count("ramp=1+").count, 1, "lands play no role, the Signet is ramp");
        assert_eq!(count("(t:saga or t:equipment) -t:creature=1+").count, 2);
        let f = cards_filter("equipment=2-3");
        assert!(f.passes(2) && f.passes(3) && !f.passes(1) && !f.passes(4));
    }

    #[test]
    fn an_exact_name_is_the_card_of_that_name_not_another_cards_face() {
        // Prepare cards carry a classic spell as their second face: picking Swords to
        // Plowshares put "Emeritus of Truce // Swords to Plowshares" in the package too.
        let faced = |name: &str, faces: [&str; 2]| {
            let mut c = card(name, "Creature — Cat Cleric // Instant", "");
            c.faces = faces.map(String::from).to_vec();
            c
        };
        let db = CardDb::new(vec![
            faced("Emeritus of Truce // Swords to Plowshares", ["Emeritus of Truce", "Swords to Plowshares"]),
            faced("Fire // Ice", ["Fire", "Ice"]),
            card("Smothering Tithe", "Enchantment", ""),
            faced("Start // Fire", ["Start", "Fire"]),
            card("Swords to Plowshares", "Instant", "Exile target creature."),
        ]);
        let compiled = |q: &str| cards_filter(q).compile(&db, &NO_TAGS).unwrap();
        let package = compiled(r#"!"Swords to Plowshares" or !"Smothering Tithe"=2"#).package(&db).unwrap();
        assert_eq!(
            package.cards,
            ["Smothering Tithe", "Swords to Plowshares"],
            "the package is the cards picked, not a card with one of their names on a face"
        );
        let with_emeritus = deck(&[("Emeritus of Truce // Swords to Plowshares", 1), ("Smothering Tithe", 1)]);
        let m = compiled(r#"!"Swords to Plowshares" or !"Smothering Tithe"=2"#).count(&with_emeritus, &db);
        assert_eq!(m.count, 1, "Emeritus of Truce isn't Swords to Plowshares");
        // A face name no card has as its own still finds its card, and only the one a decklist
        // line would be read as.
        let emeritus = compiled(r#"!"Emeritus of Truce"=1"#).package(&db).unwrap();
        assert_eq!(emeritus.cards, ["Emeritus of Truce // Swords to Plowshares"]);
        let fire = compiled(r#"!"Fire"=1"#).package(&db).unwrap();
        assert_eq!(fire.cards.len(), 1, "a face two cards share names one of them, as in a decklist: {:?}", fire.cards);
    }

    #[test]
    fn a_list_of_names_counts_each_card_once_however_many_copies() {
        let db = db();
        let d = deck(&[("Mountain", 30), ("Arcane Signet", 1)]);
        let all_three = cards_filter(r#"!"Mountain" or !"Arcane Signet" or !"Smothering Tithe"=3"#);
        let m = all_three.compile(&db, &NO_TAGS).unwrap().count(&d, &db);
        assert_eq!(m.count, 2, "30 Mountains are one of the three cards");
        assert!(!m.passes, "a deck without Smothering Tithe doesn't play all three");
        assert_eq!(m.lacks, ["Smothering Tithe"]);
        let one = cards_filter(r#"!"Mountain"=30"#).compile(&db, &NO_TAGS).unwrap().count(&d, &db);
        assert_eq!(one.count, 30, "a single name still counts its copies (Relentless Rats=10+)");
    }

    #[test]
    fn filters_that_match_no_card_are_errors() {
        let db = db();
        let err = |s: &str| cards_filter(s).compile(&db, &NO_TAGS).unwrap_err().to_string();
        assert!(err("equipmnet=10+").contains("name:equipmnet"));
        assert!(err("mv=3").contains("matches no card"));
        assert!(err("o:dragon=2+").contains("after the last '='"));
        assert!(err("otag:ramp=10+").contains("sync"));
        let lost = err("o:the ring tempts=1+");
        assert!(
            lost.contains(r#"-T 'o:"the ring tempts"=1+'"#),
            "a phrase whose quotes the shell ate should get them back, with its range: {lost}"
        );
    }

    fn ranked(mut c: Card, rank: u32) -> Card {
        c.rank = Some(rank);
        c
    }

    #[test]
    fn priors_bound_and_rank_decks_by_where_matching_cards_sit() {
        let db = CardDb::new(vec![
            ranked(card("Bonesplitter", "Artifact — Equipment", ""), 10),
            ranked(card("Lizard Blades", "Artifact Creature — Equipment Lizard", ""), 50),
            ranked(card("Sol Ring", "Artifact", ""), 1),
            ranked(card("Llanowar Elves", "Creature — Elf Druid", ""), 2),
            ranked(card("Counterspell", "Instant", ""), 3),
            ranked(card("Brainstorm", "Instant", ""), 4),
        ]);
        let prior = |s: &str| cards_filter(s).compile(&db, &NO_TAGS).unwrap().prior(&db);
        let eq = prior("equipment=10+").unwrap();
        // Equipment can only be counted as artifacts or creatures.
        assert_eq!(eq.possible, [true, false, false, true, false, false, false, false]);
        let deck =
            |creature, instant, artifact| TableRow { creature, instant, artifact, land: 36, ..Default::default() };
        assert!(eq.possible(&deck(4, 40, 6)) && !eq.possible(&deck(4, 40, 5)), "4 + 5 < 10 can't reach 10");
        assert!(eq.score(&deck(10, 10, 25)) > eq.score(&deck(25, 10, 10)), "artifact-heavy first");
        assert!(eq.score(&deck(10, 10, 25)) > eq.score(&deck(10, 30, 10)));
        let counters = prior("t:instant=12+").unwrap();
        assert!(!counters.possible(&deck(30, 11, 20)) && counters.possible(&deck(0, 12, 0)));
        assert!(prior("equipment=..2").is_none() && prior("equipment").is_none(), "no minimum, no prior");
    }

    #[test]
    fn commanders_whose_text_mentions_what_is_counted() {
        let cmdr = |name: &str, text: &str, rank: u32| ranked(card(name, "Legendary Creature — Human", text), rank);
        let db = CardDb::new(vec![
            cmdr("Wyleth, Soul of Steel", "Whenever you cast an Aura or Equipment spell, draw a card.", 300),
            cmdr("Sram, Senior Edificer", "Whenever you cast an Aura, Equipment, or Vehicle spell, draw a card.", 200),
            cmdr("Laura, the Lost", "Flying", 10),
            cmdr("Brenna, the Bold", "Equipped creatures you control get +1/+1.", 20),
            cmdr("Self, the Armed", "When this Equipment is put into a graveyard, draw a card.", 5),
            cmdr("Copy, the Cloner", "Create a token copy of it, except the token isn't legendary.", 6),
            cmdr("Lord, of Legends", "Legendary spells you cast cost {1} less.", 400),
            card("Unranked Smith", "Legendary Creature — Dwarf", "Equipment you control have equip {1}."),
            card("Bonesplitter", "Artifact — Equipment", ""),
            card("Ethereal Armor", "Enchantment — Aura", ""),
        ]);
        let compile = |s: &[&str]| -> Vec<CompiledFilter> {
            s.iter().map(|x| cards_filter(x).compile(&db, &NO_TAGS).unwrap()).collect()
        };
        let names = |f: &[CompiledFilter], limit| {
            mentioning_commanders(&mention_texts(f), &db, limit).into_iter().map(|c| c.slug).collect::<Vec<_>>()
        };
        assert_eq!(names(&compile(&["equipment=10+"]), 5), vec!["sram-senior-edificer", "wyleth-soul-of-steel"]);
        assert_eq!(names(&compile(&["equipment=10+"]), 1), vec!["sram-senior-edificer"]);
        assert_eq!(names(&compile(&["aura=5+"]), 5), vec!["sram-senior-edificer", "wyleth-soul-of-steel"]);
        assert!(names(&compile(&["equipment=..2", "ramp=10+"]), 5).is_empty(), "only minimums of searches");
        assert_eq!(names(&compile(&["legendary=20+"]), 5), vec!["lord-of-legends"]);
    }

    #[test]
    fn a_filter_for_a_few_cards_is_a_package() {
        let db = db();
        let package = |s: &str| cards_filter(s).compile(&db, &NO_TAGS).unwrap().package(&db);
        let pkg =
            |cards: &[&str], min: u32| Some(Package { cards: cards.iter().map(|c| c.to_string()).collect(), min });
        assert_eq!(package("name:bonesplitter=1"), pkg(&["Bonesplitter"], 1));
        assert_eq!(package("name:\"smothering tithe\"=1+"), pkg(&["Smothering Tithe"], 1));
        assert_eq!(
            package("!bonesplitter or !\"smothering tithe\"=2"),
            pkg(&["Bonesplitter", "Smothering Tithe"], 2),
            "named cards, as many as are asked for"
        );
        assert!(package("equipment=2+").is_some(), "two cards match: a page each");
        assert_eq!(package("name:bonesplitter=0"), None, "a deck without the card can be anyone's");
        assert_eq!(package("name:bonesplitter"), None, "only counted, not asked for");
        let many: Vec<Card> =
            (0..=PACKAGE_MAX).map(|i| card(&format!("Sword {i}"), "Artifact — Equipment", "")).collect();
        let db = CardDb::new(many);
        let f = cards_filter("equipment=3+").compile(&db, &NO_TAGS).unwrap();
        assert_eq!(f.package(&db), None, "{} cards: too many pages to load", PACKAGE_MAX + 1);
    }

    #[test]
    fn picked_cards_make_a_filter_that_names_them_again() {
        let db = db();
        let named = |s: &str| {
            let f = cards_filter(s).compile(&db, &NO_TAGS).unwrap();
            f.named_cards(&db).map(|c| (c, f.filter.min))
        };
        let picked = vec!["Bonesplitter".to_string(), "Smothering Tithe".to_string()];
        assert_eq!(named(&names_filter(&picked, 1)), Some((picked.clone(), Some(1))), "{}", names_filter(&picked, 1));
        assert_eq!(named(&names_filter(&picked[..1], 1)), Some((picked[..1].to_vec(), Some(1))), "one card");
        assert_eq!(named("equipment=2+"), None, "a type isn't a list of cards, however few it matches");
        assert_eq!(named("!bonesplitter"), None, "only counted, not asked for");
    }

    #[test]
    fn a_list_of_card_names_is_titled_in_words() {
        let say = |label: &str, min, max| names_phrase(label, min, max);
        let two = r#"!"Sol Ring" or !"Arcane Signet""#;
        let three = r#"!"A" or !"B" or !"C""#;
        assert_eq!(say(r#"!"Sol Ring""#, Some(1), None).as_deref(), Some("Sol Ring"));
        assert_eq!(say(two, Some(2), None).as_deref(), Some("both Sol Ring and Arcane Signet"));
        assert_eq!(say(two, Some(2), Some(2)).as_deref(), Some("both Sol Ring and Arcane Signet"));
        assert_eq!(say(three, Some(3), None).as_deref(), Some("all of A; B; C"));
        assert_eq!(say(three, Some(2), None).as_deref(), Some("at least 2 of A; B; C"));
        assert_eq!(say(three, Some(2), Some(2)).as_deref(), Some("exactly 2 of A; B; C"));
        assert_eq!(say(three, None, Some(1)), None, "a cap isn't said in words");
        assert_eq!(say("t:equipment", Some(2), None), None, "not a list of names");
    }

    #[test]
    fn commanders_playing_a_required_card_share_the_search_with_the_themes() {
        let c = |slug: &str, n: u64| ListedCommander {
            name: slug.into(),
            slug: slug.into(),
            num_decks: n,
            ..Default::default()
        };
        let p = |slug: &str, prior: f64| Candidate { commander: c(slug, 0), prior: Some(prior) };
        let slugs = |v: Vec<Candidate>| v.into_iter().map(|c| c.commander.slug).collect::<Vec<_>>();
        let page = vec![p("cloud", 0.5), p("atraxa", 0.4), p("kotis", 0.3), p("new", 0.2)];
        let themes = vec![c("guff", 7000), c("atraxa", 44000), c("esika", 20000), c("cloud", 34000)];
        assert_eq!(
            slugs(merge_candidates(&page, &themes, 10)),
            vec!["cloud", "atraxa", "kotis", "guff", "new", "esika"],
            "on both first (likeliest to pass first), then the card pages and the themes in turn"
        );
        assert_eq!(slugs(merge_candidates(&page, &themes, 4)), vec!["cloud", "atraxa", "kotis", "guff"]);
        assert_eq!(slugs(merge_candidates(&[], &themes, 2)), vec!["guff", "atraxa"], "no card page: the themes' order");
        assert_eq!(
            slugs(merge_candidates(&page, &[], 3)),
            vec!["cloud", "atraxa", "kotis"],
            "no themes: the estimates'"
        );
        let merged = merge_candidates(&page, &themes, 10);
        let prior = |slug: &str| merged.iter().find(|c| c.commander.slug == slug).unwrap().prior;
        assert_eq!((prior("atraxa"), prior("guff")), (Some(0.4), None), "only the card pages give a prior");
    }

    #[test]
    fn an_equals_after_a_comparing_key_belongs_to_the_search_even_after_other_terms() {
        let parsed = |s: &str| {
            let f = cards_filter(s);
            (f.label, f.min, f.max)
        };
        assert_eq!(parsed("c>=wu c=3"), ("c>=wu c=3".into(), None, None), "c=3 is a colour count, not a range");
        assert_eq!(parsed("c>=wu c=3=5+"), ("c>=wu c=3".into(), Some(5), None));
        assert_eq!(parsed("t:creature mv=3"), ("t:creature mv=3".into(), None, None));
        assert_eq!(parsed("t:creature -mv=3=2+"), ("t:creature -mv=3".into(), Some(2), None));
        assert_eq!(parsed("name:c=2+"), ("name:c".into(), Some(2), None), "c inside name:c isn't the colour key");
        assert_eq!(parsed("c=3=4+"), ("c=3".into(), Some(4), None));
        assert_eq!(parsed("t:creature pow=3=6+"), ("t:creature pow=3".into(), Some(6), None));
        assert_eq!(parsed("m=GU=4+"), ("m=GU".into(), Some(4), None));
        assert_eq!(parsed("produces=c"), ("produces=c".into(), None, None));
        assert_eq!(parsed("devotion=rrr=2+"), ("devotion=rrr".into(), Some(2), None));
    }

    #[test]
    fn a_search_whose_equals_hides_the_missing_range_says_so() {
        let notice = |args: &[&str]| {
            let (_, cards) = split(args.iter().map(|a| a.parse().unwrap()).collect());
            count_only_notice(&cards)
        };
        let n = notice(&["c=w"]).expect("-T c=w only counts, and nothing said so");
        assert!(n.starts_with("-T c=w only counts") && n.ends_with("-T 'c=w=1+'"), "{n}");
        let n = notice(&["equipment=10+", "mv<=2", "c=w"]).expect("two count-only searches");
        assert!(n.starts_with("-T mv<=2, -T c=w only count,"), "{n}");
        assert_eq!(notice(&["equipment"]), None, "a bare word plainly only counts");
        assert_eq!(notice(&["c=w=1+", "mv<=2=5+", "equipment=10+"]), None, "these have ranges");
        assert_eq!(notice(&["planeswalkers=10+"]), None, "EDHREC's counts filter on the deck table");
    }

    #[test]
    fn q_or_quiet_after_the_range_makes_a_filter_quiet() {
        for s in ["equipment=1q", "equipment=1quiet", "equipment=1+q", "equipment=..2 quiet", "equipment=3-4q"] {
            let f = cards_filter(s);
            assert!(f.quiet, "{s} should be quiet");
            assert!(f.has_range(), "{s} should keep its range");
        }
        assert_eq!(cards_filter("equipment=1+q").min, Some(1));
        assert_eq!(cards_filter("equipment=3-4quiet").max, Some(4));
        assert!(!cards_filter("equipment=1+").quiet);
        assert!(
            matches!("lands=36q".parse::<Filter>().unwrap(), Filter::Table(t, true) if t.exact() == Some(36)),
            "one of EDHREC's counts can be quiet too"
        );
        let err = "equipment=q".parse::<Filter>().unwrap_err().to_string();
        assert!(err.contains("needs a range"), "a lone q should ask for a range: {err}");

        let db = db();
        let compiled: Vec<CompiledFilter> = ["equipment=1+q", "o:\"treasure\""]
            .iter()
            .map(|x| cards_filter(x).compile(&db, &NO_TAGS).unwrap())
            .collect();
        assert_eq!(
            count_columns(&compiled).iter().map(|c| c.filter).collect::<Vec<_>>(),
            vec![1],
            "a quiet filter gets no column"
        );
        let main = heading("Alpha", " · ", &[], &compiled).parts.into_iter().filter(|p| !p.exact).collect::<Vec<_>>();
        assert_eq!(main.iter().map(|p| p.full.as_str()).collect::<Vec<_>>(), [r#"any o:"treasure""#]);
    }

    #[test]
    fn single_count_filters_get_no_column() {
        let exact = |s: &str| cards_filter(s).exact();
        assert_eq!(exact("equipment=0"), Some(0));
        assert_eq!(exact("equipment=4"), Some(4));
        assert_eq!(exact("equipment=..0"), Some(0));
        assert_eq!(exact("equipment=3-3"), Some(3));
        assert_eq!(exact("equipment=3-4"), None);
        assert_eq!(exact("equipment=0+"), None);
        assert_eq!(exact("equipment=..1"), None);
        assert_eq!(exact("equipment"), None);

        let db = db();
        let compiled: Vec<CompiledFilter> = ["sagas=0", "equipment=2+", "goblin=..0", "o:\"treasure\""]
            .iter()
            .map(|x| cards_filter(x).compile(&db, &NO_TAGS).unwrap())
            .collect();
        let cols = count_columns(&compiled);
        assert_eq!(
            cols.iter().map(|c| (c.filter, c.label.as_str())).collect::<Vec<_>>(),
            vec![(1, "equip"), (3, "treasure")]
        );
    }

    #[test]
    fn edhrecs_counts_are_counted_in_the_decklist_too_without_filtering() {
        let db = db();
        let parsed: Vec<Filter> = ["planeswalkers=10+", "equipment=1+", "artifacts=..2", "lands=36"]
            .iter()
            .map(|s| s.parse().unwrap())
            .collect();
        let (table, cards) = split(parsed);
        assert_eq!(table.len(), 3, "the deck table still filters on EDHREC's counts");
        let compiled: Vec<CompiledFilter> = cards.into_iter().map(|f| f.compile(&db, &NO_TAGS).unwrap()).collect();
        assert_eq!(
            compiled.iter().map(|c| c.filter.label.as_str()).collect::<Vec<_>>(),
            ["planeswalkers", "equipment", "artifacts", "lands"],
            "every -T is counted in the decklist, in the order given"
        );
        let d = deck(&[("Bonesplitter", 1), ("Lizard Blades", 1), ("Arcane Signet", 1), ("Mountain", 30)]);
        let count = |i: usize| compiled[i].count(&d, &db);
        assert_eq!(count(2).count, 2, "EDHREC files Lizard Blades, an artifact creature, as a creature");
        assert_eq!(count(3).count, 30);
        assert!(count(0).passes && count(2).passes, "EDHREC's count picked the deck; the decklist's doesn't filter");
        assert_eq!(describe(&table, &compiled), "10+ planeswalkers, ≤2 artifacts, 36 lands, 1+ equipment");
        let parts = heading("Alpha", " · ", &table, &compiled).parts;
        assert_eq!(
            parts.iter().map(|p| (p.full.as_str(), p.short.as_deref(), p.column, p.exact)).collect::<Vec<_>>(),
            [
                ("10+ planeswalkers", Some("10+ walkers"), Some(0), false),
                ("≤2 artifacts", None, Some(2), false),
                ("36 lands", None, None, true),
                ("1+ equipment", Some("1+ equip"), Some(1), false),
            ],
            "each by its column's header when that's shorter, in its colour; lands=36 has no column to name it by, \
             and every deck shown has it, so the header can leave it out"
        );
        assert_eq!(
            count_columns(&compiled).iter().map(|c| (c.filter, c.label.as_str())).collect::<Vec<_>>(),
            vec![(0, "walkers"), (1, "equip"), (2, "artifacts")],
            "lands=36 lets a single count through, so it gets no column"
        );
    }

    #[test]
    fn labels_for_columns() {
        assert_eq!(short_label("equipment", 0), "equip");
        assert_eq!(short_label("t:equipment", 0), "equip", "a key:value term's value is shortened too");
        assert_eq!(short_label("saga", 0), "saga");
        assert_eq!(short_label("otag:sweeper", 0), "sweeper");
        assert_eq!(short_label(r#"o:"treasure""#, 0), "treasure");
        assert_eq!(short_label(r#"o:"create a treasure""#, 1), "Q2");
        assert_eq!(short_label("t:equipment mv<=2", 2), "Q3");
        assert_eq!(short_label(r#"!"Sol Ring" or !"Arcane Signet""#, 0), "cards", "a list of card names");
        assert_eq!(short_label(r#"!"Sol Ring""#, 0), "cards", "one card's name");
        assert_eq!(short_label(r#"!"Sol Ring" or t:equipment"#, 4), "Q5", "a name and more");
        assert_eq!(short_label("planeswalkers", 3), "walkers");
        assert_eq!(short_label("enchantments", 3), "enchants");
        assert_eq!(short_label("creatures", 3), "creats");
        assert_eq!(short_label("creature", 3), "creats");
    }

    #[test]
    fn card_filters_pick_edhrec_themes() {
        let db = db();
        let known: Vec<Theme> = ["equipment", "sagas", "legends", "ramp", "treasure", "goblins", "elves"]
            .iter()
            .map(|s| Theme { name: s.to_string(), slug: s.to_string(), num_decks: 1 })
            .collect();
        let pick = |s: &[&str]| {
            let compiled: Vec<CompiledFilter> =
                s.iter().map(|x| cards_filter(x).compile(&db, &NO_TAGS).unwrap()).collect();
            let filters: Vec<CardFilter> = compiled.into_iter().map(|c| c.filter).collect();
            card_themes(&filters, &known)
        };
        assert_eq!(pick(&["equipment=10+"]), vec!["equipment"]);
        assert_eq!(pick(&["saga=4+", "legendary=20+"]), vec!["sagas", "legends"]);
        assert_eq!(pick(&["sagas=4+"]), vec!["sagas"]);
        assert_eq!(pick(&["ramp=15+", "o:treasure=5+"]), vec!["ramp", "treasure"]);
        assert_eq!(pick(&["t:goblin -t:artifact=10+"]), vec!["goblins"]);
        assert!(pick(&["equipment=..2"]).is_empty(), "asking for few doesn't pick a theme");
        assert!(pick(&["t:mountain=10+"]).is_empty());
    }
}
