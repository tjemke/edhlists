"""Tune the prototype's knobs on the simulation: coordinate search on a training half of the
packages (split by seed commander), checked on the validation half."""

import json
import random
from collections import defaultdict
from typing import Any, Callable

import sim
from est import cmd_page, pb_ge
from sim import DECKS, PKGS, Pages, Plan, World, make_world

V1: dict[str, Any] = {
    "power": 0.8,
    "cap": 0.25,
    "fallback": 0.01,
    "prior_decks": 6.0,
    "a": 1.0,
    "b": 1.0,
    "c": 0.0,
    "scan": 30,
    "miss_after": 3,
    "expand_by": 5,
    "tiebreak": "slug",
}
GRID: dict[str, list[Any]] = {
    "power": [0.5, 0.65, 0.8, 1.0],
    "cap": [0.1, 0.25, 0.5],
    "fallback": [0.0, 0.01, 0.03],
    "prior_decks": [2.0, 4.0, 6.0, 10.0],
    "b": [0.5, 1.0, 1.5, 2.0],
    "c": [0.0, 0.25, 0.5],
    "scan": [10, 20, 30],
    "miss_after": [2, 3, 5],
    "expand_by": [3, 5, 10],
    "tiebreak": ["slug", "size"],
}

_pages: dict[str, Pages] = {}
_own: dict[str, dict[str, float] | None] = {}


def incs(pkg: dict, p: Pages, s: str, cfg: dict[str, Any]) -> list[float]:
    own = _own.setdefault(s, cmd_page(s))
    out = []
    for c in pkg["cards"]:
        if own is not None and c in own:
            out.append(own[c])
        elif c in p.inc.get(s, {}):
            out.append(p.inc[s][c])
        elif own is not None:
            out.append(cfg["fallback"])
        else:
            out.append(min(0.5 * p.cutoff[c] / p.pot[s], cfg["cap"]))
    return out


def order(cfg: dict[str, Any]):  # noqa: ANN201
    def f(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
        rows = []
        for s in p.inc:
            if s not in DECKS:
                continue
            est = max(pb_ge(incs(pkg, p, s, cfg), pkg["k"]), 0.002) ** cfg["power"]
            tie = p.pot.get(s, 0) if cfg["tiebreak"] == "size" else 0
            rows.append((est, tie, s))
        rows.sort(reverse=True)
        return [(s, e) for e, _, s in rows]

    return f


def set_rule(cfg: dict[str, Any]) -> None:
    def nxt(self: Plan) -> int | None:
        best, bi = -1.0, None
        for i in range(len(self.eligible)):
            if self.queued[i] > 0:
                v = (
                    self.rate(i) ** cfg["a"]
                    / (self.passed[i] + 1) ** cfg["b"]
                    * self.eligible[i] ** cfg["c"]
                )
                if v > best:
                    best, bi = v, i
        return bi

    Plan.next = nxt  # type: ignore[method-assign]
    sim.PRIOR_DECKS = cfg["prior_decks"]
    sim.MISS_AFTER = cfg["miss_after"]
    sim.EXPAND_BY = cfg["expand_by"]


RULE: list[Callable[[dict[str, Any]], None]] = [set_rule]


def apply_rule(cfg: dict[str, Any]) -> None:
    """Install the fetch rule for `cfg`: `set_rule`, unless an experiment swapped `RULE[0]`."""
    RULE[0](cfg)


def measure(cfg: dict[str, Any], pkgs: list[dict], seeds: int = 2) -> dict[str, float]:
    apply_rule(cfg)
    tot: dict[str, float] = defaultdict(float)
    for pkg in pkgs:
        for sd in range(seeds):
            r = sim.run(
                pkg,
                order(cfg),
                make_world(pkg, 0.0, random.Random(sd)),
                scan=cfg["scan"],
            )
            tot["decks"] += r["decks"]
            tot["homes"] += r["homes"]
            tot["of"] += r["of"]
            tot["other"] += r["other"]
            tot["other_of"] += r["other_of"]
            tot["requests"] += r["requests"]
    n = len(pkgs) * seeds
    m = {
        "decks": tot["decks"] / n,
        "homes": tot["homes"] / tot["of"],
        "other": tot["other"] / max(tot["other_of"], 1),
        "requests": tot["requests"] / n,
    }
    m["score"] = 0.5 * m["homes"] + 0.5 * m["other"] + m["decks"] / 100
    return m


def fmt(m: dict[str, float]) -> str:
    return f"score {m['score']:.3f} | decks {m['decks']:5.1f} | homes {m['homes']:4.0%} | other {m['other']:4.0%} | requests {m['requests']:4.0f}"


if __name__ == "__main__":
    seeds_ = sorted({p["seed"] for p in PKGS})
    random.Random(11).shuffle(seeds_)
    train_seeds = set(seeds_[: len(seeds_) // 2])
    train = [p for p in PKGS if p["seed"] in train_seeds]
    val = [p for p in PKGS if p["seed"] not in train_seeds]
    print(
        f"train {len(train)} packages ({len(train_seeds)} seeds), validation {len(val)}",
        flush=True,
    )
    cfg = dict(V1)
    best = measure(cfg, train)
    print("v1 train:", fmt(best), flush=True)
    for rnd in range(2):
        for knob, values in GRID.items():
            for v in values:
                if v == cfg[knob]:
                    continue
                trial = dict(cfg, **{knob: v})
                m = measure(trial, train)
                if m["score"] > best["score"] + 0.005:
                    cfg, best = trial, m
                    print(f"  round {rnd}: {knob}={v} -> {fmt(m)}", flush=True)
    print("tuned:", {k: v for k, v in cfg.items() if v != V1[k]}, flush=True)
    print(
        "train  v1:", fmt(measure(V1, train)), "\n       v2:", fmt(measure(cfg, train))
    )
    print("valid  v1:", fmt(measure(V1, val)), "\n       v2:", fmt(measure(cfg, val)))
    json.dump(cfg, open("tuned.json", "w"))
