//! Milestones & releases (G then E): what the open project works towards and what it ships. The
//! list is at the left and the chosen one with its tasks at the right; whoever manages the project
//! makes, changes and archives them here.
use crate::ui::Clickable as _;
use std::{collections::HashMap, rc::Rc};

use domain::{Day, IssueId, MilestoneId, MilestoneKind, ProjectId, Reach, milestone_reach};
use gpui_kit::{
    AnyElement, Div, Entity, FocusHandle, FontWeight, Pixels, Point, Role, SharedString, Stateful,
    Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    relative,
};
use protocol::MilestoneRow;

use super::{
    NewMilestone, NewRelease, OpenMilestones, Workspace,
    people::kit as form,
    planning::today,
    project_header,
    sprints::{
        kit,
        lines::{Rows, Walk, lines},
        menu::Menus,
        rise,
    },
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

mod act;
mod card;
mod details;
mod edit;
mod filter;

pub(super) use edit::{field, labelled, layer};

/// A page narrower than this shows the list or the chosen one, not both.
const NARROW: f32 = 820.;

const KINDS: [MilestoneKind; 2] = [MilestoneKind::Goal, MilestoneKind::Release];

/// What the page says of each kind.
struct Words {
    /// "milestone", "release".
    one: &'static str,
    many: &'static str,
    /// Its name as a field and a tab: "Milestone", "Milestones".
    field: &'static str,
    tab: &'static str,
    new: &'static str,
    /// What one is, for somebody who has never made any.
    line: &'static str,
    none: &'static str,
    icon: Icon,
}

const fn words(kind: MilestoneKind) -> Words {
    match kind {
        MilestoneKind::Goal => Words {
            one: "milestone",
            many: "milestones",
            field: "Milestone",
            tab: "Milestones",
            new: "New milestone",
            line: "A milestone is a goal your team works towards by a date, such as “Beta ready”. \
                   It is reached once every task in it is done.",
            none: "No milestones yet",
            icon: Icon::Flag,
        },
        MilestoneKind::Release => Words {
            one: "release",
            many: "releases",
            field: "Release",
            tab: "Releases",
            new: "New release",
            line: "A release is a version you ship, such as “1.2”. Put the tasks that go out with \
                   it inside, then mark it as released on the day.",
            none: "No releases yet",
            icon: Icon::Release,
        },
    }
}

pub(super) struct Screen {
    pub(super) focus: FocusHandle,
    /// Which tab shows.
    kind: MilestoneKind,
    tabs: [FocusHandle; 2],
    pub(super) walk: Walk<MilestoneId>,
    /// The tasks of the one that shows.
    tasks: Walk<IssueId>,
    /// The one somebody chose; before that the first of the list shows.
    chosen: Option<MilestoneId>,
    /// The one that shows at the right.
    shown: Option<MilestoneId>,
    pub(super) menus: Menus,
    dialog: Option<edit::Dialog>,
    /// Narrows the page to those whose name or line holds it.
    search: Entity<InputState>,
    query: String,
    show: filter::Show,
    shows: [FocusHandle; 4],
    order: filter::Order,
    sort: FocusHandle,
    /// The headings somebody folded away (true) or opened.
    folds: HashMap<Reach, bool>,
    /// The one pressed with the right button, and where.
    aim: Option<(MilestoneId, Point<Pixels>)>,
    plan: Option<(Source, Rc<Plan>)>,
    /// The rows of those that showed, as `plan` has them.
    inside: HashMap<MilestoneId, Vec<Rc<card::Task>>>,
    _searched: Subscription,
}

/// What the plan is worked out from.
#[derive(PartialEq)]
struct Source {
    version: u64,
    project: ProjectId,
    kind: MilestoneKind,
    today: Day,
}

/// The open project's of one kind, and how many there are of each.
struct Plan {
    all: Vec<Rc<Planned>>,
    counts: [usize; 2],
}

/// One as the page draws it.
struct Planned {
    row: MilestoneRow,
    tasks: Vec<IssueId>,
    done: u32,
    total: u32,
    reach: Reach,
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenMilestones, window, cx| {
        this.open_milestones(window, cx);
    }))
    .on_action(cx.listener(|this, _: &NewMilestone, window, cx| {
        this.new_planned(MilestoneKind::Goal, window, cx);
    }))
    .on_action(cx.listener(|this, _: &NewRelease, window, cx| {
        this.new_planned(MilestoneKind::Release, window, cx);
    }))
}

