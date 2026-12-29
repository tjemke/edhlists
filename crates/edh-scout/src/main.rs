use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use edh_brackets::System;
use edh_data::archidekt;
use edh_data::cards::CardDb;
use edh_data::combos::ComboDb;
use edh_data::config::Paths;
use edh_data::deck::{BracketRange, Deck, parse_decklist};
use edh_data::edhrec::{self, ListedCommander};
use edh_data::forge::ForgeSource;
use edh_data::http::{Http, OfflineMiss};
use edh_data::precons::PreconDb;
use edh_data::progress::{Lines, Progress};
use edh_data::sync::{SyncWhat, ensure_databases, sync};
use edh_data::tags::Tags;
use edh_data::text::{commander_slug, front_face, since_date, slugify};
use edh_scout::analysis::LandChoice;
use edh_scout::config::{Config, PaneLayout, SearchConfig, cap, no_limit};
use edh_scout::export::{self, ExportFormat, ReportInput};
use edh_scout::filters::{self, CardFilter, CompiledFilter, CountColumn, Filter, Heading};
use edh_scout::package::PackageSeed;
use edh_scout::plan::FetchRule;
use edh_scout::rank::{RankMode, Target, Weights, hoist, mix, parse_range, rank};
use edh_scout::scout::{
    self as scout, Feed, Fetcher, Pool, PoolStats, Prepared, ScoutOptions, SearchCandidates, SearchOptions,
    StoredLookup, load_commander_sources, load_salt, prepare,
};
use edh_scout::select::{self, SelectOptions};
use edh_scout::status::Status;
use edh_scout::{mana, picker, plain, tui, view};
use edh_store::{DeckStore, Retired};

/// Find well-rounded, fun Commander decklists on EDHREC.
///
/// Decks are scored with EDHPowerLevel's power level and bracket (computed locally), supplemented
/// by EDHREC's salt score, a deckbuilding-template check and synergy with the commander.
#[derive(Parser)]
#[command(name = "edh-scout", version, max_term_width = 100)]
struct Cli {
    /// Never touch the network: use only cached pages and the local databases.
    #[arg(long, global = true)]
    offline: bool,
    /// Where downloads and the cache live [default: $XDG_CACHE_HOME/edh-scout, or
    /// $EDH_SCOUT_CACHE].
    #[arg(long, global = true, value_name = "DIR")]
    cache_dir: Option<PathBuf>,
    /// Where fetched decklists are kept [default: $XDG_STATE_HOME/edh-scout, or $EDH_SCOUT_STATE].
    #[arg(long, global = true, value_name = "DIR")]
    state_dir: Option<PathBuf>,
    /// Config file [default: $XDG_CONFIG_HOME/edh-scout/config.toml, or $EDH_SCOUT_CONFIG].
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)] // parsed once at startup
enum Command {
    /// Pull EDHREC decklists for a commander and rank them for your table.
    Scout(ScoutArgs),
    /// Browse the decks you marked as favorites (`*` in the browser), across commanders.
    Favorites(FavoritesArgs),
    /// Score a local decklist file, or an EDHREC deck (which is kept in the deck database).
    Check(CheckArgs),
    /// Download/refresh the card (Scryfall) and combo (Commander Spellbook) databases.
    Sync(SyncArgs),
}

#[derive(Args)]
struct TargetArgs {
    /// Target Commander brackets, e.g. 3 or 2-3 [default: 2-3, or the config's search.brackets].
    #[arg(short, long, value_name = "RANGE")]
    brackets: Option<String>,
    /// Target EDHPowerLevel score band, e.g. 5.5-7 [default: the config's search.power unless
    /// --brackets is given, else derived from the brackets].
    #[arg(short, long, value_name = "RANGE")]
    power: Option<String>,
    /// Which Commander Brackets the brackets mean: latest (Wizards' update of 2026-12-14:
    /// Exhibition, Battlecruiser, Clash, High-Power, Unlimited) or 2026-02-09 (as they stood before
    /// it: Exhibition, Core, Upgraded, Optimized, cEDH) [default: latest, or the config's
    /// search.bracket_system].
    #[arg(long, value_name = "SYSTEM")]
    bracket_system: Option<String>,
}

#[derive(Args)]
struct LandArgs {
    /// What Power* prices a deck's lands against: the commander's average land over its stored
    /// decks (stored), EDHREC's average deck (edhrec), EDHREC's expensive average deck, a mana base
    /// of shocks, fetches and the like (expensive), or Wizards' precons of its colours (precon,
    /// after `edh-scout sync --precons`); auto takes the stored decks once there are 100, EDHREC's
    /// average deck until then [default: auto, or the config's search.lands].
    #[arg(long, value_enum, value_name = "WHICH")]
    lands: Option<LandChoice>,
}

#[derive(Args)]
struct ScoutArgs {
    /// Commander name, quoted or not (jodah the unifier). Partial names work; if several
    /// commanders match you get to pick. May be left out when -T filters are given: then decks are
    /// searched across commanders.
    #[arg(required_unless_present = "types", value_name = "COMMANDER")]
    commander: Vec<String>,
    /// Second commander (partner, background, ...).
    #[arg(long, requires = "commander")]
    partner: Option<String>,
    /// Override the EDHREC page slug, e.g. kraum-ludevics-opus-tymna-the-weaver.
    #[arg(long, requires = "commander")]
    slug: Option<String>,
    /// How many cards of a kind, repeatable; all must match. EDHREC's counts are free and checked
    /// before fetching: creatures, instants, sorceries, spells, artifacts, enchantments,
    /// planeswalkers, battles, lands (planeswalkers=10+, creatures=..5). Anything else is counted
    /// in the 99 once a deck is fetched: a type-line word (equipment=10+, legendary=25+), a role
    /// (ramp=15+, draw, removal, wipes) or a Scryfall search ('o:"create a treasure"=6+',
    /// 'otag:sweeper=4+'). Ranges: 10+, ..5, 25-40, 36; q or quiet after one (=1q) filters without
    /// a column or a line in the details. Without a range (-T equipment) a decklist
    /// count only adds a column (so does c=w, whose = is the search's: c=w=1+ filters). With a commander it narrows that commander's decks; without one
    /// it searches across commanders.
    #[arg(short = 'T', long = "type", value_name = "WHAT[=RANGE]")]
    types: Vec<String>,
    /// Searching across commanders: how many commanders' deck tables to scan first (1 request
    /// each). More are scanned, a few at a time, when too few of them have matching decks
    /// [default: 30, or the config's search.commanders].
    #[arg(long, value_name = "N")]
    commanders: Option<usize>,
    /// Searching across commanders: how many of a commander's decks may fail the card filters,
    /// none passing, before it counts as a miss; too many misses widen the search. Higher gives
    /// each commander longer and widens later [default: 3, or the config's search.miss_after].
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    miss_after: Option<u32>,
    /// Searching across commanders: how many decks to fetch between one widening of the search
    /// and the next; higher widens more slowly, 0 never [default: 5, or the config's
    /// search.widen_every].
    #[arg(long, value_name = "N")]
    widen_every: Option<usize>,
    #[command(flatten)]
    target: TargetArgs,
    #[command(flatten)]
    lands: LandArgs,
    /// How to rank decks [default: fit, or the config's search.rank].
    #[arg(short, long, value_enum)]
    rank: Option<RankMode>,
    /// Searching across commanders: rank by score alone, instead of interleaving commanders so
    /// one with many decks doesn't fill the list (`m` toggles this in the browser).
    #[arg(long)]
    no_mix: bool,
    /// Weights for --rank combined [default: fit=0.5,salt=0.2,structure=0.15,synergy=0.15, or the
    /// config's search.weights].
    #[arg(long, value_name = "WEIGHTS")]
    weights: Option<String>,
    /// New decklists to fetch this run (decks fetched before are reused for free) [default: 60, or
    /// the config's search.fetch].
    #[arg(short = 'n', long, value_name = "N")]
    fetch: Option<usize>,
    /// Seconds between deck page requests to EDHREC (minimum 2).
    #[arg(long, default_value_t = 2.0, value_name = "SECS")]
    deck_delay: f64,
    /// Skip decks priced above this (USD, EDHREC's estimate), or `any` for no cap at all [default:
    /// the config's search.max_price, else no cap; with --price, the 90th percentile of the decks
    /// EDHREC places in the target brackets].
    #[arg(long, value_name = "USD", value_parser = cap)]
    max_price: Option<f64>,
    /// Skip decks with an EDHREC salt score above this, or `any` for no cap at all [default: the
    /// config's search.max_salt, else the 90th percentile of the decks EDHREC places in the target
    /// brackets, once there are 20 of them; none under --bracket-system 2026-02-09].
    #[arg(long, value_name = "SALT", value_parser = cap)]
    max_salt: Option<f64>,
    /// Only decks tagged with this EDHREC theme (repeatable).
    #[arg(short, long = "tag", value_name = "THEME")]
    tags: Vec<String>,
    /// Only decks EDHREC places in the target brackets (since Wizards' update of 2026-12-14, its
    /// own estimate for every deck, no longer what owners declared) [default: off, or the config's
    /// search.declared_only].
    #[arg(long, overrides_with = "no_declared_only")]
    declared_only: bool,
    /// Also decks EDHREC doesn't place in the target brackets, despite the config's
    /// search.declared_only.
    #[arg(long, overrides_with = "declared_only")]
    no_declared_only: bool,
    /// Only decks saved since this date (YYYY-MM-DD) or within this many days, or `any` for decks
    /// of any age [default: the config's search.since, else any].
    #[arg(long, value_name = "DATE|DAYS")]
    since: Option<String>,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Args)]
