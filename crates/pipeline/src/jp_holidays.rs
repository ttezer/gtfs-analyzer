//! Japanese national holidays (国民の祝日に関する法律) for JPN_034.
//!
//! Covered: 2000–2099 under the law as amended up to 2018, including ハッピーマンデー
//! (2000/2003), 昭和の日 and the 2007 振替休日 rule, 山の日 (2016), 天皇誕生日 moving
//! to 23 February (2020), the 2019 accession days and the 2020/2021 Olympic moves.
//!
//! 春分の日 / 秋分の日 are fixed each February by the Cabinet for the next year only.
//! They are returned only up to `LAST_ANNOUNCED_EQUINOX_YEAR`; later years leave them
//! (and any 国民の休日 that depends on them) out, so an unknown day is never reported.
//! Missing a holiday only makes JPN_034 quieter; it can never cause a false finding.

use chrono::{Datelike, NaiveDate, Weekday};

/// Last year whose equinox days the Cabinet Office has published (官報, February 2026).
const LAST_ANNOUNCED_EQUINOX_YEAR: i32 = 2027;
const FIRST_YEAR: i32 = 2000;
const LAST_YEAR: i32 = 2099;

fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid holiday date")
}

/// n-th Monday (1-based) of a month.
fn nth_monday(y: i32, m: u32, n: u32) -> NaiveDate {
    let first = ymd(y, m, 1);
    let offset = (7 + 0 - first.weekday().num_days_from_monday()) % 7;
    ymd(y, m, 1 + offset + 7 * (n - 1))
}

/// Equinox day by the standard approximation, which matches every announced day
/// from 1980 to the last announced year.
fn equinox(y: i32, base: f64) -> u32 {
    let d = y - 1980;
    (base + 0.242194 * f64::from(d) - f64::from(d / 4)).floor() as u32
}

/// Holidays named by the law (before 振替休日 / 国民の休日).
fn named_holidays(y: i32) -> Vec<NaiveDate> {
    let mut v = vec![
        ymd(y, 1, 1),
        nth_monday(y, 1, 2), // 成人の日
        ymd(y, 2, 11),
        ymd(y, 4, 29), // みどりの日 until 2006, 昭和の日 since 2007
        ymd(y, 5, 3),
        ymd(y, 5, 5),
        ymd(y, 11, 3),
        ymd(y, 11, 23),
    ];
    if y >= 2007 {
        v.push(ymd(y, 5, 4)); // みどりの日
    }
    if (1989..=2018).contains(&y) {
        v.push(ymd(y, 12, 23));
    }
    if y >= 2020 {
        v.push(ymd(y, 2, 23));
    }
    // 海の日
    v.push(match y {
        2000..=2002 => ymd(y, 7, 20),
        2020 => ymd(y, 7, 23),
        2021 => ymd(y, 7, 22),
        _ => nth_monday(y, 7, 3),
    });
    // 山の日
    match y {
        2020 => v.push(ymd(y, 8, 10)),
        2021 => v.push(ymd(y, 8, 8)),
        y if y >= 2016 => v.push(ymd(y, 8, 11)),
        _ => {}
    }
    // 敬老の日
    v.push(if y <= 2002 {
        ymd(y, 9, 15)
    } else {
        nth_monday(y, 9, 3)
    });
    // 体育の日 / スポーツの日
    v.push(match y {
        2020 => ymd(y, 7, 24),
        2021 => ymd(y, 7, 23),
        _ => nth_monday(y, 10, 2),
    });
    if y <= LAST_ANNOUNCED_EQUINOX_YEAR {
        v.push(ymd(y, 3, equinox(y, 20.8431)));
        v.push(ymd(y, 9, equinox(y, 23.2488)));
    }
    if y == 2019 {
        v.push(ymd(y, 5, 1)); // 即位の日
        v.push(ymd(y, 10, 22)); // 即位礼正殿の儀
    }
    v.sort();
    v.dedup();
    v
}

/// All national holidays of one year, including 振替休日 and 国民の休日.
/// Empty outside 2000–2099.
pub fn holidays_of_year(y: i32) -> Vec<NaiveDate> {
    if !(FIRST_YEAR..=LAST_YEAR).contains(&y) {
        return Vec::new();
    }
    let named = named_holidays(y);
    let mut all = named.clone();
    // 振替休日: a holiday on Sunday moves to the next day that is not a holiday
    // (since 2007; before, the next day, which was then never a holiday).
    for d in &named {
        if d.weekday() == Weekday::Sun {
            let mut next = d.succ_opt().expect("in range");
            while named.contains(&next) {
                next = next.succ_opt().expect("in range");
            }
            all.push(next);
        }
    }
    // 国民の休日: a day that is not a Sunday or holiday, between two named holidays.
    for pair in named.windows(2) {
        if (pair[1] - pair[0]).num_days() == 2 {
            let mid = pair[0].succ_opt().expect("in range");
            if mid.weekday() != Weekday::Sun && !all.contains(&mid) {
                all.push(mid);
            }
        }
    }
    all.sort();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(y: i32) -> Vec<String> {
        holidays_of_year(y)
            .iter()
            .map(|d| format!("{:02}-{:02}", d.month(), d.day()))
            .collect()
    }

    /// Cabinet Office list (内閣府「国民の祝日について」), checked by hand.
    #[test]
    fn matches_cabinet_office_lists() {
        assert_eq!(
            days(2019),
            [
                "01-01", "01-14", "02-11", "03-21", "04-29", "04-30", "05-01", "05-02", "05-03",
                "05-04", "05-05", "05-06", "07-15", "08-11", "08-12", "09-16", "09-23", "10-14",
                "10-22", "11-03", "11-04", "11-23"
            ]
        );
        assert_eq!(
            days(2020),
            [
                "01-01", "01-13", "02-11", "02-23", "02-24", "03-20", "04-29", "05-03", "05-04",
                "05-05", "05-06", "07-23", "07-24", "08-10", "09-21", "09-22", "11-03", "11-23"
            ]
        );
        assert_eq!(
            days(2026),
            [
                "01-01", "01-12", "02-11", "02-23", "03-20", "04-29", "05-03", "05-04", "05-05",
                "05-06", "07-20", "08-11", "09-21", "09-22", "09-23", "10-12", "11-03", "11-23"
            ]
        );
        assert_eq!(
            days(2027),
            [
                "01-01", "01-11", "02-11", "02-23", "03-21", "03-22", "04-29", "05-03", "05-04",
                "05-05", "07-19", "08-11", "09-20", "09-23", "10-11", "11-03", "11-23"
            ]
        );
    }

    #[test]
    fn equinoxes_after_the_announced_year_are_left_out() {
        let d2028 = days(2028);
        assert!(!d2028.iter().any(|d| d.starts_with("03-2")), "{d2028:?}");
        assert!(d2028.contains(&"01-01".to_string()));
        assert!(holidays_of_year(1999).is_empty());
    }
}
