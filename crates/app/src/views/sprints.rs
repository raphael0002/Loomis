//! Sprints (G then S): the open project's current sprint with its progress, team load and
//! tasks, the next sprint, and how the ended ones went (`Sprints.dc.html`). A sprint is a
//! cycle; planning issues into one happens on the Backlog page.
pub(super) mod burndown;

use std::time::Duration;

use crate::scale::px;
use client::Insights as Loaded;
use domain::{
    CycleId, CyclePhase, Day, ProjectId, SprintPoints, StatusCategory, phase, rounded_percent,
    sprint_day, velocity_tenths,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, FocusHandle, FontWeight, Rgba, Role,
    SharedString, Stateful, Window, div, prelude::*, relative,
};

use burndown::{Burn, Chart};
use protocol::Op;

use super::{
    ArchiveSprint, OpenSprints, Workspace,
    conversation::initials,
    planning::{date_text, today},
    project_header::avatar_slots,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    theme::{self, StatusLook},
    ui::{self, tokens},
};

/// How many ended sprints the velocity chart compares (`Sprints.dc.html:134`).
const VELOCITY_SHOWN: usize = 4;

/// The page's tabs (`Sprints.dc.html:55-58`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Active,
    Upcoming,
    Done,
}

const TABS: [(Tab, &str, &str); 3] = [
    (Tab::Active, "Active", "sprints-tab-active"),
    (Tab::Upcoming, "Upcoming", "sprints-tab-upcoming"),
    (Tab::Done, "Completed", "sprints-tab-completed"),
];

pub(super) struct Screen {
    /// The page itself, focused when it opens so its keys work.
    focus: FocusHandle,
    tab: Tab,
    tabs: [FocusHandle; 3],
    add: FocusHandle,
    plan: FocusHandle,
    /// The project whose report was last asked for, for the burndown.
    watching: Option<ProjectId>,
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenSprints, window, cx| this.open_sprints(window, cx)))
        .on_action(cx.listener(|this, _: &ArchiveSprint, _, cx| this.archive_sprint(cx)))
}

/// One of a sprint's tasks as the table lists it.
struct Task {
    key: String,
    title: String,
    look: Option<StatusLook>,
    status: String,
    points: Option<u16>,
    who: Option<(String, Option<usize>)>,
}

/// One person's share of a sprint.
struct Load {
    name: String,
    slot: Option<usize>,
    points: SprintPoints,
}

struct Sprint {
    id: CycleId,
    /// "Sprint 14", or "Sprint …" until the server numbers it.
    name: String,
    starts: Day,
    ends: Day,
    phase: CyclePhase,
    points: SprintPoints,
    tasks: Vec<Task>,
    /// Assignees in join order.
    load: Vec<Load>,
}

/// What the page shows of the project's sprints.
struct Sprints {
    project: String,
    current: Option<Sprint>,
    next: Option<Sprint>,
    /// The ended ones, oldest first.
    ended: Vec<Sprint>,
    /// Mean completed points over the last ended sprints, in tenths.
    velocity: Option<u32>,
}

impl Sprints {
    /// The sprint the header names: the running one, else the next, else the last ended.
    fn headline(&self) -> Option<&Sprint> {
        self.current
            .as_ref()
            .or(self.next.as_ref())
            .or_else(|| self.ended.last())
    }
}

