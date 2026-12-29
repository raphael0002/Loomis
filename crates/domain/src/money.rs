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

/// `1234567` as `1,234,567`.
pub fn grouped(whole: u64) -> String {
    let whole = whole.to_string();
    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

impl Money {
    /// Whole units behind the currency's symbol, as headline figures show money: `$18,420`,
    /// `-$1,100`; half a unit rounds up, and a currency without a symbol here ends in its code.
    pub fn short(&self) -> String {
        let scale = 10_u64.pow(self.currency.exponent());
        self.with_symbol(&grouped((self.minor.unsigned_abs() + scale / 2) / scale))
    }

    /// `$60k` for whole thousands, as a chart's axis says them; anything else is [`short`].
    ///
    /// [`short`]: Self::short
    pub fn brief(&self) -> String {
        let thousand = 1000 * 10_i64.pow(self.currency.exponent());
        if self.minor == 0 || self.minor % thousand != 0 {
            return self.short();
        }
        let units = self.minor.unsigned_abs() / thousand.unsigned_abs();
        self.with_symbol(&format!("{}k", grouped(units)))
    }

    /// `$45.5k`, `$1.2M`: to a tenth of a thousand or a million, where there is little room; under
    /// a thousand it is [`short`].
    ///
    /// [`short`]: Self::short
    pub fn compact(&self) -> String {
        let minor = u128::from(self.minor.unsigned_abs());
        let thousand = 1000 * 10_u128.pow(self.currency.exponent());
        if minor < thousand {
            return self.short();
        }
        let tenths = |of: u128| (minor * 10 + of / 2) / of;
        let (tenths, letter) = match tenths(thousand) {
            thousands if thousands < 10_000 => (thousands, 'k'),
            _ => (tenths(thousand * 1000), 'M'),
        };
        let whole = grouped(u64::try_from(tenths / 10).unwrap_or(u64::MAX));
        self.with_symbol(&match tenths % 10 {
            0 => format!("{whole}{letter}"),
            tenth => format!("{whole}.{tenth}{letter}"),
        })
    }

    /// The amount to the last minor unit behind the currency's symbol: `$45.00`.
    pub fn exact(&self) -> String {
        let text = self.to_string();
        let amount = text
            .split_once(' ')
            .map_or(text.as_str(), |(amount, _)| amount);
        self.with_symbol(amount.trim_start_matches('-'))
    }

    /// `amount` with the sign and the symbol, else the code, of this money.
    fn with_symbol(&self, amount: &str) -> String {
        let sign = if self.minor < 0 { "-" } else { "" };
        let symbol = match self.currency.as_str() {
            "USD" => Some("$"),
            "EUR" => Some("€"),
            "GBP" => Some("£"),
            "JPY" => Some("¥"),
            "INR" => Some("₹"),
            _ => None,
        };
        match symbol {
            Some(symbol) => format!("{sign}{symbol}{amount}"),
            None => format!("{sign}{amount} {}", self.currency),
        }
    }
}

/// "1,250.00 USD": grouped whole units, then the minor digits.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let exponent = self.currency.exponent();
        let scale = 10_u64.pow(exponent);
        let magnitude = self.minor.unsigned_abs();
        let grouped = grouped(magnitude / scale);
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
    /// Cost in minor units per hour.
    pub per_hour: i64,
    /// What an hour is invoiced at, when the member has a bill rate.
    pub bill: Option<i64>,
    pub from: Day,
}

/// The default rate of `user` in force on `day`: the latest one started by then that is not for a
/// single project.
pub fn default_rate(user: UserId, day: Day, rates: &[Rate]) -> Option<&Rate> {
    rates
        .iter()
        .filter(|rate| rate.user == user && rate.project.is_none() && rate.from <= day)
        .max_by_key(|rate| rate.from)
}

/// What is left of an hour's `bill` after its `cost`, as a percent of the bill, rounded half away
/// from zero; `None` with no bill.
pub fn rate_margin(cost: i64, bill: i64) -> Option<i32> {
    if bill == 0 {
        return None;
    }
    // Round half away from zero: 405 tenths is 41 %, -405 is -41 %.
    let share = (i128::from(bill) - i128::from(cost)) * 200 / i128::from(bill);
    i32::try_from(i128::midpoint(share, share.signum())).ok()
}

