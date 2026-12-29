//! The `scout` pipeline: deck table(s) -> candidate selection -> stored decks right away, new decks
//! fetched in the background -> scored as they arrive, on a thread of their own ([`Feed`]), so the
//! browser only ever folds in finished results.
//!
//! Two shapes: one commander ([`prepare`] + [`Fetcher::spawn`]), or a search across commanders
//! picked by card-type filters ([`Fetcher::spawn_search`]), where the deck tables themselves load
//! in the background too.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::IsTerminal;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use edh_brackets::System;
use edh_data::cards::CardDb;
use edh_data::combos::ComboDb;
use edh_data::deck::{Bracket, Deck};
use edh_data::edhrec::{self, CommanderPage, EdhrecCombo, ListedCommander, TableRow};
use edh_data::http::{HostBlocked, Http, OfflineMiss};
use edh_data::progress::Progress;
use edh_data::tags::Tags;
use edh_data::text::commander_slug;
use edh_store::{DeckStore, StoredScore};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use rayon::prelude::*;

use crate::analysis::{
    self, Analysis, Context, LAND_BASE_MAX_DECKS, LAND_BASE_MIN_DECKS, LandBase, LandChoice, LandSource, Score,
    analyze, synergy_source,
};
use crate::filters::{self, CardFilter, CompiledFilter, Matched, merge_candidates};
use crate::package::{Candidate, PackageSeed};
use crate::plan::{EXPAND_BY, FetchRule, Scanned, SearchPlan};
use crate::rank::Ranked;
use crate::select::{Ceiling, SelectOptions, select};
use crate::templates::Templates;
use edh_data::mana::ColorSet;
use edh_data::precons::PreconDb;

/// Per-commander side data: synergy and combo votes. Each piece is optional — a failure costs
/// that signal, not the run.
#[derive(Default)]
pub struct CommanderSources {
    pub page: Option<CommanderPage>,
    pub combos: Vec<EdhrecCombo>,
    /// EDHREC's average deck (or expensive average deck), for its lands: loaded only when
    /// `Power*` goes by it (see [`LandChoice::wants_average_deck`]).
    pub average_deck: Option<Vec<(String, u32)>>,
}

fn warn(http: &Http, what: &str, e: anyhow::Error) {
    if e.downcast_ref::<OfflineMiss>().is_none() {
        http.notice(format!("note: couldn't load {what} ({e:#}); continuing without it"));
    }
}

/// A note that EDHREC changed how it fills in brackets, once a run: a search across commanders
/// would otherwise repeat it for each.
fn watch_note(http: &Http, note: String) {
    static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    // The counts differ per commander; what changed is the note's first words.
    let key: String = note.split(':').next().unwrap_or(&note).to_string();
    if !seen.contains(&key) {
        seen.push(key);
        http.notice(format!("note: {note} See TODO.md (EDHREC brackets)."));
    }
}

/// A commander's deck table, with a note if its brackets no longer look like EDHREC's estimates.
fn watched_deck_table(http: &Http, slug: &str) -> Result<edhrec::DeckTable> {
    let table = edhrec::deck_table(http, slug)?;
    if let Some(note) = edhrec::table_brackets_changed(&table.table) {
        watch_note(http, note);
    }
    Ok(table)
}

/// Are a commander's side data in the disk cache, so [`load_commander_sources`] makes no request?
/// (Unless they've grown stale, after a week.)
fn sources_cached(http: &Http, slug: &str, store: &DeckStore, lands: LandChoice) -> bool {
    let average = || {
        let stored = store.db().count_for(slug).unwrap_or(0);
        !lands.wants_average_deck(stored) || http.is_cached(&edhrec::average_deck_url(&lands.average_deck_path(slug)))
    };
    http.offline()
        || (http.is_cached(&edhrec::commander_page_url(slug))
            && http.is_cached(&edhrec::combos_page_url(slug))
            && average())
}

/// Synergy and combo votes for one commander (2 requests, cached for a week), and EDHREC's average
/// deck when `lands` needs it (1 more; see [`LandChoice::wants_average_deck`]).
pub fn load_commander_sources(
    http: &Http,
    slug: &str,
    store: Option<&DeckStore>,
    lands: LandChoice,
) -> CommanderSources {
    let mut s = CommanderSources::default();
    let stored = store.and_then(|st| st.db().count_for(slug).ok()).unwrap_or(0);
    if lands.wants_average_deck(stored) {
        let what = match lands {
            LandChoice::Expensive => "EDHREC's expensive average deck",
            _ => "EDHREC's average deck",
        };
        match edhrec::average_deck(http, &lands.average_deck_path(slug)) {
            Ok(d) => s.average_deck = Some(d),
            Err(e) => warn(http, what, e),
        }
    }
    match edhrec::commander_page(http, slug) {
        Ok(p) => s.page = Some(p),
        Err(e) => warn(http, "EDHREC synergy data", e),
    }
    match edhrec::combos_page(http, slug) {
        Ok(c) => {
            if let Some(note) = edhrec::combo_votes_changed(&c) {
                watch_note(http, note);
            }
            s.combos = c
        }
        Err(e) => warn(http, "EDHREC combo votes", e),
    }
    s
}

/// EDHREC's top-salt list (1 request, cached for two weeks).
pub fn load_salt(http: &Http) -> HashMap<String, f64> {
    edhrec::top_salt(http).unwrap_or_else(|e| {
        warn(http, "EDHREC's salt list", e);
        HashMap::new()
    })
}

#[derive(Clone, Debug, Default)]
pub struct PoolStats {
    pub listed: usize,
    pub eligible: usize,
    /// Decks read from the deck store (no request).
    pub cached: usize,
    /// Decks queued for fetching this run.
    pub queued: usize,
    pub fetched: usize,
    pub failed: usize,
    /// Decks (stored or fetched) left out because a `-T` card filter rejected them.
    pub unmatched: usize,
    /// Stored decks still being scored in the background (after a `sync`, or never scored).
    pub scoring: usize,
    /// Searching across commanders: deck tables to scan, and scanned so far.
    pub commanders_total: usize,
    pub commanders_scanned: usize,
    /// Looking in the deck database for a package's decks: commanders done, of how many.
    pub stored_lookup: Option<(usize, usize)>,
    /// Getting a search across commanders ready, until it is: what it's doing.
    pub preparing: Option<String>,
    pub ceiling: Option<Ceiling>,
    /// Why fetching stopped before the budget was used up, if it did.
    pub stopped: Option<String>,
}

impl PoolStats {
    /// "34431 on EDHREC, 23804 eligible, 57 reused, 12 fetched"
    pub fn summary(&self) -> String {
        let mut s = String::new();
        if self.commanders_total > 0 {
            s += &format!("{} commanders, ", self.commanders_scanned);
        }
        s += &format!("{} on EDHREC, {} eligible", self.listed, self.eligible);
        if self.cached > 0 {
            s += &format!(", {} reused", self.cached);
        }
        if self.fetched > 0 {
            s += &format!(", {} fetched", self.fetched);
        }
        if self.failed > 0 {
            s += &format!(", {} failed", self.failed);
        }
        if self.unmatched > 0 {
            s += &format!(", {} didn't match", self.unmatched);
        }
        s
    }

    /// Still scanning deck tables (searching across commanders)?
    pub fn scanning(&self) -> bool {
        self.commanders_scanned < self.commanders_total
    }
}

pub struct ScoutOptions {
    pub commanders: Vec<String>,
    pub slug: String,
    pub select: SelectOptions,
    /// What `Power*` prices lands against, and so whether EDHREC's average deck is loaded.
    pub lands: LandChoice,
}

/// The quick part of a single-commander scout: everything except fetching new decks.
pub struct Prepared {
    /// Decks already in the deck store, ready to analyse.
    pub decks: Vec<Deck>,
    pub sources: CommanderSources,
    pub stats: PoolStats,
    /// Decks to fetch, in priority order (empty when offline).
    pub to_fetch: Vec<TableRow>,
    /// The remaining eligible decks past the budget, continuing that order (empty when offline).
    pub more: Vec<TableRow>,
}

/// Attach what the deck table knows to a fetched deck.
fn finish_deck(mut deck: Deck, row: &TableRow, commanders: &[String]) -> Deck {
    deck.meta.edhrec_bracket = row.bracket;
    deck.meta.price = deck.meta.price.or(Some(row.price));
    deck.meta.salt = deck.meta.salt.or(Some(row.salt));
    if deck.commanders.is_empty() {
        deck.commanders = commanders.to_vec();
    }
    deck
}

/// A deck `check` fetched on its own, with what the commander's deck table knows about it (the
/// bracket its owner declared, price and salt), as a scouted deck has: 1 request, cached for days,
/// and usually cached already after a `scout`. Unchanged when the table can't be loaded or doesn't
/// list the deck.
pub fn with_table_row(http: &Http, slug: &str, deck: Deck) -> Deck {
    let table = match edhrec::deck_table(http, slug) {
        Ok(t) => t,
        Err(e) => {
            warn(http, "EDHREC's deck table, which says what bracket the owner declared", e);
            return deck;
        }
    };
    match table.table.iter().find(|r| r.urlhash == deck.id) {
        Some(row) => finish_deck(deck, row, &[]),
        None => deck,
    }
}

/// These table rows' decks from the deck database (one query), with what the table knows added.
fn stored_decks(store: &DeckStore, rows: &[&TableRow], commanders: &[String]) -> Result<Vec<Deck>> {
    let ids: Vec<&str> = rows.iter().map(|r| r.urlhash.as_str()).collect();
    let found = store.get_many(&ids)?;
    Ok(found.into_iter().zip(rows).filter_map(|(d, row)| d.map(|d| finish_deck(d, row, commanders))).collect())
}

/// Deck table, candidate selection, side pages and stored decks: a handful of (cached) requests.
pub fn prepare(http: &Http, store: &DeckStore, opts: &ScoutOptions, progress: &dyn Progress) -> Result<Prepared> {
    progress.step(&format!("loading EDHREC's deck table for {}", opts.slug));
    let table = watched_deck_table(http, &opts.slug)?;
    let sel = select(&table.table, &opts.select, |h| store.contains(h));
    let mut stats = PoolStats { listed: sel.total, eligible: sel.eligible, ceiling: sel.ceiling, ..Default::default() };
    progress.step("loading EDHREC's synergy and combo votes");
    let sources = load_commander_sources(http, &opts.slug, Some(store), opts.lands);
    progress.step(&format!("reading {} stored decks", sel.cached.len()));
    let decks = stored_decks(store, &sel.cached, &opts.commanders)?;
    stats.failed += sel.cached.len() - decks.len();
    stats.cached = decks.len();
    let (to_fetch, more): (Vec<TableRow>, Vec<TableRow>) = if http.offline() {
        Default::default()
    } else {
        (sel.to_fetch.into_iter().cloned().collect(), sel.more.into_iter().cloned().collect())
    };
    stats.queued = to_fetch.len();
    Ok(Prepared { decks, sources, stats, to_fetch, more })
}

/// How a search across commanders goes about it, besides which decks are eligible.
#[derive(Clone, Copy, Debug)]
pub struct SearchOptions {
    /// Commanders to scan first; the rest of the candidates wait in reserve.
    pub scan: usize,
    /// Decks failing the card filters, none passing, before a commander counts as a miss.
    pub miss_after: usize,
    /// Decks fetched between one widening and the next; 0 never widens.
    pub widen_every: usize,
    /// Carry on past the fetch budget until every eligible deck is fetched (or the fetcher is
    /// dropped): the browser's `keep_fetching`.
    pub keep_going: bool,
    /// What `Power*` prices lands against, and so whether EDHREC's average deck is loaded.
    pub lands: LandChoice,
    /// How the plan picks the commander to fetch from next.
    pub rule: FetchRule,
}

/// The commanders a search across commanders goes through: those EDHREC's card pages list for its
/// packages, and the theme and rules-text ones (`suggested`, in their order), merged by
/// [`merge_candidates`]. The search orders the card pages' commanders itself, once it has read the
/// likeliest ones' own pages ([`PackageSeed::candidates`]: up to [`crate::package::REFINE`]
/// requests, cached for a week), so the browser needn't wait for them.
#[derive(Debug, Default)]
pub struct SearchCandidates {
    pub seed: PackageSeed,
    pub suggested: Vec<ListedCommander>,
}

impl SearchCandidates {
    /// In the order to scan them; `own` loads a commander's own page (`|_| None` orders them by
    /// the card pages alone).
    pub fn ordered(&self, own: impl FnMut(&ListedCommander) -> Option<CommanderPage>) -> Vec<Candidate> {
        merge_candidates(&self.seed.candidates(own), &self.suggested, usize::MAX)
    }
}

pub enum FetchEvent {
    Deck(Box<Deck>),
    /// A deck already on disk (no request was made for it).
    StoredDeck(Box<Deck>),
    /// Side data for a commander; always sent before that commander's first deck.
    Commander {
        slug: String,
        sources: Box<CommanderSources>,
    },
    /// A deck table was scanned (searching across commanders).
    Table {
        /// The commander's slug; empty when its table couldn't be loaded.
        slug: String,
        listed: usize,
        eligible: usize,
    },
    /// This many decks are now queued for fetching.
    Queued(usize),
    /// The deck database's decks for a package: this many commanders' passed on, of how many (see
    /// [`StoredLookup`]).
    Looked {
        done: usize,
        of: usize,
    },
    /// Searching across commanders: this many more tables to scan (too few had matching decks,
    /// or the deck database found more commanders).
    Expanded(usize),
    /// Getting a search across commanders ready: what it's doing.
    Step(String),
    /// Something worth saying that isn't a deck failing (a theme that wouldn't load).
    Note(String),
    /// A search across commanders is ready: its first line, and how many tables it scans first.
    Searching {
        note: String,
        commanders: usize,
    },
    Failed {
        what: String,
        error: String,
    },
    /// The host asked us to back off; nothing more will be fetched this run.
    Stopped(String),
    Done,
}

