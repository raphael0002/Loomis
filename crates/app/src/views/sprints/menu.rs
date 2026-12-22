//! The small menu a toolbar or group button opens under itself on the Sprints and Backlog pages
//! (`pop`, `Sprints.dc.html`): one at a time, walked with the arrows, closed by Esc, a click
//! outside or its own button.
use std::rc::Rc;

use gpui_kit::{
    Anchor, AnyElement, BoxShadow, ClickEvent, FocusHandle, MouseDownEvent, Pixels, Point, Role,
    ScrollHandle, SharedString, Stateful, Window, anchored, deferred, div, prelude::*,
};

use super::{
    super::{NextIssue, PreviousIssue, Workspace},
    kit::{self, Person},
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
};

/// What stands before a row's name.
pub(in crate::views) enum Mark {
    None,
    Icon(Icon),
    Face(Person),
}

type Pick = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

pub(in crate::views) struct Row {
    name: SharedString,
    sub: Option<String>,
    mark: Mark,
    on: bool,
    pick: Pick,
}

impl Row {
    pub(in crate::views) fn new(
        name: impl Into<SharedString>,
        pick: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            sub: None,
            mark: Mark::None,
            on: false,
            pick: Rc::new(pick),
        }
    }

    pub(in crate::views) fn sub(mut self, sub: String) -> Self {
        self.sub = Some(sub);
        self
    }

    pub(in crate::views) fn mark(mut self, mark: Mark) -> Self {
        self.mark = mark;
        self
    }

    pub(in crate::views) const fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    fn label(&self) -> SharedString {
        let sub = self.sub.as_ref();
        sub.map_or_else(
            || self.name.clone(),
            |sub| format!("{}, {sub}", self.name).into(),
        )
    }
}

/// How a menu shows: its title and width, whether its right edge or its left one lines up with
/// its button, and that button's height.
pub(in crate::views) struct Look {
    pub(in crate::views) title: &'static str,
    pub(in crate::views) width: f32,
    pub(in crate::views) right: bool,
    pub(in crate::views) under: f32,
}

struct Open {
    /// The button that opened it.
    id: SharedString,
    /// Each row by its label, so a row that a sync moves keeps the keyboard.
    rows: Vec<(SharedString, FocusHandle)>,
    back: Option<FocusHandle>,
    scroll: ScrollHandle,
}

/// A page's menus.
#[derive(Default)]
pub(in crate::views) struct Menus {
    open: Option<Open>,
    /// Where the press that closed the last one landed, so its own button does not reopen it.
    closed_at: Option<Point<Pixels>>,
}

impl Workspace {
    fn page_menus(&mut self) -> Option<&mut Menus> {
        let sprints = self.sprints.as_mut().map(|screen| &mut screen.menus);
        let backlog = self.backlog.as_mut().map(|screen| &mut screen.menus);
        let github = self.github.as_mut().map(|screen| &mut screen.menus);
        sprints.or(backlog).or(github)
    }

    /// The button `id`: opens its menu, or closes it, unless this same press already closed it.
    pub(in crate::views) fn press_menu(
        &mut self,
        id: &SharedString,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menus) = self.page_menus() else {
            return;
        };
        let closed = menus.closed_at.take();
        if let ClickEvent::Mouse(click) = event
            && closed == Some(click.down.position)
        {
            return;
        }
        if menus.open.as_ref().is_some_and(|open| open.id == *id) {
            self.close_page_menu(window, cx);
            return;
        }
        let first = cx.focus_handle();
        menus.open = Some(Open {
            id: id.clone(),
            rows: vec![(SharedString::default(), first.clone())],
            back: window.focused(cx),
            scroll: ScrollHandle::new(),
        });
        first.focus(window, cx);
        cx.notify();
    }

    /// True if a page's menu was open; focus goes back to its button.
    pub(in crate::views) fn close_page_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(open) = self.page_menus().and_then(|menus| menus.open.take()) else {
            return false;
        };
        if let Some(back) = open.back {
            back.focus(window, cx);
        }
        cx.notify();
        true
    }

    /// Down and Up walk the open menu's rows, round the ends.
    fn step_page_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.page_menus().and_then(|menus| menus.open.as_ref()) else {
            return;
        };
        let count = open.rows.len();
        let next = match open.rows.iter().position(|(_, row)| row.is_focused(window)) {
            None => 0,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        };
        // The title is the panel's first child.
        open.scroll.scroll_to_item(next + 1);
        open.rows[next].1.clone().focus(window, cx);
        cx.notify();
    }
}