/// Minutes someone logged on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub user: UserId,
    pub day: Day,
    pub minutes: u32,
    /// The part of `minutes` flagged billable.
    pub billable_minutes: u32,
}

/// What a project's logged time cost, and how much of it had no rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost {
    pub total: Money,
    pub unrated_minutes: u32,
}

/// The rate of `user` in force on `project` on `day`: the project's own rate first, else their
/// default.
pub fn project_rate(project: ProjectId, user: UserId, day: Day, rates: &[Rate]) -> Option<&Rate> {
    rates
        .iter()
        .filter(|r| r.user == user && r.project == Some(project) && r.from <= day)
        .max_by_key(|r| r.from)
        .or_else(|| default_rate(user, day, rates))
}

/// `entry`'s cost in minor units × 60, at the rate in force on its day; `None` when no rate
/// applies.
pub(crate) fn minute_units(project: ProjectId, entry: &Work, rates: &[Rate]) -> Option<i128> {
    let per_hour = project_rate(project, entry.user, entry.day, rates)?.per_hour;
    Some(i128::from(per_hour) * i128::from(entry.minutes))
}

/// What an hour of `entry` is invoiced at on its day, in minor units; `None` when no bill rate
/// applies.
pub fn bill_rate(project: ProjectId, entry: &Work, rates: &[Rate]) -> Option<i64> {
    project_rate(project, entry.user, entry.day, rates)?.bill
}

/// `entry`'s billable value in minor units × 60, at the bill rate in force on its day; `None`
/// when no bill rate applies.
fn bill_units(project: ProjectId, entry: &Work, rates: &[Rate]) -> Option<i128> {
    let per_hour = bill_rate(project, entry, rates)?;
    Some(i128::from(per_hour) * i128::from(entry.billable_minutes))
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

/// The budget a project is measured against, and what went of it: minor units, or minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Used {
    pub money: bool,
    pub spent: i64,
    pub budget: i64,
}

impl Used {
    /// To the nearest percent, past 100 too.
    pub fn percent(self) -> u32 {
        nearest_percent(self.spent, self.budget)
    }

    /// Whether more than the whole budget went, as the percent shows it.
    pub fn is_over(self) -> bool {
        self.percent() > 100
    }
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

    /// The money budget when set, else the hours budget; `None` with neither.
    pub fn used(&self) -> Option<Used> {
        let (hours, money) = self.budgets();
        let hours = hours.map(|budget| (false, self.minutes, budget));
        let money = money.map(|budget| (true, self.cost, budget));
        money.or(hours).map(|(money, spent, budget)| Used {
            money,
            spent,
            budget,
        })
    }

    /// Budget used to the nearest percent, as Home's project rows show it
    /// (`Dashboard.dc.html:200`): of the budget [`used`](Self::used) gives.
    pub fn budget_percent(&self) -> Option<u32> {
        self.used().map(Used::percent)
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

/// A typed amount for a budget, a fee or an expense: [`parse_money`], but more than nothing.
pub fn parse_spend(text: &str, currency: Currency) -> Result<Money, DomainError> {
    parse_money(text, currency).and_then(|money| {
        if money.minor() > 0 {
            Ok(money)
        } else {
            Err(DomainError::InvalidAmount)
        }
    })
}

/// What an hour of someone costs, as typed: nothing is a fine answer, over `RATE_MAX_MINOR` is not.
pub fn parse_cost_rate(text: &str, currency: Currency) -> Result<Money, DomainError> {
    parse_money(text, currency).and_then(|money| {
        if money.minor() <= RATE_MAX_MINOR {
            Ok(money)
        } else {
            Err(DomainError::InvalidAmount)
        }
    })
}

/// What an hour of someone is billed at, as typed. Nothing typed is no billed rate, so a billed
/// rate of zero is refused: it would bill the hours at nothing without saying so.
pub fn parse_bill_rate(text: &str, currency: Currency) -> Result<Option<Money>, DomainError> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    parse_cost_rate(text, currency).and_then(|money| {
        if money.minor() > 0 {
            Ok(Some(money))
        } else {
            Err(DomainError::InvalidAmount)
        }
    })
}

/// Longest expense category, in characters.
pub const EXPENSE_CATEGORY_MAX: usize = 40;
/// Longest expense note, in characters.
pub const EXPENSE_NOTE_MAX: usize = 200;

/// Whether an expense can be of `day`: it was paid today or before.
pub fn spent_on(day: Day, today: Day) -> bool {
    day <= today
}

/// How a project charges for its work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Billing {
    /// Nothing is invoiced for time.
    #[default]
    NonBillable,
    /// Time at the bill rate, plus billable expenses.
    TimeMaterials,
    /// One agreed fee, spread over the work, plus billable expenses.
    FixedFee,
}