/// Works on a background thread, strictly one request at a time (the shared [`Http`] enforces
/// pacing). Dropping it stops the thread before its next request.
pub struct Fetcher {
    rx: Receiver<FetchEvent>,
    cancel: Arc<AtomicBool>,
    /// Where [`Fetcher::report`] tells the worker how its decks did against the card filters.
    outcomes: Sender<(String, bool)>,
}

/// What a worker thread gets: where to send events, whether to stop, and how the decks it sent
/// did against the card filters (deck id, passed), as they're scored.
struct Worker {
    tx: Sender<FetchEvent>,
    stop: Arc<AtomicBool>,
    outcomes: Receiver<(String, bool)>,
}

impl Worker {
    /// Send an event; false once the receiver is gone or we were asked to stop.
    fn send(&self, e: FetchEvent) -> bool {
        !self.stop.load(Ordering::Relaxed) && self.tx.send(e).is_ok()
    }

    /// Fetch one deck and report it. Returns false when the worker should stop.
    fn fetch(&self, http: &Http, store: &DeckStore, row: &TableRow, commanders: &[String]) -> bool {
        if self.stop.load(Ordering::Relaxed) {
            return false;
        }
        match store.fetch(http, &row.urlhash) {
            Ok(d) => self.send(FetchEvent::Deck(Box::new(finish_deck(d, row, commanders)))),
            Err(e) if e.downcast_ref::<HostBlocked>().is_some() => {
                self.send(FetchEvent::Stopped(e.to_string()));
                false
            }
            Err(e) => self.send(FetchEvent::Failed { what: row.urlhash.clone(), error: format!("{e:#}") }),
        }
    }
}

impl Fetcher {
    fn start(work: impl FnOnce(&Worker) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let (outcomes, outcomes_rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = Worker { tx, stop: cancel.clone(), outcomes: outcomes_rx };
        std::thread::spawn(move || {
            work(&worker);
            let _ = worker.tx.send(FetchEvent::Done);
        });
        Self { rx, cancel, outcomes }
    }

    /// Tell the worker whether the deck it sent with this id passed the card filters.
    pub fn report(&self, id: &str, passed: bool) {
        let _ = self.outcomes.send((id.to_string(), passed));
    }

    /// Fetch these decks of one commander.
    pub fn spawn(http: Arc<Http>, store: DeckStore, rows: Vec<TableRow>, commanders: Vec<String>) -> Self {
        Self::start(move |w| {
            for row in &rows {
                if !w.fetch(&http, &store, row, &commanders) {
                    return;
                }
            }
        })
    }

    /// Search across commanders: get the candidates ready ([`SearchPrep`]), then scan the first
    /// `how.scan` one's deck tables (stored decks show up right away) and spend the fetch budget
    /// across the commanders with matching decks, by how their decks do (see [`crate::plan`]).
    /// When too few have matching decks, scan more of the rest, a few at a time.
    ///
    /// With a package of named cards (`stored`), the deck database is searched from the start, on
    /// a thread of its own: its decks show up as soon as their commander's side data is in (at
    /// once when that's cached, else one commander's between each two of the search's requests),
    /// and its commanders compete for the scan with the others, by EDHREC's estimate (see
    /// [`Queue`]).
    pub fn spawn_search(
        http: Arc<Http>,
        store: DeckStore,
        prep: SearchPrep,
        opts: SelectOptions,
        how: SearchOptions,
        stored: Option<StoredLookup>,
    ) -> Self {
        Self::start(move |w| search(w, &http, &store, prep, &opts, how, stored))
    }

    /// Pass on decks already in the deck store, grouped by commander (its slug first): each
    /// commander's side data is loaded first (2 requests, cached for a week), so the decks show up
    /// as soon as their own commander's data is in rather than after every commander's.
    pub fn spawn_stored(
        http: Arc<Http>,
        store: DeckStore,
        lands: LandChoice,
        groups: Vec<(String, Vec<Deck>)>,
    ) -> Self {
        Self::start(move |w| {
            for (slug, decks) in groups {
                let sources = load_commander_sources(&http, &slug, Some(&store), lands);
                let ok = w.send(FetchEvent::Table { slug: slug.clone(), listed: 0, eligible: decks.len() })
                    && w.send(FetchEvent::Commander { slug, sources: Box::new(sources) })
                    && decks.into_iter().all(|d| w.send(FetchEvent::StoredDeck(Box::new(d))));
                if !ok {
                    return;
                }
            }
        })
    }

    /// The next event if one is waiting.
    pub fn try_next(&self) -> Option<FetchEvent> {
        self.rx.try_recv().ok()
    }

    /// Wait for the next event; `None` once the thread is gone.
    pub fn next(&self) -> Option<FetchEvent> {
        self.rx.recv().ok()
    }
}

impl Drop for Fetcher {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The kind a card counts as in a deck's type counts, as EDHREC's deck table counts them: each
/// card once, a creature before anything else it is, then a land (an artifact land is a land), and
/// so on. Close to the table's, not checked against it card by card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Creature,
    Land,
    Planeswalker,
    Battle,
    Instant,
    Sorcery,
    Artifact,
    Enchantment,
}

/// A search's look in the deck database for the decks that play enough of a package of named
/// cards (see [`edh_store::DeckDb::with_cards`]), on a thread of its own beside the search's
/// requests (see [`Fetcher::spawn_search`]): they show commander by commander.
pub struct StoredLookup {
    cards: Vec<String>,
    min: u32,
    /// Every card's kind by name (and front face), for the decks' type counts.
    kinds: HashMap<String, Kind>,
}

impl StoredLookup {
    pub fn new(cards: Vec<String>, min: u32, db: &CardDb) -> Self {
        let mut kinds = HashMap::new();
        for card in &db.cards {
            let t = card.type_line.split(" // ").next().unwrap_or(&card.type_line);
            let kind = [
                ("Creature", Kind::Creature),
                ("Land", Kind::Land),
                ("Planeswalker", Kind::Planeswalker),
                ("Battle", Kind::Battle),
                ("Instant", Kind::Instant),
                ("Sorcery", Kind::Sorcery),
                ("Artifact", Kind::Artifact),
                ("Enchantment", Kind::Enchantment),
            ]
            .into_iter()
            .find(|(word, _)| t.contains(word))
            .map(|(_, k)| k);
            if let Some(kind) = kind {
                kinds.insert(card.name.clone(), kind);
                kinds.entry(edh_data::text::front_face(&card.name).to_string()).or_insert(kind);
            }
        }
        Self { cards, min, kinds }
    }

    /// A stored deck as a row of its commander's deck table would describe it, for the search's
    /// limits ([`select`]): its type counts from the card database, the price, salt, date and
    /// tags it was stored with. Not its bracket, which only the table has.
    fn row(&self, deck: &Deck) -> TableRow {
        let mut row = TableRow {
            urlhash: deck.id.clone(),
            savedate: deck.meta.savedate.clone().unwrap_or_default(),
            price: deck.meta.price.unwrap_or(0.0),
            salt: deck.meta.salt.unwrap_or(0.0),
            tags: deck.meta.tags.clone(),
            ..Default::default()
        };
        for (name, qty, _) in deck.entries() {
            let kind = self.kinds.get(name).or_else(|| self.kinds.get(edh_data::text::front_face(name)));
            let count = match kind {
                Some(Kind::Creature) => &mut row.creature,
                Some(Kind::Land) => &mut row.land,
                Some(Kind::Planeswalker) => &mut row.planeswalker,
                Some(Kind::Battle) => &mut row.battle,
                Some(Kind::Instant) => &mut row.instant,
                Some(Kind::Sorcery) => &mut row.sorcery,
                Some(Kind::Artifact) => &mut row.artifact,
                Some(Kind::Enchantment) => &mut row.enchantment,
                None => continue,
            };
            *count += qty;
        }
        row
    }
}

/// Where a worker's events go, and whether to stop: what a thread helping it needs.
#[derive(Clone)]
struct Sink {
    tx: Sender<FetchEvent>,
    stop: Arc<AtomicBool>,
}

impl Sink {
    /// Send an event; false once the receiver is gone or we were asked to stop.
    fn send(&self, e: FetchEvent) -> bool {
        !self.stop.load(Ordering::Relaxed) && self.tx.send(e).is_ok()
    }
}

/// One commander's stored decks, as the deck database's look found them.
struct Found {
    /// Named as its decks name it; `num_decks` is how many it found.
    commander: ListedCommander,
    decks: Vec<Deck>,
    /// Its side data, when that was cached (so loading it took no request).
    sources: Option<CommanderSources>,
}

/// Look in the deck database for the decks that play enough of a package (see [`StoredLookup`])
/// and pass the search's limits, and hand them to `found` commander by commander, those with the
/// most first, newest first within each. Progress and failures go straight to `sink`. False once
/// the worker should stop.
fn look_up_stored(
    sink: &Sink,
    store: &DeckStore,
    lookup: &StoredLookup,
    opts: &SelectOptions,
    found: &mut dyn FnMut(String, Vec<Deck>) -> bool,
) -> bool {
    let ids = match store.db().with_cards(&lookup.cards, lookup.min) {
        Ok(ids) => ids,
        Err(e) => {
            return sink.send(FetchEvent::Failed { what: "the deck database's decks".into(), error: format!("{e:#}") });
        }
    };
    // By commander, newest first within each; the commanders with the most decks first.
    let mut by_slug: Vec<(String, Vec<String>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (id, slug) in ids {
        let i = *at.entry(slug.clone()).or_insert_with(|| {
            by_slug.push((slug, Vec::new()));
            by_slug.len() - 1
        });
        by_slug[i].1.push(id);
    }
    by_slug.sort_by_key(|(_, ids)| std::cmp::Reverse(ids.len()));
    let of = by_slug.len();
    for (done, (slug, ids)) in by_slug.into_iter().enumerate() {
        if !sink.send(FetchEvent::Looked { done, of }) {
            return false;
        }
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let decks: Vec<Deck> = match store.get_many(&refs) {
            Ok(decks) => decks.into_iter().flatten().collect(),
            Err(e) => {
                if !sink.send(FetchEvent::Failed { what: format!("{slug}'s stored decks"), error: format!("{e:#}") }) {
                    return false;
                }
                continue;
            }
        };
        // Every row counts as stored, so all that pass the limits come back as `cached`.
        let rows: Vec<TableRow> = decks.iter().map(|d| lookup.row(d)).collect();
        let passed: HashSet<&str> = select(&rows, opts, |_| true).cached.iter().map(|r| r.urlhash.as_str()).collect();
        let decks: Vec<Deck> = decks.into_iter().filter(|d| passed.contains(d.id.as_str())).collect();
        if !decks.is_empty() && !found(slug, decks) {
            return false;
        }
    }
    sink.send(FetchEvent::Looked { done: of, of })
}

/// Run [`look_up_stored`] on a thread of its own, from the moment the search starts: the SQL
/// scan and reading the decks needn't wait for any request. Each commander comes with its side
/// data when that's cached (reading the cache takes no turn at the network).
fn spawn_lookup(
    sink: Sink,
    http: Arc<Http>,
    store: DeckStore,
    lookup: StoredLookup,
    opts: SelectOptions,
    lands: LandChoice,
) -> Receiver<Found> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        look_up_stored(&sink, &store, &lookup, &opts, &mut |slug, decks| {
            let sources = sources_cached(&http, &slug, &store, lands)
                .then(|| load_commander_sources(&http, &slug, Some(&store), lands));
            let name = decks.first().map(|d| d.commanders.join(" + ")).unwrap_or_else(|| slug.clone());
            let commander = ListedCommander { name, slug, num_decks: decks.len() as u64, potential_decks: 0 };
            tx.send(Found { commander, decks, sources }).is_ok()
        });
    });
    rx
}

/// The candidates not scanned yet, in the order to scan them, as [`merge_candidates`] orders
/// them: those both on the card pages and suggested (themes, rules text) first, then the card
/// pages' (likeliest first) and the suggested ones in turn. A commander the deck database's look
/// finds joins the card pages' at the estimate EDHREC's pages give it, as they got theirs: it
/// takes the place of a less likely one, and has no say from its stored decks.
#[derive(Default)]
struct Queue {
    /// Each with its prior, likeliest first.
    playing: Vec<Candidate>,
    /// In their own order.
    suggested: VecDeque<ListedCommander>,
    /// Whether the suggested list has the next turn (the card pages' go first).
    suggested_next: bool,
}

impl Queue {
    fn new(playing: Vec<Candidate>, suggested: impl IntoIterator<Item = ListedCommander>) -> Self {
        Self { playing, suggested: suggested.into_iter().collect(), suggested_next: false }
    }

    fn len(&self) -> usize {
        let both = self.playing.iter().filter(|c| self.suggests(&c.commander.slug)).count();
        self.playing.len() + self.suggested.len() - both
    }

    fn suggests(&self, slug: &str) -> bool {
        self.suggested.iter().any(|s| s.slug == slug)
    }

    fn contains(&self, slug: &str) -> bool {
        self.suggests(slug) || self.playing.iter().any(|c| c.commander.slug == slug)
    }

    /// One more with a prior, in its place among the card pages' (unless it's there already).
    fn insert(&mut self, c: Candidate) {
        if self.playing.iter().any(|p| p.commander.slug == c.commander.slug) {
            return;
        }
        let prior = c.prior.unwrap_or(0.0);
        let at = self.playing.iter().position(|p| p.prior.unwrap_or(0.0) < prior).unwrap_or(self.playing.len());
        self.playing.insert(at, c);
    }

