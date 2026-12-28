//! A sprint's tasks: grouped by status on Active, where they can be picked, dragged between
//! groups and added from the backlog, and in one list on Upcoming (`Sprints.dc.html`).
use domain::{
    Day, IssueId, Priority, ProjectId, StatusCategory, WorkflowStateId, backlog_rank, due_as,
    in_backlog,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
    transparent_black,
};
use protocol::{IssuePatch, Op, Set};

use super::{
    super::{
        ChooseAll, FoldAll, Workspace,
        backlog::open_sprints,
        board::DraggedCard,
        picker::Value,
        planning::{day_and_minute, issue_key, points_text, today},
    },
    Sprint, Tab,
    kit::{self, Person},
    lines::{Line, Rows, lines},
    menu::{self, Look, Row},
    picks::{check, glyph},
    sprint_name,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette, StatusLook},
    ui::{self, tokens},
};

/// The groups in page order: each one's look (`StatusLook::slot`) and name.
const GROUPS: [(usize, &str); 4] = [
    (1, "In progress"),
    (2, "In review"),
    (0, "To do"),
    (3, "Done"),
];
/// How many tasks the add menu lists before it points to the Backlog page for the rest.
const ADD_SHOWN: usize = 50;

/// One of a sprint's tasks.
#[derive(Clone)]
pub(super) struct Task {
    pub(super) id: IssueId,
    pub(super) key: String,
    pub(super) title: String,
    /// Which of the design's four looks its status takes.
    pub(super) slot: usize,
    pub(super) status: String,
    pub(super) priority: Priority,
    pub(super) label: Option<String>,
    pub(super) due: Option<Day>,
    pub(super) due_minute: Option<u16>,
    pub(super) points: Option<u16>,
    pub(super) who: Option<Person>,
}

/// Ctrl+A picks every task shown and Z folds the groups.
pub(super) fn keys(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &ChooseAll, _, cx| {
        let all = this.sprint_order();
        if let Some(screen) = &mut this.sprints
            && screen.tab == Tab::Active
        {
            screen.walk.picked = all;
            cx.notify();
        }
    }))
    .on_action(cx.listener(|this, _: &FoldAll, _, cx| {
        if let Some(screen) = &mut this.sprints {
            let open = screen.folded.contains(&false);
            screen.folded = [open; 4];
            cx.notify();
        }
    }))
}

impl Workspace {
    /// The tasks the open tab lists, top to bottom.
    fn sprint_order(&self) -> Vec<IssueId> {
        let (Some(project), Some(screen)) = (self.selected, &self.sprints) else {
            return Vec::new();
        };
        let sprints = self.read_sprints(project);
        match screen.tab {
            Tab::Active => self.sprint_shown(sprints.current.as_ref()),
            Tab::Upcoming => sprints.next.map_or_else(Vec::new, |sprint| {
                sprint.tasks.iter().map(|task| task.id).collect()
            }),
            Tab::Done => Vec::new(),
        }
    }

    /// The running sprint's tasks on screen, top to bottom: found, and in a group that is open.
    pub(super) fn sprint_shown(&self, sprint: Option<&Sprint>) -> Vec<IssueId> {
        let Some(screen) = &self.sprints else {
            return Vec::new();
        };
        let tasks = self.sprint_tasks(sprint);
        GROUPS
            .iter()
            .zip(screen.folded)
            .filter(|(_, folded)| !folded)
            .flat_map(|((slot, _), _)| {
                let group = tasks.iter().filter(move |task| task.slot == *slot);
                group.map(|task| task.id)
            })
            .collect()
    }

    /// `sprint`'s tasks that the search and the person picked let through.
    fn sprint_tasks(&self, sprint: Option<&Sprint>) -> Vec<Task> {
        let (Some(sprint), Some(screen)) = (sprint, &self.sprints) else {
            return Vec::new();
        };
        let mine = |task: &&Task| {
            let who = task.who.as_ref().map(|person| person.user);
            (screen.who.is_empty() || who.is_some_and(|who| screen.who.contains(&who)))
                && (screen.query.is_empty()
                    || format!("{} {}", task.key, task.title)
                        .to_lowercase()
                        .contains(&screen.query))
        };
        sprint.tasks.iter().filter(mine).cloned().collect()
    }

    /// J and K: the next or previous task.
    pub(in crate::views) fn step_sprints(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_shown() {
            return;
        }
        let order = self.sprint_order();
        if let Some(screen) = &mut self.sprints {
            screen.walk.step(&order, delta, window, cx);
        }
    }

