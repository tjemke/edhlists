//! The browser as a user drives it: keys in, what the list shows out.
//!
//! Scenarios talk to the browser only through [`Browser`] (`press`, `arrive`, `ids`, `starred`,
//! `selected`, `status`, `header`, `count_columns`, `marks`, `text`, and for picking cards
//! `press_to_search`, `picked`, `commanders`, `picking`) and never compare whole screens. When the browser's internals
//! change, fix the driver, not the scenarios; when its look changes, nothing here should break.
//! What any screen must get right, at any size, is checked by
//! `the_screen_holds_together_at_every_size`. See "When a test fails" in AGENTS.md.

use std::collections::HashMap;
use std::sync::mpsc::Sender;

use edh_data::cards::{Card, CardDb};
use edh_data::combos::ComboDb;
use edh_data::deck::{Bracket, Deck, DeckMeta};
use edh_data::forge::ForgeDb;
use edh_store::DeckStore;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;

use super::{App, NewSearch, Package, Settings};
use crate::analysis::Score;
use crate::config::PaneLayout;
use crate::export::ExportFormat;
use crate::filters::{self, CompiledFilter, Filter};
use crate::rank::{RankMode, Target, Weights};
use crate::scout::{CommanderSources, Entry, Feed, FeedEvent, FetchEvent, Origin, Pool, PoolStats};

/// What the browsers in a test share: the card and combo databases, and a deck database that
/// outlives any one browser (favorites are kept there).
struct World {
    cards: CardDb,
    combos: ComboDb,
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let card = |name: &str, type_line: &str| Card {
            name: name.into(),
            type_line: type_line.into(),
            oracle: vec![String::new()],
            ..Default::default()
        };
        // Ramp by Scryfall Tagger that the goldfish doesn't play: mana engines, by their scripts.
        let engine = |name: &str| Card {
            mana_cost: vec![Some("{1}{B}".parse().unwrap())],
            roles: edh_data::tags::Role::Ramp.into(),
            tagged: true,
            ..card(name, "Creature — Spirit")
        };
        // Original duals: what EDHPowerLevel scores highest among lands (reserved, $600).
        let dual =
            |name: &str| Card { usd: 600.0, rank: Some(350), reserved: true, ..card(name, "Land — Forest Island") };
        Self {
            cards: CardDb::new(vec![
                dual("Tropical Island"),
                dual("Bayou"),
                dual("Savannah"),
                dual("Taiga"),
                card("Forest", "Basic Land — Forest"),
                card("Alpha One", "Legendary Creature — Human"),
                card("Beta Two", "Legendary Creature — Elf"),
                card("Grizzly Bears", "Creature — Bear"),
                card("Bonesplitter", "Artifact — Equipment"),
                card("Lizard Blades", "Artifact Creature — Equipment Lizard"),
                card("Sol Ring", "Artifact"),
                card("Jace Beleren", "Legendary Planeswalker — Jace"),
                engine("Swamp Doubler"),
                engine("Swamp Tripler"),
                // A fast-mana Game Changer: fine in bracket 3 before December 2026, not since.
                Card {
                    game_changer: true,
                    game_changer_category: Some(edh_brackets::GameChangerCategory::FastMana),
                    ..card("Mana Vault", "Artifact")
                },
            ]),
            combos: ComboDb::empty(),
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// The world with one combo that needs a generic piece: Grizzly Bears and any instant or
    /// sorcery that untaps a creature, as Commander Spellbook writes a template; and two cards
    /// that fit it.
    fn with_template_combo() -> Self {
        use crate::templates::fixtures::{UNTAPPER, combo_db, combo_needing};
        let mut world = Self::new();
        let untapper = |name: &str| Card {
            name: name.into(),
            type_line: "Instant".into(),
            oracle: vec!["Untap target creature.".into()],
            ..Default::default()
        };
        let mut cards = world.cards.cards.clone();
        cards.extend([untapper("Untap One"), untapper("Untap Two")]);
        world.cards = CardDb::new(cards);
        world.combos = combo_db(vec![combo_needing("1--28", "Grizzly Bears", UNTAPPER)], []);
        world
    }

    /// Forge's scripts for every card: the engines' make mana when Swamps do, the rest's say only
    /// what the card is.
    fn scripts(&self) -> ForgeDb {
        let files = self.cards.cards.iter().map(|c| {
            let mut script = format!("Name:{}\nTypes:{}\n", c.name, c.type_line.replace(" — ", " "));
            if c.name.starts_with("Swamp ") {
                script += "T:Mode$ TapsForMana | ValidCard$ Swamp | Execute$ TrigMana | Static$ True\nSVar:TrigMana:DB$ Mana | Produced$ B\n";
            }
            (format!("x/{}.txt", c.name), script)
        });
        ForgeDb::new("test".into(), files.collect::<Vec<_>>())
    }

    fn store(&self) -> DeckStore {
        DeckStore::open(&self.dir.path().join("decks.sqlite"), self.dir.path().join("pages")).unwrap()
    }
}

/// A deck called `id` for `commander`, scoring `power`: in the default target (B2–3) up to 7.7,
/// outside it above that.
fn scored(id: &str, power: f64, commander: &str) -> (Deck, Score) {
    scored_with(id, power, commander, &["Grizzly Bears"])
}

/// [`scored`], running these cards (one of each).
fn scored_with(id: &str, power: f64, commander: &str, cards: &[&str]) -> (Deck, Score) {
    let deck = Deck {
        id: id.into(),
        commanders: vec![commander.into()],
        cards: cards.iter().map(|c| (c.to_string(), 1)).collect(),
        meta: DeckMeta { edhrec_url: Some(format!("https://edhrec.com/deckpreview/{id}")), ..Default::default() },
    };
    let bracket = if power > 7.7 { 5 } else { 3 };
    (
        deck,
        Score {
            power,
            // Worked out from the deck's lands once the pool is there: see `with_lands`.
            power_star: None,
            bracket: edh_data::deck::Bracket(bracket),
            floor: edh_data::deck::Bracket(1),
            structure: 0.8,
            synergy: None,
            salt: Some(30.0),
            saved_under: None,
        },
    )
}

/// `score` with its `Power*`, as the pool would work it out from the deck's lands and its
/// commander's average land: its power less what its own lands add over that average.
fn with_lands(mut score: Score, deck: &Deck, pool: &Pool) -> Score {
    let real = crate::analysis::power_level(deck, pool.cards());
    score.power_star = pool.lands_for(deck).map(|b| score.power - (real.level - real.with_lands_at(b.per_land)));
    score
}

/// The browser, driven by keys and read back as the list it shows.
struct Browser<'a> {
    app: App<'a>,
    /// Where decks "arriving in the background" come from; `None` for a local list.
    arrivals: Option<Sender<FeedEvent>>,
    /// The `-T` counts, for decks that arrive.
    counts: Vec<CompiledFilter>,
}

/// `-T` arguments, as `scout` takes them in: every one counted in the decklist, and the columns
/// for those counts.
fn counting(world: &World, args: &[&str]) -> Vec<CompiledFilter> {
    let parsed: Vec<Filter> = args.iter().map(|a| a.parse().unwrap()).collect();
    let (_, cards) = filters::split(parsed);
    cards.into_iter().map(|f| f.compile(&world.cards, &edh_data::tags::NO_TAGS).unwrap()).collect()
}

impl<'a> Browser<'a> {
    /// One commander's decks, `(id, power)`, with a deck database (so favorites work) and more
    /// decks still arriving.
    fn open(world: &'a World, decks: &[(&str, f64)]) -> Self {
        let decks = decks.iter().map(|(id, power)| scored(id, *power, "Alpha One")).collect();
        Self::build(world, decks, true, false, &[])
    }

