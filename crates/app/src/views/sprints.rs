//! Sprints (G then S): the open project's backlog beside its current and coming sprints. A
//! sprint is a cycle; planning sets an issue's cycle, unplanning clears it. Project leads start
//! the next two-week sprint from here.
use std::collections::HashMap;

use crate::scale::px;
use domain::{Action, CycleId, Day, IssueId, ProjectId, StatusCategory, Target, can, overlaps};
use gpui_kit::{
    AnyElement, ElementId, Entity, FocusHandle, FontWeight, Role, SharedString, Subscription,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{IssuePatch, Op, Set};
use uuid::Uuid;

use super::{
    OpenSprints, Workspace,
    planning::{day_text, today},
    sidebar::control,
};
use crate::{icons::Icon, theme, ui};
use gpui_kit::component::{Sizable as _, button::ButtonVariants as _};

/// A new sprint runs two weeks.
const SPRINT_DAYS: i32 = 14;

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<IssueId, FocusHandle>,
    /// Narrows the backlog and every sprint to issues whose key or title holds it.
    search: Entity<InputState>,
    query: String,
    _search: Subscription,
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenSprints, window, cx| this.open_sprints(window, cx)))
}

/// One issue as the page lists it.
#[derive(Clone)]
struct Item {
    id: IssueId,
    key: String,
    title: String,
    category: StatusCategory,
    points: Option<u16>,
}

impl Item {
    /// Whether the key or title holds `query` (already lowercase); an empty query holds all.
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.key.to_lowercase().contains(query)
            || self.title.to_lowercase().contains(query)
    }
}

/// One sprint with its issues.
struct Sprint {
    id: CycleId,
    /// "Sprint 3", or "Sprint …" until the server numbers it.
    name: String,
    /// "Dec 15 to Dec 28".
    days: String,
    state: When,
    items: Vec<Item>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    Ended,
    Active,
    Upcoming,
}

