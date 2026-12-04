//! AGN_020: text beside a telephone number.
//!
//! Letters may be part of the number (`1-800-GO-FEDEX`) or text beside it (`503-238-7433 INFO`). They
//! are text when a number of the country is whole without them and dialing them gives no number:
//! the specification permits dialable text, so a value that can be dialed as written is left alone.

use crate::k2::common::{decimal_digit, keypad_digit, without_extension, without_repeated_digits};
use crate::phone_regions::{REGIONS, ZONES};

/// Longer than any number with its prefixes.
const MAX_DIGITS: usize = 20;

/// Whether `value` holds text beside a whole number. `zone` is the agency's timezone: it gives the
/// country of a number without a country code.
pub(crate) fn has_text(value: &str, zone: Option<&str>) -> bool {
    let region = zone.and_then(|zone| {
        let mut zones = ZONES.lines().filter_map(|line| line.split_once(','));
        zones.find(|(z, _)| *z == zone).map(|(_, region)| region)
    });
    has_text_in(value, region)
}

fn has_text_in(value: &str, region: Option<&str>) -> bool {
    let value = without_repeated_digits(without_extension(value.trim()));
    let letter = |c: char| c.is_alphabetic() && decimal_digit(c).is_none();
    if !value.chars().any(letter) {
        return false;
    }
    // The stretches without letters, commas or colons: each may be a whole number.
    let ends = |c: char| letter(c) || matches!(c, ',' | ';' | ':' | '|');
    let mut start = 0;
    while start < value.len() {
        let end = value[start..].find(ends).map_or(value.len(), |i| start + i);
        if is_number(&value[start..end], region)
            && !is_continued(&value[start..end], &value[end..], region)
        {
            return true;
        }
        start = end + value[end..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Whether `rest` can belong to `number`: dialed on, its letters reach another whole number, or it is
/// an extension named in any language (`wew. 12`, `доб. 4`).
fn is_continued(number: &str, rest: &str, region: Option<&str>) -> bool {
    let word_end = rest
        .find(|c: char| !(c.is_alphabetic() && decimal_digit(c).is_none()))
        .unwrap_or(rest.len());
    let after = rest[word_end..].trim_matches(|c: char| !c.is_alphanumeric());
    if word_end > 0
        && (1..=6).contains(&after.chars().count())
        && after.chars().all(|c| decimal_digit(c).is_some())
    {
        return true;
    }
    let mut dialed = number.to_string();
    for c in rest.chars() {
        let Some(digit) = decimal_digit(c).or_else(|| keypad_digit(c)) else {
            continue;
        };
        dialed.push(char::from(digit));
        if is_number(&dialed, region) {
            return true;
        }
        if dialed.len() > number.len() + MAX_DIGITS {
            break;
        }
    }
    false
}

/// Whether `text`, read without its punctuation, is a whole number of the region or, after `+` or `00`,
/// of the country it names.
fn is_number(text: &str, region: Option<&str>) -> bool {
    let digits: Vec<u8> = text.chars().filter_map(decimal_digit).collect();
    if digits.len() < 3 || digits.len() > MAX_DIGITS {
        return false;
    }
    let plus = text
        .chars()
        .find(|&c| matches!(c, '+' | '＋') || decimal_digit(c).is_some())
        .is_some_and(|c| decimal_digit(c).is_none());
    let whole = |national: &[u8], prefix: &str, pattern: &str| {
        matches(pattern, national)
            || (!prefix.is_empty()
                && national
                    .strip_prefix(prefix.as_bytes())
                    .is_some_and(|n| matches(pattern, n)))
    };
    let international = if plus {
        Some(&digits[..])
    } else {
        digits.strip_prefix(b"00")
    };
    if let Some(digits) = international {
        return regions().any(|[_, code, prefix, pattern]| {
            digits
                .strip_prefix(code.as_bytes())
                .is_some_and(|national| whole(national, prefix, pattern))
        });
    }
    region
        .and_then(|region| regions().find(|r| r[0] == region))
        .is_some_and(|[_, _, prefix, pattern]| whole(&digits, prefix, pattern))
}

/// The lines of `REGIONS`: region, country code, trunk prefix, pattern.
fn regions() -> impl Iterator<Item = [&'static str; 4]> {
    REGIONS.lines().filter_map(|line| {
        let mut fields = line.splitn(4, ',');
        Some([
            fields.next()?,
            fields.next()?,
            fields.next()?,
            fields.next()?,
        ])
    })
}

/// Whole match of the patterns in `phone_regions.rs`: digits, `\d`, `[…]`, `(?:…)`, `|`, `?`, `{m,n}`.
fn matches(pattern: &str, digits: &[u8]) -> bool {
    alternatives(pattern.as_bytes(), digits, &mut |rest| rest.is_empty())
}

type Then<'a> = &'a mut dyn FnMut(&[u8]) -> bool;

fn alternatives(pattern: &[u8], digits: &[u8], then: Then) -> bool {
    let (mut depth, mut start) = (0, 0);
    for (i, &c) in pattern.iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'|' if depth == 0 => {
                if sequence(&pattern[start..i], digits, then) {
                    return true;
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    sequence(&pattern[start..], digits, then)
}

fn sequence(pattern: &[u8], digits: &[u8], then: Then) -> bool {
    let Some(&first) = pattern.first() else {
        return then(digits);
    };
    let end = match first {
        b'(' => {
            let mut depth = 0;
            1 + pattern
                .iter()
                .position(|c| {
                    depth += i32::from(*c == b'(') - i32::from(*c == b')');
                    depth == 0
                })
                .unwrap_or(pattern.len() - 1)
        }
        b'[' => {
            1 + pattern
                .iter()
                .position(|&c| c == b']')
                .unwrap_or(pattern.len() - 1)
        }
        b'\\' => 2.min(pattern.len()),
        _ => 1,
    };
    let (atom, rest) = pattern.split_at(end);
    let (min, max, rest) = match rest.first() {
        Some(b'?') => (0, 1, &rest[1..]),
        Some(b'{') => {
            let close = rest
                .iter()
                .position(|&c| c == b'}')
                .unwrap_or(rest.len() - 1);
            let mut bounds = rest[1..close]
                .split(|&c| c == b',')
                .map(|n| n.iter().fold(0, |sum, &c| sum * 10 + usize::from(c - b'0')));
            let min = bounds.next().unwrap_or(1);
            (min, bounds.next().unwrap_or(min), &rest[close + 1..])
        }
        _ => (1, 1, rest),
    };
    repeat(atom, min, max, rest, digits, then)
}

fn repeat(atom: &[u8], min: usize, max: usize, rest: &[u8], digits: &[u8], then: Then) -> bool {
    if max > 0 {
        let mut again =
            |left: &[u8]| repeat(atom, min.saturating_sub(1), max - 1, rest, left, then);
        let found = match atom[0] {
            b'(' => alternatives(&atom[3..atom.len() - 1], digits, &mut again),
            _ => digits
                .split_first()
                .is_some_and(|(&d, left)| one(atom, d) && again(left)),
        };
        if found {
            return true;
        }
    }
    min == 0 && sequence(rest, digits, then)
}

/// One digit against `\d`, `[2-46]` or a digit.
fn one(atom: &[u8], digit: u8) -> bool {
    match atom[0] {
        b'\\' => true,
        b'[' => {
            let set = &atom[1..atom.len() - 1];
            (0..set.len()).any(|i| {
                set[i] == digit
                    || (set[i] == b'-'
                        && i > 0
                        && i + 1 < set.len()
                        && (set[i - 1]..=set[i + 1]).contains(&digit))
            })
        }
        c => c == digit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_whole_numbers() {
        assert!(matches(r"6\d{4}|[2-47]\d{4}", b"61234"));
        assert!(!matches(r"6\d{4}", b"612345"));
        assert!(matches(r"(?:0[1-9]|[1589]\d)\d{4}", b"091234"));
        assert!(matches(r"800\d{2,9}", b"80012") && matches(r"800\d{2,9}", b"800123456789"));
        assert!(!matches(r"800\d{2,9}", b"8001"));
        assert!(matches(r"1(?:2(?:3|4))?5", b"15") && matches(r"1(?:2(?:3|4))?5", b"1245"));
        assert!(!matches(r"[2-46]", b"5"));
        assert!(regions().count() > 240 && ZONES.lines().count() > 400);
    }

    #[test]
    fn text_is_told_from_letters_of_the_number() {
        const NY: &str = "America/New_York";
        for (value, zone) in [
            ("503-238-7433 INFO", NY),
            ("503-238-1234 (customer service)", NY),
            ("Call 503-238-1234", NY),
            (
                "Local: 416-869-3300; 1-844-GET-ON-UP (438-6687)",
                "America/Toronto",
            ),
            ("Tel. +34 971 177 777", "Europe/Madrid"),
            ("Kontori telefon: +372 443 0600", "Europe/Tallinn"),
            ("Allô Aléop 0 969 39 14 14", "Europe/Paris"),
            ("80000078 (Liepājā); 80000079 (Pierīgā)", "Europe/Riga"),
            ("0212 555 12 12 Müşteri Hizmetleri", "Europe/Istanbul"),
            ("+371 80000078 INFO", "UTC"),
        ] {
            assert!(has_text(value, Some(zone)), "{value}");
        }
        for (value, zone) in [
            ("503-238-RIDE", "America/Los_Angeles"),
            ("+1 503-238-RIDE", "UTC"),
            ("1-800-799-SAFE", NY),
            ("1-800-GO-FEDEX", NY),
            ("1-800-MATTRESS", NY),
            ("1-800-PROGRESSIVE", NY),
            ("888-ride-uta", NY),
            ("1-888-MST-BUS1", NY),
            ("1\u{a0}888 VIA-RAIL", "America/Toronto"),
            ("855-POLKBUS (765-5287)", NY),
            ("0800 1234 HELP", "Europe/London"),
            ("(800) 851-4204 ext 555", NY),
            ("410-996-5295, Option #2", NY),
            ("0574-25-2111(内線249)", "Asia/Tokyo"),
            ("22 123 45 67 wew. 12", "Europe/Warsaw"),
            ("+7 495 123-45-67 доб. 4", "Europe/Moscow"),
            ("0212 555 12 12", "Europe/Istanbul"),
            ("503-238-7433 INFO", "UTC"), // no country, no claim
            ("", NY),
        ] {
            assert!(!has_text(value, Some(zone)), "{value}");
        }
    }
}
