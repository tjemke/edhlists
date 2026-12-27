//! Reading decks from [Archidekt](https://archidekt.com): its public deck API
//! (`archidekt.com/api/decks/<id>/`), and the deck an article's list page shows.

use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde_json::Value;

use crate::deck::{Deck, DeckMeta};
use crate::http::{Http, Ttl};
use crate::text::link_path;

const SITE: &str = "https://archidekt.com";

/// What a link to Archidekt points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link<'a> {
    /// A deck, by its number: `decks/<id>[/<name>]`, `decks/image/<id>`, `playtester-v2/<id>`.
    Deck(&'a str),
    /// A list in an article (`articles/<source>/<article>/<list>`), a deck its page names.
    Article(&'a str),
}

pub fn link(link: &str) -> Option<Link<'_>> {
    let path = link_path(link, "archidekt.com")?.trim_end_matches('/');
    let mut parts = path.split('/');
    let id = match (parts.next()?, parts.next()?) {
        ("decks", "image") => parts.next()?,
        ("decks" | "playtester-v2", id) => id,
        ("articles", _) => {
            let ok = path.split('/').count() == 4
                && path
                    .split('/')
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)));
            return ok.then_some(Link::Article(path));
        }
        _ => return None,
    };
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then_some(Link::Deck(id))
}

pub fn deck_url(id: &str) -> String {
    format!("{SITE}/decks/{id}")
}

/// A deck as it is now (one request; the copy kept is used only when Archidekt can't be reached).
pub fn deck(http: &Http, id: &str) -> Result<Deck> {
    let v: Value = http.cached_json(&format!("{SITE}/api/decks/{id}/"), None, Ttl::For(Duration::ZERO))?;
    parse_deck(&v, id)
}

/// The number of the deck an article's list page shows (one request, ~1.5 MB).
pub fn article_deck_id(http: &Http, path: &str) -> Result<String> {
    static DATA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap());
    let bytes = http.get_bytes(&format!("{SITE}/{path}"))?;
    let html = String::from_utf8_lossy(&bytes);
    let data = DATA.captures(&html).ok_or_else(|| anyhow!("no page data in {SITE}/{path}"))?;
    let v: Value = serde_json::from_str(&data[1]).with_context(|| format!("page data of {SITE}/{path}"))?;
    let id = &v["props"]["pageProps"]["redux"]["deck"]["id"];
    id.as_u64()
        .map(|n| n.to_string())
        .ok_or_else(|| anyhow!("no deck in {SITE}/{path} — Archidekt's page format may have changed"))
}

/// Read a deck from the API's answer. The commander is a card in a premier category (Archidekt's
/// "Commander"); a card whose first category isn't in the deck (Maybeboard, Sideboard) is left out.
pub fn parse_deck(v: &Value, id: &str) -> Result<Deck> {
    let categories = v["categories"].as_array().into_iter().flatten();
    let in_deck: BTreeMap<&str, (bool, bool)> = categories
        .filter_map(|c| {
            let flags = (c["includedInDeck"].as_bool().unwrap_or(true), c["isPremier"].as_bool().unwrap_or(false));
            Some((c["name"].as_str()?, flags))
        })
        .collect();
    let mut commanders = Vec::new();
    let mut cards = BTreeMap::new();
    for entry in v["cards"].as_array().into_iter().flatten() {
        let Some(name) = entry["card"]["oracleCard"]["name"].as_str() else { continue };
        let card_categories: Vec<&str> =
            entry["categories"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let flags = |c: &&str| in_deck.get(c).copied().unwrap_or((true, false));
        if card_categories.first().is_some_and(|c| !flags(c).0) || entry["companion"].as_bool() == Some(true) {
            continue;
        }
        if card_categories.iter().any(|c| flags(c).1) {
            if !commanders.iter().any(|c| c == name) {
                commanders.push(name.to_string());
            }
        } else {
            *cards.entry(name.to_string()).or_insert(0) += entry["quantity"].as_u64().unwrap_or(1) as u32;
        }
    }
    if cards.is_empty() {
        bail!("Archidekt deck {id} has no cards (or is private)");
    }
    Ok(Deck {
        id: format!("archidekt-{id}"),
        commanders,
        cards,
        meta: DeckMeta { source_url: Some(deck_url(id)), ..Default::default() },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deck_link_gives_its_number_whichever_page_it_is() {
        for l in [
            "https://archidekt.com/decks/7031486",
            "https://www.archidekt.com/decks/7031486/buffs_by_hans",
            "archidekt.com/decks/7031486/buffs_by_hans/playtest?x=1#y",
            "https://archidekt.com/decks/image/7031486",
            "https://archidekt.com/playtester-v2/7031486/share/abc",
        ] {
            assert_eq!(link(l), Some(Link::Deck("7031486")), "{l:?} should read as deck 7031486");
        }
        let article = "https://archidekt.com/articles/edhrec/building-alien-typal/karolina-deck-tech?utm_source=edhrec";
        assert_eq!(link(article), Some(Link::Article("articles/edhrec/building-alien-typal/karolina-deck-tech")));
        for not in [
            "https://archidekt.com/decks/",
            "https://archidekt.com/decks/abc",
            "https://archidekt.com/snapshots/123",
            "https://archidekt.com/articles/edhrec/building-alien-typal",
            "https://archidekt.com/articles/edhrec/../x/y",
            "https://moxfield.com/decks/7031486",
        ] {
            assert_eq!(link(not), None, "{not:?} isn't a link to an Archidekt deck");
        }
    }

    #[test]
    fn a_deck_keeps_its_commander_apart_and_leaves_the_maybeboard_out() {
        let card = |name: &str, qty: u32, cats: &[&str]| serde_json::json!({"quantity": qty, "categories": cats, "card": {"oracleCard": {"name": name}}});
        let v = serde_json::json!({
            "categories": [
                {"name": "Commander", "includedInDeck": true, "isPremier": true},
                {"name": "Ramp", "includedInDeck": true, "isPremier": false},
                {"name": "Maybeboard", "includedInDeck": false, "isPremier": false}],
            "cards": [
                card("Karolina Dean, Runaway", 1, &["Commander"]),
                card("Sol Ring", 1, &["Ramp"]),
                card("Forest", 30, &[]),
                card("Cultivate", 1, &["Maybeboard", "Ramp"])]});
        let deck = parse_deck(&v, "29621448").unwrap();
        assert_eq!(deck.commanders, ["Karolina Dean, Runaway"]);
        let cards: Vec<(&str, u32)> = deck.cards.iter().map(|(n, q)| (n.as_str(), *q)).collect();
        assert_eq!(cards, [("Forest", 30), ("Sol Ring", 1)], "the maybeboard's Cultivate should be left out");
        assert_eq!(deck.meta.source_url.as_deref(), Some("https://archidekt.com/decks/29621448"));
        assert!(parse_deck(&serde_json::json!({"cards": []}), "1").is_err(), "an empty deck should be an error");
    }
}
