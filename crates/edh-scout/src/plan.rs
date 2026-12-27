//! Searching across commanders: whose deck to fetch next, and when to scan more commanders' deck
//! tables, from how their decks have done against the `-T` card filters so far.
//!
//! The fetch budget goes out in proportion to √(eligible decks) × (how likely a deck passes),
//! interleaved as [`weighted_order_from`](crate::select::weighted_order_from) does. The pass rate
//! starts at the rate across every commander so far, worth [`PRIOR_DECKS`] decks, and moves to the
//! commander's own as its decks are judged; without card filters every deck passes and the order
//! is the table's alone. A commander is a miss once its table has no eligible decks or
//! `miss_after` of its decks (all of them, if it has fewer; [`MISS_AFTER`] unless set with
//! `--miss-after` or the config file) failed without one passing. While fewer than a third of the
//! commanders scanned (at least [`MIN_LIVE`]) are live, the search scans [`EXPAND_BY`] more from
//! its reserve, then fetches `widen_every` decks ([`WIDEN_EVERY`] unless set with `--widen-every`
//! or the config file; 0 never widens) before it looks again, unless nothing is left to fetch.
//!
//! A search for a package of cards ([`crate::package`]) knows more: each commander comes with its
//! own chance of a passing deck, which stands in for the overall rate as its prior, and the budget
//! goes to the likeliest next match, less for each match a commander already has
//! ([`FetchRule::PerMatch`]), so that it spreads to other commanders that build that way instead
//! of filling up on the biggest. Against stored decks and live, that found ~4× the matching decks
//! and twice the commanders (`notes/package-search/README.md`); for other searches it's unmeasured.

/// How many decks the overall pass rate counts for in a commander's estimate.
pub const PRIOR_DECKS: f64 = 6.0;
/// Decks judged without one passing before a commander counts as a miss, unless set otherwise.
pub const MISS_AFTER: usize = 3;
/// Commanders scanned at a time when the search widens.
pub const EXPAND_BY: usize = 5;
/// Decks fetched between one widening and the next, unless set otherwise.
pub const WIDEN_EVERY: usize = 5;
/// The fewest live commanders a search settles for while it has more in reserve.
pub const MIN_LIVE: usize = 3;

/// How the search picks the commander to fetch from next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FetchRule {
    /// √(eligible decks) × pass rate ÷ decks already taken: shares by table size, pass rate aside.
    #[default]
    Spread,
    /// Pass rate ÷ (matches so far + 1): the likeliest new match, spread across commanders.
    PerMatch,
}

/// A commander's deck table, as the search scanned it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scanned {
    /// Decks that pass the deck table's filters.
    pub eligible: usize,
    /// Of those, the ones already in the deck database.
    pub stored: usize,
    /// Of those, the ones queued to fetch.
    pub queued: usize,
    /// How likely one of its decks is to pass, if that's known before any is judged (see
    /// [`crate::package`]).
    pub prior: Option<f64>,
}

#[derive(Debug, Default)]
struct Planned {
    eligible: usize,
    /// The chance one of its decks passes, known before any is judged; `None` goes by the rate
    /// across every commander.
    prior: Option<f64>,
    /// Decks it already has a share of: stored ones, and those fetched this run.
    taken: usize,
    /// Decks still queued to fetch.
    queued: usize,
    /// Decks scored against the card filters so far, and those that passed.
    judged: usize,
    passed: usize,
}

#[derive(Debug, Default)]
pub struct SearchPlan {
    commanders: Vec<Planned>,
    /// Decks fetched since the search last widened.
    since_expansion: usize,
    /// Decks judged without one passing before a commander counts as a miss.
    miss_after: usize,
    /// Decks fetched between one widening and the next; 0 never widens.
    widen_every: usize,
    rule: FetchRule,
}

impl SearchPlan {
    /// A plan that counts a commander as a miss after `miss_after` failed decks, none passing, and
    /// widens the search at most every `widen_every` fetched decks (0: never).
    pub fn new(miss_after: usize, widen_every: usize) -> Self {
        Self {
            commanders: Vec::new(),
            since_expansion: widen_every,
            miss_after: miss_after.max(1),
            widen_every,
            rule: FetchRule::default(),
        }
    }

