//! Picking cards from the decklists for a new search: decks that play all or some of them (a
//! package, see [`crate::package`]), for the same commander or any.
//!
//! `c` opens picking: the picks get a column on the far left (the commanders' checkboxes, then the
//! cards), and the decklist a cursor. The arrow keys move within a pane and across to the next
//! one, space picks (or drops) what's under the cursor, and ⏎ asks how many of the cards a deck
//! must play, then closes the browser with a [`NewSearch`] for the caller to start. The column
//! stays while browsing that search's decks, so it can be picked from again.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

use edh_data::text::front_face;

use std::collections::HashMap;
use std::rc::Rc;

use super::App;
use crate::filters::PACKAGE_MAX;
use crate::view::{ACCENT, DIM, GOOD, cut_to, grouped_list, width};

/// What the browser asks for when it closes to start a new search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSearch {
    /// Cards the decks must play `min`+ of; none leaves the package out.
    pub cards: Vec<String>,
    pub min: u32,
    /// The commanders to keep; none searches across commanders.
    pub commanders: Vec<String>,
}

impl NewSearch {
    /// What it's for, in words: `at least 2 of A; B; C · any commander`.
    pub fn describe(&self) -> String {
        let names: Vec<&str> = self.cards.iter().map(|c| front_face(c)).collect();
        let n = names.len() as u32;
        let cards = match (self.min, n) {
            (_, 0) => "no picked cards".to_string(),
            (_, 1) => names[0].to_string(),
            (2, 2) => format!("both {} and {}", names[0], names[1]),
            (m, n) if m >= n => format!("all of {}", names.join("; ")),
            (m, _) => format!("at least {m} of {}", names.join("; ")),
        };
        let commanders = commander_label(&(!self.commanders.is_empty()).then(|| self.commanders.clone()));
        format!("{cards} · {commanders}")
    }
}

/// The package search the browser shows the decks of, if it is one: its column shows from the
/// start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub cards: Vec<String>,
    pub min: u32,
}

/// Where the arrow keys and space act while picking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Focus {
    /// The column of picks.
    Picked,
    /// The list of decks, to pick from another one.
    Decks,
    /// The selected deck's cards.
    Cards,
}

/// The picks, kept while browsing and changed while picking.
#[derive(Default)]
pub(super) struct Picks {
    pub cards: Vec<String>,
    /// The commanders to search, once chosen: `Some(None)` for any. Until then, the decks' own
    /// (any, across commanders).
    pub commander: Option<Option<Vec<String>>>,
}

/// Picking, under way.
pub(super) struct Picking {
    pub focus: Focus,
    /// The card under the decklist's cursor, by name: it stays on it when the deck changes, if the
    /// other deck has it too.
    pub card: Option<String>,
    /// The column's row under its cursor: the commanders first, then the cards.
    pub row: usize,
    /// How many of the cards a deck must play, while ⏎ asks.
    pub asking: Option<u32>,
}

/// One line of the decklist as picking shows it.
pub(super) enum ListLine {
    Group(String),
    Card { qty: u32, name: String, commander: bool },
    Blank,
}

impl ListLine {
    /// A card of the 99: commanders aren't counted by card filters, so they can't be picked.
    pub fn pickable(&self) -> Option<&str> {
        match self {
            ListLine::Card { name, commander: false, .. } => Some(name),
            _ => None,
        }
    }
}

/// The decklist's lines, by type as [`grouped_list`] has it.
pub(super) fn list_lines(deck: &edh_data::deck::Deck, cards: &edh_data::cards::CardDb) -> Vec<ListLine> {
    let mut out = Vec::new();
    for (group, list) in grouped_list(deck, cards) {
        let n: u32 = list.iter().map(|(q, _)| q).sum();
        let commander = group == "Commander";
        out.push(ListLine::Group(format!("{group} ({n})")));
        out.extend(list.into_iter().map(|(qty, name)| ListLine::Card { qty, name, commander }));
        out.push(ListLine::Blank);
    }
    out
}

/// The next pickable line after `at` (before it, going up), if there is one.
pub(super) fn step(pickable: &[bool], at: usize, down: bool) -> Option<usize> {
    if down { (at + 1..pickable.len()).find(|&i| pickable[i]) } else { (0..at).rev().find(|&i| pickable[i]) }
}

/// The line → (← going left) moves to from `at`, for columns of `per` lines: in the next column,
/// the first card of the section beside `at` (the one whose heading is nearest above its row), or
/// of the section the column carries on from the one before. `starts` marks the headings of
/// sections with cards to pick. `None` past the last (first) column.
pub(super) fn across(pickable: &[bool], starts: &[bool], at: usize, per: usize, right: bool) -> Option<usize> {
    let per = per.max(1);
    let col = at / per;
    let col = if right { col + 1 } else { col.checked_sub(1)? };
    let start = col * per;
    if start >= pickable.len() {
        return None;
    }
    let end = (start + per).min(pickable.len());
    let row = (start + at % per).min(end - 1);
    let section = (start..=row).rev().find(|&i| starts[i]).unwrap_or(start);
    (section..end).chain(start..section).find(|&i| pickable[i])
}

