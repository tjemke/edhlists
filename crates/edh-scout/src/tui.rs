//! The interactive deck browser. Opens at once with the decks already on disk; decks fetched in
//! the background slot into the ranking as they arrive.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use edh_data::deck::Deck;
use edh_data::http::Http;
use edh_data::text::front_face;
use edhpl::edhpowerlevel_url;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Paragraph, Row, Table, TableState, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::analysis::Analysis;
use crate::config::PaneLayout;
use crate::export::{self, ExportFormat, ReportInput};
use crate::filters::{CountColumn, Heading, short_label};
use crate::mana;
use crate::rank::{RankMode, Ranked, Target, Weights, hoist, mix, rank};
use crate::scout::{Entry, Feed, FeedEvent, FetchEvent, Pool};
mod pick;
use pick::{Focus, Picking, Picks};
pub use pick::{NewSearch, Package};

use crate::view::{
    ACCENT, BAD, DIM, GOOD, ManaView, OK, counted_color, cut_to, deck_identity, detail_lines, identity_line,
    power_color, score_color, width, wrap_lines,
};

/// What the header leaves out when it runs short of room, in the order it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderDrop {
    Source,
    ExactFilters,
    Name,
    Rank,
    Target,
}

/// How the header's title says one filter: in full, cut short to this many columns (`…`
/// included), or by its count column (`6+ Q1`).
#[derive(Clone, Copy, PartialEq)]
enum Said {
    Full,
    Cut(usize),
    Short,
}

/// The most the Commander column takes before Themes gets the rest.
const COMMANDER_MOST: u16 = 32;
/// The narrowest Themes column shown: narrower, it's left out and Commander gets its room.
const THEMES_LEAST: u16 = 8;
/// Columns the body needs to show the picks beside the list of decks and the details.
const PICKS_ROOM: u16 = 100;
/// The narrowest the column of picks gets.
const PICKS_LEAST: u16 = 22;
/// The narrowest the list of decks gets beside the column of picks before the column takes its
/// room from the whole width (split as without it) instead.
const PICKS_LIST_LEAST: u16 = 50;

/// A filter cut short shows at least this many columns more than its column's name, which would
/// otherwise say as much in less room.
const CUT_MORE: usize = 8;
/// A filter without a column's name to fall back on is cut to no fewer columns than this.
const CUT_LEAST: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Details,
    Decklist,
}

/// Everything the browser shows that isn't the decks themselves.
pub struct Settings {
    /// The title, in pieces the header shortens when short of room ([`Heading::full`] in reports).
    pub heading: Heading,
    pub target: Target,
    pub mode: RankMode,
    pub weights: Weights,
    pub export_dir: PathBuf,
    pub format: ExportFormat,
    pub report_top: usize,
    /// Show EDHREC's deck price (off by default: it's usually one or two cards).
    pub show_price: bool,
    /// Searching across commanders: show which commander each deck is for.
    pub show_commander: bool,
    /// Searching across commanders: interleave commanders in the ranking (`m` toggles).
    pub mix: bool,
    /// Columns for the `-T` card filters' counts.
    pub count_columns: Vec<CountColumn>,
    /// Deck list beside the details, or above them.
    pub layout: PaneLayout,
    /// What the header says about where the decks came from, instead of the EDHREC counts (a
    /// local list, the favorites).
    pub source: Option<String>,
    /// Shown in the status line on opening (a `-T` that only counts though it looks like a
    /// filter: [`filters::count_only_notice`](crate::filters::count_only_notice)).
    pub notice: Option<String>,
    /// The mana goldfish, for the selected deck; 0 games leaves it out.
    pub goldfish: mana::Goldfish,
    /// The decks' commanders, when they're one commander's (or pair's): a search from picked cards
    /// keeps them unless unticked.
    pub commanders: Vec<String>,
    /// The search by package these decks come from, if they do: its cards fill the picks.
    pub package: Option<Package>,
    /// The other filters a search from picked cards keeps, as typed (`equipment=10+`).
    pub kept_filters: Vec<String>,
}

pub struct App<'a> {
    settings: Settings,
    pool: Pool<'a>,
    /// Decks still being scored or fetched in the background.
    feed: Option<Feed>,
    /// Shared HTTP client, to surface its notices (retries, back-offs) in the status line.
    http: Option<&'a Http>,
    ranking: Vec<Ranked>,
    /// The part of `ranking` on show (all of it, or only the fits), with each deck's position in
    /// the full ranking. Rebuilt when the ranking or the filter changes, not every frame.
    visible: Vec<(usize, Ranked)>,
    /// The selected deck's full analysis (by pool index), worked out when the selection moves.
    details: Option<(usize, Analysis)>,
    /// The mana goldfish, playing the selected deck in the background; `None` when it's off.
    mana: Option<mana::Background>,
    fits_only: bool,
    favorites_only: bool,
    /// How many of the pool's decks are favorites (they lead `ranking`), for the header.
    favorite_count: usize,
    pane: Pane,
    state: TableState,
    scroll: u16,
    status: Option<(String, bool)>,
    /// When the browser opened; the spinner's frame follows the clock, not the loop.
    opened: Instant,
    /// Cards picked for a new search (`c`), shown in a column on the left.
    picks: Picks,
    /// Picking, while it's under way.
    picking: Option<Picking>,
    /// The search to start once the browser closes.
    request: Option<NewSearch>,
    /// The decklist as last drawn: how many columns, and lines in each.
    list_grid: (usize, usize),
    /// The list of decks was left out last frame, for want of room (while picking).
    list_hidden: bool,
    /// The card the decklist's cursor was on when picking last stopped.
    last_card: Option<String>,
    /// The status message on show, and since when, to clear it after [`STATUS_FOR`].
    status_seen: Option<(String, Instant)>,
    /// Whether the status message on show is the notice the browser opened with.
    notice_on_show: bool,
    /// What to say once that notice has had its time (see [`App::say`]).
    status_next: Option<(String, bool)>,
    /// Bumped whenever `visible` is rebuilt, for what's worked out from it (see [`App::matching`]).
    visible_gen: u64,
    /// The commanders with decks that play the picks, as last worked out (see [`App::matching`]).
    matching_memo: std::cell::RefCell<Option<pick::MatchingMemo>>,
}

const SPINNER: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
/// How long a status message shows before the key hints come back.
const STATUS_FOR: Duration = Duration::from_secs(8);
/// How often the event loop wakes up when nothing happens, to pick up arriving decks.
const TICK: Duration = Duration::from_millis(120);

impl<'a> App<'a> {
    pub fn new(settings: Settings, pool: Pool<'a>, feed: Option<Feed>, http: Option<&'a Http>) -> Self {
        let status = settings.notice.clone().map(|n| (n, true));
        let notice_on_show = status.is_some();
        let mana = mana::Background::start(settings.goldfish.clone());
        let picks =
            Picks { cards: settings.package.as_ref().map_or_else(Vec::new, |p| p.cards.clone()), commander: None };
        let mut app = Self {
            settings,
            pool,
            feed,
            http,
            ranking: Vec::new(),
            visible: Vec::new(),
            details: None,
            mana,
            fits_only: false,
            favorites_only: false,
            favorite_count: 0,
            pane: Pane::Details,
            state: TableState::default(),
            scroll: 0,
            status,
            opened: Instant::now(),
            picks,
            picking: None,
            request: None,
            list_grid: (1, usize::MAX),
            list_hidden: false,
            last_card: None,
            status_seen: None,
            visible_gen: 0,
            notice_on_show,
            status_next: None,
            matching_memo: std::cell::RefCell::new(None),
        };
        app.rerank(false);
        app
    }

