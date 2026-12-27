//! Commander Spellbook's templates in a deck: a combo piece the site leaves generic ("Instant or
//! Sorcery that untaps a Creature"), with the Scryfall search for the cards that fit it. Which
//! cards fit is worked out once per template, the first time a deck needs it.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use edh_data::cards::CardDb;
use edh_data::combos::{ComboDb, Template};
use edh_data::tags::Tags;
use edh_data::types::{CardType, Types, subtypes};
use edh_query::Query;

/// Why a template a combo requires is in the combo database.
const KNOWN: &str = "ComboDb::new and ComboDb::load check that every template a combo requires is there";

/// The cards that fit each of the combo database's templates, as far as they can be checked.
pub struct Templates<'a> {
    cards: &'a CardDb,
    combos: &'a ComboDb,
    /// Scryfall Tagger's tags, for the templates that search by `otag:`.
    tags: &'a Tags,
    /// Per template: the names of the cards that fit it, or `None` when it can't be checked.
    fits: HashMap<u32, OnceLock<Option<HashSet<String>>>>,
    /// Every subtype a card has (lowercased), which a template's name keeps capitalized.
    subtypes: OnceLock<HashSet<String>>,
}

impl<'a> Templates<'a> {
    /// Without Scryfall Tagger's `tags`, templates that search by `otag:` (template 28, the
    /// untapper, among them) can't be checked.
    pub fn new(cards: &'a CardDb, combos: &'a ComboDb, tags: &'a Tags) -> Self {
        Self {
            cards,
            combos,
            tags,
            fits: combos.templates.keys().map(|&id| (id, OnceLock::new())).collect(),
            subtypes: OnceLock::new(),
        }
    }

    /// The names of the cards that fit template `id`, or `None` when that can't be checked:
    /// Spellbook gives no search for it, or one this crate can't read, or one that finds no card
    /// at all (which says more about the reading than about the cards).
    pub fn cards(&self, id: u32) -> Option<&HashSet<String>> {
        self.fits.get(&id).expect(KNOWN).get_or_init(|| self.find(id)).as_ref()
    }

    fn find(&self, id: u32) -> Option<HashSet<String>> {
        let source = self.template(id).query.as_deref()?;
        let mut query = Query::parse(source).ok()?;
        query.resolve(self.cards, self.tags).ok()?;
        let fits: HashSet<String> =
            self.cards.cards.iter().filter(|c| query.matches(c)).map(|c| c.name.clone()).collect();
        (!fits.is_empty()).then_some(fits)
    }

    /// Template `id` as a combo line names it, `quantity` of them: "an instant/sorcery that untaps
    /// a creature", "2× permanent with affinity and a generic mana cost".
    pub fn phrase(&self, id: u32, quantity: u32) -> String {
        phrase(&self.template(id).name, quantity, self.subtypes())
    }

    /// Template `id`, which a combo requires.
    fn template(&self, id: u32) -> &Template {
        self.combos.template(id).expect(KNOWN)
    }

    fn subtypes(&self) -> &HashSet<String> {
        self.subtypes.get_or_init(|| {
            let faces = self.cards.cards.iter().flat_map(|c| c.type_line.split("//"));
            // Not a planeswalker's or a battle's: "Planeswalker — You", "Battle — Control Point".
            let words = faces
                .filter(|face| {
                    let t = Types::parse(face);
                    !t.is(CardType::Planeswalker) && !t.is(CardType::Battle)
                })
                .flat_map(subtypes);
            words.map(str::to_lowercase).collect()
        })
    }
}

/// A Spellbook template name as words in a sentence: Spellbook's Title Case lowered, except for
/// subtypes ("a Zombie creature", as rules text writes them), abbreviations (ETB, MV) and what's
/// quoted; "Instant or Sorcery" and "Artifact / Creature" joined with a slash; and "a" or "an" in
/// front of one, or the count in front of more.
fn phrase(name: &str, quantity: u32, subtypes: &HashSet<String>) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut quoted = false;
    for word in name.replace(" / ", "/").split_whitespace() {
        let starts_quote = !quoted && word.starts_with('"');
        let lowered = if quoted || starts_quote { word.to_string() } else { lower_word(word, subtypes) };
        quoted ^= word.matches('"').count() % 2 == 1;
        words.push(lowered);
    }
    // "instant or sorcery that …" -> "instant/sorcery that …"
    if words.len() > 3 && words[1] == "or" {
        let joined = format!("{}/{}", words[0], words[2]);
        words.splice(0..3, [joined]);
    }
    let text = words.join(" ");
    if quantity > 1 {
        return format!("{quantity}× {text}");
    }
    let first = words.first().map(String::as_str).unwrap_or("");
    let lead = first.split(['-', '/']).next().unwrap_or("").to_lowercase();
    let counted = ["a", "an", "any", "one", "two", "three"].contains(&lead.as_str())
        || lead.starts_with(|c: char| c.is_ascii_digit());
    // "Cards Allowing …", "Effects that …", "Increases …": no article.
    let plural = lead.ends_with('s') && !lead.ends_with("ss");
    if counted || plural || first.is_empty() {
        return text;
    }
    let article = if lead.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
    format!("{article} {text}")
}