/// Which lines head a section with cards to pick (see [`across`]).
pub(super) fn section_starts(lines: &[ListLine]) -> Vec<bool> {
    (0..lines.len())
        .map(|i| matches!(lines[i], ListLine::Group(_)) && lines.get(i + 1).is_some_and(|l| l.pickable().is_some()))
        .collect()
}

/// The commanders with decks that play the picks ([`App::matching`]), for one state of the list
/// and the picks: working them out goes through every deck on show.
pub(super) struct MatchingMemo {
    /// The list's generation, the picks, and how many of them a deck must play.
    key: (u64, Vec<String>, u32),
    commanders: Rc<Vec<(Vec<String>, usize)>>,
}

/// The count list's lines: all of `n` cards, then down to one.
fn count_label(min: u32, n: u32) -> String {
    match (min, n) {
        (_, 1) => "the card".into(),
        (2, 2) => "both cards".into(),
        (m, n) if m == n => format!("all {n} cards"),
        (m, n) => format!("at least {m} of the {n}"),
    }
}

impl App<'_> {
    /// Does the column of picks show? While picking, and while there's a package to show.
    pub(super) fn shows_picks(&self) -> bool {
        self.picking.is_some() || !self.picks.cards.is_empty() || self.settings.package.is_some()
    }

    /// Are these the decks of one commander (or pair)? Then a new search keeps it, unless told not to.
    fn one_commander(&self) -> bool {
        !self.settings.commanders.is_empty()
    }

    /// The commanders a new search keeps unless told otherwise: the decks' own, or any.
    fn default_commanders(&self) -> Option<Vec<String>> {
        self.one_commander().then(|| self.settings.commanders.clone())
    }

    /// The commanders a new search is for, as chosen so far; `None` for any.
    pub(super) fn chosen_commanders(&self) -> Option<Vec<String>> {
        self.picks.commander.clone().unwrap_or_else(|| self.default_commanders())
    }

    /// How many of the picks a deck must play, as the column says: as the count list has it while
    /// it's open, else the search's count while it's for cards, else all of them.
    fn wanted_min(&self) -> u32 {
        let n = self.picks.cards.len() as u32;
        self.picking
            .as_ref()
            .and_then(|p| p.asking)
            .unwrap_or_else(|| self.settings.package.as_ref().map_or(n, |p| p.min.min(n)))
    }

    /// The commanders (a pair as one) of the decks on show that play at least
    /// [`App::wanted_min`] of the picks, each distinct card once (every deck on show, with nothing
    /// picked), with how many such decks each has: the most first.
    pub(super) fn matching(&self) -> Rc<Vec<(Vec<String>, usize)>> {
        let min = self.wanted_min();
        let key = (self.visible_gen, self.picks.cards.clone(), min);
        if let Some(memo) = &*self.matching_memo.borrow()
            && memo.key == key
        {
            return Rc::clone(&memo.commanders);
        }
        // A pick by its name, or by its front face where a deck lists it so; not where the front
        // face is a card of its own (Bind // Liberate's "Bind"), as a decklist would read it.
        let cards = self.pool.cards();
        let picks: Vec<(&str, &str)> = self
            .picks
            .cards
            .iter()
            .map(|c| {
                let front = front_face(c);
                let own = cards.get(front).is_some_and(|f| f.name == *c);
                (c.as_str(), if own { front } else { c.as_str() })
            })
            .collect();
        let mut counts: HashMap<&Vec<String>, usize> = HashMap::new();
        for (_, r) in &self.visible {
            let deck = &self.pool.decks[r.index].deck;
            let has =
                picks.iter().filter(|(name, front)| deck.cards.contains_key(*name) || deck.cards.contains_key(*front));
            if has.count() as u32 >= min {
                *counts.entry(&deck.commanders).or_default() += 1;
            }
        }
        let mut commanders: Vec<(Vec<String>, usize)> = counts.into_iter().map(|(c, n)| (c.clone(), n)).collect();
        commanders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let commanders = Rc::new(commanders);
        *self.matching_memo.borrow_mut() = Some(MatchingMemo { key, commanders: Rc::clone(&commanders) });
        commanders
    }

    /// The commander choices, top to bottom: any commander; then the decks' own when they're one
    /// commander's (with a pair, each of them alone too), else every commander with decks on show
    /// that play the picks: the selected deck's first (a pair, each alone too), then the most
    /// first; and the one chosen, if it's none of those.
    pub(super) fn commander_options(&self) -> Vec<Option<Vec<String>>> {
        let mut out = vec![None];
        let add = |out: &mut Vec<Option<Vec<String>>>, c: Vec<String>| {
            let c = Some(c);
            if !out.contains(&c) {
                out.push(c);
            }
        };
        match self.default_commanders() {
            Some(base) => {
                add(&mut out, base.clone());
                if base.len() > 1 {
                    base.iter().for_each(|c| add(&mut out, vec![c.clone()]));
                }
            }
            None => {
                // The selected deck's first (when its decks play the picks), then the rest.
                let matching = self.matching();
                let selected = self.selected().map(|(_, r)| &self.pool.decks[r.index].deck.commanders);
                if let Some(c) = selected.filter(|c| matching.iter().any(|(m, _)| m == *c)) {
                    add(&mut out, c.clone());
                    if c.len() > 1 {
                        c.iter().for_each(|one| add(&mut out, vec![one.clone()]));
                    }
                }
                for (c, _) in matching.iter() {
                    add(&mut out, c.clone());
                }
            }
        }
        let chosen = self.chosen_commanders();
        if !out.contains(&chosen) {
            out.insert(1, chosen);
        }
        out
    }

    /// The selected deck's decklist as picking shows it.
    pub(super) fn pick_lines(&self) -> Vec<ListLine> {
        self.selected().map_or_else(Vec::new, |(_, r)| list_lines(&self.pool.decks[r.index].deck, self.pool.cards()))
    }

    /// Start picking, from the selected deck's cards.
    pub(super) fn start_picking(&mut self) {
        if self.selected().is_none() {
            self.status = Some(("no deck to pick cards from".into(), true));
            return;
        }
        // Back on the card it was on the last time, if this deck has it.
        let first = self.pick_lines().iter().find_map(|l| l.pickable().map(String::from));
        let card = self.last_card.clone().or(first);
        // With picks the selected deck has none of (a result of the search for them), the column
        // is where they can be changed: start there, on the first card.
        let lines = self.pick_lines();
        let has_one =
            self.picks.cards.iter().any(|c| lines.iter().any(|l| l.pickable().is_some_and(|n| same_card(c, n))));
        // So does a search for cards: changing it starts from its cards.
        let editing = self.settings.package.is_some() && !self.picks.cards.is_empty();
        let focus = if !self.picks.cards.is_empty() && (!has_one || editing) { Focus::Picked } else { Focus::Cards };
        if focus == Focus::Picked {
            let msg = "↓ past the cards to choose whose decks · space drops a card · tab picks more from the deck";
            self.status = Some((msg.into(), false));
        }
        self.picking = Some(Picking { focus, card, row: 0, asking: None });
        self.pane = super::Pane::Decklist;
        self.scroll = 0;
    }

    /// The decklist line under the cursor, putting the cursor back on a card if its card isn't in
    /// this deck.
    pub(super) fn card_line(&mut self, lines: &[ListLine]) -> Option<usize> {
        let picking = self.picking.as_mut()?;
        let at = picking.card.as_deref().and_then(|c| lines.iter().position(|l| l.pickable() == Some(c)));
        let at = at.or_else(|| lines.iter().position(|l| l.pickable().is_some()));
        picking.card = at.and_then(|i| lines[i].pickable().map(String::from));
        at
    }

    /// A key while picking. `false` closes the browser: to quit, or with a [`NewSearch`] to start.
    pub(super) fn handle_pick(&mut self, key: ratatui::crossterm::event::KeyEvent) -> bool {
        use ratatui::crossterm::event::{KeyCode, KeyModifiers};
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if matches!(key.code, KeyCode::Char('c')) && ctrl {
            return false;
        }
        if self.picking.as_ref().is_some_and(|p| p.asking.is_some()) {
            return self.handle_asking(key.code);
        }
        let focus = self.picking.as_ref().map_or(Focus::Cards, |p| p.focus);
        match key.code {
            KeyCode::Char('q') => return false,
            KeyCode::Esc | KeyCode::Char('c') => {
                self.last_card = self.picking.take().and_then(|p| p.card);
                self.status = Some(self.picks_message());
            }
            KeyCode::Enter => self.confirm_picks(),
            KeyCode::Tab => self.focus_next(true),
            KeyCode::BackTab => self.focus_next(false),
            KeyCode::Left | KeyCode::Char('h') => self.pick_across(false),
            KeyCode::Right | KeyCode::Char('l') => self.pick_across(true),
            KeyCode::Down | KeyCode::Char('j') => self.pick_move(1),
            KeyCode::Up | KeyCode::Char('k') => self.pick_move(-1),
            KeyCode::PageDown if focus == Focus::Cards => self.pick_section(true),
            KeyCode::PageUp if focus == Focus::Cards => self.pick_section(false),
            KeyCode::PageDown => self.pick_move(10),
            KeyCode::PageUp => self.pick_move(-10),
            KeyCode::Home => self.pick_move(-100_000),
            KeyCode::End => self.pick_move(100_000),
            KeyCode::Char(' ') if focus == Focus::Decks => {
                self.status = Some(("→ moves to this deck's cards, to pick from them".into(), false));
            }
            KeyCode::Char(' ') => self.toggle_under_cursor(),
            KeyCode::Delete | KeyCode::Backspace if focus != Focus::Decks => self.toggle_under_cursor(),
            _ => {}
        }
        // ⏎ with one card (or none) searches at once.
        self.request.is_none()
    }

    /// What the column holds, after leaving picking.
    fn picks_message(&self) -> (String, bool) {
        match self.picks.cards.len() {
            0 => ("done picking".into(), false),
            n => (format!("{n} card{} picked: c to pick more or to search", if n == 1 { "" } else { "s" }), false),
        }
    }

    /// The panes picking can move between, left to right: the decks only when they're on show.
    fn pick_panes(&self) -> Vec<Focus> {
        if self.list_hidden {
            vec![Focus::Picked, Focus::Cards]
        } else {
            vec![Focus::Picked, Focus::Decks, Focus::Cards]
        }
    }

    fn set_focus(&mut self, focus: Focus) {
        let last = self.picked_rows().saturating_sub(1);
        if let Some(p) = self.picking.as_mut() {
            p.focus = focus;
            p.row = p.row.min(last);
        }
    }

    /// Tab: the next pane (the one before, with shift), round.
    fn focus_next(&mut self, forward: bool) {
        let panes = self.pick_panes();
        let Some(p) = &self.picking else { return };
        let at = panes.iter().position(|f| *f == p.focus).unwrap_or(0);
        let next = if forward { (at + 1) % panes.len() } else { (at + panes.len() - 1) % panes.len() };
        self.set_focus(panes[next]);
    }

    /// ← and →: to the next column of cards, or past the last one to the next pane.
    fn pick_across(&mut self, right: bool) {
        let Some(focus) = self.picking.as_ref().map(|p| p.focus) else { return };
        if focus == Focus::Cards {
            let lines = self.pick_lines();
            let pickable: Vec<bool> = lines.iter().map(|l| l.pickable().is_some()).collect();
            let starts = section_starts(&lines);
            if let Some(at) = self.card_line(&lines)
                && let Some(to) = across(&pickable, &starts, at, self.list_grid.1, right)
            {
                self.picking.as_mut().expect("picking").card = lines[to].pickable().map(String::from);
                return;
            }
        }
        let panes = self.pick_panes();
        let at = panes.iter().position(|f| *f == focus).unwrap_or(0);
        let next = if right { (at + 1).min(panes.len() - 1) } else { at.saturating_sub(1) };
        self.set_focus(panes[next]);
    }

    /// PgDn and PgUp in the decklist: to the first card of the next section (of this one, or the
    /// one before, going up).
    fn pick_section(&mut self, down: bool) {
        let lines = self.pick_lines();
        let starts = section_starts(&lines);
        let Some(at) = self.card_line(&lines) else { return };
        let head = if down {
            (at + 1..lines.len()).find(|&i| starts[i])
        } else {
            // The heading of the section above, or of this one if the cursor is below its first card.
            let own = (0..at).rev().find(|&i| starts[i]);
            match own {
                Some(h) if h + 1 < at => Some(h),
                Some(h) => (0..h).rev().find(|&i| starts[i]),
                None => None,
            }
        };
        if let Some(h) = head {
            self.picking.as_mut().expect("picking").card = lines[h + 1].pickable().map(String::from);
        }
    }

    /// ↑ and ↓ (and the page keys) in the pane picking is on.
    fn pick_move(&mut self, delta: isize) {
        let Some(focus) = self.picking.as_ref().map(|p| p.focus) else { return };
        match focus {
            Focus::Decks => {
                self.move_by(delta);
            }
            Focus::Picked => {
                let n = self.picked_rows();
                if let Some(p) = self.picking.as_mut() {
                    p.row = (p.row as isize + delta).clamp(0, n.saturating_sub(1) as isize) as usize;
                }
            }
            Focus::Cards => {
                let lines = self.pick_lines();
                let pickable: Vec<bool> = lines.iter().map(|l| l.pickable().is_some()).collect();
                let Some(mut at) = self.card_line(&lines) else { return };
                for _ in 0..delta.unsigned_abs().min(lines.len()) {
                    match step(&pickable, at, delta > 0) {
                        Some(next) => at = next,
                        None => break,
                    }
                }
                self.picking.as_mut().expect("picking").card = lines[at].pickable().map(String::from);
            }
        }
    }

    /// Rows in the column: the cards, then the commander choices.
    fn picked_rows(&self) -> usize {
        self.commander_options().len() + self.picks.cards.len()
    }

    /// Search for these commanders' decks (`None`: any commander's), saying so.
    fn choose_commanders(&mut self, choice: Option<Vec<String>>) {
        let msg = match &choice {
            None => "decks for any commander".to_string(),
            Some(c) => format!("only decks for {}", c.join(" + ")),
        };
        self.status = Some((msg, false));
        self.picks.commander = Some(choice);
    }

    /// Space: pick or drop the card under the cursor, or choose a commander.
    fn toggle_under_cursor(&mut self) {
        let Some(p) = &self.picking else { return };
        match p.focus {
            Focus::Decks => {}
            Focus::Cards => {
                let lines = self.pick_lines();
                let Some(at) = self.card_line(&lines) else { return };
                let Some(name) = lines[at].pickable().map(String::from) else { return };
                self.toggle_card(&name);
            }
            Focus::Picked => {
                let row = p.row;
                let n = self.picks.cards.len();
                if let Some(name) = self.picks.cards.get(row).cloned() {
                    self.toggle_card(&name);
                    // The cursor stays on the next card, or the last one, while there are cards.
                    let p = self.picking.as_mut().expect("picking");
                    p.row = p.row.min(n.saturating_sub(2));
                } else if let Some(choice) = self.commander_options().get(row - n).cloned() {
                    self.choose_commanders(choice.clone());
                    // The cursor stays on what it chose, wherever that's listed now.
                    if let Some(at) = self.commander_options().iter().position(|o| *o == choice) {
                        self.picking.as_mut().expect("picking").row = n + at;
                    }
                }
            }
        }
    }

    fn toggle_card(&mut self, name: &str) {
        let n = match self.picks.cards.iter().position(|c| same_card(c, name)) {
            Some(i) => {
                self.picks.cards.remove(i);
                self.status = Some((format!("dropped {}", front_face(name)), false));
                return;
            }
            None => self.picks.cards.len(),
        };
        let shown = front_face(name);
        if n >= PACKAGE_MAX {
            self.status = Some((format!("at most {PACKAGE_MAX} cards: drop one to pick another"), true));
            return;
        }
        self.picks.cards.push(name.to_string());
        let n = n + 1;
        let more =
            if n == 1 { "pick more, or ⏎ to search" } else { "⏎ when done: how many & whose decks, then search" };
        self.status = Some((format!("picked {shown} ({n} card{}) · {more}", if n == 1 { "" } else { "s" }), false));
    }

    /// The commanders a new search keeps; none for any.
    fn kept_commanders(&self) -> Vec<String> {
        self.chosen_commanders().unwrap_or_default()
    }

    /// ⏎ while picking: ask how many of the cards a deck must play, or with one card (or none,
    /// to search without them) start the search at once.
    fn confirm_picks(&mut self) {
        let n = self.picks.cards.len() as u32;
        if n == 0 && self.settings.package.is_none() {
            self.status = Some(("pick a card first: space picks the card under the cursor".into(), true));
            return;
        }
        if n == 0 && self.kept_commanders().is_empty() && self.settings.kept_filters.is_empty() {
            self.status = Some(("pick a card, or choose a commander: a search needs one or the other".into(), true));
            return;
        }
        if n <= 1 {
            self.request_search(n);
            return;
        }
        // As many as the search asked for, if it was for cards; else all of them.
        let min = self.settings.package.as_ref().map_or(n, |p| p.min.min(n));
        if let Some(p) = self.picking.as_mut() {
            p.asking = Some(min);
        }
    }

    fn request_search(&mut self, min: u32) {
        self.request =
            Some(NewSearch { cards: self.picks.cards.clone(), min: min.max(1), commanders: self.kept_commanders() });
    }

    /// What space switches to while ⏎ asks how many: the commander choice after the one chosen,
    /// as the column lists them, round to any. `None` when there's no other.
    fn other_commanders(&self) -> Option<Option<Vec<String>>> {
        let options = self.commander_options();
        let chosen = self.chosen_commanders();
        let at = options.iter().position(|o| *o == chosen).unwrap_or(0);
        (options.len() > 1).then(|| options[(at + 1) % options.len()].clone())
    }

    /// How many decks on show a commander choice has, across commanders (see [`App::matching`]).
    fn decks_on_show(&self, choice: &Option<Vec<String>>) -> Option<usize> {
        let c = choice.as_ref()?;
        if self.one_commander() {
            return None;
        }
        self.matching().iter().find(|(m, _)| m == c).map(|(_, n)| *n)
    }

    /// A key while ⏎ asks how many of the cards: ↑↓ (or ←→, or a digit) choose, space switches
    /// the commander, ⏎ searches, Esc goes back to picking.
    fn handle_asking(&mut self, code: ratatui::crossterm::event::KeyCode) -> bool {
        use ratatui::crossterm::event::KeyCode;
        let n = self.picks.cards.len() as u32;
        let Some(p) = self.picking.as_mut() else { return true };
        let Some(min) = p.asking else { return true };
        match code {
            // The list runs from all the cards down to one.
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Left => p.asking = Some(min.saturating_sub(1).max(1)),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Right => p.asking = Some((min + 1).min(n)),
            KeyCode::Home => p.asking = Some(n),
            KeyCode::End => p.asking = Some(1),
            KeyCode::Char(d) if d.is_ascii_digit() => {
                let d = d.to_digit(10).unwrap_or(0);
                if (1..=n).contains(&d) {
                    p.asking = Some(d);
                }
            }
            KeyCode::Esc => p.asking = None,
            KeyCode::Char(' ') => {
                if let Some(other) = self.other_commanders() {
                    self.choose_commanders(other);
                }
            }
            KeyCode::Enter => {
                self.request_search(min);
                return false;
            }
            KeyCode::Char('q') => return false,
            _ => {}
        }
        true
    }

    /// The column of picks: the commanders' boxes, then the cards, then (while browsing a package
    /// search) how many of them its decks play.
    pub(super) fn draw_picks(&self, frame: &mut Frame, area: Rect) {
        let picking = self.picking.as_ref();
        let cursor = picking.filter(|p| p.focus == Focus::Picked).map(|p| p.row);
        let inner_w = usize::from(area.width.saturating_sub(2));
        let head = Style::new().bold().fg(ACCENT);
        let mut lines: Vec<Line> = Vec::new();
        let mut row = 0;
        let mut cursor_line = 0;
        let mut item = |lines: &mut Vec<Line<'static>>, spans: Vec<Span<'static>>| {
            let selected = cursor == Some(row);
            if selected {
                cursor_line = lines.len();
            }
            let line = Line::from(spans);
            lines.push(if selected { line.reversed() } else { line });
            row += 1;
        };
        let n = self.picks.cards.len();
        lines.push(Line::styled(if n == 0 { "Cards".to_string() } else { format!("Cards ({n})") }, head));
        for name in &self.picks.cards {
            let name = cut_to(front_face(name), inner_w.saturating_sub(2));
            item(&mut lines, vec![Span::styled("✓ ", Style::new().fg(GOOD)), Span::raw(name)]);
        }
        if n == 0 {
            let hint = if picking.is_some() { "space picks a card" } else { "none" };
            lines.push(Line::styled(hint, Style::new().fg(DIM).italic()));
        }
        // How many a deck must play: as the count list has it while it's open, the search's while
        // the picks are its cards, else what ⏎ will offer first, and that it asks.
        let unchanged = self.settings.package.as_ref().is_some_and(|p| p.cards == self.picks.cards)
            && self.chosen_commanders() == self.default_commanders();
        if n > 0 || self.settings.package.is_some() {
            lines.push(Line::default());
            lines.push(Line::styled("Decks play", head));
            let min = picking
                .and_then(|p| p.asking)
                .unwrap_or_else(|| self.settings.package.as_ref().map_or(n as u32, |p| p.min.min(n as u32)));
            if n > 0 {
                lines.push(Line::raw(count_label(min, n as u32)));
            }
            let note = match (unchanged, picking.is_some()) {
                (true, _) => None,
                (false, true) if n >= 2 => Some("⏎: how many, whose decks"),
                (false, true) => Some("⏎ to search"),
                (false, false) => Some("changed: c, then ⏎ to search"),
            };
            if let Some(note) = note {
                lines.push(Line::styled(note, Style::new().fg(DIM).italic()));
            }
        }
        lines.push(Line::default());
        let chosen = self.chosen_commanders();
        let across = !self.one_commander();
        // Across commanders, each with how many of the decks on show play the picks, in a column
        // of its own headed "decks", and the selected deck's marked.
        let matching = across.then(|| self.matching());
        let options = self.commander_options();
        let counted = across && options.len() > 1;
        let count_of = |option: &Option<Vec<String>>| {
            matching
                .as_ref()
                .and_then(|m| option.as_ref().and_then(|o| m.iter().find(|(c, _)| c == o)))
                .map(|(_, n)| *n)
        };
        // As wide as the counts: "decks" above them may reach into the names' room.
        let count_w = options.iter().filter_map(count_of).map(|n| n.to_string().len()).max().unwrap_or(1);
        if counted {
            let pad = inner_w.saturating_sub(width_of("Commander") + width_of("decks"));
            lines.push(Line::from(vec![
                Span::styled("Commander", head),
                Span::styled(format!("{}decks", " ".repeat(pad)), Style::new().fg(DIM)),
            ]));
            lines.push(Line::styled("◂ = the selected deck's", Style::new().fg(DIM).italic()));
        } else {
            lines.push(Line::styled("Commander", head));
        }
        let deck_commanders = self.selected().map(|(_, r)| &self.pool.decks[r.index].deck.commanders);
        for option in &options {
            let on = *option == chosen;
            let (mark, style) = if on { ("(•) ", Style::new().bold()) } else { ("( ) ", Style::new()) };
            // Under "Commander", a name alone says "only": the room goes to the name.
            let label = match option {
                Some(c) => c.iter().map(|n| front_face(n)).collect::<Vec<_>>().join(" + "),
                None => commander_label(option),
            };
            if !counted {
                let room = inner_w.saturating_sub(4);
                let label = if width_of(&label) > room {
                    format!("{}…", cut_to(&label, room.saturating_sub(1)))
                } else {
                    label
                };
                item(&mut lines, vec![Span::styled(format!("{mark}{label}"), style)]);
                continue;
            }
            let this_deck = option.is_some() && option.as_ref() == deck_commanders;
            let count = count_of(option).map_or(String::new(), |n| n.to_string());
            let name_w = inner_w.saturating_sub(4 + 2 + count_w);
            let label = if width_of(&label) > name_w {
                format!("{}…", cut_to(&label, name_w.saturating_sub(1)))
            } else {
                label
            };
            let pad = " ".repeat(name_w.saturating_sub(width_of(&label)));
            item(
                &mut lines,
                vec![
                    Span::styled(format!("{mark}{label}{pad}"), style),
                    // Styled only with the mark in it: the cursor's row is drawn reversed, and a
                    // colour on blanks would show as a block of it.
                    if this_deck { Span::styled(" ◂", Style::new().fg(ACCENT)) } else { Span::raw("  ") },
                    Span::styled(format!("{count:>count_w$}"), style),
                ],
            );
        }
        if across && matching.as_ref().is_some_and(|m| m.is_empty()) && n > 0 {
            lines.push(Line::styled("no deck on show plays them", Style::new().fg(DIM).italic()));
        }
        let hint = match picking {
            Some(p) if p.focus != Focus::Picked && n >= 2 => " tab: edit · ⏎ how many, search ",
            Some(p) if p.focus != Focus::Picked && n == 1 => " tab: edit · ⏎ search ",
            Some(_) if n >= 2 => " ⏎ how many, search ",
            Some(_) => " ⏎ search ",
            None => " c: cards, commander ",
        };
        let style =
            if picking.is_some_and(|p| p.focus == Focus::Picked) { Style::new().fg(ACCENT) } else { Style::new() };
        let block = Block::bordered()
            .border_style(style)
            .title(" Package ".bold())
            .title_bottom(Line::from(hint).right_aligned());
        let height = usize::from(area.height.saturating_sub(2));
        let scroll = cursor_line.saturating_sub(height.saturating_sub(1));
        let lines: Vec<Line> = lines.into_iter().map(|l| fit_line(l, inner_w)).collect();
        frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)).block(block), area);
    }

    /// The key hints while picking, for a footer `width` wide: what space does where the cursor
    /// is, then the rest as they fit.
    pub(super) fn pick_footer(&self, width: usize) -> Line<'static> {
        let Some(p) = &self.picking else { return Line::default() };
        let keys: Vec<(&str, &str)> = if p.asking.is_some() {
            let mut keys = vec![("↑↓", "how many")];
            if self.other_commanders().is_some() {
                keys.push(("space", "commander"));
            }
            keys.extend([("⏎", "search"), ("esc", "back to picking"), ("q", "quit")]);
            keys
        } else {
            let space = match p.focus {
                Focus::Cards => "pick/drop card",
                Focus::Decks => "",
                Focus::Picked if p.row < self.picks.cards.len() => "drop card",
                Focus::Picked => "choose",
            };
            let mut keys = if p.focus == Focus::Cards {
                vec![("←→", "columns"), ("↑↓", "cards"), ("PgUp/PgDn", "sections")]
            } else {
                vec![("←→↑↓", "move")]
            };
            if !space.is_empty() {
                keys.push(("space", space));
            }
            let enter = if self.picks.cards.len() >= 2 { "how many & whose decks, search" } else { "search" };
            let tab = match p.focus {
                Focus::Cards => "to the picks",
                Focus::Picked if self.list_hidden => "to the cards",
                Focus::Picked => "to the decks",
                Focus::Decks => "to the cards",
            };
            keys.extend([("⏎", enter), ("tab", tab), ("esc", "stop picking"), ("q", "quit")]);
            keys
        };
        let mut spans = vec![Span::raw(" ")];
        let w = |k: &str, what: &str| width_of(k) + width_of(what) + 3;
        // Quit always stays, as in the browser's own hints: its room is kept first.
        let (quit, what) = *keys.last().expect("quit");
        let mut used = 1 + w(quit, what);
        let last = keys.len() - 1;
        for (i, (k, what)) in keys.into_iter().enumerate() {
            if i != last {
                if used + w(k, what) > width {
                    continue;
                }
                used += w(k, what);
            }
            spans.push(Span::styled(k.to_string(), Style::new().bold().fg(ACCENT)));
            spans.push(Span::styled(format!(" {what}  "), Style::new().fg(DIM)));
        }
        Line::from(spans)
    }

    /// The list ⏎ opens: how many of the cards a deck must play, and what else the search keeps.
    pub(super) fn draw_asking(&self, frame: &mut Frame, body: Rect) {
        let Some(min) = self.picking.as_ref().and_then(|p| p.asking) else { return };
        let n = self.picks.cards.len() as u32;
        let commanders = self.kept_commanders();
        let mut lines: Vec<Line> = Vec::new();
        for m in (1..=n).rev() {
            let label = count_label(m, n);
            lines.push(if m == min {
                Line::from(vec![Span::styled("▸ ", Style::new().fg(ACCENT)), Span::raw(label)]).reversed().bold()
            } else {
                Line::raw(format!("  {label}"))
            });
        }
        lines.push(Line::default());
        let who = if commanders.is_empty() { "any commander".to_string() } else { commanders.join(" + ") };
        // How many of the decks on show that is, across commanders.
        let decks_label = |choice: &Option<Vec<String>>| match self.decks_on_show(choice) {
            Some(n) => format!(" ({n} deck{} in the list)", if n == 1 { "" } else { "s" }),
            None => String::new(),
        };
        let who = format!("{who}{}", decks_label(&self.chosen_commanders()));
        let line = vec![Span::styled("for ", Style::new().fg(DIM)), Span::styled(who, Style::new().bold())];
        lines.push(Line::from(line));
        if let Some(other) = self.other_commanders() {
            let next = format!("space: next, {}{}", commander_label(&other), decks_label(&other));
            lines.push(Line::styled(next, Style::new().fg(DIM)));
        }
        if !self.settings.kept_filters.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("with ", Style::new().fg(DIM)),
                Span::raw(self.settings.kept_filters.join(", ")),
            ]));
        }
        lines.push(Line::default());
        lines.push(Line::from(vec![
            Span::styled("↑↓", Style::new().bold().fg(ACCENT)),
            Span::styled(" how many  ", Style::new().fg(DIM)),
            Span::styled("⏎", Style::new().bold().fg(ACCENT)),
            Span::styled(" search  ", Style::new().fg(DIM)),
            Span::styled("esc", Style::new().bold().fg(ACCENT)),
            Span::styled(" back", Style::new().fg(DIM)),
        ]));
        let want_w = lines.iter().map(Line::width).max().unwrap_or(0).max(34) + 4;
        let w = (want_w as u16).min(body.width);
        let h = (lines.len() as u16 + 2).min(body.height);
        let [_, mid, _] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(h), Constraint::Fill(1)]).areas(body);
        let [_, area, _] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(w), Constraint::Fill(1)]).areas(mid);
        let inner_w = usize::from(w.saturating_sub(2));
        let lines: Vec<Line> = lines.into_iter().map(|l| fit_line(l, inner_w)).collect();
        frame.render_widget(Clear, area);
        let block = Block::bordered().border_style(Style::new().fg(ACCENT)).title(" Find decks that play ".bold());
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }
}

