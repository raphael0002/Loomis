//! Subscriptions: what a project pays for again and again, such as its domain and hosting.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    Action, Actor, Currency, Day, DomainError, Money, Target, UserId, can, webhook::web_host,
};

/// Longest name of a subscription, and of who it is paid to, in characters.
pub const SUBSCRIPTION_NAME_MAX: usize = 80;
/// Longest note about the account, in characters.
pub const SUBSCRIPTION_NOTE_MAX: usize = 200;
/// Longest web address, in characters.
pub const SUBSCRIPTION_URL_MAX: usize = 500;
/// Most weeks, months or years from one payment to the next.
pub const CADENCE_MAX: u16 = 120;
/// A renewal at most this many days away is due soon.
pub const RENEWS_SOON_DAYS: i32 = 30;
/// Days before a renewal on which someone is reminded, each once.
pub const RENEWAL_REMINDERS: [u8; 3] = [14, 3, 0];
/// The category of the expense a renewal writes.
pub const SUBSCRIPTION_CATEGORY: &str = "Subscriptions";

/// Weeks in a year, as people reckon a weekly price.
const WEEKS: i128 = 52;
const MONTHS: i128 = 12;

/// What is paid for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubscriptionKind {
    Domain,
    Hosting,
    Media,
    Email,
    Software,
    /// Anything else, and a kind from a newer server.
    #[default]
    #[serde(other)]
    Other,
}

impl SubscriptionKind {
    pub const ALL: [Self; 6] = [
        Self::Domain,
        Self::Hosting,
        Self::Media,
        Self::Email,
        Self::Software,
        Self::Other,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Domain => "Domain",
            Self::Hosting => "Hosting",
            Self::Media => "Media",
            Self::Email => "Email",
            Self::Software => "Software",
            Self::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubscriptionState {
    #[default]
    Active,
    /// Not paid for now; it may go on.
    Paused,
    /// Ended, or a state from a newer server: it counts for nothing.
    #[serde(other)]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CadenceUnit {
    Week,
    Month,
    Year,
    /// From a newer server: it is shown, but says nothing of what it costs or when it is next.
    #[serde(other)]
    Unknown,
}

/// How often it is paid: every `every` weeks, months or years.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cadence {
    pub every: u16,
    pub unit: CadenceUnit,
}

impl Cadence {
    /// The cadence itself when Loomis takes it; a client can send any number.
    pub fn checked(self) -> Result<Self, DomainError> {
        if (1..=CADENCE_MAX).contains(&self.every) && self.unit != CadenceUnit::Unknown {
            Ok(self)
        } else {
            Err(DomainError::InvalidCadence)
        }
    }

    /// `amount`, paid this often, over a year and over a month: a year has 52 weeks and 12 months.
    /// Each is rounded half up to a minor unit by itself.
    pub fn cost(self, amount: Money) -> SubscriptionCost {
        let times = match self.unit {
            CadenceUnit::Week => WEEKS,
            CadenceUnit::Month => MONTHS,
            CadenceUnit::Year => 1,
            CadenceUnit::Unknown => 0,
        };
        let year = i128::from(amount.minor()) * times;
        let every = i128::from(self.every.max(1));
        let round = |of: i128| {
            let minor = (year * 2 + of).div_euclid(of * 2);
            Money::new(i64::try_from(minor).unwrap_or(i64::MAX), amount.currency())
        };
        SubscriptionCost {
            month: round(every * MONTHS),
            year: round(every),
        }
    }
}

/// `Monthly`, `Every 3 months`.
impl std::fmt::Display for Cadence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (once, many) = match self.unit {
            CadenceUnit::Week => ("Weekly", "weeks"),
            CadenceUnit::Month => ("Monthly", "months"),
            CadenceUnit::Year => ("Yearly", "years"),
            CadenceUnit::Unknown => return f.write_str("Another rhythm"),
        };
        match self.every {
            1 => f.write_str(once),
            every => write!(f, "Every {every} {many}"),
        }
    }
}

/// What subscriptions cost, in one currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubscriptionCost {
    pub month: Money,
    pub year: Money,
}

