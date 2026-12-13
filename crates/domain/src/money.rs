//! Money as integer minor units plus an ISO 4217 currency code. No floats.
use std::{fmt, str::FromStr};

use crate::{Day, DomainError, ProjectId, UserId};

/// ISO 4217 alphabetic code: exactly three ASCII uppercase letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// Digits after the decimal point in this currency's minor unit (ISO 4217).
    pub fn exponent(self) -> u32 {
        match &self.0 {
            b"JPY" | b"KRW" | b"VND" | b"CLP" | b"ISK" | b"UGX" | b"XAF" | b"XOF" => 0,
            b"BHD" | b"KWD" | b"OMR" | b"JOD" | b"TND" | b"IQD" | b"LYD" => 3,
            _ => 2,
        }
    }
}

impl FromStr for Currency {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.as_bytes() {
            &[a, b, c] if [a, b, c].iter().all(u8::is_ascii_uppercase) => Ok(Self([a, b, c])),
            _ => Err(DomainError::InvalidCurrency),
        }
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An amount in minor units (cents for USD) of one currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Money {
    minor: i64,
    currency: Currency,
}

impl Money {
    pub const fn new(minor: i64, currency: Currency) -> Self {
        Self { minor, currency }
    }

    pub const fn minor(self) -> i64 {
        self.minor
    }

    pub const fn currency(self) -> Currency {
        self.currency
    }

    pub fn checked_add(self, other: Self) -> Result<Self, DomainError> {
        self.combine(other, i64::checked_add)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, DomainError> {
        self.combine(other, i64::checked_sub)
    }

    /// Sums amounts of one currency. Accumulates in `i128`, so only the final total must fit.
    pub fn sum(
        currency: Currency,
        items: impl IntoIterator<Item = Self>,
    ) -> Result<Self, DomainError> {
        let mut total = 0_i128;
        for item in items {
            if item.currency != currency {
                return Err(DomainError::CurrencyMismatch);
            }
            total = total
                .checked_add(i128::from(item.minor))
                .ok_or(DomainError::MoneyOverflow)?;
        }
        let minor = i64::try_from(total).map_err(|_| DomainError::MoneyOverflow)?;
        Ok(Self::new(minor, currency))
    }

    fn combine(self, other: Self, op: fn(i64, i64) -> Option<i64>) -> Result<Self, DomainError> {
        if self.currency != other.currency {
            return Err(DomainError::CurrencyMismatch);
        }
        let minor = op(self.minor, other.minor).ok_or(DomainError::MoneyOverflow)?;
        Ok(Self::new(minor, self.currency))
    }
}

/// "1,250.00 USD": grouped whole units, then the minor digits.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let exponent = self.currency.exponent();
        let scale = 10_u64.pow(exponent);
        let magnitude = self.minor.unsigned_abs();
        let whole = (magnitude / scale).to_string();
        let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        let sign = if self.minor < 0 { "-" } else { "" };
        if exponent == 0 {
            return write!(f, "{sign}{grouped} {}", self.currency);
        }
        let width = exponent as usize;
        write!(
            f,
            "{sign}{grouped}.{:0width$} {}",
            magnitude % scale,
            self.currency
        )
    }
}

/// The largest amount Loomis takes, in minor units: budgets and parsed amounts.
pub const AMOUNT_MAX_MINOR: i64 = 1_000_000_000_000_000;
/// The largest hourly rate, in minor units, so a project's cost stays far inside `i64`.
pub const RATE_MAX_MINOR: i64 = 10_000_000_000;

