import json
import os
import re
import time
import urllib.request
from collections import defaultdict

ARCH: dict[str, list[str]] = {
    "1 cast-from-exile core": [
        "Prosper, Tome-Bound",
        "Faldorn, Dread Wolf Herald",
        "Wild Wasteland",
        "Eruth, Tormented Prophet",
        "Loot, the Key to Everything",
        "Wild-Magic Sorcerer",
        "Passionate Archaeologist",
        "Vega, the Watcher",
        "Laelia, the Blade Reforged",
        "Hex Magic",
        "Delayed Blast Fireball",
        "Party Thrasher",
        "Escape to the Wilds",
    ],
    "2 Runaways": [
        "Nico Minoru, Runaway",
        "Chase Stein, Runaway",
        "Victor Mancha, Runaway",
        "Alex Wilder, Runaway",
        "Molly Hayes, Runaway",
        "Gert and Old Lace, Runaways",
        "Crossover Collaboration",
        "Wiccan, Young Avenger",
        "Interdimensional Web Watch",
        "Doc Aurlock, Grizzled Genius",
    ],
    "3 graveyard storm": [
        "Past in Flames",
        "Underworld Breach",
        "Faithless Looting",
        "Ruby Medallion",
        "Mana Geyser",
        "Wrenn's Resolve",
        "Strike It Rich",
        "Laughing Mad",
        "Will of the Jeskai",
        "Dance with Calamity",
        "Tablet of Discovery",
        "Flashback",
    ],
    "4 foretell / self-exile": [
        "Sage of the Beyond",
        "Saw It Coming",
        "Doomskar",
        "Ultimate Magic: Holy",
        "Impending Flux",
        "Surge of Brilliance",
        "Cosmic Intervention",
        "Ravenform",
        "Monk Gyatso",
        "Appa, Steadfast Guardian",
        "Blazing Firesinger",
        "Emeritus of Woe",
    ],
    "5 activated abilities": [
        "Kenrith, the Returned King",
        "Zirda, the Dawnwaker",
        "Agatha of the Vile Cauldron",
        "Super-Skrull",
        "Biomancer's Familiar",
        "Svella, Ice Shaper",
        "Training Grounds",
        "Gogo, Master of Mimicry",
        "Sisay, Weatherlight Captain",
        "Legacy Weapon",
        "Redshift, Rocketeer Chief",
    ],
    "6 transforming heroes": [
        "Monica Rambeau",
        "Miles Morales",
        "Bruce Banner",
        "Nick Fury, Agent of S.H.I.E.L.D.",
        "King T'Challa",
        "Jennifer Walters",
        "Peter Parker",
        "Captain Marvel, Earth's Protector",
        "Shang-Chi, Martial Mentor",
        "Hulk, Gamma Goliath",
    ],
    "7 theft": [
        "Brainstealer Dragon",
        "Thief of Sanity",
        "Gonti, Canny Acquisitor",
        "Gonti, Night Minister",
        "Gonti, Lord of Luxury",
        "Siphon Insight",
        "Cunning Rhetoric",
        "Court of Locthwain",
        "Laughing Jasper Flint",
        "Hostage Taker",
        "Tasha, the Witch Queen",
    ],
}


def slug(n: str) -> str:
    import unicodedata

    n = (
        unicodedata.normalize("NFKD", n.split(" // ")[0])
        .encode("ascii", "ignore")
        .decode()
    )
    n = n.lower().replace("'", "").replace("+", "plus-")
    return re.sub(r"[^a-z0-9]+", "-", n).strip("-")


def page(card: str) -> dict | None:
    p = f"cardpages/{slug(card)}.json"
    if not os.path.exists(p):
        try:
            req = urllib.request.Request(
                f"https://json.edhrec.com/pages/cards/{slug(card)}.json",
                headers={"User-Agent": "deck-analysis/0.1"},
            )
            data = urllib.request.urlopen(req).read()
        except Exception as e:  # noqa: BLE001
            print("  !", card, e)
            return None
        open(p, "wb").write(data)
        time.sleep(0.3)
    d = json.load(open(p))
    if "redirect" in d and "container" not in d:
        target = d["redirect"].rsplit("/", 1)[-1]
        q = f"cardpages/{target}.json"
        if not os.path.exists(q):
            req = urllib.request.Request(
                f"https://json.edhrec.com/pages/cards/{target}.json",
                headers={"User-Agent": "deck-analysis/0.1"},
            )
            open(q, "wb").write(urllib.request.urlopen(req).read())
        d = json.load(open(q))
    return d


kar = json.load(open("page.json"))
kar_inc = {
    v["name"]: v["num_decks"] / v["potential_decks"]
    for cl in kar["container"]["json_dict"]["cardlists"]
    for v in cl["cardviews"]
    if v.get("num_decks") and v.get("potential_decks")
}
for name, cards in ARCH.items():
    inc: dict[str, dict[str, float]] = defaultdict(dict)
    size: dict[str, int] = {}
    for c in cards:
        d = page(c)
        if not d:
            continue
        for cl in d["container"]["json_dict"]["cardlists"]:
            if cl.get("tag") != "topcommanders":
                continue
            for v in cl["cardviews"]:
                if v["name"] == c:
                    continue  # the card's own deck as commander
                inc[v["name"]][c] = v["num_decks"] / v["potential_decks"]
                size[v["name"]] = v["potential_decks"]
    rows = []
    for cmd, m in inc.items():
        mean = sum(m.values()) / len(cards)
        rows.append((mean, sum(x >= 0.3 for x in m.values()), cmd))
    rows.sort(reverse=True)
    k = sum(kar_inc.get(c, 0) for c in cards) / len(cards)
    kn = sum(kar_inc.get(c, 0) >= 0.3 for c in cards)
    print(
        f"\n## {name}   (Karolina, all decks: mean {k:.0%}, {kn}/{len(cards)} cards at 30%+)"
    )
    for mean, n30, cmd in rows[:8]:
        print(
            f"   {mean:4.0%} mean  {n30:2d}/{len(cards)} at 30%+  {cmd} ({size[cmd]} decks)"
        )
