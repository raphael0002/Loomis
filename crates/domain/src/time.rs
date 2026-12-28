//! Time tracking: timers, worklogs and the auto timer.
use crate::{
    Actor, Day, DomainError, MembershipStatus, Permission, StatusCategory, UserId, reaches,
};

/// One entry holds at most a day.
pub const ENTRY_MAX_MINUTES: u16 = 1440;
/// Whether a day's time may go from `was` to `now` minutes by hand. A timer may run past
/// the 24 hours, so a day over them can still shrink.
pub fn day_holds(was: u32, now: u32) -> bool {
    now <= ENTRY_MAX_MINUTES.into() || now <= was
}

/// Dragging on the calendar sets starts and lengths in steps of these minutes.
pub const TIME_STEP: u16 = 15;

/// Whether an entry of `minutes` may start `start` minutes after midnight: it ends by the next one.
/// Only a timer (`timed`) may have run past it.
pub fn start_fits(start: u16, minutes: u16, timed: bool) -> bool {
    start < ENTRY_MAX_MINUTES
        && (timed || u32::from(start) + u32::from(minutes) <= ENTRY_MAX_MINUTES.into())
}

/// `at` on the nearest step of its day.
fn snapped(at: i32) -> u16 {
    let step = i32::from(TIME_STEP);
    let at = (at + step / 2).div_euclid(step) * step;
    u16::try_from(at.max(0)).map_or(ENTRY_MAX_MINUTES, |at| at.min(ENTRY_MAX_MINUTES))
}

/// Where an entry of `minutes` dragged to `at` (minutes after midnight, either side of the day)
/// starts: on a step, or as late as still fits in the day.
pub fn snapped_start(at: i32, minutes: u16) -> u16 {
    snapped(at).min(ENTRY_MAX_MINUTES.saturating_sub(minutes))
}

/// How long an entry from `start` is once its end is dragged to `at`: a step or more, up to
/// midnight.
pub fn snapped_length(start: u16, at: i32) -> u16 {
    snapped(at)
        .max(start.saturating_add(TIME_STEP))
        .min(ENTRY_MAX_MINUTES)
        .saturating_sub(start)
}

/// The steps a press at `from` dragged to `to` (minutes after midnight) covers, up or down: where
/// they start and how long they are.
pub fn swept(from: i32, to: i32) -> (u16, u16) {
    let step = i32::from(TIME_STEP);
    let last = i32::from(ENTRY_MAX_MINUTES) - step;
    let floor = |at: i32| at.clamp(0, last).div_euclid(step) * step;
    let (start, end) = (floor(from.min(to)), floor(from.max(to)) + step);
    let minutes = |at: i32| u16::try_from(at).unwrap_or(0);
    (minutes(start), minutes(end - start))
}

/// How many days after today time may be logged on.
const LOG_AHEAD_DAYS: i32 = 7;

/// Whether new time may go on `day`: from today's date a year back to a week ahead. Time already
/// logged further back can still change.
pub fn loggable(day: Day, today: Day) -> bool {
    let (year, month, date) = today.ymd();
    let first = Day::from_ymd(year - 1, month, date)
        // 29 February has no date a year back.
        .or_else(|| Day::from_ymd(year - 1, month, 28));
    first.is_some_and(|first| (first..=today.plus(LOG_AHEAD_DAYS)).contains(&day))
}

/// Characters in a worklog note.
pub const NOTE_MAX: usize = 500;
/// How far back the snapshot sends your own entries.
pub const ENTRY_SNAPSHOT_DAYS: i32 = 90;

const MINUTE_MS: i64 = 60_000;

/// Minutes a timer ran, rounded; `None` under a minute (a stray key press logs nothing) or when
/// the clock went back.
pub fn elapsed_minutes(start_ms: i64, end_ms: i64) -> Option<u16> {
    let ms = end_ms.checked_sub(start_ms)?;
    if ms < MINUTE_MS {
        return None;
    }
    let minutes = ms / MINUTE_MS + i64::from(ms % MINUTE_MS >= MINUTE_MS / 2);
    Some(u16::try_from(minutes).map_or(ENTRY_MAX_MINUTES, |m| m.min(ENTRY_MAX_MINUTES)))
}

/// Time typed by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worklog {
    pub minutes: u16,
    pub day: Day,
    pub note: String,
}

/// `1h 30m`, `90m`, `90`, `1.5h` or `1:30`, then `today`, `yesterday` or `YYYY-MM-DD`, then a
/// note. The day defaults to `today`.
pub fn parse_worklog(text: &str, today: Day) -> Result<Worklog, DomainError> {
    parse_worklog_on(text, today, today)
}

