//! Who is in the workspace, the roles they hold, and who is asked to join.
use domain::{InvitationId, Level, Permission, ProjectRole, RoleId};
use serde::{Deserialize, Serialize};

use super::{Person, ProjectRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleData {
    /// By name.
    pub members: Vec<Member>,
    pub suspended: Vec<Member>,
    /// Those nobody answered yet, the last to expire first.
    pub invitations: Vec<Invited>,
    /// What an invitation can hold; `None` for someone who may not invite.
    pub inviting: Option<Inviting>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub person: Person,
    pub me: bool,
    /// Empty for whoever may not see it.
    pub email: String,
    pub title: String,
    pub role: String,
    /// Their role sees every project.
    pub everywhere: bool,
    /// How many they are in.
    pub projects: usize,
    pub lead: Option<Person>,
    /// Whether they see money. `None` for whoever looks after neither people nor roles.
    pub finance: Option<bool>,
    pub banned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invited {
    pub id: InvitationId,
    pub email: String,
    pub role: String,
    /// `None` when they asked for it through the invite link.
    pub by: Option<Person>,
    pub expires_ms: i64,
    /// Whoever is signed in may give its role, and so send it again or cancel it.
    pub can_change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inviting {
    pub roles: Vec<RoleOffer>,
    /// The one most people get.
    pub usual: RoleId,
    /// The name of the one the invite link gives.
    pub by_link: String,
    /// Those they can be put in, by name.
    pub projects: Vec<ProjectRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleOffer {
    pub id: RoleId,
    pub name: String,
    pub about: String,
    pub guest: bool,
    /// It sees every project.
    pub everywhere: bool,
}

/// Someone, and what this person can change about them; a list is empty when they cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberData {
    pub member: Member,
    pub role: Option<RoleId>,
    pub roles: Vec<RoleOffer>,
    pub leads: Vec<Person>,
    /// Their projects, and those they can be put in, by name.
    pub projects: Vec<InProject>,
    /// Why finance access cannot be given or taken.
    pub finance_fixed: Option<String>,
    pub suspended: bool,
    /// They can be signed out, and let back in.
    pub can_manage: bool,
    /// Their second step can be taken away, for a lost phone.
    pub can_reset_step: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InProject {
    pub project: ProjectRef,
    pub role: Option<ProjectRole>,
    pub can_change: bool,
    /// They may be made its lead.
    pub can_lead: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolesData {
    pub roles: Vec<Role>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a yes or no for each thing the page asks"
)]
pub struct Role {
    pub id: RoleId,
    pub name: String,
    pub about: String,
    pub guest: bool,
    /// Made here, so its name can change too.
    pub custom: bool,
    pub rights: Vec<Right>,
    /// Who has it, by name.
    pub holders: Vec<Person>,
    pub can_edit: bool,
    /// A new role can start from it.
    pub can_copy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Right {
    pub permission: Permission,
    pub level: Level,
    /// What this person can set it to, in this role or in one that starts from it.
    pub levels: Vec<Level>,
    /// No guest ever has it.
    pub not_for_guests: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub permission: Permission,
    pub level: Level,
}

/// The addresses in what somebody typed or pasted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addressed {
    pub emails: Vec<String>,
    /// Why some of them cannot be invited.
    pub wrong: Vec<String>,
    /// Those that are not of this person's company.
    pub outside: Vec<String>,
}
