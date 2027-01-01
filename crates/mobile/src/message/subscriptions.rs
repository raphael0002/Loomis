//! What a project pays for again and again. Only who may see money gets any of it.
use domain::{CadenceUnit, Day, Renewal, SubscriptionId, SubscriptionKind, SubscriptionState};
use serde::{Deserialize, Serialize};

use super::{Amount, Person, ProjectRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionsData {
    pub today: Day,
    pub project: ProjectRef,
    /// What a new price is in.
    pub currency: String,
    /// What the active ones come to, one for each currency.
    pub costs: Vec<Cost>,
    /// The day of the next renewal, a late one too.
    pub next: Option<Day>,
    /// How many are active.
    pub active: usize,
    /// The next to renew first within each group, the archived ones last.
    pub subscriptions: Vec<Paid>,
    /// Who can look after one, by name.
    pub people: Vec<Person>,
    pub can_change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    pub month: String,
    pub year: String,
    /// What each kind is of it, the dearest first.
    pub kinds: Vec<KindCost>,
}

/// What the active ones of a kind cost together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindCost {
    pub kind: SubscriptionKind,
    /// A month of them, in minor units, for a chart.
    pub month: i64,
    pub shown: String,
}

/// Where a subscription stands, in the order the page lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Due {
    Late,
    /// Within 30 days.
    Soon,
    Later,
    /// Paused or cancelled.
    Stopped,
    Archived,
}

impl From<Renewal> for Due {
    fn from(renewal: Renewal) -> Self {
        match renewal {
            Renewal::Late => Self::Late,
            Renewal::Soon => Self::Soon,
            Renewal::Later => Self::Later,
            Renewal::Stopped => Self::Stopped,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paid {
    pub id: SubscriptionId,
    pub name: String,
    pub provider: String,
    pub kind: SubscriptionKind,
    pub price: Amount,
    /// What it comes to in a month.
    pub month: String,
    /// "Yearly", "Every 3 months".
    pub rhythm: String,
    pub every: u16,
    pub unit: CadenceUnit,
    pub started: Option<Day>,
    pub next: Day,
    /// It renews without anybody paying by hand.
    pub auto: bool,
    pub state: SubscriptionState,
    pub due: Due,
    /// Whether a renewal can be recorded: not for one priced in a currency the workspace left.
    pub renewable: bool,
    pub url: String,
    pub note: String,
    pub person: Option<Person>,
}

/// A subscription as someone typed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionDraft {
    pub name: String,
    #[serde(default)]
    pub provider: String,
    pub kind: SubscriptionKind,
    pub amount: String,
    pub every: u16,
    pub unit: CadenceUnit,
    #[serde(default)]
    pub started: Option<Day>,
    pub next: Day,
    pub auto: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub person: Option<domain::UserId>,
}

/// The renewal a reminder is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenewalRef {
    pub subscription: SubscriptionId,
    pub project: ProjectRef,
    pub name: String,
    pub day: Day,
}
