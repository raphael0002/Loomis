//! Settings' Members: everyone, the invitations still waiting and who is suspended, with the menus
//! that change a person's role, projects, team lead and access.
use domain::{
    FinanceDenied, Held, InvitationId, Level, MembershipStatus, Permission, ProjectId, ProjectRole,
    RoleId, UserId, can_change_role, can_invite, can_invite_as, can_lead, can_manage_member,
    can_reset_second_step, can_set_lead, can_set_project_role, finance_denied,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Div, FontWeight, Role, SharedString, Stateful,
    Window, component::input::Input, div, prelude::*, transparent_black,
};
use protocol::{InvitationRow, MemberRow, Op};
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        menu::{self, Mark, Side, Text},
        planning::moment,
        project_header::avatar_slots,
    },
    Open, Section, WALK,
    forms::Step,
    kit, link, menu_rows, people_count, project_role_label, with_menu,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    spots, theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The table's columns after the person.
const ROLE: f32 = 150.;
const PROJECTS: f32 = 150.;
const FINANCE: f32 = 100.;
const LAST: f32 = 128.;
const MORE: f32 = 44.;
/// What the table needs, with the columns only managers see and without; in less room a person's
/// values stand under their name.
const WIDE: [f32; 2] = [820., 560.];

const PICK_FIRST: &str = "Pick someone first: J and K move through the list.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Listed {
    Active,
    Invited,
    Suspended,
}

impl Listed {
    pub(super) const ALL: [Self; 3] = [Self::Active, Self::Invited, Self::Suspended];

    const fn look(self) -> (&'static str, &'static str) {
        match self {
            Self::Active => ("members-active", "Active"),
            Self::Invited => ("members-invited", "Invited"),
            Self::Suspended => ("members-suspended", "Suspended"),
        }
    }
}

/// One line of the table.
struct Line {
    who: Who,
    name: String,
    /// The email, or who sent the invitation.
    sub: String,
    role: String,
    /// "All projects", the one project's name or "3 projects".
    projects: String,
    /// `None` for an invitation: there is no one to give it to yet.
    finance: Option<bool>,
    /// The team lead, when the invitation runs out, or "Suspended".
    last: String,
    expired: bool,
}

#[derive(Clone, Copy)]
enum Who {
    Member(UserId),
    Invitation(InvitationId),
}

impl Who {
    const fn id(self) -> Uuid {
        match self {
            Self::Member(user) => user.as_uuid(),
            Self::Invitation(id) => id.as_uuid(),
        }
    }
}

/// A project someone may be in, with their role there.
struct Seat {
    project: ProjectId,
    name: String,
    colour: String,
    role: Option<ProjectRole>,
}

/// What a menu at a row's end does.
#[derive(Clone, Copy)]
enum Act {
    SeeWork(UserId),
    CopyEmail(UserId),
    SignOut(UserId),
    ResetStep(UserId),
    Moderate(Step, UserId),
    EndTimeOut(UserId),
    LetIn(UserId),
    Resend(InvitationId),
    CopyInvitation(InvitationId),
    Cancel(InvitationId),
}

impl Line {
    /// What a screen reader says for the row, and what tests look for.
    fn label(&self) -> String {
        let mut label = format!("{}, {}, {}", self.name, self.sub, self.role);
        label = format!("{label}, {}", self.projects);
        if self.finance == Some(true) {
            label.push_str(", finance access");
        }
        format!("{label}, {}", self.last)
    }

    fn matches(&self, query: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(query);
        has(&self.name) || has(&self.sub) || has(&self.role)
    }
}

/// "All projects", the one project's name or "3 projects".
fn project_text(names: &[&str], all: bool) -> String {
    match names {
        _ if all => "All projects".to_owned(),
        [] => "No projects".to_owned(),
        [name] => (*name).to_owned(),
        several => format!("{} projects", several.len()),
    }
}

/// When an invitation runs out, counted in days from now, and whether it has.
fn expires(at: i64, now: i64) -> (String, bool) {
    let text = match (at - now).div_euclid(DAY_MS) {
        _ if at <= now => return ("Expired".to_owned(), true),
        0 => "Expires today".to_owned(),
        1 => "In 1 day".to_owned(),
        days => format!("In {days} days"),
    };
    (text, false)
}

fn member_line(model: &client::Model, member: &MemberRow) -> Line {
    let held = model.held(member);
    let all = held.rights.level(Permission::SeeProjects) == Level::All;
    let names: Vec<&str> = model
        .projects()
        .filter(|project| !project.archived)
        .filter(|project| model.project_role(project.id, member.user).is_some())
        .map(|project| project.name.as_str())
        .collect();
    let lead = member.lead.and_then(|lead| model.member(lead));
    Line {
        who: Who::Member(member.user),
        name: member.name.clone(),
        sub: member.email.clone(),
        role: model
            .role_of(member)
            .map_or_else(String::new, |role| role.name.clone()),
        projects: project_text(&names, all),
        finance: Some(member.finance && !held.kind.guest()),
        last: if member.status == MembershipStatus::Archived {
            let mut bans = model.workspace_bans().into_iter();
            let ban = bans.find(|ban| ban.user == member.user);
            match ban {
                Some(ban) if ban.reason.is_empty() => "Banned".to_owned(),
                Some(ban) => format!("Banned · {}", ban.reason),
                None => "Suspended".to_owned(),
            }
        } else if let Some(until) = model.time_out(member.user).and_then(|row| row.until_ms) {
            format!("Timed out until {}", moment(until))
        } else {
            lead.map_or_else(|| "No team lead".to_owned(), |lead| lead.name.clone())
        },
        expired: false,
    }
}