    /// One commander's decks, `(id, cards)`, scouted with these `-T` arguments (`equipment=1+`).
    /// The decks are taken as already picked: EDHREC's counts aren't checked against them.
    fn open_counting(world: &'a World, args: &[&str], decks: &[(&str, &[&str])]) -> Self {
        let decks = decks.iter().map(|(id, cards)| scored_with(id, 6.0, "Alpha One", cards)).collect();
        Self::build(world, decks, true, false, args)
    }

    /// A search across commanders: `(id, power, commander)`.
    fn open_search(world: &'a World, decks: &[(&str, f64, &str)]) -> Self {
        let decks = decks.iter().map(|(id, power, commander)| scored(id, *power, commander)).collect();
        Self::build(world, decks, true, true, &[])
    }

    /// A search across commanders: `(id, power, commander, cards)`.
    fn open_search_with(world: &'a World, decks: &[(&str, f64, &str, &[&str])]) -> Self {
        let decks =
            decks.iter().map(|(id, power, commander, cards)| scored_with(id, *power, commander, cards)).collect();
        Self::build(world, decks, true, true, &[])
    }

    /// A local list, as `check` shows it: no deck database, nothing arriving.
    fn open_local(world: &'a World, decks: &[(&str, f64)]) -> Self {
        let decks = decks.iter().map(|(id, power)| scored(id, *power, "Alpha One")).collect();
        Self::build(world, decks, false, false, &[])
    }

    /// An EDHREC deck, as `check` shows it given a link: in the deck database, nothing arriving.
    fn open_checked(world: &'a World, id: &str, power: f64) -> Self {
        Self::build_with(world, vec![scored(id, power, "Alpha One")], true, false, false, &[])
    }

    fn build(world: &'a World, decks: Vec<(Deck, Score)>, stored: bool, across: bool, args: &[&str]) -> Self {
        Self::build_with(world, decks, stored, stored, across, args)
    }

    fn build_with(
        world: &'a World,
        decks: Vec<(Deck, Score)>,
        stored: bool,
        arriving: bool,
        across: bool,
        args: &[&str],
    ) -> Self {
        let counts = counting(world, args);
        let count_columns = filters::count_columns(&counts);
        let (types, _) = filters::split(args.iter().map(|a| a.parse().unwrap()).collect());
        let heading = filters::heading("Alpha One", " · ", &types, &counts);
        let mut pool =
            Pool::new(&world.cards, &world.combos, &edh_data::tags::NO_TAGS, HashMap::new(), PoolStats::default())
                .with_filters(counts.clone());
        if stored {
            let store = world.store();
            let favorites = store.db().favorites().unwrap();
            pool = pool.with_store(store).with_favorites(favorites);
        }
        // Every commander is registered, as a search does. Alpha One's average deck, as EDHREC has
        // it, runs basics only, so a land is worth a basic's 2; the others have none.
        let average = vec![("Forest".to_string(), 36)];
        pool.add_commander("alpha-one", CommanderSources { average_deck: Some(average), ..Default::default() });
        for deck in &decks {
            let slug = edh_data::text::commander_slug(&deck.0.commanders);
            if slug != "alpha-one" {
                pool.add_commander(&slug, CommanderSources::default());
            }
        }
        for (deck, score) in decks {
            let score = with_lands(score, &deck, &pool);
            let matches = counts.iter().map(|f| f.count(&deck, &world.cards)).collect();
            pool.decks.push(Entry { deck, score, matches });
        }
        let settings = Settings {
            heading,
            target: Target::new(edh_data::deck::BracketRange::new(2, 3), None),
            mode: RankMode::Fit,
            weights: Weights::default(),
            export_dir: world.dir.path().join("export"),
            format: ExportFormat::Plain,
            report_top: 5,
            show_price: false,
            show_commander: across,
            mix: across,
            count_columns,
            layout: PaneLayout::Auto,
            source: (!arriving).then(|| if stored { "EDHREC deck" } else { "local decklist" }.to_string()),
            notice: filters::count_only_notice(counts.iter().map(|f| &f.filter)),
            // Enough to play every deck, few enough to be quick.
            goldfish: crate::mana::Goldfish::with_scripts(200, world.scripts()),
            commanders: if across { Vec::new() } else { vec!["Alpha One".into()] },
            package: None,
            kept_filters: args.iter().map(|a| a.to_string()).collect(),
        };
        let (arrivals, feed) = if arriving {
            let (tx, feed) = Feed::for_test();
            (Some(tx), Some(feed))
        } else {
            (None, None)
        };
        Self { app: App::new(settings, pool, feed, None), arrivals, counts }
    }

    /// The browser opens saying what went wrong before it (a search that couldn't start, say), as
    /// the settings' notice does.
    fn told(mut self, notice: &str) -> Self {
        self.app.status = Some((notice.to_string(), true));
        self.app.notice_on_show = true;
        self
    }

    /// The browser shows the decks of a search for some of these cards (`-T '!"A" or !"B"=2+'`).
    fn searched_for(mut self, cards: &[&str], min: u32) -> Self {
        let cards: Vec<String> = cards.iter().map(|c| c.to_string()).collect();
        self.app.settings.package = Some(Package { cards: cards.clone(), min });
        self.app.picks.cards = cards;
        self
    }

    /// Press keys, separated by spaces: a character (`*`, `F`, `j`), or `down`, `up`, `left`,
    /// `right`, `enter`, `esc`, `home`, `end`, `tab`, `space`.
    fn press(&mut self, keys: &str) -> &mut Self {
        for key in keys.split_whitespace() {
            assert!(self.app.handle(KeyEvent::new(key_code(key), KeyModifiers::NONE)), "`{key}` closed the browser");
        }
        self
    }

    /// Press keys, the last of which should close the browser to start a new search: that search.
    fn press_to_search(&mut self, keys: &str) -> NewSearch {
        let keys: Vec<&str> = keys.split_whitespace().collect();
        let (last, before) = keys.split_last().expect("some keys");
        self.press(&before.join(" "));
        let open = self.app.handle(KeyEvent::new(key_code(last), KeyModifiers::NONE));
        assert!(!open, "`{last}` should close the browser to start a search (status: {})", self.status());
        self.app.take_request().expect("the browser closed for a search, not to quit")
    }

    /// The cards in the column of picks, top to bottom, as named there.
    fn picked(&mut self) -> Vec<String> {
        let text = self.text(240, 40);
        let x = text[1].find("Package").expect("the column of picks") - "┌ ".len();
        let column = |l: &String| l.chars().skip(x.min(l.len())).take(30).collect::<String>();
        let rows: Vec<String> = text.iter().map(column).collect();
        rows.iter()
            .filter_map(|r| r.split_once("✓ ").map(|(_, n)| n.trim_end_matches(['│', ' ']).to_string()))
            .collect()
    }

    /// The commander choices in the column of picks, top to bottom: what each says and whether
    /// it's the one chosen.
    fn commanders(&mut self) -> Vec<(String, bool)> {
        let text = self.text(240, 40);
        let cell = |l: &str| l.split('│').next().unwrap().trim().to_string();
        let mut out = Vec::new();
        for (y, l) in text.iter().enumerate() {
            for (mark, chosen) in [("(•) ", true), ("( ) ", false)] {
                if let Some((_, rest)) = l.split_once(mark) {
                    let mut label = cell(rest);
                    // A choice that names its commander on the line below.
                    if label.ends_with(':') {
                        let below = text[y + 1].split_once("    ").map_or(String::new(), |(_, n)| cell(n));
                        label = format!("{label} {below}");
                    }
                    // Counts sit in a column of their own, the selected deck's mark before them:
                    // read as "Name count ◂".
                    let marked = label.contains('◂');
                    let mut label = label.replace('◂', " ").split_whitespace().collect::<Vec<_>>().join(" ");
                    if marked {
                        label.push_str(" ◂");
                    }
                    out.push((label, chosen));
                }
            }
        }
        out
    }

    /// Is picking under way (the keys act on the picks)?
    fn picking(&self) -> bool {
        self.app.picking.is_some()
    }

