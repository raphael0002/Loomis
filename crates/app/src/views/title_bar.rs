//! The signed-in title bar in the v3 design (design/v3/source/TitleBar.dc.html): the workspace,
//! Back and Forward, the search field, sync state, the theme switch, the Inbox bell and the
//! caption buttons. Sizes and colours are the design's; actions are the app's own.
/// The title bar's height (`Main.dc.html`, `.tb` 40 px); layers under it start here.
pub(super) const HEIGHT: f32 = 40.;

use super::people::Section;
use super::workspaces::Space;
use crate::scale::px;
use crate::{
    chrome,
    components::scroller::Scroller,
    keys::{MAC, hint},
};
use client::Connection;
use domain::{MembershipStatus, can_invite};
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, FocusHandle, FontWeight, IntoElement, MouseDownEvent, Rgba,
    Role, Stateful, Window, WindowControlArea, div, prelude::*,
};
use gpui_kit::{SharedString, component::tooltip::Tooltip};

use super::{
    CreateWorkspace, GoBack, GoForward, LogOut, OpenHome, OpenInbox, OpenReports, OpenTimeline,
    OpenTimesheet, ToggleTheme, Workspace,
    menu::{self, Side},
    status,
};
use crate::{
    icons::Icon,
    spots,
    theme::{self, Mode, Palette},
    ui::{
        self,
        tokens::{self, CLOSE_HOVER, SYNC_BUSY, SYNC_OFF, SYNC_OK, TitleBar as Tokens, UNREAD},
    },
};

/// The popovers the title bar and the sidebar's profile footer open; at most one is open at a
/// time. Esc, a press outside, its own button or choosing a row closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Sync,
    Workspace,
    Search,
    Account,
}

/// How many rows the arrows walk in `menu`, and the one they start from; the sync popover has none.
pub(super) fn rows(this: &Workspace, menu: Menu) -> (usize, usize) {
    match menu {
        Menu::Sync => (0, 0),
        Menu::Workspace => {
            let spaces = this.spaces();
            let first = spaces.iter().position(|space| space.current);
            (
                spaces.len() + workspace_acts(this).len(),
                first.unwrap_or_default(),
            )
        }
        Menu::Search => (5, 0),
        Menu::Account => (status::ROWS, status::first(this)),
    }
}

/// The button that opens `menu`.
pub(super) const fn button_of(this: &Workspace, menu: Menu) -> &FocusHandle {
    match menu {
        Menu::Sync => &this.title_focus.sync,
        Menu::Workspace => &this.title_focus.switcher,
        Menu::Search => &this.title_focus.search,
        Menu::Account => &this.sidebar.account,
    }
}

/// The click of the button that opens `menu`.
pub(super) fn opens(
    menu: Menu,
    cx: &Context<Workspace>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, event, window, cx| this.press_title_menu(menu, event, window, cx))
}

/// Tab reaches every title bar control; Enter or Space presses it.
pub(super) struct Focus {
    switcher: FocusHandle,
    back: FocusHandle,
    forward: FocusHandle,
    search: FocusHandle,
    sync: FocusHandle,
    theme: FocusHandle,
    bell: FocusHandle,
}

impl Focus {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            switcher: stop(),
            back: stop(),
            forward: stop(),
            search: stop(),
            sync: stop(),
            theme: stop(),
            bell: stop(),
        }
    }
}

/// `control` takes focus from `focus` and shows the focus ring while the keyboard is on it.
fn focusable(control: Stateful<Div>, focus: &FocusHandle) -> Stateful<Div> {
    control
        .track_focus(focus)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
}

