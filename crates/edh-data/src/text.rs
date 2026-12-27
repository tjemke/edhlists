//! Name handling: slugs, folding, and display helpers.

use unicode_normalization::UnicodeNormalization;

/// Fold to lowercase ASCII-ish for matching: "Juzám Djinn" -> "juzam djinn".
pub fn fold(name: &str) -> String {
    name.nfkd().filter(|c| c.is_ascii()).collect::<String>().to_lowercase().trim().to_string()
}

/// EDHREC's URL slug for a card name: front face only, ASCII, hyphenated.
pub fn slugify(name: &str) -> String {
    let front = name.split(" // ").next().unwrap_or(name);
    let s = fold(front).replace('\'', "").replace('+', "plus-");
    let mut out = String::with_capacity(s.len());
    let mut dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// EDHREC orders partner pairs alphabetically by slug.
pub fn commander_slug(commanders: &[String]) -> String {
    let mut slugs: Vec<String> = commanders.iter().map(|c| slugify(c)).collect();
    slugs.sort();
    slugs.join("-")
}

/// The front face of a possibly double-faced name.
pub fn front_face(name: &str) -> &str {
    name.split(" // ").next().unwrap_or(name)
}

/// Civil date (UTC) `days` days before today, as YYYY-MM-DD.
pub fn date_days_ago(days: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    civil_date((now / 86_400).saturating_sub(days) as i64)
}

/// A `--since` value as a date: YYYY-MM-DD as given, or a number of days back from today. `None`
/// for anything else.
pub fn since_date(s: &str) -> Option<String> {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse().ok().map(date_days_ago);
    }
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    (b.len() == 10 && b[4] == b'-' && b[7] == b'-' && digits(0..4) && digits(5..7) && digits(8..10))
        .then(|| s.to_string())
}

pub fn today() -> String {
    date_days_ago(0)
}

/// Days since 1970-01-01 -> YYYY-MM-DD (Howard Hinnant's algorithm).
pub fn civil_date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Remove reminder text: everything in parentheses.
pub fn strip_reminder(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0u32;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The path of a link to `host` (`https://`, `http://` or none; `www.` or not; any case), without
/// its query or fragment: `link_path("https://www.edhrec.com/precons/x?a=1", "edhrec.com")` is
/// `Some("precons/x")`.
pub fn link_path<'a>(link: &'a str, host: &str) -> Option<&'a str> {
    let link = link.trim();
    let rest = ["https://", "http://"].iter().find_map(|s| strip_prefix_ignore_case(link, s)).unwrap_or(link);
    let rest = strip_prefix_ignore_case(rest, "www.").unwrap_or(rest);
    let path = strip_prefix_ignore_case(rest, host)?.strip_prefix('/')?;
    Some(path.split(['?', '#']).next().unwrap_or_default())
}

pub fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_takes_a_date_or_a_number_of_days() {
        assert_eq!(since_date("2025-03-01").as_deref(), Some("2025-03-01"));
        assert_eq!(since_date("0"), Some(today()), "0 days back is today");
        assert_eq!(since_date("30"), Some(date_days_ago(30)));
        for bad in ["", "last year", "2025-3-01", "2025/03/01", "-30"] {
            assert_eq!(since_date(bad), None, "'{bad}' is neither a date nor a number of days");
        }
    }

    #[test]
    fn slugs() {
        for (name, want) in [
            ("Atraxa, Praetors' Voice", "atraxa-praetors-voice"),
            ("Krenko, Mob Boss", "krenko-mob-boss"),
            ("Jodah, the Unifier", "jodah-the-unifier"),
            ("Tergrid, God of Fright // Tergrid's Lantern", "tergrid-god-of-fright"),
            ("Juzám Djinn", "juzam-djinn"),
            ("Rick, Steadfast Leader", "rick-steadfast-leader"),
            ("Éomer, Marshal of Rohan", "eomer-marshal-of-rohan"),
        ] {
            assert_eq!(slugify(name), want, "{name}");
        }
    }

    #[test]
    fn partner_slug_is_alphabetical() {
        let pair = vec!["Tymna the Weaver".to_string(), "Kraum, Ludevic's Opus".to_string()];
        assert_eq!(commander_slug(&pair), "kraum-ludevics-opus-tymna-the-weaver");
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(20_454), "2026-01-01");
        assert_eq!(civil_date(11_016), "2000-02-29");
    }

    #[test]
    fn a_links_path_is_read_whatever_its_scheme_and_case() {
        for link in ["https://edhrec.com/precons/x", "http://WWW.EDHREC.com/precons/x?a=1#b", " edhrec.com/precons/x\n"]
        {
            assert_eq!(link_path(link, "edhrec.com"), Some("precons/x"), "{link:?}");
        }
        for not in ["https://json.edhrec.com/precons/x", "https://edhrec.community/x", "edhrec.com", "precons/x"] {
            assert_eq!(link_path(not, "edhrec.com"), None, "{not:?} isn't a link to edhrec.com");
        }
    }

    #[test]
    fn reminder_text_is_dropped() {
        assert_eq!(strip_reminder("Cycling {2} ({2}, Discard this card: Draw a card.)"), "Cycling {2} ");
    }
}
