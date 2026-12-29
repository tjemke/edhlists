# TODO

Possible next steps for edh-scout. An item that has been started says what's done so far.

The mana goldfish keeps its own list: `crates/edh-goldfish/TODO.md`.

## Worth doing

- [ ] **Make scrolling the decklist findable where it shows.** J/K and Ctrl-d/u scroll it
  (`tui.rs` ~440), but "J/K scroll" has the lowest priority in `footer_keys` and is the first
  hint dropped below 180 columns; the decklist's border hint ("c pick cards · ⏎ details") doesn't
  mention it, and PageDown moves the deck selection instead. Put "J/K scroll" in the decklist's
  border hint, let PageUp/PageDown scroll the decklist while it's open, and at narrow widths repeat
  a section's heading where a column starts mid-section (the newspaper layout, `tui.rs` ~1100).
  In the blind rating baseline of 0.4.4 (`.claude/workflows/tui-blind-rating/reports/2026-12-29-baseline-0.4.4.md`), 3 testers in 3 scenarios (one commander at 120×40, the favorites view, portrait 90×50)
  rated the decklist 3–4 and task ease 5–6 over it; the portrait tester gave up. `tui.rs`;
  *small.*
- [ ] **Open on the top deck: the cursor follows row 1 until the user moves it.** `rerank` keeps
  the cursor on the deck it was on (`tui.rs` ~212), so while stored decks arrive one by one
  (`Fetcher::spawn_stored`) the favorites view opens on whichever was scored first (reproduced 3
  times: "▶ ★ 4 … Teval", fit 69%), and a new search from picks keeps the deck it was on, deep in
  the list (#1111, #5032, #7074). Starring counts as moving it. the blind rating baseline of 0.4.4 (`.claude/workflows/tui-blind-rating/reports/2026-12-29-baseline-0.4.4.md`): favorites view (task ease
  6) and both package-across testers (deck list 6). `tui.rs`, `main.rs` (Handover); *small.*
- [ ] **A ranking by strength alone, and say "fits first".** Every ranking puts decks in the
  target first (`rank.rs` ~238), so under `rank: power` row 2975 is power 1.8 and row 2976 is
  10+; nothing on screen says so, and there is no divider between the groups. Add a step to the
  `r` cycle (or to `f`) that ignores the target, label the others "fits first", and mark where
  the fitting decks end. Mind the header at 90 columns (`rank: combined` already pushes the title
  out there). The ranking tester in the blind rating baseline of 0.4.4 (`.claude/workflows/tui-blind-rating/reports/2026-12-29-baseline-0.4.4.md`) (task ease 5). `rank.rs`, `tui.rs`; *small to medium.*
- [ ] **Esc on the details doesn't quit.** It quits without asking (`tui.rs` ~433); one tester
  lost their session. Make esc go back (decklist → details → nothing) and leave quitting to `q`.
  the blind rating baseline of 0.4.4 (`.claude/workflows/tui-blind-rating/reports/2026-12-29-baseline-0.4.4.md`), one commander 120×40. `tui.rs`; *small.*
- [ ] **Say why a deck ranks above an equal one, and fix Power\*'s sign.** Ties on fit are broken
  by salt, friendlier first (`rank.rs` ~238), and the details never say so ("fit 100%" on both
  #1 and #2). The Power\* line prints Power − Power\* ("Power\* 6.7 its own mana base -0.5",
  `view.rs` ~236), which reads as if Power\* were lowered. Both one-commander testers in the blind rating baseline of 0.4.4 (`.claude/workflows/tui-blind-rating/reports/2026-12-29-baseline-0.4.4.md`).
  `view.rs`; *small.*

- [ ] **Go back to the search before, from a search started by picking cards.** `⏎` in picking
  (`tui/pick.rs`) closes the browser and `run_scout` (`main.rs`) starts the next search; quitting
  that one ends the program, and the search before it is gone (only a failed search goes back). Keep
  the previous `ScoutArgs` on a stack in `run_scout` and give the browser a key (`backspace`?) that
  closes it asking for the one before; its decks are stored, so it reopens at once. Both blind
  usability testers (2026-12-28) asked whether `esc` would undo the search. *Small.*
- [ ] **Say a single named card in words in the details too.** The header says a list of card
  names in words (`filters::names_phrase`), but the detail line and the decklist's border still
  show a one-card filter's label as typed (`cards 1 !"Jegantha, the Wellspring"`): `matched_lines`
  in `view.rs`. *Small.*

- [ ] **Follow the next Commander Brackets check-ins** (Wizards named 2027-03-08, 06-21, 10-04 and
  12-13). A change to the rules is a new `System` in `crates/edh-brackets` (names, `Rules`,
  revisions; freeze the outgoing Game Changers list as `GAME_CHANGERS_FEB_2026` is) plus
  EDHPowerLevel's port of it in `edhpl` (a `SiteLists` in `bracket.rs`, and any check the site
  adds in `bracket`); a Game Changers-only change is a new `Revision` and nothing
  else, since the list comes from Scryfall. Bump `TABLE_BRACKETS`/`COMBO_VOTE_BRACKETS` in
  `edhrec.rs` when EDHREC moves its table or its combo votes (the votes were still cast under the
  2025 brackets on 2026-12-26). *Small each time, plus the port.*
