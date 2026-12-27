//! Writing decklists (for proxies / importing elsewhere) and a markdown report.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use edh_goldfish::ManaReport;

use crate::analysis::{Analysis, Score, level_label};
use crate::filters::{CountColumn, short_label};
use crate::rank::{RankMode, Ranked, Target};
use crate::scout::Entry;
use edh_data::deck::Deck;
use edh_data::text::front_face;
use edhpl::edhpowerlevel_url;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum ExportFormat {
    /// `1 Card Name` per line, commander(s) first, nothing else. Works with MPCFill and most proxy
    /// printers, and imports cleanly into Moxfield and Archidekt.
    #[default]
    Plain,
    /// `Commander` / `Deck` sections (MTGA style; what EDHPowerLevel's own paste box expects).
    Sectioned,
}

pub fn decklist_text(deck: &Deck, format: ExportFormat) -> String {
    let mut lines: Vec<String> = match format {
        ExportFormat::Plain => deck
            .commanders
            .iter()
            .map(|c| format!("1 {c}"))
            .chain(deck.cards.iter().map(|(n, q)| format!("{q} {n}")))
            .collect(),
        ExportFormat::Sectioned => deck.sectioned_lines(),
    };
    lines.push(String::new());
    lines.join("\n")
}

pub fn deck_filename(position: usize, deck: &Deck) -> String {
    let id: String = deck.id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    format!("{position:02}-{id}.txt")
}

/// Write one decklist into `dir/decks/`, returning its path.
pub fn write_deck(dir: &Path, position: usize, deck: &Deck, format: ExportFormat) -> Result<PathBuf> {
    let decks = dir.join("decks");
    fs::create_dir_all(&decks)?;
    let path = decks.join(deck_filename(position, deck));
    fs::write(&path, decklist_text(deck, format))?;
    Ok(path)
}

fn fmt_opt(v: Option<f64>, prec: usize) -> String {
    v.map(|x| format!("{x:.prec$}")).unwrap_or_else(|| "–".into())
}

pub struct ReportInput<'a> {
    pub title: &'a str,
    pub target: &'a Target,
    pub mode: RankMode,
    pub decks: &'a [Entry],
    /// The full analysis of deck `i` (see [`crate::scout::Pool::details`]), for the decks shown.
    pub analyze: &'a dyn Fn(usize) -> Analysis,
    /// The mana goldfish's report on deck `i` ([`crate::mana::report`]), `None` when it's off.
    pub mana: &'a dyn Fn(usize) -> Option<ManaReport>,
    pub ranking: &'a [Ranked],
    /// The ids of the decks marked as favorites, starred in the report.
    pub favorites: &'a std::collections::HashSet<String>,
    /// Only the first `limit` ranked decks get a section and an exported list.
    pub limit: usize,
    pub format: ExportFormat,
    pub show_price: bool,
    /// Columns for the `-T` card filters' counts.
    pub count_columns: &'a [CountColumn],
}

