//! Sprints (G then S): the open project's running sprint with its figures, work left, team load
//! and tasks, and how the ended ones went (`Sprints.dc.html`). A sprint is a
//! cycle; tasks join it from here or from the Backlog page.
pub(super) mod burndown;
pub(super) mod change;
mod figures;
pub(super) mod finished;
pub(super) mod kit;
pub(super) mod lines;
mod load;
pub(super) mod menu;
mod past;
pub(super) mod picks;
pub(super) mod start;
mod tasks;
mod toolbar;

use std::{cell::RefCell, rc::Rc, time::Duration};

use client::Insights as Loaded;
use domain::{
    CycleId, CyclePhase, Day, IssueId, ProjectId, SprintPoints, StatusCategory, UserId,
    velocity_tenths,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, Entity, FocusHandle, FontWeight, Role,
    SharedString, Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{CycleRow, Op};

use super::{
    ArchiveSprint, OpenSprints, Workspace,
    confirm::{self, Question},
    planning::{date_text, issue_key, today},
    project_header::{self, avatar_slots},
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette, StatusLook},
    ui::{self, tokens},
};
use burndown::{Burn, Chart, Unit};
use kit::Person;
use lines::Walk;
use menu::Menus;
use tasks::Task;

/// The page's tabs. The sprints still to come are on the Backlog page, where they are planned.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Active,
    Done,
}

const TABS: [(Tab, &str, &str); 2] = [
    (Tab::Active, "Active", "sprints-tab-active"),
    (Tab::Done, "Past sprints", "sprints-tab-completed"),
];

pub(super) struct Screen {
    /// The page itself, focused when it opens so its keys work.
    pub(super) focus: FocusHandle,
    tab: Tab,
    tabs: [FocusHandle; 2],
    menus: Menus,
    pub(super) walk: Walk,
    burn: burndown::View,
    /// Narrows the tasks to those whose key or title holds it.
    search: Entity<InputState>,
    query: String,
    _search: Subscription,
    /// Narrows the tasks to one person's.
    pub(super) who: Vec<UserId>,
    /// The status groups folded away, by their place on the page.
    folded: [bool; 4],
    /// The task the pointer last lifted.
    drag: Option<IssueId>,
    everyone: FocusHandle,
    add: FocusHandle,
    edit: FocusHandle,
    /// "Complete sprint".
    finish: FocusHandle,
    /// Whether the burndown and the team's load show beside the tasks, and their button.
    insights: (bool, FocusHandle),
}

/// What the sprints were read from, and they.
pub(super) type Kept = RefCell<Option<((u64, ProjectId, Day), Rc<Sprints>)>>;

/// The dialog over the page went by itself: the keyboard is back where it was.
fn give_back(back: Option<FocusHandle>, window: &Window, cx: &mut Context<Workspace>) {
    if let Some(back) = back {
        cx.defer_in(window, move |_, window, cx| back.focus(window, cx));
    }
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    change::actions(root, cx)
        .on_action(cx.listener(|this, _: &OpenSprints, window, cx| this.open_sprints(window, cx)))
        .on_action(
            cx.listener(|this, _: &ArchiveSprint, window, cx| this.archive_sprint(window, cx)),
        )
}

/// How wide the page is once the charts have room beside the tasks.
const BESIDE: f32 = 1100.;

/// One person's share of a sprint.
struct Load {
    person: Person,
    points: SprintPoints,
    /// The same with every task counted as one.
    counts: SprintPoints,
}

struct Sprint {
    id: CycleId,
    /// 0 until the server numbers it.
    number: u32,
    name: String,
    goal: String,
    starts: Day,
    ends: Day,
    phase: CyclePhase,
    points: SprintPoints,
    /// The same with every task counted as one.
    counts: SprintPoints,
    /// None for an ended sprint, which shows only its points.
    tasks: Vec<Task>,
    /// Assignees in join order.
    load: Vec<Load>,
}

impl Sprint {
    /// What the sprint is measured in: points, or tasks while none has an estimate.
    const fn unit(&self) -> Unit {
        if self.points.committed == 0 && self.points.tasks > 0 {
            Unit::Tasks
        } else {
            Unit::Points
        }
    }

    /// Its work in that unit.
    const fn work(&self) -> SprintPoints {
        match self.unit() {
            Unit::Points => self.points,
            Unit::Tasks => self.counts,
        }
    }
}