    /// The same plan, picking the next commander by `rule`.
    pub fn with_rule(self, rule: FetchRule) -> Self {
        Self { rule, ..self }
    }

    /// A commander whose table was scanned. Returns its index.
    pub fn add(&mut self, table: Scanned) -> usize {
        let Scanned { eligible, stored, queued, prior } = table;
        self.commanders.push(Planned { eligible, prior, taken: stored, queued, ..Default::default() });
        self.commanders.len() - 1
    }

    /// One of commander `i`'s decks was scored: did it pass the card filters?
    pub fn judge(&mut self, i: usize, passed: bool) {
        let c = &mut self.commanders[i];
        c.judged += 1;
        c.passed += usize::from(passed);
    }

    /// A deck of commander `i` was taken from its queue to fetch.
    pub fn took(&mut self, i: usize) {
        let c = &mut self.commanders[i];
        c.queued -= 1;
        c.taken += 1;
        self.since_expansion += 1;
    }

    /// The search scanned more commanders.
    pub fn expanded(&mut self) {
        self.since_expansion = 0;
    }

    pub fn queued(&self) -> usize {
        self.commanders.iter().map(|c| c.queued).sum()
    }

    /// No eligible decks, or `miss_after` judged without one passing (all of them, for a
    /// commander with fewer eligible decks than that).
    fn missed(&self, c: &Planned) -> bool {
        c.eligible == 0 || (c.passed == 0 && c.judged >= self.miss_after.min(c.eligible))
    }

    /// Commanders still worth fetching from: eligible decks, and not only failures so far.
    pub fn live(&self) -> usize {
        self.commanders.iter().filter(|c| !self.missed(c)).count()
    }

    /// Should the search scan more commanders, with `reserve` left to scan? When nothing is left
    /// to fetch, or when too few commanders are live and enough decks were fetched since it last
    /// widened; never with `widen_every` 0.
    pub fn should_expand(&self, reserve: usize) -> bool {
        let want = (self.commanders.len() / 3).max(MIN_LIVE);
        self.widen_every > 0
            && reserve > 0
            && (self.queued() == 0 || (self.live() < want && self.since_expansion >= self.widen_every))
    }

    /// How likely commander `i`'s next deck is to pass, from its own decks and its prior (or,
    /// without one, everyone's decks).
    pub fn pass_rate(&self, i: usize) -> f64 {
        let c = &self.commanders[i];
        let prior = c.prior.unwrap_or_else(|| self.overall_rate());
        (c.passed as f64 + PRIOR_DECKS * prior) / (c.judged as f64 + PRIOR_DECKS)
    }

    /// The pass rate across every commander so far.
    fn overall_rate(&self) -> f64 {
        let (judged, passed) = self.commanders.iter().fold((0, 0), |(j, p), c| (j + c.judged, p + c.passed));
        // Exactly the rate seen, so that every deck passing leaves the table's order alone; while
        // none has passed, a small rate that shrinks as decks fail, so untried commanders go first.
        if passed > 0 { passed as f64 / judged as f64 } else { 0.5 / (judged as f64 + 1.0) }
    }