    /// Re-rank, favorites first. With `keep`, the cursor stays on the deck it was on (decks
    /// arriving in the background reshuffle the list; the user's place shouldn't move).
    fn rerank(&mut self, keep: bool) {
        let keep_deck = if keep { self.selected().map(|(_, r)| r.index) } else { None };
        self.ranking = rank(&self.pool.scores(), &self.settings.target, self.settings.mode, &self.settings.weights);
        if self.mixing() {
            let (group, weights) = self.pool.commander_groups();
            self.ranking = mix(std::mem::take(&mut self.ranking), &group, &weights);
        }
        self.ranking = hoist(std::mem::take(&mut self.ranking), |i| self.pool.is_favorite(i));
        self.favorite_count = self.ranking.iter().take_while(|r| self.pool.is_favorite(r.index)).count();
        self.refresh_visible();
        self.reselect(keep_deck, 0);
        if !keep {
            self.scroll = 0;
        }
    }

    /// Put the cursor on pool deck `deck` if it's on show, or else on row `fallback` (or the last
    /// row, if there are fewer).
    fn reselect(&mut self, deck: Option<usize>, fallback: usize) {
        let pos = deck
            .and_then(|d| self.visible.iter().position(|(_, r)| r.index == d))
            .or_else(|| self.visible.len().checked_sub(1).map(|last| fallback.min(last)));
        self.state.select(pos);
    }

    fn mixing(&self) -> bool {
        self.settings.show_commander && self.settings.mix
    }

    /// Show what the search, the HTTP client or the goldfish has to say: at once, unless the
    /// notice the browser opened with (why the search asked for couldn't start, say) is still on
    /// show; then once it has had its time, the latest only.
    fn say(&mut self, status: (String, bool)) {
        if self.notice_on_show {
            self.status_next = Some(status);
        } else {
            self.status = Some(status);
        }
    }

    /// Clear a status message once it has shown long enough, so the key hints come back.
    /// Returns whether it did.
    fn expire_status(&mut self) -> bool {
        let now = self.status.as_ref().map(|(m, _)| m.clone());
        match (now, &self.status_seen) {
            (Some(m), Some((seen, at))) if m == *seen => {
                if at.elapsed() >= STATUS_FOR {
                    self.status = self.status_next.take();
                    self.notice_on_show = false;
                    self.status_seen = None;
                    return true;
                }
            }
            (Some(m), _) => self.status_seen = Some((m, Instant::now())),
            (None, _) => self.status_seen = None,
        }
        false
    }

    /// The search to start now that the browser closed, if it closed for one (see [`pick`]).
    pub fn take_request(&mut self) -> Option<NewSearch> {
        self.request.take()
    }

    /// The id of the deck the cursor is on.
    pub fn selected_deck(&self) -> Option<String> {
        self.selected().map(|(_, r)| self.pool.decks[r.index].deck.id.clone())
    }

    /// Put the cursor on the deck with this id, if it's on show; it stays on it as decks arrive.
    pub fn select_deck(&mut self, id: &str) {
        let at = self.pool.decks.iter().position(|e| e.deck.id == id);
        if at.is_some() {
            self.reselect(at, 0);
        }
    }