    /// The first of `project`'s statuses a group's tasks can take, never Canceled.
    pub(in crate::views) fn group_state(
        &self,
        project: ProjectId,
        slot: usize,
    ) -> Option<WorkflowStateId> {
        let model = self.engine.model();
        let mut states: Vec<_> = model
            .states()
            .filter(|state| {
                state.project == project
                    && state.category != StatusCategory::Canceled
                    && StatusLook::of(state).slot() == slot
            })
            .collect();
        // To do itself before Backlog, which shares its look.
        states.sort_by(|a, b| {
            let backlog = |state: &protocol::StateRow| state.category == StatusCategory::Backlog;
            (backlog(a), &a.sort_key).cmp(&(backlog(b), &b.sort_key))
        });
        states.first().map(|state| state.id)
    }

    /// Puts a backlog task in the running sprint, in `slot`'s group when one is named.
    fn add_to_sprint(&mut self, id: IssueId, slot: Option<usize>, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let Some((cycle, name)) = self
            .read_sprints(project)
            .current
            .map(|sprint| (sprint.id, sprint.name))
        else {
            return;
        };
        let mut ops = vec![Op::UpdateIssue {
            id,
            patch: IssuePatch {
                cycle: Some(Set::To(cycle)),
                ..IssuePatch::default()
            },
        }];
        ops.extend(
            slot.and_then(|slot| self.group_state(project, slot))
                .and_then(|state| self.pick_op(id, Value::State(state))),
        );
        let key = {
            let model = self.engine.model();
            model.issue(id).map(|issue| issue_key(&model, issue))
        };
        if let (Some(step), Some(key)) = (self.edit(ops, cx), key) {
            self.show_undo(format!("{key} added to {name}"), step, cx);
        }
    }

    /// A task dropped on another group takes that group's status.
    fn drop_in_group(
        &mut self,
        card: &DraggedCard,
        (slot, name): (usize, &'static str),
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else {
            return;
        };
        let here = {
            let model = self.engine.model();
            let state = model.issue(card.id).map(|issue| issue.state);
            model
                .states()
                .any(|row| Some(row.id) == state && StatusLook::of(row).slot() == slot)
        };
        if here {
            return;
        }
        let Some(op) = self
            .group_state(project, slot)
            .and_then(|state| self.pick_op(card.id, Value::State(state)))
        else {
            return;
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("{} moved to {name}", card.number), step, cx);
        }
    }
}

/// The open tasks outside the running sprint, most pressing first; picking one adds it. Without
/// any, the one row leads to the Backlog page.
pub(super) fn add_rows(this: &Workspace, slot: Option<usize>) -> Vec<Row> {
    let Some(project) = this.selected else {
        return Vec::new();
    };
    let current = this.read_sprints(project).current.map(|sprint| sprint.id);
    let model = this.engine.model();
    let states: std::collections::HashMap<_, _> =
        model.states().map(|s| (s.id, s.category)).collect();
    let mut waiting: Vec<_> = model
        .issues()
        .filter(|issue| {
            let category = states.get(&issue.state).copied();
            issue.project == project
                && !issue.archived
                && !issue.triage
                && in_backlog(
                    category.unwrap_or(StatusCategory::Todo),
                    issue.parent.is_none(),
                    issue.cycle.is_some() && issue.cycle == current,
                )
        })
        .collect();
    waiting.sort_by(|a, b| {
        (backlog_rank(a.priority), &a.sort_key).cmp(&(backlog_rank(b.priority), &b.sort_key))
    });
    let open = open_sprints(&model.cycles(project), today());
    let unplanned = waiting
        .iter()
        .filter(|issue| !issue.cycle.is_some_and(|cycle| open.contains(&cycle)))
        .count();
    let mut rows: Vec<Row> = waiting
        .iter()
        .take(ADD_SHOWN)
        .map(|issue| {
            let id = issue.id;
            let sprint = issue
                .cycle
                .and_then(|cycle| model.cycle(cycle))
                .filter(|cycle| !cycle.archived)
                .map_or_else(|| "Backlog".to_owned(), sprint_name);
            let points = issue
                .estimate
                .map_or_else(|| "No estimate".to_owned(), points_text);
            Row::new(issue.title.clone(), move |this, _, cx| {
                this.add_to_sprint(id, slot, cx);
            })
            .sub(format!(
                "{} \u{b7} {points} \u{b7} {sprint}",
                issue_key(&model, issue)
            ))
        })
        .collect();
    let more = match unplanned {
        0 => Some("The backlog is empty. Open it".to_owned()),
        n if waiting.len() > ADD_SHOWN => Some(format!("See all {n} in the Backlog")),
        _ => None,
    };
    rows.extend(
        more.map(|text| {
            Row::new(text, Workspace::open_backlog).mark(menu::Mark::Icon(Icon::Backlog))
        }),
    );
    rows
}