/// One expense, as the formulas read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expense {
    pub amount: Money,
    pub billable: bool,
}

/// What expenses of these amounts, all in `currency`, come to.
pub fn expense_total(amounts: impl Iterator<Item = Money>, currency: Currency) -> Money {
    let total = amounts.fold(0_i64, |total, amount| total.saturating_add(amount.minor()));
    Money::new(total, currency)
}

/// One issue's part in a fixed fee's spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssueWork {
    /// Logged minutes: the weight.
    pub minutes: u32,
    pub done: bool,
}

/// Splits `total` over `weights` so the parts sum exactly to it, by largest remainder: each part
/// is its exact share rounded down, and the units left over go to the largest remainders (ties to
/// the earlier weight). Zero weights get nothing; if every weight is zero the first takes all.
pub fn spread(total: i64, weights: &[u32]) -> Vec<i64> {
    let sum: i128 = weights.iter().map(|w| i128::from(*w)).sum();
    let mut parts: Vec<i128> = Vec::with_capacity(weights.len());
    if weights.is_empty() {
        return Vec::new();
    }
    if sum == 0 {
        parts.resize(weights.len(), 0);
        parts[0] = i128::from(total);
        return parts
            .into_iter()
            // Bounded by `total`, so each part fits i64.
            .map(|p| i64::try_from(p).unwrap_or(0))
            .collect();
    }
    let total = i128::from(total);
    let mut remainders = Vec::with_capacity(weights.len());
    let mut given = 0_i128;
    for weight in weights {
        let exact = total * i128::from(*weight);
        let share = exact.div_euclid(sum);
        parts.push(share);
        remainders.push(exact.rem_euclid(sum));
        given += share;
    }
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by(|a, b| remainders[*b].cmp(&remainders[*a]).then(a.cmp(b)));
    for at in order {
        if given >= total {
            break;
        }
        parts[at] += 1;
        given += 1;
    }
    parts
        .into_iter()
        // Every part lies between 0 and `total` (or `total` and 0), so it fits i64.
        .map(|p| i64::try_from(p).unwrap_or(0))
        .collect()
}

/// A project's money to date: what it earned and what it cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profit {
    pub labor_cost: Money,
    pub expenses: Money,
    pub revenue: Money,
}

impl Profit {
    /// Labour plus expenses.
    pub fn total_cost(&self) -> Money {
        Money::new(
            self.labor_cost
                .minor()
                .saturating_add(self.expenses.minor()),
            self.labor_cost.currency(),
        )
    }

    pub fn profit(&self) -> Money {
        Money::new(
            self.revenue
                .minor()
                .saturating_sub(self.total_cost().minor()),
            self.revenue.currency(),
        )
    }

    /// Profit as a percent of revenue, rounded half away from zero; `None` with no revenue.
    pub fn margin_percent(&self) -> Option<i32> {
        rate_margin(self.total_cost().minor(), self.revenue.minor())
    }
}

/// What billable time is worth, and how much of it had no bill rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Billed {
    pub value: Money,
    pub unrated_minutes: u32,
}