/// A typed amount such as `5000`, `5,000`, `75.5` or `$1,250.00`, in `currency`: an optional
/// symbol or code of up to three characters, digits with commas only between groups of three,
/// and at most the currency's decimals. Never negative, never over `AMOUNT_MAX_MINOR`.
pub fn parse_money(text: &str, currency: Currency) -> Result<Money, DomainError> {
    let text = text.trim();
    let body = text.trim_start_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != ',');
    let prefix = text[..text.len() - body.len()].trim_end();
    if prefix.chars().count() > 3
        || prefix.contains('-')
        || !body.starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(DomainError::InvalidAmount);
    }
    let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or_default();
    let grouped = whole.contains(',');
    let plain = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let exponent = currency.exponent();
    if !plain(first)
        || (grouped && first.len() > 3)
        || !groups.all(|g| g.len() == 3 && plain(g))
        || !(fraction.is_empty() || plain(fraction))
        || fraction.len() > exponent as usize
    {
        return Err(DomainError::InvalidAmount);
    }
    let padded = format!("{fraction:0<width$}", width = exponent as usize);
    let minor = whole
        .replace(',', "")
        .parse::<i64>()
        .ok()
        .and_then(|w| w.checked_mul(10_i64.pow(exponent)))
        .and_then(|w| w.checked_add(padded.parse::<i64>().unwrap_or(0)))
        .filter(|m| *m <= AMOUNT_MAX_MINOR)
        .ok_or(DomainError::InvalidAmount)?;
    Ok(Money::new(minor, currency))
}

/// A member's cost per hour from `from` on, for one project or (`None`) by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    pub user: UserId,
    pub project: Option<ProjectId>,
    /// Minor units per hour.
    pub per_hour: i64,
    pub from: Day,
}

/// Minutes someone logged on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub user: UserId,
    pub day: Day,
    pub minutes: u32,
}

/// What a project's logged time cost, and how much of it had no rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost {
    pub total: Money,
    pub unrated_minutes: u32,
}

/// `entry`'s cost in minor units × 60, at the rate in force on its day (the project's own rate
/// first, else the member's default); `None` when no rate applies.
pub(crate) fn minute_units(project: ProjectId, entry: &Work, rates: &[Rate]) -> Option<i128> {
    let in_force = |on: Option<ProjectId>| {
        rates
            .iter()
            .filter(|r| r.user == entry.user && r.project == on && r.from <= entry.day)
            .max_by_key(|r| r.from)
            .map(|r| r.per_hour)
    };
    let per_hour = in_force(Some(project)).or_else(|| in_force(None))?;
    Some(i128::from(per_hour) * i128::from(entry.minutes))
}

/// Minute-units to minor units, half up; saturates past `i64` (only with rates over
/// `RATE_MAX_MINOR` or millennia of time).
pub(crate) fn round_units(units: i128) -> i64 {
    i64::try_from((units + 30).div_euclid(60)).unwrap_or(i64::MAX)
}

/// Labor cost of `project`: each entry's minutes times the rate in force on its day (the
/// project's own rate first, else the member's default), rounded half up once over the total.
pub fn labor_cost(
    currency: Currency,
    project: ProjectId,
    entries: &[Work],
    rates: &[Rate],
) -> Cost {
    let mut units = 0_i128;
    let mut unrated_minutes = 0_u32;
    for entry in entries {
        match minute_units(project, entry, rates) {
            Some(cost) => units = units.saturating_add(cost),
            None => unrated_minutes = unrated_minutes.saturating_add(entry.minutes),
        }
    }
    Cost {
        total: Money::new(round_units(units), currency),
        unrated_minutes,
    }
}

/// How much of a budget is used, and the highest threshold (percent) reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Burn {
    pub percent: u32,
    pub crossed: Option<u8>,
}

/// `actual` against `budget` (same unit), with the thresholds as percents.
pub fn burn(actual: i64, budget: i64, thresholds: &[u8]) -> Burn {
    if budget <= 0 {
        return Burn {
            percent: 0,
            crossed: None,
        };
    }
    let percent = i128::from(actual.max(0)) * 100 / i128::from(budget);
    let percent = u32::try_from(percent).unwrap_or(u32::MAX);
    let crossed = thresholds
        .iter()
        .copied()
        .filter(|t| u32::from(*t) <= percent && *t > 0)
        .max();
    Burn { percent, crossed }
}

