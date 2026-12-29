//! What the Backlog page changes: a new sprint, tasks moved between the groups or put in another
//! order, and tasks added at the end of a group.
use std::rc::Rc;

use domain::{
    BacklogOrder, CycleId, IssueId, Priority, ProjectId, SortKey, arrange, held_days,
    next_sprint_start,
};
use gpui_kit::{Focusable as _, Window, prelude::*};
use protocol::{IssuePatch, Op, Set};
use uuid::Uuid;

use super::{Item, SPRINT_DAYS, order_name};
use crate::views::{
    MoveDown, MoveUp, Workspace,
    board::DraggedCard,
    planning::{day_text, today},
};

/// Where tasks go: a sprint, or the backlog, and there before a task or at the end.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) sprint: Option<CycleId>,
    pub(super) before: Option<IssueId>,
}

pub(super) fn keys(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &MoveUp, window, cx| this.shift_item(false, window, cx)))
        .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.shift_item(true, window, cx)))
}

impl Workspace {
    /// Plans a sprint after the last one, from anywhere: it shows on the Backlog page.
    pub(in crate::views) fn create_sprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return self.show_toast(self.no_project_yet(), cx);
        };
        if !self.may_plan(project).1 {
            return self.show_toast("Only project leads can create sprints.", cx);
        }
        self.open_backlog(window, cx);
        self.new_sprint(project, cx);
    }

    /// The sprint planned after the last one, when it could be made.
    pub(in crate::views) fn new_sprint(
        &mut self,
        project: ProjectId,
        cx: &mut Context<Self>,
    ) -> Option<CycleId> {
        let (op, id, text) = self.next_sprint(project);
        let step = self.edit(vec![op], cx)?;
        self.show_undo(text, step, cx);
        Some(id)
    }

    /// What plans the next sprint: two weeks from the first free day.
    pub(in crate::views) fn next_sprint(&self, project: ProjectId) -> (Op, CycleId, String) {
        let day = today();
        let last = {
            let model = self.engine.model();
            let cycles = model.cycles(project).into_iter();
            let held = cycles.filter_map(|c| held_days(c.starts, c.ends, c.completed));
            held.map(|(_, last)| last).max()
        };
        let starts = next_sprint_start(last, day);
        let ends = starts.plus(SPRINT_DAYS - 1);
        let id = CycleId::from_uuid(Uuid::now_v7());
        let op = Op::CreateCycle {
            id,
            project,
            starts,
            ends,
        };
        let (from, to) = (day_text(starts, day), day_text(ends, day));
        (op, id, format!("New sprint from {from} to {to}."))
    }

    /// Tasks dropped on a group, or on a task of it: the ones picked when the one dragged is
    /// among them.
    pub(super) fn drop_items(&mut self, card: &DraggedCard, to: Place, cx: &mut Context<Self>) {
        let picked = self.backlog.as_ref().map(|screen| &screen.walk.picked);
        let ids = match picked {
            Some(picked) if picked.contains(&card.id) => picked.clone(),
            _ => vec![card.id],
        };
        self.move_items(&ids, to, cx);
    }

    /// Puts `ids` in a sprint or back in the backlog, and there where they were dropped while the
    /// page is in the order people arranged. Done tasks stay in their sprint.
    pub(super) fn move_items(&mut self, ids: &[IssueId], to: Place, cx: &mut Context<Self>) {
        let Some(project) = self.selected.filter(|project| self.may_plan(*project).0) else {
            return;
        };
        let Some(plan) = self.backlog_plan(project) else {
            return;
        };
        let moving: Vec<_> = plan
            .groups
            .iter()
            .flat_map(|group| group.items.iter().map(|item| (group.id(), item)))
            .filter(|(_, item)| ids.contains(&item.id) && !item.done)
            .collect();
        let Some(target) = plan.groups.iter().find(|group| group.id() == to.sprint) else {
            return;
        };
        let order = self
            .backlog
            .as_ref()
            .map_or(BacklogOrder::Manual, |screen| screen.order);
        let coming: Vec<_> = moving
            .iter()
            .filter(|(from, _)| *from != to.sprint)
            .collect();
        let mut ops: Vec<Op> = coming
            .iter()
            .map(|(_, item)| Op::UpdateIssue {
                id: item.id,
                patch: IssuePatch {
                    cycle: Some(Set::from_option(to.sprint)),
                    ..IssuePatch::default()
                },
            })
            .collect();
        if to.before.is_some() || coming.is_empty() {
            if order == BacklogOrder::Manual {
                let items: Vec<_> = moving.iter().map(|(_, item)| item.as_ref()).collect();
                ops.extend(self.arrange_ops(&target.items, &items, to.before));
            } else if coming.is_empty() && to.before.is_some() {
                let by = order_name(order).to_lowercase();
                let text = format!("Sorted by {by}. Sort by Your order to arrange tasks by hand.");
                return self.show_toast(text, cx);
            }
        }
        let text = match (&coming[..], &target.sprint) {
            ([], _) => None,
            ([(_, one)], None) if one.sub => Some(format!(
                "{} is out of the sprint. It stays with the task it is part of",
                one.key
            )),
            ([(_, one)], None) => Some(format!("{} moved back to the backlog", one.key)),
            ([(_, one)], Some(sprint)) => Some(format!("{} planned in {}", one.key, sprint.name)),
            (many, None) => Some(format!("{} tasks moved back to the backlog", many.len())),
            (many, Some(sprint)) => {
                Some(format!("{} tasks planned in {}", many.len(), sprint.name))
            }
        };
        if let Some(step) = self.edit(ops, cx)
            && let Some(text) = text
        {
            self.show_undo(text, step, cx);
        }
    }

    /// The writes that put `moving` before the task `before` of `group`, or after its last one.
    fn arrange_ops(
        &self,
        group: &[Rc<Item>],
        moving: &[&Item],
        before: Option<IssueId>,
    ) -> Vec<Op> {
        let stays = |item: &&Rc<Item>| moving.iter().all(|moved| moved.id != item.id);
        // Dropped on one that moves too: before the next that stays.
        let from = before.and_then(|before| group.iter().position(|item| item.id == before));
        let next = from.and_then(|from| group[from..].iter().find(stays));
        let others: Vec<(IssueId, &SortKey)> = group
            .iter()
            .filter(stays)
            .map(|item| (item.id, &item.sort_key))
            .collect();
        let slot = next
            .and_then(|next| others.iter().position(|(id, _)| *id == next.id))
            .unwrap_or(others.len());
        let ids: Vec<_> = moving.iter().map(|item| item.id).collect();
        let keys = arrange(&others, &ids, slot).unwrap_or_default();
        let model = self.engine.model();
        keys.into_iter()
            .filter_map(|(id, sort_key)| {
                Some(Op::MoveIssue {
                    id,
                    state: model.issue(id)?.state,
                    sort_key,
                })
            })
            .collect()
    }

    /// Ctrl+Up and Ctrl+Down: the task one place further in its group, and past the group's end
    /// into the next one.
    fn shift_item(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(screen)) = (self.selected, &self.backlog) else {
            return cx.propagate();
        };
        let Some(id) = screen.walk.current(window) else {
            return cx.propagate();
        };
        let Some(plan) = self.backlog_plan(project) else {
            return;
        };
        let place = plan.groups.iter().enumerate().find_map(|(at, group)| {
            let row = group.items.iter().position(|item| item.id == id)?;
            Some((at, row))
        });
        let Some((at, row)) = place else {
            return;
        };
        let group = &plan.groups[at];
        let to = if down && row + 1 < group.items.len() {
            Place {
                sprint: group.id(),
                before: group.items.get(row + 2).map(|item| item.id),
            }
        } else if !down && row > 0 {
            Place {
                sprint: group.id(),
                before: Some(group.items[row - 1].id),
            }
        } else {
            let next = if down {
                at.checked_add(1)
            } else {
                at.checked_sub(1)
            };
            let Some(next) = next.and_then(|next| plan.groups.get(next)) else {
                return;
            };
            let first = next.items.first().filter(|_| down);
            Place {
                sprint: next.id(),
                before: first.map(|item| item.id),
            }
        };
        self.move_items(&[id], to, cx);
    }

    /// Opens the field for a new task at the end of a group.
    pub(super) fn add_item_to(
        &mut self,
        sprint: Option<CycleId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(screen) = &mut self.backlog {
            screen.adding = Some(Place {
                sprint,
                before: None,
            });
            screen.draft.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// True if the field for a new task was open.
    pub(in crate::views) fn close_backlog_add(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.backlog else {
            return false;
        };
        if screen.adding.take().is_none() {
            return false;
        }
        screen.focus.focus(window, cx);
        cx.notify();
        true
    }

    /// Enter in the field: a new task in the project's To do and in the group, and the field ready
    /// for the next. The tabs go back to All, or the task could vanish under them.
    pub(super) fn add_backlog_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(screen)) = (self.selected, &self.backlog) else {
            return;
        };
        let (draft, issue_type) = (screen.draft.clone(), screen.new_kind);
        let sprint = screen.adding.and_then(|place| place.sprint);
        let title = draft.read(cx).value().trim().to_owned();
        if title.is_empty() || !self.can_write(cx) {
            return;
        }
        let place = self
            .group_state(project, 0)
            .and_then(|state| Some((state, self.end_of(project, state)?)));
        let Some((state, sort_key)) = place else {
            return self.show_toast("The project is still loading. Try again in a moment.", cx);
        };
        let id = IssueId::from_uuid(Uuid::now_v7());
        let op = Op::CreateIssue {
            id,
            project,
            title: title.clone(),
            description_md: String::new(),
            state,
            issue_type,
            priority: Priority::None,
            assignee: None,
            sort_key,
        };
        if !self.mutate(op, cx) {
            return;
        }
        if let Some(sprint) = sprint {
            let patch = IssuePatch {
                cycle: Some(Set::To(sprint)),
                ..IssuePatch::default()
            };
            self.mutate(Op::UpdateIssue { id, patch }, cx);
        }
        draft.update(cx, |draft, cx| draft.set_value("", window, cx));
        self.show_kind(super::Kind::All, cx);
        let to = {
            let model = self.engine.model();
            let sprint = sprint.and_then(|id| model.cycle(id));
            sprint.map_or_else(
                || "the backlog".to_owned(),
                crate::views::sprints::sprint_name,
            )
        };
        // The server numbers it, so it has no key to name yet.
        self.show_toast(format!("“{title}” added to {to}"), cx);
    }
}
