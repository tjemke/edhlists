"""Training and test sets for developing the package search ("decks that play most of these cards").

usage:
  dataset.py train --db all.sqlite --out datasets/train-NAME [--packages 60] [--seed 7] ...
  dataset.py test  --db all.sqlite --out datasets/test-NAME  [--count 8] [--seed N] ...
  dataset.py summary DIR

A **training set** comes from a deck database (edh-scout's, like all.sqlite): each package is 10
nonland cards from a random stored deck of a commander with many stored decks, cards that commander
plays in 15–80% of its decks and stored commanders play in under 8% of theirs on average. A deck
matches with 5+ of them. Ground truth is exact: for every stored commander, which of its decks
match. The set also keeps every commander's deck ids, so a simulator can sample decks without the
database (and the set doesn't drift as the database grows). Packages are split into train and
validation by seed commander: one seed's packages never land on both sides.

A **test set** is held out: packages from commanders with no decks in the database and 1,000+ on
EDHREC, drawn from EDHREC's 32 colour-identity lists (`--source year`: its past-two-years top 100). Each package is 10 nonland cards from the
commander's EDHREC page with 15–80% inclusion and synergy >= 0.15. There's no ground truth: test
sets are evaluated live, against EDHREC. A ledger (`--ledger`, default `datasets/ledger.json`)
records every commander used in a test set, and a new draw never repeats one, so each test set
judges only what was decided before it was drawn. Draw a new one for each decision.

Both snapshot the EDHREC pages a search would use (card pages' commander lists, commander pages'
inclusion), trimmed, so a set gives the same inputs later. Requests are paced like edh-scout's
(1 s on json.edhrec.com, 0.15 s on Scryfall) and cached under `--cache`.

Load them with `load_train(dir)` and `load_test(dir)`.
"""

import argparse
import datetime
import json
import os
import random
import re
import sqlite3
import sys
import time
import unicodedata
import urllib.error
import urllib.request
from collections import Counter
from typing import Any

FORMAT = 1
UA = "edh-scout-dataset (personal deck-browsing tool; sequential, cached requests)"
GAP = {"json.edhrec.com": 1.0, "api.scryfall.com": 0.15}
_last: dict[str, float] = {}
LAND_LISTS = {"lands", "utilitylands"}


# --- requests ----------------------------------------------------------------------------------


