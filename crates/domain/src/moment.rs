//! A day and a time as someone types them: "in 2 hours", "tomorrow at 3pm", "fri 9:30".
use crate::{Day, parse_clock, parse_day};

/// A day without a time means this one, in minutes after midnight.
const MORNING: u16 = 9 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// So many minutes from now.
    After(i64),
    /// A day, and the minutes after its midnight.
    On(Day, u16),
}

/// Reads a moment to come. `now` is the day and the minutes after its midnight; a time alone is
/// its next one.
pub fn parse_moment(text: &str, now: (Day, u16)) -> Option<Moment> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(minutes) = text.strip_prefix("in ").and_then(after) {
        return Some(Moment::After(minutes));
    }
    let (today, minute_now) = now;
    if let Some(minute) = parse_clock(text.strip_prefix("at ").unwrap_or(&text)) {
        let day = today.plus(i32::from(minute <= minute_now));
        return Some(Moment::On(day, minute));
    }
    if let Some(day) = day_to_come(&text, today) {
        return Some(Moment::On(day, MORNING));
    }
    text.match_indices(' ').find_map(|(at, _)| {
        let (day, clock) = (text[..at].trim_end_matches([' ', ',']), text[at..].trim());
        let clock = clock.strip_prefix("at ").unwrap_or(clock);
        let day = day_to_come(day, today)?;
        Some(Moment::On(day, parse_clock(clock)?))
    })
}

/// A day by its name or date; a weekday is the next one after today.
fn day_to_come(text: &str, today: Day) -> Option<Day> {
    let text = text.strip_prefix("on ").unwrap_or(text);
    let named = (1..=7)
        .map(|by| today.plus(by))
        .find(|day| crate::day::is_weekday(*day, text));
    named.or_else(|| parse_day(text, today).ok().filter(|day| *day >= today))
}

/// "2 hours", "30m", "3 days" in minutes.
fn after(text: &str) -> Option<i64> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit())?;
    let count: i64 = text[..end].parse().ok()?;
    let unit = match text[end..].trim() {
        "m" | "min" | "mins" | "minute" | "minutes" => 1,
        "h" | "hour" | "hours" => 60,
        "d" | "day" | "days" => 24 * 60,
        "w" | "week" | "weeks" => 7 * 24 * 60,
        _ => return None,
    };
    count.checked_mul(unit).filter(|minutes| *minutes > 0)
}

#[cfg(test)]
mod tests;
