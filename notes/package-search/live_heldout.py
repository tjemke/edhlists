"""Held-out test: packages from 8 randomly drawn commanders with no stored decks (protocol fixed
before any results: live/test_seeds.json, Random(2026) over EDHREC's past-two-years top 100)."""

import json
import random

from est import cmd_page
from live_io import COUNT
from live_test import run

LAND_LISTS = {"lands", "utilitylands"}


def package(seed: str) -> list[str]:
    cmd_page(seed)  # cached raw page
    d = json.load(open(f"cmdpages/{seed}.json"))
    cand = []
    for cl in d["container"]["json_dict"]["cardlists"]:
        if cl.get("tag") in LAND_LISTS:
            continue
        for v in cl["cardviews"]:
            if not (v.get("num_decks") and v.get("potential_decks")):
                continue
            inc = v["num_decks"] / v["potential_decks"]
            if (
                0.15 <= inc <= 0.8
                and (v.get("synergy") or 0) >= 0.15
                and v["name"] not in cand
            ):
                cand.append(v["name"])
    return random.Random(seed).sample(cand, 10) if len(cand) >= 10 else cand


if __name__ == "__main__":
    out = {}
    for seed in json.load(open("live/test_seeds.json")):
        cards = package(seed)
        print(f"\n## {seed}: {len(cards)} cards: {'; '.join(cards)}", flush=True)
        for method in ("today", "proto"):
            r = run(cards, 5, method)
            out[f"{seed} | {method}"] = dict(r, cards=cards)
            hits = {s: v for s, v in r["found"].items() if v}
            print(
                f"   {method:6s} matching decks {sum(hits.values()):3d} from {len(hits):2d} commanders "
                f"(seed {'found' if hits.get(seed) else 'NOT found'}; {len(r['fetched'])} fetched from) | requests {COUNT}",
                flush=True,
            )
            print(
                "      ",
                ", ".join(
                    f"{s} {v}/{r['fetched'][s]}"
                    for s, v in sorted(hits.items(), key=lambda x: -x[1])
                ),
                flush=True,
            )
        json.dump(out, open("live_heldout.json", "w"), indent=1)