    /// The decks, for the next search to start from (see [`Pool::carry`]).
    pub fn into_pool(self) -> Pool<'a> {
        self.pool
    }

    /// Counts for the end-of-run summary.
    pub fn stats(&self) -> &crate::scout::PoolStats {
        &self.pool.stats
    }

    /// Take in what the feed has delivered since the last frame: decks already scored, so this
    /// is quick however many there are. Returns whether anything changed.
    fn pump(&mut self) -> bool {
        let mut arrived = false;
        let mut finished = false;
        let mut changed = false;
        let mut said = Vec::new();
        if let Some(f) = &self.feed {
            while let Some(event) = f.try_next() {
                changed = true;
                finished |= matches!(event, FeedEvent::Fetch(FetchEvent::Done | FetchEvent::Stopped(_)));
                arrived |= matches!(event, FeedEvent::Scored { .. });
                // A search's first line is news, not trouble.
                let news = matches!(event, FeedEvent::Fetch(FetchEvent::Searching { .. }));
                if let Some(msg) = self.pool.apply(event) {
                    said.push((msg, !news));
                }
            }
        }
        for status in said {
            self.say(status);
        }
        if finished {
            self.feed = None;
            if self.status.is_none() {
                let summary = self.settings.source.clone().unwrap_or_else(|| self.pool.stats.summary());
                self.status = Some((format!("done: {summary}"), false));
            }
        }
        if arrived {
            self.rerank(true);
        }
        if let Some(n) = self.http.and_then(|h| h.take_notices().pop()) {
            self.say((n, true));
            changed = true;
        }
        changed |= self.mana.as_mut().is_some_and(|m| m.poll());
        // As `check` says it on stderr: the Mana line can only say the cards were read without them.
        if let Some(why) = self.mana.as_mut().and_then(|m| m.take_missing_scripts()) {
            self.say((format!("note: {why}; the mana goldfish reads cards from their oracle text"), true));
            changed = true;
        }
        changed
    }

    /// The spinner's frame: it follows the clock, not the loop.
    fn spinner_frame(&self) -> usize {
        (self.opened.elapsed().as_millis() / TICK.as_millis()) as usize
    }

    fn refresh_visible(&mut self) {
        self.visible_gen += 1;
        let (fits_only, favorites_only, pool) = (self.fits_only, self.favorites_only, &self.pool);
        self.visible = self
            .ranking
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, r)| (!fits_only || r.fits) && (!favorites_only || pool.is_favorite(r.index)))
            .collect();
    }

    /// Show or hide decks after a filter changed, keeping the cursor on its deck if it's still
    /// on show, or else at the top.
    fn refilter(&mut self) {
        let keep = self.selected().map(|(_, r)| r.index);
        self.refresh_visible();
        self.reselect(keep, 0);
    }

    /// Mark the selected deck as a favorite, or clear the mark. A favorite moves to the top with
    /// the cursor on it; one that leaves the favorites-only list hands its row to the next deck.
    fn toggle_favorite(&mut self) {
        let Some((_, r)) = self.selected() else { return };
        let row = self.state.selected().unwrap_or(0);
        self.status = Some(match self.pool.toggle_favorite(r.index) {
            Ok(now) => {
                self.rerank(true);
                if !self.visible.iter().any(|(_, v)| v.index == r.index) {
                    self.reselect(None, row);
                }
                let msg = if now { "★ added to favorites (they're listed first)" } else { "removed from favorites" };
                (msg.into(), false)
            }
            Err(e) => (format!("couldn't change favorites: {e:#}"), true),
        });
    }

    fn selected(&self) -> Option<(usize, Ranked)> {
        self.state.selected().and_then(|i| self.visible.get(i).copied())
    }

    /// Work out the selected deck's full analysis if the selection moved (about a millisecond).
    fn refresh_details(&mut self) {
        let want = self.selected().map(|(_, r)| r.index);
        if want != self.details.as_ref().map(|(i, _)| *i) {
            self.details = want.map(|i| (i, self.pool.details(i)));
            if let (Some(m), Some(i)) = (&mut self.mana, want) {
                m.want(&self.pool.decks[i].deck, self.pool.cards());
            }
        }
    }

    fn move_by(&mut self, delta: isize) {
        let n = self.visible.len();
        if n == 0 {
            return;
        }
        let cur = self.state.selected().unwrap_or(0) as isize;
        self.state.select(Some((cur + delta).clamp(0, n as isize - 1) as usize));
        self.scroll = 0;
    }

    fn open(&mut self, what: &str, url: Option<String>) {
        self.status = Some(match url {
            Some(u) => match open::that_detached(&u) {
                Ok(()) => (format!("opened {what} in your browser"), false),
                Err(e) => (format!("couldn't open a browser ({e}): {u}"), true),
            },
            None => (format!("this deck has no {what} link"), true),
        });
    }

    fn handle(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        self.status = None;
        if self.picking.is_some() {
            return self.handle_pick(key);
        }
        match key.code {
            KeyCode::Char('q') => return false,
            KeyCode::Char('c') if !ctrl => self.start_picking(),
            KeyCode::Char('c') if ctrl => return false,
            KeyCode::Esc if self.pane == Pane::Decklist => self.pane = Pane::Details,
            KeyCode::Esc => return false,
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::PageDown => self.move_by(10),
            KeyCode::PageUp => self.move_by(-10),
            KeyCode::Home | KeyCode::Char('g') => self.move_by(-100_000),
            KeyCode::End | KeyCode::Char('G') => self.move_by(100_000),
            KeyCode::Char('J') => self.scroll = self.scroll.saturating_add(1),
            KeyCode::Char('K') => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Char('d') if ctrl => self.scroll = self.scroll.saturating_add(10),
            KeyCode::Char('u') if ctrl => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Enter | KeyCode::Tab | KeyCode::Char('l') => {
                self.pane = if self.pane == Pane::Details { Pane::Decklist } else { Pane::Details };
                self.scroll = 0;
            }
            KeyCode::Char('r') => {
                self.settings.mode = self.settings.mode.next();
                self.rerank(true);
                self.status = Some((format!("ranked by {}", self.settings.mode.label()), false));
            }
            KeyCode::Char('m') if self.settings.show_commander => {
                self.settings.mix = !self.settings.mix;
                self.rerank(true);
                let msg = if self.settings.mix { "mixing commanders" } else { "ranking by score alone" };
                self.status = Some((msg.into(), false));
            }
            KeyCode::Char('f') => {
                self.fits_only = !self.fits_only;
                self.refilter();
                self.status = Some((self.filter_message(), false));
            }
            KeyCode::Char('*') if self.pool.keeps_favorites() => self.toggle_favorite(),
            KeyCode::Char('F') if self.pool.keeps_favorites() => {
                self.favorites_only = !self.favorites_only;
                self.refilter();
                let none = self.favorites_only && self.visible.is_empty() && !self.ranking.is_empty();
                self.status = Some(if none && self.favorite_count > 0 {
                    ("none of the favorites is in the target: f shows them all".into(), true)
                } else if none {
                    ("no favorites among these decks yet: F shows them all again, * marks one".into(), true)
                } else {
                    (self.filter_message(), false)
                });
            }
            KeyCode::Char('o') => {
                let url = self.selected().and_then(|(_, r)| self.pool.decks[r.index].deck.meta.edhrec_url.clone());
                self.open("EDHREC", url);
            }
            KeyCode::Char('s') => {
                let url = self.selected().and_then(|(_, r)| self.pool.decks[r.index].deck.meta.source_url.clone());
                self.open("source", url);
            }
            KeyCode::Char('p') => {
                let url =
                    self.selected().map(|(_, r)| edhpowerlevel_url(&self.pool.decks[r.index].deck.sectioned_lines()));
                self.open("EDHPowerLevel", url);
            }
            KeyCode::Char('e') => {
                if let Some((pos, r)) = self.selected() {
                    self.status = Some(
                        match export::write_deck(
                            &self.settings.export_dir,
                            pos + 1,
                            &self.pool.decks[r.index].deck,
                            self.settings.format,
                        ) {
                            Ok(p) => (format!("wrote {}", p.display()), false),
                            Err(e) => (format!("export failed: {e:#}"), true),
                        },
                    );
                }
            }
            KeyCode::Char('E') => {
                let ranking: Vec<Ranked> = self.visible.iter().map(|(_, r)| *r).collect();
                let title = self.settings.heading.full();
                let input = ReportInput {
                    title: &title,
                    target: &self.settings.target,
                    mode: self.settings.mode,
                    decks: &self.pool.decks,
                    analyze: &|i| self.pool.details(i),
                    mana: &|i| {
                        let deck = &self.pool.decks[i].deck;
                        let kept = self.mana.as_ref().and_then(|m| m.get(&deck.id).cloned());
                        kept.or_else(|| mana::report(deck, self.pool.cards(), &self.settings.goldfish))
                    },
                    ranking: &ranking,
                    favorites: self.pool.favorites(),
                    limit: self.settings.report_top,
                    format: self.settings.format,
                    show_price: self.settings.show_price,
                    count_columns: &self.settings.count_columns,
                };
                self.status = Some(match export::write_report(&self.settings.export_dir, &input) {
                    Ok(p) => (
                        format!("wrote {} and {} decklists", p.display(), ranking.len().min(self.settings.report_top)),
                        false,
                    ),
                    Err(e) => (format!("export failed: {e:#}"), true),
                });
            }
            _ => {}
        }
        true
    }

    /// What the list shows, after `f` or `F`.
    fn filter_message(&self) -> String {
        match (self.fits_only, self.favorites_only) {
            (false, false) => "showing all decks",
            (true, false) => "showing only decks in the target",
            (false, true) => "showing only favorites",
            (true, true) => "showing only favorites in the target",
        }
        .into()
    }

    fn draw(&mut self, frame: &mut Frame) {
        self.refresh_details();
        let [header, body, footer] =
            // A status message gets a line of its own above the key hints, which always show.
            Layout::vertical([
                Constraint::Length(1),
                Constraint::Fill(1),
                Constraint::Length(if self.status.is_some() { 2 } else { 1 }),
            ])
            .areas(frame.area());
        self.draw_header(frame, header);
        let size = frame.area();
        // The picks get a column on the far left, its room taken half from the list of decks, half
        // from the details or decklist beside it: taken from the list alone, it left the
        // Commander column 3 characters at 180 columns; from the decklist alone, a column of cards
        // fewer to pick from. Short of room, from the whole width; shorter still, picking leaves
        // out the list of decks, and browsing the column.
        self.list_hidden = false;
        let side_by_side = self.settings.layout.side_by_side(size.width, size.height);
        let split = |area: Rect| -> [Rect; 2] {
            if side_by_side {
                Layout::horizontal([Constraint::Percentage(47), Constraint::Fill(1)]).areas(area)
            } else {
                Layout::vertical([Constraint::Percentage(40), Constraint::Fill(1)]).areas(area)
            }
        };
        let [mut left, mut right] = split(body);
        if self.shows_picks() {
            let roomy = body.width >= PICKS_ROOM;
            let w = (body.width / 6).clamp(PICKS_LEAST, 34);
            // Half its room from the list of decks, half from the details: the list keeps room for
            // its commanders' names, the decklist its columns of cards to pick from.
            let list_w = left.width.saturating_sub(w / 2);
            if roomy && side_by_side && list_w >= PICKS_LIST_LEAST {
                let [picks, list, rest] =
                    Layout::horizontal([Constraint::Length(w), Constraint::Length(list_w), Constraint::Fill(1)])
                        .areas(body);
                self.draw_picks(frame, picks);
                (left, right) = (list, rest);
            } else if roomy || (self.picking.is_some() && body.width >= 2 * PICKS_LEAST) {
                let w = if roomy { w } else { (body.width / 3).max(PICKS_LEAST) };
                let [picks, rest] = Layout::horizontal([Constraint::Length(w), Constraint::Fill(1)]).areas(body);
                self.draw_picks(frame, picks);
                self.list_hidden = !roomy;
                [left, right] = if self.list_hidden { [Rect::default(), rest] } else { split(rest) };
            }
        }
        if !self.list_hidden {
            self.draw_table(frame, left);
        }
        match self.pane {
            Pane::Details => self.draw_details(frame, right),
            Pane::Decklist => self.draw_decklist(frame, right),
        }
        self.draw_asking(frame, body);
        self.draw_footer(frame, footer);
    }

    fn draw_header(&self, frame: &mut Frame, area: Rect) {
        let width = usize::from(area.width);
        let cuts = self.header_cuts();
        let line = cuts.iter().find_map(|dropped| self.header_line(dropped, width, false)).unwrap_or_else(|| {
            let least = cuts.last().expect("at least the header in full");
            self.header_line(least, width, true).expect("a forced header always comes out")
        });
        frame.render_widget(Paragraph::new(line), area);
    }

    /// What the header may leave out, from nothing to all of it. Short of room, it gives up what
    /// says least first: where the decks came from (a long tally), the filters every deck shown
    /// passes the same way; then its title shortens to the room left (see [`App::fit_title`]); then
    /// it gives up its own name, how they're ranked, and the target. The name goes only once the
    /// title is down to its columns' names, so a wide terminal keeps it. What's going on and how
    /// many decks there are always stay.
    fn header_cuts(&self) -> Vec<Vec<HeaderDrop>> {
        let order =
            [HeaderDrop::Source, HeaderDrop::ExactFilters, HeaderDrop::Name, HeaderDrop::Rank, HeaderDrop::Target];
        (0..=order.len()).map(|n| order[..n].to_vec()).collect()
    }

    /// The filters the title names: all of them, or without those every deck shown passes the same
    /// way, unless that would leave none ("decks with" alone would say nothing).
    fn shown_parts(&self, dropped: &[HeaderDrop]) -> Vec<usize> {
        let parts = &self.settings.heading.parts;
        let main: Vec<usize> = (0..parts.len()).filter(|&i| !parts[i].exact).collect();
        if dropped.contains(&HeaderDrop::ExactFilters) && !main.is_empty() { main } else { (0..parts.len()).collect() }
    }

    /// The header without `dropped`, `width` wide: the title on the left; what's going on, the target,
    /// the ranking and the counts against the right edge. `None` if it doesn't fit, unless `force`d:
    /// then the title is cut as short as it takes.
    fn header_line(&self, dropped: &[HeaderDrop], width: usize, force: bool) -> Option<Line<'static>> {
        let keeps = |piece| !dropped.contains(&piece);
        let fits = self.ranking.iter().filter(|r| r.fits).count();
        let st = &self.pool.stats;
        let mut lead = Vec::new();
        if keeps(HeaderDrop::Name) {
            lead.push(Span::styled(" edh-scout ", Style::new().reversed().bold().fg(ACCENT)));
        }
        let mut after = Vec::new();
        if keeps(HeaderDrop::Target) {
            after.push(Span::styled(format!(" target {} ", self.settings.target.describe()), Style::new().fg(GOOD)));
        }
        if keeps(HeaderDrop::Rank) {
            after.push(Span::styled(
                format!(" rank: {}{} ", self.settings.mode.label(), if self.mixing() { ", mixed" } else { "" }),
                Style::new().fg(ACCENT),
            ));
        }
        let mut right = Vec::new();
        if self.feed.is_some() {
            let spin = SPINNER[self.spinner_frame() % SPINNER.len()];
            let progress = if let Some((done, of)) = st.stored_lookup {
                format!(" {spin} reading stored decks: {done}/{of} commanders ")
            } else if let Some(what) = &st.preparing {
                format!(" {spin} {what} ")
            } else if st.scoring > 0 {
                format!(" {spin} scoring {} more stored decks ", st.scoring)
            } else if st.scanning() {
                // Without deck tables (the favorites), what loads is each commander's own data.
                let what = if self.settings.source.is_some() { "loading" } else { "scanning" };
                format!(" {spin} {what} commanders {}/{} ", st.commanders_scanned, st.commanders_total)
            } else {
                format!(" {spin} fetching {}/{} ", st.fetched + st.failed, st.queued)
            };
            right.push(Span::styled(progress, Style::new().bold().fg(OK)));
        }
        // What the decks are measured against, right of what's going on so it stays put when that
        // comes and goes.
        right.extend(after);
        let favorites = if self.favorite_count > 0 { format!(", {} ★", self.favorite_count) } else { String::new() };
        let mut counts = format!(" {} decks, {fits} fit{favorites}", self.pool.decks.len());
        if keeps(HeaderDrop::Source) {
            counts += &format!(" · {}", self.settings.source.clone().unwrap_or_else(|| st.summary()));
        }
        right.push(Span::styled(counts, Style::new().fg(DIM)));
        let taken: usize = lead.iter().chain(&right).map(Span::width).sum();
        let room = width.saturating_sub(taken);
        let title = match self.fit_title(dropped, room) {
            Some(title) => title,
            None if force => self.squeezed_title(dropped, room),
            None => return None,
        };
        let mut spans = lead;
        spans.extend(title);
        let used: usize = spans.iter().chain(&right).map(Span::width).sum();
        if used > width && !force {
            return None;
        }
        spans.push(Span::raw(" ".repeat(width.saturating_sub(used))));
        spans.extend(right);
        Some(Line::from(spans))
    }

    /// The title in at most `room` columns, every filter named at least by its count column; `None`
    /// if it can't be. Once the header has given up the filters every deck passes the same way, a
    /// filter too long for the room is cut short (`…`) to fill it, the longest first, or named by its
    /// column (`6+ Q1`) when a cut would show little more; before that, only the title in full will
    /// do.
    fn fit_title(&self, dropped: &[HeaderDrop], room: usize) -> Option<Vec<Span<'static>>> {
        let parts = &self.settings.heading.parts;
        let shown = self.shown_parts(dropped);
        let shrink = dropped.contains(&HeaderDrop::ExactFilters);
        let mut said = vec![Said::Full; shown.len()];
        // A part without a column's name can be cut only once, as far as it goes.
        let mut stuck = vec![false; shown.len()];
        loop {
            let spans = self.title_spans(&shown, &said);
            let over = spans.iter().map(Span::width).sum::<usize>().saturating_sub(room);
            if over == 0 {
                return Some(spans);
            }
            if !shrink {
                return None;
            }
            let len = |k: usize| width(&self.said_text(shown[k], said[k]));
            let k = (0..shown.len())
                .filter(|&k| said[k] != Said::Short && !stuck[k])
                .max_by_key(|&k| (len(k), std::cmp::Reverse(k)))?;
            let want = len(k).saturating_sub(over);
            said[k] = match &parts[shown[k]].short {
                Some(short) if want >= width(short) + CUT_MORE => Said::Cut(want),
                Some(_) => Said::Short,
                None => {
                    stuck[k] = true;
                    if len(k) > CUT_LEAST { Said::Cut(want.max(CUT_LEAST)) } else { said[k] }
                }
            };
        }
    }

    /// The title in `room` columns whatever it takes: every filter by its column, then cut off.
    fn squeezed_title(&self, dropped: &[HeaderDrop], room: usize) -> Vec<Span<'static>> {
        let shown = self.shown_parts(dropped);
        let said: Vec<Said> = shown
            .iter()
            .map(|&i| if self.settings.heading.parts[i].short.is_some() { Said::Short } else { Said::Full })
            .collect();
        let mut spans = self.title_spans(&shown, &said);
        let trailing = spans.pop().expect("the trailing space");
        // Room for the ellipsis and the trailing space.
        let mut over = spans.iter().map(Span::width).sum::<usize>() + 2;
        over = over.saturating_sub(room);
        while over > 0 && spans.len() > 1 {
            let last = spans.last_mut().expect("more than one span");
            let n = last.width();
            if n <= over {
                over -= n;
                spans.pop();
            } else {
                last.content = cut_to(&last.content, n - over).into();
                over = 0;
            }
        }
        if over > 0 {
            let lead = &mut spans[0];
            let n = lead.width();
            lead.content = cut_to(&lead.content, n.saturating_sub(over).max(1)).into();
        }
        spans.push(Span::styled("…", Style::new().bold()));
        spans.push(trailing);
        spans
    }

    /// Part `i` of the title as `said`.
    fn said_text(&self, i: usize, said: Said) -> String {
        let part = &self.settings.heading.parts[i];
        match (said, &part.short) {
            (Said::Short, Some(short)) => short.clone(),
            (Said::Cut(n), _) if n < width(&part.full) => format!("{}…", cut_to(&part.full, n.saturating_sub(1))),
            _ => part.full.clone(),
        }
    }

    /// The title's spans: the lead, then the `shown` parts as `said`, those named by their column in
    /// its colour.
    fn title_spans(&self, shown: &[usize], said: &[Said]) -> Vec<Span<'static>> {
        let heading = &self.settings.heading;
        let bold = Style::new().bold();
        let mut spans = vec![Span::styled(format!(" {}", heading.lead), bold)];
        for (k, (&i, &how)) in shown.iter().zip(said).enumerate() {
            spans.push(Span::styled(if k == 0 { heading.joiner.clone() } else { ", ".into() }, bold));
            let style = match (how, heading.parts[i].column) {
                (Said::Short, Some(column)) => bold.fg(counted_color(column)),
                _ => bold,
            };
            spans.push(Span::styled(self.said_text(i, how), style));
        }
        spans.push(Span::styled(" ", bold));
        spans
    }

    fn draw_table(&mut self, frame: &mut Frame, area: Rect) {
        let show_price = self.settings.show_price;
        let show_commander = self.settings.show_commander;
        let counts = &self.settings.count_columns;
        let mut headers: Vec<String> =
            ["", "#", "Power", "Power*", "B", "Salt", "Struct", "Syn"].map(String::from).to_vec();
        if show_price {
            headers.push("Price".into());
        }
        if show_commander {
            headers.extend(["Color".into(), "Commander".into()]);
        }
        let first_count = headers.len();
        headers.extend(counts.iter().map(|c| c.label.clone()));
        // Only the rows that fit are built: formatting every deck's row each frame cost 15 ms for
        // 11k decks. The table then renders that window, at our own scroll offset.
        let height = usize::from(area.height.saturating_sub(3)).max(1);
        let selected = self.state.selected();
        let offset = window_offset(self.state.offset(), selected, height, self.visible.len());
        *self.state.offset_mut() = offset;
        let end = (offset + height).min(self.visible.len());
        // `#` has room for 3 digits, and grows only once the positions on screen need more.
        let num_w = number_width(self.visible[offset..end].iter().map(|(pos, _)| pos + 1));
        headers[1] = format!("{:>num_w$}", "#");
        // "B4", with room for an arrow ("B4↑") only while a deck on screen moved since it was saved,
        // so the list keeps fitting narrow terminals otherwise.
        let moved = self.visible[offset..end].iter().any(|(_, r)| self.pool.decks[r.index].score.saved_under.is_some());
        let bracket_w: u16 = if moved { 3 } else { 2 };
        // Across commanders, whose deck it is matters more than its themes: the Commander column
        // gets its longest name on screen (up to `COMMANDER_MOST`), Themes what's left, and is left
        // out when that wouldn't show a word.
        let commander_w =
            show_commander.then(|| self.commander_width(area, counts, show_price, num_w as u16 + bracket_w));
        let themes = commander_w.is_none_or(|(_, themes)| themes);
        if themes {
            headers.push("Themes".into());
        }
        // Each count column's header in its filter's colour, as in the details and the decklist.
        let header = Row::new(headers.into_iter().enumerate().map(|(i, h)| {
            let count = i.checked_sub(first_count).and_then(|c| counts.get(c));
            Cell::from(h).style(count.map_or(Style::new(), |c| Style::new().fg(counted_color(c.filter))))
        }))
        .style(Style::new().bold().fg(DIM));
        let rows: Vec<Row> = self.visible[offset..end]
            .iter()
            .map(|(pos, r)| {
                let Entry { deck, score: s, matches } = &self.pool.decks[r.index];
                let base = if r.fits { Style::new() } else { Style::new().fg(DIM) };
                let theme_text =
                    themes.then(|| if deck.meta.tags.is_empty() { "–".to_string() } else { deck.meta.tags.join(", ") });
                // Styled only with a star in it: the selected row is drawn reversed, so a colour
                // on an empty cell would show as a block of it.
                let star = if self.pool.is_favorite(r.index) {
                    Cell::from("★").style(Style::new().fg(OK))
                } else {
                    Cell::from("")
                };
                let mut cells = vec![
                    star,
                    Cell::from(format!("{:>num_w$}", pos + 1)),
                    Cell::from(format!("{:>5}", s.power_label()))
                        .style(Style::new().fg(power_color(&self.settings.target, s.power)).bold()),
                    Cell::from(format!("{:>6}", s.power_star_label()))
                        .style(Style::new().fg(s.power_star.map_or(DIM, |p| power_color(&self.settings.target, p)))),
                    Cell::from(s.bracket_label()).style(Style::new().fg(if r.fits { GOOD } else { BAD })),
                    Cell::from(s.salt.map(|s| format!("{s:>4.0}")).unwrap_or("   –".into()))
                        .style(Style::new().fg(score_color(r.scores.salt))),
                    Cell::from(format!("{:>5.0}%", s.structure * 100.0))
                        .style(Style::new().fg(score_color(s.structure))),
                    Cell::from(s.synergy.map(|s| format!("{:>4.1}%", s * 100.0)).unwrap_or("–".into()))
                        .style(Style::new().fg(score_color(r.scores.synergy))),
                ];
                if show_price {
                    cells.push(Cell::from(
                        deck.meta.price.map(|p| format!("{:>6}", format!("${p:.0}"))).unwrap_or("–".into()),
                    ));
                }
                if show_commander {
                    cells.push(Cell::from(identity_line(deck_identity(deck, self.pool.cards()))));
                    let names: Vec<&str> = deck.commanders.iter().map(|c| front_face(c)).collect();
                    // A name cut short ends in "…", so it doesn't pass for a whole one.
                    let name = names.join(" + ");
                    let room = commander_w.map_or(usize::MAX, |(w, _)| usize::from(w));
                    let name = if crate::view::width(&name) > room {
                        format!("{}…", cut_to(&name, room.saturating_sub(1)))
                    } else {
                        name
                    };
                    cells.push(Cell::from(name).style(Style::new().fg(ACCENT)));
                }
                for c in counts {
                    let n = c.cell(matches);
                    cells.push(Cell::from(format!("{n:>w$}", w = c.label.chars().count().max(3))));
                }
                if let Some(t) = theme_text {
                    cells.push(Cell::from(t));
                }
                Row::new(cells).style(base)
            })
            .collect();
        let mut widths = vec![
            Constraint::Length(1),
            Constraint::Length(num_w as u16),
            Constraint::Length(5),
            Constraint::Length(6),
            Constraint::Length(bracket_w),
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(5),
        ];
        if show_price {
            widths.push(Constraint::Length(6));
        }
        if let Some((w, themes)) = commander_w {
            widths.push(Constraint::Length(5));
            widths.push(if themes { Constraint::Length(w) } else { Constraint::Fill(1) });
        }
        widths.extend(counts.iter().map(|c| Constraint::Length(c.label.chars().count().max(3) as u16)));
        if themes {
            widths.push(Constraint::Fill(1));
        }
        let title = match (self.fits_only, self.favorites_only) {
            (false, false) => " Decks ",
            (true, false) => " Decks in target ",
            (false, true) => " Favorites ",
            (true, true) => " Favorites in target ",
        };
        // While picking from the cards, the selected deck keeps its arrow but not its highlight:
        // one pane at a time has the reversed cursor, the one the keys act on.
        let focus = self.picking.as_ref().map(|p| p.focus);
        let (highlight, border) = match focus {
            None => (Style::new().add_modifier(Modifier::REVERSED), Style::new()),
            Some(Focus::Decks) => (Style::new().add_modifier(Modifier::REVERSED), Style::new().fg(ACCENT)),
            Some(_) => (Style::new().add_modifier(Modifier::BOLD), Style::new()),
        };
        let table = Table::new(rows, widths)
            .header(header)
            .block(Block::bordered().border_style(border).title(title.bold()))
            .row_highlight_style(highlight)
            .highlight_symbol("▶ ");
        let mut window = TableState::default().with_selected(selected.map(|s| s - offset));
        frame.render_stateful_widget(table, area, &mut window);
    }

    /// The Commander column's width in a list of decks `area` wide, and whether Themes still gets a
    /// column (at least [`THEMES_LEAST`] wide) beside it: the longest commander name on screen, up
    /// to [`COMMANDER_MOST`], out of what the other columns leave.
    /// `lead`: the widths of the `#` and bracket columns, which vary.
    fn commander_width(&self, area: Rect, counts: &[CountColumn], show_price: bool, lead: u16) -> (u16, bool) {
        let height = usize::from(area.height.saturating_sub(3)).max(1);
        let offset = self.state.offset().min(self.visible.len());
        let end = (offset + height).min(self.visible.len());
        let longest = self.visible[offset..end]
            .iter()
            .map(|(_, r)| {
                let names: Vec<&str> = self.pool.decks[r.index].deck.commanders.iter().map(|c| front_face(c)).collect();
                crate::view::width(&names.join(" + "))
            })
            .max()
            .unwrap_or(9) as u16;
        // The star, Power, Power*, Salt, Struct, Syn, (Price,) Color, the counts, and `lead`; a
        // space between each two columns (Commander and Themes among them); the borders and the
        // cursor's arrow.
        let count_ws: Vec<u16> = counts.iter().map(|c| c.label.chars().count().max(3) as u16).collect();
        let fixed: u16 = [1, 5, 6, 4, 6, 5, 5].iter().sum::<u16>()
            + lead
            + if show_price { 6 } else { 0 }
            + count_ws.iter().sum::<u16>();
        let gaps = 9 + u16::from(show_price) + count_ws.len() as u16;
        let room = area.width.saturating_sub(fixed + gaps + 2 + 2);
        let want = longest.clamp(9, COMMANDER_MOST);
        if room >= want + 1 + THEMES_LEAST { (want, true) } else { (room, false) }
    }

    fn pane_title(&self) -> Option<(String, &Deck)> {
        let (pos, r) = self.selected()?;
        let deck = &self.pool.decks[r.index].deck;
        let star = if self.pool.is_favorite(r.index) { "★ " } else { "" };
        Some((format!(" {star}#{} · {} ", pos + 1, deck.id), deck))
    }

    fn draw_details(&self, frame: &mut Frame, area: Rect) {
        let Some((title, _)) = self.pane_title() else {
            let msg = if self.favorites_only && self.fits_only && self.favorite_count > 0 {
                "None of the favorites is in the target: f shows them all."
            } else if self.favorites_only && !self.ranking.is_empty() {
                "None of these decks is a favorite yet: F shows them all again, and * marks the selected deck."
            } else if self.feed.is_some() && self.settings.show_commander {
                &format!(
                    "Searching commanders for {} — they show up here as they're found (a deck every few \
                     seconds; the header counts the commanders scanned).",
                    self.settings.heading.full()
                )
            } else if self.feed.is_some() {
                "Fetching decklists in the background — they show up here as they arrive (one every few seconds)."
            } else {
                "No decks to show."
            };
            let p = Paragraph::new(Span::styled(msg, Style::new().fg(DIM))).wrap(Wrap { trim: false });
            frame.render_widget(p.block(Block::bordered()), area);
            return;
        };
        let (_, r) = self.selected().expect("selected");
        let Some((_, a)) = &self.details else { return };
        let deck = &self.pool.decks[r.index].deck;
        let mana = match &self.mana {
            None => ManaView::Off,
            Some(m) => m.get(&deck.id).map_or(ManaView::Pending(m.games()), ManaView::Ready),
        };
        let lines = detail_lines(deck, a, &self.settings.target, Some(&r), self.settings.show_price, mana);
        let lines = wrap_lines(lines, area.width.saturating_sub(2) as usize);
        let p = Paragraph::new(lines)
            .scroll((self.scroll, 0))
            .block(Block::bordered().title(title.bold()).title_bottom(Line::from(" ⏎ decklist ").right_aligned()));
        frame.render_widget(p, area);
    }

    fn draw_decklist(&mut self, frame: &mut Frame, area: Rect) {
        let Some((title, _)) = self.pane_title() else { return };
        let Some((_, r)) = self.selected() else { return };
        // Cards a -T filter counted are marked, in the filter's colour: one slot per filter that
        // counted any card here, so a card several count has several marks, always in the same order.
        // Quiet filters too (one Urza's Saga): they have no detail line, but the card is still worth finding.
        let matches = &self.pool.decks[r.index].matches;
        // While picking, only the picks are marked: a filter's marks would read as picks.
        let picking = self.picking.is_some();
        let slots: Vec<usize> = (0..matches.len()).filter(|&i| !picking && !matches[i].cards.is_empty()).collect();
        let mut hint: Vec<Span> = vec![Span::raw(" ")];
        for &i in &slots {
            let style = Style::new().fg(counted_color(i));
            hint.extend([
                Span::styled("▸ ", style),
                Span::styled(short_label(&matches[i].label, i), style),
                " ".into(),
            ]);
        }
        if !slots.is_empty() {
            hint.push("· ".into());
        }
        hint.push(if picking { "space pick ".into() } else { "c pick cards · ⏎ details ".into() });
        let focused = self.picking.as_ref().is_some_and(|p| p.focus == Focus::Cards);
        let border = if focused { Style::new().fg(ACCENT) } else { Style::new() };
        let block =
            Block::bordered().border_style(border).title(title.bold()).title_bottom(Line::from(hint).right_aligned());
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let list = pick::list_lines(&self.pool.decks[r.index].deck, self.pool.cards());
        let cursor = if picking { self.card_line(&list) } else { None };
        let matches = &self.pool.decks[r.index].matches;
        let counted_by = |name: &str| -> Vec<bool> {
            slots.iter().map(|&i| matches[i].cards.iter().any(|(n, _)| n == name)).collect()
        };
        let mut lines: Vec<Line> = Vec::new();
        for (at, line) in list.iter().enumerate() {
            let (qty, name, commander) = match line {
                pick::ListLine::Group(group) => {
                    lines.push(Line::from(Span::styled(group.clone(), Style::new().bold().fg(ACCENT))));
                    continue;
                }
                pick::ListLine::Blank => {
                    lines.push(Line::default());
                    continue;
                }
                pick::ListLine::Card { qty, name, commander } => (qty, name, *commander),
            };
            let by = counted_by(name);
            let mut spans: Vec<Span> = Vec::new();
            // While picking, a tick for the picks (the commanders' boxes are in the column).
            let picked = picking && self.picks.cards.iter().any(|c| pick::same_card(c, name));
            if picking {
                spans.push(if picked { Span::styled("✓", Style::new().fg(GOOD).bold()) } else { " ".into() });
            }
            spans.extend(
                slots.iter().zip(&by).map(|(&i, &yes)| {
                    if yes { Span::styled("▸", Style::new().fg(counted_color(i))) } else { " ".into() }
                }),
            );
            if spans.is_empty() {
                spans.push(" ".into());
            }
            // The name in the colour of the first filter that counted it; a pick in green.
            let first = slots.iter().zip(&by).find(|(_, yes)| **yes).map(|(&i, _)| i);
            let mut style = first.map_or(Style::new(), |i| Style::new().fg(counted_color(i)));
            if picked {
                style = Style::new().fg(GOOD).bold();
            } else if picking && commander {
                style = Style::new().fg(DIM);
            }
            spans.push(Span::styled(format!("{qty} {name}"), style));
            let line = Line::from(spans);
            lines.push(match cursor {
                Some(c) if c == at && focused => line.reversed(),
                Some(c) if c == at => line.underlined(),
                _ => line,
            });
        }
        let cols = ((inner.width / 34).max(1) as usize).min(4);
        let per = lines.len().div_ceil(cols).max(1);
        self.list_grid = (cols, per);
        // While picking, the list scrolls to keep the cursor in view.
        if let Some(c) = cursor {
            let (row, height) = (c % per, usize::from(inner.height).max(1));
            let scroll = usize::from(self.scroll);
            if row < scroll {
                self.scroll = row as u16;
            } else if row >= scroll + height {
                self.scroll = (row + 1 - height) as u16;
            }
        }
        let areas = Layout::horizontal(vec![Constraint::Fill(1); cols]).split(inner);
        for (i, chunk) in lines.chunks(per).enumerate() {
            if let Some(a) = areas.get(i) {
                frame.render_widget(Paragraph::new(chunk.to_vec()).scroll((self.scroll, 0)), *a);
            }
        }
    }

    fn draw_footer(&self, frame: &mut Frame, area: Rect) {
        let mut area = area;
        if let Some((msg, err)) = &self.status {
            let [status, keys] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
            // A note (no Forge scripts yet, …) is worth a look, not an alarm.
            let colour = match (*err, msg.starts_with("note:")) {
                (true, true) => OK,
                (true, false) => BAD,
                (false, _) => GOOD,
            };
            frame.render_widget(Paragraph::new(Span::styled(format!(" {msg}"), Style::new().fg(colour))), status);
            area = keys;
        }
        let line = match &self.status {
            _ if area.height == 0 => return,
            _ if self.picking.is_some() => self.pick_footer(usize::from(area.width)),
            _ => {
                let keys =
                    footer_keys(usize::from(area.width), self.pool.keeps_favorites(), self.settings.show_commander);
                let mut spans = vec![Span::raw(" ")];
                for (k, what) in keys {
                    spans.push(Span::styled(k, Style::new().bold().fg(ACCENT)));
                    spans.push(Span::styled(format!(" {what}  "), Style::new().fg(DIM)));
                }
                Line::from(spans)
            }
        };
        frame.render_widget(Paragraph::new(line), area);
    }
}

