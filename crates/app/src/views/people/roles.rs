//! Settings' Roles: every role with who holds it, and what the picked one allows. A change waits
//! as a draft until it is saved, so that it can be read over first; drafts of other roles stay
//! while moving between them.
use crate::ui::Clickable as _;
use std::collections::HashMap;

use domain::{
    Held, Level, MembershipStatus, Permission, ROLE_NAME_MAX, ROLE_TEXT_MAX, Rights, RoleId,
    RoleKind, UserId, can_change_role, can_save_role,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Entity, FontWeight, Role, SharedString, Stateful, Subscription,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{Op, RoleRow};
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        menu::{self, Mark, Side, Text},
        project_header::avatar_slots,
        unsaved,
    },
    Open, Section, WALK, kit, menu_rows, people_count, with_menu,
};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// What a role may do, as the page groups it.
const GROUPS: [(&str, &[(Permission, &str)]); 5] = [
    (
        "Projects and tasks",
        &[
            (Permission::SeeProjects, "See projects"),
            (Permission::EditTasks, "Create and edit tasks"),
            (
                Permission::PlanTimeline,
                "Change dates and links on the timeline",
            ),
            (Permission::CreateProjects, "Create projects"),
        ],
    ),
    (
        "Time and people",
        &[
            (Permission::SeeTime, "See time entries"),
            (Permission::ApproveTime, "Approve timesheets"),
            (Permission::SeePeople, "See the People page"),
        ],
    ),
    (
        "Money",
        &[
            (Permission::SeeBudgets, "See project budgets"),
            (Permission::SeeRates, "See rates and costs"),
            (Permission::ManageBilling, "Manage invoices and billing"),
        ],
    ),
    (
        "Chat",
        &[
            (Permission::PostPublicly, "Post in public channels"),
            (Permission::CreateChannels, "Create channels"),
            (
                Permission::TellEveryone,
                "Tell a whole channel with @everyone",
            ),
            (Permission::CallPeople, "Call people"),
            (Permission::ShareScreen, "Share a screen or camera"),
            (
                Permission::ModerateCalls,
                "Mute, move and disconnect others in calls",
            ),
            (
                Permission::ModeratePeople,
                "Time people out, ban them from channels and delete messages",
            ),
        ],
    ),
    (
        "Workspace",
        &[
            (Permission::ManageMembers, "Invite and remove people"),
            (Permission::ManageRoles, "Change roles"),
            (Permission::ReadAudit, "Read the audit log"),
        ],
    ),
];

const fn level_name(permission: Permission, level: Level) -> &'static str {
    match (permission, level) {
        (_, Level::No) => "No",
        (Permission::SeeProjects, Level::Own | Level::Team) => "Theirs",
        (Permission::SeeProjects, Level::All) => "All",
        (Permission::EditTasks, Level::Own) => "Their own tasks",
        (Permission::EditTasks, Level::Team) => "In their projects",
        (Permission::EditTasks, Level::All) => "In all projects",
        (_, Level::Own) => "Own",
        (_, Level::Team) => "Team",
        (Permission::SeeTime | Permission::ApproveTime | Permission::SeePeople, Level::All) => {
            "Everyone"
        }
        (_, Level::All) => "Yes",
    }
}

/// What a role would be once saved.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Draft {
    /// The role a new one started as; `None` for a role that exists.
    copy_of: Option<RoleId>,
    kind: RoleKind,
    name: String,
    about: String,
    rights: Rights,
}

/// The fields a custom role is renamed in.
pub(super) struct Naming {
    id: RoleId,
    name: Entity<InputState>,
    about: Entity<InputState>,
    _typed: [Subscription; 2],
}

/// Settings' Roles between draws. The workspace keeps it, so unsaved changes outlast Settings.
#[derive(Default)]
pub(in super::super) struct Roles {
    shown: Option<RoleId>,
    drafts: HashMap<RoleId, Draft>,
    naming: Option<Naming>,
}

fn saved(role: &RoleRow) -> Draft {
    Draft {
        copy_of: None,
        kind: role.kind,
        name: role.name.clone(),
        about: role.description.clone(),
        rights: role.rights,
    }
}