- [ ] **Re-check Commander Spellbook once its bracket verdicts ship** (backend PR #1341, open on
  2026-12-26): the dump is expected to drop `bracketTag` for `bracket` (read already, shown as
  `[B4+]`), and per-bracket `bracketVerdicts`/`bracketReasons` would only come from
  `GET /variants/{id}`. Check the real dump shape in `combos.rs` and whether `judgement_call`
  verdicts are worth showing. *Small.*
- [ ] **`Power*` in `check` against something other than a precon's own lands.** `check` opens the
  deck database only for EDHREC deck links (`run_check` in `main.rs`), so a pasted list, file or
  precon link always goes by EDHREC's average deck under `auto`, however many of the commander's
  decks are stored. For commanders with a recent precon the average deck's lands are mostly the
  precon's: measured 2026-12-27 on the 89 commanders with 100+ decks in a 207k-deck database, 11
  of 19 precon commanders' average decks share 80–97% of their lands with the precon (Jace,
  Multiverse Architect 97%, Dogmeat 97%, Cloud 94%), so a pasted precon's `Power*` is its power.
  Old precon commanders (Atraxa, Esika, The Ur-Dragon, Edgar Markov) are at 29–50%: their average
  decks moved on. Without a precon the average deck isn't anyone's list, but it isn't the stored
  decks either: across 70 commanders it moves `Power*` by 0.08 on average (20 over 0.1, Vivi 0.21,
  Tom Bombadil 0.16, Jodah 0.42 on 121 decks), nearly always upward (57 of 70), since its lands
  are the most played ones. Options: open the store in `check` for any list and use stored decks
  under `auto`; with too few stored, skip the average deck when it is mostly a precon of the
  commander (`PreconDb` has the land lists) and fall back to the colour's precons or a note. Touches
  `main.rs` (`run_check`), `scout.rs` (`Scorer::land_base`). `--lands expensive` (0.4.3) already
  sidesteps it for anyone who prices against an expensive mana base. *Small–medium.*
- [ ] **Change filters live in the browser.** Keep every fetched deck in the pool (today
  `Pool::add` in `scout.rs` drops decks that fail a card filter) and let a key add, edit or remove
  a `-T` filter without new requests; a toggle shows failing decks dimmed. The commander picker
  (`picker.rs`) already has typing-and-narrowing code to reuse. Fetching keeps the order it started
  with. *Value high, cost medium–large.*
- [ ] **Rank by a filter's count.** An extra `r` mode in `rank.rs`: most equipment first, decks in
  the target still first; left out of the cycle when there are no card filters. *Small.*
- [ ] **Don't let a one-card filter flatten the fetch order.** `select` (`select.rs`) orders each
  tier by `likelihood`, the *minimum* over the filters' `Prior::score`, in tenths. A single-card
  filter (`name:aetherspark=1`) scores ~0.01 on every deck (one card's Zipf weight over the whole
  artifact column), so the minimum floors to 0 everywhere and the other filters' ordering
  (`equipment=10+`, which tracks the artifact count) is thrown away. Combine the scores so a
  filter that is flat across decks doesn't hide one that isn't: rank by the product of
  per-filter pass estimates, or leave out filters whose score barely varies within the table.
  Seen with `scout -T planeswalkers=15+ -T equipment=10+ -T name:aetherspark=1`. *Small.*
- [ ] **Keep a commander's favorites past the deck-table checks.** A favorite only shows up in
  `scout` while `select` (`select.rs`) still finds it eligible, and some of that isn't up to the
  user: the salt ceiling is recalibrated from the deck table on every run, the duplicate check
  keeps whichever copy EDHREC lists first, and owners delete decks. Pass the favorite ids to
  `select` and exempt them from the ceiling and the duplicate check (not from the user's own
  `--max-salt`, `-t`, `-T`, …); a deck EDHREC no longer lists could come from the deck database
  by slug in `start_single` (`main.rs`). `edh-scout favorites` covers it meanwhile. *Small–medium.*