/// What the page shows of the project's sprints.
pub(super) struct Sprints {
    current: Option<Sprint>,
    next: Option<Sprint>,
    /// The ended ones, oldest first.
    ended: Vec<Sprint>,
    /// Mean completed points over the last ended sprints, in tenths.
    velocity: Option<u32>,
}

impl Workspace {
    pub(super) fn open_sprints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.sprints.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
            let events = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.sprints
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            let screen = Screen {
                focus: cx.focus_handle(),
                tab: Tab::Active,
                tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                menus: Menus::default(),
                walk: Walk::new(),
                burn: burndown::View::new(cx),
                search,
                query: String::new(),
                _search: events,
                who: Vec::new(),
                folded: [false; 4],
                drag: None,
                everyone: cx.focus_handle().tab_stop(true),
                add: cx.focus_handle().tab_stop(true),
                edit: cx.focus_handle().tab_stop(true),
                finish: cx.focus_handle().tab_stop(true),
                insights: (false, cx.focus_handle().tab_stop(true)),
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
        self.focus.focus(window, cx);
        true
    }

    /// Removes the sprint the page shows.
    fn archive_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, name)) = self.sprint_to("remove", cx) {
            Self::ask_to_remove_sprint(id, name, window, cx);
        }
    }

    /// Its tasks go back to the backlog; Undo brings all of it back.
    pub(super) fn ask_to_remove_sprint(
        id: CycleId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = Question {
            title: format!("Remove {name}?"),
            text: "Its tasks go back to the backlog.".to_owned(),
            verb: "Remove sprint",
            icon: Icon::Trash,
        };
        let op = Op::ArchiveCycle { id, archived: true };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(format!("Removed {name}."), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// The running sprint's work left from the server's report, while it covers `current`.
    fn burn(&self, project: ProjectId, current: CycleId, day: Day) -> Burn {
        let model = self.engine.model();
        let shown = match model.insights(client::InsightsOf::Project(project)) {
            Loaded::Loading => None,
            Loaded::Hidden => return Burn::Missing,
            // One from before the sprint started does not know it; the next one does.
            Loaded::Ready(report) => report
                .cycles
                .as_ref()
                .and_then(|cycles| cycles.shown.as_ref())
                .filter(|shown| shown.id == current),
        };
        match shown {
            Some(shown) => Burn::Ready(Chart::of(shown, day)),
            None if self.engine.watch().borrow().connection == client::Connection::Online => {
                Burn::Loading
            }
            None => Burn::Offline,
        }
    }

    /// The team's average velocity in whole points, once a sprint has ended.
    pub(super) fn velocity_points(&self, project: ProjectId) -> Option<u32> {
        self.read_sprints(project).velocity.map(whole)
    }

    fn show_sprint_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.sprints {
            screen.tab = tab;
            screen.walk.picked.clear();
            cx.notify();
        }
    }

    /// Shows only `who`'s tasks, or everyone's.
    fn show_sprint_person(&mut self, who: Option<UserId>, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.sprints {
            screen.who = who.into_iter().collect();
            cx.notify();
        }
    }

    /// The project's sprints, read again only when something in the workspace has changed.
    fn read_sprints(&self, project: ProjectId) -> Rc<Sprints> {
        let from = (self.engine.watch().borrow().version, project, today());
        let mut kept = self.sprints_read.borrow_mut();
        match &*kept {
            Some((known, sprints)) if *known == from => sprints.clone(),
            _ => {
                let sprints = Rc::new(self.sprints_on(project, from.2));
                *kept = Some((from, sprints.clone()));
                sprints
            }
        }
    }

    fn sprints_on(&self, project: ProjectId, day: Day) -> Sprints {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        let states: std::collections::HashMap<_, _> =
            model.states().map(|state| (state.id, state)).collect();
        let mut issues: Vec<_> = model
            .issues()
            .filter(|issue| issue.project == project && !issue.archived && !issue.triage)
            .collect();
        issues.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let mut sprints = Sprints {
            current: None,
            next: None,
            ended: Vec::new(),
            velocity: None,
        };
        for cycle in model.cycles(project) {
            let mut sprint = Sprint {
                id: cycle.id,
                number: cycle.number,
                name: sprint_name(cycle),
                goal: cycle.goal.clone(),
                starts: cycle.starts,
                ends: cycle.ends,
                phase: model.cycle_phase(cycle, day),
                points: SprintPoints::default(),
                counts: SprintPoints::default(),
                tasks: Vec::new(),
                load: Vec::new(),
            };
            for issue in issues.iter().filter(|issue| issue.cycle == Some(cycle.id)) {
                let state = states.get(&issue.state).copied();
                let look = state.map(StatusLook::of);
                let category = look.map_or(StatusCategory::Todo, |look| look.category);
                if category == StatusCategory::Canceled {
                    continue;
                }
                let review = look.is_some_and(|look| look.slot() == 2);
                sprint.points.add(category, review, issue.estimate);
                sprint.counts.add(category, review, Some(1));
                if sprint.phase == CyclePhase::Ended {
                    continue;
                }
                let who = issue
                    .assignee
                    .and_then(|user| model.member(user))
                    .map(|member| Person {
                        user: member.user,
                        name: member.name.clone(),
                        slot: slots.get(&member.user).copied(),
                    });
                if let Some(person) = &who {
                    let load = &mut sprint.load;
                    let at = load.iter().position(|row| row.person == *person);
                    let at = at.unwrap_or_else(|| {
                        load.push(Load {
                            person: person.clone(),
                            points: SprintPoints::default(),
                            counts: SprintPoints::default(),
                        });
                        load.len() - 1
                    });
                    load[at].points.add(category, review, issue.estimate);
                    load[at].counts.add(category, review, Some(1));
                }
                sprint.tasks.push(Task {
                    id: issue.id,
                    key: issue_key(&model, issue),
                    title: issue.title.clone(),
                    slot: look.map_or(0, StatusLook::slot),
                    status: state.map_or_else(|| "No status".to_owned(), |s| s.name.clone()),
                    priority: issue.priority,
                    label: issue
                        .labels
                        .first()
                        .and_then(|label| model.label(*label))
                        .map(|label| label.name.clone()),
                    due: issue.due,
                    due_minute: issue.due_minute,
                    points: issue.estimate,
                    who,
                });
            }
            sprint
                .load
                .sort_by_key(|row| (row.person.slot.is_none(), row.person.slot));
            match sprint.phase {
                CyclePhase::Ended => sprints.ended.push(sprint),
                CyclePhase::Current if sprints.current.is_none() => sprints.current = Some(sprint),
                CyclePhase::Upcoming if sprints.next.is_none() => sprints.next = Some(sprint),
                CyclePhase::Current | CyclePhase::Upcoming => {}
            }
        }
        // A sprint without estimates says nothing about points.
        let measured = sprints.ended.iter().filter(|s| s.unit() == Unit::Points);
        let done: Vec<u32> = measured.map(|s| s.points.done).collect();
        sprints.velocity = velocity_tenths(&done);
        sprints
    }
}