    /// A deck arrives in the background, already scored, and the browser takes it in.
    fn arrive(&mut self, id: &str, power: f64) -> &mut Self {
        let (deck, score) = scored(id, power, "Alpha One");
        let score = with_lands(score, &deck, &self.app.pool);
        let matches = self.counts.iter().map(|f| f.count(&deck, self.app.pool.cards())).collect();
        let event = FeedEvent::Scored { deck: Box::new(deck), scored: Some((score, matches)), from: Origin::Fetched };
        self.arrivals.as_ref().expect("a local list has nothing arriving").send(event).unwrap();
        self.app.pump();
        self
    }

    /// The search in the background says something (`Step`, `Searching`, …), and the browser takes
    /// it in.
    fn hear(&mut self, event: FetchEvent) -> &mut Self {
        let arrivals = self.arrivals.as_ref().expect("a local list hears nothing from a search");
        arrivals.send(FeedEvent::Fetch(event)).unwrap();
        self.app.pump();
        self
    }

    /// The decks the list shows, in order.
    fn ids(&self) -> Vec<String> {
        self.app.visible.iter().map(|(_, r)| self.app.pool.decks[r.index].deck.id.clone()).collect()
    }

    /// The decks the list shows with a ★, in order.
    fn starred(&self) -> Vec<String> {
        let shown = self.app.visible.iter().filter(|(_, r)| self.app.pool.is_favorite(r.index));
        shown.map(|(_, r)| self.app.pool.decks[r.index].deck.id.clone()).collect()
    }

    /// The deck the cursor is on.
    fn selected(&self) -> Option<String> {
        self.app.selected().map(|(_, r)| self.app.pool.decks[r.index].deck.id.clone())
    }

    /// The selected deck's position in the ranking, as its `#` column shows it.
    fn selected_position(&self) -> Option<usize> {
        self.app.selected().map(|(pos, _)| pos + 1)
    }

    /// The headers of the columns the `-T` arguments added to the list, left to right.
    fn count_columns(&mut self) -> Vec<String> {
        let text = self.text(240, 30);
        let header = text.iter().find(|l| l.contains("Power") && l.contains("Struct")).expect("the list's header");
        let list: Vec<String> = header.split('│').nth(1).unwrap().split_whitespace().map(String::from).collect();
        let after = |name: &str| list.iter().position(|c| c == name).unwrap_or_else(|| panic!("no {name} column"));
        list[after("Syn") + 1..after("Themes")].to_vec()
    }

    /// The list's `Power*` column (power with every land a basic), top to bottom, as shown.
    fn power_star(&mut self) -> Vec<String> {
        let text = self.text(240, 30);
        let at = text.iter().position(|l| l.contains("Power*") && l.contains("Struct")).expect("the list's header");
        // Every cell holds one character, and the column's values sit under its header.
        let header: Vec<char> = text[at].chars().collect();
        let x = (0..header.len()).find(|&x| header[x..].starts_with(&['P', 'o', 'w', 'e', 'r', '*'])).unwrap();
        text[at + 1..]
            .iter()
            .take(self.ids().len())
            .map(|l| l.chars().skip(x).take(6).collect::<String>().trim().to_string())
            .collect()
    }

    /// The colours of the marks in front of `card` in the decklist (open it first), left to right.
    fn marks(&mut self, card: &str) -> Vec<Color> {
        let buf = self.screen(240, 30);
        let text = lines(&buf);
        // Below the header, which can name a card in a filter.
        let (y, line) =
            text.iter().enumerate().skip(1).find(|(_, l)| l.contains(card)).expect("the card in the decklist");
        // Every cell here holds one character, so a character's index is its column.
        let start = line[..line.find(card).unwrap()].chars().count();
        let quantity = line.chars().take(start - 1).collect::<Vec<_>>();
        let gutter = quantity.iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |x| x + 1);
        let mut marks = Vec::new();
        for x in (0..gutter).rev() {
            match buf[(x as u16, y as u16)].symbol() {
                "▸" => marks.push(buf[(x as u16, y as u16)].fg),
                " " => {}
                _ => break,
            }
        }
        marks.reverse();
        marks
    }

    /// The goldfish plays without Forge's scripts, for this reason.
    fn without_scripts(mut self, why: &str) -> Self {
        self.app.mana = crate::mana::Background::start(crate::mana::Goldfish::without_scripts(200, why));
        self
    }

    /// What the details say about the selected deck's mana, once the goldfish has played it: the
    /// lines from "Mana" on, as one string.
    fn mana(&mut self) -> String {
        self.app.refresh_details();
        if let Some(m) = self.app.mana.as_mut() {
            m.wait();
        }
        self.app.pump();
        let text = self.text(240, 60);
        let at = text.iter().position(|l| l.contains("Mana ")).expect("a Mana line in the details");
        let mut out = vec![text[at].clone()];
        let more = |l: &&String| l.contains("stuck on colours") || l.contains("≈");
        out.extend(text[at + 1..].iter().take_while(more).cloned());
        out.iter()
            .map(|l| {
                l.split('│')
                    .filter(|s| s.contains("Mana") || s.contains("stuck") || s.contains("≈"))
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The header (the screen's top line) at `width`.
    fn header(&mut self, width: u16) -> String {
        self.text(width, 20)[0].trim_end().to_string()
    }

    /// The message in the status line, if there is one.
    fn status(&self) -> String {
        self.app.status.as_ref().map(|(msg, _)| msg.clone()).unwrap_or_default()
    }

    /// The screen at `width`×`height`.
    fn screen(&mut self, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| self.app.draw(f)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// The screen's text at `width`×`height`, a string per line.
    fn text(&mut self, width: u16, height: u16) -> Vec<String> {
        lines(&self.screen(width, height))
    }
}

fn key_code(key: &str) -> KeyCode {
    match key {
        "down" => KeyCode::Down,
        "up" => KeyCode::Up,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "enter" => KeyCode::Enter,
        "esc" => KeyCode::Esc,
        "home" => KeyCode::Home,
        "pagedown" => KeyCode::PageDown,
        "pageup" => KeyCode::PageUp,
        "end" => KeyCode::End,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        c if c.chars().count() == 1 => KeyCode::Char(c.chars().next().unwrap()),
        other => panic!("no such key in the driver: {other}"),
    }
}

fn lines(buf: &Buffer) -> Vec<String> {
    let area = buf.area;
    (0..area.height).map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

fn shows(text: &[String], what: &str) -> bool {
    text.iter().any(|l| l.contains(what))
}

#[test]
fn a_deck_marked_as_favorite_leads_the_list_with_the_cursor_on_it() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("b", 6.0), ("c", 5.8), ("d", 5.6), ("x", 9.5)]);
    assert_eq!(b.ids(), ["a", "b", "c", "d", "x"]);
    b.press("j j j *");
    assert_eq!(b.ids(), ["d", "a", "b", "c", "x"], "the marked deck should lead, the rest keep their order");
    assert_eq!(b.selected().as_deref(), Some("d"), "the cursor should move up with the marked deck");
    assert_eq!(b.starred(), ["d"]);
    assert!(b.status().contains("favorites"), "status: {}", b.status());
    // A favorite outside the target still comes before the other decks, after the favorites in it.
    b.press("end *");
    assert_eq!(b.ids(), ["d", "x", "a", "b", "c"]);
    // Unmarked, a deck goes back to its place, and the cursor goes with it.
    b.press("home *");
    assert_eq!(b.ids(), ["x", "a", "b", "c", "d"]);
    assert_eq!(b.selected().as_deref(), Some("d"));
    assert!(b.status().contains("removed"), "status: {}", b.status());
}

#[test]
fn a_combo_with_a_generic_piece_is_shown_only_with_a_card_that_fits_and_says_how_many() {
    let w = World::with_template_combo();
    let decks = [
        scored_with("untappers", 6.2, "Alpha One", &["Grizzly Bears", "Untap One", "Untap Two"]),
        scored_with("bears", 6.0, "Alpha One", &["Grizzly Bears"]),
    ];
    let mut b = Browser::build(&w, decks.into(), true, false, &[]);
    let text = b.text(240, 60).join("\n");
    assert!(
        text.contains("Grizzly Bears + an instant/sorcery that untaps a creature (2 in deck)"),
        "the combo should name its generic piece and count the deck's cards that fit it:\n{text}"
    );
    b.press("j");
    let text = b.text(240, 60).join("\n");
    assert!(
        !text.contains("untaps a creature") && !text.contains("Combos"),
        "a deck with nothing to untap with shouldn't be credited with the combo:\n{text}"
    );
}

#[test]
fn the_details_say_how_the_selected_decks_mana_develops() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("b", 6.0)]);
    let a = b.mana();
    assert!(a.contains("commander by T4") && a.contains("mana on T4"), "deck a's details: {a}");
    b.press("j");
    let next = b.mana();
    assert!(next.contains("mana on T4"), "the next deck gets its own: {next}");
}