/// What the active ones of `paid` cost together, for each currency by its code: the sum of what
/// [`Cadence::cost`] says of each, so the figure is what the lines under it add up to.
pub fn subscription_costs(
    paid: impl IntoIterator<Item = (SubscriptionState, Money, Cadence)>,
) -> Vec<SubscriptionCost> {
    let mut costs = BTreeMap::<Currency, (i64, i64)>::new();
    for (state, amount, cadence) in paid {
        if state == SubscriptionState::Active {
            let cost = cadence.cost(amount);
            let (month, year) = costs.entry(amount.currency()).or_default();
            *month = month.saturating_add(cost.month.minor());
            *year = year.saturating_add(cost.year.minor());
        }
    }
    let cost = |(currency, (month, year))| SubscriptionCost {
        month: Money::new(month, currency),
        year: Money::new(year, currency),
    };
    costs.into_iter().map(cost).collect()
}

/// The day of the month renewals fall on, where a month has it: what `next` says, unless that is
/// only the end of a month too short for the day it `started` on.
pub fn renewal_anchor(started: Option<Day>, next: Day) -> u8 {
    let (year, month, day) = next.ymd();
    let began = started.map_or(0, |started| started.ymd().2);
    let short = began > day && Day::from_ymd(year, month, day + 1).is_none();
    u8::try_from(if short { began } else { day }).unwrap_or(1)
}

/// The anchor after an edit: the `wanted` one while `next` is a day it gives, else what the days say.
pub fn edited_anchor(wanted: Option<u8>, started: Option<Day>, next: Day) -> u8 {
    let (year, month, day) = next.ymd();
    let ends = Day::from_ymd(year, month, day + 1).is_none();
    let gives = |&anchor: &u8| {
        let anchor = u32::from(anchor);
        anchor == day || (ends && anchor > day && anchor <= 31)
    };
    (wanted.filter(gives)).unwrap_or_else(|| renewal_anchor(started, next))
}

/// The renewal after the one of `due`. Months and years keep to `anchor`, the day of the month, or
/// to the last day of a month without it; `None` past the years Loomis accepts.
pub fn renewal_after(due: Day, cadence: Cadence, anchor: u8) -> Option<Day> {
    let every = i32::from(cadence.every);
    let months = match cadence.unit {
        CadenceUnit::Week => return due.plus(every * 7).checked().ok(),
        CadenceUnit::Month => every,
        CadenceUnit::Year => every * 12,
        CadenceUnit::Unknown => return None,
    };
    let (year, month, _) = due.ymd();
    let at = year
        .checked_mul(12)?
        .checked_add(i32::try_from(month).ok()? - 1 + months)?;
    let (year, month) = (
        at.div_euclid(12),
        u32::try_from(at.rem_euclid(12)).ok()? + 1,
    );
    let last = u32::from(anchor).clamp(1, 31);
    (1..=last)
        .rev()
        .find_map(|day| Day::from_ymd(year, month, day))
}

/// Where a subscription stands, in the order its page lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Renewal {
    /// Its day has passed and nobody said it was renewed.
    Late,
    /// Within [`RENEWS_SOON_DAYS`].
    Soon,
    Later,
    /// Paused or cancelled.
    Stopped,
}

pub fn renewal(state: SubscriptionState, next: Day, today: Day) -> Renewal {
    match state {
        SubscriptionState::Paused | SubscriptionState::Cancelled => Renewal::Stopped,
        SubscriptionState::Active if next < today => Renewal::Late,
        SubscriptionState::Active if next <= today.plus(RENEWS_SOON_DAYS) => Renewal::Soon,
        SubscriptionState::Active => Renewal::Later,
    }
}

/// Which of [`RENEWAL_REMINDERS`] is due `today`: the last one whose day has come, so one that was
/// missed is made up for by the next and never told late. `None` before the first. One that is paid
/// every week or two has none that would come before the last payment.
pub fn renewal_reminder(next: Day, today: Day, cadence: Cadence) -> Option<u8> {
    let left = i64::from(next.days()) - i64::from(today.days());
    let weeks = cadence.unit == CadenceUnit::Week;
    (RENEWAL_REMINDERS.into_iter())
        .filter(|&before| left <= i64::from(before))
        .filter(|&before| !weeks || u32::from(before) < u32::from(cadence.every) * 7)
        .min()
}

/// Whether a renewal can be recorded: only of an active one, priced in the workspace's currency.
pub fn renewal_payable(
    state: SubscriptionState,
    archived: bool,
    priced_in: &str,
    workspace: &str,
) -> bool {
    state == SubscriptionState::Active && !archived && priced_in == workspace
}

/// What recording a renewal may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renewed {
    /// The next one is on this day.
    Until(Day),
    /// It was recorded before.
    Already,
}