/// One project's logged minutes and cost (minor units), with its budgets if set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spend {
    pub minutes: i64,
    pub hours_budget: Option<i64>,
    pub cost: i64,
    pub money_budget: Option<i64>,
}

impl Spend {
    /// Budgets that are set; zero counts as none.
    fn budgets(&self) -> (Option<i64>, Option<i64>) {
        let set = |budget: Option<i64>| budget.filter(|b| *b > 0);
        (set(self.hours_budget), set(self.money_budget))
    }

    /// The larger share of a set budget spent, hours or money, as a percent; `None` with no
    /// budget.
    pub fn used_percent(&self) -> Option<u32> {
        let (hours, money) = self.budgets();
        let hours = hours.map(|b| burn(self.minutes, b, &[]).percent);
        let money = money.map(|b| burn(self.cost, b, &[]).percent);
        hours.max(money)
    }
}

/// Spend across projects. Only budgeted projects count against budgets, so an unbudgeted
/// project never inflates "budget used".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Portfolio {
    pub minutes: i64,
    pub cost: i64,
    /// Minutes logged on projects with an hours budget, and those budgets summed.
    pub budgeted_minutes: i64,
    pub hours_budget: i64,
    /// Cost of projects with a money budget, and those budgets summed.
    pub budgeted_cost: i64,
    pub money_budget: i64,
    /// Positions in the input of projects past a budget, hours or money.
    pub over: Vec<usize>,
}

/// Sums `projects` into a [`Portfolio`].
pub fn portfolio(projects: &[Spend]) -> Portfolio {
    let mut total = Portfolio::default();
    for (at, s) in projects.iter().enumerate() {
        total.minutes = total.minutes.saturating_add(s.minutes);
        total.cost = total.cost.saturating_add(s.cost);
        let (hours, money) = s.budgets();
        if let Some(budget) = hours {
            total.budgeted_minutes = total.budgeted_minutes.saturating_add(s.minutes);
            total.hours_budget = total.hours_budget.saturating_add(budget);
        }
        if let Some(budget) = money {
            total.budgeted_cost = total.budgeted_cost.saturating_add(s.cost);
            total.money_budget = total.money_budget.saturating_add(budget);
        }
        let past = |used: i64, budget: Option<i64>| budget.is_some_and(|b| used > b);
        if past(s.minutes, hours) || past(s.cost, money) {
            total.over.push(at);
        }
    }
    total
}

/// A rate as typed: an hourly amount, the day it starts, and whether it is for this project
/// only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateInput {
    pub per_hour: Money,
    pub from: Day,
    pub here: bool,
}

/// `75`, `75.50/h`, then optionally `from` and `today`, `yesterday` or `YYYY-MM-DD`, then
/// optionally `here` (this project only). Starts `today` unless a day is given.
pub fn parse_rate(text: &str, currency: Currency, today: Day) -> Result<RateInput, DomainError> {
    let mut words = text.split_whitespace();
    let amount = words.next().ok_or(DomainError::InvalidAmount)?;
    let amount = amount
        .strip_suffix("/h")
        .or_else(|| amount.strip_suffix("/hr"))
        .unwrap_or(amount);
    let per_hour = parse_money(amount, currency)?;
    if per_hour.minor() > RATE_MAX_MINOR {
        return Err(DomainError::InvalidAmount);
    }
    let mut input = RateInput {
        per_hour,
        from: today,
        here: false,
    };
    while let Some(word) = words.next() {
        match word.to_ascii_lowercase().as_str() {
            "from" => {
                input.from = match words.next().map(str::to_ascii_lowercase).as_deref() {
                    Some("today") => today,
                    Some("yesterday") => today.plus(-1),
                    Some(day) => day.parse().map_err(|_| DomainError::InvalidDate)?,
                    None => return Err(DomainError::InvalidDate),
                };
            }
            "here" => input.here = true,
            _ => return Err(DomainError::InvalidAmount),
        }
    }
    Ok(input)
}

#[cfg(test)]
mod tests;
