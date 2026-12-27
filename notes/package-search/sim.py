"""Simulate scout's search across commanders on stored decks, with real EDHREC card pages."""

import io
import contextlib
import json
import math
import pickle
import random
from collections import defaultdict
from dataclasses import dataclass, field
from typing import Callable

with contextlib.redirect_stdout(io.StringIO()):
    from alts import page

S = pickle.load(open("stored.pkl", "rb"))
NAMES: list[str] = S["names"]
ID = {n: i for i, n in enumerate(NAMES)}
DECKS: dict[str, list[frozenset[int]]] = S["decks"]
PKGS: list[dict] = json.load(open("packages.json"))
PRIOR_DECKS, MISS_AFTER, EXPAND_BY, WIDEN_EVERY, MIN_LIVE = 6.0, 3, 5, 5, 3


@dataclass
class Pages:
    """What the card pages say about a package: per commander, inclusion of each listed card."""

    inc: dict[str, dict[str, float]] = field(default_factory=dict)
    num: dict[str, dict[str, int]] = field(default_factory=dict)
    pot: dict[str, int] = field(default_factory=dict)
    cutoff: dict[str, int] = field(
        default_factory=dict
    )  # per card: smallest listed num_decks


def pages_for(cards: list[str]) -> Pages:
    p = Pages()
    for c in cards:
        d = page(c)
        assert d is not None, f"no EDHREC page for {c}"
        lst = [
            v
            for cl in d["container"]["json_dict"]["cardlists"]
            if cl.get("tag") == "topcommanders"
            for v in cl["cardviews"]
        ]
        p.cutoff[c] = min((v["num_decks"] for v in lst), default=0)
        for v in lst:
            s = v["sanitized"]
            p.inc.setdefault(s, {})[c] = v["num_decks"] / v["potential_decks"]
            p.num.setdefault(s, {})[c] = v["num_decks"]
            p.pot[s] = v["potential_decks"]
    return p


@dataclass
class World:
    cards: frozenset[int]
    k: int
    stored: dict[str, list[frozenset[int]]]  # decks the user already has
    pool: dict[str, list[frozenset[int]]]  # decks left to fetch, shuffled

    def passes(self, d: frozenset[int]) -> bool:
        return len(d & self.cards) >= self.k


