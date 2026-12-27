"""Live A/B: today's search logic vs the prototype, on packages whose homes have no stored decks."""

import io
import contextlib
import json
import math
import random
from collections import defaultdict

import sim
from sim import Plan, pages_for, Pages
from est import card_incs, cmd_page, pb_ge
from rules import RULES, install
from live_io import COUNT, deck, deck_table

with contextlib.redirect_stdout(io.StringIO()):
    from alts import ARCH

EXCLUDE = {"karolina-dean-runaway"}


def order_today(cards: list[str], k: int, p: Pages) -> list[tuple[str, float | None]]:
    rows = sorted(
        ((len(p.inc[s]), min(p.num[s].values()), s) for s in p.inc if s not in EXCLUDE),
        reverse=True,
    )
    return [(s, None) for _, _, s in rows]


def order_proto(cards: list[str], k: int, p: Pages) -> list[tuple[str, float | None]]:
    pkg = {"cards": cards, "k": k}
    first = sorted(
        ((pb_ge(card_incs(pkg, p, s), k), s) for s in p.inc if s not in EXCLUDE),
        reverse=True,
    )
    rows = []
    for rank, (est, s) in enumerate(first):
        if rank < 40:  # refine the top few dozen from their own page
            own = cmd_page(s)
            if own is not None:
                est = pb_ge(card_incs(pkg, p, s, own=own), k)
        rows.append((max(est, 0.002) ** 0.8, s))
    rows.sort(reverse=True)
    return [(s, e) for e, s in rows]


def run(
    cards: list[str], k: int, method: str, budget: int = 40, scan: int = 30
) -> dict:
    p = pages_for(cards)
    want = set(cards)
    if method == "today":
        install(RULES["today: sqrt(elig) x rate / fetches"])
        cands = order_today(cards, k, p)
    else:
        install(RULES["rate / (matches+1)"])
        cands = order_proto(cards, k, p)
    plan = Plan()
    slugs: list[str] = []
    queues: list[list[str]] = []
    found: dict[str, int] = defaultdict(int)
    fetched: dict[str, int] = defaultdict(int)
    reserve = list(cands)

    def scan_batch(batch: list[tuple[str, float | None]]) -> None:
        for s, pr in batch:
            t = deck_table(s)
            hashes = [r["urlhash"] for r in t]
            random.Random(s).shuffle(hashes)
            plan.add(len(hashes), 0, len(hashes), pr)
            slugs.append(s)
            queues.append(hashes)

    scan_batch(reserve[:scan])
    del reserve[:scan]
    n = 0
    while n < budget:
        if plan.should_expand(len(reserve)):
            scan_batch(reserve[: sim.EXPAND_BY])
            del reserve[: sim.EXPAND_BY]
            plan.since = 0
        i = plan.next()
        if i is None:
            break
        s = slugs[i]
        h = queues[i][plan.taken[i]]
        plan.queued[i] -= 1
        plan.taken[i] += 1
        plan.since += 1
        d = deck(h)
        n += 1
        fetched[s] += 1
        ok = d is not None and len(d & want) >= k
        plan.judged[i] += 1
        plan.passed[i] += ok
        found[s] += ok
    return {
        "found": dict(found),
        "fetched": dict(fetched),
        "scanned": len(slugs),
        "first": [s for s, _ in cands[:10]],
    }


if __name__ == "__main__":
    out = {}
    for name in ("7 theft", "3 graveyard storm", "4 foretell / self-exile"):
        cards = ARCH[name]
        k = math.ceil(len(cards) / 2)
        for method in ("today", "proto"):
            r = run(cards, k, method)
            out[f"{name} | {method}"] = r
            hits = {s: v for s, v in r["found"].items() if v}
            print(
                f"{name:24s} {method:6s} matching decks {sum(hits.values()):3d} from {len(hits):2d} commanders "
                f"(of {len(r['fetched'])} fetched from) | requests so far {COUNT}",
                flush=True,
            )
            print(
                "     found:",
                ", ".join(
                    f"{s} {v}/{r['fetched'][s]}"
                    for s, v in sorted(hits.items(), key=lambda x: -x[1])
                ),
                flush=True,
            )
            print("     first 10 candidates:", ", ".join(r["first"]), flush=True)
    json.dump(out, open("live_results.json", "w"), indent=1)