    /// The next to scan.
    fn pop(&mut self) -> Option<Candidate> {
        if let Some(i) = self.playing.iter().position(|c| self.suggests(&c.commander.slug)) {
            let c = self.playing.remove(i);
            self.suggested.retain(|s| s.slug != c.commander.slug);
            return Some(c);
        }
        let suggested = (self.suggested_next && !self.suggested.is_empty()) || self.playing.is_empty();
        self.suggested_next = !suggested;
        if suggested {
            self.suggested.pop_front().map(|commander| Candidate { commander, prior: None })
        } else {
            Some(self.playing.remove(0))
        }
    }
}

/// Which planned commander each deck passed on belongs to, for the outcomes the browser sends
/// back. A commander's stored decks are judged as its deck table lists them, matching or not: the
/// decks the deck database's look sends, which all play the package, would make it look likelier
/// than it is. An outcome heard before its commander is scanned waits for it.
#[derive(Default)]
struct Owners {
    /// Deck id: the commander's index in the plan.
    of: HashMap<String, usize>,
    /// Outcomes of decks no planned commander owns (yet).
    early: HashMap<String, bool>,
}

impl Owners {
    /// The deck is commander `i`'s; an outcome it had already is judged.
    fn own(&mut self, id: &str, i: usize, plan: &mut SearchPlan) {
        if let Some(passed) = self.early.remove(id) {
            plan.judge(i, passed);
        }
        self.of.insert(id.to_string(), i);
    }

    fn outcome(&mut self, id: String, passed: bool, plan: &mut SearchPlan) {
        match self.of.get(&id) {
            Some(&i) => plan.judge(i, passed),
            None => {
                self.early.insert(id, passed);
            }
        }
    }
}

/// What a search across commanders gets ready on its own thread before it scans, from EDHREC (a
/// request each, cached for a week), so the browser opens at once, on the stored decks.
pub struct SearchPrep {
    /// EDHREC themes the deck-table filters stand for (`artifacts`, `spellslinger`).
    pub themes: Vec<String>,
    /// The card filters that want many of something: EDHREC's theme list is loaded for themes
    /// named after their words (none: it isn't loaded).
    pub theme_words: Vec<CardFilter>,
    /// What the card filters count, as rules text, and the single commanders whose own text
    /// mentions it, most popular first (free, from the card database).
    pub mentions: Vec<String>,
    pub mentioning: Vec<ListedCommander>,
    /// The packages of named cards; their cards' pages load on the search's thread.
    pub seed: PackageSeed,
    /// What the search is after, as its first line says it: "decks with …, bracket 2-3".
    pub wanted: String,
}

/// The cards whose pages gave candidates, as the search's first line names them: all of a few,
/// or how many.
fn playing_what(cards: &[&str]) -> String {
    match cards {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] if cards.len() <= 3 => format!("{} or {last}", rest.join(", ")),
        _ => format!("some of the {} cards", cards.len()),
    }
}

/// A search across commanders on its worker thread: what it has passed on, the plan, the
/// candidates still to scan, and what the deck database's look has found so far.
struct Search<'s> {
    w: &'s Worker,
    http: &'s Http,
    store: &'s DeckStore,
    opts: &'s SelectOptions,
    lands: LandChoice,
    /// Commanders whose side data went out.
    with_sources: HashSet<String>,
    /// Decks passed on.
    sent: HashSet<String>,
    /// What the deck database's look finds, as it finds it; `None` without one, or once it's done.
    found: Option<Receiver<Found>>,
    /// Commanders it found whose side data takes requests, and their decks: one commander's go
    /// out between each two of the search's own requests.
    waiting: VecDeque<(String, Vec<Deck>)>,
    /// Commanders it found, most matching decks first, to estimate and queue.
    unranked: VecDeque<ListedCommander>,
    /// Own pages left to read for those no card page lists (see [`crate::package::REFINE`]).
    pages_left: usize,
    /// What EDHREC's card pages say, for their estimates; and the candidates still to scan, once
    /// the search is ready.
    seed: PackageSeed,
    queue: Option<Queue>,
    /// Commanders whose deck table was scanned.
    scanned: HashSet<String>,
    owners: Owners,
    plan: SearchPlan,
    /// Per planned commander: its slug and the decks still to fetch.
    queues: Vec<(String, VecDeque<TableRow>)>,
}

impl Search<'_> {
    fn stopped(&self) -> bool {
        self.w.stop.load(Ordering::Relaxed)
    }

    /// Send `slug`'s side data, once, loading it first (2 requests unless cached). False once the
    /// worker should stop.
    fn ensure_sources(&mut self, slug: &str) -> bool {
        if self.with_sources.insert(slug.to_string()) {
            let sources = load_commander_sources(self.http, slug, Some(self.store), self.lands);
            return self.w.send(FetchEvent::Commander { slug: slug.to_string(), sources: Box::new(sources) });
        }
        true
    }

    /// Pass on stored decks, each once, their commander's side data first.
    fn send_stored(&mut self, slug: &str, decks: Vec<Deck>) -> bool {
        if !self.ensure_sources(slug) {
            return false;
        }
        for d in decks {
            if self.sent.insert(d.id.clone()) && !self.w.send(FetchEvent::StoredDeck(Box::new(d))) {
                return false;
            }
        }
        true
    }

    fn take_outcomes(&mut self) {
        while let Ok((id, passed)) = self.w.outcomes.try_recv() {
            self.owners.outcome(id, passed, &mut self.plan);
        }
    }

    /// Take in what the deck database's look found since last time (all it will find, with
    /// `wait`): decks whose commander's side data is in or cached go out now, the others wait,
    /// and the commanders wait to be estimated.
    fn take_found(&mut self, wait: bool) -> bool {
        while let Some(rx) = &self.found {
            // Err(true): the look is done.
            let next = if wait {
                rx.recv().map_err(|_| true)
            } else {
                rx.try_recv().map_err(|e| e == mpsc::TryRecvError::Disconnected)
            };
            let Found { commander, decks, sources } = match next {
                Ok(f) => f,
                Err(done) => {
                    if done {
                        self.found = None;
                    }
                    break;
                }
            };
            let slug = commander.slug.clone();
            if let Some(sources) = sources
                && self.with_sources.insert(slug.clone())
                && !self.w.send(FetchEvent::Commander { slug: slug.clone(), sources: Box::new(sources) })
            {
                return false;
            }
            if self.with_sources.contains(&slug) {
                if !self.send_stored(&slug, decks) {
                    return false;
                }
            } else {
                self.waiting.push_back((slug, decks));
            }
            self.unranked.push_back(commander);
        }
        true
    }

    /// Estimate the commanders the look found as the card pages' commanders were, and queue
    /// them: one the card pages list is queued already, one they don't is estimated from its own
    /// page. At most one request (the cached pages cost none). False once the worker should stop.
    fn rank_found(&mut self) -> bool {
        let Some(queue) = &mut self.queue else { return true };
        while let Some(c) = self.unranked.pop_front() {
            if self.scanned.contains(&c.slug) || queue.contains(&c.slug) || self.seed.lists(&c.slug) {
                continue;
            }
            let url = edhrec::commander_page_url(&c.slug);
            let cached = self.http.is_cached(&url);
            let page = if cached || self.pages_left > 0 {
                if !cached {
                    self.pages_left -= 1;
                    if !self.w.send(FetchEvent::Step(format!("reading {}'s page", c.name))) {
                        return false;
                    }
                }
                edhrec::commander_page(self.http, &c.slug).ok()
            } else {
                None
            };
            queue.insert(self.seed.candidate_for(&c, page.as_ref()));
            if !cached {
                break;
            }
        }
        !self.stopped()
    }

    /// Between two of the search's own requests: take in how decks did and what the deck
    /// database's look found, pass on the stored decks whose commander's side data has come in
    /// since, and one more commander's, loading its side data (a request of its own); and queue
    /// what the look found. False once the worker should stop.
    fn between(&mut self) -> bool {
        self.take_outcomes();
        if !self.take_found(false) {
            return false;
        }
        let (ready, rest): (VecDeque<_>, VecDeque<_>) =
            std::mem::take(&mut self.waiting).into_iter().partition(|(slug, _)| self.with_sources.contains(slug));
        self.waiting = rest;
        for (slug, decks) in ready {
            if !self.send_stored(&slug, decks) {
                return false;
            }
        }
        if let Some((slug, decks)) = self.waiting.pop_front()
            && !self.send_stored(&slug, decks)
        {
            return false;
        }
        self.rank_found()
    }

    /// Load something from EDHREC for getting ready, saying so; a failure is noted and leaves
    /// `None`.
    fn load<T>(&mut self, what: &str, get: impl FnOnce(&Http) -> Result<T>) -> Option<Option<T>> {
        if !self.between() || !self.w.send(FetchEvent::Step(format!("loading {what}"))) {
            return None;
        }
        match get(self.http) {
            Ok(v) => Some(Some(v)),
            Err(e) => self.w.send(FetchEvent::Note(format!("couldn't load {what} ({e:#})"))).then_some(None),
        }
    }

    /// Get the search ready (see [`SearchPrep`]): the candidates, what the search's first line
    /// says they are, and whether a package's card pages gave any. `None` once the worker should
    /// stop.
    fn ready(&mut self, prep: SearchPrep, how: &SearchOptions) -> Option<(SearchCandidates, String, bool)> {
        let SearchPrep { mut themes, theme_words, mentions, mentioning, mut seed, wanted: _ } = prep;
        if !theme_words.is_empty()
            && let Some(known) = self.load("EDHREC's theme list", edhrec::themes)?
        {
            for t in filters::card_themes(&theme_words, &known) {
                if !themes.contains(&t) {
                    themes.push(t);
                }
            }
        }
        let mut suggested: Vec<ListedCommander> = Vec::new();
        for theme in &themes {
            if let Some(list) =
                self.load(&format!("EDHREC's '{theme}' theme"), |h| edhrec::theme_commanders(h, theme))?
            {
                suggested.extend(list);
            }
        }
        let mut seen = HashSet::new();
        suggested.retain(|c| seen.insert(c.slug.clone()));
        suggested.sort_by_key(|c| std::cmp::Reverse(c.num_decks));
        let themed: HashSet<String> = seen.clone();
        // Then commanders whose own text mentions what the card filters count: they fill the
        // slots the themes leave, and stand in for the most-built fallback.
        suggested.extend(mentioning.into_iter().filter(|c| seen.insert(c.slug.clone())));
        // EDHREC's page for each package card lists the commanders that play it.
        let mut paged = Vec::new();
        for name in seed.cards() {
            if let Some(page) = self.load(&format!("EDHREC's page for {name}"), |h| edhrec::card_page(h, &name))? {
                seed.add_page(&name, &page);
                paged.push(name);
            }
        }
        let seeded = !seed.is_empty();
        let mut search = SearchCandidates { seed, suggested };
        // How many of the first `scan` come from the card pages (those with a prior), and how many
        // from the themes, by the card pages alone: reading the commanders' own pages reorders the
        // card pages' commanders, but leaves those counts as they are.
        let by_cards = search.ordered(|_| None);
        let first = &by_cards[..how.scan.min(by_cards.len())];
        let from_cards = first.iter().filter(|c| c.prior.is_some()).count();
        let from_themes = first.iter().filter(|c| c.prior.is_none() && themed.contains(&c.commander.slug)).count();
        let from_text = first.len() - from_cards - from_themes;
        let paged: Vec<&str> = paged.iter().map(String::as_str).collect();
        let mentioned = mentions.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" or ");
        let parts: Vec<(usize, String)> = [
            (from_cards, format!("that EDHREC lists as playing {}", playing_what(&paged))),
            (
                from_themes,
                format!("from EDHREC theme{} {}", if themes.len() > 1 { "s" } else { "" }, themes.join(", ")),
            ),
            (from_text, format!("whose text mentions {mentioned}")),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .collect();
        let source = match parts.as_slice() {
            [] => {
                if let Some(mut top) = self.load("EDHREC's most-built commanders", edhrec::top_commanders)? {
                    top.retain(|c| seen.insert(c.slug.clone()));
                    top.sort_by_key(|c| std::cmp::Reverse(c.num_decks));
                    search.suggested = top;
                }
                "from EDHREC's most-built commanders".to_string()
            }
            [(_, only)] => only.clone(),
            // "from EDHREC theme equipment, plus 1 whose text mentions "equipment","; the card
            // page's part gets its count too, so it doesn't read as all of them: "— 24 that ..."
            [(n, first), rest @ ..] => {
                let rest = rest.iter().map(|(n, what)| format!(", plus {n} {what}")).collect::<String>();
                if from_cards > 0 { format!("— {n} {first}{rest},") } else { format!("{first}{rest},") }
            }
        };
        Some((search, source, seeded))
    }

    /// Scan the next `n` commanders' deck tables, each the likeliest left when its turn comes:
    /// their stored decks go out at once, the rest queue up. False once the worker should stop.
    fn scan_next(&mut self, n: usize) -> bool {
        for _ in 0..n {
            if !self.between() {
                return false;
            }
            let Some(Candidate { commander: c, prior }) = self.queue.as_mut().and_then(Queue::pop) else {
                return true;
            };
            self.scanned.insert(c.slug.clone());
            let table = match watched_deck_table(self.http, &c.slug) {
                Ok(t) => t,
                Err(e) if e.downcast_ref::<HostBlocked>().is_some() => {
                    self.w.send(FetchEvent::Stopped(e.to_string()));
                    return false;
                }
                Err(e) => {
                    if !self.w.send(FetchEvent::Failed { what: c.name.clone(), error: format!("{e:#}") })
                        || !self.w.send(FetchEvent::Table { slug: String::new(), listed: 0, eligible: 0 })
                    {
                        return false;
                    }
                    continue;
                }
            };
            let sel = select(&table.table, self.opts, |h| self.store.contains(h));
            if !self.w.send(FetchEvent::Table { slug: c.slug.clone(), listed: sel.total, eligible: sel.eligible }) {
                return false;
            }
            let rows: VecDeque<TableRow> = if self.http.offline() {
                VecDeque::new()
            } else {
                sel.to_fetch.iter().chain(&sel.more).map(|r| (*r).clone()).collect()
            };
            let i =
                self.plan.add(Scanned { eligible: sel.eligible, stored: sel.cached.len(), queued: rows.len(), prior });
            self.queues.push((c.slug.clone(), rows));
            if sel.cached.is_empty() {
                continue;
            }
            let decks = match stored_decks(self.store, &sel.cached, &[]) {
                Ok(decks) => decks,
                Err(e) => {
                    let what = format!("{}'s stored decks", c.name);
                    if !self.w.send(FetchEvent::Failed { what, error: format!("{e:#}") }) {
                        return false;
                    }
                    Vec::new()
                }
            };
            for d in &decks {
                self.owners.own(&d.id, i, &mut self.plan);
            }
            // Those the deck database's look sent already aren't sent again.
            if !self.send_stored(&c.slug, decks) {
                return false;
            }
        }
        true
    }
}