pub(super) fn render(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = theme::palette(cx);
    let t = tokens::title_bar(p.mode);
    let f = &this.title_focus;
    // The bar's own widths (`tbar`, `TitleBar.dc.html:15-17`); Ctrl+K still searches in the
    // smallest, which has no room for the field.
    let width = crate::scale::design(window.viewport_size().width);
    let smallest = width <= 460.;
    let left = {
        let t = tokens::title_bar(p.mode);
        div()
            .flex()
            .items_center()
            .ml(px(8.))
            .child(switcher(this, &t, &p, cx))
            .when(!smallest, |left| {
                left.child(div().w(px(1.)).h(px(16.)).mx(px(6.)).bg(t.bd2))
                    .child(arrow(
                        "back",
                        hint("Back, Alt+Left"),
                        Icon::Back,
                        this.history.can_go_back().then_some(&f.back),
                        &t,
                    ))
                    .child(arrow(
                        "forward",
                        hint("Forward, Alt+Right"),
                        Icon::Forward,
                        this.history.can_go_forward().then_some(&f.forward),
                        &t,
                    ))
            })
    };
    let status = *this.engine.watch().borrow();
    let waiting = this.engine.model().waiting();
    let unread = this.waiting_counts().to_me;
    let right = {
        let t = tokens::title_bar(p.mode);
        div()
            .flex()
            .items_center()
            .child(sync(this, (status, waiting), (&t, &p), cx))
            .child(theme_switch(&f.theme, p.mode, &t))
            .child(bell(unread, &f.bell, &t))
    };
    div()
        .id("title-bar")
        .relative()
        .flex_none()
        .h(px(HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .bg(t.bar)
        .border_b_1()
        .border_color(t.bd)
        .text_size(px(13.))
        .text_color(t.tx)
        .child(chrome::drag_area())
        .children(chrome::lights_room(window))
        .child(left)
        .when(!smallest, |bar| {
            bar.child(search(this, (&tokens::title_bar(p.mode), &p), width, cx))
        })
        .child(div().flex_1())
        .child(right)
        .when(!MAC, |bar| {
            bar.child(captions(window, &tokens::title_bar(p.mode)))
        })
}

/// The workspace's name and mark; opens the workspace menu.
fn switcher(this: &Workspace, t: &Tokens, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let (name, focus) = (this.title.clone(), &this.title_focus.switcher);
    let open = this.title_menu.is_open(Menu::Workspace);
    let (hov, open_bg) = (t.hov, if open { t.open } else { t.bar.opacity(0.) });
    let mark = (this.open_space()).map(|space| mark(&space, (20., 6., 12.), p.mode));
    let button = focusable(div().id("workspace-switcher"), focus)
        .debug_selector(|| "workspace-switcher".to_owned())
        .role(Role::Button)
        .aria_label(format!("{name} settings"))
        .occlude()
        .h(px(30.))
        .pl(px(5.))
        .pr(px(8.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(open_bg)
        .cursor_pointer()
        .hover(move |style| style.bg(hov))
        .aria_expanded(open)
        .on_click(opens(Menu::Workspace, cx))
        .children(mark)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(name),
        )
        .child(ui::icon(Icon::UpDown, 12., t.mu2));
    div().relative().child(button).when(open, |wrap| {
        wrap.child(menu::under(30., Side::Left, workspace_menu(this, p, cx)))
    })
}

/// A workspace's mark, `side` px, with its icon `glyph` px.
fn mark(space: &Space, (side, round, glyph): (f32, f32, f32), mode: Mode) -> Div {
    let (fill, ink) = space.colours(mode);
    div()
        .flex_none()
        .size(px(side))
        .rounded(px(round))
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(space.bar_icon(), glyph, ink))
}

/// The box of an open title bar menu; a press anywhere else closes it.
pub(super) fn surface(
    id: &'static str,
    label: &'static str,
    width: f32,
    p: &Palette,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let walk: menu::Step = |this, forward, window, cx| {
        if this.title_menu.is_open(Menu::Account) {
            status::step(this, forward, window, cx);
        } else {
            this.title_menu.step(forward, window, cx);
        }
    };
    menu::surface(id, label, width, &tokens::page(p.mode), walk, cx)
        .rounded(px(14.))
        .p(px(6.))
        .text_size(px(13.))
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            this.title_menu.pressed_outside(event.position);
            this.close_title_menu(window, cx);
        }))
}