/// The key hints for a footer `width` columns wide, in display order. The arrow keys go without
/// saying; when the rest don't fit, the least needed ones are left out, and `q quit` always
/// stays. `favorites`: `*` and `F` work; `mix`: so does `m` (across commanders).
fn footer_keys(width: usize, favorites: bool, mix: bool) -> Vec<(&'static str, &'static str)> {
    // (key, what, how readily it's left out: lowest first, 0 never)
    let mut keys: Vec<(&str, &str, u8)> = vec![
        ("⏎", "list/details", 2),
        ("c", "new search", 3),
        ("J/K", "scroll", 14),
        ("r", "rank", 5),
        ("f", "fits only", 6),
        ("o", "EDHREC", 11),
        ("s", "source", 13),
        ("p", "EDHPowerLevel", 12),
        ("e", "export deck", 7),
        ("E", "export report", 10),
        ("q", "quit", 0),
    ];
    if favorites {
        keys.insert(5, ("*", "favorite", 4));
        keys.insert(6, ("F", "★ only", 8));
    }
    if mix {
        keys.insert(5, ("m", "mix", 9));
    }
    // Most needed first, each if it still fits: a leading space, then "k what  " per key.
    let mut by_need: Vec<usize> = (0..keys.len()).collect();
    by_need.sort_by_key(|&i| keys[i].2);
    let mut used = 1;
    let mut shown = vec![false; keys.len()];
    for i in by_need {
        let (k, what, rank) = keys[i];
        let w = k.chars().count() + what.chars().count() + 3;
        if rank == 0 || used + w <= width {
            used += w;
            shown[i] = true;
        }
    }
    keys.into_iter().zip(shown).filter(|(_, s)| *s).map(|((k, w, _), _)| (k, w)).collect()
}