/// A search across commanders (see [`Fetcher::spawn_search`]).
fn search(
    w: &Worker,
    http: &Arc<Http>,
    store: &DeckStore,
    prep: SearchPrep,
    opts: &SelectOptions,
    how: SearchOptions,
    stored: Option<StoredLookup>,
) {
    let SearchOptions { scan, miss_after, widen_every, keep_going, lands, rule } = how;
    // The deck database first, on a thread of its own, while this one makes requests.
    let found = stored.map(|lookup| {
        let sink = Sink { tx: w.tx.clone(), stop: w.stop.clone() };
        spawn_lookup(sink, Arc::clone(http), store.clone(), lookup, opts.clone(), lands)
    });
    let mut s = Search {
        w,
        http,
        store,
        opts,
        lands,
        with_sources: HashSet::new(),
        sent: HashSet::new(),
        found,
        waiting: VecDeque::new(),
        unranked: VecDeque::new(),
        pages_left: crate::package::REFINE,
        seed: PackageSeed::default(),
        queue: None,
        scanned: HashSet::new(),
        owners: Owners::default(),
        plan: SearchPlan::new(miss_after, widen_every),
        queues: Vec::new(),
    };
    let wanted = prep.wanted.clone();
    let Some((candidates, source, seeded)) = s.ready(prep, &how) else { return };
    s.plan = SearchPlan::new(miss_after, widen_every).with_rule(if seeded { FetchRule::PerMatch } else { rule });
    // The card pages' likeliest commanders, by their own pages.
    let SearchCandidates { seed, suggested } = candidates;
    let mut stop = false;
    let playing = seed.candidates(|c| {
        if stop || !s.between() || !s.w.send(FetchEvent::Step(format!("reading {}'s page", c.name))) {
            stop = true;
            return None;
        }
        edhrec::commander_page(s.http, &c.slug).ok()
    });
    if stop {
        return;
    }
    s.seed = seed;
    s.queue = Some(Queue::new(playing, suggested));
    let waiting = s.queue.as_ref().map_or(0, Queue::len);
    let first = scan.min(waiting);
    let in_reserve = if waiting > first && widen_every > 0 {
        format!("; {} more in reserve, if too few have matching decks", waiting - first)
    } else {
        String::new()
    };
    let note = format!("searching {first} commanders {source} for {wanted}{in_reserve} ...");
    if !w.send(FetchEvent::Searching { note, commanders: first }) || !s.scan_next(first) {
        return;
    }

    // Fetch by the plan, widening when too few commanders have matching decks. Offline, nothing is
    // fetched and nothing more is scanned.
    let mut fetched = 0;
    let queued = |plan: &SearchPlan, fetched: usize| {
        let all = fetched + plan.queued();
        if keep_going { all } else { all.min(opts.budget) }
    };
    if !w.send(FetchEvent::Queued(queued(&s.plan, fetched))) {
        return;
    }
    loop {
        if !s.between() {
            return;
        }
        if !keep_going && fetched >= opts.budget {
            break;
        }
        let left = s.queue.as_ref().map_or(0, Queue::len);
        if !http.offline() && s.plan.should_expand(left) {
            let batch = EXPAND_BY.min(left);
            s.plan.expanded();
            if !w.send(FetchEvent::Expanded(batch))
                || !s.scan_next(batch)
                || !w.send(FetchEvent::Queued(queued(&s.plan, fetched)))
            {
                return;
            }
            continue;
        }
        let Some(i) = s.plan.next() else { break };
        let (slug, rows) = &mut s.queues[i];
        let row = rows.pop_front().expect("the plan only picks commanders with decks queued");
        let slug = slug.clone();
        s.plan.took(i);
        s.owners.own(&row.urlhash, i, &mut s.plan);
        fetched += 1;
        if !s.ensure_sources(&slug) || !w.fetch(http, store, &row, &[]) {
            return;
        }
    }
    // Nothing more to fetch: whatever else the deck database's look finds, and the stored decks
    // still waiting for their commander's side data.
    if !s.take_found(true) {
        return;
    }
    while let Some((slug, decks)) = s.waiting.pop_front() {
        if !s.send_stored(&slug, decks) {
            return;
        }
    }
}

/// A deck's score and what each card filter counted, or `None` when a filter rejects it.
pub type Scored = Option<(Score, Vec<Matched>)>;

/// A score worked out rather than remembered, as the deck database should keep it.
type Fresh = Option<StoredScore>;

/// Decks scored together on the thread pool, and passed on together.
const SCORE_CHUNK: usize = 256;

/// One deck in the pool: the deck, its score, and what each `-T` card filter counted in it.
pub struct Entry {
    pub deck: Deck,
    pub score: Score,
    pub matches: Vec<Matched>,
}

/// Commanders' side data, as it arrives.
#[derive(Default)]
struct Commanders {
    sources: HashMap<String, CommanderSources>,
    /// Per commander, a fingerprint of the data synergy is measured against.
    synergy: HashMap<String, i64>,
    /// Per commander, what a land in its decks is worth on average, when that's known.
    lands: HashMap<String, LandBase>,
    /// Used when a deck's commander slug has no entry (e.g. a `--slug` override): the first
    /// commander registered.
    fallback: Option<String>,
}

impl Commanders {
    /// The slug whose data `deck` is scored against: its own commander's, or the fallback's.
    fn slug_for(&self, deck: &Deck) -> Option<String> {
        let key = commander_slug(&deck.commanders);
        if self.sources.contains_key(&key) { Some(key) } else { self.fallback.clone() }
    }
}

/// Everything scoring a deck needs. The pool shares it with the thread that scores arriving decks
/// (see [`Feed`]), and uses it to work out a deck's details on the browser's thread.
pub struct Scorer<'a> {
    cards: &'a CardDb,
    combos: &'a ComboDb,
    /// The cards that fit the combos' generic pieces, worked out as decks need them.
    templates: Templates<'a>,
    salt: HashMap<String, f64>,
    commanders: RwLock<Commanders>,
    /// `-T` card filters: decks failing one are left out.
    filters: Vec<CompiledFilter>,
    /// Where scores are remembered.
    store: Option<DeckStore>,
    /// What `Power*` prices lands against.
    lands: LandChoice,
    /// With [`LandChoice::Precon`]: the precons' average land, per colour identity (WUBRG order).
    precon_lands: HashMap<String, LandBase>,
    /// The Commander Brackets decks are scored under.
    system: System,
}

impl Scorer<'_> {
    fn commanders(&self) -> std::sync::RwLockReadGuard<'_, Commanders> {
        self.commanders.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Register a commander's side data; the first one registered is also the fallback.
    pub fn add_commander(&self, slug: &str, sources: CommanderSources) {
        let lands = self.land_base(slug, &sources);
        let mut c = self.commanders.write().unwrap_or_else(|e| e.into_inner());
        match lands {
            Some(b) => c.lands.insert(slug.to_string(), b),
            None => c.lands.remove(slug),
        };
        if c.fallback.is_none() {
            c.fallback = Some(slug.to_string());
        }
        c.synergy.insert(slug.to_string(), synergy_source(sources.page.as_ref()));
        c.sources.insert(slug.to_string(), sources);
    }

    /// What a land in this commander's decks is worth on average, as [`Scorer::lands`] asks:
    /// over its newest stored decks (with `Auto`, once there are [`LAND_BASE_MIN_DECKS`]), or
    /// over EDHREC's average deck (its expensive one with `Expensive`). Precons go by colour
    /// identity instead: see [`Scorer::lands_for`].
    fn land_base(&self, slug: &str, sources: &CommanderSources) -> Option<LandBase> {
        let min = match self.lands {
            LandChoice::Auto => LAND_BASE_MIN_DECKS,
            LandChoice::Stored => 1,
            LandChoice::Edhrec | LandChoice::Expensive | LandChoice::Precon => usize::MAX,
        };
        let stored = self.store.as_ref().and_then(|store| {
            let n = store.db().count_for(slug).ok().filter(|&n| n >= min)?;
            let decks = store.db().recent_cards(slug, LAND_BASE_MAX_DECKS).ok()?;
            let per_land =
                analysis::average_land(decks.iter().map(|d| d.iter().map(|(c, q)| (c.as_str(), *q))), self.cards)?;
            Some(LandBase { per_land, from: LandSource::Stored(n.min(LAND_BASE_MAX_DECKS)) })
        });
        stored.or_else(|| {
            let from = match self.lands {
                LandChoice::Auto | LandChoice::Edhrec => LandSource::EdhrecAverage,
                LandChoice::Expensive => LandSource::EdhrecExpensive,
                LandChoice::Stored | LandChoice::Precon => return None,
            };
            let deck = sources.average_deck.as_ref()?;
            let per_land = analysis::average_land([deck.iter().map(|(c, q)| (c.as_str(), *q))], self.cards)?;
            Some(LandBase { per_land, from })
        })
    }

    /// The land average `deck` is scored against: its own commander's (or the fallback's), or with
    /// precons, its commanders' colour identity's.
    fn lands_for(&self, deck: &Deck) -> Option<LandBase> {
        if self.lands == LandChoice::Precon {
            let identity: ColorSet = deck
                .commanders
                .iter()
                .filter_map(|c| self.cards.get(c))
                .fold(ColorSet::empty(), |set, card| set | card.identity);
            return (!deck.commanders.is_empty()).then(|| self.precon_lands.get(&identity.to_string()).copied())?;
        }
        let c = self.commanders();
        c.slug_for(deck).and_then(|s| c.lands.get(&s).copied())
    }

    /// The scores the deck database has for these decks, in order.
    fn kept_scores(&self, decks: &[Deck]) -> Vec<Option<StoredScore>> {
        let none = || vec![None; decks.len()];
        let Some(store) = &self.store else { return none() };
        let ids: Vec<&str> = decks.iter().map(|d| d.id.as_str()).collect();
        store.db().scores(&ids).unwrap_or_else(|_| none())
    }

    /// What a kept score must have been worked out against to be reused: this scorer, these card
    /// and combo databases, and these brackets (see [`analysis::score_epoch`]).
    fn epoch(&self) -> i64 {
        analysis::score_epoch(self.cards, self.combos, self.system)
    }

    /// Was `kept` scored against what `deck` would be scored against now?
    fn current(&self, deck: &Deck, kept: &StoredScore) -> bool {
        self.store.is_some() && kept.epoch == self.epoch() && kept.synergy_src == self.synergy_src(deck)
    }

    /// Score decks on the thread pool, in order, reusing the kept scores that are still current
    /// and keeping the others.
    pub fn score_many(&self, decks: &[Deck]) -> Vec<Scored> {
        self.score_with(decks, self.kept_scores(decks))
    }

    fn score_with(&self, decks: &[Deck], kept: Vec<Option<StoredScore>>) -> Vec<Scored> {
        let scored: Vec<(Scored, Fresh)> = decks.par_iter().zip(kept).map(|(d, k)| self.score(d, k)).collect();
        let fresh: Vec<(&str, StoredScore)> =
            decks.iter().zip(&scored).filter_map(|(d, (_, f))| f.map(|f| (d.id.as_str(), f))).collect();
        if let (Some(store), false) = (&self.store, fresh.is_empty()) {
            // A score that can't be kept is just worked out again next time.
            let _ = store.db().put_scores(&fresh);
        }
        scored.into_iter().map(|(s, _)| s).collect()
    }

    /// The deck's score and filter counts, or `None` if a card filter rejects it. `kept` is used
    /// when it's still current; otherwise the score is worked out and also returned as what to
    /// keep.
    fn score(&self, deck: &Deck, kept: Option<StoredScore>) -> (Scored, Fresh) {
        let matches: Vec<Matched> = self.filters.iter().map(|f| f.count(deck, self.cards)).collect();
        if matches.iter().any(|m| !m.passes) {
            return (None, None);
        }
        if let Some(k) = kept.filter(|k| self.current(deck, k)) {
            let power_star =
                self.lands_for(deck).map(|b| analysis::power_level(deck, self.cards).with_lands_at(b.per_land));
            let s = Score { power_star, ..stored_score(&k, deck) };
            return (Some((s, matches)), None);
        }
        let s = Score::of(&self.with_context(deck, |ctx| analyze(deck, ctx)));
        let fresh = self.store.as_ref().map(|_| StoredScore {
            epoch: self.epoch(),
            synergy_src: self.synergy_src(deck),
            power: s.power,
            bracket: s.bracket.0,
            floor: s.floor.0,
            structure: s.structure,
            synergy: s.synergy,
            saved_under: s.saved_under.map(|b| b.0),
        });
        (Some((s, matches)), fresh)
    }

    /// A deck's full analysis (bracket reasons, card lists, combos), with the cards each filter
    /// counted: about a millisecond.
    pub fn details(&self, deck: &Deck, matches: &[Matched]) -> Analysis {
        let mut a = self.with_context(deck, |ctx| analyze(deck, ctx));
        a.matches = matches.to_vec();
        a
    }

    fn synergy_src(&self, deck: &Deck) -> i64 {
        let c = self.commanders();
        c.slug_for(deck).and_then(|s| c.synergy.get(&s).copied()).unwrap_or(0)
    }

    /// Run `f` with what analysing `deck` needs: its own commander's data, or the fallback's.
    fn with_context<R>(&self, deck: &Deck, f: impl FnOnce(&Context) -> R) -> R {
        let lands = self.lands_for(deck);
        let c = self.commanders();
        let sources = c.slug_for(deck).and_then(|s| c.sources.get(&s));
        f(&Context {
            cards: self.cards,
            combos: self.combos,
            templates: &self.templates,
            commander: sources.and_then(|s| s.page.as_ref()),
            salt: &self.salt,
            edhrec_combos: sources.map(|s| s.combos.as_slice()).unwrap_or(&[]),
            lands,
            system: self.system,
        })
    }
}