#[test]
fn the_status_line_says_once_why_the_goldfish_has_no_forge_scripts() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("b", 6.0)]).without_scripts("no Forge card scripts yet");
    b.mana();
    assert!(b.status().contains("no Forge card scripts yet"), "the first deck played should say why: {}", b.status());
    b.press("j");
    b.mana();
    assert!(!b.status().contains("Forge"), "it's said once, not for every deck: {}", b.status());
}

#[test]
fn the_details_warn_when_the_goldfish_leaves_out_a_decks_mana_engines() {
    let w = World::new();
    let decks = [
        scored_with("engines", 6.2, "Alpha One", &["Swamp Doubler", "Swamp Tripler"]),
        scored("plain", 6.0, "Alpha One"),
    ];
    let mut b = Browser::build(&w, decks.into(), true, false, &[]);
    let engines = b.mana();
    assert!(engines.contains("≈ rough") && engines.contains("2 mana engines"), "deck with engines: {engines}");
    b.press("j");
    let plain = b.mana();
    assert!(plain.contains("mana on T4") && !plain.contains("≈"), "a deck without: {plain}");
}

#[test]
fn favorites_are_still_marked_the_next_time_the_browser_opens() {
    let w = World::new();
    let decks = [("a", 6.2), ("b", 6.0)];
    Browser::open(&w, &decks).press("j *");
    let b = Browser::open(&w, &decks);
    assert_eq!(b.ids(), ["b", "a"]);
    assert_eq!(b.starred(), ["b"]);
}

#[test]
fn capital_f_shows_only_favorites_and_f_narrows_them_to_the_target() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("b", 6.0), ("c", 5.8), ("x", 9.5)]);
    b.press("F");
    assert!(b.ids().is_empty());
    assert!(b.status().contains("no favorites"), "status: {}", b.status());
    b.press("F j * end *");
    assert_eq!(b.starred(), ["b", "x"]);
    b.press("F");
    assert_eq!(b.ids(), ["b", "x"]);
    b.press("f");
    assert_eq!(b.ids(), ["b"]);
    b.press("f F");
    assert_eq!(b.ids(), ["b", "x", "a", "c"]);
}

#[test]
fn unmarking_a_deck_while_only_favorites_show_hands_its_row_to_the_next() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("b", 6.0), ("c", 5.8)]);
    b.press("j * end * F home");
    assert_eq!(b.ids(), ["b", "c"]);
    b.press("*");
    assert_eq!(b.ids(), ["c"]);
    assert_eq!(b.selected().as_deref(), Some("c"));
    b.press("*");
    assert!(b.ids().is_empty() && b.selected().is_none());
    assert!(shows(&b.text(160, 30), "None of these decks is a favorite yet"), "the empty list should say why");
}

#[test]
fn when_no_favorite_is_in_the_target_the_list_says_so() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("x", 9.5)]);
    b.press("end * F f");
    assert!(b.ids().is_empty());
    assert!(shows(&b.text(160, 30), "None of the favorites is in the target"));
}

#[test]
fn a_local_list_has_no_favorites() {
    let w = World::new();
    let mut b = Browser::open_local(&w, &[("mine", 6.2)]);
    b.press("* F");
    assert!(b.starred().is_empty());
    assert_eq!(b.ids(), ["mine"]);
    let footer = b.text(200, 20).pop().unwrap();
    assert!(!footer.contains("favorite"), "the key hints shouldn't offer favorites: {footer}");
}

#[test]
fn a_deck_checked_from_edhrec_can_be_a_favorite_and_stays_one() {
    let w = World::new();
    let mut b = Browser::open_checked(&w, "linked", 6.2);
    let footer = b.text(200, 20).pop().unwrap();
    assert!(footer.contains("favorite"), "the key hints should offer favorites: {footer}");
    b.press("*");
    assert_eq!(b.starred(), ["linked"], "* should mark the checked deck");
    let b = Browser::open(&w, &[("other", 6.4), ("linked", 6.2)]);
    assert_eq!(b.starred(), ["linked"], "scouting its commander later should find it marked");
}

#[test]
fn the_cursor_stays_on_its_deck_while_decks_arrive_and_the_ranking_changes() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("b", 6.0), ("c", 5.8)]);
    b.press("j");
    b.arrive("n", 6.25);
    assert_eq!(b.ids(), ["a", "n", "b", "c"], "the arrival should slot in by its score");
    assert_eq!(b.selected().as_deref(), Some("b"));
    b.press("r");
    assert!(b.status().contains("power"), "status: {}", b.status());
    assert_eq!(b.ids(), ["n", "a", "b", "c"], "ranked by power, highest first");
    assert_eq!(b.selected().as_deref(), Some("b"));
}

#[test]
fn f_shows_only_decks_in_the_target_keeping_the_cursor_where_it_can() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2), ("x", 9.5), ("b", 6.0)]);
    assert_eq!(b.ids(), ["a", "b", "x"]);
    b.press("j f");
    assert_eq!(b.ids(), ["a", "b"]);
    assert_eq!(b.selected().as_deref(), Some("b"));
    // The deck the cursor was on is hidden: the cursor goes to the top.
    b.press("f end f");
    assert_eq!(b.selected().as_deref(), Some("a"));
}

#[test]
fn enter_switches_between_the_details_and_the_decklist() {
    let w = World::new();
    let mut b = Browser::open(&w, &[("a", 6.2)]);
    assert!(!shows(&b.text(160, 30), "1 Grizzly Bears"));
    b.press("enter");
    assert!(shows(&b.text(160, 30), "1 Grizzly Bears"), "the decklist should show the deck's cards");
    b.press("esc");
    assert!(!shows(&b.text(160, 30), "1 Grizzly Bears"), "esc should go back to the details");
}

#[test]
fn m_switches_between_mixing_commanders_and_ranking_by_score_keeping_the_cursor() {
    let w = World::new();
    let decks = [("a1", 6.2, "Alpha One"), ("a2", 6.1, "Alpha One"), ("a3", 6.0, "Alpha One"), ("b1", 5.0, "Beta Two")];
    let mut b = Browser::open_search(&w, &decks);
    assert_eq!(b.ids(), ["a1", "b1", "a2", "a3"], "mixed: Beta Two's deck comes early although it scores lower");
    b.press("j j m");
    assert_eq!(b.ids(), ["a1", "a2", "a3", "b1"]);
    assert_eq!(b.selected().as_deref(), Some("a2"));
}