impl Draft {
    /// How many things differ from `was`.
    fn changes(&self, was: &Self) -> usize {
        let rights = self.rights.grants().zip(was.rights.grants());
        rights.filter(|(new, old)| new != old).count()
            + usize::from(self.name != was.name)
            + usize::from(self.about != was.about)
    }
}

/// A name no role has: `wanted`, else with the first free number after it.
fn free_name(taken: &[String], wanted: &str) -> String {
    let free = |name: &str| !taken.iter().any(|at| at.eq_ignore_ascii_case(name));
    let numbered = (2..).map(|at| format!("{wanted} {at}"));
    std::iter::once(wanted.to_owned())
        .chain(numbered)
        .find(|name| free(name))
        .unwrap_or_default()
}

/// The roles as the page lists them.
impl Workspace {
    /// The role as it is stored; `None` for one not saved yet.
    fn saved_role(&self, id: RoleId) -> Option<Draft> {
        self.engine.model().role(id).map(saved)
    }

    /// The role with its unsaved changes.
    fn role_now(&self, id: RoleId) -> Option<Draft> {
        let draft = self.roles.drafts.get(&id).cloned();
        draft.or_else(|| self.saved_role(id))
    }

    /// Whether `id` has changes to save.
    fn role_changed(&self, id: RoleId) -> bool {
        self.roles.drafts.contains_key(&id)
    }

    /// Every role: the stored ones, then new ones not saved yet.
    fn listed_roles(&self) -> Vec<(RoleId, Draft)> {
        let ids: Vec<RoleId> = {
            let model = self.engine.model();
            model.roles().iter().map(|role| role.id).collect()
        };
        let new = self.roles.drafts.keys().copied();
        let mut new: Vec<RoleId> = new.filter(|id| !ids.contains(id)).collect();
        new.sort_unstable();
        ids.into_iter()
            .chain(new)
            .filter_map(|id| Some((id, self.role_now(id)?)))
            .collect()
    }

    /// The people with the role, by name.
    fn role_holders(&self, id: RoleId) -> Vec<(UserId, String)> {
        let model = self.engine.model();
        let mut holders: Vec<_> = model
            .members()
            .filter(|member| member.status == MembershipStatus::Active)
            .filter(|member| model.role_of(member).map(|role| role.id) == Some(id))
            .map(|member| (member.user, member.name.clone()))
            .collect();
        holders.sort_by_cached_key(|(_, name)| name.to_lowercase());
        holders
    }

    /// The people I may give the role to, by name, with the role they have now.
    fn role_takers(&self, id: RoleId) -> Vec<(UserId, String, String)> {
        let model = self.engine.model();
        let (Some(actor), Some(role)) = (model.actor(None), model.role(id)) else {
            return Vec::new();
        };
        let new = Held {
            kind: role.kind,
            rights: role.rights,
        };
        let mut takers: Vec<_> = model
            .members()
            .filter(|member| member.status == MembershipStatus::Active)
            .filter(|member| can_change_role(&actor, &model.held(member), &new, member.user))
            .filter_map(|member| {
                let has = model.role_of(member)?;
                (has.id != id).then(|| (member.user, member.name.clone(), has.name.clone()))
            })
            .collect();
        takers.sort_by_cached_key(|(_, name, _)| name.to_lowercase());
        takers
    }

    /// The levels I may set `permission` to in the role `id`.
    fn role_levels(&self, id: RoleId, permission: Permission) -> Vec<Level> {
        let model = self.engine.model();
        let (Some(actor), Some(now)) = (model.actor(None), self.role_now(id)) else {
            return Vec::new();
        };
        let was = model
            .role(id)
            .map_or_else(Rights::default, |role| role.rights);
        let may = |level: &Level| {
            let new = now.rights.with(permission, *level);
            can_save_role(&actor.rights, now.kind, &was, &new)
        };
        let levels = permission.levels().iter().copied().filter(may);
        levels.collect()
    }

    /// Whether I may change the role at all.
    fn may_edit_role(&self, id: RoleId) -> bool {
        let model = self.engine.model();
        let now = self.role_now(id);
        model.actor(None).zip(now).is_some_and(|(actor, now)| {
            let was = model
                .role(id)
                .map_or_else(Rights::default, |role| role.rights);
            can_save_role(&actor.rights, now.kind, &was, &was)
        })
    }
}