impl When {
    fn of(starts: Day, ends: Day, day: Day) -> Self {
        if ends < day {
            Self::Ended
        } else if starts <= day {
            Self::Active
        } else {
            Self::Upcoming
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Ended => "Ended",
            Self::Active => "Active",
            Self::Upcoming => "Upcoming",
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
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search issues"));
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
                rows: HashMap::new(),
                search,
                query: String::new(),
                _search: events,
            };
            screen.focus.focus(window, cx);
            self.sprints = Some(screen);
        }
        cx.notify();
    }

    /// True if the page was open; the issues come back.
    pub(super) fn close_sprints(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.sprints.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Whether this user may plan `project`'s issues, and whether they may start sprints.
    fn may_plan(&self, project: ProjectId) -> (bool, bool) {
        let model = self.engine.model();
        let (Some(actor), Some(row)) = (model.actor(Some(project)), model.project(project)) else {
            return (false, false);
        };
        let target = Target {
            visibility: row.visibility,
            assignee: None,
        };
        (
            can(&actor, Action::EditIssue, &target),
            can(&actor, Action::ManageProject, &target),
        )
    }

    /// Starts the sprint after the last one, or today when none is still running.
    fn new_sprint(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let day = today();
        let (starts, clash) = {
            let model = self.engine.model();
            let cycles = model.cycles(project);
            let starts = cycles
                .iter()
                .map(|cycle| cycle.ends.plus(1))
                .max()
                .map_or(day, |next| next.max(day));
            let ends = starts.plus(SPRINT_DAYS - 1);
            let clash = cycles
                .iter()
                .any(|cycle| overlaps((cycle.starts, cycle.ends), (starts, ends)));
            (starts, clash)
        };
        if clash {
            return self.show_toast("Those days overlap another sprint.", cx);
        }
        let ends = starts.plus(SPRINT_DAYS - 1);
        let op = Op::CreateCycle {
            id: CycleId::from_uuid(Uuid::now_v7()),
            project,
            starts,
            ends,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            let text = format!(
                "Started a sprint from {} to {}.",
                day_text(starts, day),
                day_text(ends, day)
            );
            self.show_undo(text, step, cx);
        }
    }

    /// Puts `issue` in `sprint`, or back in the backlog with `None`.
    fn plan(&mut self, issue: IssueId, sprint: Option<CycleId>, cx: &mut Context<Self>) {
        let op = Op::UpdateIssue {
            id: issue,
            patch: IssuePatch {
                cycle: Some(sprint.map_or(Set::Clear, Set::To)),
                ..IssuePatch::default()
            },
        };
        self.edit(vec![op], cx);
    }

    /// The backlog (open issues in no live sprint) and the sprints worth showing: every one not
    /// ended, and the last ended one while it still holds open work.
    fn plan_board(&self, project: ProjectId) -> (Vec<Item>, Vec<Sprint>) {
        let model = self.engine.model();
        let day = today();
        let key = model
            .project(project)
            .map_or_else(String::new, |row| row.key.clone());
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let cycles = model.cycles(project);
        let mut issues: Vec<_> = model
            .issues()
            .filter(|issue| issue.project == project && !issue.archived && !issue.triage)
            .collect();
        issues.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let item = |issue: &protocol::IssueRow| Item {
            id: issue.id,
            key: format!("{key}-{}", issue.number),
            title: issue.title.clone(),
            category: states
                .get(&issue.state)
                .copied()
                .unwrap_or(StatusCategory::Todo),
            points: issue.estimate,
        };
        let open = |category: StatusCategory| {
            !matches!(category, StatusCategory::Done | StatusCategory::Canceled)
        };
        let backlog = issues
            .iter()
            .filter(|issue| {
                issue
                    .cycle
                    .is_none_or(|id| !cycles.iter().any(|cycle| cycle.id == id))
            })
            .map(|issue| item(issue))
            .filter(|item| open(item.category))
            .collect();
        let last_ended = cycles
            .iter()
            .filter(|cycle| cycle.ends < day)
            .map(|cycle| cycle.id)
            .next_back();
        let sprints = cycles
            .iter()
            .map(|cycle| {
                let number = if cycle.number == 0 {
                    "…".to_owned()
                } else {
                    cycle.number.to_string()
                };
                Sprint {
                    id: cycle.id,
                    name: format!("Sprint {number}"),
                    days: format!(
                        "{} to {}",
                        day_text(cycle.starts, day),
                        day_text(cycle.ends, day)
                    ),
                    state: When::of(cycle.starts, cycle.ends, day),
                    items: issues
                        .iter()
                        .filter(|issue| issue.cycle == Some(cycle.id))
                        .map(|issue| item(issue))
                        .collect(),
                }
            })
            .filter(|sprint| {
                sprint.state != When::Ended
                    || (Some(sprint.id) == last_ended
                        && sprint.items.iter().any(|item| open(item.category)))
            })
            .collect();
        (backlog, sprints)
    }
}

/// The Sprints page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.sprints.as_ref()?;
    let p = theme::palette(cx);
    let project = this.selected?;
    let (may_plan, may_start) = this.may_plan(project);
    let (mut backlog, mut sprints) = this.plan_board(project);
    let query = this
        .sprints
        .as_ref()
        .map_or_else(String::new, |s| s.query.clone());
    backlog.retain(|item| item.matches(&query));
    for sprint in &mut sprints {
        sprint.items.retain(|item| item.matches(&query));
    }
    // Planning from the backlog goes to the running sprint, else the next one.
    let target = sprints
        .iter()
        .find(|sprint| sprint.state == When::Active)
        .or_else(|| sprints.iter().find(|sprint| sprint.state == When::Upcoming))
        .map(|sprint| (sprint.id, sprint.name.clone()));
    let screen = this.sprints.as_mut()?;
    let screen_focus = screen.focus.clone();
    let search = screen.search.clone();
    let mut focus_of = |id: IssueId, cx: &mut Context<Workspace>| {
        screen
            .rows
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    };
    let backlog_rows: Vec<AnyElement> = backlog
        .into_iter()
        .map(|item| {
            let focus = focus_of(item.id, cx);
            let action = may_plan
                .then(|| target.clone())
                .flatten()
                .map(|(sprint, name)| Move::Into(sprint, name));
            item_row(item, &focus, action, &p, cx)
        })
        .collect();
    let mut cards = Vec::new();
    for sprint in sprints {
        let rows: Vec<AnyElement> = sprint
            .items
            .iter()
            .map(|item| {
                let focus = focus_of(item.id, cx);
                let action = may_plan.then_some(Move::Out);
                item_row(item.clone(), &focus, action, &p, cx)
            })
            .collect();
        cards.push(sprint_card(&sprint, rows, &p));
    }
    Some(
        div()
            .id("sprints")
            .key_context("Sprints")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Sprints")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(header(may_start, &search, &p, cx))
            .child(body(backlog_rows, cards, may_start, &p))
            .into_any_element(),
    )
}

