//! Reading EDHREC.
//!
//! * the deck table for a commander (`json.edhrec.com/pages/decks/<slug>.json`): every public deck
//!   with price, salt, card-type counts, tags, save date and declared bracket — one request;
//! * individual decks (`edhrec.com/deckpreview/<hash>`): since the 2026 redesign these are
//!   server-rendered Next.js App Router pages whose RSC payload embeds the full deck as JSON;
//! * the commander page (per-card synergy and lift), the commander's combos page (with community
//!   bracket votes) and the top-salt list.

use std::collections::HashMap;
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use edh_brackets::System;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::config::{EDHREC_JSON, EDHREC_SITE, TTL_COMMANDER_PAGE, TTL_DECK_TABLE, TTL_SALT};
use crate::deck::{Bracket, Deck, DeckMeta};
use crate::http::{Http, Ttl};
use crate::text::{link_path, slugify};

// --- deck table -----------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TableRow {
    pub urlhash: String,
    pub savedate: String,
    pub price: f64,
    pub salt: f64,
    pub creature: u32,
    pub instant: u32,
    pub sorcery: u32,
    pub artifact: u32,
    pub enchantment: u32,
    pub battle: u32,
    pub planeswalker: u32,
    pub land: u32,
    /// The deck's bracket under [`TABLE_BRACKETS`]. Since WotC's December 14, 2026 update this is
    /// EDHREC's own estimate, given to every deck and never bracket 1 ("results are currently
    /// calculated using auto-detected brackets"); before, it was what the owner declared, and
    /// most decks had none. Checked 2026-12-26: of 400 Jodah decks, 290 declared nothing before
    /// and all have one now; decks declared B3 now show B2 to B5.
    pub bracket: Option<Bracket>,
    pub tags: Vec<String>,
}

/// The Commander Brackets the deck table's [`TableRow::bracket`] is in.
pub const TABLE_BRACKETS: System = System::Dec2026;

/// The Commander Brackets the combo page's community votes ([`EdhrecCombo::vote_bracket`]) were
/// cast under: still the original ones as of 2026-12-26 ("4-5", with an `earlyScore`).
pub const COMBO_VOTE_BRACKETS: System = System::Feb2026;

/// Fewer rows than this say too little about how EDHREC fills in brackets.
const WATCH_MIN_ROWS: usize = 50;

/// A note when the deck table's brackets no longer look like what [`TableRow::bracket`] assumes:
/// EDHREC's estimates, which give every deck a bracket and never bracket 1. Owners' declarations
/// (what the table had before December 14, 2026, and may have again: EDHREC says "currently")
/// leave most decks without one, and some at 1.
pub fn table_brackets_changed(rows: &[TableRow]) -> Option<String> {
    if rows.len() < WATCH_MIN_ROWS {
        return None;
    }
    let without = rows.iter().filter(|r| r.bracket.is_none()).count();
    let first = rows.iter().filter(|r| r.bracket == Some(Bracket(1))).count();
    // A stray one could be a deck EDHREC couldn't place; declarations leave out most.
    let share = (without + first) as f64 / rows.len() as f64;
    (share > 0.05).then(|| {
        format!(
            "EDHREC's deck table may no longer hold its own bracket estimates: {without} of {} decks have no \
             bracket and {first} are at B1, as with owners' declarations. edh-scout still reads them as \
             estimates under the {} brackets.",
            rows.len(),
            TABLE_BRACKETS.short()
        )
    })
}

/// The community votes' buckets under [`COMBO_VOTE_BRACKETS`].
const COMBO_VOTE_BUCKETS: &[&str] = &["any", "1-2", "3", "4-5"];

/// A note when the combo page's votes no longer look like they were cast under
/// [`COMBO_VOTE_BRACKETS`]: a bucket those brackets don't have, or votes without the early/late
/// question (`earlyScore`), which December 2026 dropped. EDHREC said on December 14 that its combo
/// data "is being reworked".
pub fn combo_votes_changed(combos: &[EdhrecCombo]) -> Option<String> {
    let voted: Vec<&EdhrecCombo> = combos.iter().filter(|c| c.vote_bracket.is_some()).collect();
    let unknown: Vec<&str> =
        voted.iter().filter_map(|c| c.vote_bracket.as_deref()).filter(|b| !COMBO_VOTE_BUCKETS.contains(b)).collect();
    let without_early = voted.iter().filter(|c| !c.early_score).count();
    if !unknown.is_empty() {
        Some(format!(
            "EDHREC's combo votes have buckets the {} brackets don't ({}): they may be cast under newer \
             brackets now, but edh-scout still labels them {}.",
            COMBO_VOTE_BRACKETS.short(),
            unknown.join(", "),
            COMBO_VOTE_BRACKETS.short()
        ))
    } else if !voted.is_empty() && without_early == voted.len() {
        Some(format!(
            "EDHREC's combo votes no longer ask whether a combo is early: they may be cast under newer \
             brackets now, but edh-scout still labels them {}.",
            COMBO_VOTE_BRACKETS.short()
        ))
    } else {
        None
    }
}

