//! Sprints (G then S): the open project's running sprint with its figures, work left, team load
//! and tasks, the next sprint, and how the ended ones went (`Sprints.dc.html`). A sprint is a
//! cycle; tasks join it from here or from the Backlog page.
pub(super) mod burndown;
pub(super) mod change;
pub(super) mod kit;
pub(super) mod lines;
pub(super) mod menu;
pub(super) mod picks;
mod tasks;

use std::time::Duration;

use client::Insights as Loaded;
use domain::{
    CycleId, CyclePhase, Day, IssueId, ProjectId, SprintPoints, StatusCategory, UserId, phase,
    rounded_percent, sprint_day, velocity_tenths,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, ClickEvent, Div, Entity, FocusHandle, FontWeight,
    Role, SharedString, Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    relative,
};
use protocol::{CycleRow, Op};

use super::{
    ArchiveSprint, OpenSprints, Workspace,
    confirm::{self, Question},
    planning::{date_text, issue_key, today},
    project_header::avatar_slots,
    team,
};
use crate::theme::wave::zone;
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette, StatusLook},
    ui::{self, tokens},
};
use burndown::{Burn, Chart, tenths_text};
use kit::{Figure, Person};
use lines::Walk;
use menu::{Look, Mark, Menus, Row};
use tasks::Task;

/// How many ended sprints the velocity chart compares.
const VELOCITY_SHOWN: usize = 8;
/// Everyone's bars in Team load share a scale of at least this many points.
const LOAD_SCALE: u32 = 13;

/// The page's tabs.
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
    pub(super) focus: FocusHandle,
    tab: Tab,
    tabs: [FocusHandle; 3],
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
    /// "Complete sprint", and the dialog it opens.
    finish: FocusHandle,
    closing: Option<change::Closing>,
    plan: FocusHandle,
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

/// One person's share of a sprint.
struct Load {
    person: Person,
    points: SprintPoints,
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
    /// None for an ended sprint, which shows only its points.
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

    /// The one sprint `tab` shows; Completed lists many.
    fn on(&self, tab: Tab) -> Option<&Sprint> {
        match tab {
            Tab::Active => self.current.as_ref(),
            Tab::Upcoming => self.next.as_ref(),
            Tab::Done => None,
        }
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
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search this sprint"));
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
                tabs: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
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
                closing: None,
                plan: cx.focus_handle().tab_stop(true),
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

    /// Archives the sprint the open tab shows. Its tasks go back to the backlog; Undo brings all
    /// of it back.
    fn archive_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.sprint_to("archive", cx) else {
            return;
        };
        let question = Question {
            title: format!("Archive {name}?"),
            text: "Its tasks go back to the backlog.".to_owned(),
            verb: "Archive sprint",
            icon: Icon::Vault,
        };
        let op = Op::ArchiveCycle { id, archived: true };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(format!("Archived {name}."), step, cx);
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

    fn read_sprints(&self, project: ProjectId) -> Sprints {
        let model = self.engine.model();
        let day = today();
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
            let mut sprint = Sprint {
                id: cycle.id,
                number: cycle.number,
                name: sprint_name(cycle),
                goal: cycle.goal.clone(),
                starts: cycle.starts,
                ends: cycle.ends,
                phase: phase(cycle.starts, cycle.ends, cycle.completed, day),
                points: SprintPoints::default(),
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
                        });
                        load.len() - 1
                    });
                    load[at].points.add(category, review, issue.estimate);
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
        let done: Vec<u32> = sprints.ended.iter().map(|s| s.points.done).collect();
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

