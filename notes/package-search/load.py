import json
import sqlite3
from typing import Any

DB = "/work/all.sqlite"


def page_synergy(path: str = "page.json") -> dict[str, float]:
    d: dict[str, Any] = json.load(open(path))
    out: dict[str, float] = {}
    for cl in d["container"]["json_dict"]["cardlists"]:
        for v in cl["cardviews"]:
            out[v["name"]] = v.get("synergy") or 0.0
    return out


def decks() -> list[dict[str, Any]]:
    c = sqlite3.connect(DB)
    rows = c.execute(
        "select d.id, d.cards, d.tags, d.price, s.synergy, s.power, s.bracket, d.savedate "
        "from deck d join score s using(id) where slug='karolina-dean-runaway'"
    ).fetchall()
    return [
        dict(
            id=r[0],
            cards=json.loads(r[1]),
            tags=json.loads(r[2]),
            price=r[3],
            synergy=r[4],
            power=r[5],
            bracket=r[6],
            date=r[7],
        )
        for r in rows
    ]