def _get(url: str, body: bytes | None = None) -> bytes:
    host = url.split("/")[2]
    wait = GAP.get(host, 1.0) - (time.time() - _last.get(host, 0.0))
    if wait > 0:
        time.sleep(wait)
    _last[host] = time.time()
    headers = {"User-Agent": UA, "Accept": "application/json"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    for attempt in range(3):
        try:
            return urllib.request.urlopen(
                urllib.request.Request(url, body, headers), timeout=60
            ).read()
        except urllib.error.HTTPError as e:
            if e.code in (403, 404):
                raise
            if attempt == 2:
                raise
        except OSError:
            if attempt == 2:
                raise
        time.sleep(2 ** (attempt + 1))
    raise AssertionError("unreachable")


def slugify(name: str) -> str:
    """EDHREC's page slug for a card or commander (edh-data's `text::slugify`)."""
    front = (
        unicodedata.normalize("NFKD", name.split(" // ")[0])
        .encode("ascii", "ignore")
        .decode()
    )
    front = front.lower().replace("'", "").replace("+", "plus-")
    return re.sub(r"[^a-z0-9]+", "-", front).strip("-")


def edhrec(cache: str, kind: str, slug: str) -> dict[str, Any] | None:
    """An EDHREC page (`cards`, `commanders`), cached; follows split-card redirects; None if missing."""
    path = os.path.join(cache, kind, f"{slug}.json")
    if not os.path.exists(path):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        try:
            data = _get(f"https://json.edhrec.com/pages/{kind}/{slug}.json")
        except urllib.error.HTTPError:
            data = b"null"
        open(path, "wb").write(data)
    page = json.load(open(path))
    if isinstance(page, dict) and "redirect" in page and "container" not in page:
        return edhrec(cache, kind, page["redirect"].rsplit("/", 1)[-1])
    return page if isinstance(page, dict) and "container" in page else None


def card_types(cache: str, names: list[str]) -> dict[str, str]:
    """Type lines from Scryfall (`cards/collection`, 75 at a time), cached; '?' if not found."""
    path = os.path.join(cache, "types.json")
    known: dict[str, str] = json.load(open(path)) if os.path.exists(path) else {}
    need = [n for n in dict.fromkeys(names) if n not in known]
    for i in range(0, len(need), 75):
        chunk = need[i : i + 75]
        body = json.dumps(
            {"identifiers": [{"name": n.split(" // ")[0]} for n in chunk]}
        ).encode()
        got = json.loads(_get("https://api.scryfall.com/cards/collection", body))[
            "data"
        ]
        by_front = {c["name"].split(" // ")[0]: c["type_line"] for c in got}
        for n in chunk:
            known[n] = by_front.get(n.split(" // ")[0], "?")
        os.makedirs(cache, exist_ok=True)
        json.dump(known, open(path, "w"))
    return {n: known[n] for n in names}


def is_nonland(type_line: str) -> bool:
    return type_line != "?" and "Land" not in type_line.split("//")[0]


# --- page snapshots ----------------------------------------------------------------------------


def card_page_snapshot(cache: str, card: str) -> dict[str, Any]:
    """What a search reads from a card's page: its top commanders with decks with the card and
    their deck counts, and the cutoff (fewest decks among them) that bounds an unlisted one."""
    page = edhrec(cache, "cards", slugify(card))
    rows = []
    if page is not None:
        for cl in page["container"]["json_dict"]["cardlists"]:
            if cl.get("tag") not in ("topcommanders", "newcommanders"):
                continue
            for v in cl["cardviews"]:
                if v.get("num_decks") and v.get("potential_decks"):
                    rows.append(
                        {
                            "slug": v["sanitized"],
                            "name": v["name"],
                            "num_decks": v["num_decks"],
                            "potential_decks": v["potential_decks"],
                            "list": cl["tag"],
                        }
                    )
    top = [r["num_decks"] for r in rows if r["list"] == "topcommanders"]
    return {
        "found": page is not None,
        "cutoff": min(top) if top else 0,
        "commanders": rows,
    }


def commander_page_snapshot(cache: str, slug: str) -> dict[str, Any] | None:
    """A commander's page, trimmed: per listed card its inclusion, synergy and list."""
    page = edhrec(cache, "commanders", slug)
    if page is None:
        return None
    cards: dict[str, dict[str, Any]] = {}
    for cl in page["container"]["json_dict"]["cardlists"]:
        for v in cl["cardviews"]:
            if (
                v.get("num_decks")
                and v.get("potential_decks")
                and v["name"] not in cards
            ):
                cards[v["name"]] = {
                    "inclusion": v["num_decks"] / v["potential_decks"],
                    "synergy": v.get("synergy") or 0.0,
                    "list": cl.get("tag"),
                }
    return {
        "potential_decks": max(
            (
                v["potential_decks"]
                for cl in page["container"]["json_dict"]["cardlists"]
                for v in cl["cardviews"]
                if v.get("potential_decks")
            ),
            default=0,
        ),
        "cards": cards,
    }


# --- the deck database -------------------------------------------------------------------------


def read_db(
    path: str,
) -> tuple[dict[str, list[str]], dict[str, set[str]], dict[str, Any]]:
    """Per commander slug its deck ids; per deck id its cards; and what identifies the database."""
    con = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    ids: dict[str, list[str]] = {}
    cards: dict[str, set[str]] = {}
    latest = ""
    for deck_id, slug, deck_cards, savedate in con.execute(
        "select id, slug, cards, savedate from deck order by id"
    ):
        ids.setdefault(slug, []).append(deck_id)
        cards[deck_id] = set(json.loads(deck_cards))
        latest = max(latest, savedate or "")
    meta = {
        "path": os.path.abspath(path),
        "decks": len(cards),
        "commanders": len(ids),
        "latest_savedate": latest,
    }
    return ids, cards, meta


# --- training sets -----------------------------------------------------------------------------


def make_train(a: argparse.Namespace) -> None:
    ensure_new(a.out)
    rng = random.Random(a.seed)
    ids, cards, db = read_db(a.db)
    print(
        f"{db['decks']} decks of {db['commanders']} commanders in {a.db}",
        file=sys.stderr,
    )
    rate = {
        s: {c: n / len(d) for c, n in Counter(c for i in d for c in cards[i]).items()}
        for s, d in ids.items()
    }
    elsewhere: dict[str, float] = {}
    for s in ids:
        for c, r in rate[s].items():
            elsewhere[c] = elsewhere.get(c, 0.0) + r / len(ids)
    seeds = sorted(s for s in ids if len(ids[s]) >= a.min_decks)
    if not seeds:
        sys.exit(f"no commander has {a.min_decks}+ decks")
    # Draw candidate pools first, then type every card in them in one pass.
    pools: list[tuple[str, str, list[str]]] = []
    for _ in range(a.packages * 2):
        s = rng.choice(seeds)
        deck = rng.choice(ids[s])
        pool = sorted(
            c
            for c in cards[deck]
            if a.seed_low <= rate[s][c] <= a.seed_high
            and elsewhere[c] < a.max_elsewhere
        )
        pools.append((s, deck, pool))
    types = card_types(a.cache, [c for _, _, p in pools for c in p])
    packages: list[dict[str, Any]] = []
    for s, deck, pool in pools:
        pool = [c for c in pool if is_nonland(types[c])]
        if len(pool) < a.size:
            continue
        pkg = rng.sample(pool, a.size)
        want = set(pkg)
        truth = {
            c: [i for i in d if len(cards[i] & want) >= a.k] for c, d in ids.items()
        }
        truth = {c: m for c, m in truth.items() if m}
        homes = {
            c: len(m)
            for c, m in truth.items()
            if len(m) >= a.home_decks and len(m) / len(ids[c]) >= a.home_share
        }
        packages.append(
            {
                "id": f"p{len(packages):03d}",
                "seed_commander": s,
                "seed_deck": deck,
                "cards": pkg,
                "k": a.k,
                "truth": truth,
                "homes": homes,
            }
        )
        if len(packages) == a.packages:
            break
    seeds_used = sorted({p["seed_commander"] for p in packages})
    rng.shuffle(seeds_used)
    val = set(seeds_used[: round(len(seeds_used) * a.val_share)])
    for p in packages:
        p["split"] = "validation" if p["seed_commander"] in val else "train"
    pages: dict[str, Any] = {}
    if not a.no_pages:
        pages = snapshot_pages(
            a.cache, sorted({c for p in packages for c in p["cards"]}), sorted(ids)
        )
        for p in packages:
            p["suspect_homes"] = suspect_homes(p, pages["commanders"], ids, cards)
    params = {
        k: v
        for k, v in vars(a).items()
        if k not in ("func", "out", "cache", "db", "no_pages")
    }
    write(a.out, "train", db, params, packages, pages, extra={"decks.json": ids})
    summary_of(a.out)


def suspect_homes(
    p: dict[str, Any],
    cmd_pages: dict[str, Any],
    ids: dict[str, list[str]],
    cards: dict[str, set[str]],
) -> list[str]:
    """Homes whose stored decks play the package far more than EDHREC says the commander's decks do
    (summed inclusion 1.8×+): likely stored from a filtered search, so the truth is inflated."""
    out = []
    for c in p["homes"]:
        page = cmd_pages.get(c)
        if page is None:
            continue
        edh = sum(page["cards"].get(x, {}).get("inclusion", 0.0) for x in p["cards"])
        stored = sum(
            sum(x in cards[i] for i in ids[c]) / len(ids[c]) for x in p["cards"]
        )
        if stored > 1.8 * max(edh, 0.1):
            out.append(c)
    return out


def snapshot_pages(
    cache: str, card_names: list[str], commanders: list[str]
) -> dict[str, Any]:
    print(
        f"snapshotting {len(card_names)} card pages and {len(commanders)} commander pages "
        "(about 1 s each when not cached)",
        file=sys.stderr,
    )
    card_pages = {c: card_page_snapshot(cache, c) for c in card_names}
    cmd_pages = {s: commander_page_snapshot(cache, s) for s in commanders}
    return {
        "cards": card_pages,
        "commanders": {s: v for s, v in cmd_pages.items() if v is not None},
    }


# --- test sets ---------------------------------------------------------------------------------

# EDHREC's page per colour identity (`commanders/<identity>.json`), each listing ~100 commanders.
IDENTITIES = [
    "colorless", "mono-white", "mono-blue", "mono-black", "mono-red", "mono-green",
    "azorius", "dimir", "rakdos", "gruul", "selesnya", "orzhov", "izzet", "golgari", "boros", "simic",
    "esper", "grixis", "jund", "naya", "bant", "abzan", "jeskai", "sultai", "mardu", "temur",
    "yore-tiller", "glint-eye", "dune-brood", "ink-treader", "witch-maw", "five-color",
]  # fmt: skip


def commander_pool(cache: str, source: str) -> dict[str, dict[str, Any]]:
    """Commanders to draw from, by slug: EDHREC's 32 colour-identity lists (`colors`, ~3,000) or its
    past-two-years top 100 (`year`). Partner pairs are left out (their pages are the pair's)."""
    pages = IDENTITIES if source == "colors" else ["year"]
    out: dict[str, dict[str, Any]] = {}
    for p in pages:
        page = edhrec(cache, "commanders", p)
        if page is None:
            print(f"  note: no EDHREC list commanders/{p}", file=sys.stderr)
            continue
        for cl in page["container"]["json_dict"]["cardlists"]:
            for v in cl["cardviews"]:
                if (
                    v.get("sanitized")
                    and " // " not in v["name"]
                    and "+" not in v["sanitized"]
                ):
                    out.setdefault(v["sanitized"], v)
    if not out:
        sys.exit(f"couldn't read any of EDHREC's {source} commander lists")
    return out


def make_test(a: argparse.Namespace) -> None:
    ensure_new(a.out)
    ids, _, db = read_db(a.db)
    ledger: dict[str, Any] = (
        json.load(open(a.ledger)) if os.path.exists(a.ledger) else {"used": {}}
    )
    listed = commander_pool(a.cache, a.source)
    pool = sorted(
        v["sanitized"]
        for v in listed.values()
        if v["sanitized"] not in ids
        and v["sanitized"] not in ledger["used"]
        and (v.get("num_decks") or 0) >= a.min_decks
    )
    seed = a.seed if a.seed is not None else int(time.time())
    if len(pool) < a.count:
        sys.exit(
            f"only {len(pool)} unused commanders without stored decks and with {a.min_decks}+ decks "
            f"among the {len(listed)} on EDHREC's {a.source} lists"
        )
    print(f"drawing {a.count} of {len(pool)} commanders (seed {seed})", file=sys.stderr)
    drawn = random.Random(seed).sample(pool, a.count)
    packages: list[dict[str, Any]] = []
    cmd_pages: dict[str, Any] = {}
    for s in drawn:
        page = commander_page_snapshot(a.cache, s)
        if page is None:
            print(f"  no EDHREC page for {s}, skipped", file=sys.stderr)
            continue
        cmd_pages[s] = page
        cand = [
            c
            for c, v in page["cards"].items()
            if v["list"] not in LAND_LISTS
            and a.seed_low <= v["inclusion"] <= a.seed_high
            and v["synergy"] >= a.min_synergy
        ]
        types = card_types(a.cache, cand)
        cand = [c for c in cand if is_nonland(types[c])]
        if len(cand) < a.size:
            print(f"  {s}: only {len(cand)} cards qualify, skipped", file=sys.stderr)
            continue
        packages.append(
            {
                "id": f"t{len(packages):03d}",
                "seed_commander": s,
                "cards": random.Random(f"{seed}:{s}").sample(cand, a.size),
                "k": a.k,
            }
        )
    card_pages = {
        c: card_page_snapshot(a.cache, c)
        for c in sorted({c for p in packages for c in p["cards"]})
    }
    params = {
        k: v
        for k, v in vars(a).items()
        if k not in ("func", "out", "cache", "db", "ledger")
    } | {"seed": seed}
    write(
        a.out,
        "test",
        db,
        params,
        packages,
        {"cards": card_pages, "commanders": cmd_pages},
    )
    for p in packages:
        ledger["used"][p["seed_commander"]] = os.path.basename(os.path.normpath(a.out))
    os.makedirs(os.path.dirname(os.path.abspath(a.ledger)), exist_ok=True)
    json.dump(ledger, open(a.ledger, "w"), indent=1, sort_keys=True)
    summary_of(a.out)


def ensure_new(out: str) -> None:
    """Refuse an --out that already holds a set, before any work or request."""
    if os.path.exists(os.path.join(out, "manifest.json")):
        sys.exit(f"{out} already holds a dataset; pick another --out")


# --- writing and reading -----------------------------------------------------------------------


def write(
    out: str,
    kind: str,
    db: dict[str, Any],
    params: dict[str, Any],
    packages: list[dict[str, Any]],
    pages: dict[str, Any],
    extra: dict[str, Any] | None = None,
) -> None:
    if os.path.exists(os.path.join(out, "manifest.json")):
        sys.exit(f"{out} already holds a dataset; pick another --out")
    os.makedirs(out, exist_ok=True)
    manifest = {
        "format": FORMAT,
        "kind": kind,
        "created": datetime.datetime.now(datetime.UTC).isoformat(timespec="seconds"),
        "database": db,
        "params": params,
        "packages": len(packages),
        "pages": {
            "cards": len(pages.get("cards", {})),
            "commanders": len(pages.get("commanders", {})),
        },
    }
    json.dump(manifest, open(os.path.join(out, "manifest.json"), "w"), indent=1)
    json.dump(packages, open(os.path.join(out, "packages.json"), "w"))
    if pages:
        json.dump(pages, open(os.path.join(out, "pages.json"), "w"))
    for name, data in (extra or {}).items():
        json.dump(data, open(os.path.join(out, name), "w"))


def load(out: str) -> dict[str, Any]:
    manifest = json.load(open(os.path.join(out, "manifest.json")))
    if manifest["format"] != FORMAT:
        raise ValueError(
            f"{out} is format {manifest['format']}, this reader knows {FORMAT}"
        )
    ds: dict[str, Any] = {
        "manifest": manifest,
        "packages": json.load(open(os.path.join(out, "packages.json"))),
    }
    pages = os.path.join(out, "pages.json")
    ds["pages"] = json.load(open(pages)) if os.path.exists(pages) else {}
    decks = os.path.join(out, "decks.json")
    if os.path.exists(decks):
        ds["decks"] = json.load(open(decks))
    return ds


def load_train(out: str) -> dict[str, Any]:
    """manifest, packages (with `truth`: matching deck ids per commander, `homes`, `split`),
    decks (deck ids per commander), pages (card and commander page snapshots)."""
    ds = load(out)
    if ds["manifest"]["kind"] != "train":
        raise ValueError(f"{out} is a {ds['manifest']['kind']} set")
    return ds


def load_test(out: str) -> dict[str, Any]:
    """manifest, packages (no truth: evaluate live), pages (card and commander page snapshots)."""
    ds = load(out)
    if ds["manifest"]["kind"] != "test":
        raise ValueError(f"{out} is a {ds['manifest']['kind']} set")
    return ds


def summary_of(out: str) -> None:
    ds = load(out)
    m = ds["manifest"]
    print(
        f"{out}: {m['kind']} set, {m['packages']} packages, made {m['created']} from {m['database']['decks']} decks "
        f"({m['database']['commanders']} commanders, newest {m['database']['latest_savedate']}); "
        f"pages: {m['pages']['cards']} cards, {m['pages']['commanders']} commanders"
    )
    if m["kind"] == "train":
        homes = [len(p["homes"]) for p in ds["packages"]]
        split = Counter(p["split"] for p in ds["packages"])
        suspect = sum(len(p.get("suspect_homes", [])) for p in ds["packages"])
        print(
            f"  {split['train']} train / {split['validation']} validation packages; homes per package: "
            f"{sum(h == 1 for h in homes)} with 1, {sum(h > 1 for h in homes)} with 2+ (max {max(homes, default=0)}); "
            f"{suspect} of {sum(homes)} homes suspect"
        )
    else:
        print(
            "  seed commanders:", ", ".join(p["seed_commander"] for p in ds["packages"])
        )


def main() -> None:
    ap = argparse.ArgumentParser(
        description=__doc__.split("\n\n")[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    sub = ap.add_subparsers(required=True)

    def common(p: argparse.ArgumentParser) -> None:
        p.add_argument(
            "--db", required=True, help="edh-scout deck database (e.g. all.sqlite)"
        )
        p.add_argument("--out", required=True, help="new folder for the set")
        p.add_argument(
            "--cache", default="datasets/.cache", help="request cache [datasets/.cache]"
        )
        p.add_argument("--size", type=int, default=10, help="cards per package [10]")
        p.add_argument(
            "--k", type=int, default=5, help="cards a deck needs to match [5]"
        )
        p.add_argument(
            "--seed-low",
            type=float,
            default=0.15,
            help="lowest share of the seed's decks with a card [0.15]",
        )
        p.add_argument(
            "--seed-high",
            type=float,
            default=0.8,
            help="highest share of the seed's decks with a card [0.8]",
        )

    t = sub.add_parser(
        "train", help="packages with ground truth from the deck database"
    )
    common(t)
    t.add_argument("--packages", type=int, default=60, help="how many [60]")
    t.add_argument("--seed", type=int, default=7, help="random seed [7]")
    t.add_argument(
        "--min-decks",
        type=int,
        default=150,
        help="stored decks a seed commander needs [150]",
    )
    t.add_argument(
        "--max-elsewhere",
        type=float,
        default=0.08,
        help="highest average share across commanders [0.08]",
    )
    t.add_argument(
        "--home-decks", type=int, default=3, help="matching decks a home needs [3]"
    )
    t.add_argument(
        "--home-share",
        type=float,
        default=0.05,
        help="share of its decks a home needs matching [0.05]",
    )
    t.add_argument(
        "--val-share",
        type=float,
        default=0.5,
        help="share of seed commanders held for validation [0.5]",
    )
    t.add_argument(
        "--no-pages",
        action="store_true",
        help="skip the EDHREC page snapshot (no requests)",
    )
    t.set_defaults(func=make_train)

    s = sub.add_parser(
        "test", help="held-out packages from commanders without stored decks"
    )
    common(s)
    s.add_argument("--count", type=int, default=8, help="commanders to draw [8]")
    s.add_argument(
        "--source",
        choices=["colors", "year"],
        default="colors",
        help="draw from EDHREC's 32 colour-identity lists (~3,000) or its past-two-years top 100 [colors]",
    )
    s.add_argument(
        "--min-decks",
        type=int,
        default=1000,
        help="EDHREC decks a drawn commander needs [1000]",
    )
    s.add_argument(
        "--seed",
        type=int,
        default=None,
        help="random seed [the time: a new draw each run]",
    )
    s.add_argument(
        "--min-synergy",
        type=float,
        default=0.15,
        help="lowest EDHREC synergy of a card [0.15]",
    )
    s.add_argument(
        "--ledger",
        default="datasets/ledger.json",
        help="commanders already used [datasets/ledger.json]",
    )
    s.set_defaults(func=make_test)

    m = sub.add_parser("summary", help="describe a set")
    m.add_argument("dir")
    m.set_defaults(func=lambda a: summary_of(a.dir))

    a = ap.parse_args()
    a.func(a)


if __name__ == "__main__":
    main()
