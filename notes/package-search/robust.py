import statistics as st

import sim
from final import order
from orders import m0_pages_then_size
from rules import RULES, install
from sim import DECKS, ID, PKGS, evaluate, pages_for

lens = [
    (len(pages_for(p["cards"]).inc), sum(s in DECKS for s in pages_for(p["cards"]).inc))
    for p in PKGS
]
print(
    f"candidates per package from card pages: median {st.median(a for a, _ in lens)}, of them with stored decks {st.median(b for _, b in lens)}"
)
base = [dict(p) for p in PKGS]
for k in (4, 6):
    PKGS.clear()
    for p in base:
        q = dict(p, k=k)
        ids = {ID[c] for c in p["cards"]}
        q["truth"] = {s: sum(len(d & ids) >= k for d in ds) for s, ds in DECKS.items()}
        q["homes"] = {
            s: n for s, n in q["truth"].items() if n >= 3 and n / len(DECKS[s]) >= 0.05
        }
        PKGS.append(q)
    print(f"--- k={k} of 10")
    install(RULES["today: sqrt(elig) x rate / fetches"])
    sim.PRIOR_DECKS = 6.0
    evaluate({"today: pages then size, overall prior": m0_pages_then_size}, seeds=1)
    install(RULES["rate / (matches+1)"])
    evaluate({"prototype": order(0.8, False)}, seeds=1)
