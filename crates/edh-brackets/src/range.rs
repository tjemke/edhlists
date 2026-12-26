//! Bracket numbers, and ranges of them, the same in every [`crate::System`].

use std::fmt;

use serde::{Deserialize, Serialize};

/// A Commander bracket, 1 to 5. Shown as "B3"; stored as the number. Every [`crate::System`] has
/// five, so the number alone doesn't say what the bracket means: [`crate::System::label`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bracket(pub u8);

impl Bracket {
    pub const ALL: [Bracket; 5] = [Bracket(1), Bracket(2), Bracket(3), Bracket(4), Bracket(5)];

    /// 0 for bracket 1; `None` outside 1 to 5.
    pub(crate) fn index(self) -> Option<usize> {
        (1..=5).contains(&self.0).then(|| usize::from(self.0) - 1)
    }
}

/// The lowest bracket.
impl Default for Bracket {
    fn default() -> Self {
        Bracket(1)
    }
}

impl fmt::Display for Bracket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "B{}", self.0)
    }
}

/// Something typed that doesn't name a bracket, range or system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

/// Brackets `lo` to `hi`, both included. Shown as "B3" or "B2–3".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BracketRange {
    pub lo: Bracket,
    pub hi: Bracket,
}

impl BracketRange {
    /// The brackets between `a` and `b`, in either order.
    pub fn new(a: u8, b: u8) -> Self {
        Self { lo: Bracket(a.min(b)), hi: Bracket(a.max(b)) }
    }

    /// "3" or "2-3" (either order), within 1 to 5.
    pub fn parse(s: &str) -> Result<Self, ParseError> {
        let num =
            |x: &str| x.trim().parse::<u8>().map_err(|_| ParseError(format!("'{}' is not a bracket number", x.trim())));
        let r = match s.split_once('-') {
            Some((a, b)) => Self::new(num(a)?, num(b)?),
            None => Self::new(num(s)?, num(s)?),
        };
        if r.lo.0 < 1 || r.hi.0 > 5 {
            return Err(ParseError("brackets run from 1 to 5".into()));
        }
        Ok(r)
    }

    pub fn contains(self, b: Bracket) -> bool {
        (self.lo..=self.hi).contains(&b)
    }
}

impl fmt::Display for BracketRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lo == self.hi { write!(f, "{}", self.lo) } else { write!(f, "{}–{}", self.lo, self.hi.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brackets_read_from_one_number_or_a_range_and_show_as_b() {
        assert_eq!(BracketRange::parse("3").unwrap().to_string(), "B3");
        assert_eq!(BracketRange::parse("3-2").unwrap(), BracketRange::new(2, 3), "either order");
        assert_eq!(BracketRange::parse(" 2 - 3 ").unwrap().to_string(), "B2–3");
        assert!(BracketRange::parse("0-3").is_err() && BracketRange::parse("6").is_err(), "brackets run from 1 to 5");
        assert!(BracketRange::parse("three").unwrap_err().to_string().contains("not a bracket number"));
        let r = BracketRange::new(2, 3);
        assert!(r.contains(Bracket(2)) && r.contains(Bracket(3)) && !r.contains(Bracket(4)));
    }

    #[test]
    fn a_bracket_is_stored_as_its_number() {
        assert_eq!(serde_json::to_string(&Bracket(4)).unwrap(), "4");
        assert_eq!(Bracket(4).to_string(), "B4");
    }
}