struct OutputArgs {
    /// Print a table instead of opening the interactive browser.
    #[arg(long)]
    plain: bool,
    /// Decks to list in plain output and in exported reports.
    #[arg(long, default_value_t = 20, value_name = "N")]
    top: usize,
    /// Write report.md and the top decklists here (in the browser: where `e`/`E` export to).
    #[arg(short, long, value_name = "DIR")]
    export: Option<PathBuf>,
    /// Decklist file format for exports.
    #[arg(long, value_enum, default_value_t = ExportFormat::Plain)]
    format: ExportFormat,
    /// Show EDHREC's deck prices, and let price help pick which decks to fetch. Off by default:
    /// a deck's price is usually one or two cards and says little about how it plays.
    #[arg(long)]
    price: bool,
}

#[derive(Args)]
struct FavoritesArgs {
    #[command(flatten)]
    target: TargetArgs,
    #[command(flatten)]
    lands: LandArgs,
    /// How to rank decks [default: fit, or the config's search.rank].
    #[arg(short, long, value_enum)]
    rank: Option<RankMode>,
    /// Interleave commanders so one with many favorites doesn't fill the list (`m` toggles this
    /// in the browser).
    #[arg(long)]
    mix: bool,
    /// Weights for --rank combined [default: fit=0.5,salt=0.2,structure=0.15,synergy=0.15, or the
    /// config's search.weights].
    #[arg(long, value_name = "WEIGHTS")]
    weights: Option<String>,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Args)]
struct CheckArgs {
    /// Decklist file (plain, MTGA, Moxfield or Archidekt text export), `-` for a list on standard
    /// input, or a link to a deck: on EDHREC a deck (https://edhrec.com/deckpreview/<hash>, or the
    /// hash alone), precon (/precons/<name>), average deck (/commanders/<name>/average-deck, also
    /// /budget/…, /bracket-3/…, a theme) or an article's decklist (/articles/<name>); on Archidekt
    /// a deck (https://archidekt.com/decks/<id>) or an article's list (/articles/…). An EDHREC
    /// deck is fetched (1 request, none if it was fetched before) and kept in the deck database,
    /// like scout's; the others aren't kept.
    #[arg(value_name = "FILE|LINK")]
    file: PathBuf,
    /// Commander, if the list doesn't mark one (repeat for partners).
    #[arg(short, long = "commander", value_name = "COMMANDER")]
    commanders: Vec<String>,
    /// Count cards of a kind in the list, repeatable: equipment, ramp, 'otag:sweeper',
    /// 'o:"create a treasure"' (as for scout -T). With a range (equipment=10+) the count is
    /// checked against it.
    #[arg(short = 'T', long = "type", value_name = "WHAT[=RANGE]")]
    types: Vec<String>,
    #[command(flatten)]
    target: TargetArgs,
    #[command(flatten)]
    lands: LandArgs,
    /// Print instead of opening the interactive browser.
    #[arg(long)]
    plain: bool,
    /// Show EDHREC's deck price.
    #[arg(long)]
    price: bool,
}

#[derive(Args)]
struct SyncArgs {
    /// Only the card database.
    #[arg(long, conflicts_with = "combos")]
    cards: bool,
    /// Only the combo database.
    #[arg(long, conflicts_with = "forge")]
    combos: bool,
    /// Only Forge's card scripts, for the mana goldfish (skipped when a directory of them is
    /// configured: `[goldfish] forge_cards` or EDH_SCOUT_FORGE_CARDS).
    #[arg(long, conflicts_with = "cards")]
    forge: bool,
    /// Only the lands of Wizards' Commander precons, for `--lands precon` (from MTGJSON; only
    /// decks not seen before are downloaded).
    #[arg(long, conflicts_with_all = ["cards", "combos", "forge"])]
    precons: bool,
    /// Rebuild from the downloads already on disk instead of fetching new ones.
    #[arg(long)]
    rebuild: bool,
}

/// What `Power*` prices lands against, with the precons when it's theirs.
struct Lands {
    choice: LandChoice,
    precons: Option<PreconDb>,
}

/// `--lands`, or else the config's; with precons, their database (a note says how to get it when
/// it's missing, and `Power*` stays blank).
fn lands_from(args: &LandArgs, search: &SearchConfig, paths: &Paths, status: &Status) -> Lands {
    let choice = args.lands.unwrap_or(search.lands);
    let precons = (choice == LandChoice::Precon).then(|| PreconDb::load(&paths.precons_db())).and_then(|r| match r {
        Ok(db) => Some(db),
        Err(_) => {
            status.note("note: no precon lands yet (`edh-scout sync --precons` downloads them); Power* stays blank");
            None
        }
    });
    Lands { choice, precons }
}

/// The target, from the options or else the config. The config's power band goes with its
/// brackets: with `--brackets` alone, the band is derived from those brackets.
fn target_from(args: &TargetArgs, search: &SearchConfig) -> Result<Target> {
    let brackets = BracketRange::parse(args.brackets.as_deref().unwrap_or(&search.brackets)).context("--brackets")?;
    let power = args.power.as_deref().or(search.power.as_deref().filter(|_| args.brackets.is_none()));
    let band = power.map(parse_range::<f64>).transpose().context("--power")?;
    let system = match &args.bracket_system {
        Some(s) => System::parse(s).context("--bracket-system")?,
        None => search.bracket_system,
    };
    Ok(Target::new(brackets, band).with_system(system))
}

/// `--weights`, else the config's, else the defaults.
fn weights_from(arg: Option<&str>, search: &SearchConfig) -> Result<Weights> {
    arg.or(search.weights.as_deref()).map_or(Ok(Weights::default()), |w| w.parse().context("--weights"))
}

fn interactive(plain: bool) -> bool {
    !plain && std::io::stdout().is_terminal()
}

/// Columns to wrap plain output to: the terminal's, or none when stdout is piped.
fn terminal_width() -> Option<usize> {
    if !std::io::stdout().is_terminal() {
        return None;
    }
    ratatui::crossterm::terminal::size().ok().map(|(w, _)| w as usize)
}

fn color() -> bool {
    std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

/// An exact or unambiguous name resolves directly; otherwise the user picks interactively (or, when
/// there's no terminal to ask on, gets the candidates in the error).
fn resolve_commander(cards: &CardDb, query: &str, role: &str, status: &Status) -> Result<String> {
    let candidates = match cards.find_commander(query) {
        Ok(c) => return Ok(c.name.clone()),
        Err(candidates) => candidates,
    };
    if picker::can_pick() {
        return match status.suspend(|| picker::pick(cards, role, query))? {
            Some(c) => {
                status.note(&format!("{role}: {}", c.name));
                Ok(c.name.clone())
            }
            None => bail!("no {role} picked"),
        };
    }
    if candidates.is_empty() {
        bail!("no {role} matches '{query}'");
    }
    let names: Vec<&str> = candidates.iter().take(15).map(|c| c.name.as_str()).collect();
    let more = candidates.len().saturating_sub(names.len());
    bail!(
        "'{query}' matches {} {role}s; run in a terminal to pick one, or be more specific:\n  {}{}",
        candidates.len(),
        names.join("\n  "),
        if more > 0 { format!("\n  … and {more} more") } else { String::new() }
    )
}

/// How long the browser waits for stored decks to be scored (after a `sync`, or the first time)
/// before it opens with the decks that are ready; the rest join the list as they're done.
const START_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

/// A scout in progress: decks so far, and the background work still filling them in.
struct Session<'a> {
    /// The title, in pieces the browser's header can shorten ([`Heading::full`] in reports).
    heading: Heading,
    /// Default export directory name (`edh-scout-<name>`).
    name: String,
    pool: Pool<'a>,
    fetcher: Option<Fetcher>,
    /// Stored decks still to be scored, best first.
    backlog: Vec<Deck>,
    show_commander: bool,
    /// Columns for the `-T` card filters' counts.
    count_columns: Vec<CountColumn>,
    /// Where the decks came from, when that's not EDHREC's deck tables (see `tui::Settings`).
    source: Option<String>,
    /// For picking cards in the browser (see `tui::Settings`): the decks' commanders when they're
    /// one commander's, the package searched for, and the other `-T` filters as typed.
    commanders: Vec<String>,
    package: Option<tui::Package>,
    kept_filters: Vec<String>,
}