/// "starts in 10 days".
fn wait_text(starts: Day, day: Day) -> String {
    match starts.days() - day.days() {
        1 => "starts tomorrow".to_owned(),
        wait => format!("starts in {wait} days"),
    }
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
        .zip(burn.as_ref())
        .map(|(sprint, burn)| {
            zone("sprints-stats", &p, |p| {
                let figures = figures(sprint, burn, day, p);
                kit::figures("sprints-stats", "Sprint progress", figures, p)
            })
        });
    let body = match tab {
        Tab::Active => match (&sprints.current, &burn) {
            (Some(sprint), Some(burn)) => {
                active(this, project, (sprint, burn), &sprints, window, &p, cx)
            }
            _ => empty("No sprint is running.", &page),
        },
        Tab::Upcoming => sprints.next.as_ref().map_or_else(
            || empty("No sprint is planned yet.", &page),
            |sprint| upcoming(sprint, sprints.velocity, day, &p, cx),
        ),
        Tab::Done if sprints.ended.is_empty() => empty("No sprint has ended yet.", &page),
        Tab::Done => ended(&sprints.ended, width, &p),
    };
    let header = zone("sprints-header", &p, |p| {
        header(this, project, &sprints, p, cx)
    });
    let toolbar = zone("sprints-toolbar", &p, |p| {
        toolbar(this, &sprints, project, window, p, cx)
    });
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
                    sprints
                        .headline()
                        .filter(|sprint| !sprint.goal.is_empty())
                        .map(|sprint| {
                            zone("sprints-goal", &p, |p| goal(sprint, &tokens::page(p.mode)))
                        }),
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

/// The Active tab: the work left and the team's load, over the sprint's tasks.
fn active(
    this: &mut Workspace,
    project: ProjectId,
    (sprint, burn): (&Sprint, &Burn),
    sprints: &Sprints,
    window: &mut Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let chart = zone("sprints-burndown", p, |p| {
        burndown::card(this, burn, window, p, cx)
    });
    let load = zone("sprints-load", p, |p| {
        team_load(this, sprint, sprints, p, cx)
    });
    let tasks = zone("sprints-tasks", p, |p| {
        tasks::card(this, sprint, project, p, cx)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(pair(
            this.page_width(window),
            ("sprints-in-burndown", chart),
            ("sprints-in-load", load),
        ))
        .child(motion::rise_over("sprints-in-tasks", tasks, 0, 300))
        .into_any_element()
}

/// The Completed tab: the sprints that ended, and what each got done.
fn ended(ended: &[Sprint], width: f32, p: &Palette) -> AnyElement {
    let list = zone("sprints-past", p, |p| past(ended, p));
    let velocity = zone("sprints-velocity", p, |p| {
        velocity(ended, &tokens::page(p.mode))
    });
    pair(
        width,
        ("sprints-in-past", list),
        ("sprints-in-velocity", velocity),
    )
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

/// Breadcrumb, the sprint's name, phase and dates, the team, and Complete sprint while one runs.
fn header(
    this: &mut Workspace,
    project: ProjectId,
    sprints: &Sprints,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let stack = team::stack(this, project, "sprints-team", p, cx);
    let running = sprints.current.is_some();
    let complete = running.then(|| change::complete_button(this, project, p, cx));
    let complete = complete.flatten();
    let headline = sprints.headline();
    let title = headline.map_or_else(|| "Sprints".to_owned(), |sprint| sprint.name.clone());
    let title_row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(10.))
        .gap_y(px(8.))
        .child(kit::title("sprints-title", title, &page))
        .children(headline.map(|sprint| phase_pill(sprint.phase, &page)))
        .children(headline.map(|sprint| {
            div()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(dates(sprint.starts, sprint.ends))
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
                .min_w(px(240.))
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
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(stack)
                .children(complete),
        )
}

/// "Active", "Upcoming" or "Completed" after a 6 px dot, 24 px tall.
fn phase_pill(phase: CyclePhase, page: &tokens::PageColors) -> Div {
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

/// The tabs and Edit sprint, then on Active the search, whose tasks and Add from backlog, elsewhere Plan in
/// Backlog. Without a running sprint, Add from backlog goes to the page that plans one.
fn toolbar(
    this: &mut Workspace,
    sprints: &Sprints,
    project: ProjectId,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let shown = this.sprints.as_ref().and_then(|s| sprints.on(s.tab));
    let may_edit = shown.filter(|_| this.may_plan(project).1);
    let edit = may_edit.and_then(|sprint| change::edit_button(this, sprint, p, cx));
    let current = sprints.current.as_ref();
    let Some(screen) = &this.sprints else {
        return div();
    };
    let tab = screen.tab;
    let track = segmented::track("sprints-tabs", "Sprints", Size::Large, p.mode).children(
        TABS.iter()
            .zip(&screen.tabs)
            .map(|((each, name, id), handle)| {
                let each = *each;
                segmented::tab(
                    (*id).into(),
                    *name,
                    each == tab,
                    handle,
                    Size::Large,
                    p.mode,
                )
                .px(px(13.))
                .on_click(cx.listener(move |this, _, _, cx| this.show_sprint_tab(each, cx)))
                .child(*name)
            }),
    );
    let bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(track)
        .child(div().flex_1())
        .children(edit);
    if tab != Tab::Active {
        return bar.child(
            ui::outlined("sprints-plan", "Plan in Backlog", &screen.plan, p)
                .px(px(12.))
                .rounded(px(10.))
                .border_color(page.b2)
                .gap(px(7.))
                .on_click(cx.listener(|this, _, window, cx| this.open_backlog(window, cx)))
                .child(ui::icon(Icon::Bolt, 15., page.tx))
                .child(ui::words("Plan in Backlog")),
        );
    }
    let (search, add) = (screen.search.clone(), screen.add.clone());
    let may = this.may_plan(project).0;
    let running = current.is_some();
    let everyone = current.map(|sprint| everyone(this, sprint, p, cx));
    let menu = Look {
        title: "Add from the backlog".into(),
        width: 320.,
        right: true,
        under: 36.,
    };
    let menu = menu::under(
        this,
        "sprints-add",
        &menu,
        |this| tasks::add_rows(this, None),
        p,
        cx,
    );
    bar.when(running, |bar| {
        bar.child(kit::search_field(
            ("sprints-search", "Search this sprint"),
            (&search, 200.),
            window,
            &page,
            cx,
        ))
    })
    .children(everyone)
    .when(may || !running, |bar| {
        bar.child(
            div()
                .relative()
                .child(
                    ui::primary("sprints-add", "Add from backlog", &add, p)
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            if running {
                                this.press_menu(&"sprints-add".into(), event, window, cx);
                            } else {
                                this.open_backlog(window, cx);
                            }
                        }))
                        .child(ui::icon(Icon::Plus, 14., page.onpri))
                        .child(ui::words("Add from backlog")),
                )
                .children(menu),
        )
    })
}

/// Whose tasks show: a button naming them, and its menu of everyone with a task here.
fn everyone(
    this: &mut Workspace,
    sprint: &Sprint,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let people: Vec<Person> = sprint.load.iter().map(|row| row.person.clone()).collect();
    let (who, focus) = this.sprints.as_ref().map_or_else(
        || (Vec::new(), cx.focus_handle()),
        |screen| (screen.who.clone(), screen.everyone.clone()),
    );
    let name = match who[..] {
        [] => "Everyone".to_owned(),
        [one] => (people.iter().find(|person| person.user == one))
            .map_or_else(|| "1 person".to_owned(), Person::first_name),
        _ => format!("{} people", who.len()),
    };
    let look = Look {
        title: "Show tasks for".into(),
        width: 210.,
        right: false,
        under: 36.,
    };
    let menu = menu::under(
        this,
        "sprints-everyone",
        &look,
        |_| {
            let everyone = Row::new("Everyone", |this, _, cx| this.show_sprint_person(None, cx))
                .mark(Mark::Icon(Icon::User))
                .on(who.is_empty());
            let people = people.into_iter().map(|person| {
                let user = person.user;
                Row::new(person.name.clone(), move |this, _, cx| {
                    this.show_sprint_person(Some(user), cx);
                })
                .on(who.contains(&user))
                .mark(Mark::Face(person))
            });
            std::iter::once(everyone).chain(people).collect()
        },
        p,
        cx,
    );
    div()
        .relative()
        .child(
            ui::outlined("sprints-everyone", "Show tasks for", &focus, p)
                .px(px(12.))
                .rounded(px(10.))
                .border_color(page.b2)
                .gap(px(7.))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    this.press_menu(&"sprints-everyone".into(), event, window, cx);
                }))
                .child(ui::icon(Icon::Lines, 15., page.tx))
                .child(ui::words(name))
                .child(ui::icon(Icon::ChevronDown, 12., page.tx)),
        )
        .children(menu)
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

/// `.in`: rises 6 px and fades in over .3 s after `delay_ms`.
pub(super) fn rise(id: &'static str, card: Stateful<Div>, delay_ms: u16) -> impl IntoElement {
    card.with_animation(
        id,
        Animation::new(Duration::from_millis(u64::from(delay_ms) + 300))
            .with_easing(motion::delayed(delay_ms, 300)),
        |card, t| card.opacity(t).relative().top(px(6. * (1. - t))),
    )
}

/// Progress, Time, Pace and Scope. Pace and the scope's change come with the server's report.
fn figures(sprint: &Sprint, burn: &Burn, day: Day, p: &Palette) -> [Figure; 4] {
    let page = tokens::page(p.mode);
    let points = sprint.points;
    let all = points.committed;
    let (at, length) = sprint_day(sprint.starts, sprint.ends, day);
    let figure = |name: &'static str, meta: String, value: String, parts| Figure {
        name: name.into(),
        meta,
        meta_ink: page.mu,
        value,
        parts,
        mark: None,
    };
    let progress = figure(
        "Progress",
        format!("{} of {all} pts", points.done),
        format!("{}%", rounded_percent(points.done, all)),
        vec![
            (share(points.done, all), tokens::MARK_DONE),
            (share(points.review, all), tokens::MARK_REVIEW),
            (share(points.doing, all), tokens::MARK_DOING),
        ],
    );
    let time = figure(
        "Time",
        match sprint.ends.days() - day.days() {
            0 => "Last day".to_owned(),
            1 => "1 day left".to_owned(),
            left => format!("{left} days left"),
        },
        format!("Day {at} of {length}"),
        vec![(ui::share(at.into(), length.into()), page.mu2)],
    );
    let last = if let Burn::Ready(chart) = burn {
        let (left, ideal, behind) = chart.pace();
        let (first, now) = chart.scope();
        let ink = if behind > 0 {
            tokens::MARK_DOING
        } else {
            tokens::MARK_DONE
        };
        let most = now.max(first).max(1);
        let speed = Figure {
            mark: Some(ui::share(ideal, i64::from(most) * 10)),
            ..figure(
                "Pace",
                format!("Ideal is {} left", tenths_text(ideal)),
                pace_text(behind),
                vec![(share(left, most), ink)],
            )
        };
        let scope = figure(
            "Scope",
            match i64::from(now) - i64::from(first) {
                0 => "No change".to_owned(),
                more if more > 0 => format!("+{more} since start"),
                fewer => format!("\u{2212}{} since start", fewer.unsigned_abs()),
            },
            format!("{now} pts"),
            vec![
                (share(first.min(now), most), page.b4),
                (share(now.saturating_sub(first), most), page.acc),
            ],
        );
        [speed, scope]
    } else {
        let wait = match burn {
            Burn::Offline => "Offline",
            Burn::Missing | Burn::Ready(_) => "Not known",
            Burn::Loading => "Loading",
        };
        [
            figure("Pace", wait.to_owned(), "\u{2013}".to_owned(), Vec::new()),
            figure(
                "Scope",
                wait.to_owned(),
                format!("{all} pts"),
                vec![(share(all, all), page.b4)],
            ),
        ]
    };
    let [speed, scope] = last;
    [progress, time, speed, scope]
}