/// The hairline between a menu's parts.
pub(super) fn rule(p: &Palette) -> Div {
    div()
        .h(px(1.))
        .mx(px(4.))
        .my(px(6.))
        .bg(tokens::page(p.mode).b1)
}

/// What the workspace menu offers under its list.
#[derive(Clone, Copy)]
enum Act {
    Invite,
    Members,
    Rates,
    Create,
    LogOut,
}

impl Act {
    const fn look(self) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Invite => ("menu-invite", Icon::Invite, "Invite people"),
            Self::Members => ("menu-members", Icon::NavMembers, "Members and roles"),
            Self::Rates => ("menu-rates", Icon::NavRates, "Rates and budgets"),
            Self::Create => (
                "menu-create-workspace",
                Icon::PlusSmall,
                "Create a workspace",
            ),
            Self::LogOut => ("menu-log-out", Icon::LogOut, "Log out"),
        }
    }

    fn run(self, this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        match self {
            Self::Invite => this.start_invite(window, cx),
            Self::Members => settings(this, Section::Members, window, cx),
            Self::Rates => this.open_rates(window, cx),
            Self::Create => this.create_workspace(&CreateWorkspace, window, cx),
            Self::LogOut => window.dispatch_action(Box::new(LogOut), cx),
        }
    }
}

/// What this person may do of the workspace menu, from the top.
fn workspace_acts(this: &Workspace) -> Vec<Act> {
    let invites = {
        let model = this.engine.model();
        let actor = model.actor(None);
        actor.is_some_and(|actor| can_invite(&actor))
    };
    [
        (Act::Invite, invites),
        (Act::Members, true),
        (Act::Rates, this.may_open(Section::Rates)),
        (Act::Create, this.may_create_workspace()),
        (Act::LogOut, true),
    ]
    .into_iter()
    .filter_map(|(act, may)| may.then_some(act))
    .collect()
}

pub(super) fn settings(
    this: &mut Workspace,
    section: Section,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    this.open_people(window, cx);
    this.show_section(section, window, cx);
}

/// The open workspace with how many are in it, and the way to its settings.
fn workspace_head(
    this: &Workspace,
    space: &Space,
    p: &Palette,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let count = (this.engine.model().members())
        .filter(|member| member.status == MembershipStatus::Active)
        .count();
    let people = match count {
        1 => "Only you".to_owned(),
        n => format!("{n} members"),
    };
    let hov = page.hov;
    let settings_button = div()
        .id("menu-workspace-settings")
        .debug_selector(|| "menu-workspace-settings".to_owned())
        .role(Role::Button)
        .aria_label("Workspace settings")
        .tab_index(0)
        .flex_none()
        .size(px(28.))
        .rounded(px(7.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .hover(move |button| button.bg(hov))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .tooltip(|window, cx| Tooltip::new("Workspace settings").build(window, cx))
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_title_menu(window, cx);
            settings(this, Section::General, window, cx);
        }))
        .child(ui::icon(Icon::Settings, 15., page.mu));
    div()
        .id("menu-workspace-head")
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(8.))
        .pt(px(8.))
        .pb(px(4.))
        .child(mark(space, (34., 10., 17.), p.mode))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(space.name.clone()),
                )
                .child(div().text_size(px(12.)).text_color(page.mu).child(people)),
        )
        .child(settings_button)
}

