//! Searching across commanders for decks that play several of a handful of cards (a package:
//! `-T '!"Bribery" or !"Acquire" or …=5+'`): which commanders to scan first, and how likely each
//! one's decks are to pass, from EDHREC's card pages and the commanders' own pages.
//!
//! Every package card's page lists the commanders that play it most, with the share of their
//! decks that do. A commander's chance of a deck with `min`+ of the cards treats the cards as
//! independent (a Poisson-binomial tail): per card, its inclusion on the commander's own page when
//! that lists it, else on the card's page, else a bound. For a commander on neither, the card is
//! played in fewer decks than the page's [cutoff](edh_data::edhrec::CardPage::cutoff); its own page
//! (~300 cards) leaving it out says it's rarer still, so it counts as [`ON_NEITHER`]. The own pages
//! are read for the [`REFINE`] commanders the card pages rank highest (a request each, cached for a
//! week, and the search reads them anyway for the ones it scans), by the search's own thread
//! before it scans (see [`crate::scout::SearchCandidates`]). Card pages alone overestimate
//! badly; with own pages the estimate reads a little low in the middle, hence the [`POWER`].
//! Measured, and these values chosen, in `notes/package-search/README.md`.

use std::collections::HashMap;

use edh_data::edhrec::{CardPage, CommanderPage, ListedCommander};
use edh_data::text::front_face;

/// Commanders whose own page is read to refine their estimate, best first by the card pages.
pub const REFINE: usize = 40;
/// A card off the commander's list on its page: this share of the page's cutoff, as a share of
/// the commander's decks, ...
const UNLISTED_SHARE: f64 = 0.5;
/// ... at most this much (a small commander could play it in any share of its decks).
const UNLISTED_CAP: f64 = 0.25;
/// A card on neither the card's page for this commander nor the commander's own page.
pub const ON_NEITHER: f64 = 0.01;
/// The least an estimate counts for, so that no candidate is written off before a deck is seen.
const FLOOR: f64 = 0.002;
/// Estimates are raised to this power: own-page estimates read low between 1% and 15%.
pub const POWER: f64 = 0.8;

/// Cards a deck must play `min`+ of, from one card filter.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// As the card database names them.
    pub cards: Vec<String>,
    pub min: u32,
}

/// A commander some package card's page lists.
#[derive(Debug)]
struct Listed {
    commander: ListedCommander,
    /// Per package card its page lists this commander for: the share of its decks playing it.
    inclusion: HashMap<String, f64>,
}

/// What EDHREC's card pages say about some packages, for ordering the commanders to search.
#[derive(Debug, Default)]
pub struct PackageSeed {
    packages: Vec<Package>,
    /// Per card whose page loaded: its cutoff.
    cutoffs: HashMap<String, u64>,
    /// In the order the pages first list them.
    listed: Vec<Listed>,
}

/// A commander to search and how likely its decks are to pass, if that's known.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub commander: ListedCommander,
    /// The chance one of its decks passes the package filters (worth a few decks in
    /// [`crate::plan`]); `None` leaves it to the rate across every commander.
    pub prior: Option<f64>,
}

impl PackageSeed {
    pub fn new(packages: Vec<Package>) -> Self {
        Self { packages, ..Default::default() }
    }

    /// Every package card once, in order: the pages to load.
    pub fn cards(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in self.packages.iter().flat_map(|p| &p.cards) {
            if !out.contains(c) {
                out.push(c.clone());
            }
        }
        out
    }

    /// EDHREC's page for one of the package cards.
    pub fn add_page(&mut self, card: &str, page: &CardPage) {
        self.cutoffs.insert(card.to_string(), page.cutoff);
        for c in &page.commanders {
            let i = match self.listed.iter().position(|l| l.commander.slug == c.slug) {
                Some(i) => i,
                None => {
                    self.listed.push(Listed { commander: c.clone(), inclusion: HashMap::new() });
                    self.listed.len() - 1
                }
            };
            let l = &mut self.listed[i];
            if l.commander.potential_decks == 0 {
                l.commander.potential_decks = c.potential_decks;
            }
            if c.potential_decks > 0 {
                l.inclusion.insert(card.to_string(), c.num_decks as f64 / c.potential_decks as f64);
            }
        }
    }

    /// Commanders the card pages list, at all.
    pub fn is_empty(&self) -> bool {
        self.listed.is_empty()
    }

