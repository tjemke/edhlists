import sim
from orders3 import ranked
from rules import RULES, install
from sim import DECKS, evaluate


def oracle(pkg, p, w):  # noqa: ANN001, ANN201
    rows = [
        (s, max(pkg["truth"][s] / len(DECKS[s]), 0.002))
        for s, _ in ranked(pkg, p, True, 1.0)
    ]
    rows.sort(key=lambda x: -x[1])
    return rows


for rule in (
    "today: sqrt(elig) x rate / fetches",
    "rate / (matches+1)",
    "thompson / (matches+1)",
):
    install(RULES[rule])
    sim.PRIOR_DECKS = 1000.0
    evaluate({f"ORACLE rates, {rule}": oracle}, seeds=2)
