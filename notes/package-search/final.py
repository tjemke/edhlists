import sim
from est import card_incs, cmd_page, pb_ge
from rules import RULES, install
from sim import DECKS, Pages, World, evaluate


def order(power: float, use_stored: bool):  # noqa: ANN201
    def f(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
        rows = []
        for s in p.inc:
            if s not in DECKS:
                continue
            ps = card_incs(pkg, p, s, own=cmd_page(s))
            est = max(pb_ge(ps, pkg["k"]), 0.002) ** power
            st = w.stored.get(s, [])
            if use_stored and len(st) >= 5:
                hit = sum(w.passes(d) for d in st)
                # stored decks outweigh the page after a handful (as for a fetched deck, 6 decks' worth)
                est = (hit + 6 * est) / (len(st) + 6)
            rows.append((est, s))
        rows.sort(reverse=True)
        return [(s, e) for e, s in rows]

    return f


if __name__ == "__main__":
    sim.PRIOR_DECKS = 6.0
    install(RULES["rate / (matches+1)"])
    print("no stored decks:")
    evaluate({f"estimate^{pw}": order(pw, False) for pw in (1.0, 0.8, 0.65)}, seeds=2)
    install(RULES["thompson / (matches+1)"])
    evaluate(
        {f"thompson, estimate^{pw}": order(pw, False) for pw in (1.0, 0.8)}, seeds=2
    )
    install(RULES["rate / (matches+1)"])
    print("10% of decks stored for half the commanders:")
    evaluate(
        {
            "estimate^0.8, stored decks judged at scan (today)": order(0.8, False),
            "estimate^0.8, stored decks also order candidates": order(0.8, True),
        },
        stored_frac=0.1,
        seeds=2,
    )
