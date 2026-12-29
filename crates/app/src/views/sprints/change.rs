//! Changing a sprint: the menu that renames it, sets its goal and moves its days, and the dialog
//! that completes it and asks where its unfinished tasks go (`Sprints.dc.html`, "Complete
//! Sprint 14").
use crate::ui::Clickable as _;
use std::{collections::HashMap, rc::Rc};

use domain::{
    CYCLE_DAYS_MAX, CYCLE_GOAL_MAX, CYCLE_NAME_MAX, CycleId, CyclePhase, Day, ProjectId,
    StatusCategory, cycle_dates, cycle_goal, cycle_name, held_days, over_capacity, overlaps,
    parse_dates, phase,
};
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Div, FocusHandle, FontWeight, Role, SharedString, Toggled,
    Window, component::button::Button, div, prelude::*, relative,
};
use protocol::{CyclePatch, CycleRow, Op};

use super::{
    super::{
        CompleteSprint, EditSprint, FocusNext, FocusPrevious, Workspace,
        menu::step,
        panel::Aim,
        people::kit::Ends,
        picker::{
            Picker, Typed,
            span::{Refuse, Span},
        },
        planning::{cycle_text, date_text, points_text, today},
    },
    Sprint, Tab, dates,
    finished::Finished,
    menu::{self, Look, Row},
    sprint_name,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

/// What the Edit sprint menu's typed fields change.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::views) enum Detail {
    Name,
    Goal,
    Days,
}

/// Where a sprint's unfinished tasks go: another sprint, one made for them, or the backlog.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum To {
    Sprint(CycleId),
    New,
    Backlog,
}

/// The open "Complete sprint" dialog.
pub(in crate::views) struct Closing {
    sprint: CycleId,
    to: To,
    choices: HashMap<To, FocusHandle>,
    cancel: FocusHandle,
    complete: FocusHandle,
    back: Option<FocusHandle>,
}

/// "1 task", "3 tasks".
pub(super) fn tasks_text(n: usize) -> String {
    if n == 1 {
        "1 task".to_owned()
    } else {
        format!("{n} tasks")
    }
}

fn offer_name(query: &str) -> Option<String> {
    let name = cycle_name(query).ok().filter(|name| !name.is_empty())?;
    Some(format!("Rename to “{name}”"))
}

fn offer_goal(query: &str) -> Option<String> {
    let goal = cycle_goal(query).ok().filter(|goal| !goal.is_empty())?;
    Some(format!("Set the goal “{goal}”"))
}

/// A sprint's first and last day, typed as "today to Jan 10".
fn typed_days(text: &str) -> Option<(Day, Day)> {
    let dates = parse_dates(text, today()).ok()?;
    dates.start.zip(dates.target)
}

fn offer_days(query: &str) -> Option<String> {
    let (starts, ends) = typed_days(query)?;
    Some(format!("Run it {}", dates(starts, ends)))
}

impl Workspace {
    /// The running sprint, else the next, for someone who may `verb` it; a toast says why not.
    pub(super) fn sprint_to(
        &mut self,
        verb: &str,
        cx: &mut Context<Self>,
    ) -> Option<(CycleId, String)> {
        let Some(project) = self.selected else {
            self.show_toast(self.no_project_yet(), cx);
            return None;
        };
        let past = (self.sprints.as_ref()).is_some_and(|screen| screen.tab == Tab::Done);
        let why = if !self.may_plan(project).1 {
            format!("Only project leads can {verb} sprints.")
        } else if past {
            format!("Open Active to {verb} the sprint shown there.")
        } else {
            let sprints = self.read_sprints(project);
            let shown = sprints.current.as_ref().or(sprints.next.as_ref());
            match shown {
                Some(sprint) => return Some((sprint.id, sprint.name.clone())),
                None => format!("No sprint to {verb}."),
            }
        };
        self.show_toast(why, cx);
        None
    }

