# Package search: widening the search across commanders (prototype, 2026-12-26)

The question: given a handful of cards (a "package", no commander), which commanders should
scout's search scan and fetch from, so it finds decks that play most of them, across as many
commanders as really build that way? See the TODO.md item "Find decks like a handful of cards".

## The simulation

The 190 commanders with stored decks in `all.sqlite` stand in for EDHREC; their decks are the
truth. The EDHREC pages are real (card pages for the package cards, commander pages).

- `prep.py`: stored decks → `stored.pkl` (card-id sets per commander; ~10 s, 50 MB).
- `gen.py`: 54 test packages → `packages.json`. Each: a random deck of a stored commander with
  150+ decks, 10 of its nonland cards that commander plays in 15–80% of decks and stored
  commanders play in under 8% on average; a deck matches with 5+ of them. A **home** is a
  commander with 3+ matching decks making up 5%+ of its decks. About half the packages have only
  the seed commander as a home, the rest 2–15.
- `sim.py`: the search as `plan.rs` runs it (scan 30, √eligible × pass rate / fetches, prior worth
  6 decks, widen by 5 when under a third are live), budget 60 fetches. Candidates from EDHREC
  card pages, kept to stored commanders.
- `orders*.py`, `est.py`, `rules.py`, `final.py`: candidate orders, estimates and fetch rules.
  `oracle.py`: the ceiling with true rates known. `bias.py`: where estimates miss.
  `robust.py`: other thresholds (4 or 6 of 10).

Run from a folder holding `stored.pkl` (from `prep.py`); card and commander pages are fetched
into `cardpages/` and `cmdpages/` (~500 + ~190 requests the first time, 80 MB).

## What came out (k = 5 of 10, 60 fetches, 2 seeds × 54 packages)

| Setup | New matching decks | Homes found | Other homes found |
|---|---|---|---|
| Card pages, `merge_candidates`' order, today's plan | 4.0 | 39% | 26% |
| Ordered by summed inclusion (+ cutoff bound) | 4.1 | 39% | 27% |
| + per-commander prior: P(≥k) from card-page inclusion (Poisson-binomial) | 12.2 | 53% | 33% |
| + unlisted cards' bound capped at 25% | 17.0 | 53% | 30% |
| + each commander's own page for exact inclusion | 19.1 | 56% | 33% |
| + fetch rule rate / (matches + 1) | 19.8 | 58% | 35% |
| + estimate^0.8 as the prior (**the prototype**) | 18.6 | 62% | 42% |
| Oracle: true rates, rate / (matches + 1) | 17.9 | 83% | 72% |

- Candidate order hardly matters among stored commanders (93–97% of homes are in the first 30
  either way); the plan's prior and fetch rule do. In reality a package's card pages name ~146
  commanders (median), only ~42 of them stored, so order matters more there than measured here.
- Card-page inclusions treated as independent overestimate badly (predicted 64% → 15% observed);
  with commanders' own pages they are close, reading low in the middle (1–5% → 5.7%,
  5–15% → 14.5%), hence the ^0.8.
- 23 of 144 homes can't be found from EDHREC data: their stored decks play the package 2–3× more
  than EDHREC's page says (Esika, Sisay, Arzakon, Narset…): stored from filtered searches, so the
  truth is inflated there, not the estimate wrong. Expect the real gap to the oracle to be smaller.
- Thompson sampling spreads further (45–47% other homes) but finds half the decks.
- Robust: 4 of 10: 7.9 → 23.1 decks, homes 40% → 58%; 6 of 10: 2.4 → 12.4 decks, 44% → 84%.
- With 10% of decks stored for half the commanders, judging them at scan (as today) does most of
  the work (other homes 75%); ordering candidates by them too adds 2 points.

Not checked: whether the new fetch rule (it drops √eligible) changes searches that don't use a
package (`equipment=10+`); keep today's rule for those unless measured.

## Live tests on commanders with no stored decks (2026-12-26)

Real EDHREC deck tables and decks, paced as edh-scout paces them (`live_io.py`; 1 s JSON, 2 s
deck pages). Each method scans 30 commanders and fetches 40 decks; decks per commander come in
the same seeded random order for every method, so they share the cache. "Today" is today's logic
given every card's page (`merge_candidates`' order, the overall prior, √eligible × rate /
fetches): more than today really does for a set of cards. Logs and results are in `live/`.

**Karolina packages** (`live_test.py`; theft, graveyard storm, foretell; 6+ cards; Karolina left
out): today 5 / 4 / 1 matching decks from 2 / 3 / 1 commanders; v1 19 / 18 / 10 from 5 / 9 / 3.

**Held-out set 1** (`live_heldout.py`): 8 commanders drawn with `Random(2026)` from EDHREC's past-two-years
top 100 without stored decks (`live/test_seeds.json`), protocol fixed before any result. Package:
10 nonland cards from the commander's page with 15–80% inclusion and synergy ≥ 0.15; 5+ match.

