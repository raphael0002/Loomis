//! Settings (Ctrl+Shift+M opens it on Members): how the app behaves for this person, the workspace
//! with its people and roles, and money and tools (`design/v3/source/Settings.dc.html`). Every
//! section is its own module; this one holds what they share. Who may do what comes from
//! `domain`, never from a role's name.
mod ask;
mod audit;
mod calendar;
mod connections;
mod email;
mod emoji;
pub(super) mod forms;
mod general;
mod invite;
pub(super) mod kit;
mod link;
mod members;
mod profile;
mod rates;
mod roles;
mod sections;
mod security;
mod sound;
mod storage;
pub(super) mod work;

use crate::ui::Clickable as _;
use std::collections::HashMap;

use domain::{
    InvitationId, Permission, ProjectId, ProjectRole, UserId, allowed, can_invite,
    can_run_workspace, can_set_project_role,
};
use gpui_kit::{
    AnyElement, App, Div, Entity, FocusHandle, FontWeight, MouseDownEvent, Role, ScrollHandle,
    SharedString, Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{EmailChoices, InviteLink, Op, SecondStep, SessionRow};
use uuid::Uuid;

use super::workspaces::NameField;
use super::{
    ArchivePerson, ChangeProjectRole, ChangeRole, CopyInvite, InvitePeople, OpenPeople, OpenRates,
    ToggleFinance, Workspace,
    call::Line,
    confirm::{self, Question},
    menu::{self, Menu, Side},
    panel::Aim,
    picker::{Choice, Picker, Value},
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};
use ask::Asked;
use audit::Log;
use connections::Connecting;
use invite::Invite;
use members::Listed;
use profile::Profile;
pub(super) use roles::Roles;
use storage::Storage;

/// Which menu of Settings is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// A member's role, projects, team lead and the rest.
    Role(UserId),
    Projects(UserId),
    Lead(UserId),
    More(UserId),
    Invitation(InvitationId),
    /// The role a new one starts as.
    CopyRole,
    /// The level of a permission in the shown role.
    Level(Permission),
    /// Who else gets the shown role.
    GiveRole,
    ProjectMakers,
    Zoom,
    /// When an unused sign-in ends.
    Idle,
    /// When everybody signs in again.
    Again,
    /// The microphones or the loudspeakers.
    Sound(Line),
    /// Whose calls ring.
    Rings,
    /// A filter or a setting of the files.
    Files(storage::Pick),
}

pub(super) struct People {
    /// The workspace's name in General, for people who may change it.
    pub(super) name: Option<NameField>,
    /// The screen itself, focused while no row can be, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    /// The section list while it is a row on top.
    row: ScrollHandle,
    /// The rows of Members, by the person's or the invitation's id.
    rows: HashMap<Uuid, FocusHandle>,
    pub(super) section: Section,
    tabs: [FocusHandle; Section::ALL.len()],
    listed: Listed,
    listed_tabs: [FocusHandle; Listed::ALL.len()],
    find: Entity<InputState>,
    menu: Menu<Open>,
    /// What had the keyboard before a menu or dialog took it.
    back: Option<FocusHandle>,
    invite: Option<Invite>,
    profile: Profile,
    log: Log,
    storage: Storage,
    devices: Asked<Vec<SessionRow>>,
    /// The caller's own.
    second_step: Asked<SecondStep>,
    email: Asked<EmailChoices>,
    link: Asked<InviteLink>,
    connecting: Option<Connecting>,
    levels: sound::Levels,
    /// Waits for the key that becomes the talk key.
    recording: Option<Subscription>,
    _find: Subscription,
}

impl People {
    /// What closing the dialog of Settings that is open would lose. An open menu closes first.
    pub(super) fn unsaved(&self, cx: &App) -> Option<&'static str> {
        let inviting = self.invite.as_ref().is_some_and(|invite| invite.typed(cx));
        let connecting = self.connecting.as_ref().is_some_and(|open| open.typed(cx));
        if self.menu.kind().is_some() {
            None
        } else if inviting {
            Some("this invitation")
        } else {
            connecting.then_some("this connection")
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Profile,
    Preferences,
    Voice,
    Shortcuts,
    About,
    General,
    Members,
    Roles,
    Security,
    AuditLog,
    Emoji,
    Files,
    Rates,
    Integrations,
}

impl Section {
    const ALL: [Self; 14] = [
        Self::Profile,
        Self::Preferences,
        Self::Voice,
        Self::Shortcuts,
        Self::About,
        Self::General,
        Self::Members,
        Self::Roles,
        Self::Security,
        Self::AuditLog,
        Self::Emoji,
        Self::Files,
        Self::Rates,
        Self::Integrations,
    ];

