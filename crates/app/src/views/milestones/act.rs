//! What can be done with a milestone or release: open it, put tasks in it, ship it, copy what went
//! out, and take it away.
use std::collections::HashMap;

use domain::{Day, IssueId, IssueType, MilestoneId, MilestoneKind, StatusCategory};
use gpui_kit::{ClipboardItem, Window, prelude::*};
use protocol::{IssuePatch, IssueRow, MilestonePatch, MilestoneRow, Op, Set};

use super::{Workspace, words};
use crate::{
    icons::Icon,
    theme::StatusLook,
    views::{
        confirm::{self, Question},
        panel::Aim,
        picker::{Choice, Picker, Value},
        planning::{issue_key, long_date, plain, today},
    },
};

/// `id` in, or taken out of, the milestone or release that a task names for `kind`.
pub(super) fn put(kind: MilestoneKind, task: IssueId, id: Option<MilestoneId>) -> Op {
    let to = Some(Set::from_option(id));
    let (milestone, release) = match kind {
        MilestoneKind::Goal => (to, None),
        MilestoneKind::Release => (None, to),
    };
    Op::UpdateIssue {
        id: task,
        patch: IssuePatch {
            milestone,
            release,
            ..IssuePatch::default()
        },
    }
}

const fn inside(kind: MilestoneKind, task: &IssueRow) -> Option<MilestoneId> {
    match kind {
        MilestoneKind::Goal => task.milestone,
        MilestoneKind::Release => task.release,
    }
}

fn released(id: MilestoneId, day: Option<Day>) -> Op {
    Op::UpdateMilestone {
        id,
        patch: MilestonePatch {
            released: Some(Set::from_option(day)),
            ..MilestonePatch::default()
        },
    }
}

impl Workspace {
    /// Shows `id` beside the list; `None` goes back to the list on a narrow page.
    pub(super) fn choose_planned(&mut self, id: Option<MilestoneId>, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.milestones {
            screen.chosen = id;
            cx.notify();
        }
    }

    /// The one with `id`, unless somebody removed it.
    pub(super) fn planned_row(&self, id: MilestoneId) -> Option<MilestoneRow> {
        let model = self.engine.model();
        model.milestone(id).filter(|row| !row.archived).cloned()
    }

    /// Every task of the project to tick: open ones first, the newest first.
    pub(super) fn add_tasks_to(
        &mut self,
        id: MilestoneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.planned_row(id) else {
            return;
        };
        let (choices, ticked) = {
            let model = self.engine.model();
            let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
            let mut tasks: Vec<_> = model
                .issues()
                .filter(|task| task.project == row.project && !task.archived && !task.triage)
                .map(|task| {
                    let state = states.get(&task.state).copied();
                    let closed = state.is_some_and(|state| {
                        matches!(
                            state.category,
                            StatusCategory::Done | StatusCategory::Canceled
                        )
                    });
                    (closed, std::cmp::Reverse(task.number), task, state)
                })
                .collect();
            tasks.sort_by_key(|(closed, number, ..)| (*closed, *number));
            let elsewhere = match row.kind {
                MilestoneKind::Goal => "In another milestone",
                MilestoneKind::Release => "In another release",
            };
            let choices: Vec<_> = tasks
                .iter()
                .map(|(.., task, state)| {
                    let now = inside(row.kind, task).filter(|now| *now != id);
                    let name = format!("{} {}", issue_key(&model, task), task.title);
                    Choice {
                        icon: state.map(StatusLook::of),
                        detail: now
                            .and_then(|now| model.milestone(now))
                            .filter(|now| !now.archived)
                            .map(|_| elsewhere),
                        ..plain(name, Value::Parent(Some(task.id)))
                    }
                })
                .collect();
            let ticked = tasks
                .iter()
                .filter(|(.., task, _)| inside(row.kind, task) == Some(id))
                .map(|(.., task, _)| Value::Parent(Some(task.id)))
                .collect();
            (choices, ticked)
        };
        if choices.is_empty() {
            return self.show_toast("This project has no tasks yet. Press C to make one.", cx);
        }
        if let Some(screen) = &mut self.milestones {
            screen.chosen = Some(id);
        }
        let title = format!("Tasks in {}", row.name);
        self.show_picker(Aim::Planned(id), window, cx, |window, cx| {
            Picker::new(title, choices, None, window, cx).multi(ticked)
        });
    }

    /// A task ticked, or not any more, among those of `id`. The picker stays open for the next.
    pub(in crate::views) fn planned_task_picked(
        &mut self,
        id: MilestoneId,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let Value::Parent(Some(task)) = value else {
            return;
        };
        let Some(row) = self.planned_row(id) else {
            return self.show_toast("Somebody removed it. Nothing was added.", cx);
        };
        let op = {
            let model = self.engine.model();
            let Some(task) = model.issue(task) else {
                return;
            };
            let here = inside(row.kind, task) == Some(id);
            put(row.kind, task.id, (!here).then_some(id))
        };
        self.edit(vec![op], cx);
    }