impl TableRow {
    pub fn card_count(&self) -> u32 {
        self.creature
            + self.instant
            + self.sorcery
            + self.artifact
            + self.enchantment
            + self.battle
            + self.planeswalker
            + self.land
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DeckTable {
    pub header: String,
    pub table: Vec<TableRow>,
    pub similar: Vec<String>,
}

pub fn deck_table_url(slug: &str) -> String {
    format!("{EDHREC_JSON}/decks/{slug}.json")
}

pub fn deck_table(http: &Http, slug: &str) -> Result<DeckTable> {
    let url = deck_table_url(slug);
    http.cached_json(&url, None, Ttl::For(TTL_DECK_TABLE))
        .with_context(|| format!("EDHREC deck table for '{slug}' (check the commander name or pass --slug)"))
}

// --- a single deck --------------------------------------------------------------------------------

pub fn deck_url(urlhash: &str) -> String {
    format!("{EDHREC_SITE}/deckpreview/{urlhash}")
}

/// Bump when the parser reads deck pages differently (more fields, a fix): stored decks read by
/// an older version are re-read from the deck object kept with them (see [`deck_from_source`]).
pub const DECK_PARSER_VERSION: u32 = 1;

/// Is this a plain EDHREC urlhash (safe to use as a file name)?
pub fn is_deck_id(urlhash: &str) -> bool {
    !urlhash.is_empty() && urlhash.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The urlhash in a link to an EDHREC deck (`https://edhrec.com/deckpreview/<hash>`, with or
/// without the scheme or `www.`, and whatever follows the hash), or a bare urlhash (22
/// characters, as EDHREC makes them).
pub fn deck_id_from_link(link: &str) -> Option<&str> {
    let id = match link_path(link, "edhrec.com") {
        Some(path) => path.strip_prefix("deckpreview/")?.split('/').next().unwrap_or_default(),
        None if link.trim().len() == 22 => link.trim(),
        None => return None,
    };
    is_deck_id(id).then_some(id)
}

/// The slug in a link to an EDHREC precon (`https://edhrec.com/precons/<slug>`, or the older
/// `/precon/<slug>` that redirects there, with or without the scheme or `www.`). A page for
/// another commander in it (`/precons/<slug>/<commander>`) shows the same list, so that link gives
/// the precon's slug too.
pub fn precon_slug_from_link(link: &str) -> Option<&str> {
    let path = link_path(link, "edhrec.com")?;
    let path = path.strip_prefix("precons/").or_else(|| path.strip_prefix("precon/"))?;
    let slug = path.split('/').next().unwrap_or_default();
    is_deck_id(slug).then_some(slug)
}

pub fn precon_url(slug: &str) -> String {
    format!("{EDHREC_SITE}/precons/{slug}")
}

/// A precon's list, from its EDHREC page (one request; precons don't change, so it's kept).
pub fn precon(http: &Http, slug: &str) -> Result<Deck> {
    let v: Value = http.cached_json(&format!("{EDHREC_JSON}/precon/{slug}.json"), None, Ttl::Forever)?;
    parse_precon(&v, slug)
}

pub fn parse_precon(v: &Value, slug: &str) -> Result<Deck> {
    deck_from_listing(v, slug, precon_url(slug))
}

/// Read the list of a precon or average deck page: `deck.commander`, and `deck.cards` by card
/// type, each card as `[name, quantity, …]`.
fn deck_from_listing(v: &Value, id: &str, url: String) -> Result<Deck> {
    let deck = &v["deck"];
    let commanders: Vec<String> =
        deck["commander"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(String::from)).collect();
    let mut cards = std::collections::BTreeMap::new();
    let by_type = deck["cards"].as_object().into_iter().flat_map(|types| types.values());
    for card in by_type.filter_map(Value::as_array).flatten() {
        let Some(name) = card[0].as_str() else { continue };
        if !commanders.iter().any(|c| c == name) {
            *cards.entry(name.to_string()).or_insert(0) += card[1].as_u64().unwrap_or(1) as u32;
        }
    }
    if cards.is_empty() {
        bail!("{url} came back without a list — EDHREC's page format may have changed");
    }
    Ok(Deck { id: id.to_string(), commanders, cards, meta: DeckMeta { edhrec_url: Some(url), ..Default::default() } })
}

/// The commander and, if any, the kind (`budget`, `bracket-3`, a theme) of a link to an EDHREC
/// average deck: `edhrec.com/commanders/<slug>[/<kind>]/average-deck`, or the older
/// `edhrec.com/average-decks/<slug>[/<kind>]` that redirects there. Given as EDHREC's JSON names
/// it, `<slug>[/<kind>]`; it serves one kind at a time.
pub fn average_deck_from_link(link: &str) -> Option<&str> {
    let path = link_path(link, "edhrec.com")?.trim_end_matches('/');
    let path = match path.strip_prefix("commanders/") {
        Some(rest) => rest.strip_suffix("/average-deck")?,
        None => path.strip_prefix("average-decks/")?,
    };
    let parts = path.split('/').count();
    ((1..=2).contains(&parts) && path.split('/').all(is_deck_id)).then_some(path)
}

/// An EDHREC average deck (`<slug>[/<kind>]`, as [`average_deck_from_link`] gives it), commander
/// included. Cached like the commander page.
pub fn average_deck_list(http: &Http, path: &str) -> Result<Deck> {
    let v: Value =
        http.cached_json(&format!("{EDHREC_JSON}/average-decks/{path}.json"), None, Ttl::For(TTL_COMMANDER_PAGE))?;
    let site = match path.split_once('/') {
        Some((slug, kind)) => format!("{EDHREC_SITE}/commanders/{slug}/{kind}/average-deck"),
        None => format!("{EDHREC_SITE}/commanders/{path}/average-deck"),
    };
    deck_from_listing(&v, &format!("{}-average", path.replace('/', "-")), site)
}

/// The slug of a link to an EDHREC article (`edhrec.com/articles/<slug>`).
pub fn article_slug_from_link(link: &str) -> Option<&str> {
    let slug = link_path(link, "edhrec.com")?.strip_prefix("articles/")?.trim_end_matches('/');
    is_deck_id(slug).then_some(slug)
}

/// The decklists an EDHREC article shows, as the links to them it gives (Archidekt's copies, in
/// the order the article has them). One request.
pub fn article_deck_links(http: &Http, slug: &str) -> Result<Vec<String>> {
    static LIST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"https://(?:www\.)?archidekt\.com/articles/[^"?&#\s]+"#).unwrap());
    let bytes = http.get_bytes(&format!("{EDHREC_SITE}/articles/{slug}"))?;
    let html = String::from_utf8_lossy(&bytes);
    let mut links: Vec<String> = Vec::new();
    for m in LIST.find_iter(&html) {
        if !links.iter().any(|l| l == m.as_str()) {
            links.push(m.as_str().to_string());
        }
    }
    Ok(links)
}

/// A deck's page (one request).
pub fn fetch_deck_page(http: &Http, urlhash: &str) -> Result<String> {
    let bytes = http.get_bytes(&deck_url(urlhash))?;
    String::from_utf8(bytes).with_context(|| format!("non-UTF-8 deck page {urlhash}"))
}

/// What a deck page holds: the deck, and EDHREC's deck object it was read from (compact JSON,
/// ~9 KB of the page's ~270), which is all a later parser needs to read the deck again.
pub struct DeckPage {
    pub deck: Deck,
    pub source: String,
}

static RSC_PUSH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"self\.__next_f\.push\(\[1,"((?:[^"\\]|\\.)*)"\]\)"#).unwrap());

/// Concatenate the React Server Components payload chunks embedded in a Next.js page.
pub fn rsc_payload(html: &str) -> String {
    RSC_PUSH
        .captures_iter(html)
        .filter_map(|c| serde_json::from_str::<String>(&format!("\"{}\"", &c[1])).ok())
        .collect()
}

/// Find the first JSON object in `blob` that encloses `anchor` and satisfies `accept`.
fn enclosing_object(blob: &str, anchor: &str, accept: impl Fn(&Value) -> bool) -> Option<Value> {
    for (pos, _) in blob.match_indices(anchor) {
        let floor = pos.saturating_sub(20_000);
        let mut j = pos;
        while j > floor {
            j -= 1;
            if blob.as_bytes()[j] != b'{' || !blob.is_char_boundary(j) {
                continue;
            }
            let mut it = serde_json::Deserializer::from_str(&blob[j..]).into_iter::<Value>();
            if let Some(Ok(v)) = it.next()
                && v.get("recs").is_some()
                && accept(&v)
            {
                return Some(v);
            }
        }
    }
    None
}

pub fn parse_deck_page(html: &str, urlhash: &str) -> Result<Deck> {
    read_deck_page(html, urlhash).map(|p| p.deck)
}

/// The deck on a deck page, with the deck object it came from.
pub fn read_deck_page(html: &str, urlhash: &str) -> Result<DeckPage> {
    let blob = rsc_payload(html);
    if blob.is_empty() {
        bail!("deck page {urlhash} has no RSC payload — EDHREC's page format may have changed");
    }
    let data = enclosing_object(&blob, "\"recs\":[", |v| {
        v.get("commanderRec").is_some() || v.get("price").is_some() || v.get("salt").is_some()
    })
    .ok_or_else(|| anyhow!("no decklist in deck page {urlhash} — EDHREC's page format may have changed"))?;
    Ok(DeckPage { deck: deck_from_object(&data, urlhash)?, source: data.to_string() })
}

/// Read a deck again from the deck object [`read_deck_page`] kept.
pub fn deck_from_source(source: &str, urlhash: &str) -> Result<Deck> {
    let data: Value = serde_json::from_str(source).with_context(|| format!("stored deck object for {urlhash}"))?;
    deck_from_object(&data, urlhash)
}

fn deck_from_object(data: &Value, urlhash: &str) -> Result<Deck> {
    let mut commanders = Vec::new();
    let mut cards = std::collections::BTreeMap::new();
    for rec in data["recs"].as_array().into_iter().flatten() {
        let Some(name) = rec["name"].as_str() else { continue };
        let qty = rec["count"].as_u64().unwrap_or(1) as u32;
        if rec["role"].as_str() == Some("commander") || rec["category"].as_str() == Some("type-commander") {
            if !commanders.iter().any(|c| c == name) {
                commanders.push(name.to_string());
            }
        } else {
            *cards.entry(name.to_string()).or_insert(0) += qty;
        }
    }
    if commanders.is_empty()
        && let Some(n) = data["commanderRec"]["name"].as_str()
    {
        commanders.push(n.to_string());
        if let Some(p) = data["commanderRec"]["partnerRef"]["name"].as_str() {
            commanders.push(p.to_string());
        }
    }
    if cards.is_empty() {
        bail!("deck {urlhash} came back empty — EDHREC's payload may have moved");
    }
    let tags = data["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect();
    Ok(Deck {
        id: urlhash.to_string(),
        commanders,
        cards,
        meta: DeckMeta {
            edhrec_url: Some(deck_url(urlhash)),
            source_url: data["url"].as_str().map(String::from),
            savedate: data["savedate"].as_str().map(String::from),
            price: data["price"].as_f64(),
            salt: data["salt"].as_f64(),
            tags,
            edhrec_bracket: None,
        },
    })
}

// --- commander page: synergy -------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct CardStat {
    pub synergy: f64,
    pub lift: f64,
    pub inclusion: f64,
}

#[derive(Clone, Debug, Default)]
pub struct CommanderPage {
    pub num_decks: u64,
    pub commander_salt: Option<f64>,
    /// Per-card synergy for the cards EDHREC lists on the commander page (front-face names).
    pub cards: HashMap<String, CardStat>,
}

/// Where [`commander_page`] reads a commander's page from.
pub fn commander_page_url(slug: &str) -> String {
    format!("{EDHREC_JSON}/commanders/{slug}.json")
}

pub fn commander_page(http: &Http, slug: &str) -> Result<CommanderPage> {
    let url = commander_page_url(slug);
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(parse_commander_page(&v))
}

pub fn parse_commander_page(v: &Value) -> CommanderPage {
    let jd = &v["container"]["json_dict"];
    let mut cards = HashMap::new();
    for list in jd["cardlists"].as_array().into_iter().flatten() {
        for cv in list["cardviews"].as_array().into_iter().flatten() {
            let Some(name) = cv["name"].as_str() else { continue };
            let potential = cv["potential_decks"].as_f64().unwrap_or(0.0);
            let inclusion = if potential > 0.0 { cv["num_decks"].as_f64().unwrap_or(0.0) / potential } else { 0.0 };
            cards.entry(name.to_string()).or_insert(CardStat {
                synergy: cv["synergy"].as_f64().unwrap_or(0.0),
                lift: cv["lift"].as_f64().unwrap_or(0.0),
                inclusion,
            });
        }
    }
    CommanderPage {
        num_decks: jd["card"]["num_decks"].as_u64().unwrap_or(0),
        commander_salt: jd["card"]["salt"].as_f64(),
        cards,
    }
}

// --- average deck ----------------------------------------------------------------------------------

/// EDHREC's average deck for a commander (`average-decks/<slug>[/<kind>].json`, the kind being
/// `expensive`, `budget`, `bracket-3`, a theme, ...): the cards most of its decks (of that kind)
/// run, with how many of each, the commander left out. Cached like the commander page.
/// Where [`average_deck`] reads the average deck at `path` from.
pub fn average_deck_url(path: &str) -> String {
    format!("{EDHREC_JSON}/average-decks/{path}.json")
}

pub fn average_deck(http: &Http, path: &str) -> Result<Vec<(String, u32)>> {
    let url = average_deck_url(path);
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(parse_average_deck(&v))
}

/// `deck.cards` is `{"Land": [["Forest", 4], ...], "Creature": [...], ...}`.
pub fn parse_average_deck(v: &Value) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for list in v["deck"]["cards"].as_object().into_iter().flat_map(|o| o.values()) {
        for entry in list.as_array().into_iter().flatten() {
            if let (Some(name), Some(qty)) = (entry[0].as_str(), entry[1].as_u64()) {
                out.push((name.to_string(), qty as u32));
            }
        }
    }
    out
}

// --- combos page: community bracket votes ----------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct EdhrecCombo {
    pub cards: Vec<String>,
    pub results: Vec<String>,
    pub deck_count: u64,
    /// Share of this commander's decks that run the combo, in percent.
    pub percentage: f64,
    /// Community vote on the lowest bracket this combo belongs in ("3", "4-5", "any", ...).
    pub vote_bracket: Option<String>,
    /// Whether the vote asked if the combo is early (`earlyScore`), as the original brackets do.
    pub early_score: bool,
    pub vote_count: u64,
    pub controversial: bool,
}

/// Where [`combos_page`] reads a commander's combos from.
pub fn combos_page_url(slug: &str) -> String {
    format!("{EDHREC_JSON}/combos/{slug}.json")
}

pub fn combos_page(http: &Http, slug: &str) -> Result<Vec<EdhrecCombo>> {
    let url = combos_page_url(slug);
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(parse_combos_page(&v))
}

pub fn parse_combos_page(v: &Value) -> Vec<EdhrecCombo> {
    let mut out = Vec::new();
    for list in v["container"]["json_dict"]["cardlists"].as_array().into_iter().flatten() {
        let combo = &list["combo"];
        let vote = &combo["comboVote"];
        out.push(EdhrecCombo {
            cards: list["cardviews"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["name"].as_str().map(String::from))
                .collect(),
            results: combo["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r.as_str().map(String::from))
                .collect(),
            deck_count: combo["count"].as_u64().unwrap_or(0),
            percentage: combo["percentage"].as_f64().unwrap_or(0.0),
            vote_bracket: vote["bracket"].as_str().map(String::from),
            early_score: !vote["earlyScore"].is_null(),
            vote_count: vote["voteCount"].as_u64().unwrap_or(0),
            controversial: vote["controversial"].as_bool().unwrap_or(false),
        });
    }
    out
}

// --- themes and top commanders ---------------------------------------------------------------------

/// A commander as EDHREC lists it on theme, card and "top commanders" pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListedCommander {
    pub name: String,
    /// EDHREC page slug (also the deck-table slug).
    pub slug: String,
    /// Decks with this commander (on a theme page: with this commander *and* theme; on a card
    /// page: with this commander *and* card).
    pub num_decks: u64,
    /// On a card page, the commander's decks that could play the card (`num_decks / potential_decks`
    /// is the card's inclusion); 0 where the page doesn't say.
    pub potential_decks: u64,
}

fn listed_commanders(v: &Value, tags: &[&str]) -> Vec<ListedCommander> {
    let mut out: Vec<ListedCommander> = Vec::new();
    for list in v["container"]["json_dict"]["cardlists"].as_array().into_iter().flatten() {
        if !tags.is_empty() && !tags.contains(&list["tag"].as_str().unwrap_or("")) {
            continue;
        }
        for cv in list["cardviews"].as_array().into_iter().flatten() {
            let (Some(name), Some(slug)) = (cv["name"].as_str(), cv["sanitized"].as_str()) else { continue };
            if out.iter().any(|c| c.slug == slug) {
                continue;
            }
            out.push(ListedCommander {
                name: name.to_string(),
                slug: slug.to_string(),
                num_decks: cv["num_decks"].as_u64().unwrap_or(0),
                potential_decks: cv["potential_decks"].as_u64().unwrap_or(0),
            });
        }
    }
    out
}

/// The commanders EDHREC lists for a theme (`edhrec.com/tags/<theme>`): its top and newest ones.
pub fn theme_commanders(http: &Http, theme: &str) -> Result<Vec<ListedCommander>> {
    let url = format!("{EDHREC_JSON}/tags/{theme}.json");
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(parse_theme_commanders(&v))
}

pub fn parse_theme_commanders(v: &Value) -> Vec<ListedCommander> {
    listed_commanders(v, &["topcommanders", "newcommanders"])
}

/// EDHREC's page for a card (`edhrec.com/cards/<slug>`): the commanders that play it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardPage {
    /// The 24 with the most decks with it and 5 new ones; `num_decks` counts the decks with the
    /// card, `potential_decks` those that could play it.
    pub commanders: Vec<ListedCommander>,
    /// The fewest decks with the card among the 24 top commanders: a commander left off the list
    /// plays it in fewer decks than this (0 when the page lists none).
    pub cutoff: u64,
}

/// EDHREC's page for a card. One request, cached for a week.
pub fn card_page(http: &Http, card: &str) -> Result<CardPage> {
    let url = format!("{EDHREC_JSON}/cards/{}.json", slugify(card));
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(parse_card_page(&v))
}

pub fn parse_card_page(v: &Value) -> CardPage {
    let cutoff = listed_commanders(v, &["topcommanders"]).iter().map(|c| c.num_decks).min().unwrap_or(0);
    CardPage { commanders: listed_commanders(v, &["topcommanders", "newcommanders"]), cutoff }
}

/// One of EDHREC's deck themes (`edhrec.com/tags/<slug>`).
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// As EDHREC shows it ("Equipment", "+1/+1 Counters"); also what decks are tagged with.
    pub name: String,
    /// The page slug ("equipment", "plus-1-plus-1-counters").
    pub slug: String,
    pub num_decks: u64,
}

/// Every theme EDHREC has a page for (1 request, cached for a week).
pub fn themes(http: &Http) -> Result<Vec<Theme>> {
    let url = format!("{EDHREC_JSON}/tags.json");
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(parse_themes(&v))
}

pub fn parse_themes(v: &Value) -> Vec<Theme> {
    let mut out: Vec<Theme> = Vec::new();
    for list in v["container"]["json_dict"]["cardlists"].as_array().into_iter().flatten() {
        for cv in list["cardviews"].as_array().into_iter().flatten() {
            let (Some(name), Some(slug)) =
                (cv["name"].as_str(), cv["url"].as_str().and_then(|u| u.strip_prefix("/tags/")))
            else {
                continue;
            };
            if !out.iter().any(|t| t.slug == slug) {
                out.push(Theme {
                    name: name.to_string(),
                    slug: slug.to_string(),
                    num_decks: cv["num_decks"].as_u64().unwrap_or(0),
                });
            }
        }
    }
    out
}

/// EDHREC's most-built commanders of the past two years.
pub fn top_commanders(http: &Http) -> Result<Vec<ListedCommander>> {
    let url = format!("{EDHREC_JSON}/commanders/year.json");
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_COMMANDER_PAGE))?;
    Ok(listed_commanders(&v, &[]))
}

