//! A project's budget, what it paid for and how it bills, and what an hour of everyone costs. No
//! money is sent to anyone who may not see it: whoever only sets budgets gets the hours.
use domain::{Day, ExpenseId, RateId};
use protocol::Billing;
use serde::{Deserialize, Serialize};

use super::{Lasts, Person, ProjectRef};

/// An amount as people read it, and as they would type it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub shown: String,
    pub typed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetData {
    pub today: Day,
    pub project: ProjectRef,
    pub hours: Gauge,
    pub can_budget: bool,
    /// Beside the hours, for those who may see money.
    #[serde(flatten)]
    pub finance: Option<Finance>,
}

/// What a project costs and earns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finance {
    pub currency: String,
    pub money: Gauge,
    /// Time that no rate covers, so that its cost is missing.
    pub unrated: Option<String>,
    /// What it costs in the end if it goes on like this; `None` before any time.
    pub ending: Option<Ending>,
    pub gain: Option<Gain>,
    /// `None` for a way of billing that a newer Loomis has.
    pub billing: Option<Billing>,
    pub fee: Option<Amount>,
    /// Billable time without a billed rate, which earns nothing.
    pub unbilled: Option<String>,
    /// Newest first.
    pub expenses: Vec<Expense>,
    /// What they come to.
    pub spent: String,
    /// The categories used before, the most used first.
    pub categories: Vec<String>,
    /// Whose time costs something here, by name.
    pub rates: Vec<Rated>,
    /// Whether this person may change how it bills and what it paid for.
    pub can_spend: bool,
    pub can_rate: bool,
}

/// A budget and what went of it, in hours or in money.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gauge {
    pub used: String,
    pub budget: Option<Amount>,
    /// Past 100 too; 0 without a budget.
    pub percent: u32,
    pub strain: Strain,
    pub outlook: Option<Outlook>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Strain {
    Fine,
    /// It passed one of the budget's warning levels.
    Near,
    Over,
}

/// How long a budget lasts at the pace of the last four weeks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outlook {
    /// What goes in a week.
    pub pace: String,
    pub lasts: Lasts,
    /// The target date of the project, when the budget ends before it.
    pub before: Option<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ending {
    pub cost: String,
    /// What stays of the budget, or is missing in it; `None` without one.
    pub left: Option<String>,
    pub over: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gain {
    pub profit: String,
    pub loss: bool,
    /// Percent of what came in; `None` before anything did.
    pub margin: Option<i32>,
    pub revenue: String,
    /// Hours and expenses together.
    pub cost: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expense {
    pub id: ExpenseId,
    pub day: Day,
    pub amount: Amount,
    pub category: String,
    pub note: String,
    pub billable: bool,
}

/// Someone and the rate their time counts at in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rated {
    pub person: Person,
    pub rate: Option<HourRate>,
}

/// What an hour of someone costs and is billed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HourRate {
    pub id: RateId,
    /// Where it counts; `None` for every project without its own.
    pub project: Option<ProjectRef>,
    pub cost: Amount,
    pub bill: Option<Amount>,
    /// What stays of a billed hour, in percent; below 0 it loses money.
    pub margin: Option<i32>,
    pub from: Day,
}

/// What an hour of everyone costs: for those who set it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatesData {
    pub today: Day,
    pub currency: String,
    /// By name.
    pub people: Vec<Earner>,
    /// The projects a rate can be for.
    pub projects: Vec<ProjectRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earner {
    pub person: Person,
    /// The one that counts today where a project has none of its own.
    pub now: Option<HourRate>,
    /// Every one so far: those for every project first, the newest first.
    pub rates: Vec<HourRate>,
}

/// How a project bills from now on; `fee` as it was typed, for a fixed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Billed {
    pub billing: Billing,
    #[serde(default)]
    pub fee: String,
}