#[test]
fn every_t_gets_a_count_column_in_the_order_given() {
    let w = World::new();
    let deck: &[&str] = &["Bonesplitter", "Lizard Blades", "Jace Beleren", "Grizzly Bears"];
    let args = ["equipment=1+", "planeswalker=1+", "creatures=..5", "ramp", "bear=1", "lands=0"];
    let mut b = Browser::open_counting(&w, &args, &[("a", deck)]);
    assert_eq!(
        b.count_columns(),
        ["equip", "walkers", "creats", "ramp"],
        "EDHREC's counts (planeswalker, creatures) need a column like any other -T; only those that \
         let a single count through (bear=1, lands=0) go without, since every deck shown has it"
    );
    let details = b.text(240, 30);
    assert!(
        shows(&details, "walkers    1   planeswalkers  Jace Beleren"),
        "the details should list the planeswalkers counted: {details:#?}"
    );
    assert!(
        shows(&details, "creats     2   creatures  Grizzly Bears · Lizard Blades"),
        "counted as EDHREC files cards, an artifact creature is a creature: {details:#?}"
    );
}

#[test]
fn a_narrow_header_gives_up_what_says_least_first() {
    let w = World::new();
    let deck: &[&str] = &["Bonesplitter", "Sol Ring"];
    let mut b = Browser::open_counting(&w, &["equipment=1+", "name:\"Sol Ring\"=1"], &[("a", deck)]);
    let wide = b.header(240);
    for part in
        ["edh-scout", "Alpha One · 1+ equipment, 1 name:\"Sol Ring\"", "target", "rank:", "1 decks", "on EDHREC"]
    {
        assert!(wide.contains(part), "with room for everything, the header should show {part:?}: {wide:?}");
    }
    // Each piece goes only once everything less telling has: where the decks came from, a filter
    // every deck shown passes the same way, the name of the program, the ranking, the target.
    let order = [
        ("on EDHREC", "where the decks came from"),
        ("1 name:", "the filter every deck passes"),
        ("edh-scout", "the program's name"),
        ("rank:", "the ranking"),
        ("target", "the target"),
    ];
    for width in 20..240 {
        let header = b.header(width);
        let shown: Vec<bool> = order.iter().map(|(text, _)| header.contains(text)).collect();
        for i in 1..order.len() {
            assert!(
                !shown[i - 1] || shown[i],
                "at {width} columns the header shows {} but not {}: {header:?}",
                order[i - 1].1,
                order[i].1
            );
        }
        if width >= 60 {
            // In full, or by its column (`1+ equip`).
            assert!(header.contains("1+ equip"), "at {width} columns the title should keep its ranges: {header:?}");
            assert!(
                header.contains("1 decks, 1 fit"),
                "at {width} columns the header should count the decks: {header:?}"
            );
        }
    }
}

#[test]
fn a_t_whose_line_would_tell_a_deck_nothing_is_left_out_of_the_details_unless_missed() {
    let w = World::new();
    let has: &[&str] = &["Bonesplitter", "Lizard Blades", "Sol Ring"];
    let misses: &[&str] = &["Bonesplitter", "Grizzly Bears"];
    let args = ["equipment=1+", "name:\"Sol Ring\"=1", "bear=0", "t:artifact=3"];
    let mut b = Browser::open_counting(&w, &args, &[("has", has), ("misses", misses)]);
    while b.selected().as_deref() != Some("has") {
        b.press("j");
    }
    // Below the header, which names every filter when it has the room.
    let details = b.text(240, 30)[1..].to_vec();
    assert!(
        shows(&details, "equip      2   equipment  Bonesplitter · Lizard Blades"),
        "a range still gets its line: {details:#?}"
    );
    assert!(
        shows(&details, "t:artifact  Bonesplitter · Lizard Blades · Sol Ring"),
        "a single count of a search many cards match should still say which cards: {details:#?}"
    );
    assert!(
        !shows(&details, "name:\"Sol Ring\"") && !shows(&details, "bear"),
        "a single count with nothing to name but the one card the search can match (Sol Ring), or \
         no card at all (no bears), tells this deck nothing: {details:#?}"
    );
    b.press("enter");
    assert_eq!(b.marks("Sol Ring").len(), 2, "without a line, the filter naming Sol Ring should still mark it");
    assert_eq!(b.marks("Lizard Blades").len(), 2, "equipment and t:artifact both mark Lizard Blades");
    b.press("enter");
    while b.selected().as_deref() != Some("misses") {
        b.press("j");
    }
    let details = b.text(240, 30)[1..].to_vec();
    assert!(
        shows(&details, "wants 1  name:\"Sol Ring\""),
        "a deck that misses it (as `check` can show) should say so: {details:#?}"
    );
}

#[test]
fn a_header_short_of_room_names_filters_by_their_columns_and_keeps_every_range() {
    let w = World::new();
    // Two cards a deck must have, and 2+ of four more: a package as two -T.
    let required = r#"!"Sol Ring" or !"Mana Vault"=2"#;
    let optional = r#"!"Bonesplitter" or !"Lizard Blades" or !"Grizzly Bears" or !"Jace Beleren"=2+"#;
    let deck: &[&str] = &["Sol Ring", "Mana Vault", "Bonesplitter", "Lizard Blades"];
    let mut b = Browser::open_counting(&w, &[required, optional], &[("a", deck)]);
    let column = b.count_columns();
    assert_eq!(
        column,
        ["cards"],
        "the required pair lets a single count through, so only the package gets a column, named for its cards"
    );
    let wide = b.header(400);
    assert!(
        wide.contains("both Sol Ring and Mana Vault")
            && wide.contains("at least 2 of Bonesplitter; Lizard Blades; Grizzly Bears; Jace Beleren"),
        "with room, both filters in full: {wide:?}"
    );
    for width in 20..400 {
        let line = b.text(width, 20).swap_remove(0);
        let header = line.trim_end();
        if width >= 40 {
            assert!(
                line.ends_with("1 decks, 1 fit") || line.contains("1 decks, 1 fit · "),
                "at {width} columns the counts should sit against the right edge: {line:?}"
            );
            assert!(header.contains("fetching"), "at {width} columns a long title shouldn't push out the progress");
        }
        if width >= 60 {
            assert!(
                header.contains("at least 2 of") || header.contains("2+ cards"),
                "at {width} columns the package should keep its range, in full, cut short or by its column: {header:?}"
            );
        }
        if width >= 120 {
            assert!(
                header.starts_with(" edh-scout "),
                "a wide header keeps its name, however long the title: {header:?}"
            );
            assert!(
                header.contains("at least 2 of Bones"),
                "at {width} columns there's room to start saying what the package is, not just its column: {header:?}"
            );
        }
        let shortened = header.contains("2+ cards") || header.contains('…');
        let gap = header.split(|c| c != ' ').map(str::len).max().unwrap_or(0);
        if shortened {
            assert!(gap <= 16, "at {width} columns the title is shortened, yet {gap} columns go unused: {header:?}");
        }
        if header.contains("2+ cards") || (header.contains("at least 2 of") && header.contains('…')) {
            assert!(
                !header.contains("Sol Ring"),
                "at {width} columns the filter every deck passes should go before the package is shortened: {header:?}"
            );
        }
        if header.contains("2+ cards") {
            // Named by its column, in the column's colour.
            let buf = b.screen(width, 20);
            let chars: Vec<char> = lines(&buf)[0].chars().collect();
            let x = chars.windows(5).position(|c| c.iter().collect::<String>() == "cards").unwrap();
            assert_eq!(
                buf[(x as u16, 0)].fg,
                crate::view::counted_color(1),
                "at {width} columns the package's column name in the header should be coloured like its column: \
                 {header:?}"
            );
        }
    }
}

#[test]
fn a_t_asked_to_be_quiet_gets_no_column_or_line_but_still_marks_its_cards() {
    let w = World::new();
    let deck: &[&str] = &["Bonesplitter", "Lizard Blades", "Sol Ring"];
    for quiet in ["t:artifact=2+q", "t:artifact=2+quiet"] {
        let mut b = Browser::open_counting(&w, &["equipment=1+", quiet], &[("a", deck)]);
        assert_eq!(b.count_columns(), ["equip"], "-T {quiet} should get no column");
        let header = b.header(240);
        assert!(header.contains("2+ t:artifact"), "with room, the header should still name it: {header:?}");
        let details = b.text(240, 30)[1..].to_vec();
        assert!(!shows(&details, "t:artifact"), "-T {quiet} should get no line in the details: {details:#?}");
        b.press("enter");
        assert_eq!(b.marks("Sol Ring").len(), 1, "-T {quiet} should still mark the cards it counted");
    }
}