    /// Per package card, how likely one of `l`'s decks is to play it.
    fn inclusions(&self, l: &Listed, package: &Package, own: Option<&CommanderPage>) -> Vec<f64> {
        package
            .cards
            .iter()
            .map(|card| {
                if let Some(stat) = own.and_then(|p| p.cards.get(front_face(card))) {
                    stat.inclusion
                } else if let Some(&inc) = l.inclusion.get(card) {
                    inc
                } else if own.is_some() {
                    ON_NEITHER
                } else {
                    let cutoff = self.cutoffs.get(card).copied().unwrap_or(0) as f64;
                    let potential = l.commander.potential_decks as f64;
                    if potential > 0.0 { (UNLISTED_SHARE * cutoff / potential).min(UNLISTED_CAP) } else { UNLISTED_CAP }
                }
            })
            .collect()
    }

    /// The chance one of `l`'s decks passes every package filter.
    fn estimate(&self, l: &Listed, own: Option<&CommanderPage>) -> f64 {
        self.packages.iter().map(|p| at_least(&self.inclusions(l, p, own), p.min as usize)).product()
    }

    /// Does a card page list this commander?
    pub fn lists(&self, slug: &str) -> bool {
        self.listed.iter().any(|l| l.commander.slug == slug)
    }

    /// A commander as a candidate, with the prior [`PackageSeed::candidates`] would give it: one
    /// the card pages list by what they say and its own page, one they don't (found some other
    /// way, such as the deck database) by its own page alone, the cards it leaves out counting as
    /// on neither. Without its page, every card counts as on neither: it goes last.
    pub fn candidate_for(&self, commander: &ListedCommander, own: Option<&CommanderPage>) -> Candidate {
        let unlisted;
        let l = match self.listed.iter().find(|l| l.commander.slug == commander.slug) {
            Some(l) => l,
            None => {
                unlisted = Listed { commander: commander.clone(), inclusion: HashMap::new() };
                &unlisted
            }
        };
        let none = CommanderPage::default();
        let est = self.estimate(l, Some(own.unwrap_or(&none)));
        Candidate { commander: l.commander.clone(), prior: Some(est.max(FLOOR).powf(POWER)) }
    }

    /// Every commander the card pages list, likeliest to pass first, each with its prior. The
    /// first [`REFINE`] by the card pages alone are estimated again from their own page, which
    /// `own` loads (`None` when it can't), unless every card's page already lists them.
    pub fn candidates(&self, mut own: impl FnMut(&ListedCommander) -> Option<CommanderPage>) -> Vec<Candidate> {
        let cards = self.cards().len();
        let mut rows: Vec<(f64, &Listed)> = self.listed.iter().map(|l| (self.estimate(l, None), l)).collect();
        let by_estimate = |a: &(f64, &Listed), b: &(f64, &Listed)| {
            b.0.total_cmp(&a.0).then_with(|| a.1.commander.slug.cmp(&b.1.commander.slug))
        };
        rows.sort_by(by_estimate);
        for (est, l) in rows.iter_mut().take(REFINE).filter(|(_, l)| l.inclusion.len() < cards) {
            if let Some(page) = own(&l.commander) {
                *est = self.estimate(l, Some(&page));
            }
        }
        rows.sort_by(by_estimate);
        rows.into_iter()
            .map(|(est, l)| Candidate { commander: l.commander.clone(), prior: Some(est.max(FLOOR).powf(POWER)) })
            .collect()
    }
}