/// "4.5 pts behind", "2 pts ahead" or "On pace".
fn pace_text(behind: i64) -> String {
    match behind {
        0 => "On pace".to_owned(),
        behind if behind > 0 => format!("{} pts behind", tenths_text(behind)),
        ahead => format!("{} pts ahead", tenths_text(ahead)),
    }
}

/// Each person's points by where their tasks stand; pressing one shows only their tasks.
fn team_load(
    this: &Workspace,
    sprint: &Sprint,
    sprints: &Sprints,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let who = (this.sprints.as_ref()).map_or(&[][..], |screen| &screen.who);
    let note = sprints.velocity.map(|tenths| {
        let over = match sprints.ended.len() {
            1 => "in the last sprint",
            2 => "per sprint on average over the last two sprints",
            _ => "per sprint on average over the last three sprints",
        };
        format!("The team finished {} points {over}.", whole(tenths))
    });
    let people: Vec<_> = sprint
        .load
        .iter()
        .enumerate()
        .map(|(at, row)| person_load(at, row, who.contains(&row.person.user), p, cx))
        .collect();
    let nobody = people.is_empty().then(|| {
        div()
            .px(px(8.))
            .py(px(9.))
            .text_size(px(13.))
            .text_color(page.mu)
            .child("Nobody has a task in this sprint yet.")
    });
    kit::card(&page)
        .id("sprints-load")
        .role(Role::Group)
        .aria_label("Team load")
        .pt(px(13.))
        .px(px(10.))
        .pb(px(10.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().px(px(6.)).child(kit::card_head(
            "Team load",
            Some(kit::sub(
                "sprints-load-sub",
                "Pick a person to filter the tasks",
                &page,
            )),
            &page,
        )))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(people)
                .children(nobody),
        )
        .children(note.map(|note| {
            div()
                .id("sprints-velocity-note")
                .role(Role::Label)
                .aria_label(SharedString::from(note.clone()))
                .pt(px(12.))
                .px(px(8.))
                .pb(px(4.))
                .border_t_1()
                .border_color(page.line)
                .text_size(px(12.5))
                .line_height(relative(1.5))
                .text_color(page.mu)
                .child(note)
        }))
}