    /// The commander to fetch from next, if any has decks queued.
    pub fn next(&self) -> Option<usize> {
        let priority = |i: usize| {
            let c = &self.commanders[i];
            match self.rule {
                FetchRule::Spread => (c.eligible as f64).sqrt() * self.pass_rate(i) / (c.taken as f64 + 0.5),
                FetchRule::PerMatch => self.pass_rate(i) / (c.passed as f64 + 1.0),
            }
        };
        (0..self.commanders.len())
            .filter(|&i| self.commanders[i].queued > 0)
            .max_by(|&a, &b| priority(a).total_cmp(&priority(b)).then(b.cmp(&a)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table with no prior.
    fn scanned(eligible: usize, stored: usize, queued: usize) -> Scanned {
        Scanned { eligible, stored, queued, prior: None }
    }
    use crate::select::weighted_order_from;

    /// Take `n` picks, judging each picked deck with `passes(commander)`.
    fn run(plan: &mut SearchPlan, n: usize, passes: impl Fn(usize) -> bool) -> Vec<usize> {
        let mut picks = Vec::new();
        for _ in 0..n {
            let Some(i) = plan.next() else { break };
            plan.took(i);
            plan.judge(i, passes(i));
            picks.push(i);
        }
        picks
    }

    #[test]
    fn without_card_filters_the_order_is_the_tables() {
        let tables = [(100, 3, 50), (25, 0, 50), (9, 1, 50)];
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY);
        for (eligible, stored, queued) in tables {
            plan.add(scanned(eligible, stored, queued));
        }
        let picks = run(&mut plan, 30, |_| true);
        let weights: Vec<f64> = tables.iter().map(|t| (t.0 as f64).sqrt()).collect();
        let order = weighted_order_from(&weights, &[50, 50, 50], &[3, 0, 1]);
        assert_eq!(picks, order[..30], "every deck passing, the shares should be √eligible's");
    }

    #[test]
    fn a_commander_whose_decks_fail_gets_fewer_fetches() {
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY);
        let (failing, passing) = (plan.add(scanned(100, 0, 100)), plan.add(scanned(100, 0, 100)));
        let picks = run(&mut plan, 40, |i| i == passing);
        let share = |c| picks.iter().filter(|&&i| i == c).count();
        assert!(
            share(passing) >= 3 * share(failing),
            "the same table share, but only one commander's decks pass: {} vs {} fetches",
            share(passing),
            share(failing)
        );
        assert_eq!(plan.live(), 1, "the failing one is a miss after {MISS_AFTER} failures");
    }

    #[test]
    fn the_search_widens_slowly_while_few_commanders_are_live() {
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY);
        for _ in 0..7 {
            plan.add(scanned(0, 0, 0)); // no eligible decks
        }
        plan.add(scanned(50, 0, 50));
        plan.add(scanned(50, 0, 50));
        assert!(plan.should_expand(10), "2 of 9 live, fewer than {MIN_LIVE}: scan more");
        assert!(!plan.should_expand(0), "nothing left in reserve");
        plan.expanded();
        assert!(!plan.should_expand(10), "just widened: fetch {WIDEN_EVERY} decks first");
        run(&mut plan, WIDEN_EVERY - 1, |_| true);
        assert!(!plan.should_expand(10));
        run(&mut plan, 1, |_| true);
        assert!(plan.should_expand(10), "{WIDEN_EVERY} decks later, still only 2 live");
        plan.add(scanned(50, 0, 50));
        plan.add(scanned(50, 0, 50));
        plan.expanded();
        run(&mut plan, WIDEN_EVERY, |_| true);
        assert!(!plan.should_expand(10), "4 of 11 live is a third: enough");
    }

