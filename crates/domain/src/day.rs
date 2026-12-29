//! Calendar days with no time zone: due dates and milestone targets.
use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::DomainError;

const MS_PER_DAY: i64 = 86_400_000;
/// Years Loomis accepts; outside them a typed date is a typo.
const YEARS: std::ops::RangeInclusive<i32> = 1900..=2999;

/// Days since 1970-01-01 (proleptic Gregorian), the form PostgreSQL's `date - DATE
/// '1970-01-01'` gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Day(i32);

impl Day {
    pub const fn from_days(days: i32) -> Self {
        Self(days)
    }

    pub const fn days(self) -> i32 {
        self.0
    }

    /// The UTC day holding `ms` since 1970.
    pub fn from_ms(ms: i64) -> Self {
        Self(i32::try_from(ms.div_euclid(MS_PER_DAY)).unwrap_or(i32::MAX))
    }

    /// `None` for a date that does not exist or a year outside 1900–2999.
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        if !YEARS.contains(&year) || !(1..=12).contains(&month) {
            return None;
        }
        if day == 0 || day > days_in_month(year, month) {
            return None;
        }
        // Howard Hinnant's days_from_civil.
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i32::try_from(month).ok()?;
        let d = i32::try_from(day).ok()?;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Some(Self(era * 146_097 + doe - 719_468))
    }

    /// Year, month (1–12) and day (1–31).
    pub fn ymd(self) -> (i32, u32, u32) {
        // i64, so a day nobody checked cannot overflow.
        let z = i64::from(self.0) + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        // Month and day are in range by construction; the year only for checked days.
        (
            i32::try_from(y).unwrap_or(if y < 0 { i32::MIN } else { i32::MAX }),
            u32::try_from(m).unwrap_or(1),
            u32::try_from(d).unwrap_or(1),
        )
    }

    /// The day itself when its year is one Loomis accepts; a client can send any number.
    pub fn checked(self) -> Result<Self, DomainError> {
        let first = Self::from_ymd(*YEARS.start(), 1, 1);
        let last = Self::from_ymd(*YEARS.end(), 12, 31);
        match (first, last) {
            (Some(first), Some(last)) if (first..=last).contains(&self) => Ok(self),
            _ => Err(DomainError::InvalidDate),
        }
    }

    #[must_use]
    pub const fn plus(self, days: i32) -> Self {
        Self(self.0.saturating_add(days))
    }
}

const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `2026-12-31`.
impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// `2026-12-31`, surrounding space ignored.
impl FromStr for Day {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.trim().splitn(3, '-');
        let mut next = || parts.next().and_then(|part| part.parse::<u32>().ok());
        let (Some(y), Some(m), Some(d)) = (next(), next(), next()) else {
            return Err(DomainError::InvalidDate);
        };
        i32::try_from(y)
            .ok()
            .and_then(|y| Self::from_ymd(y, m, d))
            .ok_or(DomainError::InvalidDate)
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// Whether `word` is `name` or its first letters, three or more.
fn short_for(name: &str, word: &str) -> bool {
    word.len() >= 3 && name.starts_with(word)
}

/// Whether `word` names the weekday of `day`, whole or shortened.
pub(crate) fn is_weekday(day: Day, word: &str) -> bool {
    // Day zero, 1970-01-01, was a Thursday.
    let at = usize::try_from((day.days() + 3).rem_euclid(7)).unwrap_or(0);
    short_for(WEEKDAYS[at], word)
}

/// A day as typed: `today`, `yesterday`, `tomorrow`, `2026-12-31`, or in words such as `Dec 31`,
/// `31 december` and `Thu, Dec 31, 2026`. Words without a year mean the date nearest to today.
pub fn parse_day(text: &str, today: Day) -> Result<Day, DomainError> {
    let text = text.trim().to_ascii_lowercase();
    match text.as_str() {
        "today" => Ok(today),
        "yesterday" => Ok(today.plus(-1)),
        "tomorrow" => Ok(today.plus(1)),
        _ => text
            .parse()
            .or_else(|error| day_in_words(&text, today).ok_or(error)),
    }
}

fn day_in_words(text: &str, today: Day) -> Option<Day> {
    let (mut year, mut month, mut date) = (None, None, None);
    let words = text.split([' ', ',']).filter(|word| !word.is_empty());
    for (at, word) in words.enumerate() {
        if let Ok(number) = word.parse::<u32>() {
            let place = if number > 31 { &mut year } else { &mut date };
            if place.replace(number).is_some() {
                return None;
            }
        } else if let Some(found) = MONTHS.iter().position(|name| short_for(name, word)) {
            if month.replace(u32::try_from(found).ok()? + 1).is_some() {
                return None;
            }
        } else if at > 0 || !WEEKDAYS.iter().any(|name| short_for(name, word)) {
            return None;
        }
    }
    let (month, date) = (month?, date?);
    if let Some(year) = year {
        return Day::from_ymd(i32::try_from(year).ok()?, month, date);
    }
    let (now, ..) = today.ymd();
    (now - 1..=now + 1)
        .filter_map(|year| Day::from_ymd(year, month, date))
        .min_by_key(|day| (day.days() - today.days()).abs())
}

#[cfg(test)]
mod tests;