impl Workspace {
    pub(super) fn open_milestones(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.milestones.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
            let searched = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.milestones
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            let screen = Screen {
                focus: cx.focus_handle(),
                kind: MilestoneKind::Goal,
                tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                walk: Walk::new(),
                tasks: Walk::new(),
                chosen: None,
                shown: None,
                menus: Menus::default(),
                dialog: None,
                search,
                query: String::new(),
                show: filter::Show::All,
                shows: [(); 4].map(|()| cx.focus_handle().tab_stop(true)),
                order: filter::Order::Soonest,
                sort: cx.focus_handle().tab_stop(true),
                folds: HashMap::new(),
                aim: None,
                plan: None,
                inside: HashMap::new(),
                _searched: searched,
            };
            screen.focus.focus(window, cx);
            self.milestones = Some(screen);
        }
        cx.notify();
    }

    /// The page, with `id` chosen on it.
    pub(super) fn show_milestone(
        &mut self,
        id: MilestoneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.engine.model().milestone(id).map(|row| row.kind);
        self.open_milestones(window, cx);
        let plan = kind.and_then(|kind| self.milestone_plan(kind));
        let found = plan.and_then(|plan| plan.all.iter().find(|one| one.row.id == id).cloned());
        let reach = found.map(|one| one.reach);
        if let (Some(screen), Some(kind)) = (&mut self.milestones, kind) {
            screen.kind = kind;
            screen.chosen = Some(id);
            screen.show = filter::Show::All;
            if let Some(reach) = reach {
                screen.folds.insert(reach, false);
            }
            cx.notify();
        }
    }

    /// The page with the milestones or the releases of the project that `issue` is in.
    pub(super) fn show_plan(
        &mut self,
        issue: IssueId,
        kind: MilestoneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.engine.model().issue(issue).map(|row| row.project) else {
            return;
        };
        if self.panel.is_some() {
            self.close_sheet(window, cx);
        }
        if self.selected != Some(project) {
            self.select_project(project, window, cx);
        }
        self.open_milestones(window, cx);
        self.show_planned(kind, cx);
    }

    /// True if the page was open; the issues come back.
    pub(super) fn close_milestones(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.milestones.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// J and K: the next or previous task where a task has the keyboard, else the next or previous
    /// milestone.
    pub(super) fn step_milestones(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.milestones.as_ref().map(|screen| screen.kind) else {
            return;
        };
        let plan = self.milestone_plan(kind);
        let (Some(plan), Some(screen)) = (plan, &mut self.milestones) else {
            return;
        };
        if let Some(task) = screen.tasks.current(window)
            && let Some(rows) = screen.shown.and_then(|id| screen.inside.get(&id))
            && rows.iter().any(|row| row.id == task)
        {
            let order: Vec<_> = rows.iter().map(|task| task.id).collect();
            return screen.tasks.step(&order, delta, window, cx);
        }
        let sections = screen.sections(&plan.all).into_iter();
        let rows = sections.filter(|section| section.open);
        let order: Vec<_> = rows
            .flat_map(|section| section.rows)
            .map(|one| one.row.id)
            .collect();
        screen.walk.step(&order, delta, window, cx);
        screen.chosen = screen.walk.current(window).or(screen.chosen);
    }

    fn show_planned(&mut self, kind: MilestoneKind, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.milestones
            && screen.kind != kind
        {
            screen.kind = kind;
            screen.chosen = None;
            cx.notify();
        }
    }

    /// The open project's of one kind, worked out again only when something changed.
    fn milestone_plan(&mut self, kind: MilestoneKind) -> Option<Rc<Plan>> {
        let source = Source {
            version: self.engine.watch().borrow().version,
            project: self.selected?,
            kind,
            today: today(),
        };
        if let Some((from, plan)) = &self.milestones.as_ref()?.plan
            && *from == source
        {
            return Some(plan.clone());
        }
        let plan = Rc::new(self.read_milestones(&source));
        let screen = self.milestones.as_mut()?;
        screen.plan = Some((source, plan.clone()));
        screen.inside.clear();
        Some(plan)
    }

    fn read_milestones(&self, from: &Source) -> Plan {
        let model = self.engine.model();
        let mut tasks = model.tasks_by(from.kind);
        let all = model.planned(from.project, from.kind).into_iter();
        let all: Vec<_> = all
            .map(|row| {
                let tasks = tasks.remove(&row.id).unwrap_or_default();
                let (done, total) = model.progress_of(&tasks);
                let dates = (row.target, row.released);
                Rc::new(Planned {
                    reach: milestone_reach(from.kind, dates, (done, total), from.today),
                    tasks: tasks.iter().map(|task| task.id).collect(),
                    row: row.clone(),
                    done,
                    total,
                })
            })
            .collect();
        let counts = KINDS.map(|kind| {
            if kind == from.kind {
                all.len()
            } else {
                model.planned(from.project, kind).len()
            }
        });
        Plan { all, counts }
    }

    /// The task rows of the one that shows, made once per change.
    fn rows_inside(&mut self, one: &Planned) -> Vec<Rc<card::Task>> {
        let id = one.row.id;
        let kept = (self.milestones.as_ref()).and_then(|screen| screen.inside.get(&id));
        if let Some(rows) = kept {
            return rows.clone();
        }
        let rows = {
            let model = self.engine.model();
            let slots = project_header::avatar_slots(&model);
            let tasks = one.tasks.iter().filter_map(|id| model.issue(*id));
            card::tasks(&model, &tasks.collect::<Vec<_>>(), &slots)
        };
        if let Some(screen) = &mut self.milestones {
            screen.inside.insert(id, rows.clone());
        }
        rows
    }

    fn fold_reach(&mut self, reach: Reach, away: bool, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.milestones {
            screen.folds.insert(reach, away);
            cx.notify();
        }
    }
}