pub fn parse_top_commanders(v: &Value) -> Vec<ListedCommander> {
    listed_commanders(v, &[])
}

// --- salt -----------------------------------------------------------------------------------------

/// EDHREC's 100 saltiest cards with their salt score (0-4 scale), keyed by front-face name.
pub fn top_salt(http: &Http) -> Result<HashMap<String, f64>> {
    let url = format!("{EDHREC_JSON}/top/salt.json");
    let v: Value = http.cached_json(&url, None, Ttl::For(TTL_SALT))?;
    Ok(parse_top_salt(&v))
}

pub fn parse_top_salt(v: &Value) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    for list in v["container"]["json_dict"]["cardlists"].as_array().into_iter().flatten() {
        for cv in list["cardviews"].as_array().into_iter().flatten() {
            if let (Some(n), Some(s)) = (cv["name"].as_str(), cv["salt"].as_f64()) {
                out.insert(n.to_string(), s);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/edhrec/");

    fn read(name: &str) -> String {
        std::fs::read_to_string(format!("{DATA}{name}")).unwrap()
    }

    #[test]
    fn single_commander_deck_page() {
        let d = parse_deck_page(&read("deckpreview_jodah.html"), "8K2SZWMbz80NrhCJmt9DsA").unwrap();
        assert_eq!(d.commanders, vec!["Jodah, the Unifier"]);
        assert_eq!(d.card_count(), 100);
        assert!(d.cards.contains_key("Sol Ring"));
        assert_eq!(d.meta.source_url.as_deref(), Some("https://archidekt.com/decks/24860094"));
        assert_eq!(d.meta.tags, vec!["Legends", "Go Wide", "Good Stuff", "Cascade"]);
        assert!((d.meta.salt.unwrap() - 75.526).abs() < 0.01);
        assert!((d.meta.price.unwrap() - 1350.86).abs() < 0.01);
    }

    #[test]
    fn partner_deck_page() {
        let d = parse_deck_page(&read("deckpreview_partner.html"), "qqdG7wTXY32jPgVRdP-x5g").unwrap();
        assert_eq!(d.commanders, vec!["Kraum, Ludevic's Opus", "Tymna the Weaver"]);
        assert_eq!(d.card_count(), 100);
    }

    #[test]
    fn a_deck_reads_the_same_from_its_kept_deck_object() {
        let page = read_deck_page(&read("deckpreview_jodah.html"), "8K2SZWMbz80NrhCJmt9DsA").unwrap();
        assert!(page.source.len() < 20_000, "{}", page.source.len());
        let again = deck_from_source(&page.source, "8K2SZWMbz80NrhCJmt9DsA").unwrap();
        assert_eq!((again.commanders, again.cards), (page.deck.commanders, page.deck.cards));
        assert_eq!(again.meta.tags, page.deck.meta.tags);
        assert_eq!(again.meta.salt, page.deck.meta.salt);
        assert!(!is_deck_id("../etc/passwd") && is_deck_id("8K2SZWMbz80NrhCJmt9DsA"));
    }

    #[test]
    fn a_deck_link_gives_its_urlhash() {
        let id = Some("8K2SZWMbz80NrhCJmt9DsA");
        for link in [
            "https://edhrec.com/deckpreview/8K2SZWMbz80NrhCJmt9DsA",
            "https://www.edhrec.com/deckpreview/8K2SZWMbz80NrhCJmt9DsA/",
            "http://EDHREC.com/deckpreview/8K2SZWMbz80NrhCJmt9DsA?ref=x#cards",
            "edhrec.com/deckpreview/8K2SZWMbz80NrhCJmt9DsA",
            " 8K2SZWMbz80NrhCJmt9DsA\n",
        ] {
            assert_eq!(deck_id_from_link(link), id, "{link:?} should read as the deck 8K2SZWMbz80NrhCJmt9DsA");
        }
        for not in [
            "mydeck.txt",
            "decks/jodah.txt",
            "https://edhrec.com/commanders/jodah-the-unifier",
            "https://edhrec.com/deckpreview/",
            "https://edhrec.com/deckpreview/../etc/passwd",
            "https://moxfield.com/decks/8K2SZWMbz80NrhCJmt9DsA",
            "8K2SZWMbz80NrhCJmt9Ds",
        ] {
            assert_eq!(deck_id_from_link(not), None, "{not:?} isn't a link to an EDHREC deck");
        }
    }

    #[test]
    fn a_precon_link_gives_its_slug() {
        for link in [
            "https://edhrec.com/precons/klingon-fury",
            "https://edhrec.com/precon/klingon-fury",
            "https://www.edhrec.com/precons/klingon-fury/",
            "http://EDHREC.com/precons/klingon-fury?ref=x#cards",
            "edhrec.com/precons/klingon-fury/kor-cause-of-vengeance",
            " https://edhrec.com/precons/klingon-fury\n",
        ] {
            assert_eq!(
                precon_slug_from_link(link),
                Some("klingon-fury"),
                "{link:?} should read as the precon klingon-fury"
            );
        }
        for not in [
            "klingon-fury",
            "https://edhrec.com/precons",
            "https://edhrec.com/precons/",
            "https://edhrec.com/precon/",
            "https://edhrec.com/precons/../etc/passwd",
            "https://edhrec.com/preconstructed/klingon-fury",
            "https://edhrec.com/deckpreview/8K2SZWMbz80NrhCJmt9DsA",
            "https://moxfield.com/precon/klingon-fury",
        ] {
            assert_eq!(precon_slug_from_link(not), None, "{not:?} isn't a link to an EDHREC precon");
        }
    }

    #[test]
    fn an_average_deck_link_gives_its_commander_and_kind() {
        for (link, want) in [
            ("https://edhrec.com/commanders/tom-bombadil/average-deck", "tom-bombadil"),
            ("https://edhrec.com/commanders/tom-bombadil/bracket-3/average-deck/", "tom-bombadil/bracket-3"),
            (
                "edhrec.com/commanders/tom-bombadil/plus-1-plus-1-counters/average-deck?x",
                "tom-bombadil/plus-1-plus-1-counters",
            ),
            ("https://edhrec.com/average-decks/tom-bombadil", "tom-bombadil"),
            ("https://www.edhrec.com/average-decks/tom-bombadil/budget", "tom-bombadil/budget"),
        ] {
            assert_eq!(average_deck_from_link(link), Some(want), "{link:?} should read as the average deck {want}");
        }
        for not in [
            "https://edhrec.com/commanders/tom-bombadil",
            "https://edhrec.com/commanders/tom-bombadil/budget",
            "https://edhrec.com/commanders/tom-bombadil/budget/bracket-3/average-deck",
            "https://edhrec.com/commanders/../average-deck",
            "https://edhrec.com/average-decks/",
        ] {
            assert_eq!(average_deck_from_link(not), None, "{not:?} isn't a link to an EDHREC average deck");
        }
    }

    #[test]
    fn an_article_link_gives_its_slug() {
        let slug = Some("building-alien-typal-with-karolina-dean-runaway");
        assert_eq!(
            article_slug_from_link("https://edhrec.com/articles/building-alien-typal-with-karolina-dean-runaway/"),
            slug
        );
        assert_eq!(article_slug_from_link("https://edhrec.com/articles/"), None);
        assert_eq!(
            article_slug_from_link("https://edhrec.com/articles/author/someone"),
            None,
            "an author's page has no decklist"
        );
    }

    #[test]
    fn a_precon_lists_its_commander_apart_from_its_cards() {
        let v: Value = serde_json::from_str(
            r#"{"deck": {"commander": ["Worf, Defiant Commander"], "cards": {
                "Land": [["Command Tower", 1, "trc", "521"], ["Mountain", 7, "trc", "530"]],
                "Creature": [["Worf, Defiant Commander", 1, "trc", "4"], ["Blood-Sport Champion", 1, "trc", "58"]]}}}"#,
        )
        .unwrap();
        let deck = parse_precon(&v, "klingon-fury").unwrap();
        assert_eq!(deck.commanders, ["Worf, Defiant Commander"]);
        let cards: Vec<(&str, u32)> = deck.cards.iter().map(|(n, q)| (n.as_str(), *q)).collect();
        assert_eq!(
            cards,
            [("Blood-Sport Champion", 1), ("Command Tower", 1), ("Mountain", 7)],
            "the 99 should have every card at its count, the commander left out"
        );
        assert_eq!(deck.meta.edhrec_url.as_deref(), Some("https://edhrec.com/precons/klingon-fury"));
        assert!(
            parse_precon(&serde_json::json!({"deck": {}}), "x").is_err(),
            "a page without a list should be an error"
        );
    }

    #[test]
    fn the_average_deck_lists_every_card_with_its_count() {
        let v: Value = serde_json::from_str(
            r#"{"header": "Average Deck for Tom Bombadil", "land": 36,
                "deck": {"commander": ["Tom Bombadil"], "cards": {
                    "Artifact": [["Sol Ring", 1]],
                    "Land": [["Command Tower", 1], ["Forest", 4], ["Misty Rainforest", 1]]}}}"#,
        )
        .unwrap();
        let mut deck = parse_average_deck(&v);
        deck.sort();
        let want = [("Command Tower", 1), ("Forest", 4), ("Misty Rainforest", 1), ("Sol Ring", 1)];
        assert_eq!(deck, want.map(|(n, q)| (n.to_string(), q)), "every card of every type, with its count");
        assert!(parse_average_deck(&serde_json::json!({})).is_empty(), "a page without a deck lists nothing");
    }

    #[test]
    fn garbage_page_is_a_clear_error() {
        let err = parse_deck_page("<html>nothing</html>", "x").unwrap_err().to_string();
        assert!(err.contains("format may have changed"), "{err}");
    }

    #[test]
    fn deck_table_rows() {
        let t: DeckTable = serde_json::from_str(&read("decks_jodah_head.json")).unwrap();
        assert_eq!(t.table.len(), 400);
        let r = &t.table[1];
        assert_eq!(r.urlhash, "8K2SZWMbz80NrhCJmt9DsA");
        assert_eq!(r.bracket, Some(Bracket(4)));
        assert!((98..=101).contains(&r.card_count()));
        assert!(t.table.iter().any(|r| r.bracket.is_none()));
    }

    #[test]
    fn a_deck_table_of_owners_declarations_is_noticed_and_one_of_estimates_is_not() {
        let t: DeckTable = serde_json::from_str(&read("decks_jodah_head.json")).unwrap();
        let note = table_brackets_changed(&t.table).expect("the table from before December 14 holds declarations");
        assert!(note.contains("of 400 decks have no bracket"), "the note should say how many: {note}");

        let estimates: Vec<TableRow> =
            (0..400).map(|i| TableRow { bracket: Some(Bracket(2 + (i % 4) as u8)), ..Default::default() }).collect();
        assert_eq!(table_brackets_changed(&estimates), None, "every deck with a bracket, none at B1: estimates");
        assert_eq!(table_brackets_changed(&t.table[..10]), None, "ten rows are too few to tell");
    }

    #[test]
    fn combo_votes_cast_under_other_brackets_are_noticed() {
        let v: Value = serde_json::from_str(&read("combos_jodah.json")).unwrap();
        let mut c = parse_combos_page(&v);
        assert!(c.iter().any(|c| c.early_score), "today's votes ask whether a combo is early");
        assert_eq!(combo_votes_changed(&c), None, "today's votes are what edh-scout expects");

        let mut new_bucket = c.clone();
        new_bucket[1].vote_bracket = Some("5".into());
        let note = combo_votes_changed(&new_bucket).expect("a bucket the Feb 2026 brackets don't have");
        assert!(note.contains("(5)"), "the note should name the bucket: {note}");

        c.iter_mut().for_each(|c| c.early_score = false);
        assert!(combo_votes_changed(&c).is_some(), "votes without the early/late question");
    }

    #[test]
    fn commander_page_synergy() {
        let v: Value = serde_json::from_str(&read("commander_jodah.json")).unwrap();
        let p = parse_commander_page(&v);
        assert_eq!(p.num_decks, 34431);
        let fl = &p.cards["Flowering of the White Tree"];
        assert!(fl.synergy > 0.2 && fl.lift > 5.0);
        assert!(p.cards.len() > 150);
    }

    #[test]
    fn combos_page_votes() {
        let v: Value = serde_json::from_str(&read("combos_jodah.json")).unwrap();
        let c = parse_combos_page(&v);
        assert_eq!(c.len(), 25);
        assert_eq!(c[0].cards, vec!["Najeela, the Blade-Blossom", "Esika, God of the Tree"]);
        assert_eq!(c[1].vote_bracket.as_deref(), Some("4-5"));
    }

    #[test]
    fn theme_and_top_commander_lists() {
        let v: Value = serde_json::from_str(&read("tag_tokens.json")).unwrap();
        let t = parse_theme_commanders(&v);
        assert_eq!(t.len(), 29); // 5 new + 24 top, no duplicates
        assert!(t.iter().any(|c| c.slug == "baylen-the-haymaker" && c.num_decks == 3605));
        let v: Value = serde_json::from_str(&read("commanders_year.json")).unwrap();
        let top = parse_top_commanders(&v);
        assert_eq!(top.len(), 40);
        assert_eq!(top[0].slug, "yshtola-nights-blessed");
    }

    #[test]
    fn card_page_lists_the_commanders_that_play_it() {
        let v: Value = serde_json::from_str(&read("card_the_aetherspark.json")).unwrap();
        let page = parse_card_page(&v);
        let c = &page.commanders;
        assert_eq!(c.len(), 29, "5 new + 24 top commanders, and none of the card lists");
        assert_eq!(c[0].slug, "ekthi-contaminator-priest");
        assert!(
            c.iter().any(|c| c.slug == "cloud-ex-soldier" && c.num_decks == 3421 && c.potential_decks == 34278),
            "num_decks should count the decks with the card, potential_decks those that could play it"
        );
        assert_eq!(page.cutoff, 593, "the 24th top commander's decks with the card; new ones don't count");
        assert!(
            !c.iter().any(|c| c.name == "Swords to Plowshares"),
            "a card from the card lists counted as a commander"
        );
    }

    #[test]
    fn theme_list() {
        let v: Value = serde_json::from_str(&read("tags.json")).unwrap();
        let t = parse_themes(&v);
        assert_eq!(t.len(), 22);
        assert_eq!(t[0], Theme { name: "Tokens".into(), slug: "tokens".into(), num_decks: 208811 });
        assert!(t.iter().any(|t| t.slug == "sagas" && t.name == "Sagas"));
    }

    #[test]
    fn salt_list() {
        let v: Value = serde_json::from_str(&read("top_salt.json")).unwrap();
        let s = parse_top_salt(&v);
        assert_eq!(s.len(), 100);
        assert!(s["Stasis"] > 3.0);
    }
}
