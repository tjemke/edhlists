import math
import random

import sim
from orders3 import make
from sim import Plan, evaluate

RNG = random.Random(1)


def today(self: Plan, i: int) -> float:
    return math.sqrt(self.eligible[i]) * self.rate(i) / (self.taken[i] + 0.5)


def per_match(self: Plan, i: int) -> float:
    # value of a fetch: chance it passes, less as the commander's matches pile up
    return self.rate(i) / (self.passed[i] + 1)


def per_match_sqrt(self: Plan, i: int) -> float:
    return self.rate(i) / math.sqrt(self.passed[i] + 1)


def capped(self: Plan, i: int) -> float:
    base = today(self, i)
    return base * (0.2 if self.passed[i] >= 4 else 1.0)


def thompson(self: Plan, i: int) -> float:
    prior = self.prior[i]
    base = prior if prior is not None else 0.05
    a = self.passed[i] + sim.PRIOR_DECKS * base
    b = (self.judged[i] - self.passed[i]) + sim.PRIOR_DECKS * (1 - base)
    return RNG.betavariate(max(a, 1e-3), max(b, 1e-3)) / (self.passed[i] + 1)


RULES = {
    "today: sqrt(elig) x rate / fetches": today,
    "rate / (matches+1)": per_match,
    "rate / sqrt(matches+1)": per_match_sqrt,
    "today, 1/5 after 4 matches": capped,
    "thompson / (matches+1)": thompson,
}


def install(rule):  # noqa: ANN001, ANN201
    def nxt(self: Plan) -> int | None:
        best, bi = -1.0, None
        for i in range(len(self.eligible)):
            if self.queued[i] > 0:
                v = rule(self, i)
                if v > best:
                    best, bi = v, i
        return bi

    Plan.next = nxt  # type: ignore[method-assign]


if __name__ == "__main__":
    for name, rule in RULES.items():
        install(rule)
        evaluate({name: make(True, 1.0)}, seeds=2)