    #[test]
    fn a_commander_with_few_eligible_decks_is_a_miss_once_they_all_fail() {
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY);
        plan.add(scanned(2, 0, 2));
        run(&mut plan, 2, |_| false);
        assert_eq!(plan.live(), 0, "both its decks failed; waiting for a third would keep it live forever");
        let one = plan.add(scanned(1, 1, 0));
        plan.judge(one, true);
        assert_eq!(plan.live(), 1, "its one deck passed");
    }

    #[test]
    fn a_higher_miss_after_gives_commanders_longer_and_widens_later() {
        let fails = |miss_after: usize| {
            let mut plan = SearchPlan::new(miss_after, WIDEN_EVERY);
            for _ in 0..3 {
                plan.add(scanned(50, 0, 50));
            }
            plan.expanded();
            // Fetch until the search wants to widen; nothing passes.
            let mut fetched = 0;
            while !plan.should_expand(10) && fetched < 100 {
                run(&mut plan, 1, |_| false);
                fetched += 1;
            }
            fetched
        };
        assert_eq!(fails(3), 7, "3 commanders × 3 failures, the first miss judged on the 7th fetch");
        assert!(fails(8) > 2 * fails(3), "8 failures each before a miss: {} fetches", fails(8));
        assert_eq!(SearchPlan::new(0, WIDEN_EVERY).miss_after, 1, "0 would make every commander a miss at once");
    }

    #[test]
    fn widen_every_sets_the_pace_and_0_never_widens() {
        let plan = |widen_every: usize| {
            let mut plan = SearchPlan::new(MISS_AFTER, widen_every);
            for _ in 0..9 {
                plan.add(scanned(0, 0, 0)); // no eligible decks: every one a miss
            }
            plan.add(scanned(50, 0, 50));
            plan
        };
        let mut slow = plan(20);
        assert!(slow.should_expand(10), "right after the first scan it may widen at once");
        slow.expanded();
        run(&mut slow, 19, |_| true);
        assert!(!slow.should_expand(10), "19 of 20 decks fetched since it widened");
        run(&mut slow, 1, |_| true);
        assert!(slow.should_expand(10));
        let mut never = plan(0);
        assert!(!never.should_expand(10), "1 of 10 live, but widening is off");
        run(&mut never, 50, |_| true);
        assert!(!never.should_expand(10), "not even with nothing left to fetch");
    }

    #[test]
    fn a_commanders_prior_stands_in_for_the_overall_rate() {
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY);
        let (unlikely, likely, unknown) = (
            plan.add(Scanned { prior: Some(0.02), ..scanned(100, 0, 100) }),
            plan.add(Scanned { prior: Some(0.6), ..scanned(100, 0, 100) }),
            plan.add(scanned(100, 0, 100)),
        );
        assert!((plan.pass_rate(likely) - 0.6).abs() < 1e-9, "nothing judged yet: the prior alone");
        assert_eq!(plan.next(), Some(likely));
        for _ in 0..10 {
            plan.judge(unknown, true);
        }
        assert!(plan.pass_rate(unlikely) < 0.05, "everyone else's decks passing says nothing about this one");
        let picks = run(&mut plan, 30, |i| i != unlikely);
        assert!(!picks.contains(&unlikely), "a 2% prior shouldn't get a fetch while others pass: {picks:?}");
    }

    #[test]
    fn fetching_per_match_spreads_across_commanders_whatever_their_size() {
        let shares = |rule: FetchRule| {
            let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY).with_rule(rule);
            let (big, small) = (
                plan.add(Scanned { prior: Some(0.5), ..scanned(400, 0, 400) }),
                plan.add(Scanned { prior: Some(0.5), ..scanned(25, 0, 25) }),
            );
            let picks = run(&mut plan, 20, |_| true);
            let share = |c| picks.iter().filter(|&&i| i == c).count();
            (share(big), share(small))
        };
        let (big, small) = shares(FetchRule::Spread);
        assert!(big >= 3 * small, "by √eligible, 20 to 5: {big} vs {small}");
        let (big, small) = shares(FetchRule::PerMatch);
        assert!(big.abs_diff(small) <= 1, "every deck passing, matches should spread evenly: {big} vs {small}");
    }

    #[test]
    fn fetching_per_match_digs_into_the_commander_whose_decks_pass() {
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY).with_rule(FetchRule::PerMatch);
        let (home, other) = (
            plan.add(Scanned { prior: Some(0.3), ..scanned(100, 0, 100) }),
            plan.add(Scanned { prior: Some(0.05), ..scanned(100, 0, 100) }),
        );
        let picks = run(&mut plan, 30, |i| i == home);
        let share = |c| picks.iter().filter(|&&i| i == c).count();
        assert!(share(home) >= 23, "only one has matching decks: {} vs {}", share(home), share(other));
        assert!(share(other) > 0, "but the other is still tried once the home has a few matches");
    }

    #[test]
    fn a_search_with_nothing_left_to_fetch_widens_at_once() {
        let mut plan = SearchPlan::new(MISS_AFTER, WIDEN_EVERY);
        for _ in 0..5 {
            plan.add(scanned(20, 20, 0)); // all stored already, and passing
        }
        for i in 0..5 {
            plan.judge(i, true);
        }
        plan.expanded();
        assert_eq!(plan.live(), 5);
        assert!(plan.should_expand(3), "enough live commanders, but nothing to fetch from them");
    }
}