fn invitation_line(model: &client::Model, row: &InvitationRow, now: i64) -> Line {
    let role = model.role(row.role);
    let all = role.is_some_and(|role| role.rights.level(Permission::SeeProjects) == Level::All);
    let names: Vec<&str> = row
        .projects
        .iter()
        .filter_map(|id| Some(model.project(*id)?.name.as_str()))
        .collect();
    let by = row.by.and_then(|by| model.member(by));
    let (last, expired) = expires(row.expires_ms, now);
    Line {
        who: Who::Invitation(row.id),
        name: row.email.clone(),
        sub: by.map_or_else(
            || "Asked through the invite link".to_owned(),
            |by| format!("Invited by {}", by.name),
        ),
        role: role.map_or_else(String::new, |role| role.name.clone()),
        projects: project_text(&names, all),
        finance: None,
        last,
        expired,
    }
}

/// The lines of one list: members by their role, then by name.
fn lines(model: &client::Model, listed: Listed) -> Vec<Line> {
    let status = match listed {
        Listed::Active => MembershipStatus::Active,
        Listed::Suspended => MembershipStatus::Archived,
        Listed::Invited => {
            let now = jiff::Timestamp::now().as_millisecond();
            let waiting = model.invitations().into_iter();
            return waiting
                .map(|row| invitation_line(model, row, now))
                .collect();
        }
    };
    let roles: Vec<RoleId> = model.roles().iter().map(|role| role.id).collect();
    let mut members: Vec<&MemberRow> = model.members().filter(|m| m.status == status).collect();
    members.sort_by_cached_key(|member| {
        let role = model.role_of(member).map(|role| role.id);
        let place = role.and_then(|role| roles.iter().position(|at| *at == role));
        (place.unwrap_or(roles.len()), member.name.to_lowercase())
    });
    members
        .into_iter()
        .map(|member| member_line(model, member))
        .collect()
}

/// Finding people and moving through them.
impl Workspace {
    /// The lines on screen now.
    fn people_lines(&self, cx: &App) -> Vec<Line> {
        let Some(people) = &self.people else {
            return Vec::new();
        };
        let query = people.find.read(cx).value().trim().to_lowercase();
        let mut lines = lines(&self.engine.model(), people.listed);
        lines.retain(|line| line.matches(&query));
        lines
    }

    pub(super) fn focus_first_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.people_lines(cx).first() {
            Some(first) => self.focus_line(first.who.id(), window, cx),
            None => {
                if let Some(people) = &self.people {
                    people.focus.focus(window, cx);
                }
            }
        }
    }

    fn focus_line(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(people) = &mut self.people {
            people
                .rows
                .entry(id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .focus(window, cx);
        }
    }

    /// The row that has the keyboard, on itself or on one of its controls.
    fn person_in_focus(&self, window: &Window, cx: &App) -> Option<Uuid> {
        let rows = &self.people.as_ref()?.rows;
        rows.iter()
            .find(|(_, focus)| focus.contains_focused(window, cx))
            .map(|(id, _)| *id)
    }

    pub(super) fn focused_member(&self, window: &Window, cx: &App) -> Option<UserId> {
        let user = UserId::from_uuid(self.person_in_focus(window, cx)?);
        self.engine.model().member(user).map(|member| member.user)
    }

    /// J/K and ↑/↓ on Members.
    pub(in super::super) fn step_person(
        &mut self,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let listed = |people: &super::People| people.section == Section::Members;
        if !self.people.as_ref().is_some_and(listed) {
            return;
        }
        let shown = self.people_lines(cx);
        let at = self
            .person_in_focus(window, cx)
            .and_then(|id| shown.iter().position(|line| line.who.id() == id));
        let next = at.map_or(0, |at| {
            at.saturating_add_signed(rows)
                .min(shown.len().saturating_sub(1))
        });
        if let Some(line) = shown.get(next) {
            self.focus_line(line.who.id(), window, cx);
        }
    }

    /// Shows the list `listed`, all of it, with the row of `id` focused.
    pub(super) fn show_person(
        &mut self,
        listed: Listed,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(people) = &mut self.people {
            people.section = Section::Members;
            people.listed = listed;
            let find = people.find.clone();
            find.update(cx, |find, cx| find.set_value("", window, cx));
        }
        self.focus_line(id, window, cx);
        cx.notify();
    }

    /// The row of `user` in Settings.
    pub(in crate::views) fn show_member(
        &mut self,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_person(Listed::Active, user.as_uuid(), window, cx);
    }

    pub(in crate::views) fn person_name(&self, user: UserId) -> String {
        let model = self.engine.model();
        model
            .member(user)
            .map_or_else(String::new, |member| member.name.clone())
    }
}