/// As [`parse_worklog`], but a worklog naming no day falls on `on`; `today` and `yesterday`
/// still mean the real ones.
pub fn parse_worklog_on(text: &str, today: Day, on: Day) -> Result<Worklog, DomainError> {
    let mut words = text.split_whitespace().peekable();
    let mut minutes: u32 = 0;
    let mut first = true;
    while let Some(part) = words.peek().and_then(|word| duration_minutes(word)) {
        // A bare number is a whole duration only on its own; later ones belong to the note.
        let bare = words.peek().is_some_and(|word| word.parse::<u32>().is_ok());
        if bare && !first {
            break;
        }
        minutes = minutes.saturating_add(part);
        words.next();
        first = false;
        if bare {
            break;
        }
    }
    let minutes = u16::try_from(minutes)
        .ok()
        .filter(|m| (1..=ENTRY_MAX_MINUTES).contains(m))
        .ok_or(DomainError::InvalidDuration)?;
    let day = match words.peek().map(|word| word.to_ascii_lowercase()) {
        Some(word) if word == "today" => Some(today),
        Some(word) if word == "yesterday" => Some(today.plus(-1)),
        Some(word) => word.parse::<Day>().ok(),
        None => None,
    };
    if day.is_some() {
        words.next();
    }
    let note = words.collect::<Vec<_>>().join(" ");
    if note.chars().count() > NOTE_MAX {
        return Err(DomainError::NoteTooLong);
    }
    Ok(Worklog {
        minutes,
        day: day.unwrap_or(on),
        note,
    })
}

/// An hours budget as typed: whole or decimal hours (`40`, `37.5`) or a duration (`40h 30m`),
/// in minutes.
pub fn parse_hours(text: &str) -> Result<u32, DomainError> {
    hours_minutes(text)
        .filter(|m| *m > 0)
        .ok_or(DomainError::InvalidDuration)
}

/// One day's time as typed in the Timesheet, in the forms of [`parse_hours`]; nothing typed is
/// none, and a day holds at most 24 hours.
pub fn parse_day_time(text: &str) -> Result<u16, DomainError> {
    hours_minutes(text)
        .and_then(|minutes| u16::try_from(minutes).ok())
        .filter(|m| *m <= ENTRY_MAX_MINUTES)
        .ok_or(DomainError::InvalidDuration)
}

fn hours_minutes(text: &str) -> Option<u32> {
    let text = text.trim();
    scaled(text, 60).or_else(|| {
        text.split_whitespace()
            .map(duration_minutes)
            .try_fold(0_u32, |total, part| total.checked_add(part?))
    })
}

/// How a day's entries (their minutes, oldest first) change to come to `total`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retimed {
    /// Each entry's new minutes; one at 0 goes.
    pub entries: Vec<u16>,
    /// Minutes for a new entry, when there is none to grow.
    pub new: u16,
}

/// More time grows the last entry; less shrinks entries from the last one back.
pub fn retime(entries: &[u16], total: u16) -> Retimed {
    let mut left = total;
    let mut entries: Vec<u16> = entries
        .iter()
        .map(|minutes| {
            let kept = left.min(*minutes);
            left -= kept;
            kept
        })
        .collect();
    let new = match entries.last_mut() {
        Some(last) => {
            *last += left;
            0
        }
        None => left,
    };
    Retimed { entries, new }
}

/// One word of a duration: `90`, `1:30`, or numbers with `h`/`m` (`1h30m`, `1.5h`).
fn duration_minutes(word: &str) -> Option<u32> {
    let word = word.to_ascii_lowercase();
    if let Ok(minutes) = word.parse::<u32>() {
        return Some(minutes);
    }
    if let Some((hours, mins)) = word.split_once(':') {
        let mins: u32 = mins.parse().ok().filter(|m| *m < 60 && mins.len() == 2)?;
        return hours
            .parse::<u32>()
            .ok()?
            .checked_mul(60)?
            .checked_add(mins);
    }
    let mut total: u32 = 0;
    let mut rest = word.as_str();
    while !rest.is_empty() {
        let unit_at = rest.find(['h', 'm'])?;
        let (number, unit) = (&rest[..unit_at], &rest[unit_at..=unit_at]);
        let per = if unit == "h" { 60 } else { 1 };
        total = total.checked_add(scaled(number, per)?)?;
        rest = &rest[unit_at + 1..];
    }
    Some(total)
}

/// `number` (digits, optionally `.` and up to two more) times `per`, rounded.
fn scaled(number: &str, per: u32) -> Option<u32> {
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if fraction.len() > 2 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let base = 10_u32.pow(u32::try_from(fraction.len()).ok()?);
    let fraction: u32 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().ok()?
    };
    let whole = whole.parse::<u32>().ok()?.checked_mul(per)?;
    whole.checked_add((fraction * per + base / 2) / base)
}