/// How a session is ranked and shown: what `scout` and `favorites` share.
struct Show<'a> {
    rank: RankMode,
    weights: Weights,
    /// Interleave commanders (when there are several).
    mix: bool,
    output: &'a OutputArgs,
    layout: PaneLayout,
    /// For the browser's status line on opening (see [`filters::count_only_notice`]).
    notice: Option<String>,
    /// The mana goldfish (`[goldfish]`).
    goldfish: mana::Goldfish,
}

/// The mana goldfish as the config file sets it up.
fn goldfish(config: &Config, paths: &Paths) -> mana::Goldfish {
    mana::Goldfish::new(config.goldfish.games, paths, config.goldfish.forge_cards.as_deref())
}

/// The date `--since` asks for, else the config's search.since; `--since any` lifts the config's.
fn since_from(arg: Option<&str>, search: &SearchConfig) -> Result<Option<String>> {
    let Some(s) = arg.map(str::to_string).or_else(|| search.since.as_ref().map(|s| s.arg())) else {
        return Ok(None);
    };
    if no_limit(&s) {
        return Ok(None);
    }
    match since_date(&s) {
        Some(date) => Ok(Some(date)),
        None => bail!("--since takes YYYY-MM-DD, a number of days or `any`, got '{s}'"),
    }
}

/// Gives the terminal back if the browser kept it for a search that won't open (an error).
struct Release;

impl Drop for Release {
    fn drop(&mut self) {
        tui::release();
    }
}

/// Where a search's steps show: on stderr, or on the browser's screen while it's kept for the
/// search (see `tui::Interlude`).
fn status_on<'a>(http: &'a Http, interlude: &'a Option<tui::Interlude>) -> Status<'a> {
    match interlude {
        Some(screen) => Status::drawn(Some(http), Box::new(move |step, notes| screen.show(step, notes))),
        None => Status::new(Some(http)),
    }
}

/// What searches need loaded, once a run: a search the browser starts goes on with them.
struct Loaded {
    cards: CardDb,
    combos: ComboDb,
    tagger: Tags,
    /// Not opened by `check` for a list that isn't EDHREC's.
    store: Option<DeckStore>,
    salt: std::collections::HashMap<String, f64>,
}

/// What a search the browser asked for starts from: the decks the browser had (those that fit
/// show at once, rather than when the search finds them again) and the one it was on.
struct Handover {
    carried: scout::Carried,
    selected: Option<String>,
}

/// A search the browser closed for, and what it hands on.
struct Next {
    search: tui::NewSearch,
    from: Handover,
}

/// `title`: what the search is for, in words, when the browser asked for it; `from`, what it
/// starts from then.
fn run_scout(
    http: &Arc<Http>,
    paths: &Paths,
    config: &Config,
    mut args: ScoutArgs,
    mut title: Option<String>,
    from: Option<(Loaded, Handover)>,
) -> Result<()> {
    let _release = Release;
    let search = &config.search;
    let target = target_from(&args.target, search)?;
    // Only the browser keeps fetching past the budget: plain output waits for the fetcher.
    let keep_fetching = config.tui.keep_fetching && interactive(args.output.plain) && !http.offline();
    let rank = args.rank.unwrap_or(search.rank);
    let weights = weights_from(args.weights.as_deref(), search)?;
    let since = since_from(args.since.as_deref(), search)?;
    // Checked before the databases load, so a typo fails at once.
    args.types.iter().map(|t| t.parse::<Filter>()).collect::<Result<Vec<_>>>().context("-T")?;
    let interlude = tui::Interlude::new(title.clone().unwrap_or_default());
    let status = status_on(http, &interlude);
    let (loaded, mut handover) = match from {
        Some((loaded, handover)) => (Some(loaded), Some(handover)),
        None => (None, None),
    };
    // Loaded by the browser this search comes from, or now.
    let (cards, combos, tagger, store, salt) = match loaded {
        Some(Loaded { cards, combos, tagger, store, salt }) => (cards, combos, tagger, store, Some(salt)),
        None => {
            let (cards, combos) = ensure_databases(http, paths, &status)?;
            (cards, combos, Tags::at(paths.scryfall_tags_raw()), None, None)
        }
    };
    let lands = lands_from(&args.lands, search, paths, &status);
    let tags = theme_tags(http, &args.tags, &status)?;
    http.set_min_gap("edhrec.com", std::time::Duration::from_secs_f64(args.deck_delay.max(2.0)));
    let store = match store {
        Some(store) => store,
        None => open_store(paths, &status)?,
    };
    let salt = match salt {
        Some(salt) => salt,
        None => {
            status.step("loading EDHREC's salt scores");
            load_salt(http)
        }
    };
    drop(status);
    // Each search in turn: the browser can close to start another, from cards picked in it (see
    // `tui::NewSearch`). One that can't start goes back to the one before, saying why.
    let mut previous: Option<(Vec<String>, Option<String>, Vec<String>)> = None;
    let mut failed: Option<String> = None;
    loop {
        let interlude = tui::Interlude::new(title.take().unwrap_or_default());
        let status = status_on(http, &interlude);
        let parsed: Vec<Filter> = args.types.iter().map(|t| t.parse()).collect::<Result<_>>().context("-T")?;
        let (types, card_filters) = filters::split(parsed);
        let notice = failed.take().or_else(|| filters::count_only_notice(&card_filters));
        if let Some(n) = &notice {
            status.note(&format!("note: {n}"));
        }
        let picked = picked_package(&args.types, &cards, &tagger);
        let card_filters = compile_filters(card_filters, &cards, &tagger, &status)?;
        let select = SelectOptions {
            brackets: target.brackets,
            system: target.system,
            declared_only: args.declared_only || (search.declared_only && !args.no_declared_only),
            max_price: args.max_price.or(search.max_price),
            price_ceiling: args.output.price,
            max_salt: args.max_salt.or(search.max_salt),
            tags: tags.clone(),
            since: since.clone(),
            types,
            priors: card_filters.iter().filter_map(|f| f.prior(&cards)).collect(),
            budget: args.fetch.unwrap_or(search.fetch),
        };
        let commander = (!args.commander.is_empty()).then(|| args.commander.join(" "));
        let started = match &commander {
            Some(name) => start_single(
                http,
                &store,
                &cards,
                &combos,
                salt.clone(),
                &args,
                name,
                &target,
                rank,
                &weights,
                select,
                card_filters,
                keep_fetching,
                &lands,
                &tagger,
                &status,
            ),
            None => start_search(
                http,
                &store,
                &cards,
                &combos,
                salt.clone(),
                &target,
                select,
                card_filters,
                SearchOptions {
                    scan: args.commanders.unwrap_or(search.commanders).max(1),
                    miss_after: args.miss_after.map_or(search.miss_after, |n| n as usize),
                    widen_every: args.widen_every.unwrap_or(search.widen_every),
                    keep_going: keep_fetching,
                    lands: lands.choice,
                    rule: FetchRule::Spread,
                },
                &lands,
                &tagger,
                // A package of named cards is looked up in the deck database first, every stored
                // deck that plays enough of it, whoever its commander.
                picked.as_ref().map(|(_, p)| StoredLookup::new(p.cards.clone(), p.min, &cards)),
                &status,
            ),
        };
        let mut session = match (started, previous.take()) {
            (Ok(session), _) => session,
            (Err(e), None) => return Err(e),
            (Err(e), Some((commander, partner, types))) => {
                status.note(&format!("couldn't start that search: {e:#}; back to the one before"));
                failed = Some(format!("couldn't start that search: {e:#}"));
                (args.commander, args.partner, args.types) = (commander, partner, types);
                args.slug = None;
                continue;
            }
        };
        // The decks the browser had that this search would find: on show at once, the cursor on
        // the one it was on. Only decks from the deck database, which a search reads.
        let mut select = None;
        if let Some(Handover { carried, selected }) = handover.take() {
            let slug = (!session.commanders.is_empty()).then(|| commander_slug(&session.commanders));
            session.pool.take_in(carried, |d| {
                store.contains(&d.id) && slug.as_ref().is_none_or(|s| commander_slug(&d.commanders) == *s)
            });
            select = selected;
        }
        drop(status);
        session.package = picked.as_ref().map(|(_, p)| p.clone());
        let at = picked.as_ref().map(|(i, _)| *i);
        session.kept_filters =
            args.types.iter().enumerate().filter(|(i, _)| Some(*i) != at).map(|(_, t)| t.clone()).collect();
        let show = Show {
            rank,
            weights,
            mix: !args.no_mix,
            output: &args.output,
            layout: config.tui.layout,
            notice,
            goldfish: goldfish(config, paths),
        };
        let Some(Next { search: next, from }) = finish(http, session, &show, target, select.as_deref())? else {
            return Ok(());
        };
        handover = Some(from);
        previous = Some((args.commander.clone(), args.partner.clone(), args.types.clone()));
        title = Some(next.describe());
        apply_new_search(&mut args, at, next);
    }
}