impl Workspace {
    pub(super) fn open_sprints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        if self.sprints.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let screen = Screen {
                focus: cx.focus_handle(),
                tab: Tab::Active,
                tabs: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
                add: cx.focus_handle().tab_stop(true),
                plan: cx.focus_handle().tab_stop(true),
                watching: None,
            };
            screen.focus.focus(window, cx);
            self.sprints = Some(screen);
        }
        cx.notify();
    }

    /// True if either sprint page was open; the issues come back.
    pub(super) fn close_sprints(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let backlog = self.close_backlog(window, cx);
        if self.sprints.take().is_none() {
            return backlog;
        }
        self.engine.open_insights(None);
        self.focus.focus(window, cx);
        true
    }

    /// Archives the sprint the open tab shows. Its tasks go back to the backlog; Undo brings all
    /// of it back.
    fn archive_sprint(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(tab)) = (self.selected, self.sprints.as_ref().map(|s| s.tab))
        else {
            return self.show_toast("Open Sprints first: press G then S.", cx);
        };
        if !self.may_plan(project).1 {
            return self.show_toast("Only project leads can archive sprints.", cx);
        }
        let sprints = self.read_sprints(project);
        let shown = match tab {
            Tab::Active => sprints.current.as_ref(),
            Tab::Upcoming => sprints.next.as_ref(),
            Tab::Done => {
                let text = "Open Active or Upcoming to archive the sprint shown there.";
                return self.show_toast(text, cx);
            }
        };
        let Some(sprint) = shown else {
            return self.show_toast("No sprint to archive.", cx);
        };
        let op = Op::ArchiveCycle {
            id: sprint.id,
            archived: true,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Archived {}.", sprint.name), step, cx);
        }
    }

    /// The running sprint's burndown from the server's report, while it covers `current`.
    fn burn(&self, project: ProjectId, current: Option<CycleId>, day: Day) -> Burn {
        let model = self.engine.model();
        match model.insights(client::InsightsOf::Project(project)) {
            Loaded::Loading
                if self.engine.watch().borrow().connection != client::Connection::Online =>
            {
                Burn::Offline
            }
            Loaded::Loading => Burn::Loading,
            Loaded::Hidden => Burn::Missing,
            Loaded::Ready(report) => report
                .cycles
                .as_ref()
                .and_then(|cycles| cycles.shown.as_ref())
                .filter(|shown| Some(shown.id) == current)
                .map_or(Burn::Missing, |shown| Burn::Ready(Chart::of(shown, day))),
        }
    }

    /// The team's average velocity in whole points, once a sprint has ended.
    pub(super) fn velocity_points(&self, project: ProjectId) -> Option<u32> {
        self.read_sprints(project).velocity.map(whole)
    }

    fn show_sprint_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.sprints {
            screen.tab = tab;
            cx.notify();
        }
    }

    fn read_sprints(&self, project: ProjectId) -> Sprints {
        let model = self.engine.model();
        let day = today();
        let key = model
            .project(project)
            .map_or_else(String::new, |row| row.key.clone());
        let slots = avatar_slots(&model);
        let states: std::collections::HashMap<_, _> =
            model.states().map(|state| (state.id, state)).collect();
        let mut issues: Vec<_> = model
            .issues()
            .filter(|issue| issue.project == project && !issue.archived && !issue.triage)
            .collect();
        issues.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let mut sprints = Sprints {
            project: model
                .project(project)
                .map_or_else(String::new, |row| row.name.clone()),
            current: None,
            next: None,
            ended: Vec::new(),
            velocity: None,
        };
        for cycle in model.cycles(project) {
            let mut points = SprintPoints::default();
            let mut tasks = Vec::new();
            let mut load: Vec<Load> = Vec::new();
            for issue in issues.iter().filter(|issue| issue.cycle == Some(cycle.id)) {
                let state = states.get(&issue.state).copied();
                let look = state.map(StatusLook::of);
                let category = look.map_or(StatusCategory::Todo, |look| look.category);
                if category == StatusCategory::Canceled {
                    continue;
                }
                let review = look.is_some_and(|look| look.slot() == 2);
                points.add(category, review, issue.estimate);
                let who = issue
                    .assignee
                    .and_then(|user| model.member(user))
                    .map(|member| (member.name.clone(), slots.get(&member.user).copied()));
                if let Some((name, slot)) = &who {
                    let at = load
                        .iter()
                        .position(|row| &row.name == name)
                        .unwrap_or_else(|| {
                            load.push(Load {
                                name: name.clone(),
                                slot: *slot,
                                points: SprintPoints::default(),
                            });
                            load.len() - 1
                        });
                    if let Some(row) = load.get_mut(at) {
                        row.points.add(category, review, issue.estimate);
                    }
                }
                let number = if issue.number == 0 {
                    "…".to_owned()
                } else {
                    issue.number.to_string()
                };
                tasks.push(Task {
                    key: format!("{key}-{number}"),
                    title: issue.title.clone(),
                    look,
                    status: state.map_or_else(|| "No status".to_owned(), |s| s.name.clone()),
                    points: issue.estimate,
                    who,
                });
            }
            // Done first, then in review, in progress and to do (`Sprints.dc.html:131`).
            tasks.sort_by_key(|task| std::cmp::Reverse(task.look.map_or(0, StatusLook::slot)));
            load.sort_by_key(|row| (row.slot.is_none(), row.slot));
            let number = if cycle.number == 0 {
                "…".to_owned()
            } else {
                cycle.number.to_string()
            };
            let sprint = Sprint {
                id: cycle.id,
                name: format!("Sprint {number}"),
                starts: cycle.starts,
                ends: cycle.ends,
                phase: phase(cycle.starts, cycle.ends, day),
                points,
                tasks,
                load,
            };
            match sprint.phase {
                CyclePhase::Ended => sprints.ended.push(sprint),
                CyclePhase::Current if sprints.current.is_none() => sprints.current = Some(sprint),
                CyclePhase::Upcoming if sprints.next.is_none() => sprints.next = Some(sprint),
                CyclePhase::Current | CyclePhase::Upcoming => {}
            }
        }
        let done: Vec<u32> = sprints.ended.iter().map(|s| s.points.done).collect();
        sprints.velocity = velocity_tenths(&done);
        sprints
    }
}