/// The width of the `#` column: 3, or the digits of the largest of these positions if it has more.
/// Up to 999 the column stays put while scrolling.
fn number_width(positions: impl Iterator<Item = usize>) -> usize {
    positions.max().map_or(0, |n| n.max(1).ilog10() as usize + 1).max(3)
}

/// The first row to show in a window of `height` rows over `len`: the previous one, moved just
/// enough to keep the selection in view, and never past the end.
fn window_offset(previous: usize, selected: Option<usize>, height: usize, len: usize) -> usize {
    let mut offset = previous.min(len.saturating_sub(height));
    if let Some(sel) = selected {
        if sel < offset {
            offset = sel;
        } else if sel >= offset + height {
            offset = sel + 1 - height;
        }
    }
    offset
}

/// The browser closed for a new search and left the terminal as it was (raw, on the alternate
/// screen), so the search starts on the browser's screen: see [`Interlude`]. [`release`] gives it
/// back.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Is the terminal still the browser's, between one search and the next?
pub fn held() -> bool {
    HELD.load(std::sync::atomic::Ordering::SeqCst)
}

/// Give the terminal back, if the browser kept it for a search that won't open.
pub fn release() {
    if HELD.swap(false, std::sync::atomic::Ordering::SeqCst) {
        ratatui::restore();
    }
}

