//! The signed-in title bar: the workspace, Back and Forward, search, sync state, the theme
//! switch and the Inbox bell, as in the reference.
use crate::scale::px;
use client::Connection;
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, IntoElement, Role, SharedString, Stateful, Window,
    div, prelude::*,
};

use super::{GoBack, GoForward, OpenInbox, OpenPalette, OpenPeople, ToggleTheme, Workspace};
use crate::{chrome, icons::Icon, motion, theme, ui};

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

/// `control` takes focus from `focus` and shows the accent ring while the keyboard is on it.
fn focusable(control: Stateful<Div>, focus: &FocusHandle, p: &theme::Palette) -> Stateful<Div> {
    let ring = p.accent_text;
    control
        .track_focus(focus)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |style| style.border_color(ring))
}

pub(super) fn render(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let p = theme::palette(cx);
    let f = &this.title_focus;
    let left = div()
        .flex()
        .items_center()
        .child(switcher(this.title.clone(), &f.switcher, &p))
        .child(
            div()
                .w(px(1.))
                .h(px(16.))
                .ml(px(4.))
                .mr(px(6.))
                .bg(p.border_strong),
        )
        .child(arrow(
            "back",
            "Back, Alt+Left",
            Icon::Back,
            this.history.can_go_back().then_some(&f.back),
            &p,
        ))
        .child(arrow(
            "forward",
            "Forward, Alt+Right",
            Icon::Forward,
            this.history.can_go_forward().then_some(&f.forward),
            &p,
        ));
    let watch = this.engine.watch().borrow().connection;
    let model = this.engine.model();
    let (waiting, unread) = (model.waiting(), model.unread());
    drop(model);
    let right = div()
        .flex()
        .items_center()
        .child(sync(watch, waiting, &p))
        .child(theme_switch(&f.theme, &p))
        .child(bell(unread, &f.bell, &p));
    let search = search(&f.search, &p).into_any_element();
    chrome::bar(left, Some(search), right, window, &p)
}

/// The workspace's name and mark; opens its settings.
fn switcher(name: SharedString, focus: &FocusHandle, p: &theme::Palette) -> impl IntoElement {
    let hover = p.bar_hover;
    let button = div().id("workspace-switcher");
    focusable(button, focus, p)
        .role(Role::Button)
        .aria_label(format!("{name} settings"))
        .occlude()
        .h(px(30.))
        .ml(px(8.))
        .pl(px(6.))
        .pr(px(8.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .relative()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPeople), cx))
        .child(ui::hover_fill(
            "workspace-switcher-fill",
            8.,
            hover.opacity(0.),
            hover,
        ))
        .child(theme::logo(px(20.), p))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(name),
        )
        .child(ui::icon(Icon::UpDown, 12., p.text_faint))
}

fn arrow(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    focus: Option<&FocusHandle>,
    p: &theme::Palette,
) -> AnyElement {
    let Some(focus) = focus else {
        // Greyed and inert, like the reference's disabled Forward: announced as unavailable, and
        // Tab skips it.
        return ui::icon_button_off(id, format!("{label}, nothing there"), icon, p)
            .into_any_element();
    };
    chrome::button(id, label, icon, p)
        .track_focus(focus)
        .on_click(move |_, window, cx| {
            let action: Box<dyn gpui_kit::Action> = if id == "back" {
                Box::new(GoBack)
            } else {
                Box::new(GoForward)
            };
            window.dispatch_action(action, cx);
        })
        .into_any_element()
}

/// The field in the middle; opens the command palette, which jumps to anything.
fn search(focus: &FocusHandle, p: &theme::Palette) -> impl IntoElement {
    let (rest, over, border, ring) = (p.field, p.field_on, p.border_strong, p.accent_text);
    div()
        .id("search")
        .debug_selector(|| "search".to_owned())
        .track_focus(focus)
        .focus_visible(move |style| style.border_color(ring))
        .role(Role::Button)
        .aria_label("Search issues, projects and people, Ctrl+K")
        .occlude()
        .w(px(460.))
        .max_w(gpui_kit::relative(0.38))
        .h(px(28.))
        .pl(px(10.))
        .pr(px(5.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .bg(rest)
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(p.text_muted)
        .text_size(px(12.5))
        .cursor_pointer()
        .relative()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenPalette), cx))
        .child(motion::hover(
            "search-fill",
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .rounded(px(8.))
                .border_1()
                .border_color(gpui_kit::transparent_black()),
            move |el, t| {
                el.bg(motion::lerp_color(rest, over, t))
                    .border_color(motion::lerp_color(border.opacity(0.), border, t))
            },
        ))
        .child(ui::icon(Icon::Search, 14., p.text_muted))
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child("Search issues, projects and people"),
        )
        .child(
            div()
                .flex()
                .gap(px(3.))
                .child(ui::kbd("Ctrl", p))
                .child(ui::kbd("K", p)),
        )
}

/// "Synced" while every change has reached the server; otherwise what is happening.
fn sync(connection: Connection, waiting: usize, p: &theme::Palette) -> impl IntoElement {
    let (dot, halo, text, detail): (_, _, &str, SharedString) = match (connection, waiting) {
        (Connection::Online, 0) => (
            theme::LIVE,
            p.live_halo,
            "Synced",
            "All changes saved to the server".into(),
        ),
        (Connection::Online, n) => (
            p.accent,
            p.info_bg,
            "Syncing",
            format!("Sending {n} changes to the server").into(),
        ),
        (Connection::Connecting, _) => (
            p.warn,
            p.warn_bg,
            "Connecting",
            "Connecting to the server".into(),
        ),
        (Connection::Offline, _) => (
            p.warn,
            p.warn_bg,
            "Offline",
            "Offline. Changes are kept and sent when Loomis reconnects".into(),
        ),
        (Connection::NeedsAuth, _) => (
            p.bad,
            p.bad_bg,
            "Signed out",
            "Sign in again to sync".into(),
        ),
    };
    div()
        .id("sync-state")
        .role(Role::Status)
        .aria_label(detail)
        .h(px(26.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(3.))
        .text_size(px(12.))
        .text_color(p.text_muted)
        .child(ui::halo_dot(6., dot, halo))
        .child(text)
}

fn theme_switch(focus: &FocusHandle, p: &theme::Palette) -> impl IntoElement {
    let (label, icon) = match p.mode {
        theme::Mode::Light => ("Switch to dark theme, Ctrl+Shift+L", Icon::Moon),
        theme::Mode::Dark => ("Switch to light theme, Ctrl+Shift+L", Icon::Sun),
    };
    chrome::button("theme", label, icon, p)
        .track_focus(focus)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx))
}

/// Opens the Inbox; a red dot while something is unread.
fn bell(unread: usize, focus: &FocusHandle, p: &theme::Palette) -> impl IntoElement {
    let label = match unread {
        0 => "Inbox".to_owned(),
        n => format!("Inbox, {n} unread"),
    };
    chrome::button("bell", label, Icon::Bell, p)
        .track_focus(focus)
        .relative()
        .mr(px(4.))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenInbox), cx))
        .when(unread > 0, |bell| {
            bell.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .right(px(7.))
                    .size(px(7.))
                    .rounded_full()
                    .bg(theme::UNREAD)
                    .border(px(1.5))
                    .border_color(p.bar),
            )
        })
}
