//! The dialog that starts a sprint: its name, its goal and its last day, with the work planned
//! into it against what the team usually finishes.
use std::{collections::HashMap, rc::Rc};

use domain::{
    CYCLE_GOAL_MAX, CYCLE_NAME_MAX, CycleId, CyclePhase, Day, ProjectId, SprintPoints,
    StatusCategory, cycle_goal, cycle_name, over_capacity, parse_day,
};
use gpui_kit::{
    AnyElement, App, Div, Entity, FocusHandle, Focusable as _, FontWeight, Role, SharedString,
    Stateful, Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{CyclePatch, Op};

use super::{sprint_name, whole};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        StartSprint, Workspace,
        backlog::point_count,
        milestones::{field, labelled},
        people::kit,
        picker::field::{DayEvent, DayField},
        planning::{field_date, today},
    },
};

/// What can be wrong in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Name,
    Goal,
    Ends,
}

pub(in crate::views) struct Starting {
    sprint: CycleId,
    ends: kit::Ends,
    name: Entity<InputState>,
    goal: Entity<InputState>,
    /// The last day as text, and the field with its calendar around it.
    last: Entity<InputState>,
    day: Entity<DayField>,
    /// The name and goal it opened with: only what this person changed is sent.
    was: [String; 2],
    wrong: Option<(Part, SharedString)>,
    back: Option<FocusHandle>,
    _events: [Subscription; 4],
}

impl Workspace {
    /// The sprint that runs in `project` today.
    pub(in crate::views) fn running_sprint(&self, project: ProjectId) -> Option<CycleId> {
        self.sprint_in(project, CyclePhase::Current)
    }

    /// The first sprint of `project` in that phase.
    fn sprint_in(&self, project: ProjectId, wanted: CyclePhase) -> Option<CycleId> {
        let (model, day) = (self.engine.model(), today());
        let cycles = model.cycles(project).into_iter();
        cycles
            .filter(|cycle| model.cycle_phase(cycle, day) == wanted)
            .min_by_key(|cycle| cycle.starts)
            .map(|cycle| cycle.id)
    }

    /// Start sprint from anywhere: the next one.
    pub(super) fn start_next(
        &mut self,
        _: &StartSprint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else {
            return self.show_toast(self.no_project_yet(), cx);
        };
        if self.running_sprint(project).is_some() {
            let text = "A sprint is running. Complete it before the next one starts.";
            return self.show_toast(text, cx);
        }
        match self.sprint_in(project, CyclePhase::Upcoming) {
            Some(next) => self.ask_to_start(next, window, cx),
            None => self.show_toast("No sprint is planned. Create one first.", cx),
        }
    }