/// "45m", "1h", "1h 30m".
pub fn duration_text(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// "3h 05m", "0h 00m": time logged on a task, as the details sheet shows it (`Main.dc.html:361`).
pub fn logged_text(minutes: u32) -> String {
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

/// "0:05", "2:05": a running timer.
pub fn clock_text(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// "09:05 AM": a time of day, from its minutes after midnight.
pub fn day_clock_text(minute: u16) -> String {
    let (hour, half) = match minute / 60 % 24 {
        0 => (12, "AM"),
        hour @ 1..12 => (hour, "AM"),
        12 => (12, "PM"),
        hour => (hour - 12, "PM"),
    };
    format!("{hour:02}:{:02} {half}", minute % 60)
}

/// A time of day as typed, in minutes after midnight: `9`, `9:30`, `14:30`, `9am` or `02:30 PM`.
pub fn parse_clock(text: &str) -> Option<u16> {
    let text = text.trim().to_ascii_lowercase();
    let (clock, half) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(clock), _) => (clock.trim_end(), Some(0)),
        (_, Some(clock)) => (clock.trim_end(), Some(12)),
        _ => (text.as_str(), None),
    };
    let (hour, minute) = clock.split_once(':').unwrap_or((clock, "00"));
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if !digits(hour) || !digits(minute) || minute.len() != 2 {
        return None;
    }
    let (hour, minute) = (hour.parse::<u16>().ok()?, minute.parse::<u16>().ok()?);
    let hour = match half {
        Some(half) => (1..=12).contains(&hour).then_some(hour % 12 + half),
        None => Some(hour).filter(|hour| *hour < 24),
    }?;
    (minute < 60).then_some(hour * 60 + minute)
}

/// `minute` as minutes after midnight; `None` past the end of a day.
pub fn minute_of_day(minute: u16) -> Option<u16> {
    (minute < 24 * 60).then_some(minute)
}

/// Whether what is due on `due`, at `minute` if a time was given, is late at `now`: a day and the
/// minutes after its midnight. Without a time the whole day counts.
pub fn is_late(due: Day, minute: Option<u16>, now: (Day, u16)) -> bool {
    let (today, now) = now;
    due < today || (due == today && minute.is_some_and(|minute| minute < now))
}

/// The day a due date counts as at `now`: once its time has passed it is late like one of the day
/// before, so what counts and groups by days needs no rule of its own for times.
pub fn due_as(due: Option<Day>, minute: Option<u16>, now: (Day, u16)) -> Option<Day> {
    due.map(|due| {
        if is_late(due, minute, now) {
            due.min(now.0.plus(-1))
        } else {
            due
        }
    })
}

/// "0:42:10": the sidebar timer card's running clock.
pub fn seconds_clock_text(seconds: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// "5h 12m", "0h 05m": the timer card's Today and This week totals.
pub fn total_text(minutes: u32) -> String {
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

/// Minutes logged on `today` and in its Monday-to-Sunday week, from `(day, minutes)` entries.
/// Each entry counts on its own day, so a timer running past midnight counts where it logs.
pub fn timer_totals(entries: impl IntoIterator<Item = (Day, u32)>, today: Day) -> (u32, u32) {
    let monday = crate::week_start(today);
    let sunday = monday.plus(6);
    entries
        .into_iter()
        .fold((0, 0), |(on_day, in_week), (day, minutes)| {
            (
                on_day + if day == today { minutes } else { 0 },
                in_week
                    + if (monday..=sunday).contains(&day) {
                        minutes
                    } else {
                        0
                    },
            )
        })
}

/// A paused timer's clock: what it carried plus the minutes its run logged. A run under a minute
/// logs nothing, so it adds nothing, and the clock never shows time that was not logged.
pub fn paused_seconds(carried: u32, logged_minutes: u16) -> u32 {
    carried.saturating_add(u32::from(logged_minutes) * 60)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoTimer {
    Start,
    Stop,
}

/// What your own move of an issue from `from` to `to` does to your timer; `timer_here` is
/// whether your timer runs on that issue.
pub fn auto_timer(from: StatusCategory, to: StatusCategory, timer_here: bool) -> Option<AutoTimer> {
    let working = |category| category == StatusCategory::InProgress;
    match (working(from), working(to)) {
        (false, true) if !timer_here => Some(AutoTimer::Start),
        (true, false) if timer_here => Some(AutoTimer::Stop),
        _ => None,
    }
}

/// A time entry is its owner's to change or remove.
pub fn can_edit_entry(actor: &Actor, owner: UserId) -> bool {
    actor.status == MembershipStatus::Active && actor.user == owner
}

/// How a week's timesheet stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// Waiting for an admin's decision.
    Submitted,
    Approved,
    /// Sent back: the week's time may change again and be resubmitted.
    Rejected,
    /// Taken back by the person who sent it, before a decision: open again too.
    Withdrawn,
}

impl Approval {
    /// A submitted or approved week keeps its time as submitted.
    pub fn locks(self) -> bool {
        matches!(self, Self::Submitted | Self::Approved)
    }

    /// Only a week still waiting for its decision can be decided, or withdrawn by its owner.
    pub fn waits(self) -> bool {
        self == Self::Submitted
    }
}

/// Who may decide a week: whoever may approve that person's time, never the person whose week it
/// is. `leads` is whether `actor` leads them.
pub fn can_approve_week(actor: &Actor, owner: UserId, leads: bool) -> bool {
    actor.user != owner && reaches(actor, Permission::ApproveTime, owner, leads)
}

/// Longest note on a week's approval.
pub const APPROVAL_NOTE_MAX: usize = 200;

#[cfg(test)]
mod tests;
