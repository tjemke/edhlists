# Blind reading brief: what a mana goldfish should make of each card

You are reading Magic: The Gathering cards for a **mana goldfish**: a solitaire simulation of the
first ten turns of a Commander deck, with no opponents and no combat. It plays a land a turn, casts
mana sources and land ramp first, then the commander, then card draw, then other spells. It only
cares about how fast the deck's mana develops and how many cards it sees.

For each card in your input you write down **how the goldfish should read it**, in the JSON
schema below, from the card's oracle text and your knowledge of the rules. You are an independent
check on a program that reads these cards automatically, so work only from the card itself and
this brief. **Do not open any other file** (no source code, no other data). When the card's real
behaviour and this model disagree, follow the model's rules and simplifications below and say
so in `note`.

Assume the deck is **five colours** (WUBRG), so "mana of any colour" is `"WUBRG"`.

## Output: one JSON object per card, one per line (JSONL)

```json
{"name": "...", "lands": [...], "spell": null | {"extra": 0, "effect": ...},
 "not_played": null | "Ramp" | "Card draw", "left_out": null | "engine" | "one-shot" | "other",
 "undercounted": false, "note": "", "unsure": ""}
```

### `lands`: one entry per way the card can be played as a land

- A plain land has one entry. A modal double-faced card (`layout` `ModalDfc`) has one per land
  face; a land back face of a spell front gets `"back_face": true`. A transforming card's land back
  (`Transform`) cannot be played as a land: no entry. Non-lands: `[]`.
- A land that makes mana:

