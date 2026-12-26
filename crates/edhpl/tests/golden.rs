//! The Rust port must agree with the JavaScript transcription of the site (reference/), on the same
//! inputs, under every bracket system. Regenerate with the steps in this crate's README.

use std::collections::BTreeMap;

use edhpl::{Combo, ComboHit, DeckCard, Quirks, System, bracket, curve, power_level};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    file: String,
    cards: Vec<DeckCard>,
    combos: Vec<Combo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Golden {
    level: f64,
    score: f64,
    impact: f64,
    efficiency: f64,
    avg_cost: f64,
    curve_cmc: usize,
    lands: u32,
    nonlands: u32,
    brackets: BTreeMap<System, GoldenBracket>,
}

/// What the reference's `bracket2025` and `bracketDec2026` return; each fills in its own fields.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct GoldenBracket {
    bracket: u8,
    floor: u8,
    from_level: u8,
    turns: Vec<String>,
    turns_chainable: Vec<String>,
    denial: Vec<String>,
    denial_listed: Vec<String>,
    game_changers: Vec<String>,
    // 2025
    early: Vec<String>,
    late: Vec<String>,
    // December 2026
    turns_recurring: Vec<String>,
    copies: Vec<String>,
    recursion: Vec<String>,
    copy_count: usize,
    recur_count: usize,
    fast_mana: Vec<String>,
    combos: Vec<String>,
}

const TOLERANCE: f64 = 1e-9;

fn load() -> (Vec<Fixture>, BTreeMap<String, Golden>) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let decks = serde_json::from_str(&std::fs::read_to_string(format!("{dir}decks.json")).unwrap()).unwrap();
    let golden = serde_json::from_str(&std::fs::read_to_string(format!("{dir}golden.json")).unwrap()).unwrap();
    (decks, golden)
}

fn sorted(v: &[String]) -> Vec<String> {
    let mut v = v.to_vec();
    v.sort();
    v
}

fn ids(v: &[ComboHit]) -> Vec<String> {
    sorted(&v.iter().map(|h| h.id.clone()).collect::<Vec<_>>())
}

/// The reference keeps every copy/recursion match and a count; the port keeps the matches only
/// when they count.
fn counted(matches: &[String], count: usize) -> Vec<String> {
    if count > 0 {
        assert_eq!(matches.len(), count, "the site counts every match: {matches:?}");
        sorted(matches)
    } else {
        vec![]
    }
}

#[test]
fn power_level_matches_reference() {
    let (decks, golden) = load();
    assert!(decks.len() >= 6);
    for d in &decks {
        let g = &golden[&d.file];
        let pl = power_level(&d.cards, Quirks::SITE);
        for (what, got, want) in [
            ("level", pl.level, g.level),
            ("score", pl.score, g.score),
            ("impact", pl.impact, g.impact),
            ("efficiency", pl.efficiency, g.efficiency),
            ("avg_cmc", pl.avg_cmc, g.avg_cost),
        ] {
            assert!((got - want).abs() < TOLERANCE, "{}: {what} {got} != {want}", d.file);
        }
        assert_eq!((pl.curve_cmc, pl.lands, pl.nonlands), (g.curve_cmc, g.lands, g.nonlands), "{}", d.file);
    }
}