/// Roles, projects, team leads and finance access.
impl Workspace {
    /// The roles I may give `user`, each with whether it is theirs; empty when I may not change it.
    fn offered_roles(&self, user: UserId) -> Vec<(RoleId, String, String, bool)> {
        let model = self.engine.model();
        let (Some(actor), Some(member)) = (model.actor(None), model.member(user)) else {
            return Vec::new();
        };
        let held = model.held(member);
        let current = model.role_of(member).map(|role| role.id);
        let offered = model.roles().into_iter().filter(|role| {
            let new = domain::Held {
                kind: role.kind,
                rights: role.rights,
            };
            can_change_role(&actor, &held, &new, user)
        });
        offered
            .map(|role| {
                let on = Some(role.id) == current;
                (role.id, role.name.clone(), role.description.clone(), on)
            })
            .collect()
    }

    fn open_roles(&mut self, user: UserId, window: &mut Window, cx: &mut Context<Self>) {
        let offered = self.offered_roles(user);
        if offered.is_empty() {
            let own = self.engine.model().me() == user;
            return self.show_toast(
                if own {
                    "You can't change your own role."
                } else {
                    "Your role can't change theirs."
                },
                cx,
            );
        }
        let at = offered.iter().position(|(.., on)| *on).unwrap_or(0);
        self.open_people_menu(Open::Role(user), (offered.len(), at), window, cx);
    }

    /// R: the focused member's role.
    pub(super) fn pick_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.focused_member(window, cx) {
            Some(user) => self.open_roles(user, window, cx),
            None => self.show_toast(PICK_FIRST, cx),
        }
    }

    /// Asks before giving `user` the role `role`, with Undo.
    pub(super) fn give_role(
        &mut self,
        user: UserId,
        role: RoleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let named = {
            let model = self.engine.model();
            let changes = model
                .member(user)
                .filter(|member| model.role_of(member).map(|role| role.id) != Some(role));
            changes
                .zip(model.role(role))
                .map(|(member, role)| (member.name.clone(), role.name.clone()))
        };
        let Some((name, role_name)) = named else {
            return;
        };
        let question = Question {
            title: format!("Change {name}’s role to {role_name}?"),
            text: "What they can see and do changes straight away.".to_owned(),
            verb: "Change role",
            icon: Icon::NavRoles,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![Op::AssignRole { user, role }], cx) {
                this.show_undo(format!("{name} is now {role_name}"), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// The projects I may add `user` to or take them out of.
    fn offered_projects(&self, user: UserId) -> Vec<Seat> {
        let model = self.engine.model();
        let Some(member) = model.member(user) else {
            return Vec::new();
        };
        let kind = model.held(member).kind;
        let mut seats: Vec<Seat> = model
            .projects()
            .filter(|project| !project.archived)
            .filter(|project| {
                model.actor(Some(project.id)).is_some_and(|actor| {
                    can_set_project_role(&actor, kind, Some(ProjectRole::Member))
                })
            })
            .map(|project| Seat {
                project: project.id,
                name: project.name.clone(),
                colour: project.color.clone(),
                role: model.project_role(project.id, user),
            })
            .collect();
        seats.sort_by_cached_key(|seat| seat.name.to_lowercase());
        seats
    }

    fn toggle_seat(
        &mut self,
        user: UserId,
        seat: &Seat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let role = seat.role.is_none().then_some(ProjectRole::Member);
        let op = Op::SetProjectRole {
            project: seat.project,
            user,
            role,
        };
        if role.is_none() {
            self.close_people_popup(window, cx);
            return self.ask_out(user, &seat.name, op, window, cx);
        }
        let name = self.person_name(user);
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("{name} joined {}", seat.name), step, cx);
        }
    }

    /// Who may lead `user`'s team, by name, after nobody; empty when I may not set it.
    fn offered_leads(&self, user: UserId) -> Vec<(Option<UserId>, String, bool)> {
        let model = self.engine.model();
        let (Some(actor), Some(member)) = (model.actor(None), model.member(user)) else {
            return Vec::new();
        };
        let kind = model.held(member).kind;
        let mut leads: Vec<_> = model
            .members()
            .filter(|lead| {
                let theirs = model.held(lead).kind;
                can_lead(theirs, lead.status)
                    && can_set_lead(&actor, (user, kind), (lead.user, theirs))
            })
            .map(|lead| {
                let on = member.lead == Some(lead.user);
                (Some(lead.user), lead.name.clone(), on)
            })
            .collect();
        if !leads.is_empty() {
            leads.sort_by_cached_key(|(_, name, _)| name.to_lowercase());
            let none = (None, "No team lead".to_owned(), member.lead.is_none());
            leads.insert(0, none);
        }
        leads
    }

    fn set_team_lead(&mut self, user: UserId, lead: Option<UserId>, cx: &mut Context<Self>) {
        let name = self.person_name(user);
        if let Some(step) = self.edit(vec![Op::SetLead { user, lead }], cx) {
            let done = match lead {
                Some(lead) => format!("{} now leads {name}", self.person_name(lead)),
                None => format!("{name} has no team lead"),
            };
            self.show_undo(done, step, cx);
        }
    }

    /// F: gives or takes the focused member's finance access, with Undo.
    pub(super) fn toggle_finance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.focused_member(window, cx) {
            Some(user) => self.switch_finance(user, cx),
            None => self.show_toast(PICK_FIRST, cx),
        }
    }

    fn switch_finance(&mut self, user: UserId, cx: &mut Context<Self>) {
        let (name, on, denied, role) = {
            let model = self.engine.model();
            let (Some(actor), Some(member)) = (model.actor(None), model.member(user)) else {
                return;
            };
            let role = model.role_of(member).map(|role| role.name.clone());
            let denied = finance_denied(&actor, &model.held(member), user);
            (member.name.clone(), !member.finance, denied, role)
        };
        if let Some(denied) = denied {
            let why = match denied {
                FinanceDenied::NotFinanceAdmin => {
                    "Only admins with finance access give or take it.".to_owned()
                }
                FinanceDenied::Own => "You can't change your own finance access.".to_owned(),
                FinanceDenied::Guest => "Guests can never see money.".to_owned(),
                FinanceDenied::Always => format!(
                    "The {} role always has finance access.",
                    role.unwrap_or_default()
                ),
            };
            return self.show_toast(why, cx);
        }
        if let Some(step) = self.edit(vec![Op::SetFinanceAccess { user, on }], cx) {
            let done = if on {
                format!("{name} can now see budgets and rates")
            } else {
                format!("{name} can no longer see money")
            };
            self.show_undo(done, step, cx);
        }
    }
}

