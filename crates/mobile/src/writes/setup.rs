//! Changing the settings: this person's own, the workspace's, who may sign in, and what else
//! posts there.
use client::{Model, random_secret, time_zones};
use domain::{
    Actor, Currency, JOB_TITLE_MAX, NAME_MAX, WEEK_MINUTES_MAX, WORKSPACE_NAME_MAX, WebhookId,
    can_keep_only, can_run_workspace, check_work_week, day_off_name, hook_url, job_title,
    member_name, parse_hours, valid_idle_days, valid_usual_day, workspace_name,
};
use protocol::{Op, Secret, WorkspaceRow};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, sentence};
use crate::{
    message::{ProfileChange, Setup},
    screens::{View, known_hook, may_set_currency, may_set_own_week},
};

/// The writes of a call that needs no server; none when nothing would change.
pub(crate) fn setup_ops(model: &Model, call: Setup) -> Result<Vec<Op>, String> {
    let me = model.actor(None).ok_or(NOT_ALLOWED)?;
    match call {
        Setup::EditProfile { change } => Ok(vec![profile(model, change)?]),
        Setup::SetHours { text } => Ok(vec![hours(model, &text)?]),
        Setup::SetCurrency { code } => currency(model, &me, &code),
        Setup::SetMakers { makers } if model.may_set_makers() => Ok(model.set_makers(makers)),
        call @ (Setup::ConnectHook { .. } | Setup::RemoveHook { .. }) => {
            Ok(vec![hook(model, call)?])
        }
        call if can_run_workspace(&me) => run(model, call),
        _ => Err(NOT_ALLOWED.into()),
    }
}

/// Only what `change` names is another, though the write holds it all.
fn profile(model: &Model, change: ProfileChange) -> Result<Op, String> {
    let row = model.member(model.me()).ok_or(GONE)?;
    let (mut name, mut title) = (row.name.clone(), row.title.clone());
    let (mut starts, mut ends) = (row.starts, row.ends);
    match change {
        ProfileChange::Name { value } => {
            let new = member_name(&value)
                .map_err(|_| format!("A name is 1 to {NAME_MAX} characters."))?;
            new.clone_into(&mut name);
        }
        ProfileChange::Title { value } => job_title(&value)
            .map_err(|_| format!("A job title is up to {JOB_TITLE_MAX} characters."))?
            .clone_into(&mut title),
        ProfileChange::Day {
            starts: from,
            ends: to,
        } => {
            if !valid_usual_day(from, to) {
                return Err("A day cannot end when it starts.".into());
            }
            (starts, ends) = (from, to);
        }
    }
    Ok(Op::SetProfile {
        name,
        title,
        starts,
        ends,
    })
}

fn hours(model: &Model, text: &str) -> Result<Op, String> {
    if !may_set_own_week(model) {
        return Err(NOT_ALLOWED.into());
    }
    let minutes = parse_hours(text)
        .ok()
        .and_then(|all| u16::try_from(all).ok());
    let minutes = minutes
        .filter(|minutes| *minutes <= WEEK_MINUTES_MAX)
        .ok_or("Type the hours of a week, such as 38 or 37h 30m.")?;
    Ok(Op::SetWeekHours {
        user: model.me(),
        minutes,
    })
}

fn currency(model: &Model, me: &Actor, code: &str) -> Result<Vec<Op>, String> {
    if !may_set_currency(me) {
        return Err(NOT_ALLOWED.into());
    }
    let code: Currency = (code.trim().to_uppercase().parse())
        .map_err(|_| "Type a three-letter currency code such as EUR.")?;
    if model.currency() == Some(code) {
        return Ok(Vec::new());
    }
    if model.currency_in_use() {
        return Err(
            "The currency changes only while no rate or money budget uses it. Remove those first."
                .into(),
        );
    }
    Ok(vec![Op::SetCurrency {
        code: code.to_string(),
    }])
}

fn hook(model: &Model, call: Setup) -> Result<Op, String> {
    let view = View::new(model);
    match call {
        Setup::ConnectHook { project, kind, url } => {
            if !view.manages(project) || !known_hook(kind) {
                return Err(NOT_ALLOWED.into());
            }
            let url = hook_url(&url).map_err(|_| {
                "Paste the full address. It has to start with https://, as task titles are sent to \
                 it."
            })?;
            if model.webhooks(project).iter().any(|hook| hook.url == url) {
                let name = &model.project(project).ok_or(GONE)?.name;
                return Err(format!("{name} sends its updates to this address already."));
            }
            let secret = random_secret()
                .map_err(|_| "Loomis could not make a signing secret. Try again.")?;
            Ok(Op::ConnectWebhook {
                id: WebhookId::from_uuid(Uuid::now_v7()),
                project,
                kind,
                url: url.to_owned(),
                secret: Secret::new(secret),
            })
        }
        Setup::RemoveHook { id } => {
            let row = model.webhook(id).filter(|row| !row.archived).ok_or(GONE)?;
            if !view.manages(row.project) {
                return Err(NOT_ALLOWED.into());
            }
            Ok(Op::ArchiveWebhook { id, archived: true })
        }
        _ => Err(UNEXPECTED.into()),
    }
}

/// What whoever runs the workspace can change.
fn run(model: &Model, call: Setup) -> Result<Vec<Op>, String> {
    let row = model.workspace().ok_or(GONE)?;
    let op = match call {
        Setup::RenameWorkspace { name } => Op::RenameWorkspace {
            name: checked_name(&name)?.to_owned(),
        },
        Setup::SetTimeZone { name } => {
            if model.time_zone() == name {
                return Ok(Vec::new());
            }
            if !time_zones().contains(&name) {
                return Err(UNEXPECTED.into());
            }
            Op::SetTimeZone { name }
        }
        Setup::SetWorkWeek { week, day_minutes } => {
            check_work_week(week, day_minutes).map_err(|_| "A week needs a working day.")?;
            Op::SetWorkWeek { week, day_minutes }
        }
        Setup::SetDayOff { day, name } => {
            let off = model.calendar().days_off.iter().any(|off| off.day == day);
            let name = match name {
                Some(_) if off => return Err("That day is off already.".into()),
                Some(name) => Some(day_off_name(&name).map_err(sentence)?.to_owned()),
                None if !off => return Err(GONE.into()),
                None => None,
            };
            Op::SetDayOff {
                day: day.checked().map_err(sentence)?,
                name,
            }
        }
        call @ (Setup::SetSignIn { .. } | Setup::SetIdle { .. }) => security(row, &call)?,
        _ => return Err(NOT_ALLOWED.into()),
    };
    Ok(vec![op])
}

/// The write holds both rules, so the one that stays is read from `row`.
fn security(row: &WorkspaceRow, call: &Setup) -> Result<Op, String> {
    let (mut idle_days, mut providers) = (row.idle_days, row.providers.clone());
    match *call {
        Setup::SetSignIn { provider, on } => {
            providers.retain(|way| *way != provider);
            if on {
                providers.push(provider);
            }
            if !can_keep_only(&providers, None) {
                return Err("Keep at least one way to sign in.".into());
            }
        }
        Setup::SetIdle { days } if valid_idle_days(days) => idle_days = days,
        _ => return Err(UNEXPECTED.into()),
    }
    Ok(Op::SetSecurity {
        idle_days,
        providers,
    })
}

/// `name` as a workspace can be called.
pub(crate) fn checked_name(name: &str) -> Result<&str, String> {
    workspace_name(name)
        .map_err(|_| format!("A workspace name is 1 to {WORKSPACE_NAME_MAX} characters."))
}