/// Its own name, else "Sprint 14", or "Sprint …" until the server numbers it.
pub(super) fn sprint_name(cycle: &CycleRow) -> String {
    match cycle.number {
        _ if !cycle.name.is_empty() => cycle.name.clone(),
        0 => "Sprint …".to_owned(),
        number => format!("Sprint {number}"),
    }
}

/// "Dec 7 – 20", or "Dec 21 – Jan 3" across months. A sprint names its days without a year, as
/// the design does across New Year.
pub(super) fn dates(starts: Day, ends: Day) -> String {
    let same = starts.ymd().1 == ends.ymd().1 && starts.ymd().0 == ends.ymd().0;
    let last = if same {
        ends.ymd().2.to_string()
    } else {
        date_text(ends, ends)
    };
    format!("{} \u{2013} {last}", date_text(starts, starts))
}

/// Whole points from tenths, rounded to nearest.
const fn whole(tenths: u32) -> u32 {
    (tenths + 5) / 10
}

/// `part` of `of` as a share for a bar.
fn share(part: u32, of: u32) -> f32 {
    ui::share(part.into(), of.into())
}

/// The Sprints page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let tab = this.sprints.as_ref()?.tab;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let sprints = this.read_sprints(project);
    let day = today();
    let width = this.page_width(window);
    let burn = sprints
        .current
        .as_ref()
        .map(|sprint| this.burn(project, sprint.id, day));
    let strip = (sprints.current.as_ref())
        .filter(|_| tab == Tab::Active)
        .zip(burn.as_ref())
        .map(|(sprint, burn)| {
            let figures = figures::of(sprint, burn, day, &p);
            kit::figures("sprints-stats", "Sprint progress", figures, &p)
        });
    let body = match tab {
        Tab::Active => match (&sprints.current, &burn) {
            (Some(sprint), Some(burn)) => {
                active(this, project, (sprint, burn), &sprints, window, &p, cx)
            }
            _ => nothing_runs(this, project, &sprints, &p, cx),
        },
        Tab::Done if sprints.ended.is_empty() => empty(
            "No sprint has ended yet. Each one shows here with what got done.",
            &page,
        ),
        Tab::Done => ended(&sprints, width, &p),
    };
    // Past sprints are not about the running one.
    let shown = (sprints.current.as_ref()).filter(|_| tab == Tab::Active);
    let header = header(this, project, (&sprints, shown), window, &p, cx);
    let toolbar = toolbar::bar(this, &sprints, project, window, &p, cx);
    let bar = (tab == Tab::Active)
        .then(|| {
            let listed = this.sprint_shown(sprints.current.as_ref());
            picks::bulk_bar(this, &listed, &p, cx)
        })
        .flatten();
    let screen = this.sprints.as_ref()?;
    let scroll = div()
        .id("sprints-scroll")
        .size_full()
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
                .children(
                    shown
                        .filter(|sprint| !sprint.goal.is_empty())
                        .map(|sprint| goal(sprint, &tokens::page(p.mode))),
                )
                .children(strip.map(|strip| rise("sprints-in-stats", strip, 0)))
                .child(toolbar)
                .child(body),
        );
    let root = div()
        .id("sprints")
        .key_context("Sprints")
        .track_focus(&screen.focus)
        .role(Role::Region)
        .aria_label("Sprints")
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(scroll)
        .children(bar);
    Some(tasks::keys(picks::keys(root, cx), cx).into_any_element())
}