#[test]
fn a_t_that_only_counts_though_it_looks_like_a_filter_says_so() {
    let w = World::new();
    let deck: &[&str] = &["Bonesplitter", "Grizzly Bears"];
    let mut b = Browser::open_counting(&w, &["mv<=2"], &[("a", deck)]);
    assert!(
        b.status().starts_with("-T mv<=2 only counts"),
        "-T mv<=2 has no range (its = is part of the search), so it lets every deck through; opening \
         should say so, not leave it to the title's \"any\": {:?}",
        b.status()
    );
    let screen = b.text(80, 20);
    assert!(shows(&screen, "-T mv<=2 only counts"), "the status line should show it: {screen:#?}");
    for args in [&["equipment"][..], &["mv<=2=1+"][..]] {
        let b = Browser::open_counting(&w, args, &[("a", deck)]);
        assert_eq!(b.status(), "", "-T {args:?} needs no note");
    }
}

#[test]
fn the_decklist_marks_each_filters_cards_in_a_colour_of_its_own() {
    let w = World::new();
    let deck: &[&str] = &["Bonesplitter", "Lizard Blades", "Sol Ring", "Grizzly Bears"];
    let mut b = Browser::open_counting(&w, &["equipment=1+", "artifacts=1+"], &[("a", deck)]);
    b.press("enter");
    let (equipment, artifact) = (b.marks("Lizard Blades"), b.marks("Sol Ring"));
    assert_eq!((equipment.len(), artifact.len()), (1, 1), "a card one filter counted has one mark");
    assert_ne!(equipment, artifact, "the two filters' cards should be told apart by colour");
    assert_eq!(
        b.marks("Bonesplitter"),
        [equipment[0], artifact[0]],
        "a card both filters count should carry both marks, in the filters' order"
    );
    assert!(b.marks("Grizzly Bears").is_empty(), "a card no filter counts has no mark");
}

/// On the selected row, a stretch of blank cells styled unlike the row is a block of colour; it's
/// only right as the padding of text styled the same next to it (like a right-aligned number).
fn colour_without_text(buf: &Buffer, y: u16) -> Option<String> {
    let width = buf.area.width;
    let start = (0..width).find(|&x| buf[(x, y)].symbol() == "▶")?;
    let end = (start + 1..width).find(|&x| buf[(x, y)].symbol() == "│").unwrap_or(width);
    let row = buf[(start + 1, y)].style();
    let blank = |x: u16| buf[(x, y)].symbol().trim().is_empty();
    let mut x = start + 1;
    while x < end {
        let style = buf[(x, y)].style();
        if !blank(x) || style == row {
            x += 1;
            continue;
        }
        let from = x;
        while x < end && blank(x) && buf[(x, y)].style() == style {
            x += 1;
        }
        let text_beside = |n: u16| n > start && n < end && !blank(n) && buf[(n, y)].style() == style;
        if !text_beside(from - 1) && !text_beside(x) {
            return Some(format!("columns {from}..{x} are coloured ({style:?}) with nothing in them"));
        }
    }
    None
}

#[test]
fn the_screen_holds_together_at_every_size() {
    let w = World::new();
    // Enough decks for four-digit positions, some outside the target, two favorites.
    let ids: Vec<String> = (0..1200).map(|i| format!("d{i:04}")).collect();
    let decks: Vec<(&str, f64)> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), if i % 7 == 0 { 9.0 } else { 4.8 + (i % 29) as f64 * 0.1 }))
        .collect();
    Browser::open(&w, &decks).press("j * j j *");
    // Each state starts from a fresh browser; `x` (no key) clears the status line, so the key
    // hints show.
    let states = [
        "",
        "j j j",
        "end",
        "enter",
        "F",
        "f",
        "F f",
        "end enter",
        "F end",
        // Picking cards: the column of picks on the left, the count list over the rest.
        "c",
        "c space down space",
        "c space down space tab",
        "c space down space enter",
        "c space esc",
    ];
    // Narrower than this, the list's columns don't fit (today from 35 columns) and get squeezed:
    // there the screen only has to draw and offer quit.
    const LIST_FITS: u16 = 40;
    let sizes = [12, 30, 40, 60, 80, 109, 110, 160, 240].into_iter().flat_map(|w| [3, 5, 12, 24, 60].map(|h| (w, h)));
    let mut problems = Vec::new();
    for keys in states {
        let mut b = Browser::open(&w, &decks);
        b.press(&format!("{keys} x"));
        for (width, height) in sizes.clone() {
            let at = format!("after `{keys}` at {width}x{height}");
            let buf = b.screen(width, height);
            let text = lines(&buf);
            if !text.last().unwrap().contains("q quit") {
                problems.push(format!("{at}: the key hints don't offer quit"));
            }
            if width < LIST_FITS {
                continue;
            }
            let Some(y) = text.iter().position(|l| l.contains('▶')) else { continue };
            let shown = text[y].split('▶').nth(1).unwrap();
            let first_number = shown.split(|c: char| !c.is_ascii_digit()).find(|t| !t.is_empty());
            let position = b.selected_position().unwrap().to_string();
            if first_number != Some(position.as_str()) {
                problems.push(format!("{at}: the selected row shows {first_number:?} for position {position}"));
            }
            if let Some(problem) = colour_without_text(&buf, y as u16) {
                problems.push(format!("{at}: on the selected row, {problem}"));
            }
        }
    }
    assert!(problems.is_empty(), "{} problems:\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn the_list_and_details_show_what_a_deck_scores_with_its_commanders_average_lands() {
    let w = World::new();
    let duals: &[&str] = &["Grizzly Bears", "Tropical Island", "Bayou", "Savannah", "Taiga"];
    let mut b = Browser::open_counting(&w, &[], &[("bears", &["Grizzly Bears"]), ("duals", duals)]);
    let ids = b.ids();
    let star: HashMap<String, f64> =
        ids.iter().cloned().zip(b.power_star().iter().map(|p| p.parse().unwrap())).collect();
    assert_eq!(star["bears"], 6.0, "a deck without lands to price should keep its power");
    assert!(star["duals"] < 6.0, "duals should count for less as the average land (a basic): Power* {}", star["duals"]);

    let details = |b: &mut Browser, id: &str| {
        b.press("home");
        while b.selected().as_deref() != Some(id) {
            b.press("j");
        }
        b.app.refresh_details();
        b.text(240, 60).into_iter().find(|l| l.contains("its own mana base")).unwrap_or_default()
    };
    let bears = details(&mut b, "bears");
    assert!(bears.contains("its own mana base +0.0"), "details: {bears}");
    let with_duals = details(&mut b, "duals");
    assert!(
        with_duals.contains("its own mana base +") && !with_duals.contains("+0.0"),
        "the details should say the duals add to the power: {with_duals}"
    );
    assert!(
        with_duals.contains("EDHREC's average deck"),
        "the details should say where the average comes from: {with_duals}"
    );
}