/// A kept score as the pool uses it; salt comes from the deck itself. `Power*` isn't kept, so it's
/// left out: [`Scorer::score`] works it out for the decks the pool shows.
fn stored_score(k: &StoredScore, deck: &Deck) -> Score {
    Score {
        power: k.power,
        power_star: None,
        bracket: Bracket(k.bracket),
        floor: Bracket(k.floor),
        structure: k.structure,
        synergy: k.synergy,
        salt: deck.meta.salt,
        saved_under: k.saved_under.map(Bracket),
    }
}

/// The decks being compared, each scored against its own commander's data. Only the scores are
/// kept; [`Pool::details`] works out a deck's full analysis when it's needed.
pub struct Pool<'a> {
    scorer: Arc<Scorer<'a>>,
    pub decks: Vec<Entry>,
    /// Searching across commanders: how many eligible decks EDHREC lists for each one (by slug),
    /// a measure of how popular the commander is for this kind of deck.
    eligible: HashMap<String, usize>,
    /// The ids of the decks the user marked as favorites (all of them, not only the pool's).
    favorites: HashSet<String>,
    /// The ids of the decks offered so far, kept or not: a deck comes once, however often it's
    /// offered (one carried over from the search before, then found again by this one's fetcher).
    offered: HashSet<String>,
    pub stats: PoolStats,
}

/// What one search hands the next (see [`Pool::carry`]): every deck it had, and the commanders'
/// side data they're scored against, so the next search shows those of them that fit at once.
pub struct Carried {
    pub decks: Vec<Deck>,
    commanders: Vec<(String, CommanderSources)>,
}

impl<'a> Pool<'a> {
    /// A pool scoring decks against these databases; Scryfall Tagger's `tags` serve the combos'
    /// generic pieces that search by them (`otag:`), and [`NO_TAGS`](edh_data::tags::NO_TAGS) leaves
    /// those pieces unchecked.
    pub fn new(
        cards: &'a CardDb,
        combos: &'a ComboDb,
        tags: &'a Tags,
        salt: HashMap<String, f64>,
        stats: PoolStats,
    ) -> Self {
        let scorer = Scorer {
            cards,
            combos,
            templates: Templates::new(cards, combos, tags),
            salt,
            commanders: RwLock::default(),
            filters: Vec::new(),
            store: None,
            lands: LandChoice::default(),
            precon_lands: HashMap::new(),
            system: System::LATEST,
        };
        Self {
            scorer: Arc::new(scorer),
            decks: Vec::new(),
            eligible: HashMap::new(),
            favorites: HashSet::new(),
            offered: HashSet::new(),
            stats,
        }
    }

    fn scorer_mut(&mut self) -> &mut Scorer<'a> {
        Arc::get_mut(&mut self.scorer).expect("the pool is set up before scoring is shared")
    }

    /// Only keep decks that pass every one of these card filters (set before adding decks).
    pub fn with_filters(mut self, filters: Vec<CompiledFilter>) -> Self {
        self.scorer_mut().filters = filters;
        self
    }

    /// Score brackets under `system` (set before scoring; [`System::LATEST`] otherwise).
    pub fn with_system(mut self, system: System) -> Self {
        self.scorer_mut().system = system;
        self
    }

    /// The Commander Brackets decks are scored under.
    pub fn system(&self) -> System {
        self.scorer.system
    }

    /// Remember scores in the deck database, and reuse those still current (see
    /// [`Scorer::epoch`]).
    pub fn with_store(mut self, store: DeckStore) -> Self {
        self.scorer_mut().store = Some(store);
        self
    }

    /// What `Power*` prices lands against (set before adding commanders); `precons` are needed
    /// for [`LandChoice::Precon`], which leaves `Power*` blank without them.
    pub fn with_lands(mut self, lands: LandChoice, precons: Option<&PreconDb>) -> Self {
        let cards = self.scorer.cards;
        let mut by_identity = HashMap::new();
        if let (LandChoice::Precon, Some(db)) = (lands, precons) {
            let identities: HashSet<&str> = db.decks.iter().map(|d| d.identity.as_str()).collect();
            for id in identities {
                let codes: Vec<String> = id.chars().map(String::from).collect();
                let decks = db.of_identity(&ColorSet::from_codes(codes.iter().map(String::as_str)));
                let lists = decks.iter().map(|d| d.lands.iter().map(|(n, q)| (n.as_str(), *q)));
                if let Some(per_land) = analysis::average_land(lists, cards) {
                    by_identity.insert(id.to_string(), LandBase { per_land, from: LandSource::Precons(decks.len()) });
                }
            }
        }
        let s = self.scorer_mut();
        s.lands = lands;
        s.precon_lands = by_identity;
        self
    }

    /// The decks marked as favorites, by id (see [`edh_store::DeckDb::favorites`]).
    pub fn with_favorites(mut self, ids: impl IntoIterator<Item = String>) -> Self {
        self.favorites = ids.into_iter().collect();
        self
    }

    pub fn cards(&self) -> &'a CardDb {
        self.scorer.cards
    }

    /// Is the pool's deck `i` a favorite?
    pub fn is_favorite(&self, i: usize) -> bool {
        self.favorites.contains(&self.decks[i].deck.id)
    }

    /// The ids of every deck marked as a favorite, in the pool or not.
    pub fn favorites(&self) -> &HashSet<String> {
        &self.favorites
    }

    /// Can decks be marked as favorites? Only with a deck database to keep the marks in (not for
    /// a local list).
    pub fn keeps_favorites(&self) -> bool {
        self.scorer.store.is_some()
    }

    /// Mark the pool's deck `i` as a favorite, or clear the mark, in the deck database too.
    /// Returns whether it is a favorite now.
    pub fn toggle_favorite(&mut self, i: usize) -> Result<bool> {
        let Some(store) = &self.scorer.store else { bail!("only decks from the deck database can be favorites") };
        let id = &self.decks[i].deck.id;
        let now = !self.favorites.contains(id);
        store.db().set_favorite(id, now)?;
        if now {
            self.favorites.insert(id.clone());
        } else {
            self.favorites.remove(id);
        }
        Ok(now)
    }

    /// The scorer, to score decks on another thread (see [`Feed`]).
    pub fn scorer(&self) -> Arc<Scorer<'a>> {
        Arc::clone(&self.scorer)
    }

    /// Register a commander's side data; the first one registered is also the fallback.
    /// The land average `deck`'s `Power*` goes by, if there is one.
    pub fn lands_for(&self, deck: &Deck) -> Option<LandBase> {
        self.scorer.lands_for(deck)
    }

    pub fn add_commander(&mut self, slug: &str, sources: CommanderSources) {
        self.scorer.add_commander(slug, sources);
    }

    /// For mixing commanders in the ranking: each deck's commander, and how much room that
    /// commander gets (the square root of its eligible decks on EDHREC, as when fetching).
    pub fn commander_groups(&self) -> (Vec<usize>, Vec<f64>) {
        let mut slugs: HashMap<String, usize> = HashMap::new();
        let mut weights = Vec::new();
        let groups = self
            .decks
            .iter()
            .map(|e| {
                let slug = commander_slug(&e.deck.commanders);
                *slugs.entry(slug.clone()).or_insert_with(|| {
                    weights.push((self.eligible.get(&slug).copied().unwrap_or(1).max(1) as f64).sqrt());
                    weights.len() - 1
                })
            })
            .collect();
        (groups, weights)
    }

    /// Score a deck and add it, unless a card filter rejects it.
    pub fn add(&mut self, deck: Deck) {
        self.add_many(vec![deck]);
    }

    /// [`Pool::add`] for many decks at once; they're added in order. Scores the deck database
    /// still has are reused; the rest are worked out on the thread pool and kept there.
    pub fn add_many(&mut self, decks: Vec<Deck>) {
        let scored = self.scorer.score_many(&decks);
        for (deck, s) in decks.into_iter().zip(scored) {
            self.push(deck, s);
        }
    }

    /// Add the stored decks a run starts with. Those whose kept score is still current go in at
    /// once. The others (after a `sync`, or never scored) are scored for up to `budget`, best
    /// first by their old score as `rank` orders it, so the top of the list is likely settled when
    /// the browser opens; the rest are returned, in that order, for a [`Feed`] to score while the
    /// browser is open. Without a budget all of them are scored here.
    pub fn add_stored(
        &mut self,
        decks: Vec<Deck>,
        budget: Option<Duration>,
        rank: &dyn Fn(&[&Score]) -> Vec<Ranked>,
    ) -> Vec<Deck> {
        let started = Instant::now();
        let kept = self.scorer.kept_scores(&decks);
        let (mut ready, mut stale, mut unscored) = (Vec::new(), Vec::new(), Vec::new());
        for (deck, k) in decks.into_iter().zip(kept) {
            match k {
                Some(k) if self.scorer.current(&deck, &k) => ready.push((deck, Some(k))),
                Some(k) => stale.push((stored_score(&k, &deck), deck)),
                None => unscored.push(deck),
            }
        }
        let (ready, kept): (Vec<Deck>, Vec<Option<StoredScore>>) = ready.into_iter().unzip();
        let scored = self.scorer.score_with(&ready, kept);
        for (deck, s) in ready.into_iter().zip(scored) {
            self.push(deck, s);
        }
        let order = rank(&stale.iter().map(|(s, _)| s).collect::<Vec<_>>());
        let mut stale: Vec<Option<Deck>> = stale.into_iter().map(|(_, d)| Some(d)).collect();
        let mut pending = order.iter().filter_map(|r| stale[r.index].take()).chain(unscored);
        let mut rest = Vec::new();
        loop {
            if budget.is_some_and(|b| started.elapsed() >= b) {
                rest.extend(pending);
                break;
            }
            let chunk: Vec<Deck> = pending.by_ref().take(SCORE_CHUNK).collect();
            if chunk.is_empty() {
                break;
            }
            self.add_many(chunk);
        }
        self.stats.scoring = rest.len();
        rest
    }

    /// Every deck the pool has, and its commanders' side data, for the next search to start from.
    /// The side data moves (the scorer can still be shared with a finished feed).
    pub fn carry(self) -> Carried {
        let commanders = {
            let mut c = self.scorer.commanders.write().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut c.sources).into_iter().collect()
        };
        Carried { decks: self.decks.into_iter().map(|e| e.deck).collect(), commanders }
    }

    /// Start from the decks a search before had: those `keep` allows, scored against this pool's
    /// filters (which drop those that don't pass). Their scores are kept in the deck database, so
    /// this is quick. Returns how many were taken in.
    pub fn take_in(&mut self, carried: Carried, keep: impl Fn(&Deck) -> bool) -> usize {
        let Carried { decks, commanders } = carried;
        let decks: Vec<Deck> = decks.into_iter().filter(|d| keep(d)).collect();
        let wanted: HashSet<String> = decks.iter().map(|d| commander_slug(&d.commanders)).collect();
        for (slug, sources) in commanders {
            if wanted.contains(&slug) {
                self.add_commander(&slug, sources);
            }
        }
        let before = self.decks.len();
        let unmatched = self.stats.unmatched;
        self.add_many(decks);
        // Not this search's misses: it never asked for them.
        self.stats.unmatched = unmatched;
        let n = self.decks.len() - before;
        self.stats.cached += n;
        n
    }

    fn push(&mut self, deck: Deck, scored: Scored) {
        if !deck.id.is_empty() && !self.offered.insert(deck.id.clone()) {
            return;
        }
        match scored {
            Some((score, matches)) => self.decks.push(Entry { deck, score, matches }),
            None => self.stats.unmatched += 1,
        }
    }

    /// The full analysis of the pool's deck `i` (bracket reasons, card lists, combos, the cards
    /// each filter counted), worked out again: about a millisecond.
    pub fn details(&self, i: usize) -> Analysis {
        let e = &self.decks[i];
        self.scorer.details(&e.deck, &e.matches)
    }

    /// The scores, in pool order, for ranking.
    pub fn scores(&self) -> Vec<&Score> {
        self.decks.iter().map(|e| &e.score).collect()
    }

    /// Fold one event into the pool. Returns a message worth showing, if any.
    pub fn apply(&mut self, event: FeedEvent) -> Option<String> {
        let event = match event {
            FeedEvent::Scored { deck, scored, from } => {
                match from {
                    Origin::Backlog => self.stats.scoring = self.stats.scoring.saturating_sub(1),
                    Origin::Stored => self.stats.cached += 1,
                    Origin::Fetched => self.stats.fetched += 1,
                }
                self.push(*deck, scored);
                return None;
            }
            FeedEvent::Fetch(e) => e,
        };
        match event {
            // Not scored yet (no feed in between): score them here.
            FetchEvent::Deck(d) => {
                self.stats.fetched += 1;
                self.add(*d);
                None
            }
            FetchEvent::StoredDeck(d) => {
                self.stats.cached += 1;
                self.add(*d);
                None
            }
            FetchEvent::Commander { slug, sources } => {
                self.add_commander(&slug, *sources);
                None
            }
            FetchEvent::Table { slug, listed, eligible } => {
                self.stats.commanders_scanned += 1;
                if !slug.is_empty() {
                    self.eligible.insert(slug, eligible);
                }
                self.stats.listed += listed;
                self.stats.eligible += eligible;
                None
            }
            FetchEvent::Queued(n) => {
                self.stats.queued = n;
                None
            }
            FetchEvent::Looked { done, of } => {
                self.stats.stored_lookup = (done < of).then_some((done, of));
                None
            }
            FetchEvent::Expanded(n) => {
                self.stats.commanders_total += n;
                None
            }
            FetchEvent::Step(what) => {
                self.stats.preparing = Some(what);
                None
            }
            FetchEvent::Note(note) => Some(note),
            FetchEvent::Searching { note, commanders } => {
                self.stats.preparing = None;
                self.stats.commanders_total += commanders;
                Some(note)
            }
            FetchEvent::Failed { what, error } => {
                self.stats.failed += 1;
                Some(format!("skipped {what}: {error}"))
            }
            FetchEvent::Stopped(why) => {
                self.stats.stopped = Some(why.clone());
                Some(format!("stopped fetching: {why}"))
            }
            FetchEvent::Done => None,
        }
    }

    /// Wait for the feed to finish, with a progress bar (for non-interactive output).
    pub fn drain(&mut self, feed: Feed) {
        let pb = progress_bar();
        while let Some(event) = feed.next() {
            if matches!(event, FeedEvent::Fetch(FetchEvent::Done)) {
                break;
            }
            if let Some(msg) = self.apply(event) {
                // A hidden bar (stderr isn't a terminal) prints nothing, not even its lines.
                if pb.is_hidden() {
                    eprintln!("  {msg}");
                } else {
                    pb.println(format!("  {msg}"));
                }
            }
            let st = &self.stats;
            if let Some(what) = &st.preparing {
                pb.set_message(what.clone());
            } else if st.scanning() {
                pb.set_length(st.commanders_total as u64);
                pb.set_position(st.commanders_scanned as u64);
                pb.set_message("scanning commanders");
            } else {
                pb.set_length(st.queued as u64);
                pb.set_position((st.fetched + st.failed) as u64);
                pb.set_message("fetching decklists");
            }
        }
        pb.finish_and_clear();
    }
}

