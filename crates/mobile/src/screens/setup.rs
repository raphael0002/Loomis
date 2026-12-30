//! The settings: this person's own, the workspace's, who may sign in, and what else posts there.
use client::{Model, hook_host};
use domain::{
    Action, Actor, IDLE_DAYS, Permission, SESSION_DAYS, Target, Visibility, WorkspaceRole, allowed,
    can, can_create_workspace, can_keep_only, can_run_workspace, can_set_week_hours,
};
use protocol::{AuditPage, Provider, WebhookKind};

use super::{View, project_ref};
use crate::message::{
    AuditLog, Audited, ConnectionsData, Hook, MoneyIn, Off, Offer, ProfileData, ProjectRef,
    SecurityData, Way, WorkspaceData,
};

const PROVIDERS: [Provider; 3] = [Provider::Google, Provider::Microsoft, Provider::GitHub];

/// Whether `actor` may say what money is counted in.
pub(crate) fn may_set_currency(actor: &Actor) -> bool {
    let target = Target {
        visibility: Visibility::Private,
        assignee: None,
    };
    can(actor, Action::ManageRates, &target)
}

pub(crate) fn may_set_own_week(model: &Model) -> bool {
    let me = model.me();
    (model.actor(None).zip(model.member(me)))
        .is_some_and(|(actor, row)| can_set_week_hours(&actor, &model.held(row), me))
}

/// What a project can post to.
pub(crate) const fn known_hook(kind: WebhookKind) -> bool {
    matches!(kind, WebhookKind::Slack | WebhookKind::Teams)
}

impl View<'_> {
    /// The settings this person has, with `roles` in the workspaces they are known to be in.
    pub(crate) fn offers(&self, roles: &[WorkspaceRole]) -> Vec<Offer> {
        let me = self.model.actor(None);
        let may = |rule: fn(&Actor) -> bool| me.as_ref().is_some_and(rule);
        [
            (Offer::Workspace, may(sees_workspace)),
            (Offer::Security, may(can_run_workspace)),
            (Offer::Audit, may(|me| allowed(me, Permission::ReadAudit))),
            (Offer::Connections, !self.connectable().is_empty()),
            // Until the server lists the workspaces, it decides.
            (
                Offer::NewWorkspace,
                roles.is_empty() || can_create_workspace(roles),
            ),
        ]
        .into_iter()
        .filter_map(|(offer, may)| may.then_some(offer))
        .collect()
    }

    pub(super) fn profile(&self) -> Option<ProfileData> {
        let row = self.model.member(self.model.me())?;
        Some(ProfileData {
            name: row.name.clone(),
            title: row.title.clone(),
            email: row.email.clone(),
            starts: row.starts,
            ends: row.ends,
            week_minutes: row.week_minutes,
            can_set_week: may_set_own_week(self.model),
            zone: self.model.time_zone().to_owned(),
        })
    }

    pub(super) fn workspace(&self) -> Option<WorkspaceData> {
        let me = self.model.actor(None).filter(sees_workspace)?;
        let calendar = self.model.calendar();
        let days_off = calendar.days_off.iter().map(|off| Off {
            day: off.day,
            name: off.name.clone(),
        });
        Some(WorkspaceData {
            name: self.model.workspace()?.name.clone(),
            zone: self.model.time_zone().to_owned(),
            can_run: can_run_workspace(&me),
            money: self.model.finance().then(|| MoneyIn {
                code: self.model.currency().map(|code| code.to_string()),
                can_change: may_set_currency(&me),
                in_use: self.model.currency_in_use(),
            }),
            makers: self.model.project_makers(),
            can_set_makers: self.model.may_set_makers(),
            week: calendar.week,
            day_minutes: calendar.day_minutes,
            days_off: days_off.collect(),
            today: self.today,
        })
    }

    pub(super) fn security(&self) -> Option<SecurityData> {
        self.model.actor(None).filter(can_run_workspace)?;
        let row = self.model.workspace()?;
        let ways = PROVIDERS.map(|provider| {
            let others = row.providers.iter().filter(|way| **way != provider);
            let others: Vec<_> = others.collect();
            let on = row.providers.contains(&provider);
            Way {
                provider,
                on,
                last: on && !can_keep_only(&others, None),
            }
        });
        Some(SecurityData {
            ways: ways.into(),
            idle_days: row.idle_days,
            idle_choices: IDLE_DAYS.into(),
            session_days: row.session_days,
            session_choices: SESSION_DAYS.into(),
            domains: row.email_domains.clone(),
            second_step: row.second_step,
        })
    }

    /// The projects this person can connect, by name.
    fn connectable(&self) -> Vec<ProjectRef> {
        let live = self.live().into_iter();
        let mut projects: Vec<_> = live
            .filter(|row| self.manages(row.id))
            .map(project_ref)
            .collect();
        projects.sort_by_cached_key(|project| (project.name.to_lowercase(), project.id));
        projects
    }

    pub(super) fn connections(&self) -> Option<ConnectionsData> {
        let projects = self.connectable();
        if projects.is_empty() {
            return None;
        }
        let hooks = projects.iter().flat_map(|project| {
            let hooks = self.model.webhooks(project.id).into_iter();
            hooks.filter(|hook| known_hook(hook.kind)).map(|hook| Hook {
                id: hook.id,
                project: project.clone(),
                kind: hook.kind,
                host: hook_host(&hook.url).to_owned(),
            })
        });
        Some(ConnectionsData {
            hooks: hooks.collect(),
            projects,
        })
    }

    pub(crate) fn audit_log(&self, page: AuditPage) -> AuditLog {
        let entries = page.entries.into_iter().map(|entry| {
            let by = entry.actor.and_then(|user| self.person(user));
            Audited {
                id: entry.id,
                at_ms: entry.at_ms,
                left: entry.actor.is_some() && by.is_none(),
                by,
                kind: entry.kind,
                app: entry.app_text(),
                what: entry.what,
                device: entry.device,
                ip: entry.ip,
                provider: entry.provider,
                session: entry.session,
            }
        });
        AuditLog {
            entries: entries.collect(),
            more: page.more,
            counts: page.counts,
        }
    }
}

/// Whether there is anything on the workspace's page that `actor` can change.
fn sees_workspace(actor: &Actor) -> bool {
    can_run_workspace(actor) || allowed(actor, Permission::ManageRoles) || may_set_currency(actor)
}