/// "Dec 7 – Dec 20 · 9 days left" (`Sprints.dc.html:51`).
fn dates(sprint: &Sprint, day: Day) -> String {
    // A sprint names its days without a year, as the design does across New Year.
    let range = format!(
        "{} \u{2013} {}",
        date_text(sprint.starts, sprint.starts),
        date_text(sprint.ends, sprint.ends)
    );
    let when = match sprint.phase {
        CyclePhase::Current => match sprint.ends.days() - day.days() {
            0 => "last day".to_owned(),
            1 => "1 day left".to_owned(),
            left => format!("{left} days left"),
        },
        CyclePhase::Upcoming => match sprint.starts.days() - day.days() {
            1 => "starts tomorrow".to_owned(),
            wait => format!("starts in {wait} days"),
        },
        CyclePhase::Ended => "ended".to_owned(),
    };
    format!("{range} \u{b7} {when}")
}

/// Whole points from tenths, rounded to nearest.
const fn whole(tenths: u32) -> u32 {
    (tenths + 5) / 10
}

/// `part` of `whole` as a 0-1 share for a bar, at most all.
fn share(part: u32, of: u32) -> f32 {
    if of == 0 {
        0.
    } else {
        ui::share(part.into(), of.into())
    }
}

/// The Sprints page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let screen = this.sprints.as_ref()?;
    let (focus, tab, tabs, add, plan) = (
        screen.focus.clone(),
        screen.tab,
        screen.tabs.clone(),
        screen.add.clone(),
        screen.plan.clone(),
    );
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let sprints = this.read_sprints(project);
    let day = today();
    if this.sprints.as_ref()?.watching != Some(project) {
        this.engine
            .open_insights(Some(client::InsightsOf::Project(project)));
        this.sprints.as_mut()?.watching = Some(project);
    }
    let burn = this.burn(project, sprints.current.as_ref().map(|s| s.id), day);
    let body = match tab {
        Tab::Active => sprints.current.as_ref().map_or_else(
            || empty("No sprint is running.", &p),
            |sprint| {
                active(
                    sprint,
                    &burn,
                    sprints.velocity,
                    sprints.ended.len(),
                    day,
                    &p,
                )
            },
        ),
        Tab::Upcoming => sprints.next.as_ref().map_or_else(
            || empty("No sprint is planned yet.", &p),
            |sprint| upcoming(sprint, sprints.velocity, day, &plan, &p, cx),
        ),
        Tab::Done if sprints.ended.is_empty() => empty("No sprint has ended yet.", &p),
        Tab::Done => velocity(&sprints.ended, &p),
    };
    let track = segmented::track("sprints-tabs", "Sprints", Size::Large, p.mode).children(
        TABS.iter().zip(&tabs).map(|((each, name, id), handle)| {
            let each = *each;
            segmented::tab(
                (*id).into(),
                *name,
                each == tab,
                handle,
                Size::Large,
                p.mode,
            )
            .min_w(px(92.))
            .on_click(cx.listener(move |this, _, _, cx| this.show_sprint_tab(each, cx)))
            .child(*name)
        }),
    );
    let header = header(this, &sprints, day, &add, &p, cx);
    Some(
        div()
            .id("sprints")
            .key_context("Sprints")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Sprints")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(page.bg)
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(32.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.))
                            .child(track),
                    )
                    .child(body),
            )
            .into_any_element(),
    )
}