/// The screen while the next search starts: what it's for, and the steps to it.
pub struct Interlude {
    terminal: std::cell::RefCell<DefaultTerminal>,
    title: String,
}

impl Interlude {
    /// On the screen the browser left, if it left it ([`held`]).
    pub fn new(title: String) -> Option<Self> {
        held().then(|| {
            let mut terminal = ratatui::init();
            let _ = terminal.clear();
            Self { terminal: std::cell::RefCell::new(terminal), title }
        })
    }

    /// Show the step under way and the latest notes.
    pub fn show(&self, step: &str, notes: &[String]) {
        let title = &self.title;
        let _ = self.terminal.borrow_mut().draw(|frame| {
            let [header, body] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(frame.area());
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" edh-scout ", Style::new().reversed().bold().fg(ACCENT)),
                    Span::styled(" starting a new search", Style::new().bold()),
                ])),
                header,
            );
            let mut lines = vec![
                Line::from(vec![Span::styled("Decks with ", Style::new().fg(DIM)), Span::raw(title.clone())]),
                Line::default(),
                Line::from(Span::styled(format!("{} {step} …", SPINNER[0]), Style::new().bold().fg(OK))),
                Line::default(),
            ];
            let room = usize::from(body.height.saturating_sub(8));
            let skip = notes.len().saturating_sub(room);
            lines.extend(notes[skip..].iter().map(|n| Line::styled(n.clone(), Style::new().fg(DIM))));
            let w = body.width.min(110);
            let [_, area, _] =
                Layout::horizontal([Constraint::Fill(1), Constraint::Length(w), Constraint::Fill(1)]).areas(body);
            let p =
                Paragraph::new(lines).wrap(Wrap { trim: false }).block(Block::bordered().title(" New search ".bold()));
            frame.render_widget(p, area);
        });
    }
}