    pub(in crate::views) fn ask_to_start(
        &mut self,
        sprint: CycleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cycle) = self.engine.model().cycle(sprint).cloned() else {
            return;
        };
        if !self.may_plan(cycle.project).1 {
            return self.show_toast("Only project leads can start sprints.", cx);
        }
        let day = today();
        // As long as it was planned.
        let last = day.plus(cycle.ends.days() - cycle.starts.days());
        let mut input = |hint: String, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let unnamed = protocol::CycleRow {
            name: String::new(),
            ..cycle.clone()
        };
        let name = input(sprint_name(&unnamed), cycle.name.clone());
        let goal = input(
            "What should be true when it ends?".to_owned(),
            cycle.goal.clone(),
        );
        let last = input("Pick a day".to_owned(), field_date(last));
        let field = cx.new(|cx| {
            let label = ("start-ends", "Last day");
            DayField::new(
                label,
                last.clone(),
                Rc::new(move |on| on >= day),
                window,
                cx,
            )
        });
        let heard = |this: &mut Self,
                     _: &Entity<InputState>,
                     event: &InputEvent,
                     window: &mut Window,
                     cx: &mut Context<Self>| match event {
            InputEvent::PressEnter { .. } => this.start_sprint(window, cx),
            InputEvent::Change => this.start_put_right(cx),
            _ => {}
        };
        let events = [
            cx.subscribe_in(&name, window, heard),
            cx.subscribe_in(&goal, window, heard),
            cx.subscribe_in(&last, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.start_put_right(cx);
                }
            }),
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                DayEvent::Picked => this.start_put_right(cx),
                DayEvent::Enter => this.start_sprint(window, cx),
            }),
        ];
        let ends = kit::Ends {
            first: name.focus_handle(cx),
            ..kit::Ends::new(cx)
        };
        let back = window.focused(cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        self.starting = Some(Starting {
            sprint,
            ends,
            name,
            goal,
            last,
            day: field,
            was: [cycle.name, cycle.goal],
            wrong: None,
            back,
            _events: events,
        });
        cx.notify();
    }

    /// True if the dialog was open; the keyboard goes back where it was.
    pub(in crate::views) fn close_starting(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.starting.take() else {
            return false;
        };
        if let Some(back) = dialog.back {
            back.focus(window, cx);
        }
        cx.notify();
        true
    }

    /// What was wrong is said until something changes.
    fn start_put_right(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.starting {
            dialog.wrong = None;
        }
        cx.notify();
    }

    /// The fields as they would be saved, or which is wrong and why.
    fn checked_start(&self, cx: &App) -> Option<Result<CyclePatch, (Part, SharedString)>> {
        let dialog = self.starting.as_ref()?;
        let [name, goal, last] =
            [&dialog.name, &dialog.goal, &dialog.last].map(|text| text.read(cx).value());
        let project = self.engine.model().cycle(dialog.sprint)?.project;
        let read = || {
            let name = cycle_name(&name).map_err(|_| {
                let why = format!("Keep the name to {CYCLE_NAME_MAX} characters.");
                (Part::Name, why.into())
            })?;
            let goal = cycle_goal(&goal).map_err(|_| {
                let why = format!("Keep the goal to {CYCLE_GOAL_MAX} characters.");
                (Part::Goal, why.into())
            })?;
            let day = today();
            let ends = parse_day(last.trim(), day)
                .map_err(|_| (Part::Ends, "Pick a day, or type one such as Jan 10.".into()))?;
            if let Some(why) = self.sprint_days_rule(project, dialog.sprint)(day, ends) {
                return Err((Part::Ends, why.into()));
            }
            Ok(CyclePatch {
                name: (name != dialog.was[0]).then(|| name.to_owned()),
                goal: (goal != dialog.was[1]).then(|| goal.to_owned()),
                starts: Some(day),
                ends: Some(ends),
            })
        };
        Some(read())
    }

    /// The dialog's main button: the sprint runs from today.
    fn start_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(checked), Some(dialog)) = (self.checked_start(cx), &mut self.starting) else {
            return;
        };
        let id = dialog.sprint;
        let patch = match checked {
            Ok(patch) => patch,
            Err((part, why)) => {
                let field = match part {
                    Part::Name => &dialog.name,
                    Part::Goal => &dialog.goal,
                    Part::Ends => {
                        dialog.day.update(cx, |day, cx| day.mark_wrong(true, cx));
                        &dialog.last
                    }
                };
                field.update(cx, |field, cx| field.focus(window, cx));
                dialog.wrong = Some((part, why));
                return cx.notify();
            }
        };
        let planned = self.planned_in(id).committed;
        let name = patch.name.clone().filter(|name| !name.is_empty());
        let name = name.or_else(|| self.engine.model().cycle(id).map(sprint_name));
        let text = format!(
            "{} started today with {}",
            name.unwrap_or_default(),
            point_count(planned)
        );
        if let Some(step) = self.edit(vec![Op::UpdateCycle { id, patch }], cx) {
            self.close_starting(window, cx);
            self.show_undo(text, step, cx);
        }
    }

    /// The points and the tasks planned into sprint `id`.
    pub(super) fn planned_in(&self, id: CycleId) -> SprintPoints {
        let model = self.engine.model();
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let mut sums = SprintPoints::default();
        for issue in model.issues() {
            if issue.cycle == Some(id) && !issue.archived {
                let category = states.get(&issue.state).copied();
                let category = category.unwrap_or(StatusCategory::Todo);
                sums.add(category, false, issue.estimate);
            }
        }
        sums
    }
}