/// Where a scored deck came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A stored deck [`Pool::add_stored`] left to score in the background.
    Backlog,
    /// A stored deck a search across commanders found.
    Stored,
    /// A deck just fetched.
    Fetched,
}

/// What a [`Feed`] passes on: fetch events, with the decks in them already scored.
pub enum FeedEvent {
    Scored { deck: Box<Deck>, scored: Scored, from: Origin },
    Fetch(FetchEvent),
}

/// Scores decks on a thread of its own, so the browser only ever folds in finished results:
/// first the stored decks [`Pool::add_stored`] left, then whatever the fetcher brings, in order.
/// It runs inside a thread scope, so it can borrow the card and combo databases. Dropping it stops
/// that thread within a fraction of a second, and the fetcher with it.
pub struct Feed {
    rx: Receiver<FeedEvent>,
    stop: Arc<AtomicBool>,
}

impl Feed {
    pub fn start<'scope, 'env>(
        scope: &'scope std::thread::Scope<'scope, 'env>,
        scorer: Arc<Scorer<'env>>,
        backlog: Vec<Deck>,
        fetcher: Option<Fetcher>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        scope.spawn(move || feed(&scorer, backlog, fetcher, &tx, &flag));
        Self { rx, stop }
    }

    /// A feed with no thread behind it, whose events a test sends itself.
    #[cfg(test)]
    pub(crate) fn for_test() -> (Sender<FeedEvent>, Self) {
        let (tx, rx) = mpsc::channel();
        (tx, Self { rx, stop: Arc::new(AtomicBool::new(false)) })
    }

    /// The next event if one is waiting.
    pub fn try_next(&self) -> Option<FeedEvent> {
        self.rx.try_recv().ok()
    }

    /// Wait for the next event; `None` once the feed is gone.
    pub fn next(&self) -> Option<FeedEvent> {
        self.rx.recv().ok()
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn feed(scorer: &Scorer, backlog: Vec<Deck>, fetcher: Option<Fetcher>, tx: &Sender<FeedEvent>, stop: &AtomicBool) {
    // Score a batch together, tell the fetcher how its decks did against the card filters, then
    // pass each deck on; false once nobody is listening.
    let pass_on = |batch: Vec<(Deck, Origin)>, fetcher: Option<&Fetcher>| -> bool {
        let (decks, from): (Vec<Deck>, Vec<Origin>) = batch.into_iter().unzip();
        let scored = scorer.score_many(&decks);
        decks.into_iter().zip(scored).zip(from).all(|((deck, scored), from)| {
            if let Some(f) = fetcher {
                f.report(&deck.id, scored.is_some());
            }
            tx.send(FeedEvent::Scored { deck: Box::new(deck), scored, from }).is_ok()
        })
    };
    let mut backlog = backlog.into_iter();
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let chunk: Vec<(Deck, Origin)> = backlog.by_ref().take(SCORE_CHUNK).map(|d| (d, Origin::Backlog)).collect();
        if chunk.is_empty() {
            break;
        }
        if !pass_on(chunk, None) {
            return;
        }
    }
    let Some(fetcher) = fetcher else {
        let _ = tx.send(FeedEvent::Fetch(FetchEvent::Done));
        return;
    };
    // Decks arrive one at a time when fetched, or by the thousand when a search reads a
    // commander's stored decks: whatever has arrived together is scored together.
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let first = match fetcher.rx.recv_timeout(Duration::from_millis(100)) {
            Ok(e) => e,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut events = vec![first];
        while events.len() < SCORE_CHUNK
            && let Ok(e) = fetcher.rx.try_recv()
        {
            events.push(e);
        }
        let mut batch = Vec::new();
        for event in events {
            match event {
                FetchEvent::Deck(d) => batch.push((*d, Origin::Fetched)),
                FetchEvent::StoredDeck(d) => batch.push((*d, Origin::Stored)),
                other => {
                    // In order: the decks before a commander's data arrived don't need it.
                    if !pass_on(std::mem::take(&mut batch), Some(&fetcher)) {
                        return;
                    }
                    match other {
                        FetchEvent::Commander { slug, sources } => scorer.add_commander(&slug, *sources),
                        other => {
                            let done = matches!(other, FetchEvent::Done);
                            if tx.send(FeedEvent::Fetch(other)).is_err() || done {
                                return;
                            }
                        }
                    }
                }
            }
        }
        if !pass_on(batch, Some(&fetcher)) {
            return;
        }
    }
}

fn progress_bar() -> ProgressBar {
    let pb = ProgressBar::new(0);
    if std::io::stderr().is_terminal() {
        pb.set_style(
            ProgressStyle::with_template("  {spinner:.cyan} {msg:20} {bar:28.cyan/blue} {pos}/{len}")
                .unwrap()
                .progress_chars("━╸─"),
        );
        pb.enable_steady_tick(Duration::from_millis(120));
    } else {
        pb.set_draw_target(ProgressDrawTarget::hidden());
    }
    pb
}

#[cfg(test)]
mod tests {
    use super::*;
    use edh_data::cards::Card;
    use edh_data::edhrec::CardStat;
    use edh_data::tags::NO_TAGS;

    fn creature(name: &str) -> Card {
        Card {
            name: name.into(),
            type_line: "Legendary Creature — Human".into(),
            oracle: vec![String::new()],
            ..Default::default()
        }
    }

    #[test]
    fn decks_are_scored_against_their_own_commander() {
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Beta Two"), creature("Signature Card")]);
        let combos = ComboDb::empty();
        let mut pool = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default());
        let page = |syn: f64| CommanderSources {
            page: Some(CommanderPage {
                cards: HashMap::from([("Signature Card".to_string(), CardStat { synergy: syn, ..Default::default() })]),
                ..Default::default()
            }),
            ..Default::default()
        };
        pool.add_commander("alpha-one", page(0.5));
        pool.add_commander("beta-two", page(0.1));
        let deck = |cmdr: &str| Deck {
            commanders: vec![cmdr.into()],
            cards: [("Signature Card".to_string(), 1)].into(),
            ..Default::default()
        };
        pool.add(deck("Alpha One"));
        pool.add(deck("Beta Two"));
        pool.add(deck("Unknown Gamma")); // falls back to the first commander registered
        let syn: Vec<f64> = pool.decks.iter().map(|e| e.score.synergy.unwrap()).collect();
        assert_eq!(syn, vec![0.5, 0.1, 0.5]);
    }

    #[test]
    fn the_next_search_starts_with_the_decks_before_that_fit_it_scored_as_they_were_and_each_once() {
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Beta Two"), creature("Signature Card")]);
        let combos = ComboDb::empty();
        let deck = |id: &str, cmdr: &str| Deck {
            id: id.into(),
            commanders: vec![cmdr.into()],
            cards: [("Signature Card".to_string(), 1)].into(),
            ..Default::default()
        };
        let mut before = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default());
        let page = |syn: f64| CommanderSources {
            page: Some(CommanderPage {
                cards: HashMap::from([("Signature Card".to_string(), CardStat { synergy: syn, ..Default::default() })]),
                ..Default::default()
            }),
            ..Default::default()
        };
        before.add_commander("alpha-one", page(0.5));
        before.add_commander("beta-two", page(0.1));
        before.add_many(vec![deck("a", "Alpha One"), deck("b", "Beta Two")]);