/// Billable time at the bill rate in force on each day (the project's own rate first, else the
/// member's default), rounded half up once over the total.
pub fn billable_value(
    currency: Currency,
    project: ProjectId,
    entries: &[Work],
    rates: &[Rate],
) -> Billed {
    let mut units = 0_i128;
    let mut unrated_minutes = 0_u32;
    for entry in entries {
        if entry.billable_minutes == 0 {
            continue;
        }
        match bill_units(project, entry, rates) {
            Some(bill) => units = units.saturating_add(bill),
            None => unrated_minutes = unrated_minutes.saturating_add(entry.billable_minutes),
        }
    }
    Billed {
        value: Money::new(round_units(units), currency),
        unrated_minutes,
    }
}

/// A fixed fee's earned part: the fee spread over `issues` by logged minutes, counting only done
/// ones, so a finished project earns exactly the fee.
pub fn fee_revenue(fee: Money, issues: &[IssueWork]) -> Money {
    let weights: Vec<u32> = issues.iter().map(|issue| issue.minutes.max(1)).collect();
    let earned: i64 = issues
        .iter()
        .zip(spread(fee.minor(), &weights))
        .filter(|(issue, _)| issue.done)
        .map(|(_, part)| part)
        .fold(0_i64, i64::saturating_add);
    Money::new(earned, fee.currency())
}

/// Everything [`profitability`] reads: the parts the server works out from time and rates, and
/// what the app also has (expenses, issues, billing).
#[derive(Debug, Clone, Copy)]
pub struct ProfitInput<'a> {
    pub labor_cost: Money,
    /// Billable time at bill rates; unused for a fixed fee.
    pub time_revenue: Money,
    pub expenses: &'a [Expense],
    /// Every issue in the project: a fixed fee is spread over them.
    pub issues: &'a [IssueWork],
    pub billing: Billing,
    pub fee: Option<Money>,
}

/// A project's revenue and cost to date. Revenue is billable time at the bill rate, or a fixed
/// fee's earned part, plus billable expenses; cost is labour plus every expense.
pub fn profitability(currency: Currency, input: &ProfitInput<'_>) -> Profit {
    let expenses = expense_total(input.expenses.iter().map(|e| e.amount), currency);
    let billable = input.expenses.iter().filter(|e| e.billable);
    let billable = expense_total(billable.map(|e| e.amount), currency);
    let time = match (input.billing, input.fee) {
        (Billing::FixedFee, Some(fee)) => fee_revenue(fee, input.issues).minor(),
        (Billing::TimeMaterials, _) => input.time_revenue.minor(),
        _ => 0,
    };
    Profit {
        labor_cost: input.labor_cost,
        expenses,
        revenue: Money::new(time.saturating_add(billable.minor()), currency),
    }
}

/// What a project will end at, if it goes on as it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Forecast {
    pub cost: Money,
    pub revenue: Money,
}

impl Forecast {
    pub fn profit(&self) -> Money {
        Money::new(
            self.revenue.minor().saturating_sub(self.cost.minor()),
            self.revenue.currency(),
        )
    }
}

/// Projects cost and revenue at completion by progress (a percent): both divided by it once it
/// is at least 10 %, else as they are today. A fixed fee is known, so it forecasts itself.
pub fn forecast(profit: &Profit, progress: u32, fixed_fee: Option<Money>) -> Forecast {
    let scale = |amount: Money| {
        let minor = if progress >= 10 {
            i128::from(amount.minor()) * 100 / i128::from(progress)
        } else {
            i128::from(amount.minor())
        };
        Money::new(i64::try_from(minor).unwrap_or(i64::MAX), amount.currency())
    };
    Forecast {
        cost: scale(profit.total_cost()),
        revenue: fixed_fee.unwrap_or_else(|| scale(profit.revenue)),
    }
}

/// `part` of `whole` as the nearest whole percent, as headline figures show it ("58% of
/// $32,000"); 0 without a whole or below nothing, and past 100 when over.
pub fn nearest_percent(part: i64, whole: i64) -> u32 {
    if whole <= 0 || part <= 0 {
        return 0;
    }
    let percent = (i128::from(part) * 200 + i128::from(whole)) / (i128::from(whole) * 2);
    u32::try_from(percent).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