/// A commander choice as the column and the count list say it.
fn commander_label(choice: &Option<Vec<String>>) -> String {
    match choice {
        None => "any commander".into(),
        Some(c) => format!("only {}", c.iter().map(|n| front_face(n)).collect::<Vec<_>>().join(" + ")),
    }
}

/// Do these names mean the same card? A decklist may name a double-faced card by its front face,
/// the card database by both.
pub(super) fn same_card(a: &str, b: &str) -> bool {
    front_face(a).eq_ignore_ascii_case(front_face(b))
}

fn width_of(s: &str) -> usize {
    width(s)
}

/// `line` cut to `room` columns, so a long name doesn't wrap or spill.
fn fit_line(line: Line<'static>, room: usize) -> Line<'static> {
    if line.width() <= room {
        return line;
    }
    let style = line.style;
    let mut left = room;
    let mut spans = Vec::new();
    for s in line.spans {
        if left == 0 {
            break;
        }
        let w = width(&s.content);
        if w <= left {
            left -= w;
            spans.push(s);
        } else {
            spans.push(Span::styled(cut_to(&s.content, left), s.style));
            left = 0;
        }
    }
    Line::from(spans).style(style)
}

#[cfg(test)]
mod tests {
    use super::{across, step};

    /// [`across`] over columns without section headings: every column carries on from the last.
    fn across_plain(p: &[bool], at: usize, per: usize, right: bool) -> Option<usize> {
        across(p, &vec![false; p.len()], at, per, right)
    }

    #[test]
    fn the_cursor_steps_over_lines_that_arent_cards() {
        let p = [false, true, true, false, false, true];
        assert_eq!(step(&p, 2, true), Some(5), "past the blank and the heading to the next card");
        assert_eq!(step(&p, 5, true), None, "nothing after the last card");
        assert_eq!(step(&p, 5, false), Some(2));
        assert_eq!(step(&p, 1, false), None, "the heading above the first card isn't a card");
    }

    #[test]
    fn left_and_right_go_to_the_top_of_the_section_beside() {
        // Two columns of six lines: a section of three cards, then one of one; beside them a
        // section of two and one of three.
        //   0 Group A      6 Group C
        //   1 a1           7 c1
        //   2 a2           8 c2
        //   3 a3           9 Group D
        //   4 Group B     10 d1
        //   5 b1          11 d2
        let p = [false, true, true, true, false, true, false, true, true, false, true, true];
        let s = [true, false, false, false, true, false, true, false, false, true, false, false];
        assert_eq!(across(&p, &s, 2, 6, true), Some(7), "a2's row is in section C: its first card");
        assert_eq!(across(&p, &s, 3, 6, true), Some(10), "a3's row is section D's heading: D's first card");
        assert_eq!(across(&p, &s, 5, 6, true), Some(10), "b1's row is in section D: its first card");
        assert_eq!(across(&p, &s, 11, 6, false), Some(5), "d2's row is in section B");
        assert_eq!(across(&p, &s, 1, 6, false), None, "nothing left of the first column");
        assert_eq!(across(&p, &s, 7, 6, true), None, "nothing right of the last column");
        // A column that carries on a section from the one before starts at its first card.
        let p = [false, true, true, true, true, true];
        assert_eq!(across_plain(&p, 2, 3, true), Some(3));
        assert_eq!(across_plain(&p, 5, 3, false), Some(1));
    }
}