/// Recording the renewal of `due`. `recorded` is the last one that was; `next` the one that waits.
/// Only an active one whose price is in the workspace's currency is paid.
pub fn renew(
    due: Day,
    (recorded, next): (Option<Day>, Day),
    payable: bool,
    (cadence, anchor): (Cadence, u8),
) -> Result<Renewed, DomainError> {
    if recorded.is_some_and(|recorded| due <= recorded) {
        return Ok(Renewed::Already);
    }
    if due != next || !payable {
        return Err(DomainError::NotToRenew);
    }
    renewal_after(due, cadence, anchor)
        .map(Renewed::Until)
        .ok_or(DomainError::InvalidDate)
}

/// Taking back that the renewal of `due` was recorded, as long as nothing moved it since.
pub fn unrenew(
    due: Day,
    (recorded, next): (Option<Day>, Day),
    (cadence, anchor): (Cadence, u8),
) -> Result<Renewed, DomainError> {
    if next == due && recorded != Some(due) {
        return Ok(Renewed::Already);
    }
    if recorded == Some(due) && renewal_after(due, cadence, anchor) == Some(next) {
        Ok(Renewed::Until(due))
    } else {
        Err(DomainError::NotToRenew)
    }
}

/// The days of a subscription: it renews on a day Loomis accepts, not before it `started`.
pub fn subscription_days(started: Option<Day>, next: Day) -> Result<(), DomainError> {
    next.checked()?;
    match started.map(Day::checked).transpose()? {
        Some(started) if started > next => Err(DomainError::InvalidDate),
        _ => Ok(()),
    }
}

/// Whom a renewal's reminder goes to: the responsible person if they may see money, else those who
/// manage the budget.
pub fn renewal_hearers(responsible: Option<UserId>, people: &[(Actor, Target)]) -> Vec<UserId> {
    let sees = |(actor, target): &&(Actor, Target)| can(actor, Action::ViewFinancials, target);
    let named = (people.iter().filter(sees)).find(|(actor, _)| Some(actor.user) == responsible);
    if let Some((actor, _)) = named {
        return vec![actor.user];
    }
    (people.iter().filter(sees))
        .filter(|(actor, target)| can(actor, Action::ManageBudget, target))
        .map(|(actor, _)| actor.user)
        .collect()
}

/// A subscription's name as typed: trimmed, on one line, at most [`SUBSCRIPTION_NAME_MAX`].
pub fn subscription_name(text: &str) -> Result<&str, DomainError> {
    match subscription_provider(text)? {
        "" => Err(DomainError::EmptyName),
        name => Ok(name),
    }
}

/// Who it is paid to, as [`subscription_name`]; empty when nobody said.
pub fn subscription_provider(text: &str) -> Result<&str, DomainError> {
    let text = text.trim();
    if text.chars().count() > SUBSCRIPTION_NAME_MAX {
        return Err(DomainError::NameTooLong);
    }
    if text.contains(char::is_control) {
        return Err(DomainError::InvalidName);
    }
    Ok(text)
}

pub fn subscription_note(text: &str) -> Result<&str, DomainError> {
    let text = text.trim();
    if text.chars().count() > SUBSCRIPTION_NOTE_MAX {
        return Err(DomainError::NoteTooLong);
    }
    Ok(text)
}

/// `text` as the address of a web page: `https` with a host, and no sign-in in it, which is all
/// that Loomis opens. Empty for none.
pub fn subscription_url(text: &str) -> Result<&str, DomainError> {
    let url = text.trim();
    let scheme = "https://";
    let page = url.starts_with(scheme) && web_host(url, scheme.len(), SUBSCRIPTION_URL_MAX);
    if url.is_empty() || page {
        Ok(url)
    } else {
        Err(DomainError::InvalidUrl)
    }
}

/// An address as people type it: without `https://` it gets one.
pub fn typed_url(text: &str) -> Result<String, DomainError> {
    let text = text.trim();
    let whole = match text.split_once("://") {
        Some((scheme, page)) => format!("{}://{page}", scheme.to_ascii_lowercase()),
        None if text.is_empty() => String::new(),
        None => format!("https://{text}"),
    };
    // "mailto:someone" is no page: after the host comes a port or nothing.
    let host = whole.split("://").nth(1).unwrap_or_default();
    let port = host.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some((_, port)) = port.split_once(':')
        && port.parse::<u16>().is_err()
    {
        return Err(DomainError::InvalidUrl);
    }
    subscription_url(&whole).map(str::to_owned)
}

#[cfg(test)]
mod tests;