- [ ] **Pick and weight commanders by their expected count** when searching across commanders.
  A commander page's inclusion rates give each commander's expected count of a filter's cards
  (sum over listed matching cards); use it to (1) weight the fetch budget by √eligible × P(pass)
  instead of √eligible, (2) update P(pass) from fetched decks (Beta prior worth ~6 decks; this
  folds in "learn each commander's match rate"; done in `plan.rs`, starting from every
  commander's observed rate instead of a page's estimate), and (3) widen the candidates when the
  outlook is poor (done for the candidates past `--commanders`, 5 at a time; not yet with new
  sources): matching cards that separate high- from low-fit commanders (Game Changers and >30%
  staples left out) → their EDHREC card pages (`cards/<slug>.json`: top 24 + 5 new commanders
  with inclusion) → those commanders' pages → keep the good ones. Use the target brackets' pages
  (`commanders/<slug>/bracket-2.json`, `bracket-3.json`: since 2026-12-14 by EDHREC's own
  estimate under the new brackets; the old `core.json`/`upgraded.json` still answer but are frozen
  at 2026-12-14 and count declared decks only) where possible.
  Measured for `otag:ramp=25+`: the estimate is within ±1.3 of the real mean on 24.4k stored
  decks (Captain America, Cloud, Vivi); the 29 Ramp-theme commanders range from 10.8 to 29.4
  expected, but √eligible gave the most fetches to The Ur-Dragon, Teval, Pantlaza (~15); 8 seed
  cards found 148 commanders, of the top 25 new ones 8 expect 24+ (theme list: 5 of 29), e.g.
  Kozilek the Great Distortion 30.8, Ulalek 25.1 (28k decks); Kinnan drops from 24.0 (all decks)
  to 19.8/19.0 on its B3/B2 pages. A rough model gives ~2× the matches from the same 60
  fetches. Nothing in it is ramp-specific (only `CompiledFilter`'s matching cards); checked on
  12 filters × Captain America, Cloud, Vivi (24.4k stored decks): the raw estimate runs ~18% low
  (pages list 70–88% of the matching cards decks play), and dividing by the page's overall
  coverage (listed inclusion over an average deck's nonbasic cards, 82–87%) leaves 10% error,
  −2% bias. Spread within a commander ≈ max(√mean, 0.3·mean) (real/predicted median 0.99, 22 of
  33 within ±33%); wider for price filters (2–2.6×) and off-theme cards, narrower on-theme, so
  learn it from decks seen. Breaks for cards run in multiples (inclusion counts presence:
  `t:basic` estimated 2–3, real 11–20) and leans high for bracket-skewed ones (`usd>=10` on
  Vivi: 15.6 vs 7.3; bracket pages). Fit the settings from stored decks at the start of each
  search (no requests): a random-effects split of page error against deck noise over 30
  commanders says a commander's own decks outweigh its page after ~2 (price), 3.8 (ramp), 5.9
  (equipment) up to 59 (draw) decks, and the share of variation that comes from the commander
  (27% for draw and wipes, ~78% for equipment and auras) says whether expanding can help. A ridge
  model of count from the deck-table row, anchored on `Prior`, matches or beats `Prior` from ~50
  of a commander's decks (rank correlation with all decks: ramp 0.27→0.38, draw 0.12→0.36, price
  −0.07→0.92); correct for earlier searches' fetch order with it. In simulation, learning from
  counts only beats v1's pass/fail where pages are unreliable (+4% at doubled page error, 300
  decks). Touches `edhrec.rs` (card pages, bracket pages), `filters.rs` (expected count,
  seed cards), `scout.rs` `search` (score → scan → fetch with re-weighting and expansion; needs
  the filters on the fetch thread, see below), `main.rs` `start_search`. *Medium–large.*
  Done meanwhile: a filter for one card (`name:aetherspark=1`) adds the commanders on that card's
  page (`edhrec::card_commanders`, `filters::merge_candidates`), sharing the `--commanders` slots
  with the themes. What's still missing for it: the card page gives each commander's inclusion
  (`num_decks`/`potential_decks`; Blor 17%, Cloud 10%, Tam 5%, Atraxa 3%), which could weight the
  fetch budget, and it ranks by decks with the card, so smaller commanders that play it often
  are left off (Carth: 460 of 4,156 decks, 11%, below the 594 cutoff). With
  `-T planeswalkers=15+ -T equipment=10+ -T name:aetherspark=1` the 30 slots went to 24 card-page
  commanders, most with no 15-walker decks; Bolas, Carth, Jace and Chandra now wait in reserve
  and are scanned once the search widens.

## Maybe

- [ ] **Smaller findings of the blind rating baseline of 0.4.4 (`.claude/workflows/tui-blind-rating/reports/2026-12-29-baseline-0.4.4.md`)**, one tester each unless said:
  - the Package column caps at 34 columns (`(body.width/6).clamp(22, 34)`, `tui.rs` ~578), so
    names are cut even at 230 ("Thorin, King of Duri… ◂ 4343") while the details have room: let
    it grow towards its longest name above some width, in picking only;
  - its counts and order shift while a search scans, with only the spinner to say they're
    partial: say "so far" until the search is done (`tui/pick.rs` `matching`);
  - a dropped pick vanishes without a way back: say how to add it again in the status line
    (`tui/pick.rs` ~505);
  - "tab picks more from the deck" lands on the list of decks first (both package-across
    testers): land on the decklist (`tui/pick.rs` `pick_panes`);
  - "Decks play" in the column looks like a field the cursor can't reach;
  - the export path is shown relative to the working directory (both one-commander testers):
    show it absolute (`tui.rs` ~499);
  - favorites renumber `#`; the footer keeps saying "F ★ only" while it's on; a favorite pinned
    at #1 under `rank: power` isn't explained (say "★ first" in the header's rank);
  - the header's counts are jargon ("8943 on EDHREC, 7811 eligible, 5479 reused, 4544 didn't
    match"); "mixed" never says commanders are spread out; "⏎ list/details" is ambiguous;
  - no legend for the list's columns (a `?` key): already asked for by earlier testers;
  - decks far below the power band count as fitting (`Target::fits` checks the bracket only,
    `rank.rs` ~153): decide whether that's meant.
  `tui.rs`, `tui/pick.rs`, `view.rs`, `rank.rs`; each *small*.

