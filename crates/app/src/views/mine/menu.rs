//! My tasks' menus: Group by, the compose bar's project and date, and the bulk bar's status
//! (`MyTasks.dc.html:175-181`).
use domain::{Day, ProjectId, week_start};
use gpui_kit::{
    Div, FocusHandle, FontWeight, MouseDownEvent, Stateful, Svg, Window, div, prelude::*,
};

use super::{
    super::{
        Workspace, menu,
        planning::{date_text, today},
    },
    work::{By, Key, STAGES},
};
use crate::{icons::Icon, scale::px, theme, ui, ui::tokens};

/// A menu, by the place of its button in `Work::buttons`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Group,
    Project,
    Due,
    Stage,
}

impl Kind {
    pub(super) const fn at(self) -> usize {
        match self {
            Self::Group => 0,
            Self::Project => 1,
            Self::Due => 2,
            Self::Stage => 3,
        }
    }
}

/// What a row does.
#[derive(Clone, Copy)]
enum Pick {
    By(By),
    Project(ProjectId),
    Due(Option<Day>),
    Stage(usize),
}

struct Item {
    name: String,
    hint: Option<String>,
    mark: Option<Div>,
    chosen: bool,
    pick: Pick,
}

/// The dates the compose bar offers (`MyTasks.dc.html:319`).
fn dates(today: Day) -> [(&'static str, Option<Day>); 5] {
    let monday = week_start(today).plus(7);
    [
        ("Today", Some(today)),
        ("Tomorrow", Some(today.plus(1))),
        ("Monday", Some(monday)),
        ("Next Friday", Some(monday.plus(4))),
        ("No date", None),
    ]
}

/// A project's dot, 8 px in a 16 px place.
fn dot(colour: &str, p: &theme::Palette) -> Div {
    div()
        .flex_none()
        .size(px(8.))
        .mx(px(4.))
        .rounded_full()
        .bg(theme::hex(colour, p.accent))
}

impl Workspace {
    fn work_menu_items(&self, kind: Kind, p: &theme::Palette) -> Vec<Item> {
        let Some(work) = self.work() else {
            return Vec::new();
        };
        let compose = work.compose.as_ref();
        let today = today();
        match kind {
            Kind::Group => By::ALL
                .into_iter()
                .map(|by| Item {
                    name: by.name().to_owned(),
                    hint: None,
                    mark: None,
                    chosen: work.by == by,
                    pick: Pick::By(by),
                })
                .collect(),
            Kind::Project => self
                .task_projects()
                .into_iter()
                .map(|(id, name, colour)| Item {
                    name,
                    hint: None,
                    mark: Some(dot(&colour, p)),
                    chosen: compose.is_some_and(|compose| compose.project == id),
                    pick: Pick::Project(id),
                })
                .collect(),
            Kind::Due => dates(today)
                .into_iter()
                .map(|(name, day)| Item {
                    name: name.to_owned(),
                    hint: day.map(|day| date_text(day, today)),
                    mark: None,
                    chosen: compose.is_some_and(|compose| compose.due == day),
                    pick: Pick::Due(day),
                })
                .collect(),
            Kind::Stage => STAGES
                .into_iter()
                .enumerate()
                .map(|(at, name)| Item {
                    name: name.to_owned(),
                    hint: None,
                    mark: Some(div().flex_none().child(stage_icon(at, p))),
                    chosen: false,
                    pick: Pick::Stage(at),
                })
                .collect(),
        }
    }

    pub(super) fn toggle_work_menu(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.work().is_some_and(|work| work.menu.is_open(kind)) {
            self.close_work_menu(window, cx);
            return;
        }
        let items = self.work_menu_items(kind, &theme::palette(cx));
        // Two dates can be the same day; the first of them takes the focus.
        let at = items.iter().position(|item| item.chosen).unwrap_or(0);
        if let Some(work) = self.work_mut() {
            work.menu.open(kind, items.len(), at, window, cx);
        }
        cx.notify();
    }

    /// True if a menu was open; focus goes back to its button.
    pub(in crate::views) fn close_work_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(work) = self.work_mut() else {
            return false;
        };
        let Some(kind) = work.menu.close() else {
            return false;
        };
        work.buttons[kind.at()].focus(window, cx);
        cx.notify();
        true
    }

    fn pick_work(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.close_work_menu(window, cx);
        match pick {
            Pick::By(by) => {
                if let Some(work) = self.work_mut() {
                    work.by = by;
                    work.folded.clear();
                }
            }
            Pick::Project(project) => {
                if let Some(compose) = self.work_mut().and_then(|work| work.compose.as_mut()) {
                    compose.project = project;
                }
                self.focus_compose(window, cx);
            }
            Pick::Due(due) => {
                if let Some(compose) = self.work_mut().and_then(|work| work.compose.as_mut()) {
                    compose.due = due;
                }
                self.focus_compose(window, cx);
            }
            Pick::Stage(stage) => {
                let ids = self.aimed(window, cx);
                self.put_in(&ids, Key::Stage(stage), cx);
                self.focus_mine(window, cx);
            }
        }
        cx.notify();
    }
}

/// A stage's 16 px glyph in its colour.
pub(super) fn stage_icon(at: usize, p: &theme::Palette) -> Svg {
    let icon = [
        Icon::StatusTodo,
        Icon::StatusDoing,
        Icon::StatusReview,
        Icon::StatusDone,
    ][at];
    ui::icon(icon, 16., tokens::page(p.mode).status_icons[at])
}

fn item_row(
    at: usize,
    item: Item,
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let pick = item.pick;
    menu::row(
        ("work-menu-item", at),
        move || format!("work-menu-{at}"),
        item.name.clone(),
        Some(focus),
        page,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        this.pick_work(pick, window, cx);
    }))
    .children(item.mark)
    .child(div().flex_1().min_w_0().truncate().child(item.name))
    .children(
        item.hint
            .map(|hint| div().text_size(px(12.)).text_color(page.mu).child(hint)),
    )
    .when(item.chosen, |row| {
        row.child(ui::icon(Icon::MarkDone, 14., page.tx))
    })
}

/// The open menu, if it is `kind`, at its button: under it, or over it when `above`. A press
/// anywhere else closes it. The button's box must be `relative`.
pub(super) fn render(
    this: &Workspace,
    kind: Kind,
    above: bool,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let work = this.work().filter(|work| work.menu.is_open(kind))?;
    let page = tokens::page(p.mode);
    let (title, width) = match kind {
        Kind::Group => ("Group by", 180.),
        Kind::Project => ("Project", 210.),
        Kind::Due => ("Due date", 200.),
        Kind::Stage => ("Status", 190.),
    };
    let rows: Vec<Stateful<Div>> = this
        .work_menu_items(kind, p)
        .into_iter()
        .zip(work.menu.rows())
        .enumerate()
        .map(|(at, (item, focus))| item_row(at, item, focus, &page, cx))
        .collect();
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(work) = this.work() {
            work.menu.step(forward, window, cx);
        }
    };
    let panel = menu::surface("work-menu", title, width, &page, walk, cx)
        .max_h(px(380.))
        .overflow_y_scroll()
        .font_weight(FontWeight::NORMAL)
        .child(menu::title(title, &page))
        .children(rows);
    let close = cx.listener(|this, _: &MouseDownEvent, window, cx| {
        this.close_work_menu(window, cx);
    });
    Some(menu::place(
        panel,
        menu::Side::Left,
        above,
        6.,
        window,
        close,
    ))
}