pub fn run(app: &mut App) -> Result<()> {
    if let Some(h) = app.http {
        h.set_quiet(true);
    }
    let mut terminal: DefaultTerminal = ratatui::init();
    // A screen kept from the last search still shows it: start from a clean one.
    if HELD.swap(false, std::sync::atomic::Ordering::SeqCst) {
        terminal.clear()?;
    }
    let result = (|| -> Result<()> {
        // Draw only when something changed: a key, a resize, decks arriving, or (while work goes
        // on in the background) the spinner moving on.
        let mut dirty = true;
        let mut spun = usize::MAX;
        loop {
            dirty |= app.pump();
            dirty |= app.expire_status();
            if app.feed.is_some() && app.spinner_frame() != spun {
                spun = app.spinner_frame();
                dirty = true;
            }
            if dirty {
                terminal.draw(|f| app.draw(f))?;
                dirty = false;
            }
            // Wake up regularly to pick up decks arriving in the background.
            if event::poll(TICK)? {
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        if !app.handle(key) {
                            return Ok(());
                        }
                        dirty = true;
                    }
                    Event::Resize(..) => dirty = true,
                    _ => {}
                }
            }
        }
    })();
    // Closed for a new search: the screen stays the browser's until that search opens.
    if result.is_ok() && app.request.is_some() {
        HELD.store(true, std::sync::atomic::Ordering::SeqCst);
    } else {
        ratatui::restore();
    }
    if let Some(h) = app.http {
        h.set_quiet(false);
    }
    result
}

