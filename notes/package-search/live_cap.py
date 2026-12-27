"""Live test of the per-commander fetch cap on a third fresh set: v1, v1 + hard cap 10,
v1 + soft cap 10 (others at 10%+ of its rate). Frozen before any result."""

import json
import pickle
import random
from typing import Any

import cap
import sim
import tune
from live_heldout import package
from live_io import COUNT
from live_v2 import run

ORIG_EXPAND = sim.Plan.should_expand


def hard_expand(self: sim.Plan, reserve: int) -> bool:
    c = cap.CAP["cap"]
    capped = c is not None and all(
        self.taken[i] >= c or self.queued[i] == 0 for i in range(len(self.queued))
    )
    return ORIG_EXPAND(self, reserve) or (reserve > 0 and capped)


def hard_rule(cfg: dict[str, Any]) -> None:
    cap.set_rule_capped(cfg, 10)


def soft_rule(cfg: dict[str, Any]) -> None:
    cap.set_rule_soft(cfg, 10, 0.1)


def use(method: str) -> None:
    sim.Plan.should_expand = ORIG_EXPAND  # type: ignore[method-assign]
    if method == "v1":
        tune.RULE[0] = tune.set_rule
    elif method == "hard10":
        tune.RULE[0] = hard_rule
        sim.Plan.should_expand = hard_expand  # type: ignore[method-assign]
    else:
        tune.RULE[0] = soft_rule


if __name__ == "__main__":
    stored = set(pickle.load(open("stored.pkl", "rb"))["decks"])
    used = set(json.load(open("live/test_seeds.json"))) | set(
        json.load(open("live/test2_seeds.json"))
    )
    yd = json.load(open("live/year.json"))
    pool = [
        v["sanitized"]
        for v in yd["container"]["json_dict"]["cardlists"][0]["cardviews"]
        if v["sanitized"] not in stored
        and " // " not in v["name"]
        and v["sanitized"] not in used
    ]
    seeds = random.Random(2028).sample(pool, 8)
    json.dump(seeds, open("live/test3_seeds.json", "w"))
    print("seeds:", seeds, flush=True)
    out = {}
    for seed in seeds:
        cards = package(seed)
        print(f"\n## {seed}: {'; '.join(cards)}", flush=True)
        for m in ("v1", "hard10", "soft10"):
            use(m)
            r = run(cards, 5, m, tune.V1)
            out[f"{seed} | {m}"] = dict(r, cards=cards)
            hits = {s: v for s, v in r["found"].items() if v}
            print(
                f"   {m:6s} decks {sum(hits.values()):3d} from {len(hits):2d} commanders (seed {'found' if hits.get(seed) else 'NOT found'};"
                f" fetched from {len(r['fetched'])}) | "
                + ", ".join(
                    f"{s} {v}/{r['fetched'][s]}"
                    for s, v in sorted(hits.items(), key=lambda x: -x[1])
                ),
                flush=True,
            )
        json.dump(out, open("live_cap.json", "w"), indent=1)
    print("requests", COUNT)
