# Blind usability testing of the browser

`ux.sh` runs edh-scout's browser in a terminal of its own for an agent that sees only the screen:
its own virtual display (Xvfb), tmux server and fresh copy of the deck database for every tester,
offline from the cache, so several testers can run at once and nothing they do lasts. A tester gets
three scripts in its folder, `start.sh`, `keys.sh` and `look.sh` (the screen as text, and a
screenshot for the colours and the cursor), and is told not to read anything else.

```sh
ux.sh setup  RUN BINARY DECKS CACHE     # once per run: tools, binary, data
ux.sh tester RUN NAME COLS ROWS ARGS…    # a tester; UX_BIN=path tests another build
RUN/NAME/start.sh; RUN/NAME/keys.sh c Down Enter; RUN/NAME/look.sh
ux.sh stop   RUN [NAME]
```

It needs tmux, xterm, ImageMagick's `import` and Xvfb: from `PATH`, or from nixpkgs when one is
missing (and DejaVu Sans Mono, from nixpkgs if fontconfig doesn't know it). `RUN` is any folder
outside the repository; runs are big (a copy of the deck database per tester) and disposable.

The data: `DECKS` is a deck database. Look for a big `*.sqlite` in the repository first, usually
untracked and often several: the biggest whose `deck` table has rows is the most like a real
user's. `CACHE` is edh-scout's cache folder (it holds `cards.json.gz`), also often an untracked
folder in the repository. The app runs `--offline` from it, so a test needs nothing from EDHREC.

## The workflow

`../tui-blind-rating.js` uses it to rate the browser across the use cases we know of, each at the
sizes where its layout changes: one commander's decks, a package of cards across commanders and
for one commander, favorites, `check` on a decklist, a narrow portrait terminal, and ranking. Each
tester rates as one kind of user, for that user's goals: a part of the screen those goals don't
need isn't marked down for it. Reported bugs are reproduced with the code at hand, and the report
weighs the use cases against each other (the room the deck list wants is the room the details
need). Run it after a change to the browser, with `focus` saying what changed, and again after
fixes until every scenario the change touches rates 8 or more on how easy its goals were.
`variants` compares builds blind, as for a layout trial. `decks`, `cache`, `root` and `base` say
where things are when the defaults (found as above) won't do.

A last step looks back over the run for the workflow's own sake: scenarios or goals that misled
testers, offline gaps, harness trouble, cost. It changes nothing; its suggestions come back with
the report, and the ones worth doing go in `TODO.md` under *The blind rating workflow*. Reports
worth keeping go in `reports/` here.

What a tester can't do offline: anything that needs a page never cached (a search across
commanders by card type needs EDHREC's most-built commanders, say). The workflow drops a scenario
whose search doesn't start, and says so.