    /// The list's groups, each with its sections.
    const GROUPS: [(&str, &[Self]); 3] = [
        (
            "You",
            &[
                Self::Profile,
                Self::Preferences,
                Self::Voice,
                Self::Shortcuts,
                Self::About,
            ],
        ),
        (
            "Workspace",
            &[
                Self::General,
                Self::Members,
                Self::Roles,
                Self::Security,
                Self::AuditLog,
                Self::Emoji,
                Self::Files,
            ],
        ),
        ("Money and tools", &[Self::Rates, Self::Integrations]),
    ];

    /// The section whose row has the id `id`.
    pub(super) fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.look().0 == id)
    }

    /// Its row's id, name and icon.
    pub(super) const fn look(self) -> (&'static str, &'static str, Icon) {
        match self {
            Self::Profile => ("settings-profile", "Profile", Icon::User),
            Self::Preferences => ("settings-preferences", "Preferences", Icon::NavPreferences),
            Self::Voice => ("settings-voice", "Voice and sounds", Icon::Headphones),
            Self::Shortcuts => ("settings-shortcuts", "Shortcuts", Icon::Keyboard),
            Self::About => ("settings-about", "About", Icon::Mark),
            Self::General => ("settings-general", "General", Icon::Settings),
            Self::Members => ("settings-members", "Members", Icon::NavMembers),
            Self::Roles => ("settings-roles", "Roles", Icon::NavRoles),
            Self::Security => ("settings-security", "Security", Icon::DatesLocked),
            Self::AuditLog => ("settings-audit", "Audit log", Icon::List),
            Self::Emoji => ("settings-emoji", "Emoji", Icon::Emoji),
            Self::Files => ("settings-files", "Files", Icon::Doc),
            Self::Rates => ("settings-rates", "Rates and budgets", Icon::NavRates),
            Self::Integrations => (
                "settings-integrations",
                "Integrations",
                Icon::NavIntegrations,
            ),
        }
    }
}

const PROJECT_ROLES: [(Option<ProjectRole>, &str, &str); 4] = [
    (Some(ProjectRole::Lead), "Lead", "Manages the project"),
    (
        Some(ProjectRole::Member),
        "Member",
        "Creates and edits tasks",
    ),
    (Some(ProjectRole::Viewer), "Viewer", "Reads and comments"),
    (None, "Not in project", "No access to a private project"),
];

const fn project_role_label(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Lead => "Lead",
        ProjectRole::Member => "Member",
        ProjectRole::Viewer => "Viewer",
    }
}