| | Matching decks | Commanders with a match | Seed found |
|---|---|---|---|
| Today | 21 | 10 | 4/8 |
| v1 | 92 | 24 | 8/8 |

v1's weakness on unseen packages: it can dig into one commander (Witherbloom: all 40 fetches).

**Tuning** (`tune.py`, simulation only): coordinate search over 10 knobs on half the packages,
split by seed commander (same seed's packages never on both sides); objective 0.5 × homes +
0.5 × other homes + decks/100. It moved three (`tuned.json`): prior worth 10 decks (was 6),
cards on neither page 3% (was 1%), estimate^0.65 (was 0.8). Validation: other homes 40% → 49%,
decks 15.2 → 12.1. Left alone: the unlisted cap, fetch-rule shape (b = 1, no √eligible term),
scan size, miss_after, expand_by, tie-break by size.

**Held-out set 2** (`live_v2.py`): 8 more commanders, `Random(2027)`, excluding set 1
(`live/test2_seeds.json`); today vs v1 vs tuned v2, all frozen beforehand.

| | Matching decks | Commanders with a match | Seed found |
|---|---|---|---|
| Today | 26 | 14 | 7/8 |
| v1 | 105 | 26 | 8/8 |
| v2 (tuned) | 90 | 26 | 8/8 |

v1 and v2 found the same commanders in every package; v2's extra spreading only cost decks. The
simulation's gain didn't transfer: keep v1. Across both held-out sets v1 found 4.2× the matching
decks of today's logic (197 vs 47), 2× the commanders (50 vs 24) and the seed every time (16/16
vs 11/16). Which commanders get found is decided by the candidates, not by how fetches are spread.

## Per-commander fetch cap (held-out set 3)

v1 can spend most of its budget on one commander, so: `cap.py`. **Hard cap**: at most 10
fetches per commander; the search widens once every commander is at its cap, and the cap lifts
only when nothing is left to widen to. **Soft cap**: past 10 fetches a commander is skipped only
while another one's rate is at least 10% of its own. In the simulation (all 54 packages) the
hard cap costs most of the decks (18.6 → 5.4) for +4 points of homes, since half the packages
have one home and the rest of the budget goes to commanders without matches; the soft cap is
v1 within a point or two.

Live (`live_cap.py`): 8 more commanders, `Random(2028)`, excluding sets 1 and 2
(`live/test3_seeds.json`), all three frozen before any result:

| | Matching decks | Commanders with a match | Seed found |
|---|---|---|---|
| v1 | 75 | 15 | 8/8 |
| v1 + hard cap 10 | 45 | 17 | 8/8 |
| v1 + soft cap 10 | 72 | 16 | 8/8 |

The hard cap's two extra commanders had 1 matching deck each (Zurgo, Thunder's Decree; Wyll);
for Henzie and Obeka it fetched from 25 and 22 commanders and found nothing past the seed.
When v1 digs into one commander, that is usually the only home. Keep v1 without a cap.

## Datasets for later work: `dataset.py`

`dataset.py` makes training and test sets the way the work above did, so later changes can be
tuned and judged the same way. Run `python3 dataset.py -h` for options.

- `dataset.py train --db all.sqlite --out datasets/train-NAME`: 60 packages from the deck
  database (as `gen.py`), each with its exact truth (matching deck ids per stored commander),
  homes, and a train/validation split by seed commander; every commander's deck ids
  (`decks.json`), so a simulator needs neither the database nor its later growth; snapshots of
  the EDHREC card and commander pages a search would read; homes flagged `suspect_homes` when the
  stored decks play the package 1.8×+ what EDHREC says (stored from filtered searches).
- `dataset.py test --db all.sqlite --out datasets/test-NAME [--seed N]`: 8 packages from
  commanders with no stored decks and 1,000+ on EDHREC, drawn from EDHREC's 32 colour-identity
  lists (~1,470 eligible now), with page snapshots. No truth: evaluate live (`live_v2.py` shows
  how). `datasets/ledger.json` lists every commander ever used in a test set and a draw never
  repeats one; it starts with the 24 of the live tests above. Use each test set for one decision.
- `dataset.py summary DIR`; `load_train(DIR)` / `load_test(DIR)` to read them.

Made so far: `datasets/train-2026-12-27` (60 packages, 26 train / 34 validation, 27 with 2+
homes, 19 of 163 homes suspect; checked against a recount from the database) and
`datasets/test-2026-12-27` (seed 2029: Ruric-Thar, Rivaz, Fumulus, Fire Lord Zuko, Yorvo,
Nick Fury, Shadrix Silverquill, Sidar Jabari; not yet used). Requests are cached in
`datasets/.cache` (~200 MB). Packages from a mono-coloured seed can lean on that colour's
staples (Ruric-Thar's: Birds of Paradise, Eternal Witness), since synergy is measured within the
colour; that is how the live sets were made too.
