//! The two date forms Claude's files hold, read into Unix milliseconds. There is no date crate.
//!
//! The text is data an agent can write, so it is read byte by byte and never sliced as text.

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// `YYYY-MM-DDThh:mm:ss[.fraction](Z|±hh:mm)` as Unix milliseconds. `None` without a time or a
/// zone, for a day outside its month and for a moment before 1970.
#[must_use]
pub fn iso_ms(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let (head, rest) = (bytes.get(..19)?, bytes.get(19..)?);
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if separators
        .iter()
        .any(|&(at, mark)| head.get(at) != Some(&mark))
    {
        return None;
    }
    let part = |from, to| number(head.get(from..to)?);
    let seconds = seconds_of(
        part(0, 4)?,
        part(5, 7)?,
        part(8, 10)?,
        [part(11, 13)?, part(14, 16)?, part(17, 19)?],
    )?;
    let (millis, zone) = fraction(rest)?;
    let utc = u64::try_from(seconds.checked_sub(zone_seconds(zone)?)?).ok()?;
    utc.checked_mul(1000)?.checked_add(millis)
}

/// `Www Mmm d hh:mm:ss yyyy`, read as UTC, as Unix milliseconds. Runs of blanks count as one, and
/// the weekday must be one of the seven words but is not compared with the date.
#[must_use]
pub fn ctime_ms(text: &str) -> Option<u64> {
    let mut words = text.split_ascii_whitespace();
    let [weekday, month, day, time, year] = [(); 5].map(|()| words.next());
    if words.next().is_some() || !WEEKDAYS.contains(&weekday?) {
        return None;
    }
    let month = (1..).zip(MONTHS).find(|(_, name)| Some(*name) == month)?.0;
    let day = day?.as_bytes();
    let time = time?.as_bytes();
    let year = year?.as_bytes();
    if day.len() > 2 || time.len() != 8 || year.len() != 4 {
        return None;
    }
    if time.get(2) != Some(&b':') || time.get(5) != Some(&b':') {
        return None;
    }
    let part = |from, to| number(time.get(from..to)?);
    let seconds = seconds_of(
        number(year)?,
        month,
        number(day)?,
        [part(0, 2)?, part(3, 5)?, part(6, 8)?],
    )?;
    u64::try_from(seconds).ok()?.checked_mul(1000)
}

/// The value of at most 9 digits; `None` for anything else.
fn number(digits: &[u8]) -> Option<u32> {
    if digits.is_empty() || digits.len() > 9 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(
        digits
            .iter()
            .fold(0, |value, digit| value * 10 + u32::from(digit - b'0')),
    )
}

/// The milliseconds of a `.fraction` at the start of `rest`, and what follows it.
fn fraction(rest: &[u8]) -> Option<(u64, &[u8])> {
    let Some(tail) = rest.strip_prefix(b".") else {
        return Some((0, rest));
    };
    let length = tail.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let (digits, zone) = tail.split_at(length);
    let millis = (0..3).fold(0, |value, at| {
        let digit = digits.get(at).map_or(0, |byte| u64::from(byte - b'0'));
        value * 10 + digit
    });
    (length > 0).then_some((millis, zone))
}

/// How far east of UTC the zone `Z` or `±hh:mm` is, in seconds.
fn zone_seconds(zone: &[u8]) -> Option<i64> {
    match zone {
        b"Z" => Some(0),
        &[sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let (hours, minutes) = (number(&[h1, h2])?, number(&[m1, m2])?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let seconds = i64::from(hours * 3600 + minutes * 60);
            Some(if sign == b'-' { -seconds } else { seconds })
        }
        _ => None,
    }
}

/// The seconds since 1970 of a date and a time of day, from 1970 on; `None` for a date or a time
/// that does not exist.
fn seconds_of(year: u32, month: u32, day: u32, [hour, minute, second]: [u32; 3]) -> Option<i64> {
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let length = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => return None,
    };
    if year < 1970 || !(1..=length).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let days = days_from_civil(i64::from(year), i64::from(month), i64::from(day));
    Some(days * 86_400 + i64::from(hour * 3600 + minute * 60 + second))
}

/// The days from 1970-01-01 to a date of year 1 or later. Years are counted from March, so that the
/// leap day is the last day of one, in spans of 400 years (146097 days).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year / 400;
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let leap_days = year_of_era / 4 - year_of_era / 100;
    era * 146_097 + year_of_era * 365 + leap_days + day_of_year - 719_468
}

#[cfg(test)]
mod tests {
    use super::{ctime_ms, iso_ms};

    /// `Mon Dec 15 12:00:00 2025` UTC.
    const T: u64 = 1_765_800_000_000;

    #[test]
    fn pos_iso_ms() {
        for (text, ms) in [
            ("2025-12-15T12:00:00Z", T),
            ("2025-12-15T12:00:00.250Z", T + 250),
            ("2025-12-15T12:00:00.2Z", T + 200),
            ("2025-12-15T12:00:00.250999Z", T + 250),
            ("2025-12-15T13:30:00+01:30", T),
            ("2025-12-15T10:30:00-01:30", T),
            ("2024-02-29T00:00:00Z", 1_709_164_800_000),
            ("1970-01-01T00:00:00Z", 0),
        ] {
            assert_eq!(iso_ms(text), Some(ms), "{text}");
        }
    }

    #[test]
    fn neg_iso_ms() {
        for text in [
            "",
            "2025-12-15",
            "2025-12-15T12:00:00",
            "2025-02-29T00:00:00Z",
            "2100-02-29T00:00:00Z",
            "2025-13-01T00:00:00Z",
            "2025-00-01T00:00:00Z",
            "2025-12-00T00:00:00Z",
            "2025-12-15T24:00:00Z",
            "2025-12-15T12:60:00Z",
            "2025-12-15T12:00:60Z",
            "2025-12-15T12:00:00.Z",
            "2025-12-15T12:00:00Zx",
            "2025-12-15T12:00:00+0100",
            "2025-12-15T12:00:00+24:00",
            "2025-12-15T12:00:00+01:60",
            "1969-12-31T23:59:59Z",
            "1970-01-01T00:00:00+01:00",
            "2025-12-15T12:00:0\u{e9}Z",
            "hello 1",
            "12 3",
        ] {
            assert_eq!(iso_ms(text), None, "{text}");
        }
    }

    #[test]
    fn pos_ctime_ms() {
        for text in [
            "Mon Dec 15 12:00:00 2025",
            "Mon  Dec 15 12:00:00 2025",
            "Tue Dec 15 12:00:00 2025",
        ] {
            assert_eq!(ctime_ms(text), Some(T), "{text}");
        }
        assert!(ctime_ms("Fri Dec 05 12:00:00 2025").is_some());
        assert_eq!(
            ctime_ms("Fri Dec 05 12:00:00 2025"),
            ctime_ms("Fri Dec  5 12:00:00 2025")
        );
    }

    #[test]
    fn neg_ctime_ms() {
        for text in [
            "",
            "Dec 15 12:00:00 2025",
            "Mon Dec 32 12:00:00 2025",
            "Mon Foo 15 12:00:00 2025",
            "Mon Dec 15 2025",
            "2025",
            "Xyz Dec 15 12:00:00 2025",
            "Mon Dec 015 12:00:00 2025",
            "Mon Dec 15 12:00 2025",
            "Mon Dec 15 24:00:00 2025",
            "Mon Dec 15 12:00:00 1969",
            "Mon Dec 15 12:00:00 2025 UTC",
            "Mon Dec 15 12:00:0\u{e9} 2025",
        ] {
            assert_eq!(ctime_ms(text), None, "{text}");
        }
    }
}