/// Opening Settings, inviting and changing people, wherever focus is in the workspace.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenPeople, window, cx| this.open_people(window, cx)))
        .on_action(cx.listener(Workspace::check_for_updates))
        .on_action(cx.listener(|this, _: &OpenRates, window, cx| this.open_rates(window, cx)))
        .on_action(cx.listener(|this, _: &InvitePeople, window, cx| {
            this.start_invite(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ChangeRole, window, cx| this.pick_role(window, cx)))
        .on_action(cx.listener(|this, _: &ChangeProjectRole, window, cx| {
            this.pick_project_role(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ArchivePerson, window, cx| {
            this.toggle_suspended(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CopyInvite, window, cx| this.copy_invite(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleFinance, window, cx| {
            this.toggle_finance(window, cx);
        }))
}

impl Workspace {
    pub(super) fn open_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.calls.stop_test();
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_subscriptions(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_work(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.people.is_none() {
            self.close_picker(window, cx);
            let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find a person"));
            let typed = cx.subscribe(&find, |_, _, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    cx.notify();
                }
            });
            self.people = Some(People {
                name: self.name_field(window, cx),
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                row: ScrollHandle::new(),
                rows: HashMap::new(),
                section: Section::Members,
                tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                listed: Listed::Active,
                listed_tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                find,
                menu: Menu::new(),
                back: None,
                invite: None,
                profile: Profile::new(window, cx),
                log: Log::new(window, cx),
                storage: Storage::new(window, cx),
                devices: Asked::default(),
                second_step: Asked::default(),
                email: Asked::default(),
                levels: sound::Levels::new(self.prefs.calls(), cx),
                recording: None,
                link: Asked::default(),
                connecting: None,
                _find: typed,
            });
        }
        if self.may_open(Section::Members) {
            if let Some(people) = &mut self.people {
                people.section = Section::Members;
            }
            self.focus_first_person(window, cx);
        } else {
            self.show_section(Section::Profile, window, cx);
        }
        cx.notify();
    }

    /// Whether `section` is listed: everyone has their own, and the others show what they may
    /// change or read. Before the first sync nobody's rights are known, and Members waits.
    pub(super) fn may_open(&self, section: Section) -> bool {
        let actor = self.engine.model().actor(None);
        let Some(actor) = actor else {
            return Section::GROUPS[0].1.contains(&section) || section == Section::Members;
        };
        let (runs, roles) = (
            can_run_workspace(&actor),
            allowed(&actor, Permission::ManageRoles),
        );
        match section {
            Section::Profile
            | Section::Preferences
            | Section::Voice
            | Section::Shortcuts
            | Section::About
            | Section::Integrations => true,
            Section::General => runs || roles || self.may_rates(),
            Section::Members => can_invite(&actor) || roles,
            Section::Roles => roles,
            Section::Security | Section::Files => runs,
            Section::Emoji => domain::can_add_emoji(&actor),
            Section::AuditLog => allowed(&actor, Permission::ReadAudit),
            Section::Rates => {
                let model = self.engine.model();
                model.finance() || model.budgets()
            }
        }
    }

    fn sections(&self) -> Vec<Section> {
        let all = Section::ALL.into_iter();
        all.filter(|section| self.may_open(*section)).collect()
    }

    /// True if Settings was open; the issues come back.
    pub(super) fn close_people(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.save_profile(cx);
        self.calls.stop_test();
        if self.people.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Whether I hold `permission`.
    fn holds(&self, permission: Permission) -> bool {
        self.engine
            .model()
            .actor(None)
            .is_some_and(|actor| allowed(&actor, permission))
    }

    /// Notes what has the keyboard, for when the menu or dialog about to open closes.
    fn leave_focus(&mut self, window: &Window, cx: &gpui_kit::App) {
        let focused = window.focused(cx);
        if let Some(people) = &mut self.people {
            people.back = focused.or_else(|| Some(people.focus.clone()));
        }
    }

    /// Opens `kind` with `count` rows, the one at `at` focused.
    fn open_people_menu(
        &mut self,
        kind: Open,
        (count, at): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_focus(window, cx);
        if let Some(people) = &mut self.people {
            people.menu.open(kind, count, at, window, cx);
        }
        cx.notify();
    }

    /// True if one of Settings' menus or dialogs was open; the keyboard goes back to where it was.
    pub(super) fn close_people_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(people) = &mut self.people else {
            return false;
        };
        let open = people.menu.close().is_some()
            || people.invite.take().is_some()
            || people.connecting.take().is_some();
        if open {
            if let Some(back) = people.back.take() {
                back.focus(window, cx);
            }
            cx.notify();
        }
        open
    }

    /// Settings at Rates and budgets, for those who may see either.
    pub(super) fn open_rates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_open(Section::Rates) {
            return self.show_toast("Only people with access to budgets can open these.", cx);
        }
        self.open_people(window, cx);
        self.show_section(Section::Rates, window, cx);
    }

    pub(super) fn show_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calls.stop_test();
        let mut listed = self.sections().into_iter();
        if let Some(people) = &mut self.people {
            people.section = section;
            people.recording = None;
            // Asked again each time, as others change them.
            match section {
                Section::Preferences => people.email = Asked::default(),
                Section::Members => people.link = Asked::default(),
                Section::Security => {
                    people.devices = Asked::default();
                    people.second_step = Asked::default();
                }
                Section::Profile => people.second_step = Asked::default(),
                Section::AuditLog => people.log.found = Asked::default(),
                Section::Files => people.storage.forget(),
                _ => {}
            }
            // Members and Rates look for people with the same field.
            let find = people.find.clone();
            find.update(cx, |find, cx| find.set_value("", window, cx));
            people.menu.close();
            people.scroll.set_offset(gpui_kit::Point::default());
            if let Some(at) = listed.position(|at| at == section) {
                people.row.scroll_to_item(at);
            }
            people.tabs[section as usize].focus(window, cx);
        }
        cx.notify();
    }

    /// Shift+R: the focused member's role in the open project.
    fn pick_project_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(user) = self.focused_member(window, cx) else {
            return self.show_toast("Pick someone first: J and K move through the list.", cx);
        };
        let Some(project) = self.selected else {
            return self.show_toast("Open a project first to set roles in it.", cx);
        };
        let model = self.engine.model();
        let (Some(actor), Some(member), Some(row)) = (
            model.actor(Some(project)),
            model.member(user),
            model.project(project),
        ) else {
            return;
        };
        let current = model.project_role(project, user);
        let kind = model.held(member).kind;
        let choices: Vec<Choice> = PROJECT_ROLES
            .iter()
            .filter(|(role, ..)| *role == current || can_set_project_role(&actor, kind, *role))
            .map(|&(role, label, detail)| Choice {
                label: label.into(),
                value: Value::ProjectRole(role),
                icon: None,
                detail: Some(detail),
            })
            .collect();
        let name = row.name.clone();
        drop(model);
        if choices.len() < 2 {
            return self.show_toast(
                format!("Only admins and the lead change roles in {name}."),
                cx,
            );
        }
        let title = format!("Role in {name}");
        self.show_picker(
            Aim::ProjectMember(project, user),
            window,
            cx,
            |window, cx| Picker::new(title, choices, Value::ProjectRole(current), window, cx),
        );
    }

    pub(super) fn set_person_project_role(
        &mut self,
        project: ProjectId,
        user: UserId,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Value::ProjectRole(role) = value else {
            return;
        };
        if self.engine.model().project_role(project, user) == role {
            return;
        }
        let op = Op::SetProjectRole {
            project,
            user,
            role,
        };
        if role.is_some() {
            self.edit(vec![op], cx);
        } else {
            let place = (self.engine.model().project(project))
                .map_or_else(String::new, |project| project.name.clone());
            self.ask_out(user, &place, op, window, cx);
        }
    }

    /// Asks before `op` takes `user` out of the project named `place`.
    fn ask_out(
        &mut self,
        user: UserId,
        place: &str,
        op: Op,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.person_name(user);
        let done = format!("{name} left {place}");
        let question = Question {
            title: format!("Remove {name} from {place}?"),
            text: "They can no longer open the project. Their tasks and time stay in it."
                .to_owned(),
            verb: "Remove",
            icon: Icon::Suspend,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(done, step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// Down and Up in an open menu.
const WALK: menu::Step = |this, forward, window, cx| {
    if let Some(people) = &this.people {
        people.menu.step(forward, window, cx);
    }
};

/// `button` with `kind`'s menu under it while that is open, their `side` edges level.
fn with_menu(
    this: &Workspace,
    (kind, side): (Open, Side),
    button: impl IntoElement,
    window: &Window,
    cx: &mut Context<Workspace>,
    menu: impl FnOnce(&[FocusHandle], &mut Context<Workspace>) -> Stateful<Div>,
) -> Div {
    let open = this
        .people
        .as_ref()
        .filter(|people| people.menu.is_open(kind))
        .map(|people| people.menu.rows());
    let panel = open.map(|rows| {
        let panel = menu(rows, cx);
        let close = cx.listener(|this, _: &MouseDownEvent, window, cx| {
            this.close_people_popup(window, cx);
        });
        menu::place(panel, side, false, 4., window, close)
    });
    div().relative().child(button).children(panel)
}

/// The design's page puts its sections in a row on top from here down.
const NARROW: f32 = 760.;

/// A menu's rows, scrolling when there are many.
fn menu_rows(
    id: &'static str,
    label: impl Into<SharedString>,
    rows: impl IntoIterator<Item = Stateful<Div>>,
    page: &PageColors,
) -> Scroller {
    Scroller::new(id, Role::Group, label, page.menu)
        .most(px(430.))
        .children(rows)
}

impl Workspace {
    /// The room for a section: the list of sections stands beside it, or over it on a narrow page.
    fn section_width(&self, window: &Window) -> f32 {
        let width = self.page_width(window);
        if width <= NARROW {
            width - 32.
        } else {
            width - 292.
        }
    }
}

/// Settings in place of the issues, when open: its sections on the left, the picked one on the
/// right.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let sections = this.sections();
    let people = this.people.as_mut()?;
    // A section leaves with the right that showed it.
    if !sections.contains(&people.section) {
        people.section = Section::Profile;
    }
    let (section, focus) = (people.section, people.focus.clone());
    let scroll = people.scroll.clone();
    this.ask_missing(cx);
    if section == Section::Profile {
        this.refresh_profile(window, cx);
    }
    let body = match section {
        Section::Profile => profile::render(this, &p, cx)?,
        Section::Preferences => general::preferences(this, &p, window, cx),
        Section::Voice => sound::voice(this, &p, window, cx),
        Section::Shortcuts => sections::shortcuts(this.may_create_project(), &p),
        Section::About => super::updates::about(this, &p, cx),
        Section::General => general::general(this, &p, window, cx),
        Section::Members => members::render(this, &p, window, cx)?,
        Section::Roles => roles::render(this, &p, window, cx),
        Section::Security => security::render(this, &p, window, cx),
        Section::AuditLog => audit::render(this, &p, window, cx)?,
        Section::Emoji => emoji::render(this, &p, cx),
        Section::Files => storage::render(this, &p, window, cx)?,
        Section::Rates => rates::render(this, &p, window, cx),
        Section::Integrations => sections::integrations(this, &p, cx),
    };
    let narrow = this.page_width(window) <= NARROW;
    let nav = nav(this, section, &sections, narrow, &p, cx)?;
    let foot = roles::foot(this, &page, cx);
    let (side, top, bottom) = if narrow {
        (16., 20., 40.)
    } else {
        (36., 24., 48.)
    };
    Some(
        div()
            .id("people")
            .key_context("People")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Settings")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .when(narrow, Styled::flex_col)
            .text_color(page.tx)
            .child(nav)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_h_0()
                            .debug_selector(|| "settings-page".to_owned())
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(
                                div()
                                    // The whole page; in the middle of a very wide one.
                                    .w_full()
                                    .max_w(px(1680.))
                                    .mx_auto()
                                    .px(px(side))
                                    .pt(px(top))
                                    .pb(px(bottom))
                                    .child(motion::rise_over(
                                        ("settings-in", section as usize),
                                        body,
                                        0,
                                        motion::RISE,
                                    )),
                            ),
                    )
                    .children(foot),
            )
            .children(invite::render(this, &page, window, cx))
            .children(connections::dialog(this, &page, window, cx))
            .into_any_element(),
    )
}

/// The section list: three groups, or one row on top in a narrow window.
fn nav(
    this: &Workspace,
    section: Section,
    shown: &[Section],
    narrow: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    let people = this.people.as_ref()?;
    let tabs = &people.tabs;
    let calls = this.engine.model().voice_offered();
    let mut item = |at: Section| {
        let (id, name, icon) = at.look();
        let name = if at == Section::Voice {
            sound::title(calls)
        } else {
            name
        };
        kit::paged(p, |page| {
            section_item(id, (name, icon), at == section, page)
        })
        .track_focus(&tabs[at as usize])
        .on_click(cx.listener(move |this, _, window, cx| this.show_section(at, window, cx)))
    };
    let list = div()
        .id("settings-sections")
        .debug_selector(|| "settings-sections".to_owned())
        .role(Role::TabList)
        .aria_label("Settings");
    if narrow {
        let items: Vec<_> = shown.iter().copied().map(&mut item).collect();
        let row = list
            .flex()
            .gap(px(2.))
            .flex_none()
            .w_full()
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(page.b1)
            .overflow_x_scroll()
            .track_scroll(&people.row)
            .children(items.into_iter().map(Styled::flex_none));
        return Some(row.into_any_element());
    }
    let groups: Vec<Div> = Section::GROUPS
        .iter()
        .filter_map(|(name, sections)| {
            let items: Vec<_> = sections
                .iter()
                .copied()
                .filter(|at| shown.contains(at))
                .map(&mut item)
                .collect();
            let group = div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .px(px(10.))
                        .pb(px(6.))
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(*name),
                )
                .children(items);
            sections
                .iter()
                .any(|at| shown.contains(at))
                .then_some(group)
        })
        .collect();
    Some(
        div()
            .id("settings-nav")
            .w(px(220.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(page.b1)
            .px(px(12.))
            .py(px(22.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .id("settings-title")
                    .debug_selector(|| "settings-title".to_owned())
                    .role(Role::Heading)
                    .aria_label("Settings")
                    .px(px(10.))
                    .text_size(px(20.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Settings"),
            )
            .child(list.flex().flex_col().gap(px(18.)).children(groups))
            .into_any_element(),
    )
}

/// A row of the section list.
fn section_item(
    id: &'static str,
    (name, glyph): (&'static str, Icon),
    current: bool,
    page: &PageColors,
) -> Stateful<Div> {
    let (hov, ink) = (page.hov, if current { page.tx } else { page.tx3 });
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Tab)
        .aria_label(name)
        .aria_selected(current)
        .h(px(34.))
        .px(px(9.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|item| item.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(10.))
        .clickable()
        .text_size(px(13.5))
        .text_color(ink)
        .map(|item| {
            if current {
                item.bg(hov).font_weight(FontWeight::MEDIUM)
            } else {
                item.hover(move |item| item.bg(hov))
            }
        })
        .child(ui::icon(glyph, 16., ink))
        .child(div().flex_1().min_w_0().truncate().child(name))
}

/// "3 people", "1 person".
fn people_count(count: usize) -> SharedString {
    if count == 1 {
        "1 person".into()
    } else {
        format!("{count} people").into()
    }
}