/// The workspace menu (`TitleBar.dc.html:37`): the open workspace, the switch list, then what
/// this person may do.
fn workspace_menu(this: &Workspace, p: &Palette, cx: &Context<Workspace>) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let spaces = this.spaces();
    let open = spaces.iter().find(|space| space.current);
    let handles = this.title_menu.rows();
    let list: Vec<_> = (spaces.iter().enumerate())
        .map(|(at, space)| {
            let id = space.id;
            let key = SharedString::from(format!("menu-workspace-{id}"));
            let selector = key.to_string();
            let label = if space.current {
                format!("{}, current", space.name)
            } else {
                space.name.to_string()
            };
            menu::row(key, move || selector, label, handles.get(at), &page)
                .role(Role::MenuItemRadio)
                .gap(px(10.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_title_menu(window, cx);
                    this.go_to_workspace(id, window, cx);
                }))
                .child(mark(space, (22., 6., 12.), p.mode))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(space.name.clone()),
                )
                .child(menu::tick(space.current, &page))
        })
        .collect();
    let acts: Vec<_> = (workspace_acts(this).into_iter().enumerate())
        .map(|(at, act)| {
            let run = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                act.run(this, window, cx);
            };
            run_row(this, spaces.len() + at, act.look(), "", p, run, cx)
        })
        .collect();
    let list = Scroller::new("menu-workspaces", Role::Group, "Workspaces", page.menu)
        .most(px(238.))
        .children(list);
    surface("workspace-menu", "Workspace", 300., p, cx)
        .children(open.map(|space| workspace_head(this, space, p, cx)))
        .child(rule(p))
        .child(menu::title("Switch workspace", &page).pt(px(2.)))
        .child(list)
        .child(rule(p))
        .children(acts)
}

/// The open menu's row `at`: its icon, name and key. A click closes the menu, then runs `action`.
pub(super) fn menu_row(
    this: &Workspace,
    at: usize,
    (id, icon, label): (&'static str, Icon, &'static str),
    key: &'static str,
    p: &Palette,
    action: Box<dyn gpui_kit::Action>,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let run = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        window.dispatch_action(action.boxed_clone(), cx);
    };
    run_row(this, at, (id, icon, label), key, p, run, cx)
}

/// `menu_row` for what is not an action.
fn run_row(
    this: &Workspace,
    at: usize,
    (id, icon, label): (&'static str, Icon, &'static str),
    key: &'static str,
    p: &Palette,
    run: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (ink, quiet) = if icon == Icon::LogOut {
        (page.bad_fg, page.bad_fg)
    } else {
        (page.tx, page.mu)
    };
    let focus = this.title_menu.rows().get(at);
    menu::row(id, move || id.to_owned(), label, focus, &page)
        .text_color(ink)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_title_menu(window, cx);
            run(this, window, cx);
        }))
        .child(ui::icon(icon, 16., quiet))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(
            div()
                .flex_none()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(key),
        )
}