/// The chance of `k` or more successes from independent trials with these chances.
pub fn at_least(ps: &[f64], k: usize) -> f64 {
    let mut dist = vec![1.0];
    for &p in ps {
        let mut next = vec![0.0; dist.len() + 1];
        for (i, x) in dist.iter().enumerate() {
            next[i] += x * (1.0 - p);
            next[i + 1] += x * p;
        }
        dist = next;
    }
    dist.iter().skip(k).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use edh_data::edhrec::CardStat;

    fn listed(slug: &str, num_decks: u64, potential_decks: u64) -> ListedCommander {
        ListedCommander { name: slug.into(), slug: slug.into(), num_decks, potential_decks }
    }

    fn page(cutoff: u64, commanders: &[(&str, u64, u64)]) -> CardPage {
        CardPage { commanders: commanders.iter().map(|&(s, n, p)| listed(s, n, p)).collect(), cutoff }
    }

    fn own(cards: &[(&str, f64)]) -> CommanderPage {
        CommanderPage {
            cards: cards
                .iter()
                .map(|&(c, inclusion)| (c.to_string(), CardStat { inclusion, ..Default::default() }))
                .collect(),
            ..Default::default()
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_chance_of_k_or_more_counts_every_way_to_get_there() {
        assert!(close(at_least(&[0.5, 0.5], 1), 0.75));
        assert!(close(at_least(&[0.5, 0.5], 2), 0.25));
        assert!(close(at_least(&[0.2, 0.5, 1.0], 0), 1.0), "0 or more is certain");
        assert!(close(at_least(&[0.9, 0.9], 3), 0.0), "more than there are cards");
    }

    fn seed() -> PackageSeed {
        let pkg = Package { cards: vec!["A".into(), "B".into(), "C".into()], min: 2 };
        let mut seed = PackageSeed::new(vec![pkg]);
        // `home` plays all three often; `big` has many decks with A only; `small` is on B's page.
        seed.add_page("A", &page(400, &[("big", 5000, 50000), ("home", 800, 1000)]));
        seed.add_page("B", &page(400, &[("home", 700, 1000), ("small", 60, 100)]));
        seed.add_page("C", &page(400, &[("home", 600, 1000)]));
        seed
    }

    fn slugs(c: &[Candidate]) -> Vec<&str> {
        c.iter().map(|c| c.commander.slug.as_str()).collect()
    }

    #[test]
    fn commanders_playing_more_of_the_package_more_often_come_first() {
        let c = seed().candidates(|_| None);
        assert_eq!(slugs(&c), ["home", "small", "big"], "by the chance of 2+ of 3, not by decks with a card");
        let prior = |i: usize| c[i].prior.unwrap();
        assert!(prior(0) > 0.5 && prior(2) < 0.1, "home {:.3}, big {:.3}", prior(0), prior(2));
    }

    #[test]
    fn a_card_off_a_commanders_list_counts_for_at_most_a_quarter_of_its_decks() {
        // `small` (100 decks) isn't on A's or C's list: they're played in fewer than 400 decks, which
        // is every deck it has; capped at a quarter each, and B at 60%.
        let c = seed().candidates(|_| None);
        let small = c.iter().find(|c| c.commander.slug == "small").unwrap().prior.unwrap();
        let want = at_least(&[UNLISTED_CAP, 0.6, UNLISTED_CAP], 2).powf(POWER);
        assert!(close(small, want), "{small} vs {want}");
        // `big` (50,000 decks): fewer than 400 of them play B, so 0.4% at most.
        let big = c.iter().find(|c| c.commander.slug == "big").unwrap().prior.unwrap();
        let want = at_least(&[0.1, 0.5 * 400.0 / 50000.0, 0.5 * 400.0 / 50000.0], 2).max(FLOOR).powf(POWER);
        assert!(close(big, want), "{big} vs {want}");
    }

    #[test]
    fn a_commanders_own_page_settles_its_estimate() {
        let c = seed().candidates(|c| match c.slug.as_str() {
            "small" => Some(own(&[("A", 0.9), ("C", 0.95)])),
            "big" => Some(own(&[])),
            _ => None,
        });
        let prior = |slug: &str| c.iter().find(|c| c.commander.slug == slug).unwrap().prior.unwrap();
        let want = at_least(&[0.9, 0.6, 0.95], 2).powf(POWER);
        assert!(close(prior("small"), want), "its own page, then the card page: {} vs {want}", prior("small"));
        assert_eq!(slugs(&c)[0], "small", "and the order follows");
        // `big`'s own page lists none of them: A goes by A's page, B and C count as rare.
        let want = at_least(&[0.1, ON_NEITHER, ON_NEITHER], 2).max(FLOOR).powf(POWER);
        assert!(close(prior("big"), want), "{} vs {want}", prior("big"));
    }

    #[test]
    fn only_the_first_commanders_by_the_card_pages_have_their_own_page_read() {
        let mut seed = PackageSeed::new(vec![Package { cards: vec!["A".into(), "B".into()], min: 1 }]);
        let many: Vec<(String, u64, u64)> = (0..60).map(|i| (format!("c{i:02}"), 1000 - i, 2000)).collect();
        let many: Vec<(&str, u64, u64)> = many.iter().map(|(s, n, p)| (s.as_str(), *n, *p)).collect();
        seed.add_page("A", &page(940, &many));
        seed.add_page("B", &page(940, &many[..1]));
        let mut read = Vec::new();
        let c = seed.candidates(|c| {
            read.push(c.slug.clone());
            None
        });
        assert_eq!(c.len(), 60);
        assert_eq!(read.len(), REFINE - 1, "one request per commander refined among the first {REFINE}");
        assert_eq!(read[0], "c01", "the likeliest first; c00 is on both cards' pages, which say it all");
    }

    #[test]
    fn every_package_must_pass() {
        let mut seed = PackageSeed::new(vec![
            Package { cards: vec!["A".into()], min: 1 },
            Package { cards: vec!["B".into()], min: 1 },
        ]);
        assert_eq!(seed.cards(), ["A", "B"]);
        seed.add_page("A", &page(10, &[("x", 50, 100)]));
        seed.add_page("B", &page(10, &[("x", 20, 100)]));
        let c = seed.candidates(|_| None);
        assert!(close(c[0].prior.unwrap(), 0.1f64.powf(POWER)), "half its decks play A, a fifth B");
    }
}
