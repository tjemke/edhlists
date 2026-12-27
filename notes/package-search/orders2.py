import statistics as st

from orders import m2_sum_with_bound
from sim import PKGS, Pages, World, evaluate, pages_for, DECKS


def pb_ge(ps: list[float], k: int) -> float:
    dist = [1.0]
    for p in ps:
        nd = [0.0] * (len(dist) + 1)
        for i, q in enumerate(dist):
            nd[i] += q * (1 - p)
            nd[i + 1] += q * p
        dist = nd
    return sum(dist[k:])


def incs(pkg: dict, p: Pages, s: str) -> list[float]:
    return [p.inc[s].get(c, 0.5 * p.cutoff[c] / p.pot[s]) for c in pkg["cards"]]


def with_prior(prior_fn):  # noqa: ANN001, ANN201
    def order(pkg: dict, p: Pages, w: World) -> list[tuple[str, float | None]]:
        return [(s, prior_fn(pkg, p, s)) for s, _ in m2_sum_with_bound(pkg, p, w)]

    return order


def pb_prior(pkg: dict, p: Pages, s: str) -> float:
    return max(pb_ge(incs(pkg, p, s), pkg["k"]), 0.002)


def mean_inc_prior(pkg: dict, p: Pages, s: str) -> float:
    # a rate that grows with mean inclusion, steeply: (mean)^2, clamped
    m = sum(incs(pkg, p, s)) / len(pkg["cards"])
    return min(max(m * m * 2, 0.002), 0.9)


if __name__ == "__main__":
    # how well calibrated is PB as a pass rate?
    errs = []
    for pkg in PKGS:
        p = pages_for(pkg["cards"])
        for s in p.inc:
            if s in DECKS:
                errs.append(
                    (
                        pb_prior(pkg, p, s),
                        pkg["truth"][s] / len(DECKS[s]),
                        mean_inc_prior(pkg, p, s),
                    )
                )
    for lo, hi in ((0, 0.01), (0.01, 0.05), (0.05, 0.15), (0.15, 0.4), (0.4, 1.01)):
        b = [e for e in errs if lo <= e[0] < hi]
        if b:
            print(
                f"PB {lo:.2f}-{hi:.2f}: n={len(b):3d} mean predicted {st.mean(e[0] for e in b):.3f} observed {st.mean(e[1] for e in b):.3f}"
            )
    evaluate(
        {
            "m2, overall prior (today)": m2_sum_with_bound,
            "m2 + PB prior": with_prior(pb_prior),
            "m2 + mean-incl prior": with_prior(mean_inc_prior),
        }
    )
