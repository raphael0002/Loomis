//! The signed-in title bar in the v3 design (design/v3/source/TitleBar.dc.html): the workspace,
//! Back and Forward, the search field, sync state, the theme switch, the Inbox bell and the
//! caption buttons. Sizes and colours are the design's; actions are the app's own.
/// The title bar's height (`Main.dc.html`, `.tb` 40 px); layers under it start here.
pub(super) const HEIGHT: f32 = 40.;

use crate::scale::px;
use client::Connection;
use gpui_kit::{
    AnyElement, BoxShadow, Div, FocusHandle, FontWeight, IntoElement, Rgba, Role, SharedString,
    Stateful, Window, WindowControlArea, div, prelude::*, relative,
};

use super::{
    Dismiss, GoBack, GoForward, LogOut, OpenHome, OpenInbox, OpenPeople, OpenReports, OpenTimeline,
    OpenTimesheet, ToggleSearchMenu, ToggleSync, ToggleTheme, ToggleWorkspaceMenu, Workspace,
};
use crate::{
    icons::Icon,
    spots,
    theme::{self, Mode},
    ui::{
        self,
        tokens::{self, CLOSE_HOVER, SYNC_BUSY, SYNC_OFF, SYNC_OK, TitleBar as Tokens, UNREAD},
    },
};

/// The popovers the title bar and the sidebar's profile footer open; at most one is open at a
/// time. Esc or choosing a row closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Sync,
    Workspace,
    Search,
    Account,
}

/// Tab reaches every title bar control; Enter or Space presses it.
pub(super) struct Focus {
    switcher: FocusHandle,
    back: FocusHandle,
    forward: FocusHandle,
    search: FocusHandle,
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
    let left = div()
        .flex()
        .items_center()
        .ml(px(8.))
        .child(switcher(
            this.title.clone(),
            &f.switcher,
            &t,
            p.mode,
            this.title_menu == Some(Menu::Workspace),
        ))
        .when(!smallest, |left| {
            left.child(div().w(px(1.)).h(px(16.)).mx(px(6.)).bg(t.bd2))
                .child(arrow(
                    "back",
                    "Back, Alt+Left",
                    Icon::Back,
                    this.history.can_go_back().then_some(&f.back),
                    &t,
                ))
                .child(arrow(
                    "forward",
                    "Forward, Alt+Right",
                    Icon::Forward,
                    this.history.can_go_forward().then_some(&f.forward),
                    &t,
                ))
        });
    let status = *this.engine.watch().borrow();
    let model = this.engine.model();
    let (waiting, unread) = (model.waiting(), model.unread());
    drop(model);
    let right = div()
        .flex()
        .items_center()
        .child(sync(this, (status, waiting), &t, cx))
        .child(theme_switch(&f.theme, p.mode, &t))
        .child(bell(unread, &f.bell, &t));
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
        .child(
            div()
                .id("title-drag")
                .absolute()
                .inset_0()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(left)
        .when(!smallest, |bar| {
            let open = this.title_menu == Some(Menu::Search);
            bar.child(search(&f.search, &t, open, width))
        })
        .child(div().flex_1())
        .child(right)
        .child(captions(window, &t))
}

/// The workspace's name and mark; opens the workspace menu.
fn switcher(
    name: SharedString,
    focus: &FocusHandle,
    t: &Tokens,
    mode: Mode,
    open: bool,
) -> impl IntoElement {
    let (hov, open_bg) = (t.hov, if open { t.open } else { t.bar.opacity(0.) });
    let (mark_ink, mark_fill) = mark_colours(mode, t);
    let button = focusable(div().id("workspace-switcher"), focus)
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
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleWorkspaceMenu), cx))
        .child(
            div()
                .size(px(20.))
                .rounded(px(6.))
                .bg(mark_fill)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::WorkspaceMark, 12., mark_ink)),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(name.clone()),
        )
        .child(ui::icon(Icon::UpDown, 12., t.mu2));
    div()
        .relative()
        .child(button)
        .when(open, |wrap| wrap.child(workspace_menu(name, t, mode)))
}