#[test]
fn a_deck_whose_bracket_moved_since_it_was_saved_is_marked_and_says_why() {
    let w = World::new();
    let deck = |id: &str, saved: &str, then: Option<u8>| {
        // Duals for a power level within brackets 2–3, so the rules alone set the bracket.
        let cards = ["Mana Vault", "Tropical Island", "Bayou", "Savannah", "Taiga", "Grizzly Bears"];
        let (mut deck, mut score) = scored_with(id, 6.0, "Alpha One", &cards);
        deck.meta.savedate = Some(saved.into());
        (score.bracket, score.floor, score.saved_under) = (Bracket(4), Bracket(4), then.map(Bracket));
        (deck, score)
    };
    let decks = vec![deck("before", "2026-05-01", Some(3)), deck("since", "2026-12-20", None)];
    let mut b = Browser::build(&w, decks, false, false, &[]);
    let text = b.text(240, 30);
    let list: Vec<&str> = text.iter().filter_map(|l| l.split('│').nth(1)).collect();
    assert_eq!(list.iter().filter(|l| l.contains(" B4")).count(), 2, "both decks are listed at B4: {list:#?}");
    assert_eq!(list.iter().filter(|l| l.contains("B4↑")).count(), 1, "only the one saved before is marked: {list:#?}");

    while b.selected().as_deref() != Some("before") {
        b.press("j");
    }
    b.app.refresh_details();
    let details = b.text(240, 60);
    let note = details.iter().find(|l| l.contains("saved under")).unwrap_or_else(|| panic!("no note: {details:#?}"));
    assert!(
        note.contains("was B3 Upgraded under the Feb 2026 brackets") && note.contains("2026-05-01"),
        "the details should say what it was, under which brackets and when: {note}"
    );
    b.press("home");
    while b.selected().as_deref() != Some("since") {
        b.press("j");
    }
    b.app.refresh_details();
    assert!(
        !b.text(240, 60).iter().any(|l| l.contains("saved under")),
        "a deck saved under the current brackets has nothing to explain"
    );
}

#[test]
fn power_star_is_left_blank_for_a_commander_without_an_average() {
    let w = World::new();
    let mut b = Browser::open_search(&w, &[("a", 6.0, "Alpha One"), ("b", 6.5, "Beta Two")]);
    let star: HashMap<String, String> = b.ids().into_iter().zip(b.power_star()).collect();
    assert_eq!(star["a"], "6.0", "Alpha One has EDHREC's average deck to go by");
    assert_eq!(star["b"], "–", "Beta Two has neither stored decks nor an average deck");
}

#[test]
fn a_search_getting_ready_shows_its_stored_decks_and_says_what_it_is_loading() {
    let w = World::new();
    let mut b = Browser::open_search(&w, &[]);
    b.hear(FetchEvent::Step("loading EDHREC's page for Sol Ring".into()));
    b.arrive("stored", 6.0);
    let header = b.header(240);
    assert!(
        header.contains("loading EDHREC's page for Sol Ring"),
        "while the search gets ready, the header should say what it's loading: {header:?}"
    );
    assert_eq!(b.ids(), ["stored"], "a stored deck should show while the search is still getting ready");
    b.hear(FetchEvent::Searching { note: "searching 3 commanders ...".into(), commanders: 3 });
    let header = b.header(240);
    assert!(
        header.contains("scanning commanders 0/3") && !header.contains("loading EDHREC"),
        "once ready, the header should count the commanders to scan instead: {header:?}"
    );
    assert_eq!(b.status(), "searching 3 commanders ...", "the search's first line should show in the status line");
    assert!(
        !b.app.status.as_ref().is_some_and(|(_, trouble)| *trouble),
        "the search's first line is news, not trouble"
    );
}

/// The cards of [`picking_decks`]' first deck, as its decklist lists them: by type, the creature
/// first, then the artifacts, by name.
const PICKABLE: &[&str] = &["Grizzly Bears", "Bonesplitter", "Mana Vault", "Sol Ring"];

/// Two decks of one commander to pick cards from.
fn picking_decks(w: &World) -> Browser<'_> {
    let other: &[&str] = &["Grizzly Bears", "Lizard Blades"];
    Browser::open_counting(w, &[], &[("a", PICKABLE), ("b", other)])
}

#[test]
fn picked_cards_start_a_search_for_decks_that_play_as_many_of_them_as_chosen() {
    let w = World::new();
    let mut b = picking_decks(&w);
    // c picks, space takes the card under the cursor, ⏎ asks how many: all of them, to start with.
    b.press("c space down space down space");
    assert_eq!(b.picked(), PICKABLE[..3], "the column should list the picks in the order they were picked");
    let search = b.press_to_search("enter down enter");
    assert_eq!(search.cards, PICKABLE[..3], "the search should be for the picked cards");
    assert_eq!(search.min, 2, "one down from all three should ask for two of them");
    assert_eq!(search.commanders, ["Alpha One"], "the commander's box starts ticked: still its decks");
}

#[test]
fn a_single_picked_card_searches_at_once_and_any_commander_searches_across_commanders() {
    let w = World::new();
    let mut b = picking_decks(&w);
    b.press("c space tab");
    let choices = |any: bool| vec![("any commander".to_string(), any), ("Alpha One".to_string(), !any)];
    assert_eq!(b.commanders(), choices(false), "the decks' own commander, chosen to start with");
    // The column lists the cards first, then whose decks.
    b.press("down space");
    assert_eq!(b.commanders(), choices(true), "space on any commander should choose it");
    let search = b.press_to_search("enter");
    assert_eq!(
        search,
        NewSearch { cards: vec!["Grizzly Bears".into()], min: 1, commanders: vec![] },
        "one card leaves nothing to choose, and any commander searches across commanders"
    );
}

#[test]
fn space_while_asking_how_many_switches_between_the_commander_and_any() {
    let w = World::new();
    let mut b = picking_decks(&w);
    b.press("c space down space enter");
    assert!(shows(&b.text(240, 40), "for Alpha One"), "the count list should say whose decks it searches");
    b.press("space");
    assert!(shows(&b.text(240, 40), "for any commander"), "space should switch to any commander");
    let search = b.press_to_search("enter");
    assert!(search.commanders.is_empty(), "the search should be for any commander: {search:?}");
}

#[test]
fn the_arrows_move_between_the_decklists_columns_and_the_panes() {
    let w = World::new();
    let mut b = picking_decks(&w);
    // Wide enough for the decklist's groups to sit in columns side by side: → moves along a row.
    b.press("c");
    b.text(240, 12);
    b.press("right space");
    let first = b.picked();
    assert_eq!(first.len(), 1);
    assert_ne!(first, ["Grizzly Bears"], "→ should move to the next column of cards, not stay on the first");
    // ← past the first column moves to the decks, then the picks; space there drops the card.
    b.press("left left left");
    b.press("space");
    assert!(b.picked().is_empty(), "space on a picked card in the column should drop it: {:?}", b.picked());
}

#[test]
fn picking_from_another_deck_keeps_the_picks() {
    let w = World::new();
    let mut b = picking_decks(&w);
    // ← from the cards moves to the list of decks, → back.
    b.press("c space left down");
    assert_eq!(b.selected().as_deref(), Some("b"), "↓ on the list of decks should select the next deck");
    b.press("right end space");
    assert_eq!(b.picked(), ["Grizzly Bears", "Lizard Blades"], "the other deck's card joins the first's");
}

#[test]
fn esc_steps_back_without_losing_the_picks() {
    let w = World::new();
    let mut b = picking_decks(&w);
    b.press("c space down space enter esc");
    assert!(b.picking(), "esc while asking how many should go back to picking, not leave it");
    b.press("esc");
    assert!(!b.picking(), "esc while picking should stop picking");
    assert_eq!(b.picked(), PICKABLE[..2], "the picks should stay in their column after picking stops");
    b.press("c");
    let search = b.press_to_search("enter enter");
    assert_eq!(search.cards, PICKABLE[..2], "picking again should go on from the same picks");
}