/// The open dialog over the whole window.
pub(in crate::views) fn layer(
    this: &mut Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let id = this.starting.as_ref()?.sprint;
    let cycle = this.engine.model().cycle(id).cloned();
    let Some(cycle) = cycle.filter(|cycle| !cycle.archived && cycle.completed.is_none()) else {
        // Someone else removed it first.
        let back = this.starting.take().and_then(|starting| starting.back);
        super::give_back(back, window, cx);
        return None;
    };
    let usual = this.read_sprints(cycle.project).velocity.map(whole);
    let sums = this.planned_in(id);
    let (points, tasks) = (sums.committed, sums.tasks);
    let dialog = this.starting.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let title = format!("Start {}", sprint_name(&cycle));
    let wrong = |part: Part| {
        let wrong = dialog.wrong.as_ref().filter(|(of, _)| *of == part);
        wrong.map(|(_, why)| ui::field_error("start-wrong", why.clone(), &p))
    };
    let input = |state, label, part| {
        let bad = dialog.wrong.as_ref().is_some_and(|(of, _)| *of == part);
        field(state, label, bad, &page, window, cx)
    };
    let name = input(&dialog.name, "Name, optional", Part::Name);
    let goal = input(&dialog.goal, "Goal, optional", Part::Goal);
    let fields = div()
        .id("start-dialog-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(heading(&title, today(), &page))
        .child(work(points, tasks, usual, &page))
        .child(labelled("Name, optional", name).children(wrong(Part::Name)))
        .child(labelled("Goal, optional", goal).children(wrong(Part::Goal)))
        .child(labelled("Last day", dialog.day.clone()).children(wrong(Part::Ends)));
    let close = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.close_starting(window, cx);
    };
    let foot = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .py(px(12.))
        .px(px(20.))
        .border_t_1()
        .border_color(page.b1)
        .child(kit::button("start-cancel", "Cancel", &page, close, cx).child("Cancel"))
        .child(
            kit::primary(
                "start-confirm",
                "Start sprint",
                &page,
                Workspace::start_sprint,
                cx,
            )
            .track_focus(&dialog.ends.last)
            .child("Start sprint"),
        );
    let shown = kit::Dialog {
        id: "start-sprint",
        label: title.into(),
        width: 460.,
        top: 0.12,
        stays: true,
    };
    let body = div().min_h_0().flex().flex_col().child(fields).child(foot);
    Some(shown.show(&dialog.ends, body, &page, window, cx))
}

fn heading(title: &str, day: Day, page: &PageColors) -> Stateful<Div> {
    div()
        .id("start-dialog-title")
        .role(Role::Heading)
        .aria_label(SharedString::from(title.to_owned()))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(format!("It runs from today, {}.", field_date(day))),
        )
}

/// What is planned into it, and whether that is more than usual. Too much is said, not refused.
fn work(points: u32, tasks: u32, usual: Option<u32>, page: &PageColors) -> Stateful<Div> {
    let tasks = match tasks {
        1 => "1 task".to_owned(),
        tasks => format!("{tasks} tasks"),
    };
    let planned = format!("{tasks}, {} planned", point_count(points));
    let over = usual.and_then(|usual| over_capacity(points, usual));
    let speed = match (usual, over) {
        (None, _) => "Your usual speed shows once a sprint is complete.".to_owned(),
        (Some(usual), None) => format!("The team usually finishes {}.", point_count(usual)),
        (Some(usual), Some(over)) => format!(
            "That is {over} more than the {} the team usually finishes.",
            point_count(usual)
        ),
    };
    let (fill, ink, icon) = if over.is_some() {
        (page.warn_bg, page.warn_fg, Icon::Warning)
    } else {
        (page.seg, page.tx2, Icon::Bolt)
    };
    div()
        .id("start-work")
        .role(Role::Label)
        .aria_label(format!("{planned}. {speed}"))
        .flex()
        .items_start()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .bg(fill)
        .text_size(px(13.))
        .text_color(ink)
        .child(div().pt(px(1.)).child(ui::icon(icon, 15., ink)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(planned),
                )
                .child(speed),
        )
}
