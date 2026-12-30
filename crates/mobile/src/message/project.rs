//! A project's name, lead, dates and people, for whoever looks after it.
use domain::{Day, Health, ProjectRole, UserId};
use serde::{Deserialize, Serialize};

use super::{Person, ProjectRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ProjectChange {
    Name {
        value: String,
    },
    Color {
        value: String,
    },
    /// They get the Lead role in it too.
    Lead {
        value: Option<UserId>,
    },
    /// Without one it is worked out from the dates.
    Health {
        value: Option<Health>,
    },
    Dates {
        start: Option<Day>,
        target: Option<Day>,
    },
    Archived {
        value: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "what a project is, not states"
)]
pub struct SettingsData {
    pub today: Day,
    pub project: ProjectRef,
    /// Only the people in it see it.
    pub private: bool,
    pub archived: bool,
    pub lead: Option<Person>,
    /// Who can be the lead, by name.
    pub leads: Vec<Person>,
    pub health: Option<Health>,
    /// A person set it; it is not worked out.
    pub health_set: bool,
    pub start: Option<Day>,
    pub target: Option<Day>,
    /// The people in it, in the order they joined.
    pub team: Vec<Teammate>,
    /// Everyone else who can be put in it, by name.
    pub others: Vec<Person>,
    pub can_manage: bool,
    /// Whether this person can bring tasks from another tracker into it.
    pub can_import: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Teammate {
    pub person: Person,
    pub role: ProjectRole,
    /// Guests cannot.
    pub can_lead: bool,
}