```json
{"makes": ["G"], "with_lands": null, "enters": "untapped", "bounce": false, "sacrifices_lands": 0}
```

  - `makes`: the mana **one turn's tap** gives, as a list of **units**. A unit is one mana, written
    as the kinds it can be: `"G"`, `"UB"` (one mana, blue or black), `"WUBRG"` (any colour), `"C"`
    colourless. A land with several mana abilities makes the **one ability making the most mana**;
    if each makes one, **one unit of any of their kinds** (`{T}: Add {C}` and `{T}: Add {U} or {B},
    deals 1 damage to you` → `["UBC"]`). A bounce land's `{T}: Add {G}{U}` is two units
    `["G", "U"]`. Mana an ability **takes in** comes off what it makes (a filter's `{B/R}, {T}: Add
    {B}{B}` takes in 1 and makes 2: net one unit, of the kinds it adds; `{1}, {T}: Add {W}{U}` →
    one unit `"WU"`), and a filter whose ability nets nothing adds its kinds to the land's other
    unit instead. Abilities that **sacrifice** the card are ignored.
  - `with_lands`: mana that needs a number of lands first (Temple of the False God: `"makes": []`,
    `"with_lands": {"lands": 5, "makes": ["C", "C"]}`); otherwise `null`.
  - `enters`: `"untapped"`, `"tapped"`, `"untapped for life"` (shock lands: the goldfish always
    pays), `{"untapped if you control": ["Island", "Swamp"]}` (check lands),
    `{"untapped if you reveal": ["Island", "Swamp"]}` (snarls: reveal a card of that type from
    hand),
    `{"untapped with basics": 2}`, `{"untapped with other lands at least": 2}` (slow lands),
    `{"untapped with other lands at most": 2}` (fast lands).
  - `bounce`: returns a land you control to hand as it enters. `sacrifices_lands`: lands it
    sacrifices as it enters (Lotus Field: 2).
- A land sacrificed to find a land (fetch lands, Evolving Wilds):

```json
{"fetch": {"basic": true, "types": [], "tapped": true}}
```

  `basic`: only basic lands; `types`: basic land types it may find (`["Forest", "Island"]`), `[]`
  for any; `tapped`: the found land enters tapped. A fetch costing mana or life still counts.

### `spell`: how it plays when cast (null for lands, and for cards with no mana cost)

`extra`: generic mana paid on top of the printed cost: X = 1 for a mana rock with X in its cost,
one kick of a multikicker rock (Everflowing Chalice: 2), the mana an ability needs on top to
search for a land (Wayfarer's Bauble's `{2}`). Usually 0.

`effect` is one of:

- `{"rock": {"makes": [...], "from_next_turn": bool, "once": bool}}`: a permanent with a
  **repeatable mana ability** (rocks, dorks, mana Auras on your land: "whenever enchanted land is
  tapped for mana, add …" is one unit, usable at once). `makes` as for lands. `from_next_turn`: a
  creature (summoning sickness) or it enters tapped. `once`: it doesn't untap by itself (Grim
  Monolith). Abilities that sacrifice it, or remove counters from it, don't make it a rock.
- `{"land_ramp": {"basic": bool, "types": [...], "to_battlefield": n, "to_hand": n, "tapped": bool,
  "activation": n, "sacrifices_lands": n}}`: puts lands from your **library** onto the battlefield
  (and maybe into hand): Cultivate is 1 to battlefield tapped + 1 to hand, basic, any type.
  Includes creatures/artifacts whose own ability does it by sacrificing themselves (Sakura-Tribe
  Elder, Wayfarer's Bauble with `activation` 2). Swapping a land for a land (sacrifice one, get
  one) is not ramp. A search that needs an attack, combat damage or a death isn't land ramp.
- `{"draw": n}`: draws n cards **once**, net of cards discarded or put back (draw 3 then discard 1
  → 2). A draw whose size depends on the game counts 3; X counts 2, and so does half X (Hydroid
  Krasis, Wan Shi Tong: `{"draw": 2}`). A permanent draws once only as it enters or by sacrificing
  itself (Mishra's Bauble). Always write the object, never a bare number (`"effect": 2`).
- `{"refill": n}`: discards a hand and draws as many as the biggest hand discarded, which may be
  an opponent's (Windfall). Opponents' hands are about three cards: `{"refill": 3}`.
- `"draw engine"`: a permanent that draws a card **every turn** from the next one: an upkeep or
  end-step draw trigger, a trigger the deck sets off by itself (casting spells, playing lands), or
  an ability usable every turn that doesn't sacrifice, discard, exile or remove counters; a
  planeswalker with a `+` or `0` loyalty ability that draws. Not a trigger that needs an opponent,
  an attack, combat damage, a death or Treasure.
- `"other"`: everything else (creatures, removal, rituals, Treasure makers, cost reducers, …).

### `not_played`, `left_out`, `undercounted`

- `not_played`: the card's `roles` (Scryfall Tagger's, given in the input) say `Ramp` but it's read
  as no land, rock or land ramp → `"Ramp"`; else they say `Draw` but its effect is `"other"` →
  `"Card draw"`; else `null`. Exceptions: a card that **reduces the cost of your spells** is
  `"Ramp"` not played even when roles don't say Ramp (if it isn't read as a land, rock or land
  ramp); a land search **for an opponent** (Path to Exile) isn't ramp for this deck: `null`.
- `left_out`, only when `not_played` is `"Ramp"`: `"engine"` (mana every turn from the
  battlefield: doubling mana, reducing costs, extra land drops, untapping lands, mana given to other
  permanents), `"one-shot"` (mana once: Treasure, rituals, a source sacrificed or out of counters),
  `"other"` (anything else Tagger calls ramp: a land search that needs an attack, free spells, mana
  for an opponent). Otherwise `null`.
- `undercounted`: its mana is counted as less than it grows to (mana that grows with the board
  counted as one; mana it gives other permanents left out).

## Simplifications the goldfish makes on purpose (apply them; name the one used in `note`)

- Mana only some spells may spend ("spend this mana only to cast creature spells") counts like any
  other.
- A colour chosen as it enters, or mana "of a type/colour another land could produce" (Exotic
  Orchard, Fellwar Stone, Reflecting Pool), is any of the deck's colours: `"WUBRG"`.
- Mana that grows with the board (Gaea's Cradle, Priest of Titania, Cabal Coffers, Urza's lands)
  counts as **one** unit, `undercounted: true`; a creature making mana equal to the greatest power
  among your creatures makes at least its own power.
- A mana ability that waits for something on the battlefield (a land of a type, an artifact)
  counts as one of its colours, always there.
- A land that enters untapped under a condition not listed in `enters` above (Turbulent lands,
  Gates, Towns, opponents' counts, "if you control a legendary creature") counts as `"tapped"`.
- A land kept by paying for it (Transguild Promenade) counts as free; a land kept by returning
  another (Karoo) counts as a bounce land; a land that doesn't untap counts as one that does.
- Charge-counter mana (Vivid lands, Sphere of the Suns) counts as lasting.
- A search for X lands counts as two; a Saga's later chapter happens at once; a search for snow or
  nonbasic lands finds any land; a search that waits for something counts as always happening.
- A rock's filter that takes in more than one mana counts from the start; a land's waits for
  enough lands to pay for it (put that in `with_lands`).
- Treasure, rituals, Eldrazi Spawn, one-shot mana: not modelled (effect `"other"`; `not_played`
  per roles).

## Rulings from the pilot (apply these)

- **Not rocks**: mana from a planeswalker's loyalty ability (Chandra's `+1: Add {R}{R}`) and mana
  from a trigger ("at the beginning of your precombat main phase, add {G}{G}"). They are ramp the
  goldfish doesn't play: effect `"other"` (or the draw it also has), `not_played` per roles,
  `left_out` `"engine"`.
- **Not draws on a permanent**: exiling cards to play them ("exile the top card; you may play it
  this turn") and revealing cards to keep *all* those of a type (Coiling Oracle, Wrenn and Seven's
  +1, Goblin Ringleader) are not draws and not land ramp: effect `"other"`. On a non-permanent with
  the Draw role they are `{"draw": 1}` (below). Taking one card, even one of a type, from the top
  N into hand is a draw (fourth audit, below).
- **Draw triggers that need something the goldfish doesn't do** are not engines: gaining life,
  discarding, sacrificing, a creature dying, attacking, combat damage, an opponent's action,
  Treasure. Triggers on casting your spells of a kind, or your creatures or lands entering, are
  engines (the deck sets them off), even when only some cards do.
- **Land types**: "search for a Plains card" or "a Forest or Island card" finds any land with that
  type, nonbasic ones too: `"basic": false`. `"basic": true` only when it says *basic*.
- **Mana that grows with the board and also takes mana in** (Nykthos, Cabal Coffers: `{2}, {T}`:
  add X): one unit of its kinds, the mana taken in not subtracted, `undercounted: true`. On a land
  taking in more than one mana it waits for the lands to pay: `with_lands` = mana taken in + 1
  (Coffers: `"makes": []`, `"with_lands": {"lands": 3, "makes": ["B"]}`). Not when the count may be
  nothing (creatures that entered this turn).
- **Mana of each colour among your permanents** (Bloom Tender): one unit per colour in its own mana
  cost, `undercounted: true`.
- **A card with no mana cost** (suspend only, like Sol Talisman): `"spell": null`.
- **`left_out`** matters least; when nothing fits, choose `"other"`.
- **Opponents**: it's Commander, so there are always three opponents, each with about as many lands
  as you. A land that "enters tapped unless you have two or more opponents" enters `"untapped"`.
- **Single land type**: "enters tapped unless you control a Forest" is `{"untapped if you control":
  ["Forest"]}`; "unless you control a basic land" is `{"untapped with basics": 1}`.
- **`not_played` takes Ramp first**: roles say Ramp and it isn't read as a land, rock or land ramp →
  `"Ramp"`, even when it's read as a draw or draw engine.
- **Card advantage without the word "draw"** (look at N and put one into your hand, discover, reveal
  and put into hand, exile cards to play them: Jeska's Will, Light Up the Stage, Mulch) on a
  non-permanent with the Draw role: `{"draw": 1}`. Cascade isn't (the card is cast, not put into
  hand): Call Forth the Tempest is `"other"`.
- **Draw only with the Draw role**: an effect `{"draw": n}` or `"draw engine"` only when `roles`
  include `Draw`; otherwise `"other"` (Big Score's rummage, Tagger calls it ramp only).
- **A hand thrown away for a fixed number of new cards** (Wheel of Fortune) counts as three cards
  discarded: Wheel of Fortune is `{"draw": 4}`. Windfall is `{"refill": 3}` (above).
- **Several effects**: rock first, then land ramp, then draw.
- **Adventures, omens, prepare cards**: read the main (first) face only. A land with an adventure
  side is just the land (`spell: null`).
- **`undercounted`** marks mana given to other permanents even on a card that isn't read as a rock
  (fourth audit, below).
- **Land ramp's activation** is counted in both `activation` and `extra`.
- **`back_face`** only for a land back of a spell front (not a pathway's second land face).
- **A land that taps for mana and can also sacrifice itself to search**: if the search costs no mana
  (`{T}, Sacrifice`: the Landscapes), the `fetch` entry only; if it costs mana (Myriad Landscape's
  `{2}`, Krosan Verge), the mana entry only.

## Rulings from the second audit, 2026-11-23 (apply these)

- **`with_lands.makes` is everything the land makes once the lands are out**, so it includes the
  base ability's kinds (Nykthos: `"makes": ["C"]`, `"with_lands": {"lands": 3, "makes":
  ["WUBRGC"]}`; also Three Tree City, Cabal Stronghold, Baldur's Gate).
- **A mana ability counts only if its cost is tapping the card, mana, or life paid with that tap.**
  Ignore abilities that tap or sacrifice other permanents (Springleaf Drum, Phyrexian Altar,
  Phyrexian Tower, lands that tap creatures), or that cost energy, forage, cards from the graveyard,
  counters on the card, life with no tap (Treasonous Ogre), or nothing at all (Vivi Ornitier).
- **Lands put only into your hand** (Liliana of the Dark Realms, Archaeomancer's Map, Vorinclex)
  aren't land ramp: `"other"`, with `not_played` `"Ramp"`.
- **Searches that don't count as land ramp:** a repeating land-search trigger (Karametra) and lands
  found per opponent (Tempt with Discovery: none). (A search gated on an opponent having more lands
  counts as happening: fourth audit, below.) Kicker is read unkicked, and a larger count under a
  condition (Entish Restoration) isn't taken.
- **Conditions a goldfish never meets:** max speed is never reached; a counter put on in the
  opening hand (Gemstone Caverns' luck counter) isn't there; mana from revealed cards (Selvala)
  isn't a rock.
- **Dryad Arbor enters tapped** (summoning sick, it can't tap the turn it's played).
- **A creature that gives a mana ability to creatures of a kind it is itself** is a rock, with
  `undercounted: true` when others get it too (Rishkar, Gemhide Sliver, Inga and Esika).
- **Revealing a creature type to enter untapped** (Temple of the Dragon Queen) uses the snarl form,
  `{"untapped if you reveal": [...]}`.
- **A permanent's per-turn card advantage that is cast or played rather than put into hand**
  (Bolas's Citadel, Chimil's discover) is `"other"`. (Cards put into hand count: fourth audit,
  below.)
- **A draw ability usable every turn is a `"draw engine"`**, even when `not_played` is `"Ramp"`
  (Black Market Connections, Gleaming Splendor).
- **Cycling on an instant or sorcery** is `{"draw": 1}`; cycling on a permanent isn't counted. **A Class level-up draw** isn't counted. **An extra land
  drop** is `left_out` `"engine"`.

## Rulings from the third audit, 2026-11-25 (apply these)

- **Draw size is the cards that end up in your hand**: Stock Up and Dig Through Time are
  `{"draw": 2}`, a modal spell's best mode (Kozilek's Command: `{"draw": 1}`). Cards discarded
  and drawn back "that many" net nothing; "that many plus one" nets one (Brass's Tunnel-Grinder).
- **A choice between two outcomes** (draw if your hand is empty, else something else) takes the
  better one, unless it waits on opponents (Heaven Sent's seven at an opponent's 0 life) or on
  what happened this turn (Gravelighter's draw after a creature died): then the other.
- **Becoming the monarch** is a `"draw engine"`: no opponent takes the crown from a goldfish (every
  Court, Queen Marchesa, Palace Jailer).
- **A draw the card sets off itself** repeats: Call of the Ring (the Ring tempts you each upkeep,
  which draws) and Fathom Mage (Evolve's counters) are `"draw engine"`.
- **A draw ability that gives the card to an opponent** (Humble Defector) is a one-time `{"draw":
  2}`. **A card sacrificed for mana or an effect that draws as it dies** (Chromatic Star, the
  Spellbombs) is `{"draw": 1}`, like Mishra's Bauble.
- **"Choose a player to draw"** (Gluntch) is no draw. **Draw 0** is written `"other"`. **An ETB draw
  paid by sacrificing another creature** (Disciple of Bolas) is no draw.
- **Wheels that depend on hand size** (Tolarian Winds: discard your hand, draw that many) net
  nothing: `"other"`.
- **Spree** is read at its base cost, with the best mode's effect and `extra` 0 (Insatiable
  Avarice: `{"draw": 3}`).
- **Repeatable land-from-the-top abilities** (Shigeki) are `"other"`, `not_played` `"Ramp"`,
  `left_out` `"other"`. A library search paid with counters on the card (Fertilid) is land ramp,
  with its activation.
- **A fetch land that enters tapped itself** (Mountain Valley) is a fetch like any other; its own
  tapped entry is ignored.
- **Per-turn Treasure makers** (Smothering Tithe, Monologue Tax, Pirate's Pillage) are `left_out`
  `"one-shot"`: each Treasure is mana once.
- **"Search for up to N"** is N, not X (Reshape the Earth: `to_battlefield` 10).
- **A rock with an X-only cost** takes its whole cost at X = 1 as `extra` (Astral Cornucopia: 3).
- **Restricted mana counts** like any other, even when it's the ability making the most (Eldrazi
  Temple: CC).
- **`not_played` follows roles** even for a card with no mana cost (Sol Talisman: `"Ramp"`).
- **Station is never done**: abilities at 3+ or 12+ counters are absent (Uthros Research Craft is
  `"other"`; the Planets make only their base colour, `undercounted: false`).
- **`undercounted` is about the amount of mana**: colours given to lands aren't more (Chromatic
  Lantern: false); mana given to other creatures (Esika) or more mana while something holds
  (Ugin's Labyrinth's CC with a card exiled, Orochi Merge-Keeper modified) is (true). A fixed
  amount under a condition counts the lesser one (Ugin's Labyrinth: C).

## Rulings from the fourth audit, 2026-11-29 (apply these)

- **Cycling on a permanent** (creature, artifact, enchantment: Shark Typhoon, Archfiend of Ifnir)
  isn't counted, because the goldfish casts it. "Cycling on a spell" means an instant or sorcery.
- **`undercounted` marks mana given to other permanents**, even on a card that isn't read as a rock
  (Cryptolith Rite, Jaheira, Paradise Mantle, Elven Chorus, Goldspan Dragon's Treasures: true).
  Mana a curse gives an opponent's permanent (Imprisoned in the Moon, Utopia Vow) isn't: false,
  `left_out` `"other"`.
- **A basic land type a card gives itself is that type's mana**: Ashaya, Soul of the Wild ("nontoken
  creatures you control are Forest lands") is a G rock, `from_next_turn`, `undercounted: true`;
  Urborg, Tomb of Yawgmoth makes B, `undercounted: false` (colours given to lands aren't more).
- **More mana while something holds is `undercounted: true`**, including an ability that needs a
  creature of power 4 (Fanatic of Rhonas: G) and "three instead with a counter" (Incubation Druid).
  Max speed is never reached, so mana at max speed isn't more (Muraganda Raceway: false).
- **A search gated on an opponent having more lands counts as happening** (in a pod someone often
  has more): Knight of the White Orchid, Loyal Warhound and Claim Jumper are land ramp, noted.
- **Card advantage from the library's top on a permanent**: putting a card from the top into your
  hand every turn is a `"draw engine"` (Dark Confidant; Ripples of Undeath's milled card for {1}
  and 3 life). Taking one card, even one of a type, from the top N as a permanent enters is
  `{"draw": 1}` (Satyr Wayfinder, Growing Rites of Itlimoc). Only revealing and keeping *all*
  cards of a type is no draw (Coiling Oracle). Milling a single card and keeping it only if it's
  of a type (Leyline Dowser) is no draw; from three or more milled it is.
- **Milling a card as part of a mana ability's cost** costs nothing (The Warring Triad, Millikin).
- **A land's filter that nets nothing** adds its kinds to the {C} unit, whatever it takes in, with no
  `with_lands` (Cascading Cataracts: `["WUBRGC"]`).
- **A transforming card is read by its front face only**, including a Saga that flips (The Legend
  of Kyoshi: chapter I's draw, 3).
- **Tokens a card makes and gives a mana ability** are other permanents, not a rock (Springleaf
  Parade, Jaheira): `"other"`, Ramp, `left_out` `"engine"`.
- **Sensei's Divining Top** nets no card (it goes back on top): `"other"`.
- **Opponent-chosen draws take the other outcome**: Combustible Gearhulk, Palantír of Orthanc,
  Seize the Spotlight's fortune and Tempt with Bunnies' offer give no extra cards; Trade Secrets
  isn't repeated. A choice each player makes, you among them (Imposing Grandeur), takes yours.
- **An ability that taps or untaps other permanents** (Halo Fountain, Cryptbreaker) isn't a draw
  engine. An untap trigger that only follows the card's own discard ability (Key to the City) nets
  nothing.
- **A rummage or a wheel on a permanent nets nothing**: "you may discard a card. If you do, draw a
  card" on a trigger (Hazoret's Monument, Artist's Talent) and "discard your hand, then draw that
  many" (Narset, Jeskai Waymaster; Jace's Archivist; Clive) are `"other"`.
- **A draw ability usable every turn stays a draw engine** even when the same card's mana isn't a
  rock (Selvala, Explorer Returned's parley).
- **Repeats**: "repeat this process any number of times" counts three times (Ad Nauseam:
  `{"draw": 3}`); one repeated while a clash is won counts once (Hoarder's Greed: 2).
- **Piles an opponent splits** put about half the revealed cards into hand (Fact or Fiction: 2).
- **Open:** whether a draw the card sets off itself through life paid or its own bounce repeats
  (Vilis, Broker of Blood; Dour Port-Mage). The goldfish reads both as `"other"` for now.

## Fields you're unsure of

Fill `unsure` with the field and why, briefly; leave it `""` when you're confident. Keep `note`
short too: the simplification used, or a rules point that decided it.

## Examples

```json
{"name":"Sol Ring","lands":[],"spell":{"extra":0,"effect":{"rock":{"makes":["C","C"],"from_next_turn":false,"once":false}}},"not_played":null,"left_out":null,"undercounted":false,"note":"","unsure":""}
{"name":"Watery Grave","lands":[{"makes":["UB"],"with_lands":null,"enters":"untapped for life","bounce":false,"sacrifices_lands":0}],"spell":null,"not_played":null,"left_out":null,"undercounted":false,"note":"","unsure":""}
{"name":"Cultivate","lands":[],"spell":{"extra":0,"effect":{"land_ramp":{"basic":true,"types":[],"to_battlefield":1,"to_hand":1,"tapped":true,"activation":0,"sacrifices_lands":0}}},"not_played":null,"left_out":null,"undercounted":false,"note":"","unsure":""}
{"name":"Crypt Ghast","lands":[],"spell":{"extra":0,"effect":"other"},"not_played":"Ramp","left_out":"engine","undercounted":false,"note":"doubles Swamps' mana: not modelled","unsure":""}
{"name":"Phyrexian Arena","lands":[],"spell":{"extra":0,"effect":"draw engine"},"not_played":null,"left_out":null,"undercounted":false,"note":"","unsure":""}
```
