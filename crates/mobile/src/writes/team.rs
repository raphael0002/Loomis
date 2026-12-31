//! Changing people's roles, teams and access, asking others to join, and the roles themselves.
use client::Model;
use domain::{
    Actor, Held, InvitationId, Permission, ROLE_NAME_MAX, ROLE_TEXT_MAX, Rights, RoleId, RoleKind,
    can_change_role, can_invite, can_invite_as, can_lead, can_manage_member, can_save_role,
    can_set_lead, finance_denied,
};
use protocol::{MemberRow, Op, RoleRow};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED};
use crate::{
    message::{Call, Grant},
    screens::View,
};

fn held(role: &RoleRow) -> Held {
    Held {
        kind: role.kind,
        rights: role.rights,
    }
}

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    let member = |user| model.member(user).ok_or(GONE);
    let invited = |id| {
        let waiting = model.invitations().into_iter().any(|row| row.id == id);
        waiting.then_some(id).ok_or(GONE)
    };
    let gives = |id| {
        let role = model.invitation(id).and_then(|row| model.role(row.role));
        role.is_some_and(|role| can_invite_as(&me, &held(role)))
    };
    let (may, op) = match call {
        Call::SetRole { user, role } => {
            let (now, new) = (model.held(member(user)?), model.role(role).ok_or(GONE)?);
            let may = can_change_role(&me, &now, &held(new), user);
            (may, Op::AssignRole { user, role })
        }
        Call::SetTeamLead { user, lead } => {
            let kind = |row: &MemberRow| model.held(row).kind;
            let theirs = kind(member(user)?);
            let may = match lead {
                Some(lead) => {
                    let row = member(lead)?;
                    can_lead(kind(row), row.status)
                        && can_set_lead(&me, (user, theirs), (lead, kind(row)))
                }
                // Taking someone out of a team shows nobody anything new.
                None => can_invite(&me),
            };
            (may, Op::SetLead { user, lead })
        }
        Call::SetFinance { user, on } => {
            let denied = finance_denied(&me, &model.held(member(user)?), user);
            (denied.is_none(), Op::SetFinanceAccess { user, on })
        }
        Call::SignOutMember { user } => {
            let may = can_manage_member(&me, &model.held(member(user)?), user);
            (may, Op::SignOutMember { user })
        }
        Call::ResetSecondStep { user } => (
            view.resets_step(member(user)?),
            Op::ResetSecondStep { user },
        ),
        Call::ResendInvitation { id } => {
            let id = invited(id)?;
            (gives(id), Op::ResendInvitation { id })
        }
        Call::CancelInvitation { id } => {
            let id = invited(id)?;
            let cancelled = true;
            (gives(id), Op::CancelInvitation { id, cancelled })
        }
        call @ Call::Invite { .. } => return invite(model, view, &me, call),
        _ => return Err(UNEXPECTED.into()),
    };
    if may {
        Ok(vec![op])
    } else {
        Err(NOT_ALLOWED.into())
    }
}

fn invite(model: &Model, view: &View, me: &Actor, call: Call) -> Result<Vec<Op>, String> {
    let Call::Invite {
        emails,
        role,
        projects,
    } = call
    else {
        return Err(UNEXPECTED.into());
    };
    let row = model.role(role).ok_or(GONE)?;
    if row.kind == RoleKind::Owner || !can_invite_as(me, &held(row)) {
        return Err(NOT_ALLOWED.into());
    }
    if emails.is_empty() {
        return Err("Add at least one email address.".into());
    }
    if let Some(wrong) = emails.iter().find_map(|email| view.address_error(email)) {
        return Err(wrong);
    }
    let everywhere = row.rights.level(Permission::SeeProjects) == domain::Level::All;
    let projects = if everywhere { Vec::new() } else { projects };
    if row.kind.guest() && projects.is_empty() {
        return Err("Choose at least one project for a guest.".into());
    }
    if !projects.iter().all(|&project| view.manages(project)) {
        return Err(NOT_ALLOWED.into());
    }
    let ops = emails.into_iter().map(|email| Op::Invite {
        id: InvitationId::from_uuid(Uuid::now_v7()),
        email,
        role,
        projects: projects.clone(),
    });
    Ok(ops.collect())
}

/// A role as it is to be, a new one when it starts from another.
pub(crate) fn save_role(model: &Model, call: Call) -> Result<(RoleId, Op), String> {
    let Call::SaveRole {
        id,
        copy_of,
        name,
        about,
        rights,
    } = call
    else {
        return Err(UNEXPECTED.into());
    };
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    let from = model.role(id.or(copy_of).ok_or(GONE)?).ok_or(GONE)?;
    let (kind, was) = if id.is_some() {
        (from.kind, from.rights)
    } else {
        (from.kind.copied(), Rights::default())
    };
    let new = rights
        .into_iter()
        .fold(was, |rights, Grant { permission, level }| {
            rights.with(permission, level)
        });
    if !can_save_role(&me.rights, kind, &was, &new) {
        return Err(NOT_ALLOWED.into());
    }
    let (name, about) = (name.trim(), about.trim());
    let mut others = model.roles().into_iter().filter(|role| Some(role.id) != id);
    let error = if !kind.custom() && (name != from.name || about != from.description) {
        Some("Only the roles you made can be named.")
    } else if name.is_empty() {
        Some("Give the role a name.")
    } else if name.chars().count() > ROLE_NAME_MAX {
        Some("Keep the name to 40 characters.")
    } else if about.chars().count() > ROLE_TEXT_MAX {
        Some("Keep the description to 160 characters.")
    } else if others.any(|role| role.name.to_lowercase() == name.to_lowercase()) {
        Some("Another role has this name.")
    } else {
        None
    };
    if let Some(error) = error {
        return Err(error.into());
    }
    let copy_of = copy_of.filter(|_| id.is_none());
    let id = id.unwrap_or_else(|| RoleId::from_uuid(Uuid::now_v7()));
    let op = Op::SaveRole {
        id,
        copy_of,
        name: name.to_owned(),
        description: about.to_owned(),
        rights: new,
        known: Some(Permission::COUNT),
    };
    Ok((id, op))
}
