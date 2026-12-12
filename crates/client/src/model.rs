//! What the UI reads: confirmed rows from the server with this user's pending writes applied on
//! top. A rejected write is removed and its entity recomputed from the confirmed row, so the UI
//! returns to exactly what it showed before.
use std::collections::HashMap;

use domain::{IssueId, ProjectId, UserId, VIEWS_MAX, ViewId, WorkflowStateId};
use protocol::{
    Assignee, Change, IssuePatch, IssueRow, MemberRow, Mutation, Op, ProjectRow, Row, StateRow,
    ViewRow,
};
use uuid::Uuid;

mod search;

pub use search::Hit;

#[derive(Debug, Clone, Default)]
struct Rows {
    projects: HashMap<ProjectId, ProjectRow>,
    states: HashMap<WorkflowStateId, StateRow>,
    issues: HashMap<IssueId, IssueRow>,
    members: HashMap<UserId, MemberRow>,
    views: HashMap<ViewId, ViewRow>,
}

impl Rows {
    fn from_rows(rows: Vec<Row>) -> Self {
        let mut all = Self::default();
        for row in rows {
            all.put(row);
        }
        all
    }

    fn put(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Project(project) => {
                let id = project.id;
                self.projects.insert(id, project);
                Some(Entity::Project(id))
            }
            Row::State(state) => {
                self.states.insert(state.id, state);
                None
            }
            Row::Issue(issue) => {
                let id = issue.id;
                self.issues.insert(id, issue);
                Some(Entity::Issue(id))
            }
            Row::Member(member) => {
                self.members.insert(member.user, member);
                None
            }
            Row::View(view) => {
                let id = view.id;
                self.views.insert(id, view);
                Some(Entity::View(id))
            }
            Row::Unknown => None,
        }
    }
}

/// The only entities a pending write can touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entity {
    Project(ProjectId),
    Issue(IssueId),
    View(ViewId),
}

fn entity(op: &Op) -> Option<Entity> {
    match op {
        Op::CreateProject { id, .. } => Some(Entity::Project(*id)),
        Op::CreateIssue { id, .. } | Op::UpdateIssue { id, .. } | Op::MoveIssue { id, .. } => {
            Some(Entity::Issue(*id))
        }
        Op::SaveView { id, .. } | Op::ArchiveView { id, .. } => Some(Entity::View(*id)),
        Op::Unknown => None,
    }
}

#[derive(Debug)]
struct Pending {
    mutation: Mutation,
    /// Set by `Ack`; the write is dropped once the cursor reaches it.
    acked: Option<i64>,
}

#[derive(Debug)]
pub struct Model {
    me: UserId,
    cursor: i64,
    confirmed: Rows,
    // ponytail: a full second copy of the rows; keep only overlaid entities if memory matters.
    shown: Rows,
    pending: Vec<Pending>,
}

impl Model {
    pub(crate) fn new(me: UserId, rows: Vec<Row>, cursor: i64) -> Self {
        let confirmed = Rows::from_rows(rows);
        Self {
            me,
            cursor,
            shown: confirmed.clone(),
            confirmed,
            pending: Vec::new(),
        }
    }

    pub fn projects(&self) -> impl Iterator<Item = &ProjectRow> {
        self.shown.projects.values()
    }

    pub fn states(&self) -> impl Iterator<Item = &StateRow> {
        self.shown.states.values()
    }

    pub fn issues(&self) -> impl Iterator<Item = &IssueRow> {
        self.shown.issues.values()
    }

    pub fn members(&self) -> impl Iterator<Item = &MemberRow> {
        self.shown.members.values()
    }

    pub fn project(&self, id: ProjectId) -> Option<&ProjectRow> {
        self.shown.projects.get(&id)
    }

    pub fn issue(&self, id: IssueId) -> Option<&IssueRow> {
        self.shown.issues.get(&id)
    }

