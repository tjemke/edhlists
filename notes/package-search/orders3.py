import sim
from est import card_incs, cmd_page, pb_ge
from sim import DECKS, Pages, evaluate


def ranked(
    pkg: dict, p: Pages, use_own: bool, scale: float
) -> list[tuple[str, float | None]]:
    rows = []
    for s in p.inc:
        if s not in DECKS:
            continue
        own = cmd_page(s) if use_own else None
        ps = card_incs(pkg, p, s, own=own)
        rows.append((sum(ps), s, max(scale * pb_ge(ps, pkg["k"]), 0.002)))
    rows.sort(reverse=True)
    return [(s, pr) for _, s, pr in rows]


def make(use_own: bool, scale: float):  # noqa: ANN201
    return lambda pkg, p, w: ranked(pkg, p, use_own, scale)


if __name__ == "__main__":
    sim.PRIOR_DECKS = 6.0
    evaluate(
        {
            "card pages, capped, PB x1": make(False, 1.0),
            "card pages, capped, PB x0.5": make(False, 0.5),
            "+ own page, PB x1": make(True, 1.0),
            "+ own page, PB x0.5": make(True, 0.5),
        },
        seeds=2,
    )