/// Suspending people, and what the menu at a row's end does.
impl Workspace {
    fn may_manage_person(&self, user: UserId) -> bool {
        let model = self.engine.model();
        (model.actor(None).zip(model.member(user)))
            .is_some_and(|(actor, member)| can_manage_member(&actor, &model.held(member), user))
    }

    /// Only where the workspace asks for one, and nobody their own: that takes a code.
    fn may_reset_step(&self, user: UserId) -> bool {
        let model = self.engine.model();
        let asked = model.workspace().is_some_and(|row| row.second_step);
        (model.actor(None))
            .is_some_and(|actor| can_reset_second_step(&actor, user == model.me(), asked, false))
    }

    fn is_suspended(&self, user: UserId) -> bool {
        let model = self.engine.model();
        model
            .member(user)
            .is_some_and(|member| member.status == MembershipStatus::Archived)
    }

    /// Shift+Delete: asks before suspending the focused member, or lets one back in.
    pub(super) fn toggle_suspended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_member(window, cx) else {
            return self.show_toast(PICK_FIRST, cx);
        };
        if !self.may_manage_person(user) {
            let own = self.engine.model().me() == user;
            return self.show_toast(
                if own {
                    "You can't suspend yourself."
                } else {
                    "Your role can't suspend them."
                },
                cx,
            );
        }
        if self.is_suspended(user) {
            self.let_back_in(user, cx);
        } else {
            self.open_moderation(Step::Suspend, user, window, cx);
        }
    }

    /// Whoever was banned comes back by lifting the ban.
    fn let_back_in(&mut self, user: UserId, cx: &mut Context<Self>) {
        let step = if self.is_banned(user) {
            Step::BanFromWorkspace
        } else {
            Step::Suspend
        };
        self.lift(step, user, cx);
    }

    fn is_banned(&self, user: UserId) -> bool {
        let model = self.engine.model();
        model.workspace_bans().iter().any(|ban| ban.user == user)
    }

    /// Shift+C: a message to send the person whose invitation has the keyboard.
    pub(super) fn copy_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self
            .person_in_focus(window, cx)
            .map(InvitationId::from_uuid);
        let known = id.filter(|id| self.engine.model().invitation(*id).is_some());
        match known {
            Some(id) => self.copy_invitation(id, cx),
            None => self.show_toast("Pick an invitation first, under Invited.", cx),
        }
    }

    fn copy_invitation(&mut self, id: InvitationId, cx: &mut Context<Self>) {
        let model = self.engine.model();
        let email = model.invitation(id).map(|row| row.email.clone());
        drop(model);
        if let Some(email) = email {
            let text = format!(
                "You're invited to {} on Loomis. Install Loomis and sign in with {email}.",
                self.title
            );
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.show_toast("Invitation copied", cx);
        }
    }

    /// Runs what was picked in a person's or an invitation's menu.
    fn run_more(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people_popup(window, cx);
        match act {
            Act::SeeWork(user) => self.open_work(Some(user), window, cx),
            Act::CopyEmail(user) => {
                let model = self.engine.model();
                let email = model.member(user).map(|member| member.email.clone());
                drop(model);
                if let Some(email) = email {
                    cx.write_to_clipboard(ClipboardItem::new_string(email));
                    self.show_toast("Email address copied", cx);
                }
            }
            Act::SignOut(user) => {
                let name = self.person_name(user);
                let question = Question {
                    title: format!("Sign {name} out?"),
                    text: "Every device they use has to sign in to this workspace again. Scripts \
                           that use their API tokens for it stop working for good."
                        .to_owned(),
                    verb: "Sign out",
                    icon: Icon::LogOut,
                };
                let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    if this.send(vec![Op::SignOutMember { user }], cx) {
                        this.show_toast(format!("{name} is signed out"), cx);
                    }
                };
                confirm::ask(question, yes, window, cx);
            }
            Act::ResetStep(user) => {
                let name = self.person_name(user);
                let question = Question {
                    title: format!("Reset the second step of {name}?"),
                    text: "For a lost phone. It signs them out everywhere and ends their API \
                           keys. Be sure that it is really them who ask: their next sign-in alone \
                           lets them set up a new one."
                        .to_owned(),
                    verb: "Reset",
                    icon: Icon::Lock,
                };
                let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    if this.send(vec![Op::ResetSecondStep { user }], cx) {
                        this.show_toast(format!("{name} can set it up again"), cx);
                    }
                };
                confirm::ask(question, yes, window, cx);
            }
            Act::Moderate(step, user) => self.open_moderation(step, user, window, cx),
            Act::EndTimeOut(user) => self.lift(Step::TimeOut, user, cx),
            Act::LetIn(user) => self.let_back_in(user, cx),
            Act::Resend(id) => {
                if self.send(vec![Op::ResendInvitation { id }], cx) {
                    self.show_toast("Sent again. It lasts another 7 days", cx);
                }
            }
            Act::CopyInvitation(id) => self.copy_invitation(id, cx),
            Act::Cancel(id) => {
                let email = (self.engine.model().invitation(id))
                    .map_or_else(String::new, |row| row.email.clone());
                let question = Question {
                    title: "Cancel this invitation?".to_owned(),
                    text: format!("The link mailed to {email} stops working."),
                    verb: "Cancel invitation",
                    icon: Icon::Suspend,
                };
                let op = Op::CancelInvitation {
                    id,
                    cancelled: true,
                };
                let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    if let Some(step) = this.edit(vec![op], cx) {
                        this.show_undo("Invitation cancelled", step, cx);
                    }
                };
                confirm::ask(question, yes, window, cx);
            }
        }
    }

    /// Whoever may give the role of an invitation may send it again or cancel it.
    fn may_change_invitation(&self, id: InvitationId) -> bool {
        let model = self.engine.model();
        let role = model.invitation(id).and_then(|row| model.role(row.role));
        (model.actor(None).zip(role)).is_some_and(|(me, role)| {
            let held = Held {
                kind: role.kind,
                rights: role.rights,
            };
            can_invite_as(&me, &held)
        })
    }

    /// What the menu at a row's end offers.
    fn more_of(&self, who: Who) -> Vec<(Act, &'static str, Icon)> {
        let user = match who {
            Who::Member(user) => user,
            Who::Invitation(id) => {
                let copy = (Act::CopyInvitation(id), "Copy invitation", Icon::Copy);
                if !self.may_change_invitation(id) {
                    return vec![copy];
                }
                return vec![
                    (Act::Resend(id), "Send again", Icon::Export),
                    copy,
                    (Act::Cancel(id), "Cancel invitation", Icon::Trash),
                ];
            }
        };
        let mut more = Vec::new();
        if self.sees_work_of(user) {
            more.push((Act::SeeWork(user), "See their work", Icon::NavMembers));
        }
        more.push((Act::CopyEmail(user), "Copy email address", Icon::Copy));
        let manages = self.may_manage_person(user);
        if self.is_suspended(user) {
            if manages {
                let back = if self.is_banned(user) {
                    "Lift the ban"
                } else {
                    "Let them back in"
                };
                more.push((Act::LetIn(user), back, Icon::Check));
            }
            return more;
        }
        let offer = |step: Step| {
            let (name, icon) = step.offer();
            (Act::Moderate(step, user), name, icon)
        };
        let (powers, quiet) = {
            let model = self.engine.model();
            (model.powers(None, user), model.time_out(user).is_some())
        };
        if powers.time_out && quiet {
            more.push((Act::EndTimeOut(user), "End the time out", Icon::Check));
        } else if powers.time_out {
            more.push(offer(Step::TimeOut));
        }
        if manages {
            more.push((Act::SignOut(user), "Sign out", Icon::LogOut));
            if self.may_reset_step(user) {
                more.push((Act::ResetStep(user), "Reset second step", Icon::Lock));
            }
            more.push(offer(Step::Suspend));
        }
        if powers.ban_workspace {
            more.push(offer(Step::BanFromWorkspace));
        }
        more
    }
}

