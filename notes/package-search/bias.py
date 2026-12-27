import statistics as st

from est import card_incs, cmd_page, pb_ge
from sim import DECKS, ID, PKGS, pages_for

rows = []
for pkg in PKGS:
    p = pages_for(pkg["cards"])
    for s in p.inc:
        if s not in DECKS:
            continue
        own = cmd_page(s)
        if own is None:
            continue
        ps = card_incs(pkg, p, s, own=own)
        stored_inc = [
            sum(ID[c] in d for d in DECKS[s]) / len(DECKS[s]) for c in pkg["cards"]
        ]
        rate = pkg["truth"][s] / len(DECKS[s])
        rows.append(
            (
                s,
                rate,
                pb_ge(ps, pkg["k"]),
                pb_ge(stored_inc, pkg["k"]),
                sum(ps),
                sum(stored_inc),
            )
        )
# misses: true rate >= 5% but estimate < 1%
miss = [r for r in rows if r[1] >= 0.05 and r[2] < 0.01]
print(
    f"{len(rows)} (package, commander) pairs; {sum(r[1] >= 0.05 for r in rows)} homes; {len(miss)} homes with estimate < 1%"
)
print("those misses: summed inclusion of the package, EDHREC page vs stored decks")
for s, rate, pe, ps_, se, ss in sorted(miss, key=lambda r: -r[1])[:15]:
    print(
        f"   {s[:40]:40s} true {rate:5.1%}  est {pe:5.1%}   sum incl: EDHREC {se:4.2f} stored {ss:4.2f}"
    )
# calibration with stored inclusions (removes the bias) vs EDHREC's
for lo, hi in ((0, 0.01), (0.01, 0.05), (0.05, 0.15), (0.15, 0.4), (0.4, 1.01)):
    b = [r for r in rows if lo <= r[2] < hi]
    c = [r for r in rows if lo <= r[3] < hi]
    print(
        f"est {lo:.2f}-{hi:.2f}: EDHREC-based n={len(b):4d} obs {st.mean(r[1] for r in b) if b else 0:.3f} | "
        f"stored-incl-based n={len(c):4d} obs {st.mean(r[1] for r in c) if c else 0:.3f} (pred {st.mean(r[3] for r in c) if c else 0:.3f})"
    )
