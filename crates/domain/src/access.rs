//! What a role allows: one level for each permission (PLATFORM "Roles, permissions and
//! invitations"). `permission.rs` turns these into yes or no.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::WorkspaceRole;

/// How far a permission reaches, least first. For projects `Team` means the ones a person
/// belongs to; for people, the ones they lead. A plain yes is `All`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Level {
    #[default]
    No,
    Own,
    Team,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Permission {
    SeeProjects,
    EditTasks,
    /// Changing dates and links on the timeline.
    PlanTimeline,
    CreateProjects,
    SeeTime,
    ApproveTime,
    SeePeople,
    SeeBudgets,
    /// Rates, costs, expenses and profit.
    SeeRates,
    ManageBilling,
    PostPublicly,
    CreateChannels,
    ManageMembers,
    ManageRoles,
    ReadAudit,
    /// Writing to everyone in a channel at once.
    TellEveryone,
    /// Ringing people about a call.
    CallPeople,
    /// Showing a screen or a camera in a call.
    ShareScreen,
    /// Muting, moving and disconnecting others in the calls of every channel they read.
    ModerateCalls,
    /// Timing people out, banning them from channels and deleting what others wrote.
    ModeratePeople,
    /// A permission from a newer version; it grants nothing here.
    #[serde(other)]
    Unknown,
}

impl Permission {
    pub const COUNT: usize = 20;
    pub const ALL: [Self; Self::COUNT] = [
        Self::SeeProjects,
        Self::EditTasks,
        Self::PlanTimeline,
        Self::CreateProjects,
        Self::SeeTime,
        Self::ApproveTime,
        Self::SeePeople,
        Self::SeeBudgets,
        Self::SeeRates,
        Self::ManageBilling,
        Self::PostPublicly,
        Self::CreateChannels,
        Self::ManageMembers,
        Self::ManageRoles,
        Self::ReadAudit,
        Self::TellEveryone,
        Self::CallPeople,
        Self::ShareScreen,
        Self::ModerateCalls,
        Self::ModeratePeople,
    ];
    /// What an app knows that does not say: the permissions of version 0.2.
    pub const FIRST: usize = 15;

    /// The levels it can have, least first.
    pub const fn levels(self) -> &'static [Level] {
        use Level::{All, No, Own, Team};
        match self {
            Self::SeeProjects | Self::ApproveTime => &[No, Team, All],
            Self::EditTasks | Self::SeeTime | Self::SeePeople => &[No, Own, Team, All],
            Self::PlanTimeline
            | Self::CreateProjects
            | Self::SeeBudgets
            | Self::SeeRates
            | Self::ManageBilling
            | Self::PostPublicly
            | Self::CreateChannels
            | Self::ManageMembers
            | Self::ManageRoles
            | Self::ReadAudit
            | Self::TellEveryone
            | Self::CallPeople
            | Self::ShareScreen
            | Self::ModerateCalls
            | Self::ModeratePeople => &[No, All],
            Self::Unknown => &[No],
        }
    }

    /// Planning, money, other people's data, calling and moderating them, and running the
    /// workspace: never a guest's, whatever the role.
    pub const fn never_for_guests(self) -> bool {
        matches!(
            self,
            Self::PlanTimeline
                | Self::SeeTime
                | Self::ApproveTime
                | Self::SeePeople
                | Self::SeeBudgets
                | Self::SeeRates
                | Self::ManageBilling
                | Self::ManageMembers
                | Self::ManageRoles
                | Self::ReadAudit
                | Self::TellEveryone
                | Self::CallPeople
                | Self::ModerateCalls
                | Self::ModeratePeople
        )
    }
}

/// A role's level for every permission; stored and sent as a map, where one missing is `No`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    from = "BTreeMap<Permission, Level>",
    into = "BTreeMap<Permission, Level>"
)]
pub struct Rights([Level; Permission::COUNT]);

impl Rights {
    pub fn level(&self, permission: Permission) -> Level {
        self.0.get(permission as usize).copied().unwrap_or_default()
    }

    pub fn has(&self, permission: Permission) -> bool {
        self.level(permission) != Level::No
    }

    /// Sets `permission`, or leaves it when it cannot have that level.
    #[must_use]
    pub fn with(mut self, permission: Permission, level: Level) -> Self {
        if permission.levels().contains(&level)
            && let Some(slot) = self.0.get_mut(permission as usize)
        {
            *slot = level;
        }
        self
    }

    /// These levels as an app means them that knows the first `known` permissions: the others stay
    /// as they are in `old`.
    #[must_use]
    pub fn as_known(self, known: usize, old: &Self) -> Self {
        Permission::ALL
            .into_iter()
            .skip(known)
            .fold(self, |rights, permission| {
                rights.with(permission, old.level(permission))
            })
    }

    /// Every permission with its level, in `Permission::ALL` order.
    pub fn grants(&self) -> impl Iterator<Item = (Permission, Level)> {
        Permission::ALL.into_iter().zip(self.0)
    }