- [ ] **Offline, a one-commander search whose deck table isn't cached could still start** with the
  commander's stored decks, rather than going back to the search before (`couldn't start that
  search: EDHREC deck table … offline and not cached`). Picking a commander from the Package column
  offline hits it for any commander never searched online. `crates/edh-scout/src/main.rs`
  (start_search), `scout.rs`; small to medium.

- [ ] **Keep the browser quick with 100,000 decks and more.** With the 130,000 decks a staples
  package finds in a 207,000-deck database (`StoredLookup`, `scout.rs`), a key takes ~140-170 ms to
  show while decks stream in, and the process holds ~1.7 GB. Likely rebuilding `visible` and the
  ranking on every batch (`App::rerank`, `tui.rs`); rank less often while a stream is heavy, or
  keep the ranking incremental. *Medium.*
- [ ] **The cursor drifts while decks stream in.** It stays on its deck while the ranking changes,
  so after `Home` with a stream under way it sits at #915 a moment later; two blind testers noticed
  it moving. Maybe keep the top row selected while the cursor hasn't moved since the list opened.
  `tui.rs` (`rerank`, `reselect`). *Small.*
- [ ] **Look up a single commander's stored decks for a package too.** `StoredLookup` only runs
  across commanders; one commander's search shows the stored decks its EDHREC deck table still
  lists, not those it has dropped. `main.rs` (`start_single`), `scout.rs`. *Small.*
- [ ] **Index the deck database by card, for the stored-deck lookup.** `DeckDb::with_cards`
  (`edh-store/src/lib.rs`) runs `instr()` over every stored decklist: 1.4 s for three cards in the
  207,000-deck `all.sqlite` (warm), three patterns per card, so a ten-card package takes a few
  seconds. Measured when the lookup was built: an index of cards answered in 35-100 ms, but took
  25 s to build and added 578 MB (+59%), and loading the matching decks costs as much as the scan
  (0.77 s for 31,937), so the index alone halves the wait at best. Since the lookup runs on its own
  thread and read connection beside the search, it holds nothing up; only how soon the stored
  decks show. A `SCHEMA` bump (a migration that reads every deck once), so 0.MINOR. *Medium.*
- [ ] **Keep EDHREC's table bracket with each stored deck**, so the stored-deck lookup can apply a
  search's bracket limits as the table does (it can't now; the ranking marks fits instead). A new
  column in `edh-store`'s `deck` table: a `SCHEMA` bump, so 0.MINOR. *Small-medium.*

- [ ] **Keep the commander a card search started from among the picker's choices.** Across
  commanders, the Package column offers only the selected deck's commander (`commander_options` in
  `tui/pick.rs`), so after searching Jodah's cards for any commander, "only Jodah" is gone. Pass
  the commanders of the search before through `tui::Settings` and list them too. The fifth blind
  tester (2026-12-28) missed it. *Small.*
- [ ] **Jump to a decklist section by its first letter while picking** (`a` for Artifact): PgUp/PgDn
  step through sections in order, two or three presses to the artifacts. Letters clash with `q`,
  `c` and the vim keys picking takes, so maybe only with a prefix, or typing to filter card names
  (the commander picker's narrowing, `picker.rs`). *Small–medium.*

- [ ] **A legend for the browser's columns and marks on `?`** (`Power*`, `Struct`, `Syn`, `▸`, `↑`
  after a bracket). The first blind usability tester (2026-12-28) couldn't tell them from the
  screen. A popup like the picker's count list (`tui/pick.rs`, `draw_asking`). *Small.*
- [ ] **Pick from another deck at narrow widths.** Under 100 columns, picking leaves out the list of
  decks (`tui.rs`, `draw`), so the cards come from the deck selected when picking started; `PgUp`/
  `PgDn` could still move between decks there. *Small.*

- [ ] **`Power*` against your own mana bases.** Two more `--lands` choices, besides `expensive`
  (EDHREC's expensive average deck, 0.4.3), which runs fetches and original duals (6–8 impact
  per land on 8 commanders, 2026-12-27) where a player may run shocks and triomes:
  - *Your own decks:* links or files in the config (`check` reads Archidekt, Moxfield and plain
    lists already), their average land, perhaps per number of colours. Nothing to design, and by
    definition the mana base the player runs. *Small–medium.*
  - *A designed base:* named cycles per colour identity (shocks for each pair, bikelands for the
    allied ones, triomes for each three), basics filling the rest. Impact per land, from
    `analysis::average_land`: basic 2.0, guildgate 3.2, bikeland 3.95, checkland 4.9, Command Tower
    4.7, shock 7.4, triome 8.4, fetch 9.6, original dual 11.4. Basics drag it down: shocks,
    bikelands, triomes and Command Tower over 36 lands come to 2.3 for two colours (below EDHREC's
    plain average deck, 3–4), 2.8 for three, 5.6 for five, so the template has to list every
    nonbasic the player runs. *Medium.*
  Either touches `analysis.rs` (`LandChoice`, `LandSource`), `scout.rs` (`Scorer::land_base`)
  and `config.rs`. Raising the average land by 1 raises a typical deck's `Power*` by about 0.28.

- [ ] **More inputs for `check`.** It reads text files, stdin, EDHREC deck, precon, average-deck
  and article links, and Archidekt deck and article-list links (`listed` in
  `crates/edh-scout/src/main.rs`; readers in `crates/edh-data/src/edhrec.rs` and `archidekt.rs`).
  Probed on 2026-12-27:
  - *Moxfield* (`moxfield.com/decks/<id>`): `api2.moxfield.com/v3/decks/all/<id>` answered a
    browser user agent, but Moxfield asks API clients for an approved user agent; ask them first
    rather than pose as a browser. *Small once allowed.*
  - *Archidekt snapshots and sandboxes* (`archidekt.com/snapshots/<id>`,
    `/playtester-v2/snapshot/<id>`, `/sandbox/<id>`): their ids aren't deck ids, and the API they
    load from wasn't found in the page chunks; needs a real link to work out. *Small.*
  - *File formats `parse_decklist` (`crates/edh-data/src/deck.rs`) doesn't read*: CSV exports
    (Moxfield, ManaBox, Deckbox), MTGO `.dek` and Cockatrice `.cod` XML. *Small each.*
  - Not worth it: MTGGoldfish and TappedOut answer with a Cloudflare challenge (403).
- [ ] **Say which cards fit a combo's generic piece**, not only how many (`(2 in deck)`): in the
  report or as a second line under the combo in the details (`view.rs`, `analysis.rs`'s
  `template_counts` already walks them). Most combos with a template have 1–3 such cards in a deck;
  a broad template (template 207, "creature castable with two or less mana", fits 5,056 cards) would
  need a cut-off. *Small.*
- [ ] **Treat Spellbook's popularity and EDHREC's combo votes with care for combos with a generic
  piece.** Spellbook fills `popularity` from EDHREC's `spellbook_counts.json`, where a combo with one
  named card is an error (`NOT_ENOUGH_CARDS`, the 7 such combos in December 2026, Stella Lee's
  `5534--28` among them) that Spellbook stores as 0 decks, and a combo with more is counted by its
  named cards only (Hullbreaker Horror + Sol Ring + a template: 387k decks). EDHREC's votes are
  matched by card names here too (`combo_key` in `analysis.rs`), so template variants with the same
  cards share one vote, and a one-card combo never has one. Nothing shows `popularity` yet; if it
  ever ranks or labels combos, read 0 on such a combo as unknown. *Small.*
- [ ] **Keep `B4↑` from squeezing the list below 41 columns.** The browser's bracket column grows
  to 3 cells only while a deck on screen moved since it was saved (`tui.rs`), so narrow terminals
  are fine otherwise; with such a deck in view at 40 columns, `Power*` is squeezed out. Drop the
  arrow or `Power*` first when short of room. *Small.*
- [ ] **`gc:`/`gamechanger:` category searches** in `edh-query`, as Scryfall has them
  (`-T gc:fastmana`); `Card::game_changer_category` already carries them. *Small.*
- [ ] **When edh-scout says EDHREC's brackets changed (EDHREC brackets).** `table_brackets_changed`
  and `combo_votes_changed` in `edh-data/src/edhrec.rs` note it once a run (`scout.rs`). If the
  deck table holds owners' declarations again, decide whether `select.rs` should treat them as
  before 0.4.0 (declared, most decks without one) and what system they're in (declared before or
  after December 14); if the combo votes moved to the new brackets, bump `COMBO_VOTE_BRACKETS`.
  Then re-measure as below. *Small–medium.*
- [ ] **Report EDHPowerLevel's misreads upstream.** Measured on 24.7k stored decks (December 2026
  brackets): power 10 in no bracket (15 decks), taxes as mass land denial (14), magecraft as spell
  copies (11), "Magistrates Scepter" (1), $100 exactly on the last price stop (0), template combos
  never counting (23), and the curve step scaling only the stop index (246). edh-scout puts all of
  them right (`Quirks::EDH_SCOUT` in `edhpl`); once the site fixes one, its golden data
  (`tests/data/golden.json`) follows. Needs the human: it's a message to the site's author. *Small.*
- [ ] **Recursion with more extra turns, conditional ones included.** EDHPowerLevel counts recursion
  only with Time Warp, Temporal Manipulation, Walk the Aeons or Capture of Jingzhou: exactly the
  unconditional extra-turn spells that neither exile themselves (Temporal Mastery, Part the
  Waterveil and Karn's Temporal Sundering do) nor lose you the game (Final Fortune, Last Chance),
  restricted ones aside. Wizards' December 2026 test is intent ("a single Time Warp in your deck
  that contains a lot of ways to recur instants and sorceries … is not fine"), which a conditional
  extra turn recurred on purpose meets too. Add to `RECURRING_EXTRA_TURNS` in
  `edhpl/src/bracket.rs`: Savor the Moment (159 stored decks; you skip that turn's untap step) and
  the conditional ones that stay in the graveyard: Stitch in Time (coin flip), Plea for Power (a
  vote), Temporal Extortion (any player may pay half their life), Seedtime (an opponent cast a
  blue spell), Notorious Throng (prowl). A new `Quirks` field, put right in `EDH_SCOUT`; measure
  first (counting recursion with every extra-turn card moved 11 decks, but that also counts the
  self-exiling ones). Ral Zarek needs nothing: Wizards and EDHREC both say he's fine on his own
  ("you're probably not pulling off that ultimate anyway"), and the turns regex counts him as an
  extra-turn card, so with a Time Warp he makes two. *Small.*
- [ ] **Mass land denial from Scryfall Tagger.** Wizards define mass land denial (destroy, exile
  or bounce lands, keep them tapped, or change what four or more lands per player make) and name
  five examples (Armageddon, Ruination, Sunder, Winter Orb, Blood Moon), but keep no list; the
  December 2026 update doesn't define it at all. EDHPowerLevel uses a regex plus its own list;
  Tagger's `otag:mass-land-denial` (111 cards, checked 2026-12-26) follows Wizards' definition: it
  has Worldslayer, Stasis, Static Orb and Ajani Vengeant, and leaves out the taxes (Thorn of
  Amethyst, Thalia) and three of the site's list (Tangle Wire, Trinisphere, Urza's Sylex). The
  tags are in the Tagger file `sync` already downloads (`tags.rs` keeps only roles today). Using it
  instead of the site's rule would be a bigger departure from the site; measure first. *Medium.*
- [ ] **Measure how EDHREC's deck-table brackets track ours.** On 2026-12-26 (24.4k stored decks:
  Captain America, Cloud, Vivi) EDHREC's estimate matched our Dec 2026 rules floor ~95% of the
  time once our floor B1 is read as its B2 (it never says B1), and only 0.8–2.8% of decks we put in
  B2–3 were placed outside by EDHREC, so `select` dropping them costs little. Worth re-measuring
  if EDHREC changes its detection or brings back owners' declarations; the throwaway program was
  an example joining `edhrec::deck_table` with stored decks scored under both systems. *Small.*

- [ ] **Rank by Power\*.** The `Power*` column (power with each land worth the commander's average
  land) shows how much a deck's mana base lifts its power, but the target band and fit still go by
  EDHPowerLevel's power, so a deck of cheap spells and premium lands still counts as B3. A
  `-p`-style option or a `r` mode that ranks and fits by `Power*` would find decks that are strong
  for their spells. Measured on 17,615 Tom Bombadil decks: the 85 with 4+ duals and 6+ fetches
  have median power 7.60 but 6.96 with Tom's average land, against 6.88 for the rest. Touches `rank.rs` (`Target`, `RankMode`), `main.rs`.
  *Small–medium.* Nobody has asked yet.

- [ ] **Duel Commander's own commander bans.** `is:duelcommander` takes Duel's legality from
  Scryfall, which doesn't carry Duel's separate list of cards banned as commander (Derevi, Edgar
  Markov, …: 27 of Scryfall's 3,697 differ). Only worth it if someone counts with it. Touches
  `edh-query/src/lib.rs`. *Small, but the list needs keeping up by hand.*

- [ ] **Put the hand-written `[default: …]` hints where clap puts its own.** In `--help` (the
  long form), clap prints a `default_value` in a paragraph of its own under the help text, while
  the hints written into doc comments (most of `scout`'s options since 0.3.8 moved their
  defaults into the config, and `--cache-dir`, `--state-dir`, `--config`) stay inline at the end of it; in `-h`
  both are inline. A blank line before a hint would drop it from `-h`, so this would take
  separate `help`/`long_help` strings per option (`crates/edh-scout/src/main.rs`). *Small*;
  cosmetic only.

- [ ] **Leave a deck that synergy barely sees out of the synergy percentile.** Since 0.3.15 the
  details say how many of a deck's nonland cards are on the commander's EDHREC page
  (`Synergy::listed`, `analysis.rs`), but the ranking still takes the average as it is: Grand
  Arbiter Augustin IV deck `WsFaOHEZG81j3vpcqtUclA` (4 of 64 listed) ranks as a deck at about 0%.
  Below some share listed, its synergy could count as unknown in `rank.rs`. *Small*; changes
  rankings, so pick the share from stored decks first.

- [ ] **Find decks like a handful of cards: "decks that play most of these".** Pick 5–15 cards (a
  package, no commander needed) and get decks across commanders ranked by how much of it they
  run. Since 0.4.2 the search part is in: a `-T` matching at most 20 cards (`-T '!"A" or !"B" or
  …=6+'`) loads every card's page and orders the candidates, gives each a prior and spreads the
  fetches as the prototype in `notes/package-search/` (v1) does (`package.rs`, `plan.rs`
  `FetchRule::PerMatch`). Live, the Karolina theft package (11 cards, 6+, 20 fetches) found 6
  matching decks from Gonti, Don Andres and Nathan Drake, the homes the notes expected. Still
  missing: (2) rank by overlap, rarer cards weighted up, instead of pass/fail; (3) search stored
  decks first (207k in `all.sqlite`), with no requests, before fetching; ordering candidates by
  their stored decks too added 2 points in the simulation; (4) a front end: an option taking
  names or a file, and/or marking cards in a deck's details, rather than a hand-typed `-T`.
  Touches `filters.rs`, `scout.rs` `search`, `main.rs`, the browser. *Medium*.