/// Write `report.md` plus the decklists of the top `limit` decks. Returns the report path.
pub fn write_report(dir: &Path, input: &ReportInput) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut md = String::new();
    writeln!(md, "# {} — deck scouting report\n", input.title)?;
    writeln!(
        md,
        "Target **{}**, ranked by **{}**. Generated {} by edh-scout {}.\n",
        input.target.describe(),
        input.mode.describe(),
        edh_data::text::today(),
        env!("CARGO_PKG_VERSION")
    )?;
    writeln!(
        md,
        "Power level and bracket follow [EDHPowerLevel](https://edhpowerlevel.com)'s scoring, computed locally — \
         each deck links to the site to double-check. Salt is EDHREC's deck salt (sum of card salt; lower is \
         friendlier). Structure compares the deck to a ~36 land / 10 ramp / 10 draw / 8 removal / 2 wipe template. \
         Synergy is the average EDHREC synergy of the deck's cards with this commander.\n"
    )?;
    let system = input.target.system;
    writeln!(
        md,
        "Bracket names and rules: [{}]({}). ↑/↓ after a bracket: higher/lower than under the brackets in \
         force when the deck was saved.\n",
        system.title(),
        system.source()
    )?;
    let commanders_of = |d: &Deck| d.commanders.iter().map(|c| front_face(c)).collect::<Vec<_>>().join(" + ");
    let shown: Vec<&Ranked> = input.ranking.iter().take(input.limit).collect();
    let analyses: Vec<Analysis> = shown.iter().map(|r| (input.analyze)(r.index)).collect();
    let many_commanders =
        shown.iter().map(|r| commanders_of(&input.decks[r.index].deck)).collect::<std::collections::HashSet<_>>().len()
            > 1;
    let price_col = if input.show_price { " price |" } else { "" };
    let cmdr_col = if many_commanders { " commander |" } else { "" };
    let count_cols: String =
        input.count_columns.iter().map(|c| format!(" {} |", c.label.replace('|', "\\|"))).collect();
    writeln!(
        md,
        "| # | fits | power | bracket | salt | structure | synergy |{price_col}{cmdr_col}{count_cols} themes | list |"
    )?;
    writeln!(
        md,
        "|---|---|---|---|---|---|---|{}{}{}---|---|",
        if input.show_price { "---|" } else { "" },
        if many_commanders { "---|" } else { "" },
        "---|".repeat(input.count_columns.len())
    )?;
    for (pos, r) in shown.iter().enumerate() {
        let (deck, a) = (&input.decks[r.index].deck, &analyses[pos]);
        let star = if input.favorites.contains(&deck.id) { " ★" } else { "" };
        let file = write_deck(dir, pos + 1, deck, input.format)?;
        let rel = file.strip_prefix(dir).unwrap_or(&file).display().to_string();
        writeln!(
            md,
            "| [{n}](#deck-{n}){star} | {fit} | {pl} | {b} | {salt} | {st:.0}% | {syn} |{price}{cmdr}{counts} {tags} | [{rel}]({rel}) |",
            n = pos + 1,
            fit = if r.fits { "✓" } else { "✗" },
            pl = a.power.label(),
            b = Score::of(a).bracket_label(),
            salt = fmt_opt(a.salt, 0),
            st = a.structure.score * 100.0,
            syn = fmt_opt(a.synergy.as_ref().map(|s| s.average * 100.0), 1),
            price = if input.show_price { format!(" ${} |", fmt_opt(deck.meta.price, 0)) } else { String::new() },
            cmdr = if many_commanders { format!(" {} |", commanders_of(deck)) } else { String::new() },
            counts = input.count_columns.iter().map(|c| format!(" {} |", c.cell(&a.matches))).collect::<String>(),
            tags = if deck.meta.tags.is_empty() { "–".into() } else { deck.meta.tags.join(", ") },
        )?;
    }
    writeln!(md)?;
    for (pos, r) in shown.iter().enumerate() {
        let (deck, a) = (&input.decks[r.index].deck, &analyses[pos]);
        let star = if input.favorites.contains(&deck.id) { " ★" } else { "" };
        writeln!(md, "## Deck {} · {}{star}\n", pos + 1, commanders_of(deck))?;
        let mut links = Vec::new();
        if let Some(u) = &deck.meta.edhrec_url {
            links.push(format!("[EDHREC]({u})"));
        }
        if let Some(u) = &deck.meta.source_url {
            links.push(format!("[source]({u})"));
        }
        links.push(format!("[EDHPowerLevel]({})", edhpowerlevel_url(&deck.sectioned_lines())));
        writeln!(md, "{}\n", links.join(" · "))?;
        writeln!(
            md,
            "- **Power {}** (impact {:.0} × efficiency {:.2}) → **{}** (rules floor {}, power alone {})",
            a.power.label(),
            a.power.impact,
            a.power.efficiency,
            a.bracket.system.label(a.bracket.bracket),
            a.bracket.floor,
            a.bracket.from_level
        )?;
        if let (Some(star), Some(lands)) = (a.power_star(), a.lands) {
            writeln!(
                md,
                "- Power\\* {} with each land worth {} (its own mana base: {:+.1})",
                level_label(star),
                lands.describe(),
                a.power.level - star
            )?;
        }
        let reasons = a.bracket.reasons();
        if !reasons.is_empty() {
            writeln!(md, "- Floor raised by: {}", reasons.join(", "))?;
        }
        if let Some(note) = a.saved_under_note(deck.meta.savedate.as_deref()) {
            writeln!(md, "- Bracket {note}")?;
        }
        if let Some(note) = a.site_note() {
            writeln!(md, "- {note}")?;
        }
        if !a.bracket.game_changers.is_empty() {
            writeln!(md, "- Game Changers: {}", a.bracket.game_changers.join(", "))?;
        }
        writeln!(
            md,
            "- Salt {}{}",
            fmt_opt(a.salt, 1),
            if a.salty_cards.is_empty() {
                String::new()
            } else {
                format!(
                    " — saltiest: {}",
                    a.salty_cards.iter().take(5).map(|(n, s)| format!("{n} ({s:.1})")).collect::<Vec<_>>().join(", ")
                )
            }
        )?;
        for (i, m) in a.matches.iter().enumerate().filter(|(_, m)| m.tells()) {
            let names = crate::view::card_names(&m.cards);
            let list = if names.is_empty() { String::new() } else { format!(" — {names}") };
            match m.of {
                // A package: its column's name rather than its card names a third time.
                Some(of) => {
                    let lacks: Vec<(String, u32)> = m.lacks.iter().map(|n| (n.clone(), 1)).collect();
                    let lacks = if lacks.is_empty() {
                        String::new()
                    } else {
                        format!("; lacks {}", crate::view::card_names(&lacks))
                    };
                    writeln!(md, "- `{}`: {} of {of}{list}{lacks}", short_label(&m.label, i), m.count)?
                }
                None => writeln!(md, "- `{}`: {}{list}", m.label, m.count)?,
            }
        }
        let s = &a.structure;
        writeln!(
            md,
            "- Structure {:.0}%: {} lands, {} ramp, {} draw, {} removal, {} wipes{}",
            s.score * 100.0,
            s.lands,
            s.count(crate::roles::Role::Ramp),
            s.count(crate::roles::Role::Draw),
            s.count(crate::roles::Role::Removal),
            s.count(crate::roles::Role::Wipe),
            if s.gaps().is_empty() { String::new() } else { format!(" ({})", s.gaps().join(", ")) }
        )?;
        if let Some(m) = (input.mana)(r.index) {
            let (summary, stuck) = crate::view::mana_summary(&m);
            let stuck =
                if stuck.is_empty() { String::new() } else { format!(" — stuck on colours: {}", stuck.join(", ")) };
            let left_out = crate::view::mana_left_out(&m)
                .filter(|_| m.doubts.confidence == edh_goldfish::Confidence::Good)
                .map(|l| format!(" — not played, so not counted: {l}"))
                .unwrap_or_default();
            let doubt =
                crate::view::mana_doubt(&m).map(|d| format!(", {}", d.trim_start_matches("≈ "))).unwrap_or_default();
            writeln!(md, "- Mana ({} solitaire games{doubt}): {summary}{stuck}{left_out}", m.games)?;
        }
        if let Some(syn) = &a.synergy {
            let sig: Vec<String> =
                syn.signature.iter().take(6).map(|(n, v)| format!("{n} (+{:.0}%)", v * 100.0)).collect();
            writeln!(
                md,
                "- Synergy {:.1}%{}",
                syn.average * 100.0,
                if sig.is_empty() { String::new() } else { format!(" — signature cards: {}", sig.join(", ")) }
            )?;
        }
        for c in a.combos.iter().take(5) {
            writeln!(
                md,
                "- Combo [{}{}]: {} → {}",
                c.tag,
                c.vote_label(a.bracket.system).map(|v| format!(", {v}")).unwrap_or_default(),
                c.cards.join(" + "),
                c.results.join("; ")
            )?;
        }
        if a.combos.len() > 5 {
            writeln!(md, "- … {} more combos", a.combos.len() - 5)?;
        }
        if !deck.meta.tags.is_empty() {
            writeln!(md, "- Themes: {}", deck.meta.tags.join(", "))?;
        }
        if !a.unknown.is_empty() {
            writeln!(md, "- Not in the card database (unscored): {}", a.unknown.join(", "))?;
        }
        writeln!(md, "- List: `decks/{}`\n", deck_filename(pos + 1, deck))?;
    }
    let path = dir.join("report.md");
    fs::write(&path, md)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edh_data::deck::parse_decklist;

    #[test]
    fn favorites_are_starred_in_the_report() {
        use crate::analysis::Score;
        use crate::rank::{Weights, rank};
        use edh_data::deck::DeckMeta;
        let entry = |id: &str| {
            let meta =
                DeckMeta { edhrec_url: Some(format!("https://edhrec.com/deckpreview/{id}")), ..Default::default() };
            let deck = Deck { id: id.into(), commanders: vec!["Alpha One".into()], meta, ..Default::default() };
            Entry {
                deck,
                score: Score { power: 6.0, bracket: edh_data::deck::Bracket(3), ..Default::default() },
                matches: Vec::new(),
            }
        };
        let decks = vec![entry("aaa"), entry("bbb")];
        let target = Target::new(edh_data::deck::BracketRange::new(2, 3), None);
        let ranking =
            rank(&decks.iter().map(|e| &e.score).collect::<Vec<_>>(), &target, RankMode::Fit, &Weights::default());
        let favorites = std::collections::HashSet::from(["bbb".to_string()]);
        let dir = tempfile::tempdir().unwrap();
        let input = ReportInput {
            title: "test",
            target: &target,
            mode: RankMode::Fit,
            decks: &decks,
            analyze: &|_| Analysis::default(),
            mana: &|_| None,
            ranking: &ranking,
            favorites: &favorites,
            limit: 10,
            format: ExportFormat::Plain,
            show_price: false,
            count_columns: &[],
        };
        let md = fs::read_to_string(write_report(dir.path(), &input).unwrap()).unwrap();
        let position = |id: &str| ranking.iter().position(|r| decks[r.index].deck.id == id).unwrap() + 1;
        let (fav, other) = (position("bbb"), position("aaa"));
        let heading = |n: usize| md.lines().find(|l| l.starts_with(&format!("## Deck {n} "))).unwrap().to_string();
        let row = |n: usize| md.lines().find(|l| l.starts_with(&format!("| [{n}](#deck-{n})"))).unwrap().to_string();
        assert!(heading(fav).ends_with('★') && row(fav).contains('★'), "the favorite should be starred:\n{md}");
        assert!(
            !heading(other).contains('★') && !row(other).contains('★'),
            "only the favorite should be starred:\n{md}"
        );
    }

    #[test]
    fn plain_export_is_proxy_friendly() {
        let mut d = parse_decklist("Commander\n1 Krenko, Mob Boss\nDeck\n10 Mountain\n1 Sol Ring\n", &[]);
        d.id = "abc/../x".into();
        assert_eq!(decklist_text(&d, ExportFormat::Plain), "1 Krenko, Mob Boss\n10 Mountain\n1 Sol Ring\n");
        assert!(decklist_text(&d, ExportFormat::Sectioned).starts_with("Commander\n1 Krenko, Mob Boss\n\nDeck\n"));
        assert_eq!(deck_filename(3, &d), "03-abcx.txt");
    }
}