fn arrow(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    focus: Option<&FocusHandle>,
    t: &Tokens,
) -> AnyElement {
    let Some(focus) = focus else {
        // Greyed and inert: announced as unavailable, and Tab skips it.
        return div()
            .id(id)
            .role(Role::Button)
            .aria_label(format!("{label}, nothing there"))
            .size(px(30.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .child(ui::icon(icon, 16., t.dis))
            .into_any_element();
    };
    let (hov, tx2) = (t.hov, t.tx2);
    focusable(div().id(id), focus)
        .role(Role::Button)
        .aria_label(label)
        .occlude()
        .size(px(30.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hov))
        .on_click(move |_, window, cx| {
            let action: Box<dyn gpui_kit::Action> = if id == "back" {
                Box::new(GoBack)
            } else {
                Box::new(GoForward)
            };
            window.dispatch_action(action, cx);
        })
        .child(ui::icon(icon, 16., tx2))
        .into_any_element()
}

/// The field in the middle, centred: `min(460px, 36%)` wide, 30 px tall. In a narrow bar it moves
/// beside the sync state, and shrinks to its icon under 720 px. Its click opens the jump list; Ctrl+K opens the command palette, which reaches anything.
fn search(
    this: &Workspace,
    (t, p): (&Tokens, &Palette),
    bar: f32,
    cx: &mut Context<Workspace>,
) -> Div {
    let (beside, icon_only) = (bar <= 900., bar <= 720.);
    let (focus, open) = (
        &this.title_focus.search,
        this.title_menu.is_open(Menu::Search),
    );
    // The jump list is as wide as the field; under the lone icon, wide enough to read.
    let (side, width) = match (beside, icon_only) {
        (_, true) => (Side::Right, 300.),
        (true, _) => (Side::Left, (bar - 500.).min(300.)),
        _ => (Side::Left, (bar * 0.36).min(460.)),
    };
    let (field, border, hover_border, mu, kbd, tx2) = (t.field, t.bd2, t.bd3, t.mu, t.kbd, t.tx2);
    div()
        .absolute()
        .top(px(5.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .when(beside, |row| row.right(px(236.)).justify_end())
        .child(
            div()
                .relative()
                .map(|field| match (beside, icon_only) {
                    (_, true) => field.w(px(30.)),
                    _ => field.w(px(width)),
                })
                .child(
                    focusable(div().id("search"), focus)
                        .debug_selector(|| "search".to_owned())
                        .role(Role::Button)
                        .aria_label(hint("Search tasks, projects and people, Ctrl+K"))
                        .occlude()
                        .w_full()
                        .h(px(30.))
                        .when(!icon_only, |field| field.pl(px(10.)).pr(px(5.)))
                        .when(icon_only, gpui_kit::Styled::justify_center)
                        .rounded(px(9.))
                        .bg(field)
                        .border_color(border)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(mu)
                        .text_size(px(12.5))
                        .cursor_pointer()
                        .hover(move |style| style.border_color(hover_border))
                        .aria_expanded(open)
                        .on_click(opens(Menu::Search, cx))
                        .child(ui::icon(Icon::Search, 14., mu))
                        .when(!icon_only, |field| {
                            field
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child("Search tasks, projects and people"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(3.))
                                        .child(key_chip(hint("Ctrl"), kbd, border, tx2))
                                        .child(key_chip("K", kbd, border, tx2)),
                                )
                        }),
                )
                .when(open, |wrap| {
                    wrap.child(menu::under(30., side, search_menu(this, width, p, cx)))
                }),
        )
}

/// The jump list under the search field: the places the design lists. Its project and count
/// rows are not built yet (GAPS J1 to J3).
fn search_menu(
    this: &Workspace,
    width: f32,
    p: &Palette,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let row = |at, what, key, action: Box<dyn gpui_kit::Action>| {
        menu_row(this, at, what, key, p, action, cx)
    };
    surface("search-menu", "Jump to", width, p, cx)
        .child(menu::title("Jump to", &tokens::page(p.mode)))
        .child(row(
            0,
            ("jump-timeline", Icon::Timeline, "Timeline"),
            "G then A",
            Box::new(OpenTimeline),
        ))
        .child(row(
            1,
            ("jump-home", Icon::Home, "Home"),
            "G then H",
            Box::new(OpenHome),
        ))
        .child(row(
            2,
            ("jump-inbox", Icon::Inbox, "Inbox"),
            "G then I",
            Box::new(OpenInbox),
        ))
        .child(row(
            3,
            ("jump-timesheet", Icon::Clock, "Timesheet"),
            "G then T",
            Box::new(OpenTimesheet),
        ))
        .child(row(
            4,
            ("jump-reports", Icon::Reports, "Reports"),
            "G then R",
            Box::new(OpenReports),
        ))
}

/// A key cap: Geist Mono 10.5 px in a 19 px box.
fn key_chip(key: &'static str, fill: Rgba, border: Rgba, ink: Rgba) -> impl IntoElement {
    div()
        .min_w(px(20.))
        .h(px(19.))
        .px(px(5.))
        .rounded(px(5.))
        .bg(fill)
        .border_1()
        .border_color(border)
        .text_color(ink)
        .font_family(theme::MONO)
        .text_size(px(10.5))
        .flex()
        .items_center()
        .justify_center()
        .child(key)
}

/// The sync status: a cloud with a dot, which opens the status popover. Green when every change is
/// on the server, indigo while sending, amber while offline or connecting, red when the sign-in
/// has lapsed.
fn sync(
    this: &Workspace,
    (status, waiting): (client::Status, usize),
    (t, p): (&Tokens, &Palette),
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let connection = status.connection;
    let (dot, label, detail) = match (connection, waiting) {
        (Connection::Online, 0) => (
            SYNC_OK,
            "All changes synced",
            "Everything is on the server".to_owned(),
        ),
        (Connection::Online, n) => (
            SYNC_BUSY,
            "Syncing…",
            format!("Sending {n} changes to the server"),
        ),
        (Connection::Connecting, _) => (
            SYNC_OFF,
            "Connecting to the server",
            "Connecting to the server".to_owned(),
        ),
        (Connection::Offline, _) => (
            SYNC_OFF,
            "Working offline",
            super::sync_trouble(status, waiting, this.engine.server()).unwrap_or_default(),
        ),
        (Connection::NeedsAuth, _) => (
            UNREAD,
            "Signing in again to sync",
            "Renewing your sign-in".to_owned(),
        ),
    };
    let (hov, tx2) = (t.hov, t.tx2);
    let (connection_label, pending) = (connection_name(connection), waiting.to_string());
    let open = this.title_menu.is_open(Menu::Sync);
    let button = focusable(div().id("sync-state"), &this.title_focus.sync)
        .debug_selector(|| "sync-state".to_owned())
        .role(Role::Status)
        .aria_label(label)
        .occlude()
        .relative()
        .size(px(30.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(tx2)
        .hover(move |style| style.bg(hov))
        .aria_expanded(open)
        .on_click(opens(Menu::Sync, cx))
        .child(ui::icon(Icon::Cloud, 17., tx2))
        .child(
            div()
                .absolute()
                .right(px(4.))
                .bottom(px(5.))
                .size(px(11.))
                .rounded_full()
                .bg(dot)
                .border_2()
                .border_color(t.bar),
        );
    let retry = (connection == Connection::Offline).then(|| super::sync_now("sync-now", cx));
    let server = this.engine.server().to_owned();
    div().relative().child(button).when(open, |wrap| {
        let table = (connection_label, server, pending);
        let shown = sync_popover((label, detail, dot), table, p, cx).children(retry);
        wrap.child(menu::under(30., Side::Right, shown))
    })
}

/// The name of the connection state in the popover's table.
fn connection_name(connection: Connection) -> &'static str {
    match connection {
        Connection::Online => "Online",
        Connection::Connecting => "Connecting",
        Connection::Offline => "Offline",
        Connection::NeedsAuth => "Signing in",
    }
}

/// The popover under the cloud: 280 px, 14 px padding, 14 px radius; a status header and a soft
/// table of pending changes, the connection and the server.
fn sync_popover(
    (title, detail, dot): (&'static str, String, Rgba),
    (connection, server, pending): (&'static str, String, String),
    p: &Palette,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let (page, soft) = (tokens::page(p.mode), tokens::title_bar(p.mode).soft);
    let mu = page.mu;
    surface("sync-popover", "Sync", 280., p, cx)
        .role(Role::Dialog)
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_color(page.tx)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .size(px(32.))
                        .rounded(px(9.))
                        .bg(dot.opacity(0.14))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(Icon::Cloud, 17., dot)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(px(12.)).text_color(mu).child(detail)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .py(px(10.))
                .px(px(12.))
                .rounded(px(10.))
                .bg(soft)
                .text_size(px(12.5))
                .child(table_row("Pending changes", pending, mu, true))
                .child(table_row("Connection", connection.to_owned(), mu, false))
                .child(table_row("Server", server, mu, false)),
        )
}

/// One row of the popover's table: a muted label, the value on the right.
fn table_row(label: &'static str, value: String, muted: Rgba, mono: bool) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .gap(px(12.))
        .child(div().flex_none().text_color(muted).child(label))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(mono, |value_cell| value_cell.font_family(theme::MONO))
                .child(value),
        )
}

fn theme_switch(focus: &FocusHandle, mode: Mode, t: &Tokens) -> impl IntoElement {
    let (label, icon) = match mode {
        Mode::Light => (hint("Switch to dark theme, Ctrl+Shift+L"), Icon::Moon),
        Mode::Dark => (hint("Switch to light theme, Ctrl+Shift+L"), Icon::Sun),
    };
    let (hov, tx2) = (t.hov, t.tx2);
    focusable(div().id("theme"), focus)
        .debug_selector(|| "theme".to_owned())
        .role(Role::Button)
        .aria_label(label)
        .occlude()
        .size(px(30.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hov))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx))
        .relative()
        .child(spots::name(theme::wave::BUTTON))
        .child(ui::icon(icon, 16., tx2))
}

/// Opens the Inbox; a red dot while something is unread.
fn bell(unread: usize, focus: &FocusHandle, t: &Tokens) -> impl IntoElement {
    let label = match unread {
        0 => "Inbox".to_owned(),
        n => format!("Inbox, {n} unread"),
    };
    let (hov, tx2) = (t.hov, t.tx2);
    focusable(div().id("bell"), focus)
        .role(Role::Button)
        .aria_label(label)
        .occlude()
        .relative()
        .size(px(30.))
        .mr(px(4.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hov))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInbox), cx))
        .child(ui::icon(Icon::Bell, 16., tx2))
        .when(unread > 0, |bell| {
            bell.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .right(px(7.))
                    .size(px(7.))
                    .rounded_full()
                    .bg(UNREAD)
                    .border(px(1.5))
                    .border_color(t.bar),
            )
        })
}