/// The mark's ink and fill: the design's white or near-black on the text colour.
fn mark_colours(mode: Mode, t: &Tokens) -> (Rgba, Rgba) {
    match mode {
        Mode::Light => (tokens::WHITE, t.tx),
        Mode::Dark => (tokens::INK_DARK, t.tx),
    }
}

/// The workspace menu: the workspace with its switch list, then account actions. It lists only
/// the workspace the client holds and only actions whose screens exist (GAPS W1 to W3).
fn workspace_menu(name: SharedString, t: &Tokens, mode: Mode) -> impl IntoElement {
    let (mark_ink, mark_fill) = mark_colours(mode, t);
    div()
        .id("workspace-menu")
        .absolute()
        .left(px(0.))
        .top(px(36.))
        .w(px(300.))
        .p(px(6.))
        .rounded(px(14.))
        .bg(t.pop)
        .border_1()
        .border_color(t.bd2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), t.sh.into()).blur_radius(px(40.)),
        ])
        .occlude()
        .role(Role::Menu)
        .aria_label("Workspace")
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .pt(px(8.))
                .pb(px(10.))
                .child(
                    div()
                        .size(px(34.))
                        .rounded(px(10.))
                        .bg(mark_fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(Icon::WorkspaceMark, 17., mark_ink)),
                )
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.clone()),
                ),
        )
        .child(div().h(px(1.)).mx(px(4.)).mt(px(2.)).mb(px(6.)).bg(t.bd))
        .child(
            div()
                .px(px(8.))
                .pt(px(2.))
                .pb(px(6.))
                .text_size(px(11.5))
                .text_color(t.mu)
                .child("Switch workspace"),
        )
        .child(
            div()
                .id("menu-workspace-current")
                .role(Role::MenuItemRadio)
                .aria_label(format!("{name}, current"))
                .h(px(34.))
                .px(px(8.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_color(t.tx)
                .child(
                    div()
                        .size(px(22.))
                        .rounded(px(6.))
                        .bg(mark_fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(Icon::WorkspaceMark, 12., mark_ink)),
                )
                .child(div().flex_1().child(name))
                .child(ui::icon(Icon::Check, 14., t.tx)),
        )
        .child(div().h(px(1.)).mx(px(4.)).my(px(6.)).bg(t.bd))
        .child(menu_row(
            "menu-invite",
            Icon::Invite,
            "Invite people",
            t.tx,
            t.tx.opacity(0.8),
            t,
            OpenPeople,
        ))
        .child(menu_row(
            "menu-log-out",
            Icon::LogOut,
            "Log out",
            t.danger,
            t.danger.opacity(0.8),
            t,
            LogOut,
        ))
}

/// A menu row: 34 px, the icon in `icon_fg`, the row lights with the menu's item tint. A click
/// closes the menu, then runs `action`.
pub(super) fn menu_row(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    fg: Rgba,
    icon_fg: Rgba,
    t: &Tokens,
    action: impl gpui_kit::Action,
) -> Stateful<Div> {
    let hov = t.item;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::MenuItem)
        .aria_label(label)
        .occlude()
        .h(px(34.))
        .px(px(8.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_color(fg)
        .cursor_pointer()
        .hover(move |style| style.bg(hov))
        .on_click(move |_, window, cx| {
            window.dispatch_action(Box::new(Dismiss), cx);
            window.dispatch_action(action.boxed_clone(), cx);
        })
        .child(ui::icon(icon, 16., icon_fg))
        .child(div().flex_1().child(label))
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
fn search(focus: &FocusHandle, t: &Tokens, open: bool, bar: f32) -> impl IntoElement {
    let (beside, icon_only) = (bar <= 900., bar <= 720.);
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
                    (true, _) => field.w(px((bar - 500.).min(300.))),
                    _ => field.w(relative(0.36)).max_w(px(460.)),
                })
                .child(
                    focusable(div().id("search"), focus)
                        .debug_selector(|| "search".to_owned())
                        .role(Role::Button)
                        .aria_label("Search tasks, projects and people, Ctrl+K")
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
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ToggleSearchMenu), cx);
                        })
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
                                        .child(key_chip("Ctrl", kbd, border, tx2))
                                        .child(key_chip("K", kbd, border, tx2)),
                                )
                        }),
                )
                .when(open, |wrap| {
                    wrap.child(search_menu(t).when(icon_only, |menu| menu.left_auto().w(px(300.))))
                }),
        )
}