    /// Opens the menu that changes the sprint, under its button on the page.
    fn edit_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, name)) = self.sprint_to("change", cx) else {
            return;
        };
        let runs = (self.selected).is_some_and(|project| self.running_sprint(project).is_some());
        let edit = self.sprints.as_ref().map(|screen| screen.edit.clone());
        let Some(edit) = edit.filter(|_| runs) else {
            self.open_backlog(window, cx);
            return self.open_page_menu(&format!("backlog-more-{name}").into(), window, cx);
        };
        edit.focus(window, cx);
        self.open_page_menu(&"sprints-edit".into(), window, cx);
    }

    /// The typed field for `detail` of sprint `id`, holding what it is now.
    fn open_sprint_detail(
        &mut self,
        detail: Detail,
        id: CycleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cycle) = self.engine.model().cycle(id).cloned() else {
            return;
        };
        let name = sprint_name(&cycle);
        let (title, now, offer, hint): (_, _, fn(&str) -> Option<String>, _) = match detail {
            Detail::Name => (
                format!("Rename {name}"),
                cycle.name,
                offer_name,
                "Type a name of up to 60 characters.",
            ),
            Detail::Goal => (
                format!("Goal of {name}"),
                cycle.goal,
                offer_goal,
                "Type a goal of up to 200 characters.",
            ),
            Detail::Days => (
                format!("Days of {name}"),
                String::new(),
                offer_days,
                "Or type them, such as today to Jan 10.",
            ),
        };
        let days = (detail == Detail::Days).then(|| {
            let days = (Some(cycle.starts), Some(cycle.ends));
            let refuse = self.sprint_days_rule(cycle.project, id);
            Span::new(["First day", "Last day"], days, refuse)
        });
        self.show_picker(Aim::Sprint(detail, id), window, cx, |window, cx| {
            let picker = Picker::new(title, Vec::new(), None, window, cx).typed(Typed {
                offer: Rc::new(offer),
                hint,
            });
            match days {
                Some(days) => picker.spanned(days, cx),
                None => picker.holding(now, window, cx),
            }
        });
    }

    /// Why sprint `id` of `project` cannot run from one day to another: what
    /// [`Self::set_sprint_days`] refuses, in short.
    pub(super) fn sprint_days_rule(&self, project: ProjectId, id: CycleId) -> Refuse {
        let model = self.engine.model();
        let others = model.cycles(project).into_iter();
        let held: Vec<_> = others
            .filter(|cycle| cycle.id != id)
            .filter_map(|cycle| {
                let days = held_days(cycle.starts, cycle.ends, cycle.completed)?;
                Some((days, sprint_name(cycle)))
            })
            .collect();
        Rc::new(move |starts, ends| {
            if cycle_dates(starts, ends).is_err() {
                return Some(format!("A sprint runs 1 to {CYCLE_DAYS_MAX} days."));
            }
            let clash = held
                .iter()
                .find(|(days, _)| overlaps(*days, (starts, ends)));
            clash.map(|(_, name)| format!("Those days overlap {name}."))
        })
    }

    /// Takes the typed `detail` of sprint `id`, refusing here what the server would.
    pub(in crate::views) fn typed_sprint(
        &mut self,
        detail: Detail,
        id: CycleId,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let patch = match detail {
            Detail::Name => {
                let Ok(name) = cycle_name(text) else {
                    let text = format!("Sprint names are up to {CYCLE_NAME_MAX} characters.");
                    return self.show_toast(text, cx);
                };
                CyclePatch {
                    name: Some(name.to_owned()),
                    ..CyclePatch::default()
                }
            }
            Detail::Goal => {
                let Ok(goal) = cycle_goal(text) else {
                    let text = format!("Sprint goals are up to {CYCLE_GOAL_MAX} characters.");
                    return self.show_toast(text, cx);
                };
                CyclePatch {
                    goal: Some(goal.to_owned()),
                    ..CyclePatch::default()
                }
            }
            Detail::Days => {
                let Some(days) = typed_days(text) else {
                    return self
                        .show_toast("Those are not days. Type them as today to Jan 10.", cx);
                };
                return self.set_sprint_days(id, days, None, cx);
            }
        };
        self.change_sprint(id, patch, None, cx);
    }

    /// Moves sprint `id` to `days` unless the rules refuse them, and says so with `toast`.
    pub(in crate::views) fn set_sprint_days(
        &mut self,
        id: CycleId,
        (starts, ends): (Day, Day),
        toast: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if cycle_dates(starts, ends).is_err() {
            let text = format!("A sprint runs 1 to {CYCLE_DAYS_MAX} days, so its days stay.");
            return self.show_toast(text, cx);
        }
        let clash = {
            let model = self.engine.model();
            let project = model.cycle(id).map(|cycle| cycle.project);
            project
                .and_then(|project| model.cycle_on(project, Some(id), (starts, ends)))
                .map(|other| cycle_text(other, today()))
        };
        if let Some(other) = clash {
            return self.show_toast(format!("Those days overlap {other}."), cx);
        }
        let patch = CyclePatch {
            starts: Some(starts),
            ends: Some(ends),
            ..CyclePatch::default()
        };
        self.change_sprint(id, patch, toast, cx);
    }

    /// Sends `patch` with an Undo toast: `toast`, or what the sprint is now.
    fn change_sprint(
        &mut self,
        id: CycleId,
        patch: CyclePatch,
        toast: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(was) = self.engine.model().cycle(id).cloned() else {
            return;
        };
        let now = CycleRow {
            name: patch.name.clone().unwrap_or_else(|| was.name.clone()),
            goal: patch.goal.clone().unwrap_or_else(|| was.goal.clone()),
            starts: patch.starts.unwrap_or(was.starts),
            ends: patch.ends.unwrap_or(was.ends),
            ..was.clone()
        };
        if now == was {
            return;
        }
        let (old, name) = (sprint_name(&was), sprint_name(&now));
        let text = toast.unwrap_or_else(|| {
            if patch.name.is_some() {
                format!("{old} is now {name}.")
            } else if patch.goal.is_none() {
                format!("{name} runs {}.", dates(now.starts, now.ends))
            } else if now.goal.is_empty() {
                format!("{name} has no goal now.")
            } else {
                format!("Set the goal of {name}.")
            }
        });
        if let Some(step) = self.edit(vec![Op::UpdateCycle { id, patch }], cx) {
            self.show_undo(text, step, cx);
        }
    }

    /// Asks where the running sprint's unfinished tasks go: the next sprint, unless there is none.
    pub(in crate::views) fn ask_to_complete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else {
            return self.show_toast(self.no_project_yet(), cx);
        };
        if !self.may_plan(project).1 {
            return self.show_toast("Only project leads can complete sprints.", cx);
        }
        let sprints = self.read_sprints(project);
        let Some(current) = sprints.current else {
            return self.show_toast("No sprint is running.", cx);
        };
        let to = sprints.next.map_or(To::Backlog, |next| To::Sprint(next.id));
        let chosen = cx.focus_handle().tab_stop(true);
        let complete = cx.focus_handle().tab_stop(true);
        let nothing_left = self.engine.model().unfinished_in(current.id).is_empty();
        let first = if nothing_left { &complete } else { &chosen };
        // The button that opens it, where the page has one.
        let button = self.sprints.as_ref().map(|screen| screen.finish.clone());
        let back = button.or_else(|| window.focused(cx));
        first.focus(window, cx);
        self.closing = Some(Closing {
            sprint: current.id,
            to,
            choices: HashMap::from([(to, chosen)]),
            cancel: cx.focus_handle().tab_stop(true),
            complete,
            back,
        });
        cx.notify();
    }

    /// True if the dialog was open; focus goes back where it was.
    pub(in crate::views) fn close_completing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(closing) = self.closing.take() else {
            return false;
        };
        if let Some(back) = closing.back {
            back.focus(window, cx);
        }
        cx.notify();
        true
    }

    /// Whether a dialog about starting or completing a sprint covers the window.
    pub(in crate::views) fn completing(&self) -> bool {
        self.closing.is_some() || self.starting.is_some() || self.finished.is_some()
    }

    /// The dialog's main button: ends the sprint, and says how it went.
    fn complete_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Closing { sprint, to, .. }) = self.closing.take() else {
            return;
        };
        // Not the button that opened it: that goes with the sprint.
        let page = self.page_focus().clone();
        page.focus(window, cx);
        cx.notify();
        let Some(cycle) = self.engine.model().cycle(sprint).cloned() else {
            return;
        };
        let name = sprint_name(&cycle);
        let ((done, tasks), open, left) = self.tally(sprint);
        let mut ops = Vec::new();
        let (to, place) = match to {
            To::Sprint(to) => {
                let model = self.engine.model();
                (Some(to), model.cycle(to).map(sprint_name))
            }
            To::New if open > 0 => {
                let (make, id, _) = self.next_sprint(cycle.project);
                ops.push(make);
                (Some(id), Some("a new sprint".to_owned()))
            }
            To::New | To::Backlog => (None, None),
        };
        let place = place.unwrap_or_else(|| "the backlog".to_owned());
        let text = match open {
            0 => format!("{name} completed."),
            open => format!("{name} completed. {} moved to {place}.", tasks_text(open)),
        };
        let usual = self.velocity_points(cycle.project);
        ops.push(Op::CompleteCycle {
            id: sprint,
            to,
            undo: None,
        });
        if let Some(step) = self.edit(ops, cx) {
            self.show_undo(text, step, cx);
            let finished = Finished {
                ends: Ends::new(cx),
                name,
                points: (done, done + left),
                tasks: (tasks, tasks + open),
                moved: (open > 0).then_some(place),
                usual,
                back: page,
            };
            finished.ends.last.focus(window, cx);
            self.finished = Some(finished);
        }
    }

    /// Tab stays inside the dialog: the places, Cancel, Complete sprint, then round again.
    fn step_completing(
        &mut self,
        order: &[To],
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(closing) = &self.closing else {
            return;
        };
        let places = order.iter().filter_map(|to| closing.choices.get(to));
        let stops: Vec<_> = places
            .chain([&closing.cancel, &closing.complete])
            .cloned()
            .collect();
        step(&stops, forward, window, cx);
        cx.notify();
    }

    /// The points and tasks done in sprint `id`, and how many tasks and points of it are
    /// unfinished.
    fn tally(&self, id: CycleId) -> ((u32, usize), usize, u32) {
        let model = self.engine.model();
        let open = model.unfinished_in(id);
        let left = open.iter().filter_map(|id| model.issue(*id)?.estimate);
        let left = left.map(u32::from).sum();
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let done = model
            .issues()
            .filter(|issue| issue.cycle == Some(id) && !issue.archived)
            .filter(|issue| states.get(&issue.state) == Some(&StatusCategory::Done))
            .fold((0, 0), |(points, tasks), issue| {
                (points + u32::from(issue.estimate.unwrap_or(0)), tasks + 1)
            });
        (done, open.len(), left)
    }

    /// Where the unfinished tasks of `sprint` can go: each sprint still to come, a new one, then
    /// the backlog, with what picking it means.
    fn places(&self, sprint: &CycleRow, left: u32) -> Vec<(To, String, String)> {
        let usual = self.velocity_points(sprint.project);
        let model = self.engine.model();
        let day = today();
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let cycles = model.cycles(sprint.project).into_iter();
        let coming = cycles.filter(|cycle| {
            phase(cycle.starts, cycle.ends, cycle.completed, day) == CyclePhase::Upcoming
        });
        let mut places: Vec<_> = coming
            .map(|cycle| {
                let points = model
                    .issues()
                    .filter(|issue| issue.cycle == Some(cycle.id) && !issue.archived)
                    .filter(|issue| states.get(&issue.state) != Some(&StatusCategory::Canceled))
                    .filter_map(|issue| issue.estimate)
                    .map(u32::from)
                    .sum::<u32>()
                    + left;
                let pace = usual.map_or_else(String::new, |usual| {
                    over_capacity(points, usual).map_or_else(
                        || ", within the usual pace".to_owned(),
                        |over| format!(", {over} over the usual pace"),
                    )
                });
                let sub = format!(
                    "Starts {} with {}{pace}",
                    date_text(cycle.starts, cycle.starts),
                    points_count(points)
                );
                (To::Sprint(cycle.id), sprint_name(cycle), sub)
            })
            .collect();
        let later = "Decide later which sprint they join";
        let new = "Two weeks, after the last sprint that is planned";
        places.push((To::New, "A new sprint".to_owned(), new.to_owned()));
        places.push((To::Backlog, "Backlog".to_owned(), later.to_owned()));
        places
    }
}