/// Where an issue's button sends it.
enum Move {
    Into(CycleId, String),
    Out,
}

/// A scrolling column with its heading.
fn column(
    id: &'static str,
    heading: &'static str,
    detail: String,
    body: AnyElement,
    p: &theme::Palette,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_color(p.text_muted)
                        .font_weight(FontWeight::MEDIUM)
                        .child(heading),
                )
                .when(!detail.is_empty(), |head| {
                    head.child(
                        div()
                            .h(px(20.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(p.raised)
                            .font_family(theme::MONO)
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(detail),
                    )
                }),
        )
        .child(
            div()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        )
}

fn note(id: &'static str, text: &'static str, p: &theme::Palette) -> AnyElement {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text)
        .px_3()
        .py(px(20.))
        .rounded(px(8.))
        .border_1()
        .border_dashed()
        .border_color(p.border_strong)
        .text_color(p.text_muted)
        .text_size(px(12.5))
        .child(text)
        .into_any_element()
}

/// A sprint: name, days, state, progress, then its issues.
fn sprint_card(sprint: &Sprint, rows: Vec<AnyElement>, p: &theme::Palette) -> AnyElement {
    let total = sprint.items.len();
    let done = sprint
        .items
        .iter()
        .filter(|item| item.category == StatusCategory::Done)
        .count();
    let points: u32 = sprint
        .items
        .iter()
        .filter_map(|item| item.points)
        .map(u32::from)
        .sum();
    let share = ui::share(
        i64::try_from(done).unwrap_or(0),
        i64::try_from(total).unwrap_or(0),
    );
    let (fill, ink) = match sprint.state {
        When::Active => (p.accent, p.on_accent),
        When::Upcoming => (p.raised, p.text_muted),
        When::Ended => (p.warn_bg, p.warn),
    };
    let summary = match points {
        0 => format!("{done} of {total} done"),
        n => format!("{done} of {total} done · {n} pts"),
    };
    div()
        .id(ElementId::from(SharedString::from(format!(
            "sprint-{}",
            sprint.id
        ))))
        .role(Role::Group)
        .aria_label(sprint.name.clone())
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .rounded(px(12.))
        .bg(p.card)
        .border_1()
        .border_color(if sprint.state == When::Active {
            p.accent_text
        } else {
            p.border
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sprint.name.clone()),
                )
                .child(ui::badge(sprint.state.name(), fill, ink))
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(sprint.days.clone()),
                ),
        )
        .child(
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "sprint-meter-{}",
                    sprint.id
                ))))
                .child(ui::meter(
                    &[(share, p.status(StatusCategory::Done))],
                    None,
                    p,
                )),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(summary),
        )
        .child(
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "sprint-list-{}",
                    sprint.id
                ))))
                .role(Role::List)
                .aria_label(format!("{} issues, {total}", sprint.name))
                .flex()
                .flex_col()
                .gap_0p5()
                .children(rows),
        )
        .into_any_element()
}

