//! The small menu a toolbar button, group button or bar opens on the Sprints, Backlog, GitHub and
//! Timeline pages (`pop`, `Sprints.dc.html`): one at a time, walked with the arrows, closed by Esc, a click
//! outside or its own button.
use std::rc::Rc;

use gpui_kit::{
    AnyElement, ClickEvent, Div, FocusHandle, MouseDownEvent, Pixels, Point, Rgba, ScrollHandle,
    SharedString, Stateful, Window, anchored, deferred, div, prelude::*,
};

use super::{
    super::{Workspace, menu},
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
    Dot(Rgba),
}

type Pick = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent trait of a row"
)]
pub(in crate::views) struct Row {
    name: SharedString,
    sub: Option<String>,
    mark: Mark,
    hint: String,
    on: bool,
    /// A line over it, starting a new set of rows.
    ruled: bool,
    danger: bool,
    /// The menu stays open after a click, for switches.
    keep: bool,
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
            hint: String::new(),
            on: false,
            ruled: false,
            danger: false,
            keep: false,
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

    /// Quiet text at its end.
    pub(in crate::views) fn hint(mut self, hint: String) -> Self {
        self.hint = hint;
        self
    }

    pub(in crate::views) const fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub(in crate::views) const fn ruled(mut self) -> Self {
        self.ruled = true;
        self
    }

    pub(in crate::views) const fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub(in crate::views) const fn keep(mut self) -> Self {
        self.keep = true;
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
    pub(in crate::views) title: SharedString,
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
    closed_at: Option<(SharedString, Point<Pixels>)>,
}

impl Workspace {
    fn page_menus(&mut self) -> Option<&mut Menus> {
        let sprints = self.sprints.as_mut().map(|screen| &mut screen.menus);
        let backlog = self.backlog.as_mut().map(|screen| &mut screen.menus);
        let github = self.github.as_mut().map(|screen| &mut screen.menus);
        let timeline = self.timeline.as_mut().map(|screen| &mut screen.menus);
        let milestones = self.milestones.as_mut().map(|screen| &mut screen.menus);
        sprints.or(backlog).or(github).or(milestones).or(timeline)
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
        let closed = menus.closed_at.take().filter(|(was, _)| was == id);
        if menu::same_press(closed.map(|(_, at)| at), event) {
            return;
        }
        if menus.open.as_ref().is_some_and(|open| open.id == *id) {
            self.close_page_menu(window, cx);
            return;
        }
        self.open_page_menu(id, window, cx);
    }

    /// Opens the menu of the button `id`; its first row takes the keyboard.
    pub(in crate::views) fn open_page_menu(
        &mut self,
        id: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menus) = self.page_menus() else {
            return;
        };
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
        let next = menu::step(open.rows.iter().map(|(_, row)| row), forward, window, cx);
        // The title is the panel's first child.
        open.scroll.scroll_to_item(next + 1);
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
) -> Option<Div> {
    let panel = panel(this, id, look, None, rows, p, cx)?;
    let side = if look.right {
        menu::Side::Right
    } else {
        menu::Side::Left
    };
    Some(menu::under(look.under, side, panel))
}

/// The menu `id` while it is open, at `at` in the window: a bar's own menu. `head` stands over its
/// rows.
pub(in crate::views) fn at(
    this: &mut Workspace,
    (id, at): (&str, Point<Pixels>),
    look: &Look,
    head: Option<AnyElement>,
    rows: impl FnOnce(&Workspace) -> Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let panel = panel(this, id, look, head, rows, p, cx)?;
    let menu = anchored()
        .position(at)
        .snap_to_window_with_margin(px(8.))
        .child(motion::pop_in("page-menu-in", panel));
    Some(deferred(menu).into_any_element())
}

fn panel(
    this: &mut Workspace,
    id: &str,
    look: &Look,
    head: Option<AnyElement>,
    rows: impl FnOnce(&Workspace) -> Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let open = |this: &mut Workspace| {
        this.page_menus()
            .is_some_and(|menus| menus.open.as_ref().is_some_and(|open| open.id == id))
    };
    if !open(this) {
        return None;
    }
    let rows = rows(this);
    let open = this.page_menus()?.open.as_mut()?;
    let mut kept = Vec::new();
    if !rows.is_empty() {
        std::mem::swap(&mut kept, &mut open.rows);
    }
    for row in &rows {
        let label = row.label();
        // The first row takes the handle the menu opened with, which has no label yet.
        let known = kept
            .iter()
            .position(|(known, _)| *known == label || known.is_empty());
        let focus = known.map_or_else(|| cx.focus_handle(), |at| kept.swap_remove(at).1);
        open.rows.push((label, focus));
    }
    let page = tokens::page(p.mode);
    let items = rows
        .into_iter()
        .zip(open.rows.clone())
        .enumerate()
        .map(|(at, (row, (_, focus)))| item(at, row, &focus, p, cx))
        .collect::<Vec<_>>();
    let walk = Workspace::step_page_menu;
    let panel = menu::surface("page-menu", look.title.clone(), look.width, &page, walk, cx)
        .debug_selector(|| "page-menu".to_owned())
        .overflow_y_scroll()
        .track_scroll(&open.scroll)
        .max_h(px(380.))
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            if let Some(menus) = this.page_menus() {
                let open = menus.open.as_ref();
                menus.closed_at = open.map(|open| (open.id.clone(), event.position));
            }
            this.close_page_menu(window, cx);
        }))
        // One child, so rows count from the second.
        .child(
            div()
                .flex_none()
                .child(menu::title(look.title.clone(), &page).truncate())
                .children(head),
        )
        .children(items);
    Some(panel)
}

fn item(at: usize, row: Row, focus: &FocusHandle, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let label = row.label();
    let Row {
        name,
        sub,
        mark,
        hint,
        on,
        ruled,
        danger,
        keep,
        pick,
    } = row;
    let (ink, quiet) = if danger {
        (page.bad_fg, page.bad_fg)
    } else {
        (page.tx, page.mu)
    };
    let mark = match mark {
        Mark::None => None,
        Mark::Icon(icon) => Some(ui::icon(icon, 15., quiet).into_any_element()),
        Mark::Dot(colour) => Some(
            div()
                .flex_none()
                .size(px(8.))
                .rounded_full()
                .bg(colour)
                .into_any_element(),
        ),
        Mark::Face(person) => Some(kit::face(Some(&person), 22., p).into_any_element()),
    };
    let line = menu::row(
        ("page-menu-item", at),
        move || format!("page-menu-{at}"),
        label,
        Some(focus),
        &page,
    )
    .flex_none()
    .text_color(ink)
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
    .when(!hint.is_empty(), |row| {
        row.child(
            div()
                .flex_none()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(hint),
        )
    })
    .when(on, |row| row.child(ui::icon(Icon::Check, 14., page.tx)))
    .on_click(cx.listener(move |this, _, window, cx| {
        if !keep {
            this.close_page_menu(window, cx);
        }
        pick(this, window, cx);
    }));
    div()
        .flex_none()
        .when(ruled, |set| {
            set.mt(px(4.)).pt(px(4.)).border_t_1().border_color(page.b1)
        })
        .child(line)
}