/// "1 point", "24 points".
pub(super) fn points_count(points: u32) -> String {
    u16::try_from(points).map_or_else(|_| format!("{points} points"), points_text)
}

/// The page's keys for changing and completing a sprint.
pub(super) fn actions(
    root: gpui_kit::Stateful<Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    root.on_action(cx.listener(|this, _: &EditSprint, window, cx| this.edit_sprint(window, cx)))
        .on_action(cx.listener(|this, _: &CompleteSprint, window, cx| {
            this.ask_to_complete(window, cx);
        }))
        .on_action(cx.listener(Workspace::start_next))
}

/// "Edit sprint" and its menu, for the sprint the open tab shows.
pub(super) fn edit_button(
    this: &mut Workspace,
    sprint: &Sprint,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let focus = this.sprints.as_ref()?.edit.clone();
    let id = sprint.id;
    let look = Look {
        title: "Edit sprint".into(),
        width: 260.,
        right: true,
        under: 36.,
    };
    let menu = menu::under(
        this,
        "sprints-edit",
        &look,
        |this| edit_rows(this, id),
        p,
        cx,
    );
    let button = ui::outlined("sprints-edit", "Edit sprint", &focus, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.press_menu(&"sprints-edit".into(), event, window, cx);
        }))
        .child(ui::words("Edit sprint"))
        .child(ui::icon(Icon::ChevronDown, 12., page.tx));
    Some(div().relative().child(button).children(menu))
}