#[test]
fn a_package_searchs_column_shows_from_the_start_and_dropping_its_cards_searches_without_them() {
    let w = World::new();
    let mut b = picking_decks(&w).searched_for(&["Bonesplitter", "Sol Ring"], 1);
    assert!(!b.picking());
    assert_eq!(b.picked(), ["Bonesplitter", "Sol Ring"], "the search's cards should show before picking");
    assert!(shows(&b.text(240, 40), "at least 1 of the 2"), "the column should say how many the decks play");
    // Changing a search for cards starts on its cards; → → reaches the decklist to add one.
    b.press("c");
    assert!(b.status().contains("space drops"), "picking should start on the picks: {}", b.status());
    // ⏎ asks with the search's own count chosen, not all of them, though a card was added.
    b.press("right right space enter");
    assert!(shows(&b.text(240, 40), "▸ at least 1 of the 3"), "the search's count should stay chosen");
    b.press("esc tab space space");
    assert!(b.picked().len() == 1, "two drops in the column should leave one: {:?}", b.picked());
    b.press("space");
    let search = b.press_to_search("enter");
    assert!(search.cards.is_empty(), "with every card dropped, the search goes on without them: {search:?}");
    assert_eq!(search.commanders, ["Alpha One"]);
}

#[test]
fn across_commanders_every_commander_with_decks_that_play_the_picks_is_a_choice() {
    let w = World::new();
    let both: &[&str] = &["Grizzly Bears", "Sol Ring"];
    let mut b = Browser::open_search_with(
        &w,
        &[
            ("a", 6.2, "Alpha One", both),
            ("b", 6.0, "Beta Two", both),
            ("c", 6.1, "Beta Two", both),
            ("d", 5.9, "Gamma Three", &["Grizzly Bears"]),
        ],
    )
    .searched_for(&["Sol Ring"], 1);
    b.press("c");
    let selected = if b.selected().as_deref() == Some("a") { "Alpha One 1" } else { "Beta Two 2" };
    let other = if selected == "Alpha One 1" { "Beta Two 2" } else { "Alpha One 1" };
    let shown = b.commanders();
    let unmarked: Vec<(String, bool)> =
        shown.iter().map(|(label, on)| (label.trim_end_matches(" ◂").to_string(), *on)).collect();
    let choice = |label: &str, chosen: bool| (label.to_string(), chosen);
    assert_eq!(
        unmarked,
        [choice("any commander", true), choice(selected, false), choice(other, false)],
        "any commander is chosen to start with, then the selected deck's commander, then every other \
         commander whose decks on show play the picks, with how many; Gamma Three's deck doesn't play \
         Sol Ring"
    );
    assert!(
        shown[1].0.ends_with('◂') && !shown[2].0.ends_with('◂'),
        "the selected deck's commander should be marked, and only it: {shown:?}"
    );
    // The column starts on the search's card; the commanders come after it.
    b.press("down down down space");
    assert_eq!(b.commanders()[2], choice(other, true), "space should choose the commander under the cursor");
    let search = b.press_to_search("enter");
    let name = other.rsplit_once(' ').unwrap().0;
    assert_eq!(search.commanders, [name], "only the chosen commander should be searched");
}

#[test]
fn space_while_asking_how_many_goes_through_the_commanders_with_their_decks_in_the_list() {
    let w = World::new();
    let both: &[&str] = &["Grizzly Bears", "Sol Ring"];
    let mut b = Browser::open_search_with(
        &w,
        &[("a", 6.2, "Alpha One", both), ("b", 6.0, "Beta Two", both), ("c", 6.1, "Beta Two", both)],
    )
    .searched_for(&["Grizzly Bears", "Sol Ring"], 2);
    b.press("c enter");
    let text = b.text(240, 40);
    assert!(shows(&text, "for any commander"), "the count list starts with any commander");
    let mut seen = Vec::new();
    for _ in 0..3 {
        b.press("space");
        let text = b.text(240, 40);
        let line = text.iter().find(|l| l.contains("for ")).cloned().unwrap_or_default();
        seen.push(line);
    }
    assert!(
        seen[0].contains("in the list)"),
        "a commander's line should say how many of its decks are in the list: {:?}",
        seen[0]
    );
    let alpha = seen.iter().any(|l| l.contains("for Alpha One (1 deck in the list)"));
    let beta = seen.iter().any(|l| l.contains("for Beta Two (2 decks in the list)"));
    assert!(alpha && beta, "space should go through every commander in the column: {seen:#?}");
    assert!(seen[2].contains("for any commander"), "and back round to any: {:?}", seen[2]);
}

#[test]
fn why_a_search_couldnt_start_stays_on_show_as_the_one_before_starts_again() {
    let w = World::new();
    let mut b = Browser::open_search(&w, &[("a", 6.2, "Alpha One")])
        .without_scripts("no Forge card scripts yet")
        .told("couldn't start that search: no decks");
    b.hear(FetchEvent::Searching { note: "searching 30 commanders for decks".into(), commanders: 30 });
    assert!(
        b.status().contains("couldn't start that search"),
        "the search starting again shouldn't cover why the one asked for didn't: {}",
        b.status()
    );
    b.mana();
    assert!(
        b.status().contains("couldn't start that search"),
        "nor should the note that there are no Forge scripts: {}",
        b.status()
    );
}

#[test]
fn the_picks_column_leaves_the_list_room_for_its_commanders_names() {
    let w = World::new();
    let both: &[&str] = &["Grizzly Bears", "Sol Ring"];
    let mut b = Browser::open_search_with(&w, &[("a", 6.2, "Alpha One", both), ("b", 6.0, "Beta Two", both)])
        .searched_for(&["Sol Ring"], 1);
    b.press("c");
    let selected = if b.selected().as_deref() == Some("a") { "Alpha One" } else { "Beta Two" };
    for width in [160, 180, 230] {
        let text = b.text(width, 40);
        let row = text.iter().find(|l| l.contains('▶')).expect("the selected deck's row");
        let in_list = row.split('▶').nth(1).and_then(|r| r.split('│').next()).unwrap_or_default();
        assert!(
            in_list.contains(&selected[..8]),
            "at {width} columns, picking, the list should still show enough of the selected deck's \
             commander to tell it from the others (its first 8 characters): {row:?}"
        );
    }
}

#[test]
fn the_target_and_ranking_sit_on_the_right_of_the_header() {
    let w = World::new();
    let mut b = Browser::open_search(&w, &[("a", 6.2, "Alpha One"), ("b", 6.0, "Beta Two")]);
    for width in [120, 180, 240] {
        let header = b.header(width);
        let gap =
            header.find("   ").unwrap_or_else(|| panic!("a gap between the title and the rest at {width}: {header:?}"));
        for part in ["target", "rank:"] {
            let at = header.find(part).unwrap_or_else(|| panic!("{part} should show at {width}: {header:?}"));
            assert!(at > gap, "at {width} columns, {part} should be right of the gap after the title: {header:?}");
        }
    }
}

#[test]
fn enter_with_nothing_picked_says_how_to_pick() {
    let w = World::new();
    let mut b = picking_decks(&w);
    b.press("c enter");
    assert!(b.picking(), "⏎ with nothing picked shouldn't leave picking");
    assert!(b.status().contains("space"), "the status should say how to pick: {}", b.status());
}

#[test]
fn page_keys_jump_between_the_decklists_sections_while_picking() {
    let w = World::new();
    let mut b = picking_decks(&w);
    // The creature, then the artifacts: PgDn goes to the first artifact, PgUp back.
    b.press("c pagedown space");
    assert_eq!(b.picked(), ["Bonesplitter"], "PgDn should land on the next section's first card");
    // PgUp from inside a section goes to its top, then to the section before.
    b.press("down pageup space");
    assert!(b.picked().is_empty(), "PgUp from inside a section should go to its first card: {:?}", b.picked());
    b.press("pageup space");
    assert_eq!(b.picked(), ["Grizzly Bears"], "PgUp from a section's top should go to the one before");
}

#[test]
fn editing_a_search_from_a_deck_without_its_cards_starts_on_the_picks() {
    let w = World::new();
    let mut b = picking_decks(&w).searched_for(&["Jace Beleren"], 1);
    b.press("c space");
    assert!(b.picked().is_empty(), "space should have dropped the pick the column starts on: {:?}", b.picked());
}