    /// Whether every level here is one `other` has too: nobody gives what they do not have.
    pub fn within(&self, other: &Self) -> bool {
        self.0
            .iter()
            .zip(&other.0)
            .all(|(mine, theirs)| mine <= theirs)
    }

    /// What a person in a role of `kind` with these levels really has: owners have everything,
    /// guests never get what is not for guests, and `finance` adds budgets and rates to the rest.
    #[must_use]
    pub fn held(self, kind: RoleKind, finance: bool) -> Self {
        if kind == RoleKind::Owner {
            return RoleKind::Owner.rights();
        }
        if kind.guest() {
            return self.for_guests();
        }
        if finance {
            return self
                .with(Permission::SeeBudgets, Level::All)
                .with(Permission::SeeRates, Level::All);
        }
        self
    }

    fn for_guests(self) -> Self {
        Permission::ALL
            .into_iter()
            .filter(|permission| permission.never_for_guests())
            .fold(self, |rights, permission| {
                rights.with(permission, Level::No)
            })
    }
}

impl From<BTreeMap<Permission, Level>> for Rights {
    fn from(levels: BTreeMap<Permission, Level>) -> Self {
        levels.into_iter().collect()
    }
}

impl From<Rights> for BTreeMap<Permission, Level> {
    fn from(rights: Rights) -> Self {
        rights.grants().collect()
    }
}

impl FromIterator<(Permission, Level)> for Rights {
    fn from_iter<I: IntoIterator<Item = (Permission, Level)>>(grants: I) -> Self {
        grants
            .into_iter()
            .fold(Self::default(), |rights, (permission, level)| {
                rights.with(permission, level)
            })
    }
}

/// The five roles every workspace has, and the ones its admins make by copying one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoleKind {
    Owner,
    Admin,
    TeamLead,
    Member,
    Guest,
    Custom,
    /// Made from Guest: it stays out of money, people and the workspace.
    CustomGuest,
}

impl RoleKind {
    pub const BUILT_IN: [Self; 5] = [
        Self::Owner,
        Self::Admin,
        Self::TeamLead,
        Self::Member,
        Self::Guest,
    ];

    pub const fn guest(self) -> bool {
        matches!(self, Self::Guest | Self::CustomGuest)
    }

    pub const fn custom(self) -> bool {
        matches!(self, Self::Custom | Self::CustomGuest)
    }

    /// The kind of a role copied from this one.
    #[must_use]
    pub const fn copied(self) -> Self {
        if self.guest() {
            Self::CustomGuest
        } else {
            Self::Custom
        }
    }

    /// The role older apps know this one as: never more than it is.
    pub const fn base(self) -> WorkspaceRole {
        match self {
            Self::Owner => WorkspaceRole::Owner,
            Self::Admin => WorkspaceRole::Admin,
            Self::TeamLead | Self::Member | Self::Custom => WorkspaceRole::Member,
            Self::Guest | Self::CustomGuest => WorkspaceRole::Guest,
        }
    }

    /// The built-in role a member without a role of their own has.
    pub const fn of(base: WorkspaceRole) -> Self {
        match base {
            WorkspaceRole::Owner => Self::Owner,
            WorkspaceRole::Admin => Self::Admin,
            WorkspaceRole::Member => Self::Member,
            WorkspaceRole::Guest => Self::Guest,
        }
    }

    /// The levels a built-in role starts with; a custom one starts as a copy.
    pub fn rights(self) -> Rights {
        use Level::{All, No, Own, Team};
        Rights(match self {
            Self::Owner => [All; Permission::COUNT],
            Self::Admin => {
                return Self::Owner.rights().with(Permission::ManageBilling, No);
            }
            Self::TeamLead => [
                Team, Team, All, All, Team, Team, Team, No, No, No, All, All, No, No, No, All, All,
                All, All, No,
            ],
            Self::Member => [
                Team, Team, All, No, Own, No, Own, No, No, No, All, All, No, No, No, No, All, All,
                No, No,
            ],
            Self::Guest => [
                Team, Own, No, No, No, No, No, No, No, No, No, No, No, No, No, No, No, No, No, No,
            ],
            Self::Custom | Self::CustomGuest => [No; Permission::COUNT],
        })
    }
}

/// Longest role name and description kept.
pub const ROLE_NAME_MAX: usize = 40;
pub const ROLE_TEXT_MAX: usize = 160;

/// Whether a role may be saved with `rights` by someone with `own`: the owner role never changes,
/// a guest role never gets what is not for guests, and nobody gives or takes what they do not have.
pub fn can_save_role(own: &Rights, kind: RoleKind, old: &Rights, new: &Rights) -> bool {
    own.has(Permission::ManageRoles)
        && kind != RoleKind::Owner
        && (!kind.guest() || new.for_guests() == *new)
        && old.within(own)
        && new.within(own)
}

#[cfg(test)]
mod tests;