/// The Members section.
pub(super) fn render(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let shown = this.people_lines(cx);
    let (manages, counts, slots) = {
        let model = this.engine.model();
        let manages = model.actor(None).is_some_and(|actor| can_invite(&actor));
        let counts = Listed::ALL.map(|listed| lines(&model, listed).len());
        (manages, counts, avatar_slots(&model))
    };
    let people = this.people.as_mut()?;
    for line in &shown {
        people
            .rows
            .entry(line.who.id())
            .or_insert_with(|| cx.focus_handle().tab_stop(true));
    }
    let listed = people.listed;
    let waiting = match counts[1] {
        0 => String::new(),
        1 => ", 1 invitation waiting".to_owned(),
        count => format!(", {count} invitations waiting"),
    };
    let line = format!("{}{waiting}", people_count(counts[0]));
    let invite = manages.then(|| {
        let start = Workspace::start_invite;
        kit::primary("people-invite", "Invite people", &page, start, cx)
            .child(ui::icon(Icon::PlusThin, 15., page.onpri))
            .child("Invite people")
            .into_any_element()
    });
    let section = kit::section("Members", line, invite, p).child(toolbar(
        this,
        (listed, counts),
        manages,
        p,
        cx,
    )?);
    let invite_link = link::card(this, p, cx);
    if shown.is_empty() {
        let empty = empty_text(this, listed, &page, cx);
        return Some(
            section
                .child(kit::card(&page).child(empty))
                .children(invite_link),
        );
    }
    let wide = this.section_width(window) >= WIDE[usize::from(!manages)];
    let rows: Vec<AnyElement> = shown
        .iter()
        .filter_map(|line| {
            let slot = match line.who {
                Who::Member(user) => slots.get(&user).copied(),
                Who::Invitation(_) => None,
            };
            row(this, line, (slot, manages, wide), p, window, cx)
        })
        .collect();
    let last = match listed {
        Listed::Active => "Team lead",
        Listed::Invited => "Expires",
        Listed::Suspended => "Status",
    };
    let head = kit::table_head(&page).child(kit::wide().child("Person"));
    let head = head.when(wide, |head| {
        head.child(kit::column(ROLE).child("Role"))
            .when(manages, |head| {
                head.child(kit::column(PROJECTS).child("Projects"))
                    .child(kit::column(FINANCE).child("Finance"))
            })
            .child(kit::column(LAST).child(last))
            .child(kit::column(MORE))
    });
    let width = if wide {
        WIDE[usize::from(!manages)]
    } else {
        0.
    };
    let table = kit::table("people", "Members", width, head, rows, &page);
    Some(section.child(table).children(invite_link))
}