#[cfg(test)]
mod scenarios;

#[cfg(test)]
mod tests {
    use super::{footer_keys, number_width, window_offset};

    #[test]
    fn the_number_column_fits_the_positions_on_screen() {
        // Three digits' room whatever is on screen, so scrolling up to 999 never shifts the table.
        assert_eq!(number_width([].into_iter()), 3);
        assert_eq!(number_width([1, 2, 9].into_iter()), 3);
        assert_eq!(number_width([999].into_iter()), 3);
        // Past 999 it grows (the old fixed width cut row 11066 to "110").
        assert_eq!(number_width([998, 1000].into_iter()), 4);
        assert_eq!(number_width([11030, 11066].into_iter()), 5);
    }

    #[test]
    fn the_footer_fits_its_width_and_keeps_quit() {
        let width = |keys: &[(&str, &str)]| {
            1 + keys.iter().map(|(k, w)| k.chars().count() + w.chars().count() + 3).sum::<usize>()
        };
        // Every key fits 180 columns, one commander or many.
        for (favorites, mix) in [(true, false), (true, true), (false, false)] {
            let all = footer_keys(usize::MAX, favorites, mix);
            assert_eq!(footer_keys(180, favorites, mix), all);
            assert!(width(&all) <= 180, "{}", width(&all));
        }
        // Narrower, the most needed stay, in their places, and quit stays last; a short hint
        // further down takes room a long one left.
        let narrow = footer_keys(80, true, true);
        assert!(width(&narrow) <= 80);
        let names: Vec<&str> = narrow.iter().map(|(k, _)| *k).collect();
        assert_eq!(names, vec!["⏎", "c", "r", "f", "m", "*", "q"]);
        let names: Vec<&str> = footer_keys(90, true, false).iter().map(|(k, _)| *k).collect();
        assert_eq!(names, vec!["⏎", "c", "r", "f", "*", "e", "q"]);
        assert_eq!(footer_keys(0, true, true), vec![("q", "quit")]);
    }

    #[test]
    fn the_window_follows_the_selection_and_stays_in_range() {
        // Moving within the window keeps it still; leaving it scrolls just enough.
        assert_eq!(window_offset(0, Some(5), 10, 100), 0);
        assert_eq!(window_offset(0, Some(10), 10, 100), 1);
        assert_eq!(window_offset(20, Some(19), 10, 100), 19);
        assert_eq!(window_offset(20, Some(25), 10, 100), 20);
        // A list that shrank (the fits filter) pulls the window back.
        assert_eq!(window_offset(50, Some(3), 10, 8), 0);
        assert_eq!(window_offset(50, None, 10, 30), 20);
        assert_eq!(window_offset(0, None, 10, 0), 0);
    }
}