/// The `-T` that asks for some of a list of named cards, if one does (the last, if several): the
/// browser's picks, by its index in `types`.
fn picked_package(types: &[String], cards: &CardDb, tagger: &Tags) -> Option<(usize, tui::Package)> {
    types.iter().enumerate().rev().find_map(|(i, t)| {
        let (_, card_filters) = filters::split(vec![t.parse().ok()?]);
        let f = card_filters.into_iter().next()?.compile(cards, tagger).ok()?;
        let named = f.named_cards(cards)?;
        Some((i, tui::Package { cards: named, min: f.filter.min.unwrap_or(1) }))
    })
}

/// Turn `args` into the search the browser asked for: its package in place of the one at `at`
/// (if any), the other filters kept, and its commanders (none: across commanders).
fn apply_new_search(args: &mut ScoutArgs, at: Option<usize>, next: tui::NewSearch) {
    if let Some(i) = at {
        args.types.remove(i);
    }
    if !next.cards.is_empty() {
        args.types.push(filters::names_filter(&next.cards, next.min));
    }
    let mut commanders = next.commanders.into_iter();
    args.commander = commanders.next().into_iter().collect();
    args.partner = commanders.next();
    args.slug = None;
}

/// The deck database. On the first run after upgrading, the deck pages kept in the state
/// directory are read into it and moved to the cache; if the database is ever deleted, it is
/// rebuilt from the pages still in the cache.
fn open_store(paths: &Paths, status: &Status) -> Result<DeckStore> {
    status.step("opening the deck database");
    let store = DeckStore::open(&paths.decks_db(), paths.pages()).context("opening the deck database")?;
    let old = paths.old_decks();
    let from = if old.exists() {
        Some(old.clone())
    } else if store.db().is_empty() {
        Some(paths.pages())
    } else {
        None
    };
    let Some(from) = from else {
        store.reparse(status)?;
        return Ok(store);
    };
    let done = store.import(&from, status).context("reading stored deck pages into the deck database")?;
    if done.decks > 0 {
        status.note(&format!("  read {} stored deck pages into the deck database (once)", done.decks));
    }
    if done.failed > 0 {
        status.note(&format!(
            "  note: {} stored deck pages couldn't be read ({})",
            done.failed,
            done.first_error.unwrap_or_default()
        ));
    }
    if from == old {
        match store.retire_old_pages(&old)? {
            Retired::Moved => status.note(&format!("  moved the deck pages to {}", store.pages().display())),
            Retired::LeftInPlace { bytes } => status.note(&format!(
                "  note: {:.1} GB of deck pages in {} are no longer needed (every deck is in {}); delete them, or \
                 move them to {} to keep them as a cache",
                bytes as f64 / 1e9,
                old.display(),
                paths.decks_db().display(),
                store.pages().display()
            )),
            Retired::Nothing => {}
        }
    }
    store.reparse(status)?;
    Ok(store)
}

/// The `-t` themes as decks are tagged with them, checked against EDHREC's theme list (1 request,
/// cached for a week): a theme it doesn't have would match no deck. Without the list they're used
/// as typed.
fn theme_tags(http: &Http, typed: &[String], status: &Status) -> Result<Vec<String>> {
    if typed.is_empty() {
        return Ok(Vec::new());
    }
    status.step("loading EDHREC's theme list");
    match edhrec::themes(http) {
        Ok(known) if !known.is_empty() => typed.iter().map(|t| select::theme_named(t, &known)).collect(),
        Ok(_) => Ok(typed.to_vec()),
        Err(e) => {
            status.note(&format!("  note: couldn't load EDHREC's theme list to check -t ({e:#})"));
            Ok(typed.to_vec())
        }
    }
}

/// Check the `-T` card filters against the card database (and, for `otag:`, Scryfall Tagger's
/// tag tree, from `tagger`).
fn compile_filters(
    filters: Vec<CardFilter>,
    cards: &CardDb,
    tagger: &Tags,
    progress: &dyn Progress,
) -> Result<Vec<CompiledFilter>> {
    if filters.iter().any(CardFilter::needs_tags) {
        progress.step("reading Scryfall Tagger's tags");
        tagger.index()?;
    }
    filters.into_iter().map(|f| f.compile(cards, tagger)).collect::<Result<_>>().context("-T")
}

/// One commander (optionally narrowed by `-T` filters): its table and stored decks now, the
/// rest in the background.
#[allow(clippy::too_many_arguments)]
fn start_single<'a>(
    http: &Arc<Http>,
    store: &DeckStore,
    cards: &'a CardDb,
    combos: &'a ComboDb,
    salt: std::collections::HashMap<String, f64>,
    args: &ScoutArgs,
    name: &str,
    target: &Target,
    rank_by: RankMode,
    weights: &Weights,
    select: SelectOptions,
    card_filters: Vec<CompiledFilter>,
    keep_fetching: bool,
    lands: &Lands,
    tagger: &'a Tags,
    status: &Status,
) -> Result<Session<'a>> {
    let mut commanders = vec![resolve_commander(cards, name, "commander", status)?];
    if let Some(p) = &args.partner {
        commanders.push(resolve_commander(cards, p, "partner", status)?);
    }
    let slug = args.slug.clone().unwrap_or_else(|| commander_slug(&commanders));
    let names = commanders.iter().map(|c| front_face(c)).collect::<Vec<_>>().join(" + ");
    let heading = filters::heading(&names, " · ", &select.types, &card_filters);
    let title = heading.full();
    status.note(&format!("scouting {title} (edhrec.com/commanders/{slug}) for {} ...", target.describe()));
    // Only the ceilings that apply: a set maximum (from the options or the config) replaces its own.
    let (salt_capped, price_capped) = (select.max_salt.is_none(), select.price_ceiling && select.max_price.is_none());
    let opts = ScoutOptions { commanders, slug: slug.clone(), select, lands: lands.choice };
    let Prepared { decks, sources, mut stats, mut to_fetch, more } = prepare(http, store, &opts, status)?;
    if let Some(c) = stats.ceiling {
        let salt = salt_capped.then(|| format!("salt {:.0}", c.salt));
        let price = price_capped.then(|| format!("${:.0}", c.price));
        let caps: Vec<String> = salt.into_iter().chain(price).collect();
        if !caps.is_empty() {
            status.note(&format!(
                "  decks capped at {} (90th percentile of {} decks EDHREC places in {})",
                caps.join(" / "),
                c.from_decks,
                target.describe().split(" · ").next().unwrap_or("")
            ));
        }
    }
    let count_columns = filters::count_columns(&card_filters);
    if keep_fetching {
        stats.queued = to_fetch.len() + more.len();
    }
    let mut pool = Pool::new(cards, combos, tagger, salt, stats)
        .with_system(target.system)
        .with_filters(card_filters)
        .with_store(store.clone())
        .with_lands(lands.choice, lands.precons.as_ref())
        .with_favorites(store.db().favorites().context("reading the favorites")?);
    pool.add_commander(&slug, sources);
    status.step(&format!("scoring {} stored decks", decks.len()));
    // In the browser, decks that still need scoring after a short wait join the list as they're
    // done; plain output waits for all of them.
    let budget = interactive(args.output.plain).then_some(START_BUDGET);
    let backlog = pool.add_stored(decks, budget, &|s| rank(s, target, rank_by, weights));
    if pool.decks.is_empty() && backlog.is_empty() && to_fetch.is_empty() {
        bail!(if http.offline() {
            "no stored decks to show (offline)".to_string()
        } else if pool.stats.unmatched > 0 {
            format!(
                "none of the {} stored decks passes the card filters, and none are left to fetch",
                pool.stats.unmatched
            )
        } else {
            "no decks matched; loosen the filters".to_string()
        });
    }
    let later = if keep_fetching && !more.is_empty() {
        format!(", then {} more while the browser is open", more.len())
    } else {
        String::new()
    };
    let skipped = if pool.stats.unmatched > 0 {
        format!(" ({} stored ones fail the card filters)", pool.stats.unmatched)
    } else {
        String::new()
    };
    let scoring = if backlog.is_empty() { String::new() } else { format!(", {} more being scored", backlog.len()) };
    status.note(&format!(
        "  {} stored deck(s) ready{skipped}{scoring}, {} to fetch in the background{later}",
        pool.decks.len(),
        to_fetch.len(),
    ));
    if keep_fetching {
        to_fetch.extend(more);
    }
    let fetcher = (!to_fetch.is_empty())
        .then(|| Fetcher::spawn(Arc::clone(http), store.clone(), to_fetch, opts.commanders.clone()));
    let commanders = opts.commanders.clone();
    Ok(Session {
        heading,
        name: slug,
        pool,
        fetcher,
        backlog,
        show_commander: false,
        count_columns,
        source: None,
        commanders,
        package: None,
        kept_filters: Vec::new(),
    })
}

