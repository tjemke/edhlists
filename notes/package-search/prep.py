"""Load every stored deck once into a compact pickle: per commander, decks as sets of card ids."""

import json
import pickle
import sqlite3
from collections import Counter

c = sqlite3.connect("/work/all.sqlite")
names: dict[str, int] = {}
decks: dict[str, list[frozenset[int]]] = {}
for slug, cards in c.execute("select slug, cards from deck"):
    ids = frozenset(names.setdefault(n, len(names)) for n in json.loads(cards))
    decks.setdefault(slug, []).append(ids)
freq: dict[str, Counter[int]] = {
    s: Counter(i for d in ds for i in d) for s, ds in decks.items()
}
pickle.dump(
    {"names": list(names), "decks": decks, "freq": freq}, open("stored.pkl", "wb")
)
print(
    len(names),
    "cards",
    len(decks),
    "commanders",
    sum(map(len, decks.values())),
    "decks",
)