/// Changing them.
impl Workspace {
    fn show_role(&mut self, id: RoleId, window: &mut Window, cx: &mut Context<Self>) {
        let naming = self
            .role_now(id)
            .filter(|role| role.kind.custom() && self.may_edit_role(id))
            .map(|role| Self::name_role(id, &role, window, cx));
        self.roles.shown = Some(id);
        self.roles.naming = naming;
        cx.notify();
    }

    fn name_role(id: RoleId, role: &Draft, window: &mut Window, cx: &mut Context<Self>) -> Naming {
        let field =
            |text: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                let text = text.to_owned();
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(text)
                })
            };
        let name = field(&role.name, "Role name", window, cx);
        let about = field(&role.about, "What is it for?", window, cx);
        let typed =
            |field: &Entity<InputState>, cx: &mut Context<Self>, set: fn(&mut Draft, String)| {
                cx.subscribe(field, move |this, field, event: &InputEvent, cx| {
                    if let InputEvent::Change = event {
                        let text = field.read(cx).value().to_string();
                        this.change_role(id, |draft| set(draft, text), cx);
                    }
                })
            };
        let events = [
            typed(&name, cx, |draft, text| draft.name = text),
            typed(&about, cx, |draft, text| draft.about = text),
        ];
        Naming {
            id,
            name,
            about,
            _typed: events,
        }
    }

    /// Changes the draft of `id`; one the same as what is stored is no draft.
    fn change_role(&mut self, id: RoleId, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        let Some(mut draft) = self.role_now(id) else {
            return;
        };
        change(&mut draft);
        let same = self.saved_role(id).is_some_and(|was| was == draft);
        if same {
            self.roles.drafts.remove(&id);
        } else {
            self.roles.drafts.insert(id, draft);
        }
        cx.notify();
    }

    /// Starts a new role as a copy of `from`; nothing is stored until it is saved.
    fn copy_role(&mut self, from: RoleId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.role_now(from) else {
            return;
        };
        let taken: Vec<String> = (self.listed_roles().into_iter())
            .map(|(_, role)| role.name)
            .collect();
        let draft = Draft {
            copy_of: Some(from),
            kind: source.kind.copied(),
            name: free_name(&taken, &format!("{} copy", source.name)),
            about: format!(
                "A copy of {}. Change what it allows, then save.",
                source.name
            ),
            rights: source.rights,
        };
        let id = RoleId::from_uuid(Uuid::now_v7());
        self.roles.drafts.insert(id, draft);
        self.show_role(id, window, cx);
        if let Some(naming) = &self.roles.naming {
            let name = naming.name.clone();
            name.update(cx, |name, cx| name.focus(window, cx));
        }
    }

    fn ask_discard_role(&mut self, id: RoleId, window: &mut Window, cx: &mut Context<Self>) {
        let what = self.saved_role(id).map_or_else(
            || "this new role".to_owned(),
            |role| format!("the changes to \u{201c}{}\u{201d}", role.name),
        );
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.discard_role(id, window, cx);
        };
        unsaved::ask(&what, yes, window, cx);
    }

    fn discard_role(&mut self, id: RoleId, window: &mut Window, cx: &mut Context<Self>) {
        self.roles.drafts.remove(&id);
        self.roles.shown = None;
        // A new role is gone; the first one shows instead.
        if self.saved_role(id).is_some() {
            self.show_role(id, window, cx);
        }
        cx.notify();
    }

    /// What keeps the role from being saved.
    fn role_error(&self, id: RoleId, draft: &Draft) -> Option<&'static str> {
        let name = draft.name.trim();
        if name.is_empty() {
            return Some("Give the role a name.");
        }
        if name.chars().count() > ROLE_NAME_MAX {
            return Some("Keep the name to 40 characters.");
        }
        if draft.about.trim().chars().count() > ROLE_TEXT_MAX {
            return Some("Keep the description to 160 characters.");
        }
        let model = self.engine.model();
        let mut others = model.roles().into_iter().filter(|role| role.id != id);
        others
            .any(|role| role.name.to_lowercase() == name.to_lowercase())
            .then_some("Another role has this name.")
    }

    /// Asks first when people have the role already: their rights change with it.
    fn ask_save_role(&mut self, id: RoleId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.role_now(id) else {
            return;
        };
        let same = (self.saved_role(id)).is_some_and(|saved| saved.rights == draft.rights);
        let holders = self.role_holders(id);
        let who = match holders.as_slice() {
            _ if same || self.role_error(id, &draft).is_some() => return self.save_role(id, cx),
            [] => return self.save_role(id, cx),
            [(_, name)] => name.clone(),
            all => format!("{} people", all.len()),
        };
        let question = Question {
            title: format!("Update {}?", draft.name.trim()),
            text: format!("What {who} can see and do changes straight away."),
            verb: "Update role",
            icon: Icon::NavRoles,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.save_role(id, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    fn save_role(&mut self, id: RoleId, cx: &mut Context<Self>) {
        let Some(draft) = self.role_now(id) else {
            return;
        };
        if let Some(error) = self.role_error(id, &draft) {
            return self.show_toast(error, cx);
        }
        let op = Op::SaveRole {
            id,
            copy_of: draft.copy_of,
            name: draft.name.trim().to_owned(),
            description: draft.about.trim().to_owned(),
            rights: draft.rights,
            known: Some(Permission::COUNT),
        };
        // Roles are never deleted, so a new one has no way back.
        let (sent, step) = self.apply(vec![op], cx);
        if !sent {
            return;
        }
        self.roles.drafts.remove(&id);
        let done = format!("{} saved", draft.name.trim());
        match step {
            Some(step) => self.show_undo(done, step, cx),
            None => self.show_toast(done, cx),
        }
    }
}

/// The Roles section.
pub(super) fn render(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let listed = this.listed_roles();
    let shown = this.roles.shown;
    let known = shown.filter(|id| listed.iter().any(|(role, _)| role == id));
    if known.is_none() {
        // The first one that can be changed: the owner's never can.
        let first = listed.iter().find(|(id, _)| this.may_edit_role(*id));
        if let Some((id, _)) = first.or(listed.first()) {
            this.show_role(*id, window, cx);
        }
    }
    let line = "Pick a role to see what it allows. Changes apply as soon as you save.";
    let section = kit::section("Roles", line, None, p);
    let shown = this.roles.shown;
    let Some((id, role)) = shown.and_then(|id| Some((id, this.role_now(id)?))) else {
        let text = "Roles appear here once this device has caught up with the server.";
        let empty = kit::nothing("No roles yet", text, &page);
        return section.child(kit::card(&page).child(empty));
    };
    let list = kit::paged(p, |page| list(this, &listed, id, page, window, cx));
    let card = kit::paged(p, |_| card(this, id, &role, p, window, cx));
    let narrow = this.page_width(window) <= 860.;
    let body = div().flex().gap(px(16.));
    let body = if narrow {
        body.flex_col().child(list).child(card)
    } else {
        body.items_start()
            .child(list.w(px(236.)).flex_none())
            .child(card.flex_1().min_w_0())
    };
    section.child(body)
}

/// Every role with how many hold it, then New role.
fn list(
    this: &Workspace,
    listed: &[(RoleId, Draft)],
    shown: RoleId,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let rows = listed
        .iter()
        .map(|(id, role)| list_row(this, (*id, role), *id == shown, page, cx));
    let rows: Vec<Stateful<Div>> = rows.collect();
    let list = kit::card(page).p(px(6.)).child(
        div()
            .id("roles-list")
            .role(Role::TabList)
            .aria_label("Roles")
            .flex()
            .flex_col()
            .gap(px(1.))
            .children(rows),
    );
    if this.holds(Permission::ManageRoles) {
        list.child(new_role(this, listed, page, window, cx))
    } else {
        list
    }
}

fn list_row(
    this: &Workspace,
    (id, role): (RoleId, &Draft),
    on: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    let count = people_count(this.role_holders(id).len());
    let changed = this.role_changed(id);
    let selector = format!("role-{}", role.name.to_lowercase().replace(' ', "-"));
    let mut label = format!("{}, {count}", role.name);
    if changed {
        label.push_str(", unsaved changes");
    }
    let small = |size: f32| div().text_size(px(size)).text_color(page.mu);
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .child(role.name.clone()),
        )
        .child(small(12.).child(count));
    div()
        .id(SharedString::from(id.to_string()))
        .debug_selector(move || selector)
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(on)
        .tab_index(0)
        .min_h(px(48.))
        .px(px(9.))
        .py(px(5.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(FOCUS_RING))
        .when(on, |row| row.bg(hov))
        .hover(move |row| row.bg(hov))
        .clickable()
        .flex()
        .items_center()
        .gap(px(8.))
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.show_role(id, window, cx);
        }))
        .child(words)
        .when(role.kind.custom(), |row| {
            row.child(small(11.5).child("Custom"))
        })
        .when(changed, |row| row.child(unsaved_dot()))
}

