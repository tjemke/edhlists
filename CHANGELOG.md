# Changelog

What changed in each version, newest first. How versions are numbered: see *Versioning* in
`AGENTS.md`.

## 0.4.5

- An exact card name in `-T` (`!"Swords to Plowshares"`, and so the browser's picks) is the card
  of that name, as when a decklist is read, not also a card with that name on one of its faces.
  Cards with the prepare layout carry classic spells there (Emeritus of Truce // Swords to
  Plowshares, Emeritus of Woe // Demonic Tutor, Grave Researcher // Reanimate, … 20 of them), and
  so do a few split cards (Bind // Liberate): picking one of those spells put the other card in
  the package too, as one more card to play some of, and counted decks that ran it. A face name no
  card has as its own (`!"Fire"`) names the one card a decklist would read it as. Across
  commanders, the Package column no longer counts a deck that runs Bind for one that plays a
  picked Bind // Liberate.

## 0.4.4

- Search from cards picked in the browser: `c` opens a **Package** column on the left and a cursor
  in the decklist. Arrows move (`←→` to the top of the section beside, and on to the next pane;
  `PgUp`/`PgDn` between sections), `space` picks a card or drops it, and the column chooses whose
  decks to search: any commander, or only the decks' commander, a partner alone too; across
  commanders, any commander whose decks on show play the picks, with how many (the selected deck's
  first, marked `◂`). The column takes its room half from the list of decks, half from the details
  or decklist. `⏎` asks how many of the cards a deck must play (all of them, or at least some;
  `space` there goes through the commanders) and starts the search on the same screen, keeping the other filters and options; the
  cards become one more `-T`, searched as a package. The new search's browser keeps the column, to
  pick again from its decks: add a card, drop one, change the count, or drop them all to search
  without them. Each new search starts with the decks already loaded that it would find, on the
  deck the cursor was on, and reuses the loaded databases; the rest arrive as it searches. Works in
  `scout`, `favorites` and `check`; a search that can't start goes back to the one before, saying
  why.
- A search across commanders for a list of named cards (picked, or a `-T` like
  `'!"Sol Ring" or !"Arcane Signet"=2'`) first looks in the deck database for every stored deck
  that plays enough of them, whoever its commander, within the search's price, salt, date and theme
  limits (not its brackets, which aren't stored). They show commander by commander as each one's
  data loads, and the header says `reading stored decks` meanwhile: ~1 s for 25,000 stored decks,
  ~1 minute for 130,000 matches out of 200,000. The look runs on a thread and a database
  connection of its own from the moment the search starts, beside EDHREC's pages rather than
  before them. Commanders whose data isn't cached wait their turn between the search's own
  requests (any of them, not only deck fetches) rather than holding it up. The commanders it finds
  compete for the search's `--commanders` slots with the rest, by EDHREC's estimate of how likely
  their decks are to play the cards (from their own page, if no card page lists them), each taking
  a less likely one's place as it's found.
- A search across commanders opens the browser at once: EDHREC's theme lists and card pages load
  in the background, the header saying which, and the search's first line shows in the status line
  once it's ready (in plain output, on stderr as before).
- A `-T` that lists card names (`'!"Sol Ring" or !"Arcane Signet"=2'`) is said in words in the
  header and reports (`both Sol Ring and Arcane Signet`, `at least 2 of A; B; C`), and its count
  column is called `cards` instead of `Q1`. It counts each card it names once: 30 Forests, the
  copies of a card a deck may run any number of (Relentless Rats, Seven Dwarves, …) or a card
  listed under both its names no longer count as several of the cards.
- A status message in the browser shows on a line of its own above the key hints, which no longer
  give way to it, and clears after 8 seconds; a note (no Forge scripts yet) shows in yellow rather
  than an error's red. Why a search couldn't start stays on show its 8 seconds, what the search
  before says as it starts again waiting its turn. Searching across commanders, the Commander
  column gets its longest name on screen (up to 32 columns), and Themes what's left, left out when
  that wouldn't show a word; a name cut short ends in `…`. The footer calls `c` "new search". The
  target and the ranking move to the right of the header, beside what's going on and the counts,
  leaving the left to the title.

## 0.4.3

- `--lands expensive` (`[search] lands = "expensive"`) prices `Power*` against the lands of
  EDHREC's expensive average deck for the commander: a mana base of shocks, fetches, triomes and
  the like, so a deck's `Power*` reads as if it ran one. It also leaves a pasted precon something
  to compare with: a recent precon commander's plain average deck runs mostly the precon's own
  lands. One request per commander, cached for a week; `Power*` stays blank for a commander
  EDHREC has no expensive average deck for.

## 0.4.2

- `check` reads more than files and EDHREC deck links. Before, any other link was read as a file
  name and failed with "No such file or directory"; one it still can't read now says which it can.
  - an EDHREC precon (`https://edhrec.com/precons/food-and-fellowship`, the older `/precon/…`, or
    one of its pages for another commander), fetched once;
  - an EDHREC average deck (`edhrec.com/commanders/tom-bombadil/average-deck`, or its `/budget/`,
    `/expensive/`, `/bracket-3/` or theme kinds; the older `edhrec.com/average-decks/…` too);
  - an Archidekt deck (`archidekt.com/decks/7031486`, its playtester or image page too), read as
    it is now;
  - a decklist in an article, on Archidekt (`archidekt.com/articles/edhrec/<article>/<list>`) or
    on EDHREC (`edhrec.com/articles/<article>`, through the Archidekt list it links; an article
    with several lists names them, to pass one);
  - `-`, a list on standard input (`pbpaste | edh-scout check -`).
- Searching across commanders for decks with several of a handful of cards (a `-T` that matches at
  most 20 cards, like `'!"Bribery" or !"Acquire" or !"Hostage Taker"=2+'`) now loads EDHREC's page
  for every one of them, not only when the filter names a single card. Each commander those pages
  list gets an estimate of how many of its decks pass, from the cards' pages and, for the 40
  likeliest, its own page (read in the background, with the browser open); the commanders are
  scanned in that order, and the fetch budget goes to the likeliest next match, less for each match
  a commander already has, so it spreads to other commanders that build that way. On commanders
  without stored decks this found about 4× the matching decks and twice the commanders
  (`notes/package-search/README.md`). A single-card filter (`name:aetherspark=1`) is searched the
  same way.
- The header's progress and deck count sit against its right edge and always show; before, a long
  `-T` pushed them off the screen. Short of room, a long `-T` is cut short (`…`) to fill what's
  left, or named by its count column (`6+ Q2`, in the column's colour) when a cut would show little
  more.
- A search term with no letters or digits to look for in card names (`…`, `name:...`) is an error;
  it used to match every card.
- A `-T` that is only a list of card names (`!"Bribery" or !"Acquire"`) says in a deck's details and
  the report how many of them the deck has (`2 of 10`) and which it lacks, instead of the query,
  whose names it repeated.
- A combo with a generic piece (a Commander Spellbook template) names it, and says how many of the
  deck's cards fit it: `Stella Lee, Wild Card + an instant/sorcery that untaps a creature (2 in
  deck)`, in a deck's details and the report. A deck with no card that fits no longer gets the
  combo, there or in its bracket; EDHPowerLevel's own reading, which doesn't check, is kept as it
  was. Of 24.7k stored decks, 1,261 lose a combo this way (2,675 of the 3,932 combos with a generic
  piece found by their named cards alone; the most common is Hullbreaker Horror's), and none changes
  bracket. A piece Spellbook gives no search for (24 of its 186) is still counted, marked `(not
  checked)`. The combo database is rebuilt from the kept download once, on the first run.
- A `/regex/` in a search (`-T`) is read as Scryfall reads it: `^` and `$` at each line of the rules
  text (and where reminder text was cut), `{T}` the symbol, and its shorthands (`\sm` any mana
  symbol, `\sc` a coloured one, `\ss`, `\smh`, `\smp`, `\spt`, `\spp`, `\smm`). `\sc` used to mean
  a space and a `c`; `\smr` is an error.

## 0.4.1

- The config's `max_price` and `max_salt` take `"any"`, as `--max-price` and `--max-salt` do: no
  cap at all, not even the percentile ceiling, on every run rather than one. `since = "any"` loads
  too, as `--since any` does, rather than failing.

## 0.4.0

Brackets now follow Wizards of the Coast's Commander Brackets Beta Update of December 14, 2026,
scored as EDHPowerLevel has since its update of December 17–18, 2026.

- Brackets are the new ones unless asked otherwise: 1 Exhibition, 2 Battlecruiser, 3 Clash,
  4 High-Power, 5 Unlimited. A rules floor of B4 now comes from any 2-card combo, a fast-mana Game
  Changer, 4–6 Game Changers or a second extra-turn card (or one copied or recurred); B5 from mass
  land denial, a 7th Game Changer or a 4th fast-mana one. The early/late split of 2-card combos is
  gone. Extra turns count copies and recursion as the site now does; Mana Breach is mass land
  denial. The power→bracket curve is unchanged.
- Animar, Soul of Elements, Kenessos, Priest of Thassa and Kaalia of the Vast score as commanders
  the way EDHPowerLevel's new override table has them, under either bracket system.
- `--bracket-system` (`[search] bracket_system` in the config) picks the brackets: `latest`
  (`2026-12-14`, the default) or `2026-02-09` (also `previous` or `2025`: the brackets as they
  stood before, which everything up to 0.3.15 was scored under). The details name the bracket
  (`B3 Clash`); the earlier brackets are named wherever they are used (`B3 Upgraded (Feb 2026)`).
- A deck saved under the earlier brackets whose bracket moved is marked `B4↑` (or `↓`) in the list,
  and its details and `report.md` say what it was and why (`was B3 Upgraded under the Feb 2026
  brackets it was saved under (2026-05-31), floor from 1 late 2-card combo(s)`). The deck
  database keeps that bracket with the score (schema 4).
- Game Changers carry Wizards' categories (Scryfall's `game_changer_category`); the card database
  is rebuilt once from the kept download, and a kept download from before December 14 (old Game
  Changers, no categories) is fetched again first.
- EDHREC's deck table now gives every deck its own bracket estimate under the new brackets
  instead of what the owner declared. The details say `EDHREC says B4` instead of `owner says`,
  `--declared-only` keeps decks EDHREC places in the target, and the salt ceiling is the 90th
  percentile of those decks. Under `--bracket-system 2026-02-09` EDHREC's brackets are left out
  of picking decks (so there is no ceiling). EDHREC's combo votes say they were cast under the
  earlier brackets: `voted B4-5 (Feb 2026)`.
- Commander Spellbook's planned per-combo `bracket` (instead of its tags) is read when it comes:
  `[B4+]`.
- Seven of EDHPowerLevel's mistakes are put right (311 of 24.7k stored decks move): its price and
  popularity curves run smoothly between their stops instead of jumping at each (power 0.02 lower on
  average, at most 0.42), a 2-card combo needing a generic piece counts, as the site's code means it
  to, power 10 is B5 instead of no bracket, taxes such as Thorn of Amethyst aren't mass land denial,
  magecraft doesn't copy spells, Magistrate's Scepter is on the restricted list, and a card at
  exactly $100 keeps its price impact. Where the site's page shows another bracket the details and
  `report.md` say why, unless only a power level less than 0.1 away puts it there:
  `EDHPowerLevel shows B5 Unlimited: it takes Thorn of Amethyst for mass land denial`.
- edh-scout says once a run when EDHREC's deck table looks like owners' declarations again (decks
  without a bracket or at B1) or its combo votes change buckets or drop the early/late question.
- Stored scores are worked out again, and again whenever the bracket system changes.

**What breaks:** `-b 4` and `-b 5`, `brackets = "…"` in the config and stored target brackets
mean the new brackets: High-Power is a new bracket between Clash and the merged Unlimited, and
B3 no longer allows late 2-card combos or fast-mana Game Changers. `--declared-only` and the
`owner says` label no longer reflect owners' declarations (EDHREC's doing). **Going back:**
`--bracket-system 2026-02-09`, or `bracket_system = "2026-02-09"` under `[search]`, scores as
before. Downgrading to 0.3.15 needs nothing either: it opens the schema-4 deck database as it is
and works its scores out again.

## 0.3.15

- Legendary Vehicles and Spacecraft with power and toughness lead decks everywhere, as they
  already did in `is:commander`: `scout esika's chariot`, the commander picker and the commander
  list find them.
- `--max-price any`, `--max-salt any` and `--since any` lift a cap or date set in the config's
  `[search]` for one run, without a made-up big number. `any` on `--max-price` or `--max-salt` also
  lifts the percentile ceiling, as a big number did.
- `check` on an EDHREC deck link shows the bracket its owner declared, with the deck table's price
  and salt, as a scouted deck does (1 more request, cached for days and usually already cached
  after a `scout`).
- A deck's details say how many of its nonland cards are on the commander's EDHREC page, next to
  its synergy: `Synergy −0.1% (4 of 64 cards on EDHREC's page)`. Unlisted cards count as 0, so a
  deck on another plan than the page reads as about 0%, and now it shows why.
- The browser's status line says once why the mana goldfish plays without Forge's card scripts (no
  `sync --forge` yet, or a configured directory that can't be read), as `check` already did.
- The card and combo databases load faster: `check` on a local list takes 0.33 s instead of 0.52 s.

## 0.3.14

- `-t` checks its theme against EDHREC's theme list (cached for a week) instead of quietly
  matching no deck: a theme EDHREC doesn't have is an error naming the closest ones
  (`-t 'ring tempts'`: did you mean The Ring?), and one that looks like a count
  (`-t 'o:treasure=5+'`) points at `-T`. A theme's page slug works too (`-t plus-1-plus-1-counters`).
- A `-T` search that matches nothing because a phrase lost its quotes, usually to the shell
  (`-T "o:the ring tempts"=1+` reaches it as `o:the` plus two card-name words), says so and shows
  the argument quoted so the phrase survives: `-T 'o:"the ring tempts"=1+'`.
- Runs no longer end with a count of the network requests they made.

## 0.3.13

- The browser's header fits the terminal: short of room, it leaves out what says least first, one
  piece at a time: the EDHREC tally, then a `-T` that lets a single count through
  (`name:"urza's saga"=1`; every deck shown has it), the program's name, the ranking and the
  target. The commanders, the other filters, the fetching progress and the deck count stay.
- Quiet filters: `q` or `quiet` after a `-T`'s range (`-T 'name:Jin-Gitaxias=1q'`) keeps it out
  of the count columns, the details and the exported report's deck lines. It still filters, its
  cards are still marked in the decklist, and the header names it when there's room.
- A `-T` whose line would tell a deck nothing is quiet on its own: a single count of a search only
  one card matches (`name:"urza's saga"=1`), or of none (`sagas=0`). `sagas=2` still says which
  sagas. A deck that misses it (one `check` reads) still shows it, with what it wants.

## 0.3.12

- The mana goldfish reads the draw the third blind audit found it missed: becoming the monarch is
  a card every turn (every Court, Queen Marchesa, Palace Jailer); a draw a card sets off itself
  repeats (Call of the Ring, Fathom Mage); a card sacrificed for mana that draws as it dies draws
  once (Chromatic Star, the Spellbombs, the Implements); one that gives itself to an opponent draws
  once (Humble Defector). Cards discarded and drawn back "that many" net nothing (Daretti, Scrap
  Savant; Brass's Tunnel-Grinder nets one), and a choice between a draw and something else counts
  the better one, not both, unless it waits on opponents or on this turn (Heaven Sent,
  Gravelighter).
- Settled by the audit's rulings: revealing cards and keeping those of a type isn't a draw on a
  permanent (Wrenn and Seven's +1, Goblin Ringleader), and a cascade isn't one at all (Call Forth
  the Tempest).
- A mana card's "makes more than counted" mark and note are right in more places: mana given to
  other creatures (Esika, Cryptolith Rite) or to itself while something holds (Orochi
  Merge-Keeper) is marked; a fixed amount under a condition (Ugin's Labyrinth, Ilysian Caryatid)
  counts the lesser one, not as mana that grows, which gives Undermountain Adventurer its {G}{G};
  a Station Planet's or Spacecraft's stationed mana is no longer noted as left out.
- Fixes from the fourth blind audit: Ashaya, Soul of the Wild is a Forest that taps for G, and
  Urborg and Yavimaya are read from their scripts; Fanatic of Rhonas's and Incubation Druid's
  bigger mana is marked as more than counted, max speed's isn't (Muraganda Raceway), and a curse
  that turns an opponent's permanent into a land (Imprisoned in the Moon, Utopia Vow) is no longer
  a mana engine. A rummage or a wheel on a trigger nets nothing (Hazoret's Monument, Artist's
  Talent, Narset), and so does a draw that needs opponents to draw or choose (Smuggler's Share,
  Seize the Spotlight). Ad Nauseam draws 3, Fact or Fiction's piles 2, and cards milled then put
  into hand count (Smuggler's Surprise 2, Ripples of Undeath every turn). A land search that waits
  on an opponent's lands is noted (Knight of the White Orchid).

## 0.3.11

- A `Power*` column next to Power, in the browser and `--plain`: the power level with each land
  worth the commander's average land, so a deck isn't rated up for what its mana base cost. The
  average comes from the commander's stored decks once there are 100, and from EDHREC's average
  deck until then; `--lands` (or `lands` in the config's `[search]`) picks the stored decks,
  EDHREC's average deck or Wizards' precons of the commander's colours instead. The details and
  `report.md` say which, and how much the deck's own mana base adds.
- `sync` also downloads the lands of Wizards' Commander precons from MTGJSON, for `--lands
  precon` (`sync --precons` alone). The first time it's about 210 requests; later only new
  precons.
- A deck's details no longer say how many cards it has when it has the usual 100. The count still
  shows for a commander that changes the deck size (Whtz, the Bibliophile), and in red for a deck
  that is off by some.
- `check` takes a link to an EDHREC deck (`https://edhrec.com/deckpreview/<hash>`, or the hash
  alone) as well as a file. The deck is fetched once and kept in the deck database with its score,
  so `scout` reuses it and `*` can mark it as a favorite.

## 0.3.10

- `-T` searches understand the rest of Scryfall's syntax that's about cards: mana costs (`m:2WW`,
  `m:{R/P}`), `devotion:`, `produces:`, power, toughness and loyalty (`pow>=8`, `pow>tou`, `pt`,
  `loy`, `def`), `mv:even`/`mv:odd`, format legality (`f:pauper`, `banned:`, `restricted:`), `eur`,
  `tix`, `edhrec`, `has:indicator`, and many more `is:` values: kinds of card (`spell`, `vanilla`,
  `frenchvanilla`, `bear`, `party`, `outlaw`, `modal`, `hybrid`, `phyrexian`), layouts (`split`,
  `transform`, `meld`, `leveler`, …), leaders (`partner`, `companion`, `brawler`, `duelcommander`,
  `oathbreaker`) and land cycles (`fetchland`, `shockland`, `triome`, `creatureland` and 18 more,
  read from rules text, so renamed reprints count). `is:commander` now counts legendary Vehicles
  and Spacecraft and leaves out cards banned in Commander, and `is:dfc` leaves out meld cards, as on
  Scryfall. Keys about printings (`s:`, `r:`, `a:`, `year`, `is:reprint`, …) and Scryfall's display
  keys say why they can't count, instead of only that they're unknown. The card database is rebuilt
  from the kept download once, by itself.
- `-T` searches know where each card was printed: `s:neo`, `st:commander`, `b:wwk`, `g:fin`,
  `in:lea` (`-in:lea`: never printed in Alpha), `in:arena`, `in:common`, `r:mythic`, `year<=1994`,
  `date>ori`, `is:reprint` (`year=2024 not:reprint`: new in 2024), `is:unique` and
  `is:universesbeyond` (any UB printing, so Sol Ring too; `is:ubonly`, not on Scryfall, is cards
  only ever printed as Universes Beyond). As on Scryfall, a card matches when one of its printings matches. `sync`
  also fetches Scryfall's set list (~0.6 MB, for `b:` and `g:`); the card database grows from 3.8
  to 4.8 MB and takes ~40 ms longer to load.

## 0.3.9

- The mana goldfish reads more cards right, found by a second check of how it reads the 1,500 most
  played mana and draw cards (on Forge 2.0.16). Mana: a creature that gives mana to its own creature
  type is a dork itself (Manaweft Sliver, Katilda); a land search paid with the card's own counters
  is land ramp (Khalni Heart Expedition, Fertilid); a Class level that makes spells cheaper is ramp
  the goldfish doesn't play (Artist's Talent); Jeweled Amulet and Queen's Diamond are no longer read
  as lasting rocks; the station Planets aren't marked as giving mana to other permanents. Draw: you
  and an opponent each drawing counts yours (Loran of the Third Path, a draw engine); an opponent's
  edict no longer cancels your draw (Archon of Cruelty, 1); Guardian Project is a draw engine in a
  singleton deck; Valakut Awakening nets 1; a Saga's chapter draws once (Summon: Bahamut, 2); a
  wheel each player may take counts as yours (Snort, Wheel of Misfortune); Wheel and Deal draws you
  1, not 8; a trigger that sacrifices another creature to draw (Sephiroth), Tibalt's Trickery and
  Hunter's Insight count no draw. On the corpus decks this moves commander by turn 4 by up to 3.7
  points (Aesi; Tatyova 3.0, Jhoira −1.8).
- An X spell the goldfish casts with the turn's last mana now draws what it draws (it spent the
  mana and drew nothing). Hydroid Krasis and Wan Shi Tong draw 2, half the X they're usually cast
  for (they read 3), and Windfall refills a hand to at least three, as opponents' hands are (it
  read 0). Mana by turn 8 moves by up to 0.15 on the corpus (Kinnan).

## 0.3.8

- `scout` takes a commander's name without quotes: `edh-scout scout jodah the unifier`.
- The config file's `[search]` section sets the defaults for `--brackets`, `--power`, `--rank`,
  `--weights`, `--fetch`, `--commanders`, `--max-price`, `--max-salt`, `--declared-only` and
  `--since` (brackets and power for `favorites` and `check` too, rank and weights for `favorites`).
  An option given on the command line still wins; a configured power band is dropped when `-b` is
  given, so it can't end up paired with brackets it wasn't meant for. `--no-declared-only` undoes a
  configured `declared_only` for one run. A bad value is reported when the config is read.

## 0.3.7

- The mana goldfish reads more mana cards right, found by checking how it reads the 1,500 most
  played mana and draw cards: Cabal Coffers and its kin make mana again (one more than they take in,
  once there are lands to pay for it; they made none); Vesuva, Multiversal Passage and Thran Portal
  make any of the deck's colours (they made none); Bloom Tender and Faeburrow Elder make a mana of
  each of their own colours (they were read as no mana at all); the Landscapes play as the fetch
  they are (Twisted Landscape, Shattered Landscape); Dryad Arbor can't tap the turn it's played; The
  World Tree makes {G} until there are six lands. Cards whose mana for other permanents is left out
  (Chromatic Lantern's colours for your lands) and lands whose paid search is left out (Myriad
  Landscape) are marked as approximate, as are lands using up depletion counters (Hickory Woodlot,
  Peat Bog), which couldn't be read before. On the corpus decks this moves commander by turn 4 by up
  to 1.2 points (Sultai Arisen) and how often colours held it up by up to 1.9.
- The mana goldfish reads card draw from Forge's scripts too, for the cards Scryfall's tags say
  draw: what a spell draws net of what it discards or puts back (Brainstorm 1, Mystic Confluence 3,
  a wheel about 4, Day's Undoing and Timetwister too), and whether a permanent draws every turn (an
  upkeep trigger, your own spells, your creatures entering: Dark Confidant, Kindred Discovery), once
  (Proft's Eidetic Memory, Kozilek, Butcher of Truth), or only on something a goldfish doesn't do
  (life gained, a death, an opponent's spell: The Gaffer, Morbid Opportunist, Sensei's Divining
  Top's way back to the library). On the corpus decks it moves mana on turn 4 by up to 0.12 and the
  draw it says it doesn't play by up to four cards.
- The count columns for `-T equipment` and `-T creatures` are headed `equip` and `creats`, as
  `planeswalkers` and `enchantments` already were `walkers` and `enchants`.
- `scout --max-salt` replaces the salt ceiling calibrated from the declared decks, as `--max-price`
  already replaced the price ceiling: above the ceiling it lets saltier decks in (it could only
  lower the cap before). The note on which decks are capped leaves out a ceiling a flag replaced.
- `--help` says what `--max-salt` and `--max-price` default to, that `$EDH_SCOUT_CACHE` and
  `$EDH_SCOUT_STATE` set `--cache-dir` and `--state-dir`, and names `check -c`'s value `COMMANDER`.

## 0.3.6

- The mana goldfish reads what cards do for mana from Forge's card scripts: what a mana ability
  costs and makes, when a land enters tapped, what a land search puts onto the battlefield and into
  hand, what a land fetches or returns as it enters. Across the 3,700 lands and ramp cards this
  changes about 250 readings, nearly all for the better: Thriving lands and Gates make the colour
  chosen for them, Burnished Hart costs its {3} to activate, Overgrowth adds {G}{G}, lands that
  enter tapped unless you control a basic land do, the New Capenna lands that sacrifice themselves
  for a basic (Riveteers Overlook) fetch it instead of making nothing, Selvala, Heart of the Wilds
  makes at least her own power, Castle Garenbrig's six {G} wait for the lands to pay for them, a
  search for someone else's land (Path to Exile) isn't ramp, and a storage land's or energy's mana
  isn't counted every turn (Crucible of the Spirit Dragon, Conversion Apparatus). `sync` downloads
  the scripts from Forge's latest release (~250 MB, only when Forge has released since; `sync
  --forge` for them alone); a Nix build reads nixpkgs' `forge-mtg` instead, and `[goldfish]
  forge_cards` or `EDH_SCOUT_FORGE_CARDS` can point at any. Without them, cards are read from
  oracle text as before.
- The details pane, `check` and the report say when the goldfish's numbers are doubtful, and why:
  the Mana label turns yellow (`≈ rough`) or red (`≈ poor`) when the ramp it doesn't play (mana
  engines, one-shot mana, the commander's own mana) or the mana sources it couldn't read would
  likely move the mana on turn 4 by more than 0.2. Cost reducers count among the engines, by their
  Forge scripts, though Scryfall's tags don't call them ramp (Animar, Goreclaw, Etherium
  Sculptor).
- The mana goldfish no longer counts a card drawn "whenever you attack" (Bonny Pall, Clearcutter)
  as a card every turn: a goldfish doesn't attack.

## 0.3.5

- The details pane, `check` and the exported report say how a deck's mana develops: a goldfish
  plays the deck 5,000 times on its own and reports how often the commander is out by turn 4, the
  mana on turn 4 against a land a turn, how often colours held the commander up, and the cards
  most often stuck on colours (when it's more than 0.5% of games). It names the ramp and card draw
  it doesn't play (Swamp doublers, cost reducers, Treasure), which its numbers leave out. In the
  browser it plays in the background, a deck at a time. `[goldfish] games` in the config file
  changes the number of games; 0 turns it off.

## 0.3.4

- The card database keeps each card's mana cost and the kinds of mana it makes, for the mana
  goldfish to come. It rebuilds itself once from the download on disk, with no request.

## 0.3.3

- Two runs saving the same file at once (the card or combo database during a `sync`, a cached
  page, a download) no longer leave it with both runs' bytes mixed together, or fail: each writes
  a temporary file of its own, and the last to finish replaces the file whole.
- Several runs creating or upgrading the deck database at once no longer fail with "database is
  locked" or "table deck already exists": the first does it and the others wait for it.

## 0.3.2

- Searching across commanders with a `-T` that asks for one particular card
  (`-T name:aetherspark=1`) starts from EDHREC's page for that card: the commanders it lists as
  playing the card most come first, sharing the `--commanders` slots with the theme ones.
- Searching across commanders widens when too few commanders have matching decks: the candidates
  past `--commanders` wait in reserve and are scanned 5 at a time, and each commander's share of
  the fetches follows how many of its decks pass the `-T` filters, not only its table. A commander
  counts as a miss after 3 failing decks, none passing, and the search widens at most every 5
  fetched decks: `--miss-after N` and `--widen-every N` (0: never), or `miss_after` and
  `widen_every` in the config file's `[search]`, change them.
- Colour searches take a number, as on Scryfall: `c=3` is exactly three colours, `c>=4` four or
  more, and `-T 'c>=wu c=3=5+'` asks for five three-colour cards with white and blue.
- A colour search (`c=w`, `c=3`) takes a double-faced card as all its faces' colours together:
  Plargg // Augusta (red, then white) is red-white, and Gwen Stacy // Ghost-Spider (red, then
  white, blue and red) a three-colour card. It was the front face's alone. Scryfall matches each
  face on its own instead. The card database rebuilds itself once from the download on disk.
- In a `-T` like `'t:creature mv=3'` or `'c>=wu c=3'`, the last `=` is part of the search, as it
  already was when the search was only `mv=3`; it was taken for the range (exactly 3) and the
  search for `t:creature mv`, where a bare `mv` means a name containing "mv".
- A `-T` whose `=` belongs to the search (`c=w`, `mv<=2`) and so has no range says that it only
  counts, with how to filter (`-T 'c=w=1+'`): before `scout` or `check` starts and in the
  browser's status line.

## 0.3.1

- The Aetherspark counts as an artifact, as EDHREC files it, not a planeswalker: in the decklist's
  grouping and in which decks a `-T` fetches first.
- EDHREC's counts (`-T planeswalkers=10+`, `-T creatures=..5`) get a count column too, like every
  other `-T`: counted in the decklist the way EDHREC files cards, listed in the details and marked
  in the decklist. They still filter on EDHREC's own count.
- Each `-T` has a colour of its own, for its column, its line in the details and its marks in the
  decklist; a card several `-T` count gets a mark for each.

## 0.3.0

Breaking: the deck database moves to schema 3 (for favorites), and older versions refuse it from
then on. To go back, delete `decks.sqlite`: decks are read again from the page cache while their
pages last, and the favorites are lost.

- Mark decks as favorites with `*` in the browser: they come first in every scout that includes
  them, and `F` shows only them.
- `edh-scout favorites` lists every favorite, across commanders.
- The browser's key hints fit the terminal: `↑↓` dropped, two shortened, and the least needed left
  out when it's narrow.
- The browser's `#` column grows past 999 instead of cutting the number off.

## 0.2.0

- The Rust rewrite, and everything up to the `v0.2.0` tag (no changelog was kept before).
