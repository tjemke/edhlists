import json
import pickle
import random
import time
import urllib.request
from typing import Any

S = pickle.load(open("stored.pkl", "rb"))
names: list[str] = S["names"]
decks: dict[str, list[frozenset[int]]] = S["decks"]
freq = S["freq"]
rate = {s: {i: n / len(decks[s]) for i, n in freq[s].items()} for s in decks}
avg = {}
for s in decks:
    for i, r in rate[s].items():
        avg[i] = avg.get(i, 0.0) + r / len(decks)

try:
    T: dict[str, str] = json.load(open("ptypes.json"))
except FileNotFoundError:
    T = {}


def fetch_types(cards: list[str]) -> None:
    need = [c for c in cards if c not in T]
    for j in range(0, len(need), 75):
        body = json.dumps(
            {"identifiers": [{"name": n.split(" // ")[0]} for n in need[j : j + 75]]}
        ).encode()
        req = urllib.request.Request(
            "https://api.scryfall.com/cards/collection",
            body,
            {
                "Content-Type": "application/json",
                "User-Agent": "deck-analysis/0.1",
                "Accept": "application/json",
            },
        )
        r = json.load(urllib.request.urlopen(req))
        for c in r["data"]:
            T[c["name"]] = c["type_line"]
            T[c["name"].split(" // ")[0]] = c["type_line"]
        for n in need[j : j + 75]:
            T.setdefault(n, T.get(n.split(" // ")[0], "?"))
        time.sleep(0.15)
    json.dump(T, open("ptypes.json", "w"))


random.seed(7)
seeds = [s for s in decks if len(decks[s]) >= 150]
pkgs: list[dict[str, Any]] = []
pools = []
for _ in range(60):
    x = random.choice(seeds)
    d = random.choice(decks[x])
    pool = [i for i in d if 0.15 <= rate[x][i] <= 0.8 and avg[i] < 0.08]
    pools.append((x, pool))
fetch_types([names[i] for _, p in pools for i in p])
for x, pool in pools:
    pool = [
        i
        for i in pool
        if "Land" not in T.get(names[i], "?").split("//")[0] and T.get(names[i]) != "?"
    ]
    if len(pool) < 10:
        continue
    pkg = random.sample(pool, 10)
    k = 5
    truth = {s: sum(len(dk & set(pkg)) >= k for dk in decks[s]) for s in decks}
    homes = {s: n for s, n in truth.items() if n >= 3 and n / len(decks[s]) >= 0.05}
    pkgs.append(
        {
            "seed": x,
            "cards": [names[i] for i in pkg],
            "k": k,
            "truth": truth,
            "homes": homes,
        }
    )
json.dump(pkgs, open("packages.json", "w"))
print(len(pkgs), "packages")
for p in pkgs:
    print(
        f"  {p['seed']:35s} homes={len(p['homes'])} matching decks={sum(p['truth'].values())}  others: "
        + ", ".join(
            f"{s} {n}"
            for s, n in sorted(p["homes"].items(), key=lambda x: -x[1])
            if s != p["seed"]
        )[:120]
    )