/// "New role", with the roles it can start as.
fn new_role(
    this: &Workspace,
    listed: &[(RoleId, Draft)],
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let own = (this.engine.model().actor(None)).map(|actor| actor.rights);
    // One can start only as a role whose permissions I have, as saving it would refuse the rest.
    let from: Vec<(RoleId, String)> = listed
        .iter()
        .filter(|(id, role)| {
            role.kind != RoleKind::Owner
                && this.saved_role(*id).is_some()
                && own.is_some_and(|own| {
                    can_save_role(&own, role.kind.copied(), &Rights::default(), &role.rights)
                })
        })
        .map(|(id, role)| (*id, role.name.clone()))
        .collect();
    let count = from.len();
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(Open::CopyRole, (count, 0), window, cx);
    };
    let button = kit::cell_button("role-new", "New role", page, open, cx)
        .ml_0()
        .w_full()
        .h(px(38.))
        .rounded(px(9.))
        .justify_start()
        .gap(px(8.))
        .text_color(page.tx3)
        .child(ui::icon(Icon::PlusThin, 14., page.tx3))
        .child("New role");
    with_menu(
        this,
        (Open::CopyRole, Side::Left),
        button,
        window,
        cx,
        |rows, cx| {
            let items = from.into_iter().zip(rows);
            let items: Vec<_> = items
                .map(|((id, name), focus)| {
                    let text = Text {
                        name: name.clone(),
                        ..Text::default()
                    };
                    let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.close_people_popup(window, cx);
                        this.copy_role(id, window, cx);
                    });
                    menu::item(format!("copy-{name}"), Some(focus), text, false, page)
                        .on_click(pick)
                })
                .collect();
            menu::panel("Start from", 230., page, WALK, cx).child(menu_rows(
                "copy-rows",
                "Roles",
                items,
                page,
            ))
        },
    )
}