- [ ] **Let a `-T` be named: `-T '[theft] !"Bribery" or …=5+'`.** A long filter's column is headed
  `Q1`, `Q2`, …, and since 0.4.2 a header short of room names it that way too (`6+ Q2`), which says
  nothing about what it is. A name given with the filter would head its column and stand in for it
  in the header and the details; for a package, an option taking card names or a file (the package
  item above) could name it after the file. Touches `filters.rs` (`Filter::from_str`, `short_label`;
  check first that `[` means nothing to the search syntax), `main.rs` (`-T`'s help). *Small.*

- [ ] **Check the per-match fetch rule and package priors on mixed searches.** Measured on
  package-only searches; with another filter too (`-T name:aetherspark=1 -T equipment=10+`) the
  prior covers only the package, so it reads high, and `FetchRule::PerMatch` was never compared
  with `Spread` there. Searches without a package keep `Spread`. Also: under `PerMatch` a
  commander whose prior is high but whose decks all fail keeps getting fetches, since its rate
  falls only as 1/failures (`plan.rs` tests: priors 0.3 and 0.3, one failing, the failing one gets
  20 of 30); the live tests didn't show it costing much. Use `notes/package-search/dataset.py`'s
  test set (`datasets/test-2026-12-27`, unused) for one decision. *Small to measure.*

- [ ] **Score synergy against the deck's closest build, not only the commander's main page.** A
  commander with several real builds gets a split synergy: of Karolina Dean's 674 decks in
  `all.sqlite`, the 227 cast-from-exile decks (Prosper, Passionate Archaeologist, Faldorn) score
  0.16–0.19 with ~77 nonland cards listed, while the activated-ability, World Tree, transform-hero
  and graveyard builds score 0.02–0.04 with ~30 listed, at the same or higher power. EDHREC's theme
  pages (`/commanders/<slug>/<theme>.json`, the page's `tag_counts`) list those builds' cards;
  scoring against the best-matching of page and themes would tell "off-plan" from "another plan".
  Touches `edhrec.rs` (fetch theme pages), `analysis.rs` (synergy, `synergy_source` would hash
  them too), a `SCORER_VERSION` bump. *Medium*; check first that theme pages exist for small
  themes (Karolina's Gods theme has 1 deck).

- [ ] **Mark rough and poor goldfish numbers in the deck list too.** Only the details pane,
  `check` and the report show them; a `≈` after the power value would let the list be scanned
  for them, but the goldfish plays one deck at a time (about 0.1 s each), so the list would fill
  in as the cursor moves, or need every deck played in the background. *Small-medium.*

- [ ] **`check` finds no commander in edh-scout's own exported decklists.** The plain export writes
  the commander first with no section (what MPCFill and proxy printers take), so `check` on it
  leaves out everything that needs the commander (the goldfish's commander-by-T4, synergy, the
  colour identity) unless `--commander` is given, and says so only in a warning. `check` could take
  a first line that can lead a deck as the commander when nothing else names one, saying so
  (`parse_decklist` in `edh-data/src/deck.rs`, `run_check` in `main.rs`). *Small.*

- [ ] **Load the combo database in the background.** Since 0.3.15 the databases are parsed from a
  buffer and `check` on a local list takes ~0.33 s (was ~0.49–0.52 s), most of it still the two
  databases loading side by side (`ensure_databases` in `edh-data/src/sync.rs`). Only scoring needs
  the combos, so they could load while the rest starts. *Small; measure what's left first.*
- [ ] **Score each deck faster still.** Scoring takes ~150-180 µs a deck since combos are looked up
  under their rarest card (it was ~285-435 µs). `edhpl::bracket` lowercases and regex-matches every
  card's oracle text for every deck (~40 µs a deck); those results depend only on the card, so
  they could be worked out once per card per run. `analyze` also rebuilds the commander's
  combo-vote table for every deck (~11 µs). Touches `edhpl/src/bracket.rs` (keep the golden tests
  passing) and `analysis.rs`. *Small–medium; only if rescoring after a sync still feels slow.*
- [ ] **Parse deck pages faster.** `parse_deck_page` takes ~330 µs a page, most of it in
  `enclosing_object` (`edh-data/src/edhrec.rs`), which tries a JSON parse from every `{` up to
  20 KB before `"recs":[`. With the deck database it only runs once per fetched deck and in the
  one-time import of older pages (24,696 pages: 14 s on two threads). *Small; measure first.*

- [ ] **Count only stored decks that pass the card filters** towards a commander's share when
  fetching across commanders. Today `search` in `scout.rs` counts every stored eligible deck
  (`sel.cached.len()`), because the `-T` decklist filters live in `Pool`, not the background
  thread; a commander whose 40 stored decks mostly fail `equipment=10+` is held back as if it had
  40 matches. Needs the compiled filters (and the card database) on the fetch thread. *Small–medium.*
- [ ] **Softer mixing in the ranking.** `rank::mix` interleaves commanders strictly by weight, so a
  commander's best deck takes its turn even when it scores well below the next deck of a popular
  one (within the in-target block, so all are fits). A score-aware variant (e.g. only interleave
  among decks within some margin of the best remaining) may read better; see how it feels first.
  *Small.*

- [ ] **Tell portrait from landscape by pixels.** `PaneLayout::side_by_side` (`config.rs`) takes a
  cell as twice as tall as wide; a font far from 1:2 (or a non-square cell setting) can misjudge a
  near-square terminal. Crossterm's `terminal::window_size()` gives the pixel size where the
  terminal reports it (many report 0); use that when it's there. *Small; only if the guess is
  wrong in practice.*
- [ ] **`-T` for `edh-scout favorites`.** Decklist filters would just work (the pool applies
  them); EDHREC's own counts (`creatures=..5`) need the deck-table row, which isn't stored, so
  they'd be an error as in `check`, or counted from the type line. Touches `run_favorites` in
  `main.rs`. *Small.*
- [ ] **The last 0.5% of EDHREC's instant and sorcery counts.** Counted the way EDHREC files cards
  (`Card::primary_type`), 99.5% of 24,696 stored decks match EDHREC's instant and sorcery counts,
  and at least 99.9% for every other type. Find the cards behind the rest (split cards, adventures,
  something EDHREC files apart?) with the deck tables in the HTTP cache, as for The Aetherspark.
  Touches `edh-data/src/cards.rs`. *Small; only matters to the count columns and fetch order.*
- [ ] **Keep the favorites somewhere deleting the deck database can't reach.** They're a table in
  `decks.sqlite` (schema 3), the one file the README says can be deleted and rebuilt; deleting it
  now loses them. A plain `favorites.txt` of ids in the state dir would survive that and is easy
  to back up, at the cost of a second file to keep in step (two runs at once). Touches
  `edh-store/src/lib.rs` and the README's table. *Small.*

## The blind rating workflow

Its runs end with suggestions for the workflow and harness themselves (`workflow_suggestions`):
file the ones worth doing here, and tick them off once done. `.claude/workflows/tui-blind-rating.js`
and the harness beside it, `.claude/workflows/tui-blind-rating/`.

- [ ] **A scenario offline needs its pages cached.** The search across commanders by card type
  (`-T planeswalkers=10+`) can't start offline: EDHREC's most-built commanders aren't cached
  ("searching 0 commanders … no decks matched"). Fetch the pages its scenarios need once, online,
  into the cache the harness reads (a `prepare --online` step), or add a scenario for it that
  says it needs that. *Small.*
- [ ] **Two testers per scenario for the ones a change touches.** The baseline rests on one
  tester per scenario and size, so a score can be one tester's luck: how far two testers of the
  same build disagree isn't measured yet (the earlier package rounds each changed the build).
  `testers: 2` with `scenarios` for the touched ones; the report already says how many testers a
  claim rests on. *Small.*

## Considered, probably not

- Scryfall's `\smr` (a repeated mana symbol, `{G}{G}`) in `edh-query`'s `/regex/`: it needs a
  backreference, which the `regex` crate doesn't have, so it's an error. No Spellbook template uses
  it; `fancy-regex` could read it, at the cost of a second regex engine for one shorthand.
- `check` on a Moxfield or Archidekt link. Both have JSON APIs, but the deck database is keyed by
  EDHREC's urlhash and its `source` column holds EDHREC's deck object, so those decks would need
  ids and a reader of their own (`edh-store`, `edh-data/src/edhrec.rs`), and two more hosts to pace
  and list in the README. Exporting the list as text and checking the file gets the same score.
- The rest of the printing-level search keys (`a:`, `ft:`, `wm:`, `frame:`, `border:`, `cn:`,
  `new:`, `prints`, `is:foil`, `is:promo`, `atag:`, `lang:`, …). Sets, rarity, dates, reprints and
  Universes Beyond are in (`edh-data/src/printed.rs`); the rest describe the physical card, not
  anything a deck plays, and are an error that says so (`edh-query/src/lib.rs`). `atag:` would
  also need the 13 MB art-tag download, and languages the 2 GB `all-cards` one.
- Matching Scryfall exactly where its rules are its own: `pow>tou` compares any face's power with
  any face's toughness, `pt` only the front face's; its french vanilla and land-cycle lists are kept
  by hand. Here each face is compared on its own and land cycles are read from rules text. Measured
  against Scryfall's search on the 32,725 Commander-legal cards (2026-11-26): every other new key
  matches exactly or within 1–2 odd cards.

- **End-to-end tests for `scout` and `favorites`.** `run_scout`/`run_favorites` (`main.rs`) need
  the full card database and the network or its cache, so testing them means splitting them into
  testable pieces or keeping fixture databases. What they're built from is covered (pool, ranking,
  browser scenarios, plain table, report); what's left is wiring. *Medium.*

- **Counting `planeswalkers`, `artifacts`, … by type line, like `t:planeswalker`.** The bare words
  are EDHREC's counts, which the deck table answers for free before fetching; the type line counts
  more (both faces, every main type: artifact creatures, MDFC lands, adventures), which only the
  decklist can tell. On 297,811 deck-table rows, `planeswalkers=8+` leaves 305 decks to fetch
  while `t:planeswalker=8+`'s bound leaves all of them (flip-walkers sit in the creature column,
  The Aetherspark in the artifact one). The answers differ often: of 24,696 stored decks, the type
  line gives another count in 82% for artifacts, 37% for sorceries, 29% for lands, 12% for
  planeswalkers; `t:artifact=25+` matches 3,613 decks `artifacts=25+` doesn't, and `t:land=..30`
  rejects 527 of 1,187 decks `lands=..30` lets through. So both stay, with `t:` for the type line.
- Searching every stored deck regardless of commander: cross-commander searches already read the
  stored decks of each commander they scan, for free.
- EDHREC deck tags as a fetch-order hint: 82% of decks are untagged, and `Prior` already finds the
  likely decks. Within a commander they say little even for ramp: on 24.7k stored decks,
  Ramp-tagged ones average 12.5 `otag:ramp` cards against 10.9 overall (Big Mana: 9.5), while
  commanders' expected counts range from 10.8 to 29.4.
- Better fetch order for ramp: ramp spreads over every card type, so the deck table can't predict
  it (rank correlation 0.45, against 0.86–0.93 for equipment and auras).