/// The menu of the button `id` while it is open. The button and this sit in one `relative`
/// wrapper.
pub(in crate::views) fn under(
    this: &mut Workspace,
    id: &str,
    look: &Look,
    rows: impl FnOnce(&Workspace) -> Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = |this: &mut Workspace| {
        this.page_menus()
            .is_some_and(|menus| menus.open.as_ref().is_some_and(|open| open.id == id))
    };
    if !open(this) {
        return None;
    }
    let rows = rows(this);
    let open = this.page_menus()?.open.as_mut()?;
    let mut held = Vec::new();
    if !rows.is_empty() {
        std::mem::swap(&mut held, &mut open.rows);
    }
    for row in &rows {
        let label = row.label();
        // The first row takes the handle the menu opened with, which has no label yet.
        let known = held
            .iter()
            .position(|(known, _)| *known == label || known.is_empty());
        let focus = known.map_or_else(|| cx.focus_handle(), |at| held.swap_remove(at).1);
        open.rows.push((label, focus));
    }
    let page = tokens::page(p.mode);
    let items = rows
        .into_iter()
        .zip(open.rows.clone())
        .enumerate()
        .map(|(at, (row, (_, focus)))| item(at, row, &focus, p, cx))
        .collect::<Vec<_>>();
    let panel = div()
        .id("page-menu")
        .role(Role::Menu)
        .aria_label(look.title)
        .occlude()
        .overflow_y_scroll()
        .track_scroll(&open.scroll)
        .w(px(look.width))
        .max_h(px(380.))
        .p(px(5.))
        .rounded(px(12.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            if let Some(menus) = this.page_menus() {
                menus.closed_at = Some(event.position);
            }
            this.close_page_menu(window, cx);
        }))
        .on_action(cx.listener(|this, _: &NextIssue, window, cx| {
            this.step_page_menu(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousIssue, window, cx| {
            this.step_page_menu(false, window, cx);
        }))
        .child(
            div()
                .px(px(9.))
                .pt(px(6.))
                .pb(px(5.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(look.title),
        )
        .children(items);
    let (place, anchor) = if look.right {
        (div().right_0(), Anchor::TopRight)
    } else {
        (div().left_0(), Anchor::TopLeft)
    };
    Some(
        place
            .absolute()
            .top(px(look.under + 6.))
            .child(deferred(
                anchored()
                    .anchor(anchor)
                    .snap_to_window_with_margin(px(8.))
                    .child(motion::pop_in("page-menu-in", panel)),
            ))
            .into_any_element(),
    )
}

fn item(
    at: usize,
    row: Row,
    focus: &FocusHandle,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<gpui_kit::Div> {
    let page = tokens::page(p.mode);
    let label = row.label();
    let Row {
        name,
        sub,
        mark,
        on,
        pick,
    } = row;
    let mark = match mark {
        Mark::None => None,
        Mark::Icon(icon) => Some(ui::icon(icon, 15., page.mu).into_any_element()),
        Mark::Face(person) => Some(kit::face(Some(&person), 22., 9., p).into_any_element()),
    };
    div()
        .id(("page-menu-item", at))
        .debug_selector(move || format!("page-menu-{at}"))
        .role(Role::MenuItem)
        .aria_label(label)
        .track_focus(focus)
        .flex_none()
        .w_full()
        .min_h(px(34.))
        .px(px(9.))
        .py(px(4.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(page.tx)
        .cursor_pointer()
        .hover(move |row| row.bg(page.hov))
        .focus(move |row| row.bg(page.hov))
        .children(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().child(name))
                .children(sub.map(|sub| {
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .truncate()
                        .child(sub)
                })),
        )
        .when(on, |row| row.child(ui::icon(Icon::Check, 14., page.tx)))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_page_menu(window, cx);
            pick(this, window, cx);
        }))
}