/// Breadcrumb, the sprint's name, phase and dates, and Add from backlog
/// (`Sprints.dc.html:46-53`).
fn header(
    this: &Workspace,
    sprints: &Sprints,
    day: Day,
    add: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let headline = sprints.headline();
    let title = headline.map_or_else(|| "Sprints".to_owned(), |sprint| sprint.name.clone());
    let title_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .id("sprints-title")
                .role(Role::Heading)
                .aria_label(SharedString::from(title.clone()))
                .text_size(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
        .children(headline.map(|sprint| phase_pill(sprint.phase, &page)))
        .children(headline.map(|sprint| {
            div()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(dates(sprint, day))
        }));
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "sprints-crumbs",
                    [this.title.clone(), sprints.project.clone().into()],
                    "Sprints",
                    &page,
                ))
                .child(title_row),
        )
        .child(
            ui::primary("sprints-add", "Add from backlog", add, p)
                .on_click(cx.listener(|this, _, window, cx| this.open_backlog(window, cx)))
                .child(ui::icon(Icon::Plus, 14., page.onpri))
                .child("Add from backlog"),
        )
}

/// Active on `infoBg`, as the design draws it; upcoming and ended in the to-do and done looks.
fn phase_pill(phase: CyclePhase, page: &tokens::PageColors) -> Div {
    let (name, fill, ink) = match phase {
        CyclePhase::Current => ("Active", page.info_bg, page.info_fg),
        CyclePhase::Upcoming => ("Upcoming", page.seg, page.tx2),
        CyclePhase::Ended => ("Ended", page.ok_bg, page.ok_fg),
    };
    pill(name, fill, ink)
}

/// A 24 px pill with a 6 px dot in its ink (`Sprints.dc.html:50, 100`).
fn pill(name: impl Into<SharedString>, fill: Rgba, ink: Rgba) -> Div {
    div()
        .flex_none()
        .h(px(24.))
        .px(px(9.))
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().size(px(6.)).rounded_full().bg(ink))
        .child(name.into())
}

pub(super) fn mono(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(size))
        .child(text.into())
}

/// `border: 1px solid b1; border-radius: 14px; background: card` (`Sprints.dc.html:62`).
fn card(p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    div()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
}