fn unsaved_dot() -> Div {
    div()
        .size(px(7.))
        .flex_none()
        .rounded_full()
        .bg(tokens::MARK_DOING)
}

/// The shown role: its name and holders, then every permission.
fn card(
    this: &Workspace,
    id: RoleId,
    role: &Draft,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let was = this.saved_role(id);
    let mut card = kit::card(&page).child(card_head(this, id, role, p, window, cx));
    for (name, permissions) in GROUPS {
        card = card.child(
            div()
                .id(name)
                .role(Role::Heading)
                .aria_label(name)
                .px(px(16.))
                .py(px(9.))
                .border_t_1()
                .border_color(page.b1)
                .bg(page.thead)
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        );
        for (permission, line) in permissions {
            let now = role.rights.level(*permission);
            let changed = (was.as_ref()).is_some_and(|was| was.rights.level(*permission) != now);
            let value = value(this, (id, role), (*permission, line), &page, window, cx);
            card = card.child(
                div()
                    .min_h(px(46.))
                    .px(px(16.))
                    .py(px(5.))
                    .border_t_1()
                    .border_color(page.b1)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(13.5))
                    .child(div().flex_1().min_w_0().child(*line))
                    .when(changed, |row| row.child(unsaved_dot()))
                    .child(value),
            );
        }
    }
    card.pb(px(4.))
}