/// One person: face, name and "0 of 7 pts" over a bar of done, in review, in progress and to do.
fn person_load(
    at: usize,
    row: &Load,
    on: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let points = row.points;
    let most = points.committed.max(LOAD_SCALE);
    let text = format!("{} of {} pts", points.done, points.committed);
    let user = row.person.user;
    div()
        .id(("sprints-person", at))
        .debug_selector(move || format!("sprints-person-{at}"))
        .role(Role::Button)
        .aria_label(SharedString::from(format!("{}, {text}", row.person.name)))
        .aria_toggled(on.into())
        .tab_index(0)
        .w_full()
        .flex()
        .items_center()
        .gap(px(11.))
        .px(px(8.))
        .py(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .m(px(-1.))
        .cursor_pointer()
        .when(on, |row| row.bg(page.hov))
        .hover(move |row| row.bg(page.hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.show_sprint_person((!on).then_some(user), cx);
        }))
        .child(kit::face(Some(&row.person), 28., 10., p))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(page.tx)
                                .child(row.person.name.clone()),
                        )
                        .child(
                            div()
                                .font_features(theme::tabular())
                                .text_size(px(12.5))
                                .text_color(page.tx3)
                                .child(text),
                        ),
                )
                .child(ui::meter(
                    &[
                        (share(points.done, most), tokens::MARK_DONE),
                        (share(points.review, most), tokens::MARK_REVIEW),
                        (share(points.doing, most), tokens::MARK_DOING),
                        (share(points.to_do(), most), page.b4),
                    ],
                    p,
                )),
        )
}