const fn heading(reach: Reach, kind: MilestoneKind) -> &'static str {
    match (reach, kind) {
        (Reach::Late, _) => "Late",
        (Reach::Upcoming, _) => "Upcoming",
        (Reach::Undated, _) => "No date yet",
        (Reach::Reached, MilestoneKind::Goal) => "Reached",
        (Reach::Reached, MilestoneKind::Release) => "Released",
    }
}

/// The page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let kind = this.milestones.as_ref()?.kind;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let may = this.may_set_dates(project);
    let plan = this.milestone_plan(kind)?;
    let new = may.then(|| new_button("milestones-new", kind, &page, cx).into_any_element());
    let header = project_header::top(this, project, ("milestones-team", new), window, &p, cx);
    let none = plan.all.is_empty();
    let mut bar = tabs(this, kind, plan.counts, &p, cx);
    if !none {
        bar = bar.children(filter::bar(this, &plan.all, window, &p, cx));
    }
    let body = if none {
        empty(kind, may, &page, cx).into_any_element()
    } else {
        panes(this, (kind, may), &plan, window, &p, cx)?
    };
    let menu = card::right_menu(this, &plan.all, may, &p, cx);
    let screen = this.milestones.as_ref()?;
    Some(
        div()
            .id("milestones")
            .key_context("Milestones")
            .track_focus(&screen.focus)
            .role(Role::Region)
            .aria_label("Milestones and releases")
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(px(22.))
            .px(px(28.))
            .pb(px(20.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(div().flex_none().child(header))
            .child(bar.flex_none())
            .child(body)
            .children(menu)
            .into_any_element(),
    )
}

fn new_button(
    id: &'static str,
    kind: MilestoneKind,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let new = words(kind).new;
    let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.new_planned(kind, window, cx);
    };
    form::primary(id, new, page, press, cx)
        .child(ui::icon(Icon::Plus, 14., page.onpri))
        .child(new)
}

/// Milestones or Releases, with how many there are.
fn tabs(
    this: &Workspace,
    now: MilestoneKind,
    counts: [usize; 2],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.milestones else {
        return div();
    };
    let tabs: Vec<_> = KINDS
        .into_iter()
        .zip(&screen.tabs)
        .zip(counts)
        .map(|((kind, focus), count)| {
            let words = words(kind);
            let on = kind == now;
            let id = SharedString::from(format!("milestones-tab-{}", words.many));
            let ink = if on { page.tx } else { page.mu };
            let label = format!("{}, {count}", words.tab);
            segmented::tab(id, label, on, focus, Size::Large, p.mode)
                .on_click(cx.listener(move |this, _, _, cx| this.show_planned(kind, cx)))
                .child(ui::icon(words.icon, 14., ink))
                .child(words.tab)
                .child(
                    div()
                        .font_features(theme::tabular())
                        .text_color(page.mu)
                        .child(count.to_string()),
                )
        })
        .collect();
    let label = "Milestones or releases";
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(px(10.))
        .child(
            segmented::track("milestones-tabs", label, Size::Large, p.mode)
                .mr_auto()
                .flex_none()
                .children(tabs),
        )
}