fn heading(text: &'static str, size: f32) -> Stateful<Div> {
    div()
        .id(text)
        .role(Role::Heading)
        .text_size(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn empty(text: &'static str, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    card(p)
        .id("sprints-empty")
        .role(Role::Label)
        .aria_label(text)
        .p(px(20.))
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
        .into_any_element()
}

/// Stats, team load and the tasks of the running sprint (`Sprints.dc.html:63-101`).
fn active(
    sprint: &Sprint,
    burn: &Burn,
    velocity: Option<u32>,
    ended: usize,
    day: Day,
    p: &theme::Palette,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(motion::rise_over(
            "sprints-in-stats",
            stats(sprint, day, p),
            0,
            350,
        ))
        // Burndown 1.7 to team load's 1, team load at least 280 wide; both as tall as the
        // taller (`Sprints.dc.html:67`).
        .child(
            div()
                .flex()
                .gap(px(16.))
                .child(rise("sprints-in-burndown", burndown::card(burn, p), 0))
                .child(rise(
                    "sprints-in-load",
                    team_load(sprint, velocity, ended, p)
                        .flex_grow(1.)
                        .flex_basis(px(0.))
                        .min_w(px(280.)),
                    60,
                )),
        )
        .child(motion::rise_over(
            "sprints-in-tasks",
            tasks(sprint, p),
            100,
            350,
        ))
        .into_any_element()
}

/// `.in`: rises 6 px and fades in over .35 s after `delay_ms` (`Sprints.dc.html:30`).
pub(super) fn rise(id: &'static str, card: Stateful<Div>, delay_ms: u16) -> impl IntoElement {
    card.with_animation(
        id,
        Animation::new(Duration::from_millis(u64::from(delay_ms) + 350))
            .with_easing(motion::delayed(delay_ms, 350)),
        |card, t| card.opacity(t).relative().top(px(6. * (1. - t))),
    )
}

/// Committed, Done, In review and Time elapsed (`Sprints.dc.html:64`).
fn stats(sprint: &Sprint, day: Day, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let points = sprint.points;
    let (elapsed, length) = sprint_day(sprint.starts, sprint.ends, day);
    let (elapsed, length) = (
        u32::try_from(elapsed).unwrap_or(0),
        u32::try_from(length).unwrap_or(0),
    );
    let tasks = |n: u32| {
        if n == 1 {
            "1 task".to_owned()
        } else {
            format!("{n} tasks")
        }
    };
    let cells = [
        (
            "Committed",
            format!("{} pts", points.committed),
            tasks(points.tasks),
            1.,
            page.b4,
        ),
        (
            "Done",
            format!("{} pts", points.done),
            format!("{}%", rounded_percent(points.done, points.committed)),
            share(points.done, points.committed),
            tokens::MARK_DONE,
        ),
        (
            "In review",
            format!("{} pts", points.review),
            tasks(points.review_tasks),
            share(points.review, points.committed),
            page.acc,
        ),
        (
            "Time elapsed",
            format!("{elapsed} of {length} days"),
            format!("{}%", rounded_percent(elapsed, length)),
            share(elapsed, length),
            page.tx2,
        ),
    ];
    let last = cells.len() - 1;
    card(p)
        .id("sprints-stats")
        .role(Role::Group)
        .aria_label("Sprint progress")
        .flex()
        .flex_wrap()
        .children(
            cells
                .into_iter()
                .enumerate()
                .map(|(at, (name, value, meta, fill, colour))| {
                    div()
                        .id(name)
                        .role(Role::Group)
                        .aria_label(SharedString::from(format!("{name}, {value}, {meta}")))
                        .flex_1()
                        .min_w(px(180.))
                        .px(px(16.))
                        .py(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .when(at != last, |cell| cell.border_r_1().border_color(page.b1))
                        .child(
                            div()
                                .flex()
                                .text_size(px(12.5))
                                .text_color(page.mu)
                                .child(div().flex_1().child(name))
                                .child(mono(meta, 12.)),
                        )
                        .child(
                            mono(value, 20.)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(page.tx),
                        )
                        .child(
                            div()
                                .h(px(5.))
                                .rounded(px(3.))
                                .overflow_hidden()
                                .bg(page.track)
                                .child(
                                    div().h_full().rounded(px(3.)).bg(colour).with_animation(
                                        ("sprints-stat-fill", at),
                                        // `.gx`: 800 ms (`Sprints.dc.html:31`).
                                        Animation::new(Duration::from_millis(800))
                                            .with_easing(motion::delayed(0, 800)),
                                        move |bar, t| bar.w(relative(fill * t)),
                                    ),
                                ),
                        )
                }),
        )
}

/// Each person's done of committed points, then the average velocity
/// (`Sprints.dc.html:88-94`).
fn team_load(
    sprint: &Sprint,
    velocity: Option<u32>,
    ended: usize,
    p: &theme::Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let most = sprint
        .load
        .iter()
        .map(|row| row.points.committed)
        .max()
        .unwrap_or(0);
    let note = velocity.map(|tenths| {
        let over = match ended.min(3) {
            1 => "the last sprint",
            2 => "the last two sprints",
            _ => "the last three sprints",
        };
        format!("Average velocity over {over} is {} points.", whole(tenths))
    });
    card(p)
        .id("sprints-load")
        .role(Role::Group)
        .aria_label("Team load")
        .py(px(16.))
        .px(px(18.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .items_baseline()
                .child(heading("Team load", 15.).flex_1())
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child("Points, done of committed"),
                ),
        )
        .children(sprint.load.iter().map(|row| {
            let (done, committed) = (row.points.done, row.points.committed);
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(initials(&row.name, row.slot, 26., 9.5, p))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex()
                                .text_size(px(13.))
                                .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                                .child(
                                    mono(format!("{done} / {committed}"), 12.).text_color(page.tx3),
                                ),
                        )
                        .child(
                            div()
                                .h(px(6.))
                                .rounded(px(3.))
                                .overflow_hidden()
                                .bg(page.track)
                                .flex()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(share(done, most)))
                                        .bg(tokens::MARK_DONE),
                                )
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(share(committed - done, most)))
                                        .bg(page.b4),
                                ),
                        ),
                )
        }))
        .children(note.map(|note| {
            div()
                .pt(px(12.))
                .border_t_1()
                .border_color(page.b1)
                .text_size(px(12.5))
                .line_height(relative(1.55))
                .text_color(page.mu)
                .child(note)
        }))
}

