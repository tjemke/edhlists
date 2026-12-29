# edh-scout

Find **well-rounded, fun Commander decklists** for a given commander, ready for a normal commander
night. edh-scout pulls decklists from EDHREC, scores every one the way
[EDHPowerLevel](https://edhpowerlevel.com) does (power level and bracket, computed locally), adds
EDHREC's salt score, a deckbuilding-template check and synergy with the commander, and lets you
browse, compare and export the best fits — e.g. to print proxies.

```
$ edh-scout scout "Jodah, the Unifier" --plain
╭───┬───────┬─────────┬──────┬───────────┬─────────┬─────────────────────────────────────────────────────────────────────────╮
│ # ┆ Power ┆ Bracket ┆ Salt ┆ Structure ┆ Synergy ┆ Themes                                                                  │
╞═══╪═══════╪═════════╪══════╪═══════════╪═════════╪═════════════════════════════════════════════════════════════════════════╡
│ 1 ┆   6.2 ┆ B3      ┆   50 ┆       83% ┆    1.8% ┆ Enchantress, Unnatural, Lands Matter, Cascade, Legends, Ramp, Artifacts │
│ 2 ┆   6.1 ┆ B2      ┆   47 ┆      100% ┆    5.5% ┆ Time Lords, Anthems, Legends                                            │
│ 3 ┆   6.1 ┆ B3      ┆   52 ┆       91% ┆    2.2% ┆ Commander Matters, +1/+1 Counters, Modified Creatures, Humans           │
│ 4 ┆   6.3 ┆ B2      ┆   52 ┆      100% ┆    6.7% ┆ Legends                                                                 │
│ 5 ┆   6.0 ┆ B3      ┆   51 ┆       96% ┆    2.3% ┆ Legends, Historic                                                       │
│ 6 ┆   6.4 ┆ B2      ┆   51 ┆       94% ┆   16.2% ┆ –                                                                       │
╰───┴───────┴─────────┴──────┴───────────┴─────────┴─────────────────────────────────────────────────────────────────────────╯
```

Without `--plain` the same ranking opens in an interactive browser with a detail pane per deck
(power bar against the target band, bracket reasons, salty cards, role counts, how its mana
develops, synergy, combos) and the full decklist one keypress away.

## Install

```sh
nix run . -- scout "Krenko, Mob Boss"   # from a checkout
nix build                               # ./result/bin/edh-scout
cargo install --path crates/edh-scout
```

The first run downloads the card and combo databases (see *Data sources*); after that everything
is cached.

## Use

```sh
edh-scout scout jodah the unifier                    # interactive browser, target brackets 2–3
edh-scout scout tymna --partner kraum                # partners; partial names work
edh-scout scout krenko -b 3 --max-price 300          # bracket 3 only, budget cap
edh-scout scout krenko --price                       # also show EDHREC's deck prices
edh-scout scout -T planeswalkers=10+                 # superfriends decks, across commanders
edh-scout scout -T spells=30+ -b 3                   # spell-heavy decks at bracket 3
edh-scout scout -T creatures=..5                     # (nearly) creatureless decks
edh-scout scout jodah -T planeswalkers=10+           # one commander's decks, narrowed by type
edh-scout scout -T equipment=10+                     # equipment decks: any type-line word works
edh-scout scout jodah -T legendary=30+ -T ramp=12+   # legends-heavy Jodah lists with real ramp
edh-scout scout -T 'otag:sweeper=4+' -b 3            # Scryfall searches count too (Tagger tags here)
edh-scout scout krenko -p 5.5-7                      # explicit EDHPowerLevel band instead
edh-scout scout krenko --rank combined --weights fit=0.4,salt=0.4,structure=0.2
edh-scout scout krenko -t Tokens -t Goblins          # only decks EDHREC tagged with a theme
edh-scout scout krenko --plain --top 15 --export out # table on stdout + report.md + decklists
edh-scout favorites                                  # the decks you starred (* in the browser)
edh-scout check mydeck.txt                           # score a local list (any common export format)
edh-scout check mydeck.txt -T equipment -T ramp=10+  # ... and count what it runs
edh-scout check https://edhrec.com/deckpreview/8K2SZWMbz80NrhCJmt9DsA  # one EDHREC deck, kept like scout's
edh-scout check https://edhrec.com/precons/klingon-fury         # a precon, as EDHREC lists it
edh-scout check https://edhrec.com/commanders/tom-bombadil/budget/average-deck  # an average deck
edh-scout check https://archidekt.com/decks/7031486              # an Archidekt deck (or an article's list)
pbpaste | edh-scout check -                          # a list on standard input
edh-scout sync                                       # refresh prices / Game Changers / combos / Forge's scripts / precons
```

Names are matched loosely (any order, case, accents and punctuation ignored: `kraum lud`, `ludevics`),
and need no quotes: the words after `scout` make up one name. (Only the shell's own characters need
them: `"Kraum, Ludevic's Opus"`, or leave the apostrophe out.)
If several commanders match, or none do, a picker opens below the prompt, prefilled with what you
typed: keep typing to narrow it, `↑↓` and `⏎` to choose (each row shows color identity and EDHREC
rank to tell look-alikes apart). Without a terminal you get the list of matches instead.

### Searching by what decks run

`-T WHAT=RANGE` filters on how many cards of a kind a deck runs. Ranges: `10+`, `..5`, `25-40` or an
exact number. Repeat `-T` to combine filters; all must match, and a card can count towards several.
Without a range (`-T equipment`, `-T 'otag:sweeper'`) a decklist count only adds a column, it
doesn't filter. That includes searches whose `=` is their own (`c=w`, `mv<=2`): `-T c=w` counts
mono-white cards, `-T 'c=w=1+'` requires one, and a note says so when the range is missing. `check` takes the same `-T` to count a local list, marking counts outside a range.

A filter you only want to filter, not to read about, can be quiet: `q` or `quiet` after the range
(`-T 'name:Jin-Gitaxias=1q'`, `-T otag:removal=10+quiet`) keeps it out of the count columns and
the details. It still filters, the decklist still marks its cards, and the header names it when
there's room.

| `WHAT` | Counts | Checked |
|---|---|---|
| `creatures`, `instants`, `sorceries`, `spells` (instants + sorceries), `artifacts`, `enchantments`, `planeswalkers`, `battles`, `lands` | EDHREC's per-deck counts | from the deck table: free, before any deck is fetched |
| `ramp`, `draw`, `removal`, `wipes` | cards in that role, exactly as the Structure line counts them | in the decklist |
| any other word: `equipment`, `legendary`, `saga`, `aura`, `vehicle`, `goblin`, `snow`, … | cards with that word on their type line (`t:WORD`; plurals work too) | in the decklist |
| a Scryfall search: `'o:"create a treasure"'`, `'otag:sweeper'`, `'t:equipment mv<=2'` | cards it matches | in the decklist |

```sh
edh-scout scout -T equipment=10+ -T 'otag:removal=..6'   # equipment decks that don't lean on removal
edh-scout scout "tom bombadil" -T saga=12+                # the most saga-heavy Tom lists
edh-scout scout -T 'o:"create a treasure"=8+' -b 2        # treasure decks at bracket 2
edh-scout scout krenko -T '(t:goblin -t:creature)=3+'     # Krenko lists with goblin support spells
```

Decklist counts cover the 99, like EDHREC's: commanders don't count, quantities do (`t:basic=30+`
sees 30 Mountains). EDHREC files each card under one main type, so `artifacts=10+` and
`t:artifact=10+` (everything with Artifact on its type line, artifact creatures included) can
differ. Cards missing from the card database don't count.

Searches run locally against the card database (`--offline` works) and understand
[Scryfall's syntax](https://scryfall.com/docs/syntax), as far as it's about cards rather than
printings:

| Syntax | Matches |
|---|---|
| `t:` `type:` | type line contains the text (either face; partial words fine) |
| `o:` `oracle:` | rules text without reminder text; `~` is the card itself (its name, "this creature", …) |
| `fo:` | rules text including reminder text |
| `t:/…/`, `o:/…/`, `name:/…/` | a case-insensitive regular expression |
| `kw:` `keyword:` | keyword abilities (`kw:flying`) |
| `mv`, `usd`, `eur`, `tix`, `edhrec` | numbers with `: = != < <= > >=` (`mv<=2`, `mv:odd`; prices are the cheapest printing's; `edhrec` is EDHREC's rank) |
| `m:` `mana:` | mana cost symbols: `m:2WW` (at least these), `m={1}{G}` (exactly), `m:{R/P}`; a split card's halves and an adventure's spell count on their own |
| `devotion:` | what a permanent adds to devotion: `devotion:rrr`, `devotion>={u/b}{u/b}` |
| `produces:` | kinds of mana it makes: `produces:wu` (at least), `produces=c` (just colourless) |
| `pow`, `tou`, `pt`, `loy`, `def` | power, toughness, both added up, loyalty, defense: `pow>=8`, `pow>tou`, `pt<=3`; `*` counts as 0; each face on its own (Scryfall mixes faces) |
| `c`, `id` | colour and colour identity: `c:rg` (at least red and green), `id:esper` (fits Esper), `c:m`, `c:c`; a number counts colours, as on Scryfall: `c=3`, `c>=4`, and `'c>=wu c=3=5+'` for five or more three-colour cards with white and blue; a double-faced card has all its faces' colours (Scryfall: either face); `has:indicator` for a colour indicator |
| `f:` `legal:`, `banned:`, `restricted:` | format legality: `f:pauper`, `banned:commander` |
| `is:` / `not:` | kinds of card: `spell`, `permanent`, `historic`, `vanilla`, `frenchvanilla`, `bear`, `party`, `outlaw`, `modal`, `hybrid`, `phyrexian`, `gamechanger`, `reserved`; layouts: `split`, `flip`, `transform`, `meld`, `meldpart`, `meldresult`, `leveler`, `dfc`, `mdfc`; leaders: `commander`, `partner` (Backgrounds too), `companion`, `brawler`, `duelcommander`, `oathbreaker`; land cycles: `dual`, `shockland`, `fetchland`, `checkland`, `fastland`, `slowland`, `painland`, `filterland`, `gainland`, `scryland`, `surveilland`, `bounceland`, `canopyland`, `shadowland`, `storageland`, `tangoland`, `bondland`, `bikeland`, `triome`, `triland`, `pathway`, `creatureland` (and Scryfall's other names for them) |
| `otag:` `function:` | a [Scryfall Tagger](https://tagger.scryfall.com) tag and its sub-tags (`otag:ramp`, `otag:mana-rock`, `otag:sweeper`, `otag:tutor`) |
| `s:` `e:` `set:` | printed in this set (`s:neo`) |
| `st:`, `b:`, `g:` | printed in a set of this type (`st:commander`), this set's block (`b:wwk`) or release (`g:fin`: FIN, FIC, their promos, …) |
| `in:` | ever printed in this set, set type, game or rarity: `-in:lea` (never in Alpha), `in:arena`, `in:common` (leaving out promos and Secret Lairs, as Scryfall does) |
| `r:` `rarity:` | printed at this rarity: `r:common`, `r>=rare` |
| `year`, `date` | printed then: `year<=1994`, `date>=2015-08-18`, `date>ori` (after Magic Origins) |
| `is:reprint`, `is:unique`, `is:universesbeyond` | a reprint, only ever in one set, a Universes Beyond printing; `year=2024 not:reprint` is first printed in 2024 |
| `is:ubonly` | only ever printed as Universes Beyond: Sol Ring has UB printings, so it's `is:ub`, but it isn't this (not on Scryfall) |
| `name:`, bare words, `"…"`, `!"…"` | card names; `!` for one exact card |
| `or`, `-`, `( )` | terms side by side must all match; `or`, negation, grouping |

The set keys ask about printings, and as on Scryfall a card matches when one of its printings
matches all of them: `s:neo r:mythic` is a mythic in Neon Dynasty. So `-s:lea` means "has a
printing outside Alpha", true of nearly every card; "never printed in Alpha" is `-in:lea`.

Land cycles are read from rules text, where Scryfall keeps lists: a reprint under a new name counts
(A.I.M. Labs is a gain land), and so do the Masques storage lands. Scryfall's own french vanilla
list differs at the edges (it leaves out most protection). The other keys about printings (`a:`, `ft:`,
`frame:`, `cn:`, `is:foil`, `atag:`, …) are an error that says so: a decklist names cards, not which
printing of them. So are Scryfall's display keys (`order:`, `unique:`, …) and anything
else it doesn't know: never silently ignored. So is a filter that matches no card at all: usually a
typo. The range is whatever follows the *last* `=`, unless that `=` belongs to the search: `mv=3`
alone counts mana value 3 cards, `mv=3=10+` filters on them.

**Fetching.** The deck table doesn't say what's in a deck, so decklist filters are checked as each
deck arrives: decks that fail are left out and counted (`12 didn't match` in the header, if it's
wide enough). They stay in the deck store, so any later search reads them for free. `-n` still
counts decks fetched, not matches; the browser keeps fetching past it, and a plain run tells you
when running again would help. In the browser, each `-T` gets a count column, the detail pane lists
the cards it counted, and the decklist marks them with `▸`, each filter in a colour of its own (a
card several count gets a mark for each). EDHREC's counts are counted in the decklist for this too,
filing each card under its main type the way EDHREC does; they still filter on EDHREC's own count. A
`-T` that lets a single count through (`sagas=2`, `lands=36`) gets no column, since every deck shown
has that count, and the header names it only when there's room. If its line would say nothing either
(none: `sagas=0`; or only the one card the search can match: `name:"urza's saga"=1`), it's quiet on
its own: no line in the details (the decklist still marks the card). The header keeps what's going
on and the deck count against its right edge; short of room, it cuts a long `-T` short (`…`) to fill
what's left, or names it by its column's header (`6+ Q2`, in the column's colour) when a cut would
show little more.

The deck table still helps pick which decks to fetch for a minimum. Matching cards only sit in some
of its type columns (equipment are counted as artifacts, or creatures for the few that are both),
so a deck whose columns can't add up to the minimum is skipped, and within each theme and tier the
decks with the most cards where matches usually sit come first (each column weighted by how much of
what decks play there matches, by EDHREC popularity). That works best for kinds that live in one
column (equipment, auras, sagas, instants); ramp, which spreads over every type, gains less.

**With a commander**, `-T` narrows that commander's decks. **Without one**, it searches across
commanders: the filters pick EDHREC themes and their top commanders are scanned. Table counts map to
`planeswalkers`, `spellslinger`, `creatureless`, `artifacts`, `enchantress` and `lands-matter`;
decklist filters to the theme named after what they count (`equipment` → Equipment, `saga` → Sagas,
`legendary` → Legends, `ramp` → Ramp, `o:treasure` → Treasure), looked up in EDHREC's theme list.
Commanders whose own rules text mentions what a decklist filter counts (Sram's "Aura, Equipment, or
Vehicle spell" for `equipment=10+`) fill the slots the themes leave, most popular first, found in
the card database for free. A filter that asks for some of a handful of cards (at most 20:
`name:aetherspark=1`, or a package like `-T '!"Bribery" or !"Acquire" or !"Hostage Taker"=2+'`)
starts from EDHREC's page for each card, which lists the commanders with the most decks playing it
and how many of their decks do. From those pages, and for the 40 likeliest from their own commander
page (a request each, cached for a week, read with the browser already open), each commander gets an
estimate of how many of its decks have enough of the cards, and the likeliest are scanned first.
Commanders the themes also suggest come first, then the card pages' and the themes' in turn, so
neither crowds the other out. Fetches then go to the likeliest next match, less for each match a
commander already has, so the search spreads to every commander that builds that way rather than
filling up on the biggest. When nothing fits (e.g. `creatures=40+`), EDHREC's most-built commanders
are scanned instead.
`--commanders N` (default 30) is how many deck tables are scanned first. The rest of the list waits
in reserve: when too few commanders have matching decks (fewer than a third of those scanned, or at
least 3), 5 more are scanned, and 5 decks fetched before it looks again. A commander stops counting
once its table has no eligible decks, or 3 of its decks (all, if it has fewer) failed the `-T`
filters without one passing; `--miss-after N` (or `miss_after` in the config file) changes the 3,
and `--widen-every N` (`widen_every`) the 5 decks between widenings, 0 turning widening off. The browser opens right away and fills as each commander's table and
decks come in; commander and colour (WUBRG) columns show whose deck is whose.

**Variety.** Commanders get room in proportion to the square root of how many eligible decks EDHREC
lists for them, times how likely their decks are to pass the `-T` filters (learnt from their decks
as they're scored, starting from every commander's rate, worth 6 decks), so the most popular commander for a kind of deck shows up most, but not to the
exclusion of the rest. Decks you already have count towards that share: a commander with 40 stored
decks waits while the others are fetched up to their share. The ranking interleaves commanders the
same way, each giving its best remaining deck in turn (decks in the target still come first). `m`
in the browser, or `--no-mix`, ranks by score alone instead.

In the browser: `↑↓` move · `⏎` decklist/details · `J/K` scroll · `r` cycle ranking ·
`f` only decks in the target · `*` mark the selected deck as a favorite (or unmark it) ·
`F` only favorites · `m` mix commanders or rank by score alone (across commanders) ·
`o`/`s`/`p` open on EDHREC / the source site / EDHPowerLevel ·
`e` export the selected list · `E` export `report.md` plus the top lists · `c` pick cards for a
new search (below) · `q` quit.

When stdout isn't a terminal (or with `--plain`) you get a table instead.

Once the `-n` budget is fetched, the browser keeps fetching the remaining eligible decks, in the
same order and at the same pace, until you quit (the header shows `fetching N/total`). Turn that
off in the config file; plain output always stops at the budget.

### Searching from picked cards

`c` in the browser picks cards from the decklists to search for decks that play them (in `scout`,
`favorites` and `check` alike). A **Package** column opens on the left: the cards picked so far,
then whose decks to search: *any commander*, or only the decks' commander, chosen to start with
when they're one commander's (with partners, each of them alone too). Across commanders, every
commander whose decks on show play the picks is a choice, with how many such decks it has: the
selected deck's first (marked `◂`), then the most first. The column takes its room half from the
list of decks and half from the details, so both stay readable. The arrow keys move the cursor
over the selected deck's cards (`←→` to the top of the section beside, and on to the next pane;
`PgUp`/`PgDn` to the section before or after),
`space` picks the card under it or drops it again, and `↑↓` on the list of decks picks from
another deck. In the column, `space` chooses a commander option or drops a card. `⏎` asks how many
of the cards a deck must play, all of them or at least some (`↑↓`; `space` there goes through the
commander choices, round to any), and `⏎` again starts the search, on the same screen: the other `-T` filters
and options stay, and the cards become one more, `-T '!"Card A" or !"Card B" or …=2+'`, searched as
a package (see above). `esc` goes back a step; the picks stay.

The new search's browser keeps the column, with how many of the cards its decks play, so `c` picks
from its decks in turn, to add a card, drop one or change the count; dropping them all searches
without them. A scout started with such a `-T` shows its cards there too. Its count column is
called `cards`, and the header says it in words (`at least 2 of Arcane Signet; Chimil, the Inner
Sun; Chromatic Lantern`). It counts each card it names once, however many copies a deck runs: 30
Forests, seven Seven Dwarves or a card listed under both its names are one of the cards. A search
that can't start (no decks at all) goes back to the one before, saying why.

A new search starts from what's on hand. The decks the browser had that it would find show at once,
on the deck the cursor was on. Across commanders, a list of named cards like this (from the picks or
typed) is also looked up in the deck database, from the start and beside the search's requests to
EDHREC: every stored deck that plays enough of the cards, whoever its commander, within the
search's price, salt, date and theme limits (not its brackets, which only EDHREC's deck table has;
the ranking still marks which decks fit). The header says
`reading stored decks` meanwhile: about a second for 25,000 stored decks, a minute for the
130,000 of 200,000 that play Sol Ring, Arcane Signet and Command Tower. A commander's decks show
once its synergy and combo data is in; those whose data isn't cached yet wait their turn between
the search's requests to EDHREC, which goes on as before for decks not stored yet. The commanders
the deck database finds compete for the search's `--commanders` slots with the rest, ranked by
what EDHREC's pages say of them as the others are, not by how many stored decks they have (those
lean towards the commanders searched before).

### Favorites

`*` in the browser marks a deck as a favorite (★); it's kept in the deck database, so it lasts
across runs. Whenever a scout's list includes favorites, they come first, in the current ranking's
order, ahead even of decks in the target (one outside it stays grey); the plain table, `report.md`
and exports mark them with ★ too. `F` narrows the list to them (`f` and `F` combine).

A favorite only shows up in a scout whose decks it's among: the same commander, passing the `-T`
filters and the deck-table checks (bracket, salt ceiling, `--max-price`, …). `edh-scout favorites`
lists every favorite whatever its commander, with the same ranking options, `--plain`, `--top` and
`--export`, and no deck fetching: just each commander's synergy and combo votes
(cached for a week). It ranks by score alone; `--mix` (or `m`) interleaves
commanders.

### Config file

Optional, at `$XDG_CONFIG_HOME/edh-scout/config.toml` (`~/.config/…`; override with `--config` or
`EDH_SCOUT_CONFIG`). Unknown keys are an error, so typos don't go unnoticed.

```toml
[tui]
# Keep fetching eligible decks past the -n budget while the browser is open (default: true).
keep_fetching = true
# Deck list beside the details or above them: "auto" (default) puts them side by side in a
# terminal at least 110 columns wide that is wider than tall on screen (cells count as twice as
# tall as wide), and stacks them in a portrait one; "side-by-side" whenever 110 columns fit;
# "stacked" always.
layout = "auto"

[search]
# Defaults for the options of the same names; an option given on the command line wins. Each
# default below is the one without a config file.
brackets = "2-3"   # -b; scout, favorites and check
# power = "5.5-7"  # -p; default: derived from the brackets. Only used while -b isn't given, since
                   # it goes with these brackets.
bracket_system = "latest"  # --bracket-system: "latest" (2026-12-14) or "2026-02-09"; see *Brackets*
rank = "fit"       # -r; scout and favorites
weights = "fit=0.5,salt=0.2,structure=0.15,synergy=0.15"
fetch = 60         # -n
commanders = 30    # deck tables to scan first when searching across commanders
# max_price = 300  # default: no cap (with --price, the 90th percentile of the decks EDHREC
                   # places in the target brackets)
# max_salt = 40    # default: the 90th percentile of the decks EDHREC places in the target
                   # brackets. "any" lifts either cap for good, ceiling too; `--max-price any`
                   # and `--max-salt any` lift it for one run
declared_only = false   # `--no-declared-only` undoes it for one run
# since = 365      # days, "YYYY-MM-DD" or "any" (the default). `--since any` lifts it for one run
# Searching across commanders: how many of a commander's decks may fail the -T filters, none
# passing, before it counts as a miss (default: 3). Too many misses widen the search, so a higher
# number gives each commander longer. `scout --miss-after N` overrides it for one run.
miss_after = 3
# Decks fetched between one widening of the search and the next (default: 5); higher widens more
# slowly, 0 never. `scout --widen-every N` overrides it for one run.
widen_every = 5
# What Power* prices a deck's lands against: "auto" (the commander's stored decks once there are
# 100, EDHREC's average deck until then), "stored" (its stored decks, however few), "edhrec"
# (EDHREC's average deck), "expensive" (EDHREC's expensive average deck: shocks, fetches and the
# like) or "precon" (Wizards' Commander precons of the commander's colours, after
# `edh-scout sync --precons`). `--lands` overrides it for one run (scout, favorites, check).
lands = "auto"

[performance]
# Threads for bulk work: reading, parsing and scoring the decks already on disk, which takes
# seconds for a commander with thousands of stored decks. Default: half the CPUs the system
# reports, at least 1, so a big run leaves the rest of the machine alone.
threads = 4

[goldfish]
# Games the mana goldfish plays per deck for the details, `check` and report.md (default: 5000,
# about 0.1 s a deck); 0 turns it off.
games = 5000
# Forge's card scripts to read (its res/cardsfolder) instead of the ones `sync` downloads, e.g.
# from an installed Forge. EDH_SCOUT_FORGE_CARDS overrides it.
forge_cards = "/usr/share/forge/res/cardsfolder"
```

### Exports (proxies)

Decklists are written as plain `1 Card Name` lines, commander first, nothing else — the format
MPCFill and most proxy printers take, and that Moxfield/Archidekt import cleanly. `--format
sectioned` writes `Commander` / `Deck` sections instead. `report.md` links every deck to EDHREC,
its source page and a prefilled EDHPowerLevel check.

## How decks are scored

| Signal | Meaning |
|---|---|
| **Power** | EDHPowerLevel's 0–10 score (card prices & popularity, scaled by curve efficiency), its mistakes put right (see below). |
| **Power\*** | The same score with each land worth an average land, so an expensive mana base doesn't count: duals, fetches and shocks score up to 6× a basic, though what they buy is colour. `--lands` (`lands` in the config) picks the average: by default the newest 1,000 of the commander's stored decks once 100 are stored, before that EDHREC's average deck; or always the stored decks, always EDHREC's average deck, EDHREC's expensive average deck (shocks, fetches and the like, so `Power*` reads as if the deck ran such a mana base), or Wizards' precons of the commander's colours, which run more basics (about 0.3–1 power lower). Without one it shows "–". Not EDHPowerLevel's. |
| **Bracket** | EDHPowerLevel's bracket, its mistakes put right: the higher of its rules floor (Game Changers and fast-mana Game Changers, 2-card combos, extra turns, land denial) and the bracket the power level implies. Under Wizards' brackets of December 14, 2026 unless asked otherwise: see *Brackets*. |
| **Salt** | EDHREC's deck salt (sum of its cards' salt). The detail view lists the saltiest cards. |
| **Structure** | Closeness to a ~36 land / 10 ramp / 10 draw / 8 removal / 2 wipe template, using Scryfall Tagger's community card tags. |
| **Synergy** | Average EDHREC synergy of the deck's cards with this commander: how on-plan it is. |

**Mana goldfish.** Not a score: the details, `check` and `report.md` say how a deck's mana
develops when nobody interacts, over 5,000 solitaire games (`[goldfish] games`). Each game
mulligans, plays the land that lets it spend most, and casts ramp, the commander, card draw and
then its biggest spells, paying coloured costs from the lands and rocks that make those colours
(check, snarl, fast, slow and shock lands, fetches, bounce lands and modal double-faced cards
included). It reports how often the commander is out by turn 4, the mana on turn 4 against a land
a turn, how often colours held the commander up, and the cards most often stuck on colours (more
than 0.5% of games). It doesn't measure strength: opponents, combat and tutors aren't in it.

It reads what each card does for mana from [Forge](https://github.com/Card-Forge/forge)'s card
scripts, which say it as data (what a mana ability costs and makes, when a land enters tapped, what
a search puts onto the battlefield), and from oracle text where a card has no script or one it can't
read; card draw too (what a spell draws, net of what it discards or puts back; whether a permanent
draws every turn, once, or only on something a goldfish doesn't do). `sync` downloads the scripts
from Forge's latest release (about 250 MB with the rest of its source, kept as 7 MB; again only when
Forge has released since). A Nix build of edh-scout reads them from nixpkgs' `forge-mtg` instead,
and `[goldfish] forge_cards` or `EDH_SCOUT_FORGE_CARDS` can point at any Forge's `res/cardsfolder`.

It sticks to mana, and says when that makes its numbers doubtful. Ramp it doesn't play — mana
engines (Swamp doublers, cost reducers, extra land drops), one-shot mana (Treasure, rituals), a
commander's own mana — and mana sources it couldn't read are weighed by how much they'd move the
mana on turn 4. When it's likely more than 0.2, the Mana label turns yellow and the line under the
numbers says why (`≈ rough: leaves out 2 mana engines (Crypt Ghast, Bubbling Muck)`); red and
`≈ poor` when it's clearly more, or the commander's own mana is left out on top. Otherwise a dim
line lists the ramp and draw it doesn't count.

**Target.** `-b 2-3` (default) means "EDHPowerLevel would call it bracket 2 or 3", i.e. power
4.7–7.7 using the site's own power→bracket curve, with no rule pushing it higher. `-p` sets an
explicit power band instead.

**Brackets.** Wizards of the Coast's Commander Brackets have no version number: each change is a
dated "Beta Update", and they were still called beta at the last one. edh-scout names a set of
bracket definitions by the date it took effect, scores under the latest unless told otherwise,
and names any other wherever a bracket is shown (`B3 Upgraded (Feb 2026)`):

| `--bracket-system` | Brackets | Rules, in short |
|---|---|---|
| `latest`, `2026-12-14` (default) | 1 Exhibition, 2 Battlecruiser, 3 Clash, 4 High-Power, 5 Unlimited | B1–3: no 2-card combos, at most one extra-turn card; B3: up to 3 Game Changers, none of them fast mana; B4: up to 6, at most 3 fast mana; mass land denial only in B5 |
| `2026-02-09`, `previous`, `2025` | 1 Exhibition, 2 Core, 3 Upgraded, 4 Optimized, 5 cEDH | The brackets of February 11, 2025 as last revised on February 9, 2026 (rules as of October 21, 2025; 53 Game Changers). B1–2: no Game Changers or 2-card combos; B3: up to 3 Game Changers, no early 2-card combos; B4–5: no restrictions. Everything edh-scout scored before 0.4.0 was scored under these |

Both are scored the way EDHPowerLevel does: `2026-02-09` as the site did before its update of
December 17, 2026, the latest as it does now. Its power→bracket curve didn't change, so `-b 2-3` is
the same power band under either. Scores kept in the deck database are worked out again when the
system changes.

edh-scout puts right seven of the site's mistakes, which moves 311 of 24.7k stored decks (December
2026 brackets; EDHREC sides with edh-scout in 145 of them, with the site in 33): the price and
popularity curves run smoothly between their stops instead of jumping at each (246 decks, power 0.02
lower on average and at most 0.42; the site's bracket thresholds are kept), a 2-card combo needing a
generic piece ("an instant or sorcery") counts, as the site's code means it to, when the deck has a
card that fits it (23, all to B4), a power level of 10 gets B5 instead of no bracket (15), taxes
such as Thorn of Amethyst aren't mass land denial (14, all B5 on the site), magecraft ("whenever you
cast or copy …") doesn't copy spells (11), Magistrate's Scepter is on the restricted list (1), and a
card at exactly $100 keeps its price impact. Where the site's page shows another bracket the details
say why (`EDHPowerLevel shows B5 Unlimited: it takes Thorn of Amethyst for mass land denial`),
unless all that tells them apart is a power level less than 0.1 from ours, just across a threshold.
The rest are kept, as `crates/edhpl/README.md` explains.

EDHREC's brackets are watched: if its deck table starts leaving decks without a bracket or at B1
again (owners' declarations, not its estimates), or its combo votes change buckets or drop the
early/late question, edh-scout says so once a run.

EDHREC's deck table gives every deck a bracket since the update: its own estimate under the
latest brackets, no longer what the owner declared. edh-scout uses it to pick decks to fetch and
shows it as `EDHREC says B4`; scoring under `2026-02-09`, it leaves it out of the picking.
EDHREC's combo votes were cast under the earlier brackets and say so (`voted B4-5 (Feb 2026)`).

A deck saved under other brackets than it is scored with (all decks saved before December 14,
2026, scored under the latest) is marked when its bracket moved: `B4↑` in the list, and the
details and `report.md` say what it was (`was B3 Upgraded under the Feb 2026 brackets it was saved
under (2026-05-31), floor from 1 late 2-card combo(s)`). Of 24.4k stored decks, the December 2026
update moved 7.8% (1,820 up, 83 down); each 2025–26 revision before it moved under 0.5%.

**Ranking.** Every ranking puts decks in the target first, then the rest. `--rank fit` (default)
sorts by how close the power level is to the middle of the band: 100% at the middle, 50% at the
edges, 0% one point outside (shown as "fit" next to the power bar). `power` sorts by power level,
highest first. `combined` blends fit, salt, structure and synergy with `--weights` (default
`fit=0.5,salt=0.2,structure=0.15,synergy=0.15`); `salt`, `structure` and `synergy` sort by one
signal. Salt and synergy are scored relative to the decks being compared.
Press `r` in the browser to cycle.

**Which decks get fetched.** EDHREC lists tens of thousands of decks for popular commanders with
no quality signal, so the deck table is filtered first: incomplete lists, decks
EDHREC places outside the target, and duplicates are dropped; a salt ceiling is calibrated
from the decks EDHREC places in a target bracket (their 90th percentile; with `--price` a
price ceiling too; `--max-salt` and `--max-price` replace them); the fetch budget
(`-n`, default 60) is then spread across themes and salt/price tiers. Decks fetched earlier are
reused for free, so repeated runs grow the pool.

## Data sources and politeness

| Source | Used for |
|---|---|
| EDHREC | deck tables, deck pages, commander synergy, combo votes, top-salt list, theme list and pages, card pages |
| Scryfall | `default_cards` bulk (cheapest printing prices, Game Changers, oracle text, where each card was printed), `oracle_tags` bulk (card roles, `otag:` searches) and the set list (`b:`, `g:` searches), on `sync` |
| Commander Spellbook | full combo dump, on `sync` |
| Forge (GitHub) | card scripts for the mana goldfish, from the latest release's source, on `sync` (~250 MB when there's a new release) |
| MTGJSON | the lands of Wizards' Commander precons, for `--lands precon`, on `sync` (about 3½ minutes the first time) |
| EDHPowerLevel | nothing — scored locally; links go to the site |

edh-scout asks these sites for as little as it can: everything is cached, decks are kept for good,
and requests are sequential with a per-host minimum gap (2 s for EDHREC deck pages, 1 s for EDHREC
JSON, 150 ms for Scryfall). `Retry-After` is honoured, and a host that rate-limits twice is left
alone for the rest of the run. `--offline` never touches the network.

Where things live (XDG):

| Path | Contents | If deleted |
|---|---|---|
| `$XDG_CACHE_HOME/edh-scout` (`~/.cache/…`) | bulk downloads, the card/combo databases and Forge's scripts built from them, EDHREC pages that expire anyway | re-downloaded by the next `sync` / run |
| `$XDG_CACHE_HOME/edh-scout/pages` | the deck pages as fetched, `<urlhash>.html.gz` (~35 KB each) | nothing lost: the database has every deck |
| `$XDG_STATE_HOME/edh-scout/decks.sqlite` (`~/.local/state/…`) | every fetched decklist, parsed, with EDHREC's deck data it was read from (~5 KB a deck), and its score; your favorites | rebuilt from the page cache while that lasts; otherwise each deck is fetched again. The favorites are lost |
| `$XDG_CONFIG_HOME/edh-scout/config.toml` (`~/.config/…`) | optional settings, see [Config file](#config-file) | defaults apply |

Override with `--cache-dir` / `--state-dir` (or `EDH_SCOUT_CACHE` / `EDH_SCOUT_STATE`). On macOS and
Windows the platform's cache and local app-data directories are used instead.

Stored decks are read from the deck database with their scores, so a commander with thousands of
them opens in about a second. Scores are worked out again only when what they depend on changes: a
`sync` (card prices, Game Changers, Tagger roles and combos all feed the scores), a new version of
the scoring, or the commander's EDHREC synergy data. Then the browser waits at most about two
seconds, scoring the decks that ranked best before first, and opens; the rest join the list as
they're scored. Plain output waits for all of them. Decks fetched before the database existed (kept as pages in `$XDG_STATE_HOME/edh-scout/decks`)
are read into it once, on the first run (~25k pages: about 14 s on two threads), and the pages
move to the cache; when the cache is on another filesystem they stay put, and the run says how
much space deleting them frees.

A first `scout` for a commander fetches for about 2 minutes at the default pace, but you
don't wait for it: the browser opens as soon as the deck table is in, with the decks already on
disk, and new decks slot into the ranking as they arrive (the header shows the progress; quitting
stops the fetching). Left open, it keeps fetching past the budget at one deck per 2 s. Running it again within a day fetches nothing new.

## Development

```sh
nix develop          # cargo, clippy, rustfmt, rust-analyzer, node
cargo test --workspace
cargo clippy --workspace --all-targets
```

Dev builds (`cargo run`, `cargo test`) optimise dependencies fully and the workspace's own crates
lightly, so a large deck store stays usable without `--release`; the first build takes a little
longer. For a debugger session, `CARGO_PROFILE_DEV_OPT_LEVEL=0 cargo run` builds unoptimised.

The test suite is offline: EDHREC payloads, deck fixtures and golden values live in
`crates/*/tests/data`.

```
crates/
  edhpl/        EDHPowerLevel's power level + bracket, ported from the site (see its README)
  edh-brackets/ Wizards' Commander Brackets per revision: names, rules, Game Changers
  edh-data/     polite cached HTTP, Scryfall/Spellbook databases and sync, EDHREC readers, decks
  edh-query/    Scryfall-style card search (`t:`, `o:`, `otag:`, …), evaluated offline
  edh-goldfish/ the mana goldfish: how a deck's mana develops when nobody interacts
  edh-store/    the deck database: every fetched decklist, parsed, in SQLite
  edh-scout/    the app: analysis, roles, ranking, candidate selection, exports, CLI and TUI
```
