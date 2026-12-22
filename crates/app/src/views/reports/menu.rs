//! A small menu under a toolbar button (`Reports.dc.html:146-152`): a titled panel of 34 px rows,
//! a tick on the chosen one. The page keeps a [`Menu`] and handles its picks; Down and Up walk the
//! rows, Esc or a press outside closes it.
use gpui_kit::{
    Anchor, App, BoxShadow, ClickEvent, Div, FocusHandle, Pixels, Point, Role, SharedString,
    Stateful, Window, anchored, deferred, div, prelude::*,
};

use crate::{
    icons::Icon,
    scale::px,
    ui::{self, tokens::PageColors},
};

/// Which of a page's menus is open, and the focus of its rows.
pub(crate) struct Menu<K> {
    open: Option<K>,
    rows: Vec<FocusHandle>,
    /// Where a press outside closed the menu, so the same press on its button doesn't reopen it.
    closed_at: Option<Point<Pixels>>,
}

impl<K: Copy + PartialEq> Menu<K> {
    pub(crate) fn new() -> Self {
        Self {
            open: None,
            rows: Vec::new(),
            closed_at: None,
        }
    }

    pub(crate) fn is_open(&self, kind: K) -> bool {
        self.open == Some(kind)
    }

    pub(crate) fn rows(&self) -> &[FocusHandle] {
        &self.rows
    }

    /// Opens `kind` with `count` rows, the first focused.
    pub(crate) fn open(&mut self, kind: K, count: usize, window: &mut Window, cx: &mut App) {
        self.open = Some(kind);
        self.closed_at = None;
        self.rows = (0..count).map(|_| cx.focus_handle()).collect();
        if let Some(first) = self.rows.first() {
            first.focus(window, cx);
        }
    }

    /// The menu that was open, if any.
    pub(crate) fn close(&mut self) -> Option<K> {
        self.rows.clear();
        self.open.take()
    }

    /// Notes the press outside, at `at`, that is closing the menu.
    pub(crate) fn pressed_outside(&mut self, at: Point<Pixels>) {
        self.closed_at = Some(at);
    }

    /// True when `event`, on the menu's button, is the press that just closed it.
    pub(crate) fn just_closed(&mut self, event: &ClickEvent) -> bool {
        let closed = self.closed_at.take();
        matches!(event, ClickEvent::Mouse(click) if closed == Some(click.down.position))
    }

    /// Down and Up, round the ends.
    pub(crate) fn step(&self, forward: bool, window: &mut Window, cx: &mut App) {
        let count = self.rows.len();
        let next = match self.rows.iter().position(|row| row.is_focused(window)) {
            None => 0,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        };
        if let Some(row) = self.rows.get(next) {
            row.focus(window, cx);
        }
    }
}

/// One row's text: its name, a second line under it, and a quiet hint at its end.
#[derive(Default)]
pub(crate) struct Text {
    pub(crate) name: String,
    pub(crate) sub: Option<&'static str>,
    pub(crate) hint: String,
}

/// One row. The caller adds the click; `id` is also its test selector.
pub(crate) fn item(
    id: impl Into<SharedString>,
    focus: Option<&FocusHandle>,
    icon: Option<Icon>,
    text: Text,
    chosen: bool,
    page: &PageColors,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.to_string();
    let hov = page.hov;
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::MenuItem)
        .aria_label(SharedString::from(text.name.clone()))
        .when_some(focus, InteractiveElement::track_focus)
        .w_full()
        .min_h(px(34.))
        .flex()
        .items_center()
        .gap(px(9.))
        .px(px(9.))
        .py(px(4.))
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(page.tx)
        .cursor_pointer()
        .hover(move |row| row.bg(hov))
        .focus(move |row| row.bg(hov))
        .children(icon.map(|icon| ui::icon(icon, 15., page.mu)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().child(text.name))
                .children(
                    text.sub
                        .map(|sub| div().text_size(px(12.)).text_color(page.mu).child(sub)),
                ),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(text.hint),
        )
        .child(div().opacity(if chosen { 1. } else { 0. }).child(ui::icon(
            Icon::Check,
            14.,
            page.tx,
        )))
}

/// The panel. The caller adds the rows, the arrow keys and `on_mouse_down_out`.
pub(crate) fn panel(title: &'static str, width: f32, page: &PageColors) -> Stateful<Div> {
    div()
        .id(title)
        .role(Role::Menu)
        .aria_label(title)
        .occlude()
        .w(px(width))
        .p(px(5.))
        .rounded(px(12.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .child(
            div()
                .px(px(9.))
                .pt(px(6.))
                .pb(px(5.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(title),
        )
}

/// `panel` 6 px under a button `height` px tall, their right edges level. Goes in the button's
/// `relative()` wrapper.
pub(crate) fn under(height: f32, panel: Stateful<Div>) -> Div {
    div()
        .absolute()
        .right_0()
        .top(px(height + 6.))
        .child(deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        ))
}