    /// The op that undoes `op`, read from the rows as shown now, so call it before applying
    /// `op`. Only the fields `op` changes are put back; `None` for creates and absent rows.
    pub fn inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::UpdateIssue { id, patch } => {
                let was = self.issue(*id)?;
                let patch = IssuePatch {
                    title: patch.title.as_ref().map(|_| was.title.clone()),
                    description_md: patch
                        .description_md
                        .as_ref()
                        .map(|_| was.description_md.clone()),
                    priority: patch.priority.map(|_| was.priority),
                    issue_type: patch.issue_type.map(|_| was.issue_type),
                    assignee: patch
                        .assignee
                        .map(|_| was.assignee.map_or(Assignee::Nobody, Assignee::User)),
                    archived: patch.archived.map(|_| was.archived),
                };
                Some(Op::UpdateIssue { id: *id, patch })
            }
            Op::MoveIssue { id, .. } => {
                let was = self.issue(*id)?;
                Some(Op::MoveIssue {
                    id: *id,
                    state: was.state,
                    sort_key: was.sort_key.clone(),
                })
            }
            Op::SaveView { id, .. } => {
                let was = self.view(*id)?;
                Some(Op::SaveView {
                    id: *id,
                    project: was.project,
                    name: was.name.clone(),
                    filter: was.filter.clone(),
                    grouping: was.grouping,
                    order: was.order,
                    layout: was.layout,
                })
            }
            Op::ArchiveView { id, .. } => {
                let was = self.view(*id)?;
                Some(Op::ArchiveView {
                    id: *id,
                    archived: was.archived,
                })
            }
            Op::CreateProject { .. } | Op::CreateIssue { .. } | Op::Unknown => None,
        }
    }

    /// This user's saved views, archived ones included (Undo restores them).
    pub fn views(&self) -> impl Iterator<Item = &ViewRow> {
        self.shown.views.values()
    }

    pub fn view(&self, id: ViewId) -> Option<&ViewRow> {
        self.shown.views.get(&id)
    }

    /// True when this user already keeps `VIEWS_MAX` live views in `project`; the server
    /// refuses one more.
    pub fn views_full(&self, project: ProjectId) -> bool {
        let live = self
            .views()
            .filter(|v| v.project == project && v.owner == self.me && !v.archived)
            .count();
        live >= VIEWS_MAX as usize
    }

    /// The last server change these rows include.
    pub fn cursor(&self) -> i64 {
        self.cursor
    }

    /// Writes not yet confirmed by a change from the server.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn unacked(&self) -> impl Iterator<Item = &Mutation> {
        self.pending
            .iter()
            .filter(|pending| pending.acked.is_none())
            .map(|pending| &pending.mutation)
    }

    /// Shows `mutation` at once, before the server answers.
    pub(crate) fn push(&mut self, mutation: Mutation) {
        apply_op(self.me, &mut self.shown, &mutation.op);
        self.pending.push(Pending {
            mutation,
            acked: None,
        });
    }

    pub(crate) fn ack(&mut self, mutation: Uuid, sync_id: i64) {
        if let Some(pending) = self.pending.iter_mut().find(|p| p.mutation.id == mutation) {
            pending.acked = Some(sync_id);
        }
        self.settle();
    }

    /// Drops a refused write; returns false if it was not pending.
    pub(crate) fn reject(&mut self, mutation: Uuid) -> bool {
        let Some(index) = self.pending.iter().position(|p| p.mutation.id == mutation) else {
            return false;
        };
        let removed = self.pending.remove(index);
        if let Some(entity) = entity(&removed.mutation.op) {
            self.recompute(entity);
        }
        true
    }

    /// Applies server changes after the cursor and moves it to `up_to`.
    pub(crate) fn apply(&mut self, changes: &[Change], up_to: i64) {
        let cursor = self.cursor;
        for change in changes.iter().filter(|change| change.sync_id > cursor) {
            let entity = self.confirmed.put(change.row.clone());
            match entity {
                Some(entity) if self.touches(entity) => self.recompute(entity),
                _ => {
                    self.shown.put(change.row.clone());
                }
            }
        }
        self.cursor = self.cursor.max(up_to);
        self.settle();
    }

    /// Replaces every confirmed row with a snapshot taken at `up_to`.
    pub(crate) fn replace(&mut self, rows: Vec<Row>, up_to: i64) {
        self.confirmed = Rows::from_rows(rows);
        self.cursor = up_to;
        self.pending
            .retain(|p| p.acked.is_none_or(|sync_id| sync_id > up_to));
        self.shown = self.confirmed.clone();
        for pending in &self.pending {
            apply_op(self.me, &mut self.shown, &pending.mutation.op);
        }
    }

    /// Drops acknowledged writes whose changes the rows now include.
    fn settle(&mut self) {
        let cursor = self.cursor;
        let mut settled = Vec::new();
        self.pending.retain(|p| match p.acked {
            Some(sync_id) if sync_id <= cursor => {
                settled.extend(entity(&p.mutation.op));
                false
            }
            _ => true,
        });
        for entity in settled {
            self.recompute(entity);
        }
    }

    fn touches(&self, entity: Entity) -> bool {
        self.pending
            .iter()
            .any(|p| self::entity(&p.mutation.op) == Some(entity))
    }

    /// Shown row = confirmed row with the pending writes for it applied in order.
    fn recompute(&mut self, entity: Entity) {
        match entity {
            Entity::Project(id) => {
                let confirmed = self.confirmed.projects.get(&id).cloned();
                restore(&mut self.shown.projects, id, confirmed);
            }
            Entity::Issue(id) => {
                let confirmed = self.confirmed.issues.get(&id).cloned();
                restore(&mut self.shown.issues, id, confirmed);
            }
            Entity::View(id) => {
                let confirmed = self.confirmed.views.get(&id).cloned();
                restore(&mut self.shown.views, id, confirmed);
            }
        }
        for pending in &self.pending {
            if self::entity(&pending.mutation.op) == Some(entity) {
                apply_op(self.me, &mut self.shown, &pending.mutation.op);
            }
        }
    }
}