/// What an empty list says.
fn empty_text(this: &Workspace, listed: Listed, page: &PageColors, cx: &App) -> Stateful<Div> {
    let finding = (this.people.as_ref())
        .is_some_and(|people| !people.find.read(cx).value().trim().is_empty());
    let line = match listed {
        _ if finding => "Try another name, email address or role.",
        Listed::Active => "Invite people to work with you.",
        Listed::Invited => "Invitations waiting for an answer appear in this list.",
        Listed::Suspended => "People you suspend appear in this list.",
    };
    let title = if finding {
        "Nobody found"
    } else {
        "Nobody here"
    };
    kit::nothing(title, line, page)
}

/// The three lists, for people who manage them, and the search.
fn toolbar(
    this: &Workspace,
    (listed, counts): (Listed, [usize; 3]),
    manages: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let people = this.people.as_ref()?;
    let tabs = Listed::ALL.into_iter().zip(counts).zip(&people.listed_tabs);
    let tabs = tabs.map(|((at, count), focus)| {
        let (id, name) = at.look();
        segmented::tab(id.into(), name, at == listed, focus, Size::Large, p.mode)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(people) = &mut this.people {
                    people.listed = at;
                }
                cx.notify();
            }))
            .child(name)
            .when(count > 0, |tab| {
                tab.child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(count.to_string()),
                )
            })
    });
    let tabs =
        segmented::track("members-listed", "Members shown", Size::Large, p.mode).children(tabs);
    let find = kit::field_box(&page)
        .w(px(220.))
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            Input::new(&people.find)
                .aria_label("Find a person")
                .appearance(false)
                .p_0()
                .text_size(px(13.5)),
        );
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .when(manages, |bar| bar.child(tabs))
            .child(div().flex_1())
            .child(find),
    )
}