/// The running sprint's tasks in their status groups.
pub(super) fn card(
    this: &mut Workspace,
    sprint: &Sprint,
    project: ProjectId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let mut tasks = this.sprint_tasks(Some(sprint));
    let none = tasks.is_empty();
    let may = this.may_plan(project).0;
    let groups: Vec<_> = (0..GROUPS.len())
        .map(|at| {
            let rows = tasks.extract_if(.., |task| task.slot == GROUPS[at].0);
            let rows = rows.collect();
            group(this, at, rows, may, p, cx)
        })
        .collect();
    kit::card(&page)
        .id("sprints-tasks")
        .role(Role::Table)
        .aria_label("Sprint tasks")
        .overflow_hidden()
        .children(groups)
        .when(none, |card| {
            card.child(kit::nothing(
                "Nothing here",
                "Try a different filter or search.",
                &page,
            ))
        })
        .children(ui::corners(14., page.b1, page.bg))
}

/// One status: its header, which folds it, a button that adds a backlog task to it, and its
/// rows. A task dropped anywhere on it takes its status.
fn group(
    this: &mut Workspace,
    at: usize,
    rows: Vec<Task>,
    may: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (slot, name) = GROUPS[at];
    let folded = this.sprints.as_ref().is_some_and(|s| s.folded[at]);
    let count = rows.len();
    let look = this
        .selected
        .and_then(|project| this.group_state(project, slot))
        .and_then(|id| {
            let model = this.engine.model();
            model
                .states()
                .find(|state| state.id == id)
                .map(StatusLook::of)
        });
    let add = may.then(|| add_here(this, at, p, cx));
    let head = div()
        .h(px(40.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(page.thead)
        .when(at > 0, |head| head.border_t_1().border_color(page.line))
        .child(fold_button(at, (count, look), folded, p, cx))
        .children(add);
    let own: Vec<IssueId> = rows.iter().map(|task| task.id).collect();
    let rows = (!folded && count > 0).then(|| {
        lines(
            Rows {
                items: rows,
                height: kit::ROW,
                id: |task: &Task| task.id,
                walk: |this| this.sprints.as_mut().map(|screen| &mut screen.walk),
            },
            |this, task, line, cx| row(this, task, line, true, cx),
            cx,
        )
    });
    div()
        .id(("sprints-group", at))
        .debug_selector(move || format!("sprints-group-{at}"))
        .role(Role::RowGroup)
        .aria_label(format!("{name}, {count}"))
        .relative()
        .child(head)
        .children(rows)
        .child(
            // `inset 0 0 0 2px var(--acc)`, over the rows.
            div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(transparent_black())
                .drag_over::<DraggedCard>(move |ring, card, _, _| {
                    if own.contains(&card.id) {
                        ring
                    } else {
                        ring.border_color(page.acc)
                    }
                }),
        )
        .on_drop::<DraggedCard>(cx.listener(move |this, card, _, cx| {
            this.drop_in_group(card, (slot, name), cx);
        }))
}

/// The header's name and count behind a chevron, which folds the group.
fn fold_button(
    at: usize,
    (count, look): (usize, Option<StatusLook>),
    folded: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let name = GROUPS[at].1;
    let icon = look.map(|look| theme::status_icon(("sprints-group-icon", at), look, cx));
    div()
        .id(("sprints-fold", at))
        .debug_selector(move || format!("sprints-fold-{at}"))
        .role(Role::Button)
        .aria_label(format!("{name}, {count}"))
        .aria_expanded(!folded)
        .tab_index(0)
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|head| head.border_color(tokens::FOCUS_RING))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(screen) = &mut this.sprints {
                screen.folded[at] = !folded;
                cx.notify();
            }
        }))
        .child(ui::icon(
            if folded {
                Icon::Chevron
            } else {
                Icon::ChevronDown
            },
            13.,
            page.mu,
        ))
        .children(icon)
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .font_features(theme::tabular())
                .text_size(px(13.))
                .text_color(page.mu)
                .child(count.to_string()),
        )
}