#[test]
fn bracket_matches_reference_under_every_system() {
    let (decks, golden) = load();
    for system in System::ALL {
        for d in &decks {
            let g = &golden[&d.file];
            let want = g.brackets.get(&system).unwrap_or_else(|| panic!("{}: no {system} golden", d.file));
            let at = format!("{} under {system}", d.file);
            let r = bracket(&d.cards, &d.combos, g.level, system, Quirks::SITE);
            assert_eq!(r.system, system);
            assert_eq!((r.bracket.0, r.floor.0, r.from_level.0), (want.bracket, want.floor, want.from_level), "{at}");
            assert_eq!(sorted(&r.extra_turns), sorted(&want.turns), "{at}: extra turns");
            assert_eq!(sorted(&r.extra_turns_chainable), sorted(&want.turns_chainable), "{at}: restricted turns");
            assert_eq!(sorted(&r.land_denial), sorted(&want.denial), "{at}: land denial");
            assert_eq!(sorted(&r.land_denial_listed), sorted(&want.denial_listed), "{at}: listed land denial");
            assert_eq!(sorted(&r.game_changers), sorted(&want.game_changers), "{at}: Game Changers");
            assert_eq!(ids(&r.early_combos), sorted(&want.early), "{at}: early combos");
            assert_eq!(ids(&r.late_combos), sorted(&want.late), "{at}: late combos");
            assert_eq!(ids(&r.combos), sorted(&want.combos), "{at}: combos");
            assert_eq!(sorted(&r.fast_mana), sorted(&want.fast_mana), "{at}: fast mana");
            assert_eq!(sorted(&r.extra_turns_recurring), sorted(&want.turns_recurring), "{at}: recurring turns");
            assert_eq!(sorted(&r.extra_turn_copies), counted(&want.copies, want.copy_count), "{at}: copies");
            assert_eq!(sorted(&r.extra_turn_recursion), counted(&want.recursion, want.recur_count), "{at}: recursion");
        }
    }
}

#[test]
fn fixture_covers_every_rule() {
    let (_, golden) = load();
    let any = |system: System, f: fn(&GoldenBracket) -> bool| golden.values().any(|g| f(&g.brackets[&system]));
    let old = System::Feb2026;
    assert!(any(old, |g| !g.early.is_empty()) && any(old, |g| !g.late.is_empty()), "2025: early and late combos");
    assert!(any(old, |g| !g.turns.is_empty()) && any(old, |g| !g.turns_chainable.is_empty()), "2025: extra turns");
    assert!(any(old, |g| !g.denial.is_empty()) && any(old, |g| g.game_changers.len() > 3), "2025: MLD, GCs");

    let new = System::Dec2026;
    // A deck where the rule is all that sets the floor, at the floor it sets.
    let only = |f: fn(&GoldenBracket) -> bool, floor: u8| {
        golden.values().any(|g| f(&g.brackets[&new]) && g.brackets[&new].floor == floor)
    };
    assert!(
        only(|g| g.game_changers.len() <= 3 && g.fast_mana.len() == 1, 4),
        "December 2026: a fast-mana Game Changer in an otherwise bracket 3 deck"
    );
    assert!(any(new, |g| g.fast_mana.len() > 3), "December 2026: four fast-mana Game Changers");
    assert!(any(new, |g| g.game_changers.len() > 6), "December 2026: seven Game Changers");
    assert!(only(|g| g.combos.len() == 1 && g.turns.is_empty() && g.game_changers.is_empty(), 4), "a single combo");
    assert!(only(|g| g.turns.len() == 2 && g.copy_count + g.recur_count == 0, 4), "two extra-turn cards");
    assert!(only(|g| g.turns.len() == 1 && g.copy_count > 1, 4), "an extra turn copied twice");
    assert!(only(|g| g.turns.len() == 1 && g.recur_count > 1, 4), "an extra turn recurred twice");
    assert!(only(|g| g.turns.len() == 1 && g.copy_count + g.recur_count == 1, 1), "one incidental copy");
    assert!(any(new, |g| !g.recursion.is_empty() && g.recur_count == 0), "recursion not counted (quirk)");
    assert!(only(|g| g.turns.is_empty() && !g.turns_chainable.is_empty(), 4), "a restricted card");
    assert!(only(|g| g.denial.is_empty() && !g.denial_listed.is_empty(), 5), "listed land denial");
    assert!(any(new, |g| !g.denial.is_empty()), "land denial by text");
}

#[test]
fn curve_matches_reference() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/curve_golden.json");
    let cases: Vec<(String, f64, f64)> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for (name, value, want) in cases {
        let got = match name.as_str() {
            "price" => curve(value, &edhpl::PRICE_CURVE, 1.0 + edhpl::FAVOR_PRICE, Quirks::SITE),
            "pop" => curve(value, &edhpl::POP_CURVE, 1.0 - edhpl::FAVOR_PRICE, Quirks::SITE),
            "power" => curve(value, &edhpl::POWER_CURVE, 1.0, Quirks::SITE),
            other => panic!("unknown curve {other}"),
        };
        assert!((got - want).abs() < TOLERANCE, "{name}({value}) = {got}, want {want}");
    }
}