/// One line: the person, then what may be changed about them.
fn row(
    this: &Workspace,
    line: &Line,
    (slot, manages, wide): (Option<ui::Face>, bool, bool),
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let id = line.who.id();
    let focus = this.people.as_ref()?.rows.get(&id)?;
    let row = kit::paged(p, |page| {
        let hov = page.row_hov;
        let inner = div()
            .id(SharedString::from(format!("member-{id}")))
            .debug_selector(move || format!("member-{id}"))
            .role(Role::ListItem)
            .aria_label(line.label())
            .track_focus(focus)
            .child(spots::spot(Some(focus)))
            .px(px(15.))
            .text_size(px(13.5))
            .border_1()
            .border_color(transparent_black())
            .hover(move |row| row.bg(hov))
            .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_line(id, window, cx);
                if matches!(event, ClickEvent::Keyboard(_)) {
                    this.pick_role(window, cx);
                }
            }));
        let who = kit::wide().child(person(line, slot, p));
        let role = role_cell(this, line, page, window, cx);
        let projects = manages.then(|| projects_cell(this, line, page, window, cx));
        let finance = manages
            .then(|| finance_cell(this, line, page, cx))
            .flatten();
        let last = last_cell(this, line, page, window, cx);
        let more = kit::column(MORE)
            .justify_end()
            .child(more_cell(this, line, page, window, cx));
        // The rule is its own box, as the row's border is its focus ring.
        let ruled = div().border_t_1().border_color(page.b1);
        if wide {
            let cells = inner
                .size_full()
                .flex()
                .items_center()
                .child(who)
                .child(kit::column(ROLE).child(role))
                .when(manages, |row| {
                    row.child(kit::column(PROJECTS).children(projects))
                        .child(kit::column(FINANCE).children(finance))
                })
                .child(kit::column(LAST).child(last))
                .child(more);
            return ruled.h(px(60.)).child(cells);
        }
        let finance = finance.map(|switch| {
            let name = div().text_color(page.mu).child("Finance");
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(name)
                .child(switch)
        });
        // In line with the name, past the face.
        let values = div()
            .pt(px(6.))
            .pl(px(45.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(24.))
            .gap_y(px(4.))
            .child(role)
            .children(projects)
            .children(finance)
            .child(last);
        ruled.child(
            inner
                .py(px(10.))
                .child(div().flex().items_center().child(who).child(more))
                .child(values),
        )
    });
    Some(row.into_any_element())
}

/// The avatar, or the dashed ring of someone who has not joined, with two lines of text.
fn person(line: &Line, slot: Option<ui::Face>, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let face = match line.who {
        Who::Member(_) => ui::avatar(&line.name, slot, 34., p),
        Who::Invitation(_) => div()
            .size(px(34.))
            .flex_none()
            .rounded_full()
            .border_1()
            .border_dashed()
            .border_color(page.b4)
            .flex()
            .items_center()
            .justify_center()
            .child(ui::icon(Icon::User, 15., page.mu)),
    };
    let text = |size: f32| div().truncate().text_size(px(size));
    div()
        .min_w_0()
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(face)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    text(13.5)
                        .font_weight(FontWeight::MEDIUM)
                        .child(line.name.clone()),
                )
                .child(text(12.5).text_color(page.mu).child(line.sub.clone())),
        )
}

/// The role, with a menu when I may change it.
fn role_cell(
    this: &Workspace,
    line: &Line,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let name: SharedString = line.role.clone().into();
    let offered = match line.who {
        Who::Member(user) => Some((user, this.offered_roles(user))),
        Who::Invitation(_) => None,
    };
    let Some((user, offered)) = offered.filter(|(_, offered)| !offered.is_empty()) else {
        return div().truncate().child(name);
    };
    let label = format!("Role of {}, {name}. Change", line.name);
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_roles(user, window, cx);
    };
    let button = kit::cell_button(format!("role-{user}"), label, page, open, cx)
        .max_w(px(ROLE - 4.))
        .child(div().min_w_0().truncate().child(name))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu2));
    let title = format!("Role of {}", line.name);
    with_menu(
        this,
        (Open::Role(user), Side::Left),
        button,
        window,
        cx,
        |rows, cx| {
            let items = offered.into_iter().zip(rows);
            let items: Vec<_> = items
                .map(|((role, name, about, on), focus)| {
                    let id = format!("role-menu-{name}");
                    let text = Text {
                        name,
                        sub: Some(about),
                        ..Text::default()
                    };
                    menu::item(id, Some(focus), text, on, page)
                        .py(px(6.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_people_popup(window, cx);
                            this.give_role(user, role, window, cx);
                        }))
                })
                .collect();
            menu::panel(title, 300., page, WALK, cx).child(menu_rows(
                "role-rows",
                "Roles",
                items,
                page,
            ))
        },
    )
}