/// What changes a sprint, one row each.
pub(in crate::views) fn edit_rows(this: &Workspace, id: CycleId) -> Vec<Row> {
    let model = this.engine.model();
    let Some(cycle) = model.cycle(id) else {
        return Vec::new();
    };
    let open = |name: &'static str, detail| {
        Row::new(name, move |this, window, cx| {
            this.open_sprint_detail(detail, id, window, cx);
        })
    };
    let clear = |name: String, patch: CyclePatch| {
        Row::new(name, move |this, _, cx| {
            this.change_sprint(id, patch.clone(), None, cx);
        })
    };
    let goal = if cycle.goal.is_empty() {
        "None yet"
    } else {
        &cycle.goal
    };
    let mut rows = vec![
        open("Rename", Detail::Name).sub(sprint_name(cycle)),
        open("Set the goal", Detail::Goal).sub(goal.to_owned()),
        open("Change its days", Detail::Days).sub(dates(cycle.starts, cycle.ends)),
    ];
    let empty = || Some(String::new());
    if !cycle.name.is_empty() {
        let patch = CyclePatch {
            name: empty(),
            ..CyclePatch::default()
        };
        rows.push(clear("Remove the name".to_owned(), patch));
    }
    if !cycle.goal.is_empty() {
        let patch = CyclePatch {
            goal: empty(),
            ..CyclePatch::default()
        };
        rows.push(clear("Remove the goal".to_owned(), patch));
    }
    rows
}

