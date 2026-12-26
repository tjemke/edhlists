# edhpl

A Rust port of [EDHPowerLevel](https://edhpowerlevel.com)'s scoring: the 0–10 **power level**, the
**Commander bracket** (rules floor + power-implied bracket), and the prefilled link back to the site.
The site has no API; its scoring is client-side JavaScript, so this crate reimplements it.

Pure computation, no I/O. Inputs use the site's own shapes (`DeckCard`, `Combo`), so the JavaScript
reference and the Rust tests read the very same fixture.

Ported from bundle `main-CpuLeVuN.js` (the site's December 17/18, 2026 update for WotC's
[Commander Brackets Beta Update of December 14, 2026](https://magic.wizards.com/en/news/announcements/commander-brackets-beta-update-december-14-2026)),
checked 2026-12-26. The bracket rules from before it, bundle `main-C1lbqCDd.js` (checked
2026-11-06), stay available: `bracket(cards, combos, level, system)` takes an
`edh_brackets::System`.

## What the site computes

- **Power level.** Each card's impact = price-curve position (×1.25) + popularity-curve position
  from its EDHREC rank (×0.75), with per-card overrides (`data/overrides.json`), reserved-list
  discount, lands at 60%, basics at a flat 2. The total is scaled by an efficiency factor (average
  cmc blended with the cmc by which 65% of the coloured impact lands) and read off a power curve.
- **Bracket.** `max(rules floor, ceil(curve(level, bracketCurve)))`, where `bracketCurve` is
  `[0, 4.7, 6.7, 7.7, 9.25, 10]` — so B2 ≈ (4.7, 6.7], B3 ≈ (6.7, 7.7]. The curve is the same
  under both systems; the rules floor is not:
  - **`System::Dec2026`** (`main-CpuLeVuN.js`). Extra turns: one card is fine in any bracket, two
    are B4. Effects that copy a spell (with any extra-turn card in the deck) or recur a card from
    the graveyard (only with one of the four `recuringExtraTurns` cards, Time Warp and the like)
    each add an extra turn beyond the first, which is "incidental"; a restricted list (`extraTurns`,
    "multiple use" cards like Nexus of Fate) is B4. Mass land denial (regex or list) is B5. Game
    Changers: more than 3 → B4, more than 6 → B5. Fast-mana Game Changers (the card's
    `gamechanger` is the string `"fastmana"`): any → B4, more than 3 → B5. Any Commander
    Spellbook 2-card combo → B4; the early/late split is gone. Which combos count changed a
    little too: feature 249 joined the features that don't make a combo count on their own, a
    combo whose prerequisites need creatures that "can tap to produce" mana no longer counts, and
    the Walking Ballista prerequisite no longer adds 4 mana (moot now that mana isn't compared).
  - **`System::Feb2026`** (`main-C1lbqCDd.js`). Extra-turn cards (and a "chainable" list), mass
    land denial (regex + list), Game Changers (more than 3 → B4), and 2-card combos: *early*
    (≤ 7 mana including battlefield pieces → B4) or *late* (→ B3).

  The site's `gamechanger` field is `false`, `true` or, since December 2026, the card's Scryfall
  `game_changer_category` (`GameChanger` here); either system counts any truthy value as a Game
  Changer.

Not the site's: `PowerLevel::with_lands_at(per_land)` is the level with each land (MDFCs aside)
worth `per_land` impact instead of its own, which edh-scout shows as `Power*` with the commander's
average land. Lands don't enter the efficiency factor, so it only changes the impact.

Prices matter: the site prices a card at its **cheapest printing**. `edh-data` builds the card DB
from Scryfall's `default_cards` bulk for exactly that reason; with it, per-card impacts match the
site to within day-to-day price drift (checked against two live decks: 6.1 vs 6.01, 6.0 vs 6.00).

Quirks reproduced on purpose (marked "quirk" in the code): the curve scales only the stop index by
`step`; a value exactly on the last stop returns 0; a power level of exactly 10 maps to "bracket 0";
a combo needing any Spellbook template never counts as a 2-card combo; the land-denial regex counts
taxes ("noncreature spells cost {1} more to cast") and anchors `^` to the start of a face's text;
the tutor rule is defined but never fed matches; every rule, lists and Game Changers included, only
looks at cards that have oracle text. December 2026 adds: recursion counts only alongside a
`recuringExtraTurns` card while copies count alongside any extra-turn card; the copy regex takes
magecraft ("whenever you cast or copy an instant or sorcery spell") for copying; copies and
recursion only add once there is an extra-turn card, and only past the first (`+ copies +
recursion - 1` when the sum is over 1); the restricted list spells "Magistrates Scepter" without
its apostrophe, so it never matches; Teferi, Master of Time ("take two extra turns") escapes the
turns regex but not the restricted list.

`power_level` and `bracket` repeat all of them. `power_level_with` and `bracket_with` take a
`Quirks` saying which to repeat: `Quirks::SITE` (all), `Quirks::NONE`, or `Quirks::EDH_SCOUT`,
what edh-scout uses. Measured on 24.7k stored decks under the December 2026 brackets:

| Quirk (`Quirks` field) | Decks moved if put right | edh-scout |
|---|---|---|
| power 10 maps to no bracket (`top_power`) | 15, B4→B5 | puts right |
| taxes are land denial (`denial_taxes`) | 14, B5→B3/B4 (EDHREC agrees with the fix in 9) | puts right |
| magecraft copies spells (`copy_triggers`) | 11, B4→B2/B3 (EDHREC agrees in 8) | puts right |
| "Magistrates Scepter" (`scepter`) | 1, B3→B4 | puts right |
| exactly on the last stop scores 0 (`last_stop`) | 0 | puts right |
| step scales only the stop index (`curve_steps`) | 246 (power ±0.02 on average, up to 0.42), mostly down (149 across B2–3) | puts right: a card's price impact no longer jumps at each price stop, nor its popularity impact drop at each rank stop; the site's bracket thresholds are kept as they are |
| template combos never count (`template_combos`) | 23 to B4 (EDHREC sides with the site in 9, with neither in 14) | puts right, as the code means it: a template is a piece like a card, and template 28 (the site's `requirements`) keeps a combo out |
| recursion only with four cards (`recursion_list`) | 11 to B4 when any extra-turn card counts (EDHREC sides with the site in 7) | keeps: looks deliberate, but short (see TODO.md) |

Together, edh-scout's choices move 311 decks (EDHREC sides with edh-scout in 145, with the site in
33). Fixing only the `^` anchor of the land-denial regex would make Thalia, Guardian of Thraben and
Grand Arbiter Augustin IV mass land denial (74 decks to B5), so the taxes go instead. The remaining
quirks change no deck: no listed card lacks oracle text, Teferi is restricted anyway, Wizards
dropped the tutor rule in October 2025, and no deck scores power 0.

The per-bracket limits (how many Game Changers, fast-mana Game Changers, extra turns, combos; where
mass land denial is allowed) come from Wizards' rules as `edh-brackets` writes them down
(`System::rules`), not from a copy here. What stays here is the site's own: its regexes and card
lists, and its reading of 2025's "no chained extra turns" as up to 2 extra-turn cards in bracket 2
and 3 in bracket 3. A test pins the limits to the numbers in the site's code, so a change to
`edh-brackets` that the site doesn't share shows up there and in the goldens.

The December 2026 regexes need care in Rust: they gained the `i` flag (moot, the text is lowercased
first), the copy regex has a lookahead (`(?!.*that targets)`) the regex crate lacks, so that
alternative is hand-written, and JavaScript's `.` and `\b` are spelled out (`.` stops at `\r`,
U+2028 and U+2029 too; `\b` is ASCII-only).

## Verifying the port

`reference/edhpl_reference.js` is the site's code transcribed from the bundle (everything between
the "verbatim" markers is copied as-is). `tests/golden.rs` checks the Rust against its output:

```sh
# rebuild the fixture from today's card/combo data (needs a synced cache), then the goldens
cargo run -p edh-scout --example build_edhpl_fixture
node crates/edhpl/reference/edhpl_reference.js crates/edhpl/tests/data/decks.json \
    > crates/edhpl/tests/data/golden.json
node crates/edhpl/reference/build_curve_fixture.js
cargo test -p edhpl
```

`tests/data/golden.json` holds each deck's power level and, under `brackets`, its bracket under each
system, keyed by the system's id (`2026-02-09`, `2026-12-14`). `tests/data/decks/*.txt` are the
input decklists; `bracket_bait.txt` exercises every 2025 rule, and the `bracket_bait_*.txt` decks
each isolate one December 2026 rule at the floor it sets (`fixture_covers_every_rule` checks they
still do). The fixture keeps Scryfall's Game Changer categories, so it needs card data synced since
Scryfall started carrying them.

## Re-deriving after an upstream change

1. Fetch `https://edhpowerlevel.com`, note the `main-*.js` bundles it loads. If `main-CpuLeVuN.js`
   is still there, nothing changed (bundle names are content hashes). Its changelog
   (`/changelog.html`) says what changed in words. Superseded bundles drop off the site, but the
   Wayback Machine keeps them (`https://web.archive.org/web/2026id_/https://edhpowerlevel.com/js/<bundle>`).
2. In the new bundle, search for `efficiencyLimits` (the `factors` object: every curve and
   constant, including `bracketCurve`), `U.impact=(` (per-card scoring), `cmcImpactTotalR`
   (aggregation), `bracketHelper` (bracket rules and their maxes), `cardLists:` (the restricted,
   recurring and land-denial lists, in the initial state), `gameChangerFastMana` (the fast-mana
   rule and how `gamechanger` strings are read) and `producers:` (the combo feature filter and
   prerequisites). The override table is the array of `{name:"Arid Mesa",producer:…}` entries
   (`Sa` in `main-CpuLeVuN.js`, `Ba` before). Diffing the old and new bundles with short
   identifiers masked finds all of these at once.
3. Update `reference/edhpl_reference.js` and `data/overrides.json`, then the Rust, then regenerate
   the goldens as above. If the bracket rules changed in a way that matters (WotC published a new
   system), add the new rules as a new `System` in `edh-brackets` and keep the old function next to
   the new one, here and in the reference.
