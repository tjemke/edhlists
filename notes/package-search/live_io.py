"""EDHREC access for the live test, paced like edh-scout (1 s JSON, 2 s deck pages), cached on disk."""

import json
import os
import re
import time
import urllib.request
from typing import Any

UA = "edh-scout-prototype (personal deck-browsing tool; sequential, cached requests)"
GAP = {"json.edhrec.com": 1.0, "edhrec.com": 2.0}
_last: dict[str, float] = {}
COUNT: dict[str, int] = {"table": 0, "deck": 0, "cmdpage": 0, "cardpage": 0}


def get(url: str) -> bytes:
    host = url.split("/")[2]
    wait = GAP.get(host, 1.0) - (time.time() - _last.get(host, 0.0))
    if wait > 0:
        time.sleep(wait)
    _last[host] = time.time()
    for attempt in range(3):
        try:
            return urllib.request.urlopen(
                urllib.request.Request(url, headers={"User-Agent": UA}), timeout=60
            ).read()
        except Exception:
            if attempt == 2:
                raise
            time.sleep(2 ** (attempt + 1))
    raise AssertionError


def cached(path: str, url: str, kind: str) -> bytes:
    if not os.path.exists(path):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        data = get(url)
        COUNT[kind] += 1
        open(path, "wb").write(data)
    return open(path, "rb").read()


def deck_table(slug: str) -> list[dict[str, Any]]:
    d = json.loads(
        cached(
            f"live/tables/{slug}.json",
            f"https://json.edhrec.com/pages/decks/{slug}.json",
            "table",
        )
    )
    return d.get("table", [])


PUSH = re.compile(r'self\.__next_f\.push\(\[1,"((?:[^"\\]|\\.)*)"\]\)')


def deck(urlhash: str) -> set[str] | None:
    p = f"live/decks/{urlhash}.json"
    if not os.path.exists(p):
        os.makedirs("live/decks", exist_ok=True)
        try:
            html = get(f"https://edhrec.com/deckpreview/{urlhash}").decode()
        except Exception:  # noqa: BLE001
            json.dump(None, open(p, "w"))
            return None
        COUNT["deck"] += 1
        blob = "".join(json.loads(f'"{m}"') for m in PUSH.findall(html))
        cards = None
        dec = json.JSONDecoder()
        for m in re.finditer(r'"recs":\[', blob):
            j = m.start()
            while j > max(0, m.start() - 20000):
                j -= 1
                if blob[j] != "{":
                    continue
                try:
                    v, _ = dec.raw_decode(blob, j)
                except ValueError:
                    continue
                if (
                    isinstance(v, dict)
                    and "recs" in v
                    and ("commanderRec" in v or "price" in v or "salt" in v)
                ):
                    cards = [
                        r["name"]
                        for r in v["recs"]
                        if r.get("role") != "commander"
                        and r.get("category") != "type-commander"
                    ]
                    break
            if cards:
                break
        json.dump(cards, open(p, "w"))
    v = json.load(open(p))
    return set(v) if v else None