/// The jump list under the search field: the places the design lists. Its project and count
/// rows are not built yet (GAPS J1 to J3).
fn search_menu(t: &Tokens) -> Stateful<Div> {
    div()
        .id("search-menu")
        .absolute()
        .left_0()
        .right_0()
        .top(px(36.))
        .p(px(6.))
        .rounded(px(12.))
        .bg(t.pop)
        .border_1()
        .border_color(t.bd2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), t.sh.into()).blur_radius(px(40.)),
        ])
        .occlude()
        .role(Role::Menu)
        .aria_label("Jump to")
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(11.5))
                .text_color(t.mu)
                .child("Jump to"),
        )
        .child(menu_row(
            "jump-timeline",
            Icon::Timeline,
            "Timeline",
            t.tx,
            t.mu,
            t,
            OpenTimeline,
        ))
        .child(menu_row(
            "jump-home",
            Icon::Home,
            "Home",
            t.tx,
            t.mu,
            t,
            OpenHome,
        ))
        .child(menu_row(
            "jump-inbox",
            Icon::Inbox,
            "Inbox",
            t.tx,
            t.mu,
            t,
            OpenInbox,
        ))
        .child(menu_row(
            "jump-timesheet",
            Icon::Clock,
            "Timesheet",
            t.tx,
            t.mu,
            t,
            OpenTimesheet,
        ))
        .child(menu_row(
            "jump-reports",
            Icon::Reports,
            "Reports",
            t.tx,
            t.mu,
            t,
            OpenReports,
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
    t: &Tokens,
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
    let button = div()
        .id("sync-state")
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
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSync), cx))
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
    let open = this.title_menu == Some(Menu::Sync);
    let retry = (connection == Connection::Offline).then(|| super::sync_now("sync-now", cx));
    let server = this.engine.server().to_owned();
    div().relative().child(button).when(open, |wrap| {
        wrap.child(
            sync_popover(label, detail, dot, (connection_label, server, pending), t)
                .children(retry),
        )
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
    title: &'static str,
    detail: String,
    dot: Rgba,
    (connection, server, pending): (&'static str, String, String),
    t: &Tokens,
) -> Div {
    let (bd2, mu, tx, soft, pop) = (t.bd2, t.mu, t.tx, t.soft, t.pop);
    div()
        .absolute()
        .right(px(-40.))
        .top(px(36.))
        .w(px(280.))
        .p(px(14.))
        .rounded(px(14.))
        .bg(pop)
        .border_1()
        .border_color(bd2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), t.sh.into()).blur_radius(px(40.)),
        ])
        .occlude()
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_color(tx)
        .text_size(px(13.))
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
        .child(div().text_color(muted).child(label))
        .child(
            div()
                .when(mono, |value_cell| value_cell.font_family(theme::MONO))
                .child(value),
        )
}

fn theme_switch(focus: &FocusHandle, mode: Mode, t: &Tokens) -> impl IntoElement {
    let (label, icon) = match mode {
        Mode::Light => ("Switch to dark theme, Ctrl+Shift+L", Icon::Moon),
        Mode::Dark => ("Switch to light theme, Ctrl+Shift+L", Icon::Sun),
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
        .on_a11y_action(gpui_kit::accesskit::Action::Click, move |_, window, _| match area {
            WindowControlArea::Min => window.minimize_window(),
            WindowControlArea::Max => window.zoom_window(),
            _ => window.remove_window(),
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