/// The page before the first one: what it is for, and the button that starts it.
fn empty(
    kind: MilestoneKind,
    may: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let words = words(kind);
    let next = if may {
        words.line.to_owned()
    } else {
        format!(
            "{} The project’s lead and the workspace’s admins make {}.",
            words.line, words.many
        )
    };
    let button = may.then(|| new_button("milestones-first", kind, page, cx));
    kit::card(page)
        .py(px(56.))
        .px(px(24.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .size(px(44.))
                .mb(px(8.))
                .rounded(px(12.))
                .bg(page.soft)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(words.icon, 20., page.tx3)),
        )
        .child(
            div()
                .id("milestones-none")
                .role(Role::Label)
                .aria_label(format!("{}. {next}", words.none))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(words.none),
        )
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(next),
        )
        .children(button.map(|button| div().mt(px(12.)).child(button)))
}

/// The list beside the one chosen in it. A narrow page has room for one of the two: the list until
/// somebody chooses, then that one with a way back.
fn panes(
    this: &mut Workspace,
    (kind, may): (MilestoneKind, bool),
    plan: &Plan,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let narrow = this.page_width(window) < NARROW;
    let screen = this.milestones.as_mut()?;
    let sections = screen.sections(&plan.all);
    let rows = || sections.iter().flat_map(|section| &section.rows);
    let chosen = rows().find(|one| Some(one.row.id) == screen.chosen);
    let first = || {
        let open = sections.iter().find(|section| section.open);
        open.and_then(|section| section.rows.first())
            .or_else(|| rows().next())
    };
    let one = if narrow {
        chosen
    } else {
        chosen.or_else(first)
    };
    let one = one.cloned();
    let id = one.as_ref().map(|one| one.row.id);
    if screen.shown != id {
        screen.shown = id;
        screen.tasks = Walk::new();
    }
    let details = one.map(|one| details::draw(this, &one, (may, narrow), p, cx));
    let list = (!narrow || details.is_none()).then(|| {
        let list = list(this, sections, kind, p, cx);
        if details.is_none() {
            list.flex_1()
        } else {
            list.flex_none().w(relative(0.4)).max_w(px(420.))
        }
    });
    let row = div()
        .id("planned")
        .flex_1()
        .min_h_0()
        .flex()
        .gap(px(16.))
        .children(list)
        .children(details);
    Some(rise("milestones-in", row, 0).into_any_element())
}

/// Late, Upcoming, No date yet and Reached: each folds away. Only the rows in view are drawn.
fn list(
    this: &mut Workspace,
    sections: Vec<filter::Section>,
    kind: MilestoneKind,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let card = kit::card(&page).overflow_hidden().flex().flex_col();
    let Some(scroll) = (this.milestones.as_ref()).map(|screen| screen.walk.scroll.clone()) else {
        return card;
    };
    if sections.is_empty() {
        return card.child(kit::nothing(
            "Nothing here",
            "Try a different filter or search.",
            &page,
        ));
    }
    let sections: Vec<_> = sections
        .into_iter()
        .map(|section| {
            let head = section_head(this, &section, kind, &page, cx);
            let rows = section.open.then(|| {
                lines(
                    Rows {
                        items: section.rows,
                        height: card::ROW,
                        id: |one| one.row.id,
                        walk: |this| this.milestones.as_mut().map(|screen| &mut screen.walk),
                    },
                    card::draw,
                    cx,
                )
            });
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(head)
                .children(rows)
        })
        .collect();
    let inside = div()
        .id("planned-list")
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .children(sections);
    card.child(kit::scrolled(&scroll, inside))
}

/// A heading with how many there are: a press folds its rows away or opens them.
fn section_head(
    this: &mut Workspace,
    section: &filter::Section,
    kind: MilestoneKind,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (reach, open) = (section.reach, section.open);
    let name = heading(reach, kind);
    let id = SharedString::from(format!("milestones-fold-{name}"));
    let focus = this.sidebar.keyed(&id, cx);
    let (selector, hov) = (id.to_string(), page.hov);
    let ink = if reach == Reach::Late {
        page.bad_fg
    } else {
        page.tx3
    };
    let label = format!("{name}, {}", section.count);
    let fold = div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_expanded(open)
        .track_focus(&focus)
        .h(px(28.))
        .pl(px(6.))
        .pr(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .items_center()
        .gap(px(7.))
        .clickable()
        .hover(move |fold| fold.bg(hov))
        .focus_visible(|fold| fold.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.fold_reach(reach, open, cx)))
        .child(motion::fold(
            ("milestones-chevron", reach as usize),
            open,
            12.,
            page.mu,
        ))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(name),
        )
        .child(
            div()
                .font_features(theme::tabular())
                .text_size(px(13.))
                .text_color(page.mu)
                .child(section.count.to_string()),
        );
    let head = div().id(name).role(Role::Heading).aria_label(label);
    div().flex().child(head.child(fold))
}

#[cfg(test)]
mod tests;
