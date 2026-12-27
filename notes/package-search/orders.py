import random

from sim import Pages, World, evaluate


def m0_pages_then_size(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
    """merge_candidates generalized: on more pages first, then fewest decks-with-card (its min)."""
    rows = [(len(p.inc[s]), min(p.num[s].values()), s) for s in p.inc]
    rows.sort(reverse=True)
    return [(s, None) for _, _, s in rows]


def m1_sum_inclusion(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
    rows = [(sum(p.inc[s].values()), s) for s in p.inc]
    rows.sort(reverse=True)
    return [(s, None) for _, s in rows]


def m2_sum_with_bound(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
    rows = []
    for s in p.inc:
        tot = 0.0
        for c in pkg["cards"]:
            tot += p.inc[s].get(c, 0.5 * p.cutoff[c] / p.pot[s])
        rows.append((tot, s))
    rows.sort(reverse=True)
    return [(s, None) for _, s in rows]


def random_order(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
    xs = list(p.inc)
    random.Random(0).shuffle(xs)
    return [(s, None) for s in xs]


if __name__ == "__main__":
    evaluate(
        {
            "random order of page commanders": random_order,
            "m0 pages, then size": m0_pages_then_size,
            "m1 summed inclusion": m1_sum_inclusion,
            "m2 summed incl. + bound": m2_sum_with_bound,
        }
    )