/// One permission's level: a menu, or plain text when it cannot be changed.
fn value(
    this: &Workspace,
    (id, role): (RoleId, &Draft),
    (permission, line): (Permission, &'static str),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let now = role.rights.level(permission);
    let name = level_name(permission, now);
    let ink = if now == Level::No { page.mu2 } else { page.tx };
    let plain = |text: &'static str, ink| {
        div()
            .id(line)
            .role(Role::Label)
            .aria_label(format!("{line}: {text}"))
            .text_size(px(13.))
            .text_color(ink)
            .child(text)
            .into_any_element()
    };
    if role.kind.guest() && permission.never_for_guests() {
        return plain("Not available for guests", page.mu2);
    }
    let levels = this.role_levels(id, permission);
    if levels.iter().all(|level| *level == now) {
        return plain(name, ink);
    }
    let at = levels.iter().position(|level| *level == now).unwrap_or(0);
    let count = levels.len();
    let kind = Open::Level(permission);
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(kind, (count, at), window, cx);
    };
    let label = format!("{line}: {name}. Change");
    let button = kit::cell_button(format!("level-{permission:?}"), label, page, open, cx)
        .mr(px(-9.))
        .text_color(ink)
        .child(name)
        .child(ui::icon(Icon::ChevronDown, 12., page.mu2));
    let menu = with_menu(this, (kind, Side::Right), button, window, cx, |rows, cx| {
        let items = levels.into_iter().zip(rows);
        let items: Vec<_> = items
            .map(|(level, focus)| {
                let name = level_name(permission, level);
                let text = Text {
                    name: name.to_owned(),
                    ..Text::default()
                };
                let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.close_people_popup(window, cx);
                    let set = |draft: &mut Draft| {
                        draft.rights = draft.rights.with(permission, level);
                    };
                    this.change_role(id, set, cx);
                });
                let id = format!("level-menu-{name}");
                menu::item(id, Some(focus), text, level == now, page).on_click(pick)
            })
            .collect();
        menu::panel(line, 230., page, WALK, cx).children(items)
    });
    menu.into_any_element()
}

/// The role's name and what it is for, as fields when it can be renamed.
fn card_words(this: &Workspace, id: RoleId, role: &Draft, page: &PageColors) -> Div {
    let naming = (this.roles.naming.as_ref()).filter(|naming| naming.id == id);
    let Some(naming) = naming else {
        return div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .id("role-name")
                    .role(Role::Heading)
                    .aria_label(role.name.clone())
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(role.name.clone()),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child(role.about.clone()),
            );
    };
    let field = |input: &Entity<InputState>, label: &'static str, size: f32| {
        kit::field_box(page).h(px(34.)).px(px(9.)).child(
            Input::new(input)
                .aria_label(label)
                .appearance(false)
                .p_0()
                .text_size(px(size)),
        )
    };
    let error = self::error(this, id, role);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(field(&naming.name, "Role name", 14.))
        .child(field(&naming.about, "What the role is for", 13.))
        .children(error.map(|error| {
            div()
                .id("role-error")
                .role(Role::Alert)
                .aria_label(error)
                .text_size(px(12.5))
                .text_color(page.bad_fg)
                .child(error)
        }))
}

/// What is wrong with the changes so far.
fn error(this: &Workspace, id: RoleId, role: &Draft) -> Option<&'static str> {
    this.role_error(id, role).filter(|_| this.role_changed(id))
}