/// One issue: status dot, key, title, points, and the button that moves it.
fn item_row(
    item: Item,
    focus: &FocusHandle,
    action: Option<Move>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let Item {
        id,
        key,
        title,
        category,
        points,
    } = item;
    let label = format!("{key} {title}");
    let button = action.map(|action| {
        let (selector, text, tip, to) = match action {
            Move::Into(sprint, name) => (
                format!("plan-{key}"),
                "Add",
                format!("Add to {name}"),
                Some(sprint),
            ),
            Move::Out => (
                format!("unplan-{key}"),
                "Remove",
                "Back to the backlog".to_owned(),
                None,
            ),
        };
        ui::Button::new(SharedString::from(format!("{selector}-button")))
            .debug_selector(move || selector.clone())
            .label(text)
            .ghost()
            .small()
            .tab_stop(false)
            .tooltip(tip)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.plan(id, to, cx);
            }))
    });
    control(
        SharedString::from(format!("plan-row-{id}")),
        Role::ListItem,
        label,
        focus,
        p,
    )
    .h(px(40.))
    .px(px(10.))
    .rounded(px(8.))
    .hover(|row| row.bg(p.hover))
    .flex()
    .items_center()
    .gap(px(10.))
    .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
    .child(ui::halo_dot(
        8.,
        p.status(category),
        p.status(category).opacity(0.25),
    ))
    .child(
        div()
            .flex_none()
            .font_family(theme::MONO)
            .text_size(px(11.5))
            .text_color(p.text_faint)
            .child(key),
    )
    .child(div().flex_1().min_w_0().truncate().child(title))
    .when_some(points, |row, points| {
        row.child(ui::badge(format!("{points}"), p.raised, p.text_muted))
    })
    .children(button)
    .into_any_element()
}

/// The title, and New sprint for those who may start one.
fn header(
    may_start: bool,
    search: &Entity<InputState>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .id("sprints-title")
                .role(Role::Heading)
                .aria_label("Sprints")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Sprints"),
        )
        .child(div().flex_1())
        .child(
            div()
                .w(px(240.))
                .debug_selector(|| "sprints-search".to_owned())
                .child(Input::new(search).aria_label("Search issues")),
        )
        .when(may_start, |header| {
            header.child(
                ui::Button::new("sprint-new")
                    .debug_selector(|| "sprint-new".to_owned())
                    .accessibility_label("New sprint")
                    .gap(px(6.))
                    .child(ui::icon(Icon::Plus, 14., p.on_primary))
                    .child("New sprint")
                    .primary()
                    .tooltip("Start the next two-week sprint")
                    .on_click(cx.listener(|this, _, _, cx| this.new_sprint(cx))),
            )
        })
}

/// The backlog on the left, the sprints on the right.
fn body(
    backlog: Vec<AnyElement>,
    cards: Vec<AnyElement>,
    may_start: bool,
    p: &theme::Palette,
) -> impl IntoElement {
    let count = backlog.len();
    let issues = match count {
        1 => "1 issue".to_owned(),
        n => format!("{n} issues"),
    };
    let no_sprint = cards.is_empty();
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .gap_4()
        .child(column(
            "backlog",
            "Backlog",
            issues.clone(),
            div()
                .id("backlog")
                .role(Role::List)
                .aria_label(format!("Backlog, {issues}"))
                .flex()
                .flex_col()
                .gap_0p5()
                .children(backlog)
                .when(count == 0, |list| {
                    list.child(note("backlog-empty", "Nothing waiting.", p))
                })
                .into_any_element(),
            p,
        ))
        .child(column(
            "planned",
            "Sprints",
            String::new(),
            div()
                .flex()
                .flex_col()
                .gap_3()
                .children(cards)
                .when(no_sprint, |list| {
                    let text = if may_start {
                        "No sprint yet. Start one to plan the backlog into it."
                    } else {
                        "No sprint yet. Project leads start sprints."
                    };
                    list.child(note("no-sprint", text, p))
                })
                .into_any_element(),
            p,
        ))
}