/// "Add a task here": the add menu, into this group.
fn add_here(this: &mut Workspace, at: usize, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let id = SharedString::from(format!("sprints-add-{at}"));
    let look = Look {
        title: "Add from the backlog".into(),
        width: 320.,
        right: true,
        under: 28.,
    };
    let slot = GROUPS[at].0;
    let menu = menu::under(this, &id, &look, |this| add_rows(this, Some(slot)), p, cx);
    let label = format!("Add a task to {}", GROUPS[at].1);
    div()
        .relative()
        .flex_none()
        .child(
            glyph(id.clone(), label, Icon::Plus, &page).on_click(cx.listener(
                move |this, event: &ClickEvent, window, cx| {
                    this.press_menu(&id, event, window, cx);
                },
            )),
        )
        .children(menu)
}

/// Upcoming's one list.
pub(super) fn upcoming_rows(tasks: Vec<Task>, cx: &mut Context<Workspace>) -> AnyElement {
    lines(
        Rows {
            items: tasks,
            height: kit::ROW,
            id: |task| task.id,
            walk: |this| this.sprints.as_mut().map(|screen| &mut screen.walk),
        },
        |this, task, line, cx| row(this, task, line, false, cx),
        cx,
    )
}

/// One task. On Active (`full`) it can be dragged and picked and shows its status and timer.
fn row(
    this: &mut Workspace,
    task: &Task,
    line: &Line,
    full: bool,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let id = task.id;
    let at = (id, task.key.as_str());
    let tracking = this
        .engine
        .model()
        .running_timer()
        .is_some_and(|entry| entry.issue == id);
    let (picked, lifted) = this.sprints.as_ref().map_or((false, false), |screen| {
        (screen.walk.picked.contains(&id), screen.drag == Some(id))
    });
    let done = task.slot == 3;
    let due = if done {
        task.due
    } else {
        due_as(task.due, task.due_minute, day_and_minute())
    };
    // The page is 58 px wider than its cards; the design hides cells by the page's width.
    let width = line.width + 58.;
    let (middle, wide) = (width > 720., width > 900.);
    let pad = if full { 12. } else { 14. };
    let row = kit::row(
        format!("sprints-row-{id}").into(),
        (
            Role::Row,
            format!("{} {}, {}", task.key, task.title, task.status),
        ),
        line,
        (pad, picked),
    )
    .debug_selector({
        let key = task.key.clone();
        move || format!("sprints-{key}")
    })
    .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
    .when(full && middle, |row| {
        row.child(kit::grip(line.focused, &page))
    })
    .when(full, |row| {
        row.child(check(at, picked, line.focused, &page, cx))
    })
    .child(kit::priority(at, task.priority, line.p, cx))
    .when(middle, |row| row.child(kit::key(&task.key, &page)))
    .child(kit::task_title(&task.title, (done, tracking), &page))
    .when(wide, |row| {
        row.children(task.label.as_ref().map(|label| kit::chip(label, &page)))
    })
    .when(full && middle, |row| {
        let look = page.status_pills[task.slot];
        row.child(kit::status(at, &task.status, look, cx))
    })
    .child(kit::due(at, (due, done, today()), &page, cx))
    .when(middle, |row| {
        row.child(kit::estimate(at, task.points, &page, cx))
    })
    .child(kit::assignee(at, task.who.as_ref(), line.p, cx));
    if !full {
        return row.into_any_element();
    }
    let (label, icon) = if tracking {
        ("Stop timer", Icon::Stop)
    } else {
        ("Start timer", Icon::Play)
    };
    let timer = glyph(
        format!("row-timer-{}", task.key).into(),
        label.to_owned(),
        icon,
        &page,
    )
    .tab_stop(false)
    .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.toggle_row_timer(id, cx);
    }));
    let dragged = DraggedCard::new(id, &task.key.clone().into(), &task.title.clone().into());
    let workspace = cx.entity();
    row.child(kit::on_hover(div().flex_none().child(timer), line.focused))
        .on_drag(dragged.in_row(), move |card, _, _, cx| {
            workspace.update(cx, |this, _| {
                if let Some(screen) = &mut this.sprints {
                    screen.drag = Some(id);
                }
            });
            cx.new(|_| card.clone())
        })
        .when(lifted && cx.has_active_drag(), |row| row.opacity(0.4))
        .into_any_element()
}