/// The table's five columns: ID 92, Task, Status 130, Points 80, Assignee 170
/// (`Sprints.dc.html:98`).
fn columns<E: ParentElement + Styled>(row: E, [id, task, status, points, who]: [Div; 5]) -> E {
    row.flex()
        .items_center()
        .child(id.flex_none().w(px(92.)).px(px(16.)))
        .child(task.flex_1().min_w_0())
        .child(status.flex_none().w(px(130.)))
        .child(points.flex_none().w(px(80.)))
        .child(who.flex_none().w(px(170.)).pr(px(16.)))
}

/// The table of the sprint's tasks (`Sprints.dc.html:96-101`).
fn tasks(sprint: &Sprint, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let head = |name: &'static str| div().font_weight(FontWeight::MEDIUM).child(name);
    let rows = sprint.tasks.iter().enumerate().map(|(at, task)| {
        let done = task.look.is_some_and(|look| look.slot() == 3);
        let status = task.look.map_or_else(
            || div().text_color(page.mu).child(task.status.clone()),
            |look| {
                let (fill, ink) = page.status_pills[look.slot()];
                div().flex().child(pill(task.status.clone(), fill, ink))
            },
        );
        let points = div().flex().children(task.points.map(|points| {
            mono(points.to_string(), 12.)
                .min_w(px(26.))
                .h(px(22.))
                .px(px(7.))
                .rounded(px(6.))
                .border_1()
                .border_color(page.b2)
                .flex()
                .items_center()
                .justify_center()
        }));
        let who = task.who.as_ref().map_or_else(
            || div().text_color(page.mu).child("Unassigned"),
            |(name, slot)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(page.tx2)
                    .child(initials(name, *slot, 22., 9., p))
                    .child(div().min_w_0().truncate().child(name.clone()))
            },
        );
        let row = div()
            .id(("sprints-task", at))
            .role(Role::Row)
            .aria_label(SharedString::from(format!(
                "{} {}, {}",
                task.key, task.title, task.status
            )))
            .h(px(46.))
            .border_b_1()
            .border_color(page.b1)
            .hover(move |row| row.bg(page.row_hov));
        columns(
            row,
            [
                mono(task.key.clone(), 12.).text_color(page.mu),
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if done { page.mu } else { page.tx })
                    .child(task.title.clone()),
                status,
                points,
                who,
            ],
        )
    });
    card(p)
        .id("sprints-tasks")
        .role(Role::Table)
        .aria_label("Sprint tasks")
        .overflow_hidden()
        .child(
            div().id("sprints-tasks-scroll").overflow_x_scroll().child(
                div()
                    .min_w(px(760.))
                    .text_size(px(13.))
                    .child(columns(
                        div()
                            .h(px(40.))
                            .border_b_1()
                            .border_color(page.b1)
                            .bg(page.thead)
                            .text_size(px(12.))
                            .text_color(page.mu),
                        [
                            head("ID"),
                            head("Task"),
                            head("Status"),
                            head("Points"),
                            head("Assignee"),
                        ],
                    ))
                    .children(rows),
            ),
        )
}

