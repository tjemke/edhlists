# TODO: the mana goldfish

Next steps for the mana goldfish (`crates/edh-goldfish`): its card readers, its game and how far
its numbers can be trusted. The blind audits behind most of these are in `notes/audit`; the
plan the Forge script reader was built from is `notes/forge-scripts-plan.md`. Everything else
is in the workspace's `TODO.md`.

## Worth doing

- [ ] **Draw the script reader still gets wrong.** Since 0.3.7 draw is read from Forge's scripts
  (`draw` in `crates/edh-goldfish/src/forge_profile.rs`); against the blind audit's 461 draw-tagged
  cards it agrees on 392 (the oracle reader on 358). Left: Tempt with Bunnies reads draw 4 (its
  `DBDraw2 | NumCards$ X`, `X` being `Number$0` that the opponents' repeat raises, goes through
  `amount()` as a variable 3; reading `Number$` literally broke Minds Aglow, whose join-forces count
  you pay for yourself, so it needs telling the two apart). Combustible Gearhulk's other is right
  by the opponent-choice ruling but only because `drawn()` has no `GenericChoice` case. Lodestone
  Bauble's draw for "that player"; a split card's second half (Expansion // Explosion's X draw);
  Struggle for Project Purity's upkeep draw (a mode chosen as it enters). `every_turn()` takes "it
  or another X you control entering" as every turn even when X is a creature type (Unesh,
  Criosphinx Sovereign's Sphinxes: a draw engine since 0.3.12 read its piles; should be draw 2
  once). *Small* each; none moves the corpus.

- [ ] **Saga chapters are read one at a time.** `draw` (`forge_profile.rs`) takes the first chapter
  that nets a draw and ignores the others: The Flame of Keld (20,538) reads draw 2, though chapter I
  discards the hand first (a loss). Net the chapters together. Separately, `amount()` takes
  `Count$Compare` (a fixed number under a condition) as a variable 3: Nightmares and Daydreams
  (18,892) reads 3 where a goldfish gets 1 (twenty cards in a graveyard). *Small*; found checking
  0.3.9's Saga readings by hand (`crates/edh-goldfish/notes/audit/findings-2026-11-23.md`).

## Maybe

- [ ] **A draw that hangs on the hand's size takes its better way.** `drawn`'s `Branch`
  (`crates/edh-goldfish/src/forge_profile.rs`) takes the better of two ways unless the condition
  is on opponents or this turn. Conditions on your own hand still take the better way: Flubs, the
  Fool (6,218) reads as a draw engine, though with cards in hand it discards; Behold the
  Unspeakable (13,350) reads 4 where a hand of two or more gets 2. Read `Count$ValidHand`
  conditions as the hand a goldfish usually has (several cards). *Small*; nothing in the corpus,
  both cards rarely played.