/// The header's "Complete sprint", while one runs and this person may end it.
pub(super) fn complete_button(
    this: &Workspace,
    project: ProjectId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Button> {
    let page = tokens::page(p.mode);
    let screen = this.sprints.as_ref().filter(|_| this.may_plan(project).1)?;
    let button = ui::outlined("sprints-complete", "Complete sprint", &screen.finish, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(|this, _, window, cx| this.ask_to_complete(window, cx)))
        .child(ui::icon(Icon::Check, 15., page.tx))
        .child(ui::words("Complete sprint"));
    Some(button)
}

/// "12 points are done and 3 tasks (8 points) are still open. Where should they go?", counting
/// the tasks alone while nothing has an estimate.
fn ask_text((points, tasks): (u32, usize), open: usize, left: u32) -> String {
    let estimated = points + left > 0;
    let (count, one) = if estimated {
        (points_count(points), points == 1)
    } else {
        (tasks_text(tasks), tasks == 1)
    };
    let done = format!("{count} {} done", if one { "is" } else { "are" });
    let (are, they) = if open == 1 {
        ("is", "it")
    } else {
        ("are", "they")
    };
    match open {
        0 => format!("{done} and nothing is still open."),
        _ if !estimated => format!(
            "{done} and {} {are} still open. Where should {they} go?",
            tasks_text(open)
        ),
        _ => format!(
            "{done} and {} ({}) {are} still open. Where should {they} go?",
            tasks_text(open),
            points_count(left)
        ),
    }
}

/// The dialog over the dimmed window, while it is open and its sprint still runs.
pub(in crate::views) fn layer(
    this: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let sprint = this.closing.as_ref()?.sprint;
    let cycle = this.engine.model().cycle(sprint).cloned();
    let Some(cycle) = cycle.filter(|cycle| !cycle.archived && cycle.completed.is_none()) else {
        // Someone else ended it first.
        this.closing = None;
        return None;
    };
    let (done, open, left) = this.tally(sprint);
    let mut places = this.places(&cycle, left);
    if open == 0 {
        places.clear();
    }
    let closing = this.closing.as_mut()?;
    // A sprint picked and then archived by someone else: the backlog it is.
    if !places.iter().any(|(to, ..)| *to == closing.to) {
        closing.to = To::Backlog;
    }
    for (to, ..) in &places {
        let handle = || cx.focus_handle().tab_stop(true);
        closing.choices.entry(*to).or_insert_with(handle);
    }
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let title = format!("Complete {}", sprint_name(&cycle));
    let ask = ask_text(done, open, left);
    let order: Vec<_> = places.iter().map(|(to, ..)| *to).collect();
    let back = order.clone();
    let footer = ui::dialog_footer(
        None,
        ui::cancel_button("complete-cancel", &closing.cancel),
        ui::main_button("complete-confirm", "Complete sprint", &closing.complete)
            .on_click(cx.listener(|this, _, window, cx| this.complete_sprint(window, cx))),
    );
    let picks = (!places.is_empty()).then(|| choices(closing, places, &page, cx));
    let panel = div()
        .id("complete-sprint")
        .role(Role::Dialog)
        .aria_label(SharedString::from(title.clone()))
        // `Input` keeps the page's single keys quiet.
        .key_context("CompleteSprint Input")
        .on_action(cx.listener(move |this, _: &FocusNext, window, cx| {
            this.step_completing(&order, true, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &FocusPrevious, window, cx| {
            this.step_completing(&back, false, window, cx);
        }))
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_completing(window, cx);
        }))
        .w_full()
        .max_w(px(460.))
        .rounded(px(16.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(heading(title, ask, &page))
        .children(picks)
        .child(footer);
    let scrim = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.))
        .bg(page.modal_scrim)
        .occlude()
        .child(panel);
    Some(motion::overlay_in("complete-in", scrim).into_any_element())
}

