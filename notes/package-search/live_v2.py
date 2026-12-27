"""Live comparison on a fresh draw: today vs v1 vs tuned v2 (tuned.json), all frozen beforehand."""

import json
import random
from collections import defaultdict
from typing import Any

import sim
import tune
from est import cmd_page, pb_ge
from live_heldout import package
from live_io import COUNT, deck, deck_table
from live_test import EXCLUDE, order_today
from rules import RULES, install
from sim import Pages, Plan, pages_for

DEFAULTS = {"PRIOR_DECKS": 6.0, "MISS_AFTER": 3, "EXPAND_BY": 5}


def order_cfg(
    cards: list[str], k: int, p: Pages, cfg: dict[str, Any]
) -> list[tuple[str, float | None]]:
    pkg = {"cards": cards, "k": k}

    def card_only(s: str) -> list[float]:
        return [
            p.inc[s].get(c, min(0.5 * p.cutoff[c] / p.pot[s], cfg["cap"]))
            for c in cards
        ]

    first = sorted(
        ((pb_ge(card_only(s), k), s) for s in p.inc if s not in EXCLUDE), reverse=True
    )
    rows = []
    for rank, (est, s) in enumerate(first):
        if rank < 40 and cmd_page(s) is not None:
            est = pb_ge(tune.incs(pkg, p, s, cfg), k)
        tie = p.pot.get(s, 0) if cfg["tiebreak"] == "size" else 0
        rows.append((max(est, 0.002) ** cfg["power"], tie, s))
    rows.sort(reverse=True)
    return [(s, e) for e, _, s in rows]


def run(
    cards: list[str], k: int, method: str, cfg: dict[str, Any] | None, budget: int = 40
) -> dict:
    p = pages_for(cards)
    want = set(cards)
    for name, v in DEFAULTS.items():
        setattr(sim, name, v)
    if cfg is None:
        install(RULES["today: sqrt(elig) x rate / fetches"])
        cands, scan = order_today(cards, k, p), 30
    else:
        tune.apply_rule(cfg)
        cands, scan = order_cfg(cards, k, p, cfg), cfg["scan"]
    plan = Plan()
    slugs: list[str] = []
    queues: list[list[str]] = []
    found: dict[str, int] = defaultdict(int)
    fetched: dict[str, int] = defaultdict(int)
    reserve = list(cands)

    def scan_batch(batch: list[tuple[str, float | None]]) -> None:
        for s, pr in batch:
            hashes = [r["urlhash"] for r in deck_table(s)]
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
        d = deck(queues[i][plan.taken[i]])
        plan.queued[i] -= 1
        plan.taken[i] += 1
        plan.since += 1
        n += 1
        fetched[s] += 1
        ok = d is not None and len(d & want) >= k
        plan.judged[i] += 1
        plan.passed[i] += ok
        found[s] += ok
    return {"found": dict(found), "fetched": dict(fetched)}


if __name__ == "__main__":
    import pickle

    stored = set(pickle.load(open("stored.pkl", "rb"))["decks"])
    used = set(json.load(open("live/test_seeds.json")))
    yd = json.load(open("live/year.json"))
    pool = [
        v["sanitized"]
        for v in yd["container"]["json_dict"]["cardlists"][0]["cardviews"]
        if v["sanitized"] not in stored
        and " // " not in v["name"]
        and v["sanitized"] not in used
    ]
    seeds = random.Random(2027).sample(pool, 8)
    json.dump(seeds, open("live/test2_seeds.json", "w"))
    methods = {"today": None, "v1": tune.V1, "v2": json.load(open("tuned.json"))}
    out = {}
    for seed in seeds:
        cards = package(seed)
        print(f"\n## {seed}: {'; '.join(cards)}", flush=True)
        for m, cfg in methods.items():
            r = run(cards, 5, m, cfg)
            out[f"{seed} | {m}"] = dict(r, cards=cards)
            hits = {s: v for s, v in r["found"].items() if v}
            print(
                f"   {m:5s} decks {sum(hits.values()):3d} from {len(hits):2d} commanders (seed {'found' if hits.get(seed) else 'NOT found'};"
                f" fetched from {len(r['fetched'])}) | "
                + ", ".join(
                    f"{s} {v}/{r['fetched'][s]}"
                    for s, v in sorted(hits.items(), key=lambda x: -x[1])
                ),
                flush=True,
            )
        json.dump(out, open("live_v2.json", "w"), indent=1)
    print("requests", COUNT)