/// The projects, with a menu that stays open while several are ticked.
fn projects_cell(
    this: &Workspace,
    line: &Line,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let text: SharedString = line.projects.clone().into();
    let everywhere = line.projects == project_text(&[], true);
    let seats = match line.who {
        Who::Member(user) if !everywhere && !this.is_suspended(user) => {
            Some((user, this.offered_projects(user)))
        }
        _ => None,
    };
    let Some((user, seats)) = seats.filter(|(_, seats)| !seats.is_empty()) else {
        return div().truncate().text_color(page.tx2).child(text);
    };
    let count = seats.len();
    let label = format!("Projects of {}, {text}. Change", line.name);
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(Open::Projects(user), (count, 0), window, cx);
    };
    let button = kit::cell_button(format!("projects-{user}"), label, page, open, cx)
        .max_w(px(PROJECTS - 4.))
        .child(div().min_w_0().truncate().child(text))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu2));
    let kind = Open::Projects(user);
    with_menu(this, (kind, Side::Left), button, window, cx, |rows, cx| {
        let items = seats.into_iter().zip(rows).enumerate();
        let items: Vec<_> = items
            .map(|(at, (seat, focus))| {
                let role = seat.role.filter(|role| *role != ProjectRole::Member);
                let on = seat.role.is_some();
                let text = Text {
                    name: seat.name.clone(),
                    hint: role.map_or("", project_role_label).to_owned(),
                    mark: Mark::Dot(theme::hex(&seat.colour, page.mu)),
                    ..Text::default()
                };
                menu::item(format!("seat-{at}"), Some(focus), text, on, page).on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle_seat(user, &seat, window, cx);
                    },
                ))
            })
            .collect();
        let title = "Projects they work in";
        menu::panel(title, 240., page, WALK, cx).child(menu_rows(
            "seat-rows",
            "Projects",
            items,
            page,
        ))
    })
}

/// Finance access; dim when I may not change it, yet still pressable, so that the refusal says
/// why. F does the same on the focused row.
fn finance_cell(
    this: &Workspace,
    line: &Line,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let (Who::Member(user), Some(on)) = (line.who, line.finance) else {
        return None;
    };
    let may = {
        let model = this.engine.model();
        (model.actor(None).zip(model.member(user)))
            .is_some_and(|(me, member)| finance_denied(&me, &model.held(member), user).is_none())
    };
    let label = format!("Finance access for {}", line.name);
    let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.switch_finance(user, cx);
    };
    let switch = kit::switch(format!("finance-{user}"), label, on, page, press, cx);
    Some(switch.when(!may, |switch| switch.opacity(0.55)))
}

/// Whose team they are in, with a menu to change it; for the others, when the invitation runs out
/// or that they are suspended.
fn last_cell(
    this: &Workspace,
    line: &Line,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let name: SharedString = line.last.clone().into();
    let leads = match line.who {
        Who::Member(user) if !this.is_suspended(user) => Some((user, this.offered_leads(user))),
        _ => None,
    };
    let Some((user, leads)) = leads.filter(|(_, leads)| !leads.is_empty()) else {
        let ink = if line.expired { page.bad_fg } else { page.tx3 };
        return div().truncate().text_color(ink).child(name);
    };
    let at = leads.iter().position(|(.., on)| *on).unwrap_or(0);
    let count = leads.len();
    let label = format!("Team lead of {}, {name}. Change", line.name);
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(Open::Lead(user), (count, at), window, cx);
    };
    let button = kit::cell_button(format!("lead-{user}"), label, page, open, cx)
        .max_w(px(LAST - 4.))
        .text_color(page.tx3)
        .child(div().min_w_0().truncate().child(name))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu2));
    with_menu(
        this,
        (Open::Lead(user), Side::Left),
        button,
        window,
        cx,
        |rows, cx| {
            let items = leads.into_iter().zip(rows).enumerate();
            let items: Vec<_> = items
                .map(|(at, ((lead, name, on), focus))| {
                    let text = Text {
                        name,
                        ..Text::default()
                    };
                    menu::item(format!("lead-menu-{at}"), Some(focus), text, on, page).on_click(
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_people_popup(window, cx);
                            this.set_team_lead(user, lead, cx);
                        }),
                    )
                })
                .collect();
            let title = "Approves their timesheets";
            menu::panel(title, 230., page, WALK, cx).child(menu_rows(
                "lead-rows",
                "People",
                items,
                page,
            ))
        },
    )
}

/// The dots at a row's end.
fn more_cell(
    this: &Workspace,
    line: &Line,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let kind = match line.who {
        Who::Member(user) => Open::More(user),
        Who::Invitation(id) => Open::Invitation(id),
    };
    let more = this.more_of(line.who);
    let count = more.len();
    let label: SharedString = format!("More for {}", line.name).into();
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(kind, (count, 0), window, cx);
    };
    let id = format!("more-{}", line.who.id());
    let button = kit::cell_button(id, label.clone(), page, open, cx)
        .ml_0()
        .px_0()
        .size(px(30.))
        .child(ui::icon(Icon::More, 16., page.mu));
    with_menu(this, (kind, Side::Right), button, window, cx, |rows, cx| {
        let items = more.into_iter().zip(rows);
        let items: Vec<_> = items
            .map(|((act, name, icon), focus)| {
                let text = Text {
                    name: name.to_owned(),
                    mark: Mark::Icon(icon),
                    danger: matches!(
                        act,
                        Act::Moderate(Step::Suspend | Step::BanFromWorkspace, _) | Act::Cancel(_)
                    ),
                    ..Text::default()
                };
                let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.run_more(act, window, cx);
                });
                menu::item(name, Some(focus), text, false, page).on_click(pick)
            })
            .collect();
        menu::surface("more-menu", label, 220., page, WALK, cx).children(items)
    })
}

#[cfg(test)]
mod tests;