/// The sprint's tasks, with the work left and the team's load beside them, or under them on a
/// narrow page, once Insights is pressed.
fn active(
    this: &mut Workspace,
    project: ProjectId,
    (sprint, burn): (&Sprint, &Burn),
    sprints: &Sprints,
    window: &mut Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let tasks = tasks::card(this, sprint, project, p, cx);
    let tasks = motion::rise_over("sprints-in-tasks", tasks, 0, motion::RISE);
    if !(this.sprints.as_ref()).is_some_and(|screen| screen.insights.0) {
        return tasks.into_any_element();
    }
    let chart = burndown::card(this, burn, window, p, cx);
    let load = load::card(this, sprint, sprints, p, cx);
    if this.page_width(window) < BESIDE {
        return div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(tasks)
            .child(rise("sprints-in-burndown", chart, 0))
            .child(rise("sprints-in-load", load, 50))
            .into_any_element();
    }
    div()
        .flex()
        .items_start()
        .gap(px(16.))
        .child(div().flex_1().min_w_0().child(tasks))
        .child(
            div()
                .flex_none()
                .w(px(400.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(rise("sprints-in-burndown", chart, 0))
                .child(rise("sprints-in-load", load, 50)),
        )
        .into_any_element()
}

/// The Past sprints tab: the sprints that ended, and what each got done.
fn ended(sprints: &Sprints, width: f32, p: &Palette) -> AnyElement {
    let list = past::list(&sprints.ended, sprints.velocity, p);
    if sprints.velocity.is_none() {
        return rise("sprints-in-past", list, 0).into_any_element();
    }
    let velocity = past::velocity(&sprints.ended, &tokens::page(p.mode));
    pair(
        width,
        ("sprints-in-past", list),
        ("sprints-in-velocity", velocity),
    )
    .into_any_element()
}

/// While no sprint runs: the next one with its button, or what sprints are for.
fn nothing_runs(
    this: &mut Workspace,
    project: ProjectId,
    sprints: &Sprints,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let may = this.may_plan(project).1;
    let next = sprints.next.as_ref();
    let text = match (next, may) {
        (Some(next), _) => format!(
            "No sprint is running. {} is planned for {}.",
            next.name,
            dates(next.starts, next.ends)
        ),
        (None, true) => "No sprint is running. A sprint is two weeks of work picked from the \
                         backlog; create one to begin."
            .to_owned(),
        (None, false) => "No sprint is running. Project leads create them.".to_owned(),
    };
    let button = may.then(|| {
        let (id, words, icon) = if next.is_some() {
            ("sprints-start", "Start sprint", Icon::Play)
        } else {
            ("sprints-create", "Create sprint", Icon::Plus)
        };
        let focus = this.sidebar.keyed(&id.into(), cx);
        let next = next.map(|next| next.id);
        ui::primary(id, words, &focus, p)
            .on_click(cx.listener(move |this, _, window, cx| match next {
                Some(next) => this.ask_to_start(next, window, cx),
                None => this.create_sprint(window, cx),
            }))
            .child(ui::icon(icon, 14., page.onpri))
            .child(ui::words(words))
    });
    kit::card(&page)
        .id("sprints-empty")
        .role(Role::Label)
        .aria_label(SharedString::from(text.clone()))
        .p(px(20.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .text_size(px(13.5))
        .text_color(page.tx3)
        .child(div().flex_1().min_w(px(240.)).child(text))
        .children(button)
        .into_any_element()
}

/// Two cards side by side, 1.9 to 1 with the second at least 300 wide; one under the other on a
/// narrow page.
fn pair(
    width: f32,
    (first_id, first): (&'static str, Stateful<Div>),
    (second_id, second): (&'static str, Stateful<Div>),
) -> Div {
    if width <= 900. {
        return div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(rise(first_id, first, 0))
            .child(rise(second_id, second, 50));
    }
    div()
        .flex()
        .items_start()
        .gap(px(16.))
        .child(rise(first_id, first.flex_grow(1.9).flex_basis(px(0.)), 0))
        .child(rise(
            second_id,
            second.flex_grow(1.).flex_basis(px(0.)).min_w(px(300.)),
            50,
        ))
}

/// "Goal: ship sign-in", close under the header, for a sprint that has one.
fn goal(sprint: &Sprint, page: &tokens::PageColors) -> Stateful<Div> {
    let text = SharedString::from(format!("Goal: {}", sprint.goal));
    div()
        .id("sprints-goal")
        .role(Role::Label)
        .aria_label(text.clone())
        .mt(px(-8.))
        .text_size(px(13.5))
        .text_color(page.tx3)
        .child(text)
}

/// The page's top, with Complete sprint while one runs, then the sprint's name, phase and dates.
fn header(
    this: &mut Workspace,
    project: ProjectId,
    (sprints, shown): (&Sprints, Option<&Sprint>),
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let running = sprints.current.is_some();
    let complete = running.then(|| change::complete_button(this, project, p, cx));
    let complete = complete.flatten().map(IntoElement::into_any_element);
    let top = project_header::top(this, project, ("sprints-team", complete), window, p, cx);
    let named = shown.map(|sprint| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(8.))
            .child(kit::title("sprints-title", sprint.name.clone(), &page))
            .child(phase_pill(sprint.phase, &page))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(page.mu)
                    .child(dates(sprint.starts, sprint.ends)),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(top)
        .children(named)
}

/// "Active", "Upcoming" or "Completed" after a 6 px dot, 24 px tall.
pub(super) fn phase_pill(phase: CyclePhase, page: &tokens::PageColors) -> Div {
    let (name, fill, ink) = match phase {
        CyclePhase::Current => ("Active", page.info_bg, page.info_fg),
        CyclePhase::Upcoming => ("Upcoming", page.seg, page.tx2),
        CyclePhase::Ended => ("Completed", page.seg, page.tx2),
    };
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
        .child(name)
}

pub(super) fn mono(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(size))
        .child(text.into())
}

fn empty(text: &'static str, page: &tokens::PageColors) -> AnyElement {
    kit::card(page)
        .id("sprints-empty")
        .role(Role::Label)
        .aria_label(text)
        .p(px(20.))
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
        .into_any_element()
}

/// `.in`: rises 6 px and fades in after `delay_ms`.
pub(super) fn rise(id: &'static str, card: Stateful<Div>, delay_ms: u16) -> impl IntoElement {
    card.with_animation(
        id,
        Animation::new(Duration::from_millis(u64::from(delay_ms + motion::RISE)))
            .with_easing(motion::delayed(delay_ms, motion::RISE)),
        |card, t| card.opacity(t).relative().top(px(6. * (1. - t))),
    )
}