/// The next sprint: its dates, how much is planned against the team's velocity, and its tasks.
fn upcoming(
    sprint: &Sprint,
    velocity: Option<u32>,
    day: Day,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let planned = sprint.points.committed;
    let target = velocity.map(whole);
    let label = target.map_or_else(
        || format!("{planned} pts planned"),
        |target| format!("{planned} of {target} pts planned"),
    );
    let fill = target.map_or(0., |target| share(planned, target.max(1)).min(1.));
    let when = format!(
        "{} \u{b7} {}",
        dates(sprint.starts, sprint.ends),
        wait_text(sprint.starts, day)
    );
    let rows = tasks::upcoming_rows(sprint.tasks.clone(), cx);
    let card = kit::card(&page)
        .id("sprints-upcoming")
        .role(Role::Group)
        .aria_label(SharedString::from(sprint.name.clone()))
        .overflow_hidden()
        .child(
            div()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    kit::card_head(
                        &sprint.name,
                        Some(kit::sub("sprints-upcoming-dates", when, &page)),
                        &page,
                    )
                    .child(
                        div()
                            .id("sprints-upcoming-planned")
                            .role(Role::Label)
                            .aria_label(SharedString::from(label.clone()))
                            .font_features(theme::tabular())
                            .text_size(px(13.))
                            .text_color(page.tx3)
                            .child(label),
                    ),
                )
                .child(bar(6., &page).child(filled("sprints-upcoming-fill", fill, page.acc))),
        )
        .child(if sprint.tasks.is_empty() {
            kit::nothing(
                "Nothing planned yet",
                "Plan tasks into this sprint from the backlog.",
                &page,
            )
            .border_t_1()
            .border_color(page.line)
            .into_any_element()
        } else {
            rows
        })
        .children(ui::corners(14., page.b1, page.bg));
    motion::rise_over("sprints-in-upcoming", card, 0, 300).into_any_element()
}

/// A bar's track.
fn bar(height: f32, page: &tokens::PageColors) -> Div {
    div()
        .h(px(height))
        .rounded(px(3.))
        .overflow_hidden()
        .bg(page.track)
}

/// `.gx`: a bar's fill growing to its share over .6 s.
fn filled(id: impl Into<gpui_kit::ElementId>, share: f32, ink: gpui_kit::Rgba) -> impl IntoElement {
    div().h_full().rounded(px(3.)).bg(ink).with_animation(
        id,
        Animation::new(Duration::from_millis(600)).with_easing(motion::delayed(0, 600)),
        move |bar, t| bar.w(relative(share * t)),
    )
}