/// The shown role's words, its holders and "Give to someone".
fn card_head(
    this: &Workspace,
    id: RoleId,
    role: &Draft,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let locked = role.kind == RoleKind::Owner;
    div()
        .px(px(16.))
        .py(px(14.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(card_words(this, id, role, &page).flex_1().min_w(px(220.)))
        .when(locked, |head| {
            head.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child(ui::icon(Icon::DatesLocked, 14., page.mu))
                    .child("Can’t be changed"),
            )
        })
        .children(holders(this, id, p))
        .children(give(this, id, &page, window, cx))
}

/// The first holders' avatars, overlapping.
fn holders(this: &Workspace, id: RoleId, p: &theme::Palette) -> Option<Stateful<Div>> {
    const SHOWN: usize = 4;
    let page = tokens::page(p.mode);
    let holders = this.role_holders(id);
    if holders.is_empty() {
        return None;
    }
    let slots = avatar_slots(&this.engine.model());
    let names: Vec<&str> = holders.iter().map(|(_, name)| name.as_str()).collect();
    let label = format!("Held by {}", names.join(", "));
    let more = holders.len().saturating_sub(SHOWN);
    let faces = holders.iter().take(SHOWN).enumerate();
    let faces = faces.map(|(at, (user, name))| {
        ui::avatar_plain(name, slots.get(user).copied(), 30., p)
            .border_2()
            .border_color(page.card)
            .when(at > 0, |face| face.ml(px(-7.)))
    });
    let faces: Vec<Div> = faces.collect();
    Some(
        div()
            .id("role-holders")
            .role(Role::Label)
            .aria_label(label)
            .flex()
            .items_center()
            .children(faces)
            .when(more > 0, |row| {
                row.child(
                    div()
                        .pl(px(6.))
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(format!("+{more}")),
                )
            }),
    )
}

/// "Give to someone": the people who could have the role, with the one they have now.
fn give(
    this: &Workspace,
    id: RoleId,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let takers = this.role_takers(id);
    if takers.is_empty() {
        return None;
    }
    let slots = avatar_slots(&this.engine.model());
    let mode = theme::palette(cx).mode;
    let count = takers.len();
    let kind = Open::GiveRole;
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(kind, (count, 0), window, cx);
    };
    let button = kit::button("role-give", "Give to someone", page, open, cx)
        .h(px(32.))
        .rounded(px(9.))
        .child(ui::icon(Icon::UserPlus, 14., page.tx))
        .child("Give to someone");
    Some(with_menu(
        this,
        (kind, Side::Right),
        button,
        window,
        cx,
        |rows, cx| {
            let items = takers.into_iter().zip(rows).enumerate();
            let items: Vec<_> = items
                .map(|(at, ((user, name, has), focus))| {
                    let slot = slots.get(&user).map_or(at, |face| face.slot);
                    let text = Text {
                        name,
                        hint: has,
                        mark: Mark::Dot(tokens::avatar(slot, mode).1),
                        ..Text::default()
                    };
                    let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.close_people_popup(window, cx);
                        this.give_role(user, id, window, cx);
                    });
                    menu::item(format!("give-{at}"), Some(focus), text, false, page).on_click(pick)
                })
                .collect();
            let title = "Their role changes at once";
            menu::panel(title, 270., page, WALK, cx).child(menu_rows(
                "give-rows",
                "People",
                items,
                page,
            ))
        },
    ))
}

/// The bar under the page while the shown role has changes: who they reach, Discard and Save.
pub(super) fn foot(
    this: &Workspace,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let people = this.people.as_ref()?;
    let id = this.roles.shown?;
    if people.section != Section::Roles || !this.role_changed(id) {
        return None;
    }
    let role = this.role_now(id)?;
    let text: SharedString = match this.saved_role(id) {
        None => "New role, not saved yet.".into(),
        Some(was) => {
            let changes = match role.changes(&was) {
                1 => "1 change.".to_owned(),
                several => format!("{several} changes."),
            };
            match this.role_holders(id).as_slice() {
                [] => format!("{changes} Nobody has this role yet."),
                [(_, name)] => format!("{changes} Applies to {name} when you save."),
                all => format!("{changes} Applies to {} people when you save.", all.len()),
            }
            .into()
        }
    };
    let discard = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.ask_discard_role(id, window, cx);
    };
    let save = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.ask_save_role(id, window, cx);
    };
    let discard = kit::button("role-discard", "Discard", page, discard, cx).child("Discard");
    let save = kit::primary("role-save", "Save role", page, save, cx).child("Save role");
    let words = div().flex_1().min_w(px(200.)).text_size(px(13.));
    Some(
        div()
            .id("role-foot")
            .role(Role::Status)
            .aria_label(text.clone())
            .flex_none()
            .px(px(36.))
            .py(px(12.))
            .border_t_1()
            .border_color(page.b1)
            .bg(page.menu)
            .child(
                div()
                    .max_w(px(900.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(words.child(text))
                    .child(discard)
                    .child(save),
            ),
    )
}

#[cfg(test)]
mod tests;