- [ ] **Keep the mana goldfish to mana development, and add a mechanic only when it moves the
  numbers.** Its scope is lands, mana sources and what they cost, colours, land drops and plain
  card counts; combat, opponents, graveyards, the stack and commanders' own abilities are out.
  What it leaves out is weighed in the deck's confidence (`crates/edh-goldfish/src/doubts.rs`:
  per early card, mana engines 1, one-shot mana and sources counted as one that grow with the
  board ½, other Tagger ramp ¼; rough from 2, poor from 5) and named under the numbers. A mechanic earns its place when it moves commander-by-T4 by
  more than 2 points or mana on T4 by more than 0.2 on some deck in `tests/data/decks` (add the
  deck that shows it). Within scope and not played yet, roughly by how much they'd move the
  numbers: Treasure makers and rituals (one-shot mana: `TokenScript$ c_a_treasure…`,
  `A:SP$ Mana`); extra land drops (`AdjustLandPlays$`: Explore, Oracle of Mul Daya, Druid
  Class) and lands from the library's top or graveyard; suspend (`K:Suspend`: Mox Tantalite, Sol
  Talisman are never cast now); counter mana (Pentad Prism, Crystalline Crawler; the Vivid lands
  and Sphere of the Suns count as lasting); untapping snow lands (Sculptor of Winter, Rime
  Tender); exile-and-play counted as draw; tutors for lands or rocks; Fabled Passage's untap with
  four lands. Simplified as read: mana only some spells may use counts as any (not counting it
  was tried and was worse, since the commander is often what it pays for); a colour chosen as it
  enters, or reflected from other lands (Exotic Orchard), is any of the deck's; mana that grows
  with the board (Urza's lands, Cabal Coffers, Priest of Titania) counts as one, or as the
  creature's own power when it's the greatest power among your creatures (Selvala); X in a land
  search is two; a Saga's later chapter comes at once; a search for snow or nonbasic lands
  (Into the North) finds any land; a rock's filter taking in more than one mana counts from the
  start (a land's waits for the lands to pay for it); mana that grows with the board and takes mana
  in (Cabal Coffers) counts as one more than it takes in; a land taking a basic type as it enters,
  or copying another (Vesuva), makes any of the deck's colours; mana of each colour among your
  permanents (Bloom Tender) counts as its own colours; a land that taps for mana or sacrifices
  itself for a land for free plays as the fetch, and one whose search costs mana (Myriad
  Landscape) as the mana land, its search left out; colours a card gives other lands (Chromatic
  Lantern, Abundant Growth) are left out, as is River of Tears' {B} after a land drop. Ramp is cast
  before the commander whatever it costs (Lord of the Forsaken at 5 ahead of Kotis at 3: 1.2 points
  of Sultai Arisen's commander-by-T4). *Small* each.

- [ ] **Reconsider how strict the goldfish's confidence is, now that its card readings are
  audited.** Since cost reducers count as mana engines (weight 1, 0.3.6), 18 of the 27 corpus
  decks read poor, 6 rough and 3 good, which may make "poor" too common to notice. Kept as is on
  2026-11-22 until the blind audit (`crates/edh-goldfish/notes/audit`) had fixed the misreads, which 0.3.7
  did; look again at the weights and the rough-from-2/poor-from-5 cut-offs in
  `crates/edh-goldfish/src/doubts.rs`, against the corpus (33 decks) and the audit's findings.
  *Small.*

- [ ] **Mana the goldfish doesn't play yet, found by the blind audit (2026-11-22).** Each needs the
  stopping rule: mana from a planeswalker's `+` ability (Chandra, Torch of Defiance) or a
  main-phase trigger (Hulking Raptor); counter-limited mana without {T} (Wall of Roots); digging
  until a land onto the battlefield (Clifftop Lookout); a modal spell's land mode (Archdruid's
  Charm); the land-ramp half of adventures, omens and prepare cards (Beanstalk Giant, Bloomvine
  Regent, Studious First-Year). `crates/edh-goldfish/src/forge_profile.rs`. *Small* each; none in
  the corpus yet.

- [ ] **Decide whether a draw a card sets off itself through life paid or its own bounce repeats.**
  Vilis, Broker of Blood (1,135): its "{B}, Pay 2 life" sets off its LifeLost draw. Dour Port-Mage
  (1,562): its own bounce sets off its leave-the-battlefield draw. `every_turn()`
  (`crates/edh-goldfish/src/forge_profile.rs`) has no LifeLost case and takes `ChangesZone` only
  with `Destination$ Battlefield`; `own_triggers` is followed only for RingTemptsYou and
  CounterAdded. The 11-25 self-set-off ruling says engine, but 11-22 called Vilis-as-engine the
  misread; `crates/edh-goldfish/notes/audit/brief.md` lists it as open. *Small.* Borderline in the fourth
  audit (`findings-2026-11-29.md`).

- [ ] **Pin forge-cardsfolder 2.0.16 in the flake.** The fourth audit's census was read from
  forge-2.0.16, but `flake.lock`'s nixpkgs still gives forge-mtg 2.0.15 (`nix eval --inputs-from .
  nixpkgs#forge-mtg.version`), so the audited scripts aren't the ones a fresh `nix build` ships.
  Touches `flake.nix`/`flake.lock` (a nixpkgs bump, or an override of forge-mtg's src). *Small*,
  but a nixpkgs bump moves everything else too.

## Considered, probably not

- **Play the engines decks are built around in the mana goldfish.** Swamp doublers (Crypt Ghast,
  Nirkana Revenant, Bubbling Muck), Forsaken Monument's {C}, cost reducers (Etherium Sculptor,
  Foundry Inspector, Ugin the Ineffable), affinity and improvise (Thoughtcast, Kappa Cannoneer),
  Blinkmoth Urn, Koth's Mountain mana, commanders' own mana (Urza's "tap an artifact: add {U}",
  K'rrik's life for {B}). Out of the goldfish's scope (see the item on keeping to mana
  development): they need board state and per-turn effects in `game.rs`, which is where it would
  turn into a rules engine. The Mana block weighs the ones in a deck and says when they make its
  numbers rough or poor, so they aren't taken for more than they are.
