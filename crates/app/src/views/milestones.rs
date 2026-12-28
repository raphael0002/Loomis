//! Milestones & releases (G then E): what the open project works towards and what it ships. Each
//! opens to its tasks; whoever manages the project makes, changes and archives them here.
use std::collections::{BTreeMap, HashSet};

use domain::{Day, IssueId, MilestoneId, MilestoneKind, ProjectId, Reach, milestone_reach};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
};
use protocol::MilestoneRow;

use super::{
    NewMilestone, NewRelease, OpenMilestones, Workspace,
    people::kit as form,
    planning::today,
    sprints::{kit, lines::Walk, menu::Menus, rise},
    team,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

mod act;
mod card;
mod edit;

pub(super) use edit::layer;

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
    /// The tasks inside the open ones.
    tasks: Walk<IssueId>,
    open: HashSet<MilestoneId>,
    pub(super) menus: Menus,
    dialog: Option<edit::Dialog>,
}

/// One as the page draws it.
struct Planned {
    row: MilestoneRow,
    tasks: Vec<card::Task>,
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
            let walk = Walk::new();
            let mut tasks = Walk::new();
            // Both are rows of one page.
            tasks.scroll = walk.scroll.clone();
            let screen = Screen {
                focus: cx.focus_handle(),
                kind: MilestoneKind::Goal,
                tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                walk,
                tasks,
                open: HashSet::new(),
                menus: Menus::default(),
                dialog: None,
            };
            screen.focus.focus(window, cx);
            self.milestones = Some(screen);
        }
        cx.notify();
    }

    /// The page, with `id` open on it.
    pub(super) fn show_milestone(
        &mut self,
        id: MilestoneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.engine.model().milestone(id).map(|row| row.kind);
        self.open_milestones(window, cx);
        if let (Some(screen), Some(kind)) = (&mut self.milestones, kind) {
            screen.kind = kind;
            screen.open.insert(id);
            cx.notify();
        }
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
        let planned = self.planned(kind);
        let Some(screen) = &mut self.milestones else {
            return;
        };
        if let Some(task) = screen.tasks.current(window) {
            let inside = planned
                .iter()
                .find(|one| one.tasks.iter().any(|inside| inside.id == task));
            if let Some(one) = inside {
                let order: Vec<_> = one.tasks.iter().map(|task| task.id).collect();
                return screen.tasks.step(&order, delta, window, cx);
            }
        }
        let order: Vec<_> = planned.iter().map(|one| one.row.id).collect();
        screen.walk.step(&order, delta, window, cx);
    }

    fn show_planned(&mut self, kind: MilestoneKind, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.milestones {
            screen.kind = kind;
            cx.notify();
        }
    }

    /// The open project's of one kind: late ones first, then by date, the reached ones last.
    fn planned(&self, kind: MilestoneKind) -> Vec<Planned> {
        let Some(project) = self.selected else {
            return Vec::new();
        };
        let day = today();
        let model = self.engine.model();
        let slots = super::project_header::avatar_slots(&model);
        let mut all: Vec<_> = model
            .planned(project, kind)
            .into_iter()
            .map(|row| {
                let tasks = model.tasks_of(row);
                let (done, total) = model.progress_of(&tasks);
                let dates = (row.target, row.released);
                Planned {
                    reach: milestone_reach(kind, dates, (done, total), day),
                    tasks: card::tasks(&model, &tasks, &slots),
                    row: row.clone(),
                    done,
                    total,
                }
            })
            .collect();
        all.sort_by_key(|one| {
            let target = one.row.target.map_or(i32::MAX, Day::days);
            // The newest release first.
            let went = one.row.released.map(|day| std::cmp::Reverse(day.days()));
            (one.reach, went, target)
        });
        all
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
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let kind = this.milestones.as_ref()?.kind;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let may = this.may_set_dates(project);
    let counts = KINDS.map(|kind| this.engine.model().planned(project, kind).len());
    let header = header(this, project, (kind, may), &p, cx);
    let tabs = tabs(this, kind, counts, &p, cx);
    let planned = this.planned(kind);
    let body = if planned.is_empty() {
        empty(kind, may, &page, cx).into_any_element()
    } else {
        let list = groups(this, planned, (kind, may), &p, cx);
        rise("milestones-in", list, 0).into_any_element()
    };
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
            .overflow_y_scroll()
            .track_scroll(&screen.walk.scroll)
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header)
                    .child(tabs)
                    .child(body),
            )
            .into_any_element(),
    )
}

/// Breadcrumb, title, the team and the button that makes a new one.
fn header(
    this: &mut Workspace,
    project: ProjectId,
    (kind, may): (MilestoneKind, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let stack = team::stack(this, project, "milestones-team", p, cx);
    let row = this.engine.model().project(project).cloned();
    let name = row.map_or_else(String::new, |row| row.name);
    let new = may.then(|| new_button("milestones-new", kind, &page, cx));
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "milestones-crumbs",
                    [this.title.clone(), name.into()],
                    "Milestones & releases",
                    &page,
                ))
                .child(kit::title(
                    "milestones-title",
                    "Milestones & releases".to_owned(),
                    &page,
                )),
        )
        .child(stack)
        .children(new)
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

/// Milestones or Releases with how many there are, and what the chosen kind is.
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
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(10.))
        .child(
            segmented::track("milestones-tabs", label, Size::Large, p.mode)
                .flex_none()
                .children(tabs),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .max_w(px(640.))
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(words(now).line),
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
        format!(
            "Make one, then add tasks to it here or in any task’s {} field.",
            words.field
        )
    } else {
        format!(
            "The project’s lead and the workspace’s admins make {}.",
            words.many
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

/// Late, Upcoming, No date yet and Reached, each with its cards.
fn groups(
    this: &mut Workspace,
    planned: Vec<Planned>,
    (kind, may): (MilestoneKind, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let mut sections: BTreeMap<Reach, Vec<AnyElement>> = BTreeMap::new();
    for one in planned {
        let cards = sections.entry(one.reach).or_default();
        cards.push(card::draw(this, one, may, p, cx));
    }
    let sections: Vec<_> = sections
        .into_iter()
        .map(|(reach, cards)| {
            let (name, count) = (heading(reach, kind), cards.len());
            let head = div()
                .id(name)
                .role(Role::Heading)
                .aria_label(format!("{name}, {count}"))
                .flex()
                .gap(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if reach == Reach::Late {
                    page.bad_fg
                } else {
                    page.tx3
                })
                .child(name)
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(page.mu)
                        .child(count.to_string()),
                );
            let list = div().flex().flex_col().gap(px(10.));
            list.child(head).children(cards)
        })
        .collect();
    div()
        .id("planned")
        .flex()
        .flex_col()
        .gap(px(24.))
        .children(sections)
}

#[cfg(test)]
mod tests;
