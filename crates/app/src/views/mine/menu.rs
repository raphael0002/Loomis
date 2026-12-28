//! My tasks' menus: Group by and Sort by, the compose bar's project and date, and the bulk bar's
//! status (`MyTasks.dc.html:175-181`).
use domain::{Day, Layout, ProjectId, week_start};
use gpui_kit::{
    AnyElement, App, Div, FocusHandle, FontWeight, MouseDownEvent, Role, Stateful, Window, div,
    prelude::*,
};

use super::{
    super::{
        Workspace,
        list::GroupKey,
        menu,
        planning::{date_text, today},
    },
    work::{By, STAGES, Sort},
};
use crate::{
    components::scroller::Scroller, icons::Icon, scale::px, theme, theme::StatusLook, ui,
    ui::tokens,
};

/// A menu, by the place of its button in `Work::buttons`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// What the list's groups go by, then the order in them; the board has only the order.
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
    Sort(Sort),
    Project(ProjectId),
    Due(Option<Day>),
    Stage(StatusLook),
}

struct Item {
    name: String,
    hint: Option<String>,
    mark: Option<AnyElement>,
    chosen: bool,
    pick: Pick,
}

const SORT: &str = "Sort by";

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
    fn work_menu_items(&self, kind: Kind, p: &theme::Palette, cx: &App) -> Vec<Item> {
        let Some(work) = self.work() else {
            return Vec::new();
        };
        let compose = work.compose.as_ref();
        let today = today();
        match kind {
            Kind::Group => {
                let by = By::ALL.into_iter().filter(|_| work.layout == Layout::List);
                by.map(|by| (by.name(), work.by == by, Pick::By(by)))
                    .chain(Sort::ALL.map(|sort| (sort.name(), work.sort == sort, Pick::Sort(sort))))
                    .map(|(name, chosen, pick)| Item {
                        name: name.to_owned(),
                        hint: None,
                        mark: None,
                        chosen,
                        pick,
                    })
                    .collect()
            }
            Kind::Project => self
                .task_projects()
                .into_iter()
                .map(|(id, name, colour)| Item {
                    name,
                    hint: None,
                    mark: Some(dot(&colour, p).into_any_element()),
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
                .map(|(at, (stage, name))| Item {
                    name: name.to_owned(),
                    hint: None,
                    mark: Some(
                        theme::status_icon(("work-stage", at), stage, cx).into_any_element(),
                    ),
                    chosen: false,
                    pick: Pick::Stage(stage),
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
        let items = self.work_menu_items(kind, &theme::palette(cx), cx);
        // Two dates can be the same day; the first of them takes the focus.
        let at = items.iter().position(|item| item.chosen).unwrap_or(0);
        if let Some(work) = self.work_mut() {
            work.menu.open(kind, items.len(), at, window, cx);
        }
        cx.notify();
    }

    /// Shift+G on the board: the list comes back, as only its groups can change.
    pub(super) fn open_group_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_layout(Layout::List, window, cx);
        self.toggle_work_menu(Kind::Group, window, cx);
    }

    /// Shift+O: the same menu, on the order now.
    pub(super) fn open_sort_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_work_menu(Kind::Group, window, cx);
        let Some(work) = self.work() else {
            return;
        };
        let at = Sort::ALL.iter().position(|sort| *sort == work.sort);
        let rows = work.menu.rows();
        let first = rows.len().saturating_sub(Sort::ALL.len());
        if let Some(row) = at.and_then(|at| rows.get(first + at)) {
            row.focus(window, cx);
        }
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
                    self.list.unfold();
                }
            }
            Pick::Sort(sort) => {
                if let Some(work) = self.work_mut() {
                    work.sort = sort;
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
                let ids = self.aimed(window);
                self.put_in(&ids, GroupKey::Stage(stage), cx);
                self.focus_mine(window, cx);
            }
        }
        cx.notify();
    }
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

/// The open menu, if it is `kind`, under its button. A press anywhere else closes it. The
/// button's box must be `relative`.
pub(super) fn render(
    this: &Workspace,
    kind: Kind,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let work = this.work().filter(|work| work.menu.is_open(kind))?;
    let page = tokens::page(p.mode);
    let (title, width) = match kind {
        Kind::Group if work.layout == Layout::Board => (SORT, 180.),
        Kind::Group => ("Group by", 180.),
        Kind::Project => ("Project", 210.),
        Kind::Due => ("Due date", 200.),
        Kind::Stage => ("Status", 190.),
    };
    let mut sorts = false;
    let mut rows: Vec<AnyElement> = Vec::new();
    let items = this.work_menu_items(kind, p, cx);
    for (at, (item, focus)) in items.into_iter().zip(work.menu.rows()).enumerate() {
        if matches!(item.pick, Pick::Sort(_)) && !std::mem::replace(&mut sorts, true) && at > 0 {
            rows.push(menu::title(SORT, &page).into_any_element());
        }
        rows.push(item_row(at, item, focus, &page, cx).into_any_element());
    }
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(work) = this.work() {
            work.menu.step(forward, window, cx);
        }
    };
    let panel = menu::surface("work-menu", title, width, &page, walk, cx)
        .font_weight(FontWeight::NORMAL)
        .child(menu::title(title, &page))
        .child(
            Scroller::new("work-menu-rows", Role::Group, title, page.menu)
                .most(px(380.))
                .children(rows),
        );
    let close = cx.listener(|this, _: &MouseDownEvent, window, cx| {
        this.close_work_menu(window, cx);
    });
    Some(menu::place(
        panel,
        menu::Side::Left,
        false,
        6.,
        window,
        close,
    ))
}
