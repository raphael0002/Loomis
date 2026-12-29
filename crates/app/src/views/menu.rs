//! The small menus of every page (`Reports.dc.html:146-152`): a titled panel of 34 px rows, a tick
//! on the chosen one. The page handles the picks and mostly keeps a [`Menu`]; Down and Up walk the
//! rows, Esc or a press outside closes it.
use crate::ui::Clickable as _;
use gpui_kit::{
    Anchor, App, BoxShadow, ClickEvent, Div, ElementId, FocusHandle, MouseButton, MouseDownEvent,
    Pixels, Point, Rgba, Role, SharedString, Stateful, Window, anchored, deferred, div, point,
    prelude::*, transparent_black,
};

use super::{NextIssue, PageDown, PageEnd, PageStart, PageUp, PreviousIssue, Workspace};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    ui::{
        self,
        tokens::{FOCUS_RING, PageColors},
    },
};

/// Which of a page's menus is open, and the focus of its rows.
pub(super) struct Menu<K> {
    open: Option<K>,
    rows: Vec<FocusHandle>,
    /// The menu a press outside closed and where, so the same press on its button doesn't reopen
    /// it.
    closed_at: Option<(K, Point<Pixels>)>,
}

impl<K: Copy + PartialEq> Menu<K> {
    pub(super) fn new() -> Self {
        Self {
            open: None,
            rows: Vec::new(),
            closed_at: None,
        }
    }

    pub(super) fn is_open(&self, kind: K) -> bool {
        self.open == Some(kind)
    }

    /// The menu that is open, if any.
    pub(super) fn kind(&self) -> Option<K> {
        self.open
    }

    pub(super) fn rows(&self) -> &[FocusHandle] {
        &self.rows
    }

    /// Opens `kind` with `count` rows, the one at `focused` focused.
    pub(super) fn open(
        &mut self,
        kind: K,
        count: usize,
        focused: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open = Some(kind);
        self.closed_at = None;
        self.rows = (0..count).map(|_| cx.focus_handle()).collect();
        if let Some(row) = self.rows.get(focused) {
            row.focus(window, cx);
        }
    }

    /// The menu that was open, if any.
    pub(super) fn close(&mut self) -> Option<K> {
        self.rows.clear();
        self.open.take()
    }

    /// Notes the press outside, at `at`, that is closing the menu.
    pub(super) fn pressed_outside(&mut self, at: Point<Pixels>) {
        self.closed_at = self.open.map(|kind| (kind, at));
    }

    /// The menu that the press going down at `at` just closed.
    pub(super) fn closed_by(&mut self, at: Point<Pixels>) -> Option<K> {
        let (kind, closed) = self.closed_at.take()?;
        (closed == at).then_some(kind)
    }

    /// The menu that `event`, a click on a button, just closed as a press outside.
    pub(super) fn just_closed(&mut self, event: &ClickEvent) -> Option<K> {
        let (kind, at) = self.closed_at.take()?;
        same_press(Some(at), event).then_some(kind)
    }

    /// Down and Up, round the ends.
    pub(super) fn step(&self, forward: bool, window: &mut Window, cx: &mut App) {
        step(&self.rows, forward, window, cx);
    }
}

/// True when `event` is the press that went down at `at`.
pub(super) fn same_press(at: Option<Point<Pixels>>, event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Mouse(click) if at == Some(click.down.position))
}

/// Focuses the row after the focused one, or before it, round the ends; the first when none is.
/// Returns its place.
pub(super) fn step<'a>(
    rows: impl IntoIterator<Item = &'a FocusHandle>,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> usize {
    let rows: Vec<_> = rows.into_iter().collect();
    let count = rows.len();
    let next = match rows.iter().position(|row| row.is_focused(window)) {
        None => 0,
        Some(at) if forward => (at + 1) % count,
        Some(at) => (at + count - 1) % count,
    };
    if let Some(row) = rows.get(next) {
        row.focus(window, cx);
    }
    next
}

/// What stands before a row's name.
#[derive(Clone, Copy, Default)]
pub(super) enum Mark {
    #[default]
    None,
    Icon(Icon),
    Dot(Rgba),
}

/// One row's text: its name with a mark before it, a second line under it, and a quiet hint at
/// its end.
#[derive(Default)]
pub(super) struct Text {
    pub(super) name: String,
    pub(super) sub: Option<String>,
    pub(super) hint: String,
    pub(super) mark: Mark,
    /// Red, for a row that deletes.
    pub(super) danger: bool,
}