/// Minimize, Maximize or Restore, and Close. Each area tells the window hit test what it is, so
/// Windows snaps and maximizes the window and offers its Snap layouts.
fn captions(window: &Window, t: &Tokens) -> Div {
    let maximized = window.is_maximized();
    let (max_label, max_icon) = if maximized {
        ("Restore", Icon::Restore)
    } else {
        ("Maximize", Icon::Maximize)
    };
    div()
        .h_full()
        .flex()
        .ml(px(4.))
        .border_l_1()
        .border_color(t.bd)
        .child(caption(
            "caption-min",
            "Minimize",
            Icon::Minimize,
            WindowControlArea::Min,
            t,
            t.cap,
            t.tx,
        ))
        .child(caption(
            "caption-max",
            max_label,
            max_icon,
            WindowControlArea::Max,
            t,
            t.cap,
            t.tx,
        ))
        .child(caption(
            "caption-close",
            "Close",
            Icon::Close,
            WindowControlArea::Close,
            t,
            CLOSE_HOVER,
            tokens::WHITE,
        ))
}

/// One caption button: 46 px wide, the full bar height; its glyph takes the hover ink.
fn caption(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    area: WindowControlArea,
    t: &Tokens,
    hover: Rgba,
    hover_ink: Rgba,
) -> Stateful<Div> {
    div()
        .id(id)
        .group(id)
        .role(Role::Button)
        .aria_label(label)
        .window_control_area(area)
        // Windows presses these itself on a mouse click. A screen reader's press is not a mouse
        // click, so it is answered here.
        .on_a11y_action(gpui_kit::accesskit::Action::Click, move |_, window, cx| match area {
            WindowControlArea::Min => window.minimize_window(),
            WindowControlArea::Max => window.zoom_window(),
            _ => {
                if !crate::tray::takes(window, cx) {
                    window.remove_window();
                }
            }
        })
        .occlude()
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(move |style| style.bg(hover))
        .child(
            ui::icon(icon, 10., t.tx2).group_hover(id, move |style| style.text_color(hover_ink)),
        )
}