/// No commander: find decks matching the `-T` filters across the commanders EDHREC lists for the
/// matching themes (or its most-built commanders). Deck tables load in the background too.
#[allow(clippy::too_many_arguments)]
fn start_search<'a>(
    http: &Arc<Http>,
    store: &DeckStore,
    cards: &'a CardDb,
    combos: &'a ComboDb,
    salt: std::collections::HashMap<String, f64>,
    target: &Target,
    select: SelectOptions,
    card_filters: Vec<CompiledFilter>,
    how: SearchOptions,
    lands: &Lands,
    tagger: &'a Tags,
    stored: Option<StoredLookup>,
    status: &Status,
) -> Result<Session<'a>> {
    if select.types.is_empty() && !card_filters.iter().any(|f| f.filter.has_range()) {
        bail!("searching across commanders needs a -T with a range, like equipment=10+ (or name a commander)");
    }
    let mut themes: Vec<String> = filters::themes(&select.types).into_iter().map(String::from).collect();
    if card_filters.iter().any(|f| f.filter.wants_many()) {
        // Card filters name themes by their words (equipment, sagas, legends, ramp): one request
        // for EDHREC's theme list, cached for a week.
        status.step("loading EDHREC's theme list");
        match edhrec::themes(http) {
            Ok(known) => {
                for t in filters::card_themes(&card_filters, &known) {
                    if !themes.contains(&t) {
                        themes.push(t);
                    }
                }
            }
            Err(e) => status.note(&format!("  note: couldn't load EDHREC's theme list ({e:#})")),
        }
    }
    let mut suggested: Vec<ListedCommander> = Vec::new();
    for theme in &themes {
        status.step(&format!("loading EDHREC's '{theme}' theme"));
        match edhrec::theme_commanders(http, theme) {
            Ok(list) => suggested.extend(list),
            Err(e) => status.note(&format!("  note: couldn't load EDHREC's '{theme}' theme ({e:#})")),
        }
    }
    let limit = how.scan;
    let mut seen = std::collections::HashSet::new();
    suggested.retain(|c| seen.insert(c.slug.clone()));
    suggested.sort_by_key(|c| std::cmp::Reverse(c.num_decks));
    let themed_slugs: std::collections::HashSet<String> = seen.clone();
    // Then commanders whose own text mentions what the card filters count (free, from the card
    // database): they fill the slots the themes leave, and stand in for the most-built fallback.
    let mentions = filters::mention_texts(&card_filters);
    // More than `limit`: the ones past it wait in reserve, in case the search needs to widen.
    let mentioning = filters::mentioning_commanders(&mentions, cards, 3 * limit);
    suggested.extend(mentioning.into_iter().filter(|c| seen.insert(c.slug.clone())));
    // Filters that ask for some of a handful of cards (`name:aetherspark=1`, a package of ten):
    // EDHREC's page for each card lists the commanders that play it (a request each, cached for a
    // week). The likeliest commanders' own pages, which say how often, are read by the search in
    // the background (see edh_scout::package).
    let mut seed = PackageSeed::new(card_filters.iter().filter_map(|f| f.package(cards)).collect());
    let package_cards = seed.cards();
    let mut paged_cards = Vec::new();
    for name in &package_cards {
        status.step(&format!("loading EDHREC's page for {name}"));
        match edhrec::card_page(http, name) {
            Ok(page) => {
                seed.add_page(name, &page);
                paged_cards.push(name.as_str());
            }
            Err(e) => status.note(&format!("  note: couldn't load EDHREC's page for {name} ({e:#})")),
        }
    }
    let rule = if seed.is_empty() { how.rule } else { FetchRule::PerMatch };
    let mut search = SearchCandidates { seed, suggested };
    // In order: the first `limit` are scanned, the rest kept in reserve. Here by the card pages
    // alone, as the search reads the commanders' own pages: those reorder the card pages'
    // commanders, but how many of the first `limit` come from the card pages (those with a prior),
    // and how many from the themes, stays the same.
    let mut candidates = search.ordered(|_| None);
    let first = &candidates[..limit.min(candidates.len())];
    let from_cards = first.iter().filter(|c| c.prior.is_some()).count();
    let from_themes = first.iter().filter(|c| c.prior.is_none() && themed_slugs.contains(&c.commander.slug)).count();
    let from_text = first.len() - from_cards - from_themes;
    let mentioned = mentions.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" or ");
    let parts: Vec<(usize, String)> = [
        (from_cards, format!("that EDHREC lists as playing {}", playing_what(&paged_cards))),
        (from_themes, format!("from EDHREC theme{} {}", if themes.len() > 1 { "s" } else { "" }, themes.join(", "))),
        (from_text, format!("whose text mentions {mentioned}")),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .collect();
    let source = match parts.as_slice() {
        [] => {
            status.step("loading EDHREC's most-built commanders");
            let mut top = edhrec::top_commanders(http).context("EDHREC's top commanders")?;
            top.retain(|c| seen.insert(c.slug.clone()));
            top.sort_by_key(|c| std::cmp::Reverse(c.num_decks));
            search.suggested = top;
            candidates = search.ordered(|_| None);
            "from EDHREC's most-built commanders".to_string()
        }
        [(_, only)] => only.clone(),
        // "from EDHREC theme equipment, plus 1 whose text mentions "equipment","; the card page's
        // part gets its count too, so it doesn't read as all of them: "— 24 that EDHREC lists ..."
        [(n, first), rest @ ..] => {
            let rest = rest.iter().map(|(n, what)| format!(", plus {n} {what}")).collect::<String>();
            if from_cards > 0 { format!("— {n} {first}{rest},") } else { format!("{first}{rest},") }
        }
    };
    let wanted = filters::describe(&select.types, &card_filters);
    let heading = filters::heading("decks with", " ", &select.types, &card_filters);
    let count_columns = filters::count_columns(&card_filters);
    let scan = limit.min(candidates.len());
    let reserve = candidates.len() - scan;
    let reserve = if reserve > 0 && how.widen_every > 0 {
        format!("; {reserve} more in reserve, if too few have matching decks")
    } else {
        String::new()
    };
    status.note(&format!(
        "searching {scan} commanders {source} for decks with {wanted}, {}{reserve} ...",
        target.describe()
    ));
    let stats = PoolStats { commanders_total: scan, ..Default::default() };
    let pool = Pool::new(cards, combos, tagger, salt, stats)
        .with_system(target.system)
        .with_filters(card_filters)
        .with_store(store.clone())
        .with_lands(lands.choice, lands.precons.as_ref())
        .with_favorites(store.db().favorites().context("reading the favorites")?);
    let fetcher = Fetcher::spawn_search(
        Arc::clone(http),
        store.clone(),
        search,
        select,
        SearchOptions { scan, rule, ..how },
        stored,
    );
    Ok(Session {
        heading,
        name: format!("search-{}", slugify(&wanted)),
        pool,
        fetcher: Some(fetcher),
        backlog: Vec::new(),
        show_commander: true,
        count_columns,
        source: None,
        commanders: Vec::new(),
        package: None,
        kept_filters: Vec::new(),
    })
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

/// The favorites, whatever their commander: stored decks only, no deck tables and no fetching.
/// Each commander's synergy and combo votes load in the background (cached for a week).
fn run_favorites(http: &Arc<Http>, paths: &Paths, config: &Config, args: FavoritesArgs) -> Result<()> {
    let target = target_from(&args.target, &config.search)?;
    let weights = weights_from(args.weights.as_deref(), &config.search)?;
    let status = Status::new(Some(http));
    let (cards, combos) = ensure_databases(http, paths, &status)?;
    let lands = lands_from(&args.lands, &config.search, paths, &status);
    let store = open_store(paths, &status)?;
    let ids = store.db().favorites().context("reading the favorites")?;
    if ids.is_empty() {
        bail!("no favorites yet: press * on a deck in the `scout` browser to mark it");
    }
    let found = store.get_many(&ids.iter().map(String::as_str).collect::<Vec<_>>())?;
    let missing = found.iter().filter(|d| d.is_none()).count();
    if missing > 0 {
        status.note(&format!("  note: {missing} favorite(s) are no longer in the deck database"));
    }
    // By commander, in the order each was first marked.
    let mut groups: Vec<(String, Vec<Deck>)> = Vec::new();
    for deck in found.into_iter().flatten() {
        let slug = commander_slug(&deck.commanders);
        match groups.iter_mut().find(|(s, _)| *s == slug) {
            Some((_, decks)) => decks.push(deck),
            None => groups.push((slug, vec![deck])),
        }
    }
    if groups.is_empty() {
        bail!("none of the favorites is in the deck database any more");
    }
    status.step("loading EDHREC's salt scores");
    let salt = load_salt(http);
    let stats = PoolStats { commanders_total: groups.len(), ..Default::default() };
    let tagger = Tags::at(paths.scryfall_tags_raw());
    let pool = Pool::new(&cards, &combos, &tagger, salt.clone(), stats)
        .with_system(target.system)
        .with_store(store.clone())
        .with_lands(lands.choice, lands.precons.as_ref())
        .with_favorites(ids);
    let commanders = groups.len();
    let session = Session {
        heading: Heading::plain("favorite decks"),
        name: "favorites".into(),
        pool,
        fetcher: Some(Fetcher::spawn_stored(Arc::clone(http), store.clone(), lands.choice, groups)),
        backlog: Vec::new(),
        show_commander: true,
        count_columns: Vec::new(),
        source: Some(format!("favorites across {commanders} commander{}", if commanders == 1 { "" } else { "s" })),
        commanders: Vec::new(),
        package: None,
        kept_filters: Vec::new(),
    };
    drop(status);
    let show = Show {
        rank: args.rank.unwrap_or(config.search.rank),
        weights,
        mix: args.mix,
        output: &args.output,
        layout: config.tui.layout,
        notice: None,
        goldfish: goldfish(config, paths),
    };
    match finish(http, session, &show, target, None)? {
        Some(mut next) => {
            next.from.carried = carry_only(next.from.carried, next.from.selected.as_deref());
            let loaded = Loaded { cards, combos, tagger, store: Some(store), salt };
            scout_for(http, paths, config, next, (loaded, &args.target, &args.lands))
        }
        None => Ok(()),
    }
}

/// Of the decks a browser of other decks (the favorites, `check`'s) hands a search, only the one
/// it was on: the rest weren't chosen by the search's bracket, price, salt or date limits, as a
/// search before's were.
fn carry_only(mut carried: scout::Carried, selected: Option<&str>) -> scout::Carried {
    carried.decks.retain(|d| Some(d.id.as_str()) == selected);
    carried
}

/// The search a browser of other decks (the favorites, `check`'s) closed for: a scout with its
/// target and land pricing, and the rest as configured.
fn scout_for(
    http: &Arc<Http>,
    paths: &Paths,
    config: &Config,
    next: Next,
    (loaded, target, lands): (Loaded, &TargetArgs, &LandArgs),
) -> Result<()> {
    #[derive(Parser)]
    struct Scout {
        #[command(flatten)]
        args: ScoutArgs,
    }
    let mut argv: Vec<String> = vec!["scout".into()];
    for (flag, value) in
        [("--brackets", &target.brackets), ("--power", &target.power), ("--bracket-system", &target.bracket_system)]
    {
        if let Some(v) = value {
            argv.extend([flag.to_string(), v.clone()]);
        }
    }
    if let Some(name) = lands.lands.and_then(|l| clap::ValueEnum::to_possible_value(&l)) {
        argv.extend(["--lands".to_string(), name.get_name().to_string()]);
    }
    // Something for the commander to be left out for; the search's own filters replace it.
    argv.extend(["-T".to_string(), "creatures".to_string()]);
    let mut args = Scout::try_parse_from(argv).context("starting the search")?.args;
    args.types.clear();
    let Next { search, from } = next;
    let title = search.describe();
    apply_new_search(&mut args, None, search);
    run_scout(http, paths, config, args, Some(title), Some((loaded, from)))
}

/// Browse (or print) the session, then report what it cost. The browser can close for a new
/// search, from cards picked in it: that's returned.
/// `select`: the id of the deck to open on, if it's there.
fn finish(
    http: &Arc<Http>,
    session: Session,
    show: &Show,
    target: Target,
    select: Option<&str>,
) -> Result<Option<Next>> {
    let Session {
        heading,
        name,
        mut pool,
        fetcher,
        backlog,
        show_commander,
        count_columns,
        source,
        commanders,
        package,
        kept_filters,
    } = session;
    let title = heading.full();
    let output = show.output;
    let export_dir = output.export.clone().unwrap_or_else(|| PathBuf::from(format!("edh-scout-{name}")));
    let scorer = pool.scorer();
    // Decks are scored on a thread of their own (in this scope, so it can borrow the databases),
    // and the browser or the plain table only takes in finished results.
    std::thread::scope(|scope| -> Result<Option<Next>> {
        let feed = (fetcher.is_some() || !backlog.is_empty()).then(|| Feed::start(scope, scorer, backlog, fetcher));
        if interactive(output.plain) {
            let settings = tui::Settings {
                heading,
                target,
                mode: show.rank,
                weights: show.weights,
                export_dir,
                format: output.format,
                report_top: output.top,
                show_price: output.price,
                show_commander,
                mix: show.mix,
                count_columns,
                layout: show.layout,
                source: source.clone(),
                notice: show.notice.clone(),
                goldfish: show.goldfish.clone(),
                commanders,
                package,
                kept_filters,
            };
            let mut app = tui::App::new(settings, pool, feed, Some(http));
            if let Some(id) = select {
                app.select_deck(id);
            }
            tui::run(&mut app)?;
            // On to another search, on the same screen: nothing to say on stderr yet. It starts
            // from the decks on hand.
            if let Some(search) = app.take_request() {
                let selected = app.selected_deck();
                let carried = app.into_pool().carry();
                return Ok(Some(Next { search, from: Handover { carried, selected } }));
            }
            let stats = app.stats();
            if let Some(why) = &stats.stopped {
                eprintln!("  stopped fetching early: {why}");
            }
            let summary = source.unwrap_or_else(|| stats.summary());
            eprintln!("  {summary}");
            return Ok(None);
        }
        if let Some(f) = feed {
            pool.drain(f);
        }
        let columns = plain::Columns { price: output.price, commander: show_commander, counts: count_columns };
        print_plain(&pool, show, &title, &target, &columns, source.as_deref(), &export_dir).map(|()| None)
    })
}

/// The plain table (and with `--export`, the report) for a finished session. `source` says where
/// the decks came from, instead of the EDHREC counts.
#[allow(clippy::too_many_arguments)]
fn print_plain(
    pool: &Pool,
    show: &Show,
    title: &str,
    target: &Target,
    columns: &plain::Columns,
    source: Option<&str>,
    export_dir: &std::path::Path,
) -> Result<()> {
    let output = show.output;
    if let Some(why) = &pool.stats.stopped {
        eprintln!("  stopped fetching early: {why}");
    }
    let summary = source.map_or_else(|| pool.stats.summary(), String::from);
    eprintln!("  {summary}");
    let checked_after = "-T card filters are checked once a deck is fetched; run again to look at more decks \
                         (decks already fetched cost nothing)";
    if pool.decks.is_empty() {
        if pool.stats.unmatched > 0 {
            bail!("none of the {} decks looked at passes the card filters; {checked_after}", pool.stats.unmatched);
        }
        bail!("no decks matched");
    }
    if pool.stats.unmatched > 0 && pool.decks.len() < output.top {
        eprintln!("  {checked_after}");
    }
    let mut ranking = rank(&pool.scores(), target, show.rank, &show.weights);
    if columns.commander && show.mix {
        let (group, weights) = pool.commander_groups();
        ranking = mix(ranking, &group, &weights);
    }
    let ranking = hoist(ranking, |i| pool.is_favorite(i));
    let favorites = pool.favorites();
    println!("{}", plain::ranked_table(&pool.decks, pool.cards(), &ranking, favorites, target, output.top, columns));
    println!("{}", plain::legend(target, show.rank));
    if output.export.is_some() {
        let input = ReportInput {
            title,
            target,
            mode: show.rank,
            decks: &pool.decks,
            analyze: &|i| pool.details(i),
            mana: &|i| mana::report(&pool.decks[i].deck, pool.cards(), &show.goldfish),
            ranking: &ranking,
            favorites,
            limit: output.top,
            format: output.format,
            show_price: output.price,
            count_columns: &columns.counts,
        };
        let path = export::write_report(export_dir, &input)?;
        eprintln!("wrote {} and the top {} decklists", path.display(), output.top.min(ranking.len()));
    }
    Ok(())
}

/// What `check` was given: a link to a deck somewhere, or a decklist's text and what to call it.
enum Listed<'a> {
    Edhrec(&'a str),
    Precon(&'a str),
    /// `<commander>[/<kind>]`, as [`edhrec::average_deck_from_link`] gives it.
    Average(&'a str),
    EdhrecArticle(&'a str),
    Archidekt(archidekt::Link<'a>),
    Text {
        text: String,
        id: String,
    },
}

const LINKS_READ: &str = "EDHREC decks (edhrec.com/deckpreview/…), precons (edhrec.com/precons/…), average decks \
     (edhrec.com/commanders/…/average-deck) and articles (edhrec.com/articles/…), and Archidekt decks \
     (archidekt.com/decks/…) and article lists (archidekt.com/articles/…)";

/// Read what `check` was given. A file of that name wins over a link (so a list saved as a bare
/// urlhash still reads), and over `-`, which is the list on standard input.
fn listed(file: &Path) -> Result<Listed<'_>> {
    if !file.exists()
        && let Some(link) = file.to_str()
    {
        if link == "-" {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).context("reading the list from standard input")?;
            return Ok(Listed::Text { text, id: "deck".into() });
        }
        if let Some(id) = edhrec::deck_id_from_link(link) {
            return Ok(Listed::Edhrec(id));
        }
        if let Some(slug) = edhrec::precon_slug_from_link(link) {
            return Ok(Listed::Precon(slug));
        }
        if let Some(path) = edhrec::average_deck_from_link(link) {
            return Ok(Listed::Average(path));
        }
        if let Some(slug) = edhrec::article_slug_from_link(link) {
            return Ok(Listed::EdhrecArticle(slug));
        }
        if let Some(found) = archidekt::link(link) {
            return Ok(Listed::Archidekt(found));
        }
        if link.contains("://") {
            bail!(
                "{link}: check reads links to {LINKS_READ}; for a list elsewhere, export it as text and pass the file"
            );
        }
    }
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let id = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "deck".into());
    Ok(Listed::Text { text, id })
}

/// The deck an Archidekt link points at (one request, two for an article's list).
fn archidekt_deck(http: &Http, status: &Status, found: archidekt::Link) -> Result<Deck> {
    let id = match found {
        archidekt::Link::Deck(id) => id.to_string(),
        archidekt::Link::Article(path) => {
            status.step(&format!("finding the deck in archidekt.com/{path}"));
            archidekt::article_deck_id(http, path)?
        }
    };
    status.step(&format!("loading the deck from {}", archidekt::deck_url(&id)));
    archidekt::deck(http, &id).with_context(|| format!("Archidekt deck {id}"))
}

fn run_check(http: &Arc<Http>, paths: &Paths, config: &Config, args: CheckArgs) -> Result<()> {
    let target = target_from(&args.target, &config.search)?;
    let goldfish = goldfish(config, paths);
    if goldfish.games > 0
        && let Err(why) = goldfish.scripts()
    {
        eprintln!("note: {why}; the mana goldfish reads cards from their oracle text");
    }
    let list = listed(&args.file)?;
    let parsed: Vec<Filter> = args.types.iter().map(|t| t.parse()).collect::<Result<_>>().context("-T")?;
    let (table, card_filters) = filters::split(parsed);
    if let Some(t) = table.first() {
        bail!(
            "-T {}: that's a count from EDHREC's deck table, which `check` doesn't read; count the type line instead, \
             like -T '{}={}'",
            t.field.name(),
            t.field.type_query(),
            t.range_arg()
        );
    }
    let notice = filters::count_only_notice(&card_filters);
    let status = Status::new(Some(http));
    if let Some(n) = &notice {
        status.note(&format!("note: {n}"));
    }
    let (cards, combos) = ensure_databases(http, paths, &status)?;
    let tagger = Tags::at(paths.scryfall_tags_raw());
    let card_filters = compile_filters(card_filters, &cards, &tagger, &status)?;
    let (deck, store) = match list {
        Listed::Edhrec(id) => {
            let store = open_store(paths, &status)?;
            let new = !store.contains(id);
            if new {
                status.step(&format!("fetching the deck from {}", edhrec::deck_url(id)));
            }
            let deck = store.fetch(http, id).with_context(|| format!("EDHREC deck {id}"))?;
            if new {
                status.note(&format!("added deck {id} to the deck database"));
            }
            (deck, Some(store))
        }
        Listed::Precon(slug) => {
            status.step(&format!("loading the precon from {}", edhrec::precon_url(slug)));
            (edhrec::precon(http, slug).with_context(|| format!("EDHREC precon {slug}"))?, None)
        }
        Listed::Average(path) => {
            status.step(&format!("loading EDHREC's average deck for {path}"));
            (edhrec::average_deck_list(http, path).with_context(|| format!("EDHREC average deck {path}"))?, None)
        }
        Listed::EdhrecArticle(slug) => {
            status.step(&format!("finding the decklist in edhrec.com/articles/{slug}"));
            let links = edhrec::article_deck_links(http, slug).with_context(|| format!("EDHREC article {slug}"))?;
            let found = match links.as_slice() {
                [one] => archidekt::link(one).with_context(|| format!("{one}: not a list check can read"))?,
                [] => bail!("edhrec.com/articles/{slug} links to no decklist check can read"),
                many => bail!(
                    "edhrec.com/articles/{slug} has {} decklists; pass the one to check:\n  {}",
                    many.len(),
                    many.join("\n  ")
                ),
            };
            (archidekt_deck(http, &status, found)?, None)
        }
        Listed::Archidekt(found) => (archidekt_deck(http, &status, found)?, None),
        Listed::Text { text, id } => {
            let mut deck = parse_decklist(&text, &args.commanders);
            deck.id = id;
            (deck, None)
        }
    };
    let mut deck = deck;
    if deck.commanders.is_empty() {
        deck.commanders = args.commanders.clone();
    }
    if deck.commanders.is_empty() {
        status.note("warning: no commander found (use --commander, a 'Commander' section or *CMDR*)");
    }
    let canonical: Vec<String> = deck.commanders.iter().map(|c| cards.canonical(c).unwrap_or(c).to_string()).collect();
    let slug = (!canonical.is_empty()).then(|| commander_slug(&canonical));
    let deck = match (&slug, &store) {
        (Some(slug), Some(_)) => {
            status.step(&format!("loading EDHREC's deck table for {slug}"));
            scout::with_table_row(http, slug, deck)
        }
        _ => deck,
    };
    let title = format!("{} ({})", deck.id, deck.commanders.join(" + "));
    status.step("loading EDHREC's salt scores");
    let lands = lands_from(&args.lands, &config.search, paths, &status);
    let salt = load_salt(http);
    let mut pool = Pool::new(&cards, &combos, &tagger, salt.clone(), PoolStats::default())
        .with_system(target.system)
        .with_lands(lands.choice, lands.precons.as_ref());
    if let Some(store) = &store {
        // Its score is kept with it, and `*` can mark it as a favorite.
        pool = pool.with_store(store.clone()).with_favorites(store.db().favorites().context("reading the favorites")?);
    }
    if let Some(slug) = &slug {
        status.step("loading EDHREC's synergy and combo votes");
        pool.add_commander(slug, load_commander_sources(http, slug, store.as_ref(), lands.choice));
    }
    status.step("scoring the deck");
    pool.add(deck);
    if let Some(e) = pool.decks.first_mut() {
        e.matches = card_filters.iter().map(|f| f.count(&e.deck, &cards)).collect();
    }
    drop(status);
    if interactive(args.plain) {
        let settings = tui::Settings {
            heading: Heading::plain(title),
            target,
            mode: RankMode::Fit,
            weights: Weights::default(),
            export_dir: PathBuf::from("."),
            format: ExportFormat::Plain,
            report_top: 1,
            show_price: args.price,
            show_commander: false,
            mix: false,
            count_columns: filters::count_columns(&card_filters),
            layout: config.tui.layout,
            source: Some(if store.is_some() { "EDHREC deck" } else { "local decklist" }.into()),
            notice,
            goldfish,
            commanders: canonical,
            package: None,
            kept_filters: Vec::new(),
        };
        let mut app = tui::App::new(settings, pool, None, None);
        tui::run(&mut app)?;
        if let Some(search) = app.take_request() {
            // The deck checked comes along if it's in the deck database (an EDHREC deck), selected.
            let selected = app.selected_deck();
            let carried = carry_only(app.into_pool().carry(), selected.as_deref());
            let next = Next { search, from: Handover { carried, selected } };
            let loaded = Loaded { cards, combos, tagger, store, salt };
            return scout_for(http, paths, config, next, (loaded, &args.target, &args.lands));
        }
    } else {
        let (deck, a) = (&pool.decks[0].deck, pool.details(0));
        let fits = target.fits(&pool.decks[0].score);
        let report = mana::report(deck, &cards, &goldfish);
        let mana = report.as_ref().map_or(view::ManaView::Off, view::ManaView::Ready);
        let mut lines = view::detail_lines(deck, &a, &target, None, args.price, mana);
        if let Some(width) = terminal_width() {
            lines = view::wrap_lines(lines, width);
        }
        println!("{}", view::to_ansi(&lines, color()));
        println!("{} target {}", if fits { "✓ fits" } else { "✗ outside" }, target.describe());
        println!("EDHPowerLevel: {}", edhpl::edhpowerlevel_url(&deck.sectioned_lines()));
    }
    Ok(())
}

/// Read the config file, and size the thread pool for bulk work by it.
fn load_config(path: Option<PathBuf>) -> Result<Config> {
    let config = Config::load(path)?;
    let threads = config.performance.threads();
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("edh-scout-{i}"))
        .build_global()
        .context("starting the thread pool")?;
    Ok(config)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = (|| -> Result<()> {
        let paths = Paths::new(cli.cache_dir.clone(), cli.state_dir.clone())?;
        let http = Arc::new(Http::new(paths.http(), cli.offline));
        match cli.command {
            Command::Scout(args) => run_scout(&http, &paths, &load_config(cli.config.clone())?, args, None, None),
            Command::Favorites(args) => run_favorites(&http, &paths, &load_config(cli.config.clone())?, args),
            Command::Check(args) => run_check(&http, &paths, &load_config(cli.config.clone())?, args),
            Command::Sync(args) => {
                let all = !args.cards && !args.combos && !args.forge && !args.precons;
                let config = load_config(cli.config.clone())?;
                let forge = match ForgeSource::find(config.goldfish.forge_cards.as_deref()) {
                    ForgeSource::Download => all || args.forge,
                    ForgeSource::Dir(dir) => {
                        if all || args.forge {
                            eprintln!("Forge's card scripts are read from {}: nothing to download", dir.display());
                        }
                        false
                    }
                };
                let what = SyncWhat {
                    cards: all || args.cards,
                    combos: all || args.combos,
                    forge,
                    precons: all || args.precons,
                    use_existing_raw: args.rebuild,
                };
                sync(&http, &paths, what, &Lines)?;
                eprintln!("cache in {} · decks in {}", paths.root.display(), paths.decks_db().display());
                Ok(())
            }
        }
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if let Some(m) = e.downcast_ref::<OfflineMiss>() {
                eprintln!("error: {m}");
            } else {
                eprintln!("error: {e:#}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn scout(args: &[&str]) -> ScoutArgs {
        let cli = Cli::try_parse_from(["edh-scout", "scout"].iter().chain(args)).expect("parses");
        match cli.command {
            Command::Scout(a) => a,
            _ => panic!("not scout"),
        }
    }

    #[test]
    fn the_options_are_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn a_commander_name_needs_no_quotes() {
        let a = scout(&["jodah,", "the", "unifier", "-T", "legendary=30+", "--plain"]);
        assert_eq!(a.commander.join(" "), "jodah, the unifier", "the words should make up one name");
        assert_eq!(a.types, ["legendary=30+"], "options after the name are still options");
        assert_eq!(scout(&["Jodah, the Unifier"]).commander, ["Jodah, the Unifier"], "quoting still works");
        assert!(scout(&["-T", "equipment=10+"]).commander.is_empty(), "-T alone searches across commanders");
        assert!(Cli::try_parse_from(["edh-scout", "scout"]).is_err(), "a commander or -T is needed");
    }

    #[test]
    fn lands_reads_each_choice_alike_as_an_option_and_in_the_config() {
        use clap::ValueEnum;
        for &choice in LandChoice::value_variants() {
            let name = choice.to_possible_value().expect("a named choice").get_name().to_string();
            assert_eq!(scout(&["krenko", "--lands", &name]).lands.lands, Some(choice), "--lands {name}");
            let config = Config::parse(&format!("[search]\nlands = \"{name}\"\n"))
                .unwrap_or_else(|e| panic!("lands = {name:?} should be read by the config too: {e:#}"));
            assert_eq!(config.search.lands, choice, "lands = {name:?}");
        }
    }

    #[test]
    fn the_config_fills_in_options_not_given() {
        let config = Config::parse("[search]\nbrackets = \"3\"\npower = \"6-7\"\nweights = \"salt=1\"\n").unwrap();
        let search = &config.search;
        let a = scout(&["krenko"]);
        assert_eq!(target_from(&a.target, search).unwrap(), Target::new(BracketRange::new(3, 3), Some((6.0, 7.0))));
        assert_eq!(weights_from(a.weights.as_deref(), search).unwrap(), "salt=1".parse().unwrap());
        let a = scout(&["krenko", "-b", "2", "--weights", "fit=1"]);
        assert_eq!(
            target_from(&a.target, search).unwrap(),
            Target::new(BracketRange::new(2, 2), None),
            "the config's power band goes with its brackets, not with -b's"
        );
        assert_eq!(weights_from(a.weights.as_deref(), search).unwrap(), "fit=1".parse().unwrap());
        let defaults = Config::default();
        assert_eq!(weights_from(None, &defaults.search).unwrap(), Weights::default());
        assert_eq!(
            target_from(&scout(&["krenko"]).target, &defaults.search).unwrap(),
            Target::new(BracketRange::new(2, 3), None)
        );
    }

    #[test]
    fn any_lifts_a_configured_cap_or_since() {
        let config = Config::parse("[search]\nmax_price = 300\nmax_salt = 40\nsince = \"2026-01-01\"\n").unwrap();
        let search = &config.search;
        let a = scout(&["krenko", "--max-price", "any", "--max-salt", "NONE", "--since", "any"]);
        assert_eq!(
            a.max_price.or(search.max_price),
            Some(f64::INFINITY),
            "--max-price any should let every price through"
        );
        assert_eq!(
            a.max_salt.or(search.max_salt),
            Some(f64::INFINITY),
            "--max-salt none should let every salt through"
        );
        assert_eq!(since_from(a.since.as_deref(), search).unwrap(), None, "--since any should drop the config's date");
        assert_eq!(since_from(None, search).unwrap().as_deref(), Some("2026-01-01"), "the config's date still applies");
        let a = scout(&["krenko", "--max-price", "120"]);
        assert_eq!(a.max_price, Some(120.0), "a number is still a number");
        assert!(
            Cli::try_parse_from(["edh-scout", "scout", "krenko", "--max-salt", "lots"]).is_err(),
            "a word other than any is an error"
        );
        assert!(
            Cli::try_parse_from(["edh-scout", "scout", "krenko", "--max-price", "inf"]).is_err(),
            "use any, not inf"
        );
    }

    #[test]
    fn no_declared_only_undoes_declared_only() {
        let a = scout(&["krenko", "--declared-only", "--no-declared-only"]);
        assert!(!a.declared_only && a.no_declared_only, "the last one given wins");
        let a = scout(&["krenko", "--no-declared-only", "--declared-only"]);
        assert!(a.declared_only && !a.no_declared_only, "the last one given wins");
    }
}