/// One word of a template name, in lower case if it is a Title Case word that isn't a subtype:
/// each part between hyphens and slashes on its own ("To/By", "Man-Land").
fn lower_word(word: &str, subtypes: &HashSet<String>) -> String {
    let mut out = String::with_capacity(word.len());
    for part in word.split_inclusive(['-', '/']) {
        let letters: Vec<char> = part.chars().filter(|c| c.is_alphabetic()).collect();
        // A mana symbol ({R}) or a lone letter (X) is kept as it is.
        let title = !part.contains('{')
            && letters.len() > 1
            && letters[0].is_uppercase()
            && letters[1..].iter().all(|c| c.is_lowercase());
        let bare = part.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        if title && !subtypes.contains(&bare) {
            out.push_str(&part.to_lowercase());
        } else {
            out.push_str(part);
        }
    }
    out
}

/// Combos with a generic piece, for the tests that score or show one.
#[cfg(test)]
pub(crate) mod fixtures {
    use std::collections::BTreeMap;

    use edh_data::combos::{Combo, ComboCard, ComboDb, Requirement, Template};

    /// Spellbook's template 28, an instant or sorcery that untaps a creature; [`combo_db`] gives it
    /// a search on "untap target creature" (Spellbook's own asks Tagger).
    pub const UNTAPPER: u32 = 28;

    /// A combo of `card` and one card that fits `template`, for "Infinite magecraft triggers".
    pub fn combo_needing(id: &str, card: &str, template: u32) -> Combo {
        Combo {
            id: id.into(),
            cards: vec![ComboCard { name: card.into(), zones: "B".into(), must_be_commander: false }],
            requires: vec![Requirement { template, quantity: 1 }],
            produces: vec![1],
            bracket_tag: "S".into(),
            ..Default::default()
        }
    }

    /// A database of `combos` that names their result and knows [`UNTAPPER`] and the `other`
    /// templates.
    pub fn combo_db(combos: Vec<Combo>, other: impl IntoIterator<Item = (u32, Template)>) -> ComboDb {
        let features = BTreeMap::from([(1, "Infinite magecraft triggers".to_string())]);
        let untapper = Template {
            name: "Instant or Sorcery that untaps a Creature".into(),
            query: Some(r#"(t:instant or t:sorcery) o:"untap target creature""#.into()),
        };
        let mut templates = BTreeMap::from([(UNTAPPER, untapper)]);
        templates.extend(other);
        ComboDb::new(String::new(), features, templates, combos).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, quantity: u32) -> String {
        let subtypes: HashSet<String> =
            ["zombie", "cat", "equipment", "merfolk", "goblin", "orc", "army"].map(String::from).into();
        phrase(name, quantity, &subtypes)
    }

    #[test]
    fn template_names_read_as_words_in_a_sentence() {
        let cases = [
            ("Instant or Sorcery that untaps a Creature", "an instant/sorcery that untaps a creature"),
            ("Undying Creature", "an undying creature"),
            ("Zombie Cat Creature", "a Zombie Cat creature"),
            ("Equipment with Equip Cost = {1}", "an Equipment with equip cost = {1}"),
            (
                "Artifact / Creature with \"{T}: Add Mana\" that can tap upon ETB (Mana Rock)",
                "an artifact/creature with \"{T}: Add Mana\" that can tap upon ETB (mana rock)",
            ),
            (
                "Card Preventing Combat Damage Dealt To/By a Creature",
                "a card preventing combat damage dealt to/by a creature",
            ),
            (
                "Creature with \"When this creature ETBs, create 1+ creature token(s)\"",
                "a creature with \"When this creature ETBs, create 1+ creature token(s)\"",
            ),
            (
                "Goblin, Orc or Army Creature Castable for One Colored Mana",
                "a Goblin, Orc or Army creature castable for one colored mana",
            ),
            ("Cards Allowing a Creature to Tap for Free", "cards allowing a creature to tap for free"),
            ("One-drop creature with a second body", "one-drop creature with a second body"),
            ("Any Saga", "any saga"),
            ("Man-Land that Enters Untapped", "a man-land that enters untapped"),
            ("Creature with MV<=1", "a creature with MV<=1"),
            ("Creature Castable for {C}", "a creature castable for {C}"),
            (
                "Artifact Creature with Mana Cost X and Toughness 0",
                "an artifact creature with mana cost X and toughness 0",
            ),
        ];
        for (name, want) in cases {
            assert_eq!(read(name, 1), want, "template {name:?}");
        }
    }

    #[test]
    fn several_of_a_template_are_counted_not_given_an_article() {
        assert_eq!(
            read("Permanent with Affinity and a Generic Mana Cost", 2),
            "2× permanent with affinity and a generic mana cost"
        );
    }
}