@dataclass
class Plan:
    eligible: list[int] = field(default_factory=list)
    taken: list[int] = field(default_factory=list)
    queued: list[int] = field(default_factory=list)
    judged: list[int] = field(default_factory=list)
    passed: list[int] = field(default_factory=list)
    prior: list[float | None] = field(default_factory=list)
    since: int = WIDEN_EVERY

    def add(self, eligible: int, stored: int, queued: int, prior: float | None) -> int:
        self.eligible.append(eligible)
        self.taken.append(stored)
        self.queued.append(queued)
        self.judged.append(0)
        self.passed.append(0)
        self.prior.append(prior)
        return len(self.eligible) - 1

    def missed(self, i: int) -> bool:
        return self.eligible[i] == 0 or (
            self.passed[i] == 0 and self.judged[i] >= min(MISS_AFTER, self.eligible[i])
        )

    def live(self) -> int:
        return sum(not self.missed(i) for i in range(len(self.eligible)))

    def should_expand(self, reserve: int) -> bool:
        want = max(len(self.eligible) // 3, MIN_LIVE)
        return reserve > 0 and (
            sum(self.queued) == 0 or (self.live() < want and self.since >= WIDEN_EVERY)
        )

    def rate(self, i: int) -> float:
        j, p = sum(self.judged), sum(self.passed)
        overall = p / j if p else 0.5 / (j + 1)
        prior = self.prior[i]
        base = overall if prior is None else prior
        return (self.passed[i] + PRIOR_DECKS * base) / (self.judged[i] + PRIOR_DECKS)

    def next(self) -> int | None:
        best, bi = -1.0, None
        for i in range(len(self.eligible)):
            if self.queued[i] > 0:
                pr = math.sqrt(self.eligible[i]) * self.rate(i) / (self.taken[i] + 0.5)
                if pr > best:
                    best, bi = pr, i
        return bi


Order = Callable[[dict, Pages, World], list[tuple[str, float | None]]]


def run(
    pkg: dict, order: Order, world: World, scan: int = 30, budget: int = 60
) -> dict:
    pages = pages_for(pkg["cards"])
    cands = [(s, pr) for s, pr in order(pkg, pages, world) if s in DECKS]
    reserve = list(cands)
    plan = Plan()
    slugs: list[str] = []
    found: dict[str, int] = defaultdict(int)
    requests = 0

    def scan_batch(batch: list[tuple[str, float | None]]) -> None:
        nonlocal requests
        for s, pr in batch:
            requests += 1
            st = world.stored.get(s, [])
            i = plan.add(len(DECKS[s]), len(st), len(world.pool[s]), pr)
            slugs.append(s)
            for d in st:
                plan.judged[i] += 1
                ok = world.passes(d)
                plan.passed[i] += ok
                found[s] += ok

    scan_batch(reserve[:scan])
    del reserve[:scan]
    fetched = 0
    pos = {s: 0 for s in DECKS}
    while fetched < budget:
        if plan.should_expand(len(reserve)):
            scan_batch(reserve[:EXPAND_BY])
            del reserve[:EXPAND_BY]
            plan.since = 0
        i = plan.next()
        if i is None:
            if reserve:
                plan.since = WIDEN_EVERY
                continue
            break
        s = slugs[i]
        d = world.pool[s][pos[s]]
        pos[s] += 1
        plan.queued[i] -= 1
        plan.taken[i] += 1
        plan.since += 1
        fetched += 1
        requests += 1
        ok = world.passes(d)
        plan.judged[i] += 1
        plan.passed[i] += ok
        found[s] += ok
    homes = set(pkg["homes"])
    got = {s for s, n in found.items() if n > 0}
    stored_matches = sum(
        world.passes(d) for s in slugs for d in world.stored.get(s, [])
    )
    return {
        "decks": sum(found.values()) - stored_matches,  # new matching decks fetched
        "homes": len(got & homes),
        "of": len(homes),
        "other": len((got & homes) - {pkg["seed"]}),
        "other_of": len(homes - {pkg["seed"]}),
        "any": len(got),
        "requests": requests,
        "seed_in_first": pkg["seed"] in [s for s, _ in cands[:scan]],
        "homes_in_first": len(homes & {s for s, _ in cands[:scan]}),
    }


def make_world(pkg: dict, stored_frac: float, rng: random.Random) -> World:
    stored: dict[str, list[frozenset[int]]] = {}
    pool: dict[str, list[frozenset[int]]] = {}
    for s, ds in DECKS.items():
        ds = ds[:]
        rng.shuffle(ds)
        n = int(len(ds) * stored_frac) if rng.random() < 0.5 else 0
        stored[s], pool[s] = ds[:n], ds[n:]
    return World(frozenset(ID[c] for c in pkg["cards"]), pkg["k"], stored, pool)


def evaluate(
    orders: dict[str, Order], stored_frac: float = 0.0, seeds: int = 2
) -> None:
    for name, order in orders.items():
        tot: dict[str, float] = defaultdict(float)
        for pkg in PKGS:
            for sd in range(seeds):
                r = run(pkg, order, make_world(pkg, stored_frac, random.Random(sd)))
                for k, v in r.items():
                    tot[k] += float(v)
                multi = len(pkg["homes"]) > 1
                tot["multi_other"] += r["other"] if multi else 0
                tot["multi_other_of"] += r["other_of"] if multi else 0
        n = len(PKGS) * seeds
        print(
            f"{name:34s} new matching decks {tot['decks'] / n:5.1f} | homes found {tot['homes'] / tot['of']:4.0%} "
            f"(other homes {tot['multi_other'] / max(tot['multi_other_of'], 1):4.0%}) | seed in first 30 {tot['seed_in_first'] / n:4.0%} "
            f"| homes in first 30 {tot['homes_in_first'] / tot['of']:4.0%} | requests {tot['requests'] / n:4.0f}"
        )
