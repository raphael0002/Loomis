//! The settings: this person's own, the workspace's, who may sign in, and what else posts there.
use client::Makers;
use domain::{Day, ProjectId, UserId, WebhookId};
use protocol::{AuditCount, AuditKind, Provider, Secret, WebhookKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Person, ProjectRef};

/// The calls of the settings, told apart by the same tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Setup {
    EditProfile {
        change: ProfileChange,
    },
    /// This person's own agreed week, as typed: "38" or "37h 30m".
    SetHours {
        text: String,
    },
    RenameWorkspace {
        name: String,
    },
    /// Replies with the names of all there are.
    TimeZones,
    SetTimeZone {
        name: String,
    },
    SetCurrency {
        code: String,
    },
    SetMakers {
        makers: Makers,
    },
    SetWorkWeek {
        /// Monday first.
        week: [bool; 7],
        day_minutes: u16,
    },
    /// Nobody works on this day, or without a name everyone does again.
    SetDayOff {
        day: Day,
        #[serde(default)]
        name: Option<String>,
    },
    SetSignIn {
        provider: Provider,
        on: bool,
    },
    /// After how many days without use people have to sign in again; never without one.
    SetIdle {
        #[serde(default)]
        days: Option<u16>,
    },
    /// How many days after they signed in people have to do so again; never without one.
    SetSessionDays {
        #[serde(default)]
        days: Option<u16>,
    },
    /// Lets in only addresses of the domains in `text`, split by commas or spaces; all of them
    /// without one.
    SetDomains {
        text: String,
    },
    AskSecondStep {
        on: bool,
    },
    /// Has everybody sign in again for this workspace, whoever asks for it too.
    SignEverybodyOut,
    /// Replies with this person's own `protocol::SecondStep`.
    SecondStep,
    /// Replies with a new `SecondStepSecret`, which counts from its first right code on.
    BeginSecondStep,
    /// Replies with `SecondStepCodes`: the first right code of all brings the spare ones.
    PassSecondStep {
        code: Secret,
    },
    EndSecondStep {
        code: Secret,
    },
    /// Ends this sign-in and shows where to sign in, which leads back to this workspace.
    SignInAgain,
    /// Makes a workspace and opens it.
    MakeWorkspace {
        name: String,
    },
    /// Where this person is signed in; replies with a list of `SignedInOn`.
    Devices,
    /// Signs this person out on another of their devices.
    EndDevice {
        id: Uuid,
    },
    /// Replies with `AuditLog`: the newest entries, or those older than `before`.
    Audit {
        #[serde(default)]
        kind: Option<AuditKind>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        before: Option<Uuid>,
        /// Only what this person did.
        #[serde(default)]
        person: Option<UserId>,
        /// Only what was done from this address.
        #[serde(default)]
        ip: Option<String>,
        /// Only entries from here on, and before the other, in milliseconds since 1970.
        #[serde(default)]
        from_ms: Option<i64>,
        #[serde(default)]
        until_ms: Option<i64>,
    },
    /// Posts a project's task updates to the channel behind an address.
    ConnectHook {
        project: ProjectId,
        kind: WebhookKind,
        url: String,
    },
    RemoveHook {
        id: WebhookId,
    },
    /// Reads the export at `path`; replies with `ImportSeen` and makes nothing yet.
    ReadImport {
        project: ProjectId,
        path: String,
        /// `domain::ImportFormat::name`; without one its columns tell.
        #[serde(default)]
        format: Option<String>,
    },
    /// Makes the tasks of the export at `path`; replies with what came of it, in words.
    Import {
        project: ProjectId,
        path: String,
        format: String,
    },
}

/// What an export would make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSeen {
    pub format: String,
    pub tasks: usize,
    /// The titles of the first few.
    pub first: Vec<String>,
    /// The statuses of the project that get some.
    pub lands: Vec<ImportLands>,
    /// "Row 3 has no title and will be left out."
    pub left_out: Option<String>,
    /// Why there is nothing to import.
    pub problem: Option<String>,
}

/// How many tasks go to the status with this name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportLands {
    pub name: String,
    pub tasks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ProfileChange {
    Name {
        value: String,
    },
    Title {
        value: String,
    },
    /// When the usual day starts and ends, in minutes after midnight; neither says nothing.
    Day {
        starts: Option<u16>,
        ends: Option<u16>,
    },
}

/// The settings that only some people have; the others are for everyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Offer {
    Workspace,
    Security,
    Audit,
    Connections,
    NewWorkspace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileData {
    pub name: String,
    /// What they do; empty when they have not said.
    pub title: String,
    pub email: String,
    /// The usual day, in minutes after midnight: both or neither.
    pub starts: Option<u16>,
    pub ends: Option<u16>,
    pub week_minutes: u16,
    pub can_set_week: bool,
    pub zone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceData {
    pub name: String,
    pub zone: String,
    /// Whether this person may change what is not said to be otherwise.
    pub can_run: bool,
    /// `None` for whoever sees no money.
    pub money: Option<MoneyIn>,
    /// `None` when the roles say something else.
    pub makers: Option<Makers>,
    pub can_set_makers: bool,
    /// Monday first.
    pub week: [bool; 7],
    pub day_minutes: u16,
    pub days_off: Vec<Off>,
    pub today: Day,
}

/// What the workspace counts money in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoneyIn {
    pub code: Option<String>,
    pub can_change: bool,
    /// Rates or budgets use it, and until they are gone it stays.
    pub in_use: bool,
}

/// A day off for everyone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Off {
    pub day: Day,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityData {
    pub ways: Vec<Way>,
    pub idle_days: Option<u16>,
    /// The days one can choose, besides never.
    pub idle_choices: Vec<u16>,
    pub session_days: Option<u16>,
    pub session_choices: Vec<u16>,
    /// The only domains whose addresses get in; none for all.
    pub domains: Vec<String>,
    /// Whether everybody needs a second step.
    pub second_step: bool,
}

/// A way to sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub provider: Provider,
    pub on: bool,
    /// No other one is on, so this one stays.
    pub last: bool,
}

/// Where task updates go besides here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionsData {
    /// Those this person can connect, by name.
    pub projects: Vec<ProjectRef>,
    pub hooks: Vec<Hook>,
}

/// A project that posts to a chat app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hook {
    pub id: WebhookId,
    pub project: ProjectRef,
    pub kind: WebhookKind,
    /// Of its address only this is shown: whoever has the rest can post there.
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedInOn {
    pub id: Uuid,
    /// Empty when the device gave no name.
    pub device: String,
    pub last_used_ms: i64,
    /// This phone.
    pub here: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLog {
    pub entries: Vec<Audited>,
    pub more: bool,
    /// How many of each kind there are; with the newest entries only.
    pub counts: Vec<AuditCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Audited {
    pub id: Uuid,
    pub at_ms: i64,
    pub by: Option<Person>,
    /// Whoever did it is not in the workspace any more; without them and `by` nobody was signed in.
    pub left: bool,
    pub what: String,
    pub kind: AuditKind,
    /// Empty when it was not done from a named device.
    pub device: String,
    /// "Loomis 0.4.0 on Windows"; empty when unknown.
    pub app: String,
    pub ip: Option<String>,
    /// What the person had signed in with.
    pub provider: Option<Provider>,
    pub session: Option<Uuid>,
}