        // The next search is Beta Two's: Alpha One's deck stays behind.
        let mut next = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default());
        let taken = next.take_in(before.carry(), |d| d.commanders == ["Beta Two"]);
        assert_eq!(taken, 1, "only the deck the next search would find should come along");
        assert_eq!(next.stats.cached, 1, "a deck carried over counts as reused");
        assert_eq!(
            next.decks[0].score.synergy,
            Some(0.1),
            "a carried deck should be scored against its own commander's data, carried with it"
        );
        // The search finds it again: it doesn't show twice.
        next.add(deck("b", "Beta Two"));
        assert_eq!(next.decks.len(), 1, "a deck found again after being carried over should come once");
    }

    #[test]
    fn scores_are_remembered_and_worked_out_again_when_their_inputs_change() {
        let dir = tempfile::tempdir().unwrap();
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let deck = Deck {
            id: "abc".into(),
            commanders: vec!["Alpha One".into()],
            cards: [("Grizzly Bears".to_string(), 1)].into(),
            ..Default::default()
        };
        let pool = |system: System, synergy: Option<f64>| {
            let mut p = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default())
                .with_system(system)
                .with_store(store.clone());
            if let Some(syn) = synergy {
                let page = CommanderPage {
                    cards: HashMap::from([(
                        "Grizzly Bears".to_string(),
                        CardStat { synergy: syn, ..Default::default() },
                    )]),
                    ..Default::default()
                };
                p.add_commander("alpha-one", CommanderSources { page: Some(page), ..Default::default() });
            }
            p.add(deck.clone());
            p.decks[0].score
        };
        let (latest, previous) = (System::Dec2026, System::Feb2026);
        let epoch = |system| crate::analysis::score_epoch(&cards, &combos, system);
        let first = pool(latest, None);
        let kept = store.db().scores(&["abc"]).unwrap()[0].unwrap();
        assert_eq!((kept.epoch, kept.power), (epoch(latest), first.power));
        // Plant a marker to tell a remembered score from a recomputed one.
        store.db().put_scores(&[("abc", StoredScore { power: 9.99, ..kept })]).unwrap();
        assert_eq!(pool(latest, None).power, 9.99);
        // Another epoch (a card database update, a scorer change) works it out again, and keeps it.
        store.db().put_scores(&[("abc", StoredScore { power: 9.99, epoch: epoch(latest) + 2, ..kept })]).unwrap();
        assert_eq!(pool(latest, None).power, first.power);
        assert_eq!(store.db().scores(&["abc"]).unwrap()[0].unwrap().epoch, epoch(latest));
        // So do other brackets, which the pool works the epoch out with.
        store.db().put_scores(&[("abc", StoredScore { power: 9.99, ..kept })]).unwrap();
        assert_eq!(pool(previous, None).power, first.power);
        assert_eq!(store.db().scores(&["abc"]).unwrap()[0].unwrap().epoch, epoch(previous));
        // And new commander data, which synergy depends on.
        store.db().put_scores(&[("abc", StoredScore { power: 9.99, epoch: epoch(previous), ..kept })]).unwrap();
        let with_page = pool(previous, Some(0.4));
        assert_eq!((with_page.power, with_page.synergy), (first.power, Some(0.4)));
    }

    #[test]
    fn power_star_prices_lands_at_edhrecs_average_deck_until_enough_decks_are_stored() {
        let dir = tempfile::tempdir().unwrap();
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        let dual = |name: &str| Card {
            name: name.into(),
            type_line: "Land — Forest Island".into(),
            usd: 600.0,
            rank: Some(350),
            reserved: true,
            ..Default::default()
        };
        let forest = Card { name: "Forest".into(), type_line: "Basic Land — Forest".into(), ..Default::default() };
        let cards = CardDb::new(vec![
            creature("Alpha One"),
            creature("Grizzly Bears"),
            dual("Tropical Island"),
            dual("Bayou"),
            dual("Savannah"),
            forest,
        ]);
        let combos = ComboDb::empty();
        let deck = |id: &str, lands: &[&str]| Deck {
            id: id.into(),
            commanders: vec!["Alpha One".into()],
            cards: ["Grizzly Bears"].iter().chain(lands).map(|c| (c.to_string(), 1)).collect(),
            ..Default::default()
        };
        let duals = deck("abc", &["Tropical Island", "Bayou", "Savannah"]);
        // EDHREC's average deck runs basics only.
        let sources = || CommanderSources { average_deck: Some(vec![("Forest".into(), 36)]), ..Default::default() };
        let score = || {
            let mut p =
                Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default()).with_store(store.clone());
            p.add_commander("alpha-one", sources());
            p.add(duals.clone());
            (p.decks[0].score, p.lands_for(&duals))
        };
        let (fresh, lands) = score();
        assert_eq!(lands.map(|b| (b.per_land, b.from)), Some((2.0, LandSource::EdhrecAverage)));
        let star = fresh.power_star.expect("a Power* with EDHREC's average deck to go by");
        assert!(star < fresh.power, "duals should count for less as the average deck's basics: {fresh:?}");
        let (remembered, _) = score();
        assert_eq!(store.db().scores(&["abc"]).unwrap()[0].unwrap().power, fresh.power, "the score should be kept");
        assert_eq!(remembered.power_star, fresh.power_star, "a remembered score should show the same Power*");

        // Once enough of the commander's decks are stored, their lands are the average.
        let stored: Vec<Deck> =
            (0..LAND_BASE_MIN_DECKS).map(|i| deck(&format!("d{i}"), &["Tropical Island"])).collect();
        store.db().put_many(&stored.iter().map(|d| (d, "{}")).collect::<Vec<_>>(), 1).unwrap();
        let (after, lands) = score();
        let lands = lands.expect("an average from the stored decks");
        assert!(
            lands.from == LandSource::Stored(LAND_BASE_MIN_DECKS) && lands.per_land > 2.0,
            "the stored decks (all duals) should set the average: {lands:?}"
        );
        assert!(after.power_star > fresh.power_star, "pricier average lands should raise Power*: {after:?}");
        assert!(
            (after.power_star.unwrap() - after.power).abs() < 1e-9,
            "a deck of nothing but the average land should keep its power"
        );
    }

    #[test]
    fn each_land_choice_goes_by_its_own_average() {
        let dir = tempfile::tempdir().unwrap();
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        let land = |name: &str, usd: f64| Card {
            name: name.into(),
            type_line: "Land — Forest Island".into(),
            usd,
            rank: Some(350),
            ..Default::default()
        };
        let forest = Card { name: "Forest".into(), type_line: "Basic Land — Forest".into(), ..Default::default() };
        let cards = CardDb::new(vec![
            creature("Alpha One"),
            creature("Grizzly Bears"),
            land("Pricey Dual", 400.0),
            land("Cheap Dual", 0.5),
            forest,
        ]);
        let combos = ComboDb::empty();
        let deck = |id: &str, land: &str| Deck {
            id: id.into(),
            commanders: vec!["Alpha One".into()],
            cards: [("Grizzly Bears".to_string(), 1), (land.to_string(), 1)].into(),
            ..Default::default()
        };
        // Five stored decks run the pricey dual; EDHREC's average deck runs basics; the one
        // (colourless, as Alpha One is here) precon runs the cheap dual.
        let stored: Vec<Deck> = (0..5).map(|i| deck(&format!("d{i}"), "Pricey Dual")).collect();
        store.db().put_many(&stored.iter().map(|d| (d, "{}")).collect::<Vec<_>>(), 1).unwrap();
        let precons = PreconDb {
            decks: vec![edh_data::precons::PreconDeck {
                file: "P_C00".into(),
                name: "P".into(),
                set: "C00".into(),
                released: "2000-01-01".into(),
                commanders: vec!["Alpha One".into()],
                identity: String::new(),
                lands: vec![("Cheap Dual".into(), 30)],
            }],
            ..Default::default()
        };
        let sources = |lands: LandChoice| CommanderSources {
            average_deck: lands.wants_average_deck(stored.len()).then(|| vec![("Forest".to_string(), 36)]),
            ..Default::default()
        };
        let lands_for = |lands: LandChoice, precons: Option<&PreconDb>| {
            let mut p = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default())
                .with_store(store.clone())
                .with_lands(lands, precons);
            p.add_commander("alpha-one", sources(lands));
            p.lands_for(&deck("x", "Forest")).map(|b| b.from)
        };
        assert_eq!(lands_for(LandChoice::Auto, None), Some(LandSource::EdhrecAverage), "auto, with 5 stored decks");
        assert_eq!(lands_for(LandChoice::Stored, None), Some(LandSource::Stored(5)), "stored, however few");
        assert_eq!(lands_for(LandChoice::Edhrec, None), Some(LandSource::EdhrecAverage));
        assert_eq!(
            lands_for(LandChoice::Expensive, None),
            Some(LandSource::EdhrecExpensive),
            "expensive goes by the average deck it was given, never the stored decks"
        );
        assert_eq!(lands_for(LandChoice::Precon, Some(&precons)), Some(LandSource::Precons(1)));
        assert_eq!(lands_for(LandChoice::Precon, None), None, "precons without their database: no Power*");
        let per = |lands, precons| {
            let mut p = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default())
                .with_store(store.clone())
                .with_lands(lands, precons);
            p.add_commander("alpha-one", sources(lands));
            p.lands_for(&deck("x", "Forest")).unwrap().per_land
        };
        let (stored, edhrec, precon) =
            (per(LandChoice::Stored, None), per(LandChoice::Edhrec, None), per(LandChoice::Precon, Some(&precons)));
        assert!(stored > precon && precon > edhrec, "pricey > cheap dual > basic: {stored} {precon} {edhrec}");
        assert_eq!(edhrec, 2.0, "a basic is worth 2");
    }

    #[test]
    fn auto_wants_edhrecs_average_deck_only_until_enough_decks_are_stored() {
        assert!(LandChoice::Auto.wants_average_deck(LAND_BASE_MIN_DECKS - 1));
        assert!(!LandChoice::Auto.wants_average_deck(LAND_BASE_MIN_DECKS));
        assert!(LandChoice::Edhrec.wants_average_deck(10_000), "edhrec always goes by the average deck");
        assert!(!LandChoice::Stored.wants_average_deck(0) && !LandChoice::Precon.wants_average_deck(0));
    }

    #[test]
    fn expensive_asks_for_edhrecs_expensive_average_deck_however_many_are_stored() {
        assert!(LandChoice::Expensive.wants_average_deck(10_000), "expensive always goes by EDHREC");
        assert_eq!(LandChoice::Expensive.average_deck_path("tom-bombadil"), "tom-bombadil/expensive");
        assert_eq!(
            LandChoice::Edhrec.average_deck_path("tom-bombadil"),
            "tom-bombadil",
            "edhrec should keep asking for the plain average deck"
        );
    }

    #[test]
    fn power_star_is_unknown_without_an_average_to_go_by() {
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let mut p = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default());
        p.add_commander("alpha-one", CommanderSources::default());
        p.add(Deck {
            id: "abc".into(),
            commanders: vec!["Alpha One".into()],
            cards: [("Grizzly Bears".to_string(), 1)].into(),
            ..Default::default()
        });
        assert_eq!(p.decks[0].score.power_star, None, "no stored decks and no average deck: no Power*");
        assert_eq!(p.decks[0].score.power_star_label(), "–");
    }

    fn decks(n: usize) -> Vec<Deck> {
        (0..n)
            .map(|i| Deck {
                id: format!("d{i}"),
                commanders: vec!["Alpha One".into()],
                cards: [("Grizzly Bears".to_string(), (i % 5) as u32 + 1)].into(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn stored_decks_with_stale_scores_wait_their_turn_best_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let target = crate::rank::Target::new(edh_data::deck::BracketRange::new(2, 3), None);
        let by_power = |s: &[&Score]| crate::rank::rank(s, &target, crate::rank::RankMode::Power, &Default::default());
        // Kept from an older epoch: d3 had the highest power, then d1; d0 and d2 were never scored.
        let old = |power: f64| StoredScore {
            epoch: 1,
            synergy_src: 0,
            power,
            bracket: 3,
            floor: 1,
            structure: 0.5,
            synergy: None,
            saved_under: None,
        };
        store.db().put_scores(&[("d1", old(5.0)), ("d3", old(7.0))]).unwrap();
        let pool =
            || Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default()).with_store(store.clone());
        let mut p = pool();
        let rest = p.add_stored(decks(4), Some(Duration::ZERO), &by_power);
        assert!(p.decks.is_empty());
        assert_eq!(rest.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), vec!["d3", "d1", "d0", "d2"]);
        assert_eq!(p.stats.scoring, 4);
        // Without a budget everything is scored before returning, and the scores are kept.
        let rest = pool().add_stored(decks(4), None, &by_power);
        assert!(rest.is_empty());
        let epoch = crate::analysis::score_epoch(&cards, &combos, System::LATEST);
        assert!(store.db().scores(&["d0", "d3"]).unwrap().iter().all(|s| s.is_some_and(|s| s.epoch == epoch)));
        // Next time they're all current: in at once, whatever the budget.
        let mut p = pool();
        assert!(p.add_stored(decks(4), Some(Duration::ZERO), &by_power).is_empty());
        assert_eq!(p.decks.len(), 4);
    }

    #[test]
    fn a_feed_scores_the_backlog_then_the_fetched_decks() {
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let mut pool =
            Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats { scoring: 3, ..Default::default() });
        let (tx, rx) = mpsc::channel();
        let fetcher = Fetcher { rx, cancel: Arc::new(AtomicBool::new(false)), outcomes: mpsc::channel().0 };
        let mut fetched = decks(5).split_off(3);
        tx.send(FetchEvent::Deck(Box::new(fetched.remove(0)))).unwrap();
        tx.send(FetchEvent::StoredDeck(Box::new(fetched.remove(0)))).unwrap();
        tx.send(FetchEvent::Done).unwrap();
        std::thread::scope(|s| {
            let feed = Feed::start(s, pool.scorer(), decks(3), Some(fetcher));
            pool.drain(feed);
        });
        let ids: Vec<&str> = pool.decks.iter().map(|e| e.deck.id.as_str()).collect();
        assert_eq!(ids, vec!["d0", "d1", "d2", "d3", "d4"]);
        assert_eq!((pool.stats.scoring, pool.stats.fetched, pool.stats.cached), (0, 1, 1));
        // Dropping a feed stops its thread even while the fetcher is still quiet.
        let (_tx, rx) = mpsc::channel();
        let quiet = Fetcher { rx, cancel: Arc::new(AtomicBool::new(false)), outcomes: mpsc::channel().0 };
        std::thread::scope(|s| drop(Feed::start(s, pool.scorer(), vec![], Some(quiet))));
    }

    #[test]
    fn card_filters_keep_matching_decks_only() {
        let mut eq = creature("Bonesplitter");
        eq.type_line = "Artifact — Equipment".into();
        let cards = CardDb::new(vec![creature("Alpha One"), eq, creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let filter = match "equipment=1+".parse::<crate::filters::Filter>().unwrap() {
            crate::filters::Filter::Cards(c) => c.compile(&cards, &NO_TAGS).unwrap(),
            _ => unreachable!(),
        };
        let mut pool =
            Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default()).with_filters(vec![filter]);
        let deck = |card: &str| Deck {
            commanders: vec!["Alpha One".into()],
            cards: [(card.to_string(), 1)].into(),
            ..Default::default()
        };
        pool.add(deck("Bonesplitter"));
        pool.add(deck("Grizzly Bears"));
        assert_eq!(pool.decks.len(), 1);
        assert_eq!(pool.decks[0].matches[0].count, 1);
        let details = pool.details(0);
        assert_eq!((details.matches[0].count, details.card_count), (1, 2));
        assert_eq!(pool.stats.unmatched, 1);
        assert!(pool.stats.summary().ends_with("1 didn't match"));
    }

    #[test]
    fn the_fetcher_hears_how_its_decks_did_against_the_card_filters() {
        let mut eq = creature("Bonesplitter");
        eq.type_line = "Artifact — Equipment".into();
        let cards = CardDb::new(vec![creature("Alpha One"), eq, creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let filter = match "equipment=1+".parse::<crate::filters::Filter>().unwrap() {
            crate::filters::Filter::Cards(c) => c.compile(&cards, &NO_TAGS).unwrap(),
            _ => unreachable!(),
        };
        let mut pool =
            Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default()).with_filters(vec![filter]);
        let deck = |id: &str, card: &str| Deck {
            id: id.into(),
            commanders: vec!["Alpha One".into()],
            cards: [(card.to_string(), 1)].into(),
            ..Default::default()
        };
        let (heard_tx, heard) = mpsc::channel();
        let (passes, fails) = (deck("passes", "Bonesplitter"), deck("fails", "Grizzly Bears"));
        let fetcher = Fetcher::start(move |w| {
            w.send(FetchEvent::StoredDeck(Box::new(passes)));
            w.send(FetchEvent::StoredDeck(Box::new(fails)));
            for _ in 0..2 {
                let outcome = w.outcomes.recv_timeout(Duration::from_secs(10)).expect("no outcome came back");
                heard_tx.send(outcome).unwrap();
            }
        });
        std::thread::scope(|s| {
            let feed = Feed::start(s, pool.scorer(), vec![], Some(fetcher));
            pool.drain(feed);
        });
        let mut heard: Vec<(String, bool)> = heard.try_iter().collect();
        heard.sort();
        assert_eq!(heard, vec![("fails".into(), false), ("passes".into(), true)]);
    }

    #[test]
    fn favorites_are_marked_in_the_deck_database() {
        let dir = tempfile::tempdir().unwrap();
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let pool = |store: Option<&DeckStore>| {
            let p = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default());
            let mut p = match store {
                Some(s) => p.with_store(s.clone()).with_favorites(s.db().favorites().unwrap()),
                None => p,
            };
            p.add_many(decks(3));
            p
        };
        let mut p = pool(Some(&store));
        assert!(p.keeps_favorites() && !p.is_favorite(1));
        assert!(p.toggle_favorite(1).unwrap());
        assert!(p.toggle_favorite(2).unwrap());
        assert!(!p.toggle_favorite(2).unwrap());
        assert!(p.is_favorite(1) && !p.is_favorite(2));
        assert_eq!(store.db().favorites().unwrap(), vec!["d1"]);
        // The next run starts with them.
        let p = pool(Some(&store));
        assert_eq!((p.is_favorite(0), p.is_favorite(1)), (false, true));
        // A local list has nowhere to keep the mark.
        let mut p = pool(None);
        assert!(!p.keeps_favorites() && p.toggle_favorite(0).is_err());
    }

    #[test]
    fn stored_decks_come_after_their_commanders_data() {
        let cards = CardDb::new(vec![creature("Alpha One"), creature("Grizzly Bears")]);
        let combos = ComboDb::empty();
        let dir = tempfile::tempdir().unwrap();
        let http = Arc::new(Http::new(dir.path().join("http"), true));
        let mut ds = decks(3);
        let other = ds.split_off(2);
        let groups = vec![("alpha-one".to_string(), ds), ("beta-two".to_string(), other)];
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        let fetcher = Fetcher::spawn_stored(http, store.clone(), LandChoice::Stored, groups);
        let mut seen = Vec::new();
        while let Some(e) = fetcher.next() {
            seen.push(match e {
                FetchEvent::Table { slug, eligible, .. } => format!("table {slug} {eligible}"),
                FetchEvent::Commander { slug, .. } => format!("data {slug}"),
                FetchEvent::StoredDeck(d) => d.id,
                FetchEvent::Done => "done".into(),
                _ => "other".into(),
            });
        }
        assert_eq!(
            seen,
            vec!["table alpha-one 2", "data alpha-one", "d0", "d1", "table beta-two 1", "data beta-two", "d2", "done"]
        );
        let mut pool = Pool::new(
            &cards,
            &combos,
            &NO_TAGS,
            HashMap::new(),
            PoolStats { commanders_total: 2, ..Default::default() },
        );
        let fetcher = Fetcher::spawn_stored(
            Arc::new(Http::new(dir.path().join("http"), true)),
            store,
            LandChoice::Stored,
            vec![("alpha-one".to_string(), decks(2))],
        );
        std::thread::scope(|s| {
            let feed = Feed::start(s, pool.scorer(), vec![], Some(fetcher));
            pool.drain(feed);
        });
        assert_eq!((pool.decks.len(), pool.stats.cached, pool.stats.listed), (2, 2, 0));
    }

    #[test]
    fn a_search_for_named_cards_passes_on_the_stored_decks_that_play_them_within_its_limits() {
        let land =
            |name: &str| Card { name: name.into(), type_line: "Basic Land — Forest".into(), ..Default::default() };
        let artifact = |name: &str| Card { name: name.into(), type_line: "Artifact".into(), ..Default::default() };
        let db = CardDb::new(vec![
            creature("Alpha One"),
            creature("Beta Two"),
            creature("Grizzly Bears"),
            land("Forest"),
            artifact("Sol Ring"),
            artifact("Arcane Signet"),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let store = DeckStore::open(&dir.path().join("decks.sqlite"), dir.path().join("pages")).unwrap();
        // A whole deck: its commander, the cards named, creatures and 36 lands, 100 cards.
        let deck = |id: &str, commander: &str, named: &[&str], price: f64| {
            let mut cards: std::collections::BTreeMap<String, u32> = named.iter().map(|c| (c.to_string(), 1)).collect();
            cards.insert("Grizzly Bears".into(), 63 - named.len() as u32);
            cards.insert("Forest".into(), 36);
            Deck {
                id: id.into(),
                commanders: vec![commander.into()],
                cards,
                meta: edh_data::deck::DeckMeta {
                    savedate: Some(format!("2026-0{}-01", id.len())),
                    price: Some(price),
                    ..Default::default()
                },
            }
        };
        let both = ["Sol Ring", "Arcane Signet"];
        let decks = [
            deck("b1", "Beta Two", &both, 100.0),
            deck("a1", "Alpha One", &both, 100.0),
            deck("a22", "Alpha One", &both, 200.0),
            deck("a333", "Alpha One", &both, 9000.0),
            deck("a4", "Alpha One", &["Sol Ring"], 100.0),
        ];
        store.db().put_many(&decks.iter().map(|d| (d, "{}")).collect::<Vec<_>>(), 1).unwrap();
        let opts = SelectOptions {
            brackets: edh_data::deck::BracketRange::new(2, 3),
            system: edhrec::TABLE_BRACKETS,
            declared_only: false,
            max_price: Some(1000.0),
            price_ceiling: false,
            max_salt: None,
            tags: vec![],
            since: None,
            types: vec![],
            priors: vec![],
            budget: 10,
        };
        let how = SearchOptions {
            scan: 0,
            miss_after: 1,
            widen_every: 0,
            keep_going: false,
            lands: LandChoice::Stored,
            rule: FetchRule::Spread,
        };
        let lookup = StoredLookup::new(both.iter().map(|c| c.to_string()).collect(), 2, &db);

        let (tx, _rx) = mpsc::channel();
        let sink = Sink { tx, stop: Arc::new(AtomicBool::new(false)) };
        let mut found = Vec::new();
        let went_on = look_up_stored(&sink, &store, &lookup, &opts, &mut |slug, decks| {
            found.push((slug, decks.into_iter().map(|d| d.id).collect::<Vec<_>>()));
            true
        });
        assert!(went_on, "nothing asked the look to stop");
        assert_eq!(
            found,
            [("alpha-one".to_string(), vec!["a22".to_string(), "a1".into()]), ("beta-two".into(), vec!["b1".into()])],
            "the commander with the most matching decks first, newest first; a deck over the price limit or \
             with one of the two cards stays out"
        );

        // Offline, nothing cached: each commander's side data is loaded (to nothing) before its decks.
        let http = Arc::new(Http::new(dir.path().join("http"), true));
        let prep = SearchPrep {
            themes: vec![],
            theme_words: vec![],
            mentions: vec![],
            mentioning: vec![],
            seed: PackageSeed::default(),
            wanted: "decks with both".into(),
        };
        let fetcher = Fetcher::spawn_search(http, store, prep, opts, how, Some(lookup));
        let mut seen = Vec::new();
        while let Some(e) = fetcher.next() {
            match e {
                FetchEvent::Commander { slug, .. } => seen.push(format!("data {slug}")),
                FetchEvent::StoredDeck(d) => seen.push(d.id),
                FetchEvent::Done => break,
                _ => {}
            }
        }
        assert_eq!(
            seen,
            ["data alpha-one", "a22", "a1", "data beta-two", "b1"],
            "the search should pass on every stored deck the look found, its commander's data first"
        );
    }

    fn candidate(slug: &str, prior: Option<f64>) -> Candidate {
        let commander = ListedCommander { name: slug.into(), slug: slug.into(), num_decks: 0, potential_decks: 0 };
        Candidate { commander, prior }
    }

    #[test]
    fn the_queue_scans_in_the_order_the_candidates_are_merged() {
        let playing = vec![candidate("p1", Some(0.5)), candidate("both", Some(0.4)), candidate("p2", Some(0.3))];
        let listed =
            |slug: &str| ListedCommander { name: slug.into(), slug: slug.into(), num_decks: 0, potential_decks: 0 };
        let suggested = vec![listed("s1"), listed("both"), listed("s2"), listed("s3")];
        let merged = merge_candidates(&playing, &suggested, usize::MAX);
        let mut queue = Queue::new(playing, suggested);
        assert_eq!(queue.len(), merged.len(), "a commander on both lists is one candidate");
        let popped: Vec<Candidate> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(popped, merged, "the queue should scan in the order merge_candidates gives");
    }

    #[test]
    fn a_commander_from_the_deck_database_takes_its_place_by_its_estimate() {
        let mut queue = Queue::new(vec![candidate("likely", Some(0.5)), candidate("unlikely", Some(0.01))], []);
        queue.insert(candidate("stored", Some(0.2)));
        queue.insert(candidate("likely", Some(0.9)));
        let order: Vec<String> = std::iter::from_fn(|| queue.pop()).map(|c| c.commander.slug).collect();
        assert_eq!(
            order,
            ["likely", "stored", "unlikely"],
            "it should go between the likelier and the less likely, and one queued already keeps its place"
        );
    }

    #[test]
    fn a_commander_no_card_page_lists_is_estimated_from_its_own_page_or_goes_last() {
        use crate::package::Package;
        use edh_data::edhrec::CardStat;
        let seed = PackageSeed::new(vec![Package { cards: vec!["A".into(), "B".into()], min: 2 }]);
        let stored =
            ListedCommander { name: "Stored".into(), slug: "stored".into(), num_decks: 40, potential_decks: 0 };
        let page = CommanderPage {
            cards: [("A", 0.8), ("B", 0.7)]
                .map(|(n, inclusion)| (n.to_string(), CardStat { inclusion, ..Default::default() }))
                .into(),
            ..Default::default()
        };
        let with_page = seed.candidate_for(&stored, Some(&page)).prior.unwrap();
        let without = seed.candidate_for(&stored, None).prior.unwrap();
        assert!(with_page > 0.4, "its own page says most of its decks play both: {with_page}");
        assert!(without < 0.01, "unchecked, it should go last, however many stored decks it has: {without}");
    }

    #[test]
    fn a_stored_deck_is_judged_for_its_commander_once_its_table_lists_it() {
        let mut plan = SearchPlan::new(1, 0);
        let mut owners = Owners::default();
        owners.outcome("listed".into(), false, &mut plan);
        owners.outcome("found only".into(), true, &mut plan);
        let i = plan.add(Scanned { eligible: 5, stored: 1, queued: 4, prior: Some(0.5) });
        let before = plan.pass_rate(i);
        owners.own("listed", i, &mut plan);
        assert!(plan.pass_rate(i) < before, "the failure heard before the table was scanned should count");
        let after = plan.pass_rate(i);
        owners.outcome("listed".into(), true, &mut plan);
        assert!(plan.pass_rate(i) > after, "later outcomes of its decks count for it too");
        let judged = plan.pass_rate(i);
        owners.outcome("other".into(), true, &mut plan);
        assert_eq!(plan.pass_rate(i), judged, "a deck its table doesn't list says nothing about it");
    }

    #[test]
    fn a_search_orders_the_card_pages_commanders_by_their_own_pages() {
        use crate::package::Package;
        use edh_data::edhrec::CardPage;
        let listed = |slug: &str, num_decks: u64| ListedCommander {
            name: slug.into(),
            slug: slug.into(),
            num_decks,
            potential_decks: 1000,
        };
        let mut seed = PackageSeed::new(vec![Package { cards: vec!["A".into(), "B".into()], min: 2 }]);
        seed.add_page("A", &CardPage { commanders: vec![listed("x", 500), listed("y", 400)], cutoff: 400 });
        seed.add_page("B", &CardPage { commanders: vec![listed("x", 100)], cutoff: 100 });
        let suggested = vec![listed("t1", 0), listed("t2", 0)];
        let candidates = SearchCandidates { seed, suggested };
        let slugs = |c: &[Candidate]| c.iter().map(|c| c.commander.slug.clone()).collect::<Vec<_>>();
        let by_card_pages = candidates.ordered(|_| None);
        assert_eq!(slugs(&by_card_pages), ["x", "t1", "y", "t2"], "x is on both cards' pages");
        // y's own page says most of its decks play B too.
        let mut read = Vec::new();
        let by_own_pages = candidates.ordered(|c| {
            read.push(c.slug.clone());
            (c.slug == "y").then(|| CommanderPage {
                cards: [("A", 0.4), ("B", 0.9)]
                    .map(|(n, inclusion)| (n.to_string(), CardStat { inclusion, ..Default::default() }))
                    .into(),
                ..Default::default()
            })
        });
        assert_eq!(read, ["y"], "x is on every card's page: its own page would add nothing");
        assert_eq!(slugs(&by_own_pages), ["y", "t1", "x", "t2"]);
        let from_cards = |c: &[Candidate], n: usize| c[..n].iter().filter(|c| c.prior.is_some()).count();
        for n in 1..=4 {
            assert_eq!(
                from_cards(&by_card_pages, n),
                from_cards(&by_own_pages, n),
                "the first line counts the card pages' commanders among the first {n} before their own pages are read"
            );
        }
    }

    #[test]
    fn search_events_update_stats() {
        let cards = CardDb::new(vec![]);
        let combos = ComboDb::empty();
        let mut pool = Pool::new(
            &cards,
            &combos,
            &NO_TAGS,
            HashMap::new(),
            PoolStats { commanders_total: 2, ..Default::default() },
        );
        assert!(pool.stats.scanning());
        pool.apply(FeedEvent::Fetch(FetchEvent::Table { slug: "a".into(), listed: 100, eligible: 10 }));
        pool.apply(FeedEvent::Fetch(FetchEvent::Table { slug: "b".into(), listed: 50, eligible: 5 }));
        pool.apply(FeedEvent::Fetch(FetchEvent::Queued(7)));
        assert!(!pool.stats.scanning());
        assert_eq!((pool.stats.listed, pool.stats.eligible, pool.stats.queued), (150, 15, 7));
        assert!(pool.stats.summary().starts_with("2 commanders, 150 on EDHREC, 15 eligible"));
    }

    #[test]
    fn a_search_says_what_it_is_getting_ready_until_it_starts() {
        let cards = CardDb::new(vec![]);
        let combos = ComboDb::empty();
        let mut pool = Pool::new(&cards, &combos, &NO_TAGS, HashMap::new(), PoolStats::default());
        pool.apply(FeedEvent::Fetch(FetchEvent::Step("loading EDHREC's theme list".into())));
        assert_eq!(pool.stats.preparing.as_deref(), Some("loading EDHREC's theme list"));
        assert!(!pool.stats.scanning(), "nothing to scan until the search is ready");
        let note = pool.apply(FeedEvent::Fetch(FetchEvent::Searching { note: "searching 4".into(), commanders: 4 }));
        assert_eq!(note.as_deref(), Some("searching 4"), "the search's first line should be shown");
        assert_eq!(pool.stats.preparing, None, "ready: nothing more to say about getting ready");
        assert!(pool.stats.scanning() && pool.stats.commanders_total == 4, "its 4 tables are to scan");
    }
}