/// A row's box. The caller adds what it shows and the click.
pub(super) fn row(
    id: impl Into<ElementId>,
    selector: impl FnOnce() -> String,
    label: impl Into<SharedString>,
    focus: Option<&FocusHandle>,
    page: &PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(selector)
        .role(Role::MenuItem)
        .aria_label(label)
        .when_some(focus, InteractiveElement::track_focus)
        .w_full()
        .min_h(px(34.))
        .flex()
        .items_center()
        .gap(px(9.))
        .px(px(8.))
        .py(px(3.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .text_size(px(13.))
        .text_color(page.tx)
        .clickable()
        .hover(|row| row.bg(page.hov))
        .focus(|row| row.bg(page.hov))
        // In dark, `hov` alone hardly shows on a menu.
        .focus_visible(|row| row.border_color(FOCUS_RING))
}

/// The tick at a row's end; it keeps its place when the row is not chosen.
pub(super) fn tick(chosen: bool, page: &PageColors) -> Div {
    div()
        .opacity(if chosen { 1. } else { 0. })
        .child(ui::icon(Icon::Check, 14., page.tx))
}

/// One row. The caller adds the click; `id` is also its test selector.
pub(super) fn item(
    id: impl Into<SharedString>,
    focus: Option<&FocusHandle>,
    text: Text,
    chosen: bool,
    page: &PageColors,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.to_string();
    let (ink, icon_ink) = if text.danger {
        (page.bad_fg, page.bad_fg)
    } else {
        (page.tx, page.mu)
    };
    row(id, move || selector, text.name.clone(), focus, page)
        .text_color(ink)
        .map(|row| match text.mark {
            Mark::None => row,
            Mark::Icon(icon) => row.child(ui::icon(icon, 15., icon_ink)),
            Mark::Dot(colour) => {
                row.child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
            }
        })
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
        .child(tick(chosen, page))
}

/// Walks the open menu's rows, forward or back.
pub(super) type Step = fn(&mut Workspace, bool, &mut Window, &mut Context<Workspace>);

/// A menu's box; Down and Up run `step`. The caller adds the title, the rows and what closes it.
pub(super) fn surface(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    width: f32,
    page: &PageColors,
    step: Step,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Menu)
        .aria_label(label)
        .key_context(CONTEXT)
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
        .on_action(cx.listener(move |this, _: &NextIssue, window, cx| {
            step(this, true, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &PreviousIssue, window, cx| {
            step(this, false, window, cx);
        }))
        // The page behind an open menu stays still.
        .on_action(|_: &PageUp, _, _| {})
        .on_action(|_: &PageDown, _, _| {})
        .on_action(|_: &PageStart, _, _| {})
        .on_action(|_: &PageEnd, _, _| {})
}

/// The quiet title over a menu's rows.
pub(super) fn title(text: impl Into<SharedString>, page: &PageColors) -> Div {
    div()
        .px(px(9.))
        .pt(px(6.))
        .pb(px(5.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(text.into())
}

/// A box with its title. The caller adds the rows and `on_mouse_down_out`.
pub(super) fn panel(
    name: impl Into<SharedString>,
    width: f32,
    page: &PageColors,
    step: Step,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let name = name.into();
    surface(name.clone(), name.clone(), width, page, step, cx).child(title(name, page).truncate())
}

/// Where the keys walk an open menu, also in a dialog, which takes no other keys.
pub(super) const CONTEXT: &str = "Choices";

/// Which edges of the button and its menu are level.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

/// `panel` 6 px under a button `height` px tall. Goes in the button's `relative()` wrapper.
pub(super) fn under(height: f32, side: Side, panel: impl IntoElement + 'static) -> Div {
    let (place, anchor) = match side {
        Side::Left => (div().left_0(), Anchor::TopLeft),
        Side::Right => (div().right_0(), Anchor::TopRight),
    };
    place.absolute().top(px(height + 6.)).child(deferred(
        anchored()
            .anchor(anchor)
            .snap_to_window_with_margin(px(8.))
            .child(motion::pop_in("menu-in", panel)),
    ))
}

/// `panel` 6 px over the top left of a button. Goes in the button's `relative()` wrapper.
pub(super) fn over(panel: impl IntoElement + 'static) -> Div {
    div().absolute().left_0().top(px(-6.)).child(deferred(
        anchored()
            .anchor(Anchor::BottomLeft)
            .snap_to_window_with_margin(px(8.))
            .child(motion::pop_in("menu-in", panel)),
    ))
}

/// Puts `panel` at its button, their `side` edges level, `gap` px under it, or over it when
/// `above`, with `close` run by a press anywhere else. The button's box must be `relative`.
pub(super) fn place(
    panel: Stateful<Div>,
    side: Side,
    above: bool,
    gap: f32,
    window: &Window,
    close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let view = window.viewport_size();
    let backdrop = div()
        .id("menu-backdrop")
        .w(view.width)
        .h(view.height)
        .occlude()
        .on_mouse_down(MouseButton::Left, close);
    let anchor = match (side, above) {
        (Side::Left, false) => Anchor::TopLeft,
        (Side::Left, true) => Anchor::BottomLeft,
        (Side::Right, false) => Anchor::TopRight,
        (Side::Right, true) => Anchor::BottomRight,
    };
    let edge = match side {
        Side::Left => div().absolute().left_0(),
        Side::Right => div().absolute().right_0(),
    };
    let edge = if above {
        edge.top(px(-gap))
    } else {
        edge.bottom(px(-gap))
    };
    div()
        .absolute()
        .inset_0()
        .child(deferred(
            anchored()
                .position(point(Pixels::ZERO, Pixels::ZERO))
                .child(backdrop),
        ))
        .child(
            edge.child(
                deferred(
                    anchored()
                        .anchor(anchor)
                        .snap_to_window_with_margin(px(8.))
                        .child(motion::pop_in("menu-in", panel)),
                )
                // Over a dialog, whose own fields have menus.
                .with_priority(3),
            ),
        )
}
