"""v1 with a per-commander fetch cap: a commander gets at most `cap` fetches while any other
scanned or reserve commander is left to try; only then does the cap lift."""

from typing import Any

import sim
import tune
from sim import Plan

CAP: dict[str, int | None] = {"cap": None}


_set_rule = tune.set_rule


def set_rule_capped(cfg: dict[str, Any], cap: int | None) -> None:
    _set_rule(cfg)
    inner = Plan.next
    CAP["cap"] = cap

    def nxt(self: Plan) -> int | None:
        c = CAP["cap"]
        if c is None:
            return inner(self)
        saved = list(self.queued)
        for i in range(len(self.queued)):
            if self.taken[i] >= c:
                self.queued[i] = 0
        i = inner(self)
        self.queued[:] = saved
        # every commander with decks left is at its cap (the reserve is tried first, by
        # should_expand): lift the cap
        return i if i is not None else inner(self)

    Plan.next = nxt  # type: ignore[method-assign]


if __name__ == "__main__":
    for cap in (None, 6, 10, 15):

        def capped_rule(cfg: dict[str, Any], cap: int | None = cap) -> None:
            set_rule_capped(cfg, cap)

        tune.RULE[0] = capped_rule
        orig = sim.Plan.should_expand

        # widen as soon as every live commander is at its cap
        def should_expand(self: Plan, reserve: int, _o=orig) -> bool:  # noqa: ANN001
            c = CAP["cap"]
            capped = c is not None and all(
                self.taken[i] >= c or self.queued[i] == 0
                for i in range(len(self.queued))
            )
            return _o(self, reserve) or (reserve > 0 and capped)

        sim.Plan.should_expand = should_expand  # type: ignore[method-assign]
        m = tune.measure(tune.V1, sim.PKGS)
        sim.Plan.should_expand = orig  # type: ignore[method-assign]
        print(f"cap {cap}: {tune.fmt(m)}", flush=True)


def set_rule_soft(cfg: dict[str, Any], cap: int, ratio: float) -> None:
    """A commander past `cap` fetches is skipped only while another commander's rate is at least
    `ratio` of its own: someone else plausibly has matching decks."""
    _set_rule(cfg)
    inner = Plan.next

    def nxt(self: Plan) -> int | None:
        i = inner(self)
        if i is None or self.taken[i] < cap:
            return i
        others = [
            j
            for j in range(len(self.queued))
            if j != i and self.queued[j] > 0 and self.taken[j] < cap
        ]
        if not others or max(self.rate(j) for j in others) < ratio * self.rate(i):
            return i
        saved = self.queued[i]
        self.queued[i] = 0
        k = inner(self)
        self.queued[i] = saved
        return k if k is not None else i

    Plan.next = nxt  # type: ignore[method-assign]