    /// Marks a release as gone out today, after asking where its unfinished tasks go.
    pub(super) fn ship(&mut self, id: MilestoneId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.planned_row(id).filter(|row| row.released.is_none()) else {
            return;
        };
        let left = self.engine.model().unfinished_of(&row).len();
        if left == 0 {
            return self.ship_now(&row, Some(id), cx);
        }
        let (them, title) = match left {
            1 => ("it", "Where does the unfinished task go".to_owned()),
            left => ("them", format!("Where do the {left} unfinished tasks go")),
        };
        let mut choices = vec![plain(
            format!("Leave {them} in {}", row.name),
            Value::Release(Some(id)),
        )];
        choices.extend(
            self.engine
                .model()
                .planned(row.project, MilestoneKind::Release)
                .into_iter()
                .filter(|other| other.id != id && other.released.is_none())
                .map(|other| {
                    let name = format!("Move {them} to {}", other.name);
                    plain(name, Value::Release(Some(other.id)))
                }),
        );
        choices.push(plain(
            format!("Take {them} out of the release"),
            Value::Release(None),
        ));
        self.show_picker(Aim::Ship(id), window, cx, |window, cx| {
            Picker::new(title, choices, None, window, cx)
        });
    }

    /// Where the unfinished tasks of `id` go, as picked, and out it goes.
    pub(in crate::views) fn ship_picked(
        &mut self,
        id: MilestoneId,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let Value::Release(to) = value else {
            return;
        };
        let planned = |id| self.planned_row(id).filter(|row| row.released.is_none());
        let Some(row) = planned(id) else {
            return self.show_toast("Somebody released or removed it already.", cx);
        };
        if to.is_some_and(|to| planned(to).is_none()) {
            let text = "Somebody released or removed the one you picked. Pick another.";
            return self.show_toast(text, cx);
        }
        self.ship_now(&row, to, cx);
    }

    fn ship_now(&mut self, row: &MilestoneRow, rest: Option<MilestoneId>, cx: &mut Context<Self>) {
        let mut ops = vec![released(row.id, Some(today()))];
        if rest != Some(row.id) {
            let left = self.engine.model().unfinished_of(row).into_iter();
            ops.extend(left.map(|task| put(MilestoneKind::Release, task, rest)));
        }
        if let Some(step) = self.edit(ops, cx) {
            self.show_undo(format!("{} is released", row.name), step, cx);
        }
    }

    pub(super) fn unship(&mut self, id: MilestoneId, cx: &mut Context<Self>) {
        let Some(name) = self.planned_row(id).map(|row| row.name) else {
            return;
        };
        if let Some(step) = self.edit(vec![released(id, None)], cx) {
            self.show_undo(format!("{name} is planned again"), step, cx);
        }
    }

    /// What is done in a release, as Markdown to paste where people read it.
    pub(super) fn copy_notes(&mut self, id: MilestoneId, cx: &mut Context<Self>) {
        let notes = {
            let model = self.engine.model();
            let Some(row) = model.milestone(id).filter(|row| !row.archived) else {
                return;
            };
            let done: Vec<_> = model
                .states()
                .filter(|state| state.category == StatusCategory::Done)
                .map(|state| state.id)
                .collect();
            let tasks = model.tasks_of(row).into_iter();
            let tasks: Vec<_> = tasks
                .filter(|task| done.contains(&task.state))
                .map(|task| (task.issue_type, task.title.clone(), issue_key(&model, task)))
                .collect();
            (!tasks.is_empty()).then(|| notes(row, &tasks))
        };
        let Some(notes) = notes else {
            return self.show_toast("No task in this release is done yet.", cx);
        };
        cx.write_to_clipboard(ClipboardItem::new_string(notes));
        self.show_toast("Release notes copied", cx);
    }

    pub(super) fn ask_to_remove_planned(
        &mut self,
        id: MilestoneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.planned_row(id) else {
            return;
        };
        let count = self.engine.model().tasks_of(&row).len();
        let words = words(row.kind);
        let kept = match count {
            0 => "It has no tasks.".to_owned(),
            1 => "Its task stays in the project, without it.".to_owned(),
            count => format!("Its {count} tasks stay in the project, without it."),
        };
        let question = Question {
            title: format!("Remove {}?", row.name),
            text: format!(
                "The {} goes away for everyone. {kept} You can undo this right after.",
                words.one
            ),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let patch = MilestonePatch {
                archived: Some(true),
                ..MilestonePatch::default()
            };
            if let Some(step) = this.edit(vec![Op::UpdateMilestone { id, patch }], cx) {
                this.show_undo(format!("{} removed", row.name), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// The done tasks under what they are: what is new, then better, then fixed.
fn notes(row: &MilestoneRow, tasks: &[(IssueType, String, String)]) -> String {
    let parts = [
        ("New", IssueType::Feature),
        ("Improved", IssueType::Improvement),
        ("Fixed", IssueType::Bug),
        ("Also", IssueType::Task),
    ];
    let mut blocks = vec![format!("# {}", row.name)];
    if let Some(day) = row.released {
        blocks.push(format!("Released {}", long_date(day)));
    }
    if !row.description.is_empty() {
        blocks.push(row.description.clone());
    }
    for (name, kind) in parts {
        let done = tasks.iter().filter(|(of, ..)| *of == kind);
        let lines: Vec<_> = done
            .map(|(_, title, key)| format!("- {title} ({key})"))
            .collect();
        if !lines.is_empty() {
            blocks.push(format!("## {name}"));
            blocks.push(lines.join("\n"));
        }
    }
    blocks.join("\n\n") + "\n"
}

#[cfg(test)]
mod tests;