/// The dialog's name over what it asks.
fn heading(title: String, ask: String, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
        .child(
            div()
                .id("complete-ask")
                .role(Role::Label)
                .aria_label(SharedString::from(ask.clone()))
                .text_size(px(13.5))
                .line_height(relative(1.5))
                .text_color(page.mu)
                .child(ask),
        )
}

/// The places as one group of radio buttons, each its name over what picking it means.
fn choices(
    closing: &Closing,
    places: Vec<(To, String, String)>,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Scroller {
    let page = *page;
    let rows = places.into_iter().enumerate().filter_map(|(at, place)| {
        let (to, name, sub) = place;
        let on = closing.to == to;
        let ring = div().flex_none().size(px(16.)).rounded_full();
        let ring = if on {
            ring.border(px(5.)).border_color(page.pri)
        } else {
            ring.border(px(1.5)).border_color(page.b4)
        };
        let row = div()
            .id(("complete-to", at))
            .debug_selector(move || format!("complete-to-{at}"))
            .role(Role::RadioButton)
            .aria_label(SharedString::from(format!("{name}, {sub}")))
            .aria_toggled(Toggled::from(on))
            .track_focus(closing.choices.get(&to)?)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(11.))
            .rounded(px(11.))
            .border_1()
            .border_color(if on { page.tx } else { page.b2 })
            .bg(page.card)
            .clickable()
            .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(closing) = &mut this.closing {
                    closing.to = to;
                    cx.notify();
                }
            }))
            .child(ring)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(page.tx)
                            .child(name),
                    )
                    .child(div().text_size(px(12.5)).text_color(page.mu).child(sub)),
            );
        Some(row)
    });
    let label = "Where unfinished tasks go";
    Scroller::new("complete-places", Role::RadioGroup, label, page.menu)
        .most(px(280.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(rows)
}
