"""Estimating a commander's pass rate for a package, from card pages and (optionally) its own page."""

import json
import os
import time
import urllib.request

from sim import Pages


def cmd_page(slug: str) -> dict[str, float] | None:
    """Inclusion of every card on a commander's EDHREC page (cached on disk)."""
    p = f"cmdpages/{slug}.json"
    os.makedirs("cmdpages", exist_ok=True)
    if not os.path.exists(p):
        try:
            req = urllib.request.Request(
                f"https://json.edhrec.com/pages/commanders/{slug}.json",
                headers={"User-Agent": "deck-analysis/0.1"},
            )
            open(p, "wb").write(urllib.request.urlopen(req).read())
        except Exception:  # noqa: BLE001
            open(p, "w").write("{}")
        time.sleep(0.3)
    d = json.load(open(p))
    if "container" not in d:
        return None
    out: dict[str, float] = {}
    for cl in d["container"]["json_dict"]["cardlists"]:
        for v in cl["cardviews"]:
            if v.get("num_decks") and v.get("potential_decks"):
                out[v["name"]] = v["num_decks"] / v["potential_decks"]
    return out


def card_incs(
    pkg: dict, p: Pages, s: str, cap: float = 0.25, own: dict[str, float] | None = None
) -> list[float]:
    """Per card: the commander's own page if it lists the card, else the card page, else half the
    card page's cutoff as a share of the commander's decks, capped (small commanders: no bound)."""
    out = []
    for c in pkg["cards"]:
        if own is not None and c in own:
            out.append(own[c])
        elif c in p.inc.get(s, {}):
            out.append(p.inc[s][c])
        elif own is not None:
            out.append(
                0.01
            )  # on neither the card's nor its own page (which lists ~300 cards)
        else:
            out.append(min(0.5 * p.cutoff[c] / p.pot[s], cap))
    return out


def pb_ge(ps: list[float], k: int) -> float:
    dist = [1.0]
    for q in ps:
        nd = [0.0] * (len(dist) + 1)
        for i, x in enumerate(dist):
            nd[i] += x * (1 - q)
            nd[i + 1] += x * q
        dist = nd
    return sum(dist[k:])