/// The next sprint: its dates, how much is planned against the team's velocity, and Plan in
/// Backlog (`Sprints.dc.html:105-111`).
fn upcoming(
    sprint: &Sprint,
    velocity: Option<u32>,
    day: Day,
    plan: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let planned = sprint.points.committed;
    let target = velocity.map(whole);
    let label = target.map_or_else(
        || format!("{planned} pts planned"),
        |target| format!("{planned} of {target} pts planned"),
    );
    let fill = target.map_or(0., |target| share(planned, target.max(1)));
    let card = card(p)
        .id("sprints-upcoming")
        .role(Role::Group)
        .aria_label(SharedString::from(sprint.name.clone()))
        .py(px(18.))
        .px(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .id("sprints-upcoming-name")
                        .role(Role::Heading)
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sprint.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(dates(sprint, day)),
                )
                .child(div().flex_1())
                .child(
                    ui::outlined("sprints-plan", "Plan in Backlog", plan, p)
                        .h(px(34.))
                        .px(px(12.))
                        .rounded(px(10.))
                        .border_color(page.b2)
                        .on_click(cx.listener(|this, _, window, cx| this.open_backlog(window, cx)))
                        .child("Plan in Backlog"),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .h(px(8.))
                        .rounded(px(4.))
                        .overflow_hidden()
                        .bg(page.track)
                        .child(div().h_full().w(relative(fill)).bg(page.acc)),
                )
                .child(mono(label, 13.).text_color(page.tx2)),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(planned_note(
                    &sprint
                        .tasks
                        .iter()
                        .map(|task| task.title.as_str())
                        .collect::<Vec<_>>(),
                    velocity.is_some(),
                )),
        );
    motion::rise_over("sprints-in-upcoming", card, 0, 350).into_any_element()
}

/// "Three items are planned: A, B, and C. Add more from the backlog to reach the team's
/// average velocity." (`Sprints.dc.html:110`).
pub(super) fn planned_note(titles: &[&str], velocity: bool) -> String {
    const COUNTS: [&str; 11] = [
        "No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
    ];
    let count = COUNTS
        .get(titles.len())
        .map_or_else(|| titles.len().to_string(), |word| (*word).to_owned());
    let first = match titles {
        [] => "No items are planned yet.".to_owned(),
        [one] => format!("One item is planned: {one}."),
        [rest @ .., last] => format!(
            "{count} items are planned: {}, and {last}.",
            rest.join(", ")
        ),
    };
    let more = if velocity {
        "Add more from the backlog to reach the team's average velocity."
    } else {
        "Add more from the backlog."
    };
    format!("{first} {more}")
}

/// Committed against completed points for the last ended sprints (`Sprints.dc.html:113-120`).
fn velocity(ended: &[Sprint], p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let shown = &ended[ended.len().saturating_sub(VELOCITY_SHOWN)..];
    let most = shown
        .iter()
        .map(|s| s.points.committed.max(s.points.done))
        .max()
        .unwrap_or(0);
    let legend = |name: &'static str, colour: Rgba| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(page.mu)
            .child(div().size(px(10.)).rounded(px(3.)).bg(colour))
            .child(name)
    };
    let bar = |id: (&'static str, usize), points: u32, colour: Rgba| {
        let height = 150. * share(points, most);
        div()
            .flex_1()
            .rounded_t(px(6.))
            .rounded_b(px(2.))
            .bg(colour)
            .with_animation(
                id,
                // `.gy`: 700 ms (`Sprints.dc.html:32`).
                Animation::new(Duration::from_millis(700)).with_easing(motion::delayed(0, 700)),
                move |bar, t| bar.h(px(height * t)),
            )
    };
    let card = card(p)
        .id("sprints-velocity")
        .role(Role::Group)
        .aria_label("Velocity")
        .py(px(18.))
        .px(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(heading("Velocity", 15.).flex_1())
                .child(legend("Committed", page.b4))
                .child(legend("Completed", page.acc)),
        )
        .child(
            div()
                .h(px(180.))
                .px(px(8.))
                .flex()
                .items_end()
                .gap(px(28.))
                .children(shown.iter().enumerate().map(|(at, sprint)| {
                    let (done, committed) = (sprint.points.done, sprint.points.committed);
                    div()
                        .id(("sprints-velocity-sprint", at))
                        .role(Role::Group)
                        .aria_label(SharedString::from(format!(
                            "{}, completed {done} of {committed} points",
                            sprint.name
                        )))
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w_full()
                                .max_w(px(120.))
                                .h(px(150.))
                                .flex()
                                .items_end()
                                .gap(px(6.))
                                .child(bar(("sprints-committed", at), committed, page.b4))
                                .child(bar(("sprints-completed", at), done, page.acc)),
                        )
                        .child(
                            div()
                                .flex()
                                .text_size(px(12.))
                                .text_color(page.mu)
                                .child(format!("{} \u{b7} ", sprint.name))
                                .child(
                                    mono(format!("{done}/{committed}"), 12.).text_color(page.tx2),
                                ),
                        )
                })),
        );
    motion::rise_over("sprints-in-velocity", card, 0, 350).into_any_element()
}