/// The Past sprints table's columns: Sprint 22%, Dates 24%, Completed 36% and Points 18%.
fn past_columns<E: ParentElement + Styled>(row: E, [name, dates, done, points]: [Div; 4]) -> E {
    let cell = |cell: Div, share: f32| {
        cell.w(relative(share))
            .flex_none()
            .min_w_0()
            .px(px(10.))
            .whitespace_nowrap()
    };
    row.flex()
        .items_center()
        .child(cell(name, 0.22).pl(px(16.)))
        .child(cell(dates, 0.24))
        .child(cell(done, 0.36))
        .child(cell(points, 0.18).pr(px(16.)).text_right())
}

/// The ended sprints, newest first: when each ran and how much of it was finished.
fn past(ended: &[Sprint], p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let rows = ended.iter().rev().enumerate().map(|(at, sprint)| {
        let SprintPoints {
            done, committed, ..
        } = sprint.points;
        let percent = rounded_percent(done, committed);
        let ink = if done == committed {
            tokens::MARK_DONE
        } else {
            page.acc
        };
        let figures = |text: String| div().font_features(theme::tabular()).child(text);
        let row = div()
            .id(("sprints-past", at))
            .role(Role::Row)
            .aria_label(SharedString::from(format!(
                "{}, {}, {done} of {committed} points",
                sprint.name,
                dates(sprint.starts, sprint.ends)
            )))
            .h(px(46.))
            .when(at + 1 < ended.len(), |row| {
                row.border_b_1().border_color(page.line)
            })
            .hover(move |row| row.bg(page.row_hov));
        past_columns(
            row,
            [
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(sprint.name.clone()),
                div()
                    .text_color(page.tx3)
                    .child(dates(sprint.starts, sprint.ends)),
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(bar(5., &page).flex_1().child(filled(
                        ("sprints-past-fill", at),
                        share(done, committed).min(1.),
                        ink,
                    )))
                    .child(figures(format!("{percent}%")).w(px(40.))),
                figures(format!("{done} of {committed}")),
            ],
        )
    });
    let head = |name: &'static str| div().font_weight(FontWeight::MEDIUM).child(name);
    kit::card(&page)
        .id("sprints-past")
        .role(Role::Table)
        .aria_label("Past sprints")
        .overflow_hidden()
        .text_size(px(13.))
        .text_color(page.tx)
        .child(
            div()
                .px(px(16.))
                .pt(px(13.))
                .pb(px(6.))
                .child(kit::card_head("Past sprints", None, &page)),
        )
        .child(past_columns(
            div()
                .h(px(38.))
                .border_b_1()
                .border_color(page.line)
                .text_size(px(12.))
                .text_color(page.mu),
            [
                head("Sprint"),
                head("Dates"),
                head("Completed"),
                head("Points"),
            ],
        ))
        .children(rows)
        .children(ui::corners(14., page.b1, page.bg))
}

/// Points finished in each of the last ended sprints, oldest first.
fn velocity(ended: &[Sprint], page: &tokens::PageColors) -> Stateful<Div> {
    let shown = &ended[ended.len().saturating_sub(VELOCITY_SHOWN)..];
    let most = shown.iter().map(|s| s.points.committed.max(s.points.done));
    let [top, ..] = burndown::y_ticks(most.max().unwrap_or(0));
    let columns = shown.iter().enumerate().map(|(at, sprint)| {
        let done = sprint.points.done;
        let height = 120. * share(done, top);
        div()
            .id(("sprints-velocity-sprint", at))
            .role(Role::Group)
            .aria_label(SharedString::from(format!(
                "{}, {done} points finished",
                sprint.name
            )))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .font_features(theme::tabular())
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx)
                    .child(done.to_string()),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(56.))
                    .rounded_t(px(7.))
                    .rounded_b(px(3.))
                    .bg(page.acc)
                    .with_animation(
                        ("sprints-completed", at),
                        // `.gy`: .5 s.
                        Animation::new(Duration::from_millis(500))
                            .with_easing(motion::delayed(0, 500)),
                        move |bar, t| bar.h(px(height * t)),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(match sprint.number {
                        0 => "S…".to_owned(),
                        number => format!("S{number}"),
                    }),
            )
    });
    kit::card(page)
        .id("sprints-velocity")
        .role(Role::Group)
        .aria_label("Velocity")
        .px(px(16.))
        .pt(px(13.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(kit::card_head(
            "Velocity",
            Some(kit::sub(
                "sprints-velocity-sub",
                "Points finished per sprint",
                page,
            )),
            page,
        ))
        .child(
            div()
                .h(px(170.))
                .flex()
                .items_end()
                .gap(px(14.))
                .children(columns),
        )
}