fn restore<K: Eq + std::hash::Hash, V>(rows: &mut HashMap<K, V>, id: K, confirmed: Option<V>) {
    match confirmed {
        Some(row) => rows.insert(id, row),
        None => rows.remove(&id),
    };
}

/// The optimistic effect of `op`. A create never overwrites a row the server already confirmed.
fn apply_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::CreateProject {
            id,
            key,
            name,
            color,
            visibility,
        } => {
            rows.projects.entry(*id).or_insert_with(|| ProjectRow {
                id: *id,
                key: key.clone(),
                name: name.clone(),
                color: color.clone(),
                lead: Some(me),
                visibility: *visibility,
                archived: false,
            });
        }
        Op::CreateIssue {
            id,
            project,
            title,
            description_md,
            state,
            issue_type,
            priority,
            assignee,
            sort_key,
        } => {
            rows.issues.entry(*id).or_insert_with(|| IssueRow {
                id: *id,
                project: *project,
                number: 0,
                title: title.clone(),
                description_md: description_md.clone(),
                state: *state,
                issue_type: *issue_type,
                priority: *priority,
                assignee: *assignee,
                sort_key: sort_key.clone(),
                archived: false,
            });
        }
        Op::UpdateIssue { id, patch } => {
            let Some(issue) = rows.issues.get_mut(id) else {
                return;
            };
            if let Some(title) = &patch.title {
                issue.title.clone_from(title);
            }
            if let Some(description) = &patch.description_md {
                issue.description_md.clone_from(description);
            }
            if let Some(priority) = patch.priority {
                issue.priority = priority;
            }
            if let Some(issue_type) = patch.issue_type {
                issue.issue_type = issue_type;
            }
            if let Some(assignee) = patch.assignee {
                issue.assignee = match assignee {
                    Assignee::Nobody => None,
                    Assignee::User(user) => Some(user),
                };
            }
            if let Some(archived) = patch.archived {
                issue.archived = archived;
            }
        }
        Op::MoveIssue {
            id,
            state,
            sort_key,
        } => {
            if let Some(issue) = rows.issues.get_mut(id) {
                issue.state = *state;
                issue.sort_key = sort_key.clone();
            }
        }
        Op::SaveView { .. } | Op::ArchiveView { .. } => apply_view_op(me, rows, op),
        Op::Unknown => {}
    }
}

/// A save replaces the whole view but leaves its archived state alone, as the server does.
fn apply_view_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::SaveView {
            id,
            project,
            name,
            filter,
            grouping,
            order,
            layout,
        } => {
            let archived = rows.views.get(id).is_some_and(|view| view.archived);
            rows.views.insert(
                *id,
                ViewRow {
                    id: *id,
                    project: *project,
                    owner: me,
                    name: name.trim().to_owned(),
                    filter: filter.clone(),
                    grouping: *grouping,
                    order: *order,
                    layout: *layout,
                    archived,
                },
            );
        }
        Op::ArchiveView { id, archived } => {
            if let Some(view) = rows.views.get_mut(id) {
                view.archived = *archived;
            }
        }
        Op::CreateProject { .. }
        | Op::CreateIssue { .. }
        | Op::UpdateIssue { .. }
        | Op::MoveIssue { .. }
        | Op::Unknown => {}
    }
}

#[cfg(test)]
mod tests;
