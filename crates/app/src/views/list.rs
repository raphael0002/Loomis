//! Issue list: the selected project's issues as a table, filtered, grouped and ordered by the
//! current view. My tasks shows its groups in the same table, with a Project column.
mod columns;

use crate::keys::hint;
use std::collections::{HashMap, HashSet};

use crate::scale::px;
use client::{Engine, PinTarget};
use domain::{
    BulkMove, DueGroup, Grouping, IssueId, MembershipStatus, MilestoneId, MilestoneKind, Order,
    Priority, ProjectId, Ranked, StatusCategory, Urgency, UserId, WorkflowStateId, bulk_target,
    can_create_project, is_late, priority_rank,
};
use gpui_kit::{
    AnyElement, Div, DragMoveEvent, ElementId, FocusHandle, FontWeight, ListAlignment, ListOffset,
    ListState, MouseButton, Rgba, Role, SharedString, Stateful, Toggled, Window,
    component::{
        button::Button,
        menu::{ContextMenu, ContextMenuExt, PopupMenu},
    },
    div,
    prelude::*,
    relative, svg, transparent_black,
};
use protocol::{IssueRow, Op, StateRow};

use super::{
    ArchiveIssue, CopyBranch, CreateIssue, CreateProject, Layout, PickAssignee, PickCycle, PickDue,
    PickLabels, PickMilestone, PickPriority, PickRelease, PickStart, PickStatus, TogglePin,
    ToggleTimer, Workspace, board,
    github::Pulls,
    mine::Kind,
    panel::{PRIORITIES, Property, priority_label},
    people::kit::button,
    picker::Value,
    planning, project_header, scroll,
    sidebar::control,
    sprints::kit::nothing,
    view_bar::{self, ViewState, facets},
};
use crate::{
    components::menu::row,
    icons::Icon,
    spots, theme,
    ui::{self, Clickable as _, tokens},
};
use columns::Columns;
pub(super) use columns::plan_names;

/// A task row and a group row, as the design draws them (`Main.dc.html:162-164`).
pub(super) const ISSUE_ROW: f32 = 44.;
const GROUP_ROW: f32 = 48.;

#[derive(Clone)]
enum Entry {
    /// A group's row: its heading, how many of its issues are done, who has them, the latest
    /// due date and the highest priority (`Main.dc.html:400-410`).
    Group {
        key: GroupKey,
        heading: Heading,
        ids: Vec<IssueId>,
        done: usize,
        /// Names and avatar slots, in the order they first appear.
        people: Vec<(SharedString, ui::Face)>,
        latest: Option<SharedString>,
        top: Priority,
        open: bool,
    },
    Issue {
        id: IssueId,
        group: GroupKey,
        /// Inside a group: whether it is the group's last row, for the tree line.
        branch: Option<bool>,
    },
}

/// One issue's row, read when it is drawn.
struct Line {
    label: SharedString,
    /// Its project, on a page that shows several.
    project: Option<Tag>,
    number: SharedString,
    title: SharedString,
    look: Option<theme::StatusLook>,
    /// Its status's name.
    status: SharedString,
    summary: Option<SharedString>,
    priority: Priority,
    urgency: Option<Urgency>,
    /// The assignee's name and avatar slot (UX-06 D10).
    assignee: Option<(SharedString, ui::Face)>,
    /// "December 20, 2026", and whether it is overdue.
    due: Option<(SharedString, bool)>,
    milestone: Option<SharedString>,
    release: Option<SharedString>,
    /// Its pull requests on GitHub.
    pulls: Option<Pulls>,
    archived: bool,
}

/// A row's identity across rebuilds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Group(GroupKey),
    Issue(IssueId),
}

impl Entry {
    fn anchor(&self) -> Anchor {
        match self {
            Self::Group { key, .. } => Anchor::Group(*key),
            Self::Issue { id, .. } => Anchor::Issue(*id),
        }
    }
}

/// Which group an issue falls in; on the board, which column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum GroupKey {
    State(WorkflowStateId),
    Priority(Priority),
    Assignee(Option<UserId>),
    Milestone(Option<MilestoneId>),
    Release(Option<MilestoneId>),
    All,
    /// My tasks' own: what a status is in any project, the due date, the project, and all of
    /// the Done tab.
    Stage(theme::StatusLook),
    Due(DueGroup),
    Project(ProjectId),
    Finished,
}

impl GroupKey {
    /// Whether a task dragged here joins the group. A task's project never changes, and nothing
    /// is made overdue or finished by a drop.
    pub(super) const fn takes(self) -> bool {
        !matches!(
            self,
            Self::Due(DueGroup::Overdue) | Self::Project(_) | Self::Finished
        )
    }

    /// The group's name: Overdue in the late colour.
    fn ink(self, page: &tokens::PageColors) -> Rgba {
        if self == Self::Due(DueGroup::Overdue) {
            page.late
        } else {
            page.tx
        }
    }
}

/// A group's name, the status glyph for status groups, a project's colour as stored, and a
/// milestone's description.
#[derive(Clone)]
pub(super) struct Heading {
    pub(super) name: SharedString,
    pub(super) icon: Option<theme::StatusLook>,
    pub(super) colour: Option<SharedString>,
    pub(super) description: Option<SharedString>,
}

/// `None` when the list is not grouped.
type Header = Option<Heading>;

fn heading(
    name: impl Into<SharedString>,
    icon: Option<theme::StatusLook>,
    description: Option<SharedString>,
) -> Heading {
    Heading {
        name: name.into(),
        icon,
        colour: None,
        description,
    }
}

/// A group of My tasks: its heading and its issues in order.
pub(super) struct Group {
    pub(super) key: GroupKey,
    pub(super) heading: Heading,
    pub(super) ids: Vec<IssueId>,
}

/// What the rows or cards were built for: the model's version, the project (none for My tasks),
/// the view's revision and the day.
pub(super) type Built = (u64, Option<ProjectId>, u64, (domain::Day, u16));

/// What a row or card says of its project on a page that shows several.
#[derive(Clone)]
pub(super) struct Tag {
    key: SharedString,
    name: SharedString,
    /// As stored.
    colour: SharedString,
}

impl Tag {
    /// The project's dot and name.
    pub(super) fn chip(self, p: &theme::Palette) -> Div {
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(dot(&self.colour, p))
            .child(div().min_w_0().truncate().child(self.name))
    }
}

/// A project's 7 px dot, from its colour as stored.
fn dot(colour: &str, p: &theme::Palette) -> Div {
    div()
        .flex_none()
        .size(px(7.))
        .rounded_full()
        .bg(theme::hex(colour, p.accent))
}

/// The projects a page's rows or cards come from.
pub(super) enum Projects {
    /// The open project, by its key.
    One(String),
    /// Any project; each row or card says which.
    Many(HashMap<ProjectId, Tag>),
}

impl Projects {
    pub(super) fn all(model: &client::Model) -> Self {
        let tag = |project: &protocol::ProjectRow| Tag {
            key: project.key.clone().into(),
            name: project.name.clone().into(),
            colour: project.color.clone().into(),
        };
        Self::Many(model.projects().map(|row| (row.id, tag(row))).collect())
    }

    /// An issue's key ("WEB-12"), how a screen reader names it, and its project's tag on a page
    /// that shows several.
    pub(super) fn name(&self, issue: &IssueRow) -> (SharedString, SharedString, Option<Tag>) {
        let (key, tag) = match self {
            Self::One(key) => (key.as_str(), None),
            Self::Many(tags) => {
                let tag = tags.get(&issue.project);
                (tag.map_or("", |tag| tag.key.as_ref()), tag)
            }
        };
        // Number 0 means the server has not confirmed the issue yet.
        let (number, mut label) = if issue.number == 0 {
            (format!("{key}-…"), format!("{} (saving)", issue.title))
        } else {
            let number = format!("{key}-{}", issue.number);
            let label = format!("{number} {}", issue.title);
            (number, label)
        };
        if let Some(tag) = tag {
            label = format!("{label}, {}", tag.name);
        }
        if issue.archived {
            label.push_str(", archived");
        }
        (number.into(), label.into(), tag.cloned())
    }
}

/// Groups in display order, each with its key and heading.
struct Groups {
    keys: Vec<GroupKey>,
    headers: Vec<Header>,
    index: HashMap<GroupKey, usize>,
}

impl Groups {
    fn new(keyed: Vec<(GroupKey, Header)>) -> Self {
        let index = keyed
            .iter()
            .enumerate()
            .map(|(at, (key, _))| (*key, at))
            .collect();
        let (keys, headers) = keyed.into_iter().unzip();
        Self {
            keys,
            headers,
            index,
        }
    }
}

/// What a row reads besides its issue.
struct Lookup {
    projects: Projects,
    names: HashMap<UserId, SharedString>,
    slots: HashMap<UserId, ui::Face>,
    states: HashMap<WorkflowStateId, (theme::StatusLook, SharedString)>,
    /// The open project's live milestones and releases; none on a page that shows several.
    milestones: HashMap<MilestoneId, SharedString>,
    releases: HashMap<MilestoneId, SharedString>,
    /// Today and the minutes since its midnight.
    now: (domain::Day, u16),
}

impl Lookup {
    /// For `states`, already picked and in order.
    fn new<'a>(
        model: &client::Model,
        projects: Projects,
        project: Option<ProjectId>,
        states: impl Iterator<Item = &'a StateRow>,
    ) -> Self {
        let planned = |kind| {
            let names = project.map(|id| plan_names(model, Some(id), kind));
            names.unwrap_or_default()
        };
        Self {
            milestones: planned(MilestoneKind::Goal),
            releases: planned(MilestoneKind::Release),
            projects,
            names: model
                .members()
                .map(|m| (m.user, m.name.clone().into()))
                .collect(),
            slots: project_header::avatar_slots(model),
            states: states
                .map(|s| (s.id, (theme::StatusLook::of(s), s.name.clone().into())))
                .collect(),
            now: planning::day_and_minute(),
        }
    }

    fn person(&self, user: UserId) -> (SharedString, ui::Face) {
        let name = self.names.get(&user).cloned();
        let slot = self.slots.get(&user).copied().unwrap_or_default();
        (name.unwrap_or_else(|| "Former member".into()), slot)
    }

    fn done(&self, issue: &IssueRow) -> bool {
        self.states
            .get(&issue.state)
            .is_some_and(|(look, _)| look.category == StatusCategory::Done)
    }
}

/// A group's row from its issues.
fn group_entry(
    key: GroupKey,
    heading: Heading,
    issues: &[&IssueRow],
    lookup: &Lookup,
    open: bool,
) -> Entry {
    let mut people: Vec<UserId> = Vec::new();
    for user in issues.iter().filter_map(|issue| issue.assignee) {
        if !people.contains(&user) {
            people.push(user);
        }
    }
    Entry::Group {
        key,
        heading,
        ids: issues.iter().map(|issue| issue.id).collect(),
        done: issues.iter().filter(|issue| lookup.done(issue)).count(),
        people: people.into_iter().map(|user| lookup.person(user)).collect(),
        latest: issues
            .iter()
            .filter_map(|issue| issue.due)
            .max()
            .map(|day| planning::long_date(day).into()),
        top: issues
            .iter()
            .map(|issue| issue.priority)
            .min_by_key(|priority| priority_rank(*priority))
            .unwrap_or(Priority::None),
        open,
    }
}

/// One issue's row.
fn line_of(issue: &IssueRow, lookup: &Lookup, pulls: Option<Pulls>) -> Line {
    let (number, label, project) = lookup.projects.name(issue);
    let state = lookup.states.get(&issue.state);
    let look = state.map(|(look, _)| *look);
    let closed = matches!(
        look.map(|look| look.category),
        Some(StatusCategory::Done | StatusCategory::Canceled)
    );
    let due = issue.due.map(|day| {
        (
            match issue.due_minute {
                Some(_) => planning::due_text((day, issue.due_minute), lookup.now.0).into(),
                None => planning::long_date(day).into(),
            },
            is_late(day, issue.due_minute, lookup.now) && !closed,
        )
    });
    Line {
        label,
        project,
        number,
        title: issue.title.clone().into(),
        look,
        status: state.map_or_else(|| "Removed status".into(), |(_, name)| name.clone()),
        summary: super::board::summary(&issue.description_md),
        priority: issue.priority,
        urgency: domain::urgency(
            issue.priority,
            closed || issue.archived,
            issue.due,
            lookup.now.0,
        ),
        assignee: issue.assignee.map(|user| lookup.person(user)),
        due,
        pulls,
        milestone: (issue.milestone).and_then(|id| lookup.milestones.get(&id).cloned()),
        release: (issue.release).and_then(|id| lookup.releases.get(&id).cloned()),
        archived: issue.archived,
    }
}

fn group_key(view: &ViewState, issue: &IssueRow) -> GroupKey {
    match view.by_plan {
        Some(MilestoneKind::Goal) => return GroupKey::Milestone(issue.milestone),
        Some(MilestoneKind::Release) => return GroupKey::Release(issue.release),
        None => {}
    }
    match view.grouping {
        Grouping::Status => GroupKey::State(issue.state),
        Grouping::Priority => GroupKey::Priority(issue.priority),
        Grouping::Assignee => GroupKey::Assignee(issue.assignee),
        Grouping::None => GroupKey::All,
    }
}

/// Status groups follow the workflow; priority groups go Urgent to Low, then no priority;
/// assignee groups start with "No assignee", then members by name, then former members.
/// Milestone and release groups follow their own order, then "No milestone" or "No release".
fn groups(
    view: &ViewState,
    project: ProjectId,
    states: &[&StateRow],
    model: &client::Model,
) -> Groups {
    let keyed: Vec<(GroupKey, Header)> = if let Some(kind) = view.by_plan {
        let (key, none): (fn(_) -> _, _) = match kind {
            MilestoneKind::Goal => (GroupKey::Milestone, "No milestone"),
            MilestoneKind::Release => (GroupKey::Release, "No release"),
        };
        let mut keyed: Vec<_> = model
            .planned(project, kind)
            .into_iter()
            .map(|m| {
                (
                    key(Some(m.id)),
                    Some(heading(
                        m.name.clone(),
                        None,
                        (!m.description.is_empty()).then(|| m.description.clone().into()),
                    )),
                )
            })
            .collect();
        keyed.push((key(None), Some(heading(none, None, None))));
        keyed
    } else {
        match view.grouping {
            Grouping::Status => states
                .iter()
                .map(|s| {
                    let header = Some(heading(
                        s.name.clone(),
                        Some(theme::StatusLook::of(s)),
                        None,
                    ));
                    (GroupKey::State(s.id), header)
                })
                .collect(),
            Grouping::Priority => {
                let mut order = PRIORITIES;
                order.sort_by_key(|p| priority_rank(*p));
                order
                    .iter()
                    .map(|&p| {
                        (
                            GroupKey::Priority(p),
                            Some(heading(priority_label(p), None, None)),
                        )
                    })
                    .collect()
            }
            Grouping::Assignee => {
                let mut members: Vec<_> = model.members().collect();
                members.sort_by(|a, b| {
                    (a.status != MembershipStatus::Active, &a.name)
                        .cmp(&(b.status != MembershipStatus::Active, &b.name))
                });
                let mut keyed = vec![(
                    GroupKey::Assignee(None),
                    Some(heading("No assignee", None, None)),
                )];
                keyed.extend(members.iter().map(|m| {
                    let name = match m.status {
                        MembershipStatus::Active => m.name.clone(),
                        MembershipStatus::Archived => format!("{} (former member)", m.name),
                    };
                    (
                        GroupKey::Assignee(Some(m.user)),
                        Some(heading(name, None, None)),
                    )
                }));
                keyed
            }
            Grouping::None => vec![(GroupKey::All, None)],
        }
    };
    Groups::new(keyed)
}

fn ranked(issue: &IssueRow) -> Ranked<'_> {
    Ranked {
        id: issue.id,
        sort_key: &issue.sort_key,
        priority: issue.priority,
        number: issue.number,
    }
}

/// The state new issues start in, from a project's states in board order.
fn start_state(states: &[&protocol::StateRow]) -> Option<WorkflowStateId> {
    let order: Vec<_> = states.iter().map(|s| (s.id, s.category)).collect();
    domain::start_state(&order)
}

pub(super) struct IssueList {
    built: Option<Built>,
    /// Issues picked with X, in the order they were picked; S, P and A change them all.
    pub(super) chosen: Vec<IssueId>,
    entries: Vec<Entry>,
    /// What the drawn rows read; none before the first build.
    lookup: Option<Lookup>,
    target: Option<WorkflowStateId>,
    rows: HashMap<IssueId, FocusHandle>,
    active: Option<IssueId>,
    /// First issue in the list: the Tab stop while none is active.
    stop: Option<IssueId>,
    /// The row being dragged and the row under it, while a drag is on (`ldrag`, `lover`).
    drag: Option<IssueId>,
    over: Option<IssueId>,
    pub(super) scroll: ListState,
    /// How wide its page is, in design pixels.
    width: f32,
    /// Groups folded away; view state only.
    folded: HashSet<GroupKey>,
    /// Every issue the view shows, folded groups included, in order.
    shown: Vec<IssueId>,
    pub(super) new_issue: FocusHandle,
}

impl IssueList {
    /// A drag that ended outside every row leaves no line or faded row behind.
    pub(super) fn settle_drag(&mut self, dragging: bool) {
        if !dragging {
            self.drag = None;
            self.over = None;
        }
    }

    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            built: None,
            chosen: Vec::new(),
            entries: Vec::new(),
            lookup: None,
            target: None,
            rows: HashMap::new(),
            active: None,
            stop: None,
            scroll: ListState::new(0, ListAlignment::Top, px(200.)),
            drag: None,
            over: None,
            width: 0.,
            folded: HashSet::new(),
            shown: Vec::new(),
            new_issue: cx.focus_handle().tab_stop(true),
        }
    }

    /// Rebuilds the rows when the model, the project or the view changed since the last frame.
    pub(super) fn refresh(
        &mut self,
        engine: &Engine,
        project: ProjectId,
        key: &str,
        view: &ViewState,
    ) {
        let version = engine.watch().borrow().version;
        let built = (version, Some(project), view.rev, planning::day_and_minute());
        if self.built == Some(built) {
            return;
        }
        // Folds belong to one project.
        if self.built.is_some_and(|(_, was, ..)| was != Some(project)) {
            self.folded.clear();
        }
        let model = engine.model();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let query = view.query.trim().to_lowercase();
        let all: Vec<_> = model
            .issues()
            // Sub-issues show inside their parent (UX-06 D12).
            .filter(|i| {
                i.project == project
                    && i.parent.is_none()
                    && (view.archived || !i.archived)
                    && !i.triage
            })
            .collect();
        let within = view.within(&model, project);
        // Filter first: only the shown issues are sorted.
        let mut issues: Vec<_> = all
            .iter()
            .copied()
            .filter(|i| {
                view.filter.matches(&facets(i, &model))
                    && within.as_ref().is_none_or(|within| within.contains(&i.id))
                    && view_bar::matches_query(&query, key, i)
            })
            .collect();
        issues.sort_by(|a, b| view.order.compare(&ranked(a), &ranked(b)));
        let groups = groups(view, project, &states, &model);
        let mut grouped: Vec<Vec<&IssueRow>> = vec![Vec::new(); groups.headers.len()];
        for issue in &issues {
            // An archived milestone's issues fall to "No milestone", a release's to "No release".
            let at = groups
                .index
                .get(&group_key(view, issue))
                .or_else(|| groups.index.get(&GroupKey::Milestone(None)))
                .or_else(|| groups.index.get(&GroupKey::Release(None)));
            if let Some(&at) = at {
                grouped[at].push(issue);
            }
        }
        self.rows.retain(|id, _| {
            model
                .issue(*id)
                .is_some_and(|i| i.project == project && (view.archived || !i.archived))
        });
        let lookup = Lookup::new(
            &model,
            Projects::One(key.to_owned()),
            Some(project),
            states.iter().copied(),
        );
        self.fill(built, &groups, &grouped, lookup);
        self.target = start_state(&states);
    }

    /// My tasks: `groups`, of any project's issues, as read for `built`.
    pub(super) fn show(&mut self, engine: &Engine, built: Built, groups: &[Group]) {
        if self.built == Some(built) {
            return;
        }
        let model = engine.model();
        let grouped: Vec<Vec<&IssueRow>> = groups
            .iter()
            .map(|group| group.ids.iter().filter_map(|id| model.issue(*id)).collect())
            .collect();
        let shown: HashSet<IssueId> = grouped.iter().flatten().map(|issue| issue.id).collect();
        self.rows.retain(|id, _| shown.contains(id));
        let keyed = groups
            .iter()
            .map(|group| (group.key, Some(group.heading.clone())))
            .collect();
        let lookup = Lookup::new(&model, Projects::all(&model), None, model.states());
        self.fill(built, &Groups::new(keyed), &grouped, lookup);
    }

    /// The rows of `grouped`, under the headings of `groups`.
    fn fill(&mut self, built: Built, groups: &Groups, grouped: &[Vec<&IssueRow>], lookup: Lookup) {
        let same_view = self
            .built
            .is_some_and(|(_, was, rev, _)| (was, rev) == (built.1, built.2));
        self.built = Some(built);
        // A rebuild keeps the row at the top where it was; another view starts at the top.
        let top = self.scroll.logical_scroll_top();
        let anchor = self
            .entries
            .get(top.item_ix)
            .filter(|_| same_view)
            .map(Entry::anchor);
        let before = self
            .active_index()
            .map(|at| at.cast_signed() - top.item_ix.cast_signed());
        self.build(groups, grouped, &lookup);
        self.lookup = Some(lookup);
        let at = self.restore(anchor, top);
        // Issues in a folded group stay picked; issues in no group are not shown.
        self.shown = grouped.iter().flatten().map(|issue| issue.id).collect();
        let shown: HashSet<IssueId> = self.shown.iter().copied().collect();
        self.chosen.retain(|id| shown.contains(id));
        match self.active_index() {
            // Gone (archived, another project): the list's Tab stop goes back to its first row.
            None => self.active = None,
            // The selected issue moved (a new status, say): keep its row on screen and focusable.
            Some(after) if Some(after.cast_signed() - at.cast_signed()) != before => {
                self.scroll.scroll_to_reveal_item(after);
            }
            Some(_) => {}
        }
    }

    /// `refresh` for the board, which needs only the state new issues start in: the rows are
    /// built when the list shows again. Issues picked with X still need all of it.
    fn refresh_for_board(
        &mut self,
        engine: &Engine,
        project: ProjectId,
        key: &str,
        view: &ViewState,
    ) {
        if !self.chosen.is_empty() {
            return self.refresh(engine, project, key, view);
        }
        // Folds belong to one project.
        if self.built.is_some_and(|(_, was, ..)| was != Some(project)) {
            self.folded.clear();
        }
        let model = engine.model();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        self.target = start_state(&states);
    }

    /// Unfolds every group: they go by something else now.
    pub(super) fn unfold(&mut self) {
        self.folded.clear();
    }

    /// Whether the rows come from several projects, so each says which.
    fn several(&self) -> bool {
        let projects = self.lookup.as_ref().map(|lookup| &lookup.projects);
        matches!(projects, Some(Projects::Many(_)))
    }

    /// The table's columns on this page.
    fn columns(&self) -> Columns {
        let has = |names: fn(&Lookup) -> &HashMap<MilestoneId, SharedString>| {
            (self.lookup.as_ref()).is_some_and(|lookup| !names(lookup).is_empty())
        };
        let planned = [
            has(|lookup| &lookup.milestones),
            has(|lookup| &lookup.releases),
        ];
        Columns::new(self.several(), planned, self.width)
    }

    /// The group `id`'s row is in.
    fn group_of(&self, id: IssueId) -> Option<GroupKey> {
        self.entries.iter().find_map(|entry| match entry {
            Entry::Issue { id: at, group, .. } if *at == id => Some(*group),
            _ => None,
        })
    }

    /// The state new issues start in; none while the project's states are syncing.
    pub(super) const fn start_state(&self) -> Option<WorkflowStateId> {
        self.target
    }

    /// Whether New issue has a project to add to.
    pub(super) fn can_create(&self) -> bool {
        self.target.is_some()
    }

    /// The selected issue; `refresh` clears it when its row leaves the list.
    pub(super) const fn active(&self) -> Option<IssueId> {
        self.active
    }

    /// X: adds the selected row to the multi-selection, or takes it out.
    pub(super) fn toggle_chosen(&mut self) {
        let Some(active) = self.active else {
            return;
        };
        match self.chosen.iter().position(|id| *id == active) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(active),
        }
    }

    fn active_index(&self) -> Option<usize> {
        let active = self.active?;
        self.entries
            .iter()
            .position(|entry| matches!(entry, Entry::Issue { id, .. } if *id == active))
    }

    /// The selected row's handle, once drawn.
    pub(super) fn active_focus(&self) -> Option<&FocusHandle> {
        self.rows.get(&self.active?)
    }

    /// As `focus_row`, scrolled into view; false when the list has no such row.
    pub(super) fn go_to(
        &mut self,
        id: IssueId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> bool {
        if self.group_of(id).is_none() {
            return false;
        }
        self.focus_row(id, window, cx);
        if let Some(at) = self.active_index() {
            self.scroll.scroll_to_reveal_item(at);
        }
        true
    }

    /// Selects and focuses `id`'s row.
    pub(super) fn focus_row(
        &mut self,
        id: IssueId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.active = Some(id);
        self.rows
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .focus(window, cx);
        cx.notify();
    }

    /// Moves the keyboard selection by `delta` issues and focuses that row.
    pub(super) fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Workspace>) {
        let issues: Vec<(usize, IssueId)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| match entry {
                Entry::Issue { id, .. } => Some((index, *id)),
                Entry::Group { .. } => None,
            })
            .collect();
        if issues.is_empty() {
            return;
        }
        let current = self
            .active
            .and_then(|active| issues.iter().position(|(_, id)| *id == active));
        let next = match current {
            None => 0,
            Some(at) => at.saturating_add_signed(delta).min(issues.len() - 1),
        };
        let (index, id) = issues[next];
        self.scroll.scroll_to_reveal_item(index);
        self.focus_row(id, window, cx);
    }

    /// The rows: each group's row, then its issues unless it is folded.
    fn build(&mut self, groups: &Groups, grouped: &[Vec<&IssueRow>], lookup: &Lookup) {
        self.entries.clear();
        for ((group, header), mine) in groups.keys.iter().zip(&groups.headers).zip(grouped) {
            if mine.is_empty() {
                continue;
            }
            let open = !self.folded.contains(group);
            if let Some(heading) = header {
                self.entries
                    .push(group_entry(*group, heading.clone(), mine, lookup, open));
            }
            if open {
                let last = mine.len() - 1;
                self.entries
                    .extend(mine.iter().enumerate().map(|(at, issue)| Entry::Issue {
                        id: issue.id,
                        group: *group,
                        branch: header.as_ref().map(|_| at == last),
                    }));
            }
        }
    }

    /// Scrolls back to the row that was at the top, or to the top; returns the top row.
    fn restore(&mut self, anchor: Option<Anchor>, top: ListOffset) -> usize {
        let count = self.entries.len();
        // Rows not yet drawn count as task rows, so scrolling to one finds it.
        self.scroll.reset_with_uniform_height(count, px(ISSUE_ROW));
        let (item_ix, offset_in_item) = match anchor {
            Some(anchor) => self
                .entries
                .iter()
                .position(|entry| entry.anchor() == anchor)
                .map_or((top.item_ix.min(count.saturating_sub(1)), px(0.)), |at| {
                    (at, top.offset_in_item)
                }),
            None => (0, px(0.)),
        };
        self.scroll.scroll_to(ListOffset {
            item_ix,
            offset_in_item,
        });
        item_ix
    }

    /// Folds a group's rows away, or shows them again. View state only.
    fn fold(&mut self, key: GroupKey) {
        if !self.folded.remove(&key) {
            self.folded.insert(key);
        }
        self.built = None;
    }

    /// Picks every shown issue, or none when all are picked already.
    pub(super) fn choose_all(&mut self) {
        let all = self.shown.clone();
        let every = all.iter().all(|id| self.chosen.contains(id));
        self.choose(&all, !every);
    }

    /// Folds every group, or opens them all when none is open: `Some(true)` when it folded,
    /// `None` when the list has no groups.
    pub(super) fn fold_all(&mut self) -> Option<bool> {
        let keys: Vec<GroupKey> = self
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Group { key, .. } => Some(*key),
                Entry::Issue { .. } => None,
            })
            .collect();
        if keys.is_empty() {
            return None;
        }
        let fold = keys.iter().any(|key| !self.folded.contains(key));
        if fold {
            self.folded.extend(keys);
        } else {
            self.folded.clear();
        }
        self.built = None;
        Some(fold)
    }

    /// Picks `ids`, or takes them out of the pick.
    fn choose(&mut self, ids: &[IssueId], on: bool) {
        self.chosen.retain(|id| !ids.contains(id));
        if on {
            self.chosen.extend_from_slice(ids);
        }
    }

    /// Picks the list's one Tab stop: the selected row, else the first in view.
    fn settle_stop(&mut self) {
        let row = |line: usize| match self.entries[line] {
            Entry::Issue { id, .. } => Some(id),
            Entry::Group { .. } => None,
        };
        let stop = scroll::tab_line(&self.scroll, self.active_index(), ISSUE_ROW, |line| {
            row(line).is_some()
        });
        self.stop = stop.and_then(row);
    }

    /// A row's focus handle; one Tab stop for the whole list, J/K and the arrows move within it.
    fn row_focus(&mut self, id: IssueId, cx: &mut Context<Workspace>) -> FocusHandle {
        self.rows
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
            .tab_stop(self.stop == Some(id))
    }

    fn row(&mut self, index: usize, engine: &Engine, cx: &mut Context<Workspace>) -> AnyElement {
        let Entry::Issue { id, group, branch } = self.entries[index] else {
            return self.group_row(index, cx);
        };
        let line = {
            let model = engine.model();
            let read = model.issue(id).zip(self.lookup.as_ref());
            read.map(|(issue, lookup)| line_of(issue, lookup, Pulls::of(&model, id)))
        };
        line.map_or_else(
            || div().into_any_element(),
            |line| self.issue_row(index, (id, group, branch), line, cx),
        )
    }

    /// A group: fold it, pick it, and its summary in the table's columns
    /// (`Main.dc.html:162-196, 400-410`).
    fn group_row(&self, index: usize, cx: &mut Context<Workspace>) -> AnyElement {
        let Entry::Group {
            key,
            heading,
            ids,
            done,
            people,
            latest,
            top,
            open,
        } = &self.entries[index]
        else {
            return div().into_any_element();
        };
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let (key, open, count, name) = (*key, *open, ids.len(), heading.name.clone());
        let picked = ids.iter().filter(|id| self.chosen.contains(id)).count();
        let ticked = tri(picked, count);
        let members = ids.clone();
        let check = check_box(
            ("group-check", index),
            format!("check-{name}"),
            format!("Select {name}"),
            ticked,
            &page,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.list.choose(&members, ticked != Toggled::True);
            cx.notify();
        }));
        let fold =
            fold_button(index, open, &name, &page).on_click(cx.listener(move |this, _, _, cx| {
                this.list.fold(key);
                cx.notify();
            }));
        let finished = *done == count;
        let columns = self.columns();
        let task = columns
            .task(div())
            .min_w_0()
            .pl(px(4.))
            .flex()
            .items_center()
            .gap(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(key.ink(&page))
            .child(fold)
            .children(
                heading
                    .icon
                    .map(|look| theme::status_icon(("status", index), look, cx)),
            )
            .children(heading.colour.as_ref().map(|colour| dot(colour, &p)))
            .child(div().min_w_0().truncate().child(name.clone()))
            .child(amount(count, &page));
        // Rows, groups too, take the hover colour over their own (`Main.dc.html:14`).
        let hover = page.row_hov;
        let mark = if finished {
            tokens::MARK_DONE
        } else {
            page.mu2
        };
        div()
            .id(("group", index))
            .role(Role::Heading)
            .aria_label(format!("{name}, {count}"))
            .relative()
            .h(px(GROUP_ROW))
            .w_full()
            .flex()
            .items_center()
            .bg(page.thead)
            .hover(move |row| row.bg(hover))
            .text_size(px(13.))
            .children(table_row(
                &page,
                columns,
                Vec::new(),
                [
                    check.into_any_element(),
                    task.into_any_element(),
                    pill(format!("{done} of {count} done"), page.seg, page.tx2, mark)
                        .into_any_element(),
                    described(heading.description.clone(), &page).into_any_element(),
                    stack(people, &p).into_any_element(),
                    div()
                        .text_color(page.tx3)
                        .children(latest.clone())
                        .into_any_element(),
                    priority_text(("group-priority", index), *top, &p).into_any_element(),
                ],
            ))
            .into_any_element()
    }

    /// An issue: pick it, open it, and its status, description, assignee, due date and priority
    /// (`Main.dc.html:174-196`). Status, assignee and priority open their pickers.
    fn issue_row(
        &mut self,
        index: usize,
        (id, group, branch): (IssueId, GroupKey, Option<bool>),
        line: Line,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let columns = self.columns();
        let Line {
            label,
            project,
            number,
            title,
            look,
            status,
            summary,
            priority,
            urgency,
            assignee,
            due,
            pulls,
            milestone,
            release,
            archived,
        } = line;
        let chosen = self.chosen.contains(&id);
        let focus = self.row_focus(id, cx);
        let dragged = board::DraggedCard::new(id, &number, &title).in_row();
        let (drag, over) = (self.drag, self.over);
        let check = issue_check(index, id, (&number, &title), chosen, &page, cx);
        let done = look.is_some_and(|look| look.category == StatusCategory::Done);
        let task = task_cell(&number, title, (done, archived), branch, &p)
            .children(pulls.map(|pulls| pulls.mark(("row-pulls", index), &page)));
        let task = columns.task(task);
        let project = columns.project.then(|| project_cell(project, &p));
        let mut extra = Vec::from_iter(project);
        let who = assignee
            .as_ref()
            .map_or("No assignee".into(), |(name, _)| name.clone());
        let mut picker = |name, property, value: &str| cell(id, &number, name, property, value, cx);
        let status = look.map(|look| {
            let (fill, ink) = page.status_pills[look.slot()];
            picker("status", Property::Status, &status).child(pill(
                status,
                fill,
                ink,
                look.colour(&p),
            ))
        });
        let person =
            picker("assignee", Property::Assignee, &who).child(person(index, assignee, &p));
        let priority = picker("priority", Property::Priority, priority_label(priority))
            .child(priority_text(("row-priority", index), priority, &p));
        let plans = [
            ("milestone", Property::Milestone, Icon::Flag, milestone),
            ("release", Property::Release, Icon::Release, release),
        ];
        for (name, property, icon, plan) in (plans.into_iter().zip(columns.planned))
            .filter_map(|(plan, shows)| shows.then_some(plan))
        {
            let cell = picker(name, property, plan.as_deref().unwrap_or("none"));
            extra.push(plan_cell(cell, icon, plan, &page));
        }
        let due = due_cell(index, due, &page);
        let rest = if chosen { page.row_sel } else { page.card };
        let hover = page.row_hov;
        control(id.as_uuid(), Role::ListItem, label, &focus, &p)
            .debug_selector(move || format!("row-{number}"))
            .aria_selected(self.active == Some(id))
            .when(!self.chosen.is_empty(), |row| row.aria_toggled(Toggled::from(chosen)))
            .relative()
            .h(px(ISSUE_ROW))
            .w_full()
            .rounded(px(0.))
            .flex()
            .items_center()
            .text_size(px(13.))
            .bg(rest)
            .hover(move |row| row.bg(hover))
            // Enter on a focused row arrives here too, as a keyboard click.
            .on_click(cx.listener({
                let focus = focus.clone();
                move |this, event, window, cx| {
                    this.list.active = Some(id);
                    focus.focus(window, cx);
                    this.press_task(id, event, window, cx);
                }
            }))
            .when(!archived, |row| draggable(row, dragged, group.takes(), (drag, over), cx))
            .map(|row| with_issue_menu(row, id, &focus, |this, id| this.list.active = Some(id), cx))
            .children(crate::components::priority::edge("row-edge", urgency, 0., p.mode))
            .children(table_row(
                &page,
                columns,
                extra,
                [
                    check.into_any_element(),
                    task.into_any_element(),
                    div().children(status).into_any_element(),
                    described(summary, &page).into_any_element(),
                    person.into_any_element(),
                    div().children(due).into_any_element(),
                    priority.into_any_element(),
                ],
            ))
            .into_any_element()
    }
}

/// How many tasks a group has, beside its name.
fn amount(count: usize, page: &tokens::PageColors) -> Div {
    div()
        .flex_none()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(11.))
        .font_weight(FontWeight::NORMAL)
        .text_color(page.mu2)
        .child(count.to_string())
}

/// The box that picks a task.
fn issue_check(
    index: usize,
    id: IssueId,
    (number, title): (&str, &str),
    chosen: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    check_box(
        ("check", index),
        format!("check-{number}"),
        format!("Select {title}"),
        Toggled::from(chosen),
        page,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.list.choose(&[id], !chosen);
        cx.notify();
    }))
}

/// A row the mouse can drag onto another (`Main.dc.html:171`): the row under the pointer
/// draws the drop line, and the drop moves the dragged task above it.
fn draggable(
    row: Stateful<Div>,
    dragged: board::DraggedCard,
    takes: bool,
    (drag, over): (Option<IssueId>, Option<IssueId>),
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = dragged.id;
    let lifted = drag == Some(id);
    let line = over == Some(id) && drag.is_some() && !lifted;
    let moved = move |this: &mut Workspace,
                      event: &DragMoveEvent<board::DraggedCard>,
                      cx: &mut Context<Workspace>| {
        let inside = event.bounds.contains(&event.event.position);
        if inside && this.list.over != Some(id) {
            this.list.drag = Some(event.drag(cx).id);
            this.list.over = takes.then_some(id);
            cx.notify();
        } else if !inside && this.list.over == Some(id) {
            // Off this row onto no other (the head, empty space): no line left behind.
            this.list.over = None;
            cx.notify();
        }
    };
    let row = row
        .on_drag(dragged, |card, _, _, cx| cx.new(|_| card.clone()))
        .on_drag_move::<board::DraggedCard>(cx.listener(move |this, event, _, cx| {
            moved(this, event, cx);
        }))
        .on_drop::<board::DraggedCard>(cx.listener(move |this, card, window, cx| {
            this.drop_row(card, id, window, cx);
        }))
        .when(lifted, |row| row.opacity(0.4));
    // The drop line: the design's `inset 0 2px 0 #6366F1` over the row's top edge.
    row.when(line, |row| {
        row.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(2.))
                .bg(tokens::FOCUS_RING),
        )
    })
}

/// A row's cells in the table's columns: check box, task, status, description, assignees,
/// due date and priority, after the hairline and the grip; `extra` fills the columns after the
/// status, as [`Columns::extra`] lists them.
fn table_row(
    page: &tokens::PageColors,
    columns: Columns,
    extra: Vec<AnyElement>,
    cells: [AnyElement; 7],
) -> Vec<AnyElement> {
    let [check, task, status, description, people, due, priority] = cells;
    let mut row = vec![
        rule(page).into_any_element(),
        grip(page).into_any_element(),
        div().w(px(34.)).flex_none().child(check).into_any_element(),
        task,
        column(128.).child(status).into_any_element(),
    ];
    let mut extra = extra.into_iter();
    row.extend((columns.extra()).map(|(_, width)| {
        let cell = column(width).pr(px(12.)).children(extra.next());
        cell.into_any_element()
    }));
    row.extend(columns.description.then_some(description));
    row.extend([
        column(104.).child(people).into_any_element(),
        column(150.).child(due).into_any_element(),
        column(118.).pr(px(14.)).child(priority).into_any_element(),
    ]);
    row
}

/// The Project column: the project's dot and name.
fn project_cell(project: Option<Tag>, p: &theme::Palette) -> AnyElement {
    div()
        .min_w_0()
        .text_color(tokens::page(p.mode).tx3)
        .children(project.map(|tag| tag.chip(p)))
        .into_any_element()
}

/// A task's milestone or release in its picker's `cell`: the icon alone while it has none.
fn plan_cell(
    cell: Stateful<Div>,
    icon: Icon,
    name: Option<SharedString>,
    page: &tokens::PageColors,
) -> AnyElement {
    let ink = if name.is_some() { page.tx3 } else { page.b4 };
    cell.min_w(px(28.))
        .max_w_full()
        .px(px(6.))
        .ml(px(-6.))
        .gap(px(6.))
        .text_color(ink)
        .child(ui::icon(icon, 13., ink))
        .children(name.map(|name| div().min_w_0().truncate().child(name)))
        .into_any_element()
}

/// The Description column: one line, cut short (`Main.dc.html:183`).
fn described(text: Option<SharedString>, page: &tokens::PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .pr(px(16.))
        .truncate()
        .text_color(page.tx3)
        .children(text)
}

/// A row's due date, overdue in red and in words.
fn due_cell(
    index: usize,
    due: Option<(SharedString, bool)>,
    page: &tokens::PageColors,
) -> Option<Stateful<Div>> {
    let (text, late) = due?;
    Some(
        div()
            .id(("row-due", index))
            .role(Role::Label)
            .aria_label(if late {
                format!("Overdue, due {text}")
            } else {
                format!("Due {text}")
            })
            .whitespace_nowrap()
            .text_color(if late { page.late } else { page.tx3 })
            .child(text),
    )
}

/// The hairline above every row (`border-top: 1px solid var(--b1)`).
fn rule(page: &tokens::PageColors) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(1.))
        .bg(page.b1)
}

/// The first column's grip.
fn grip(page: &tokens::PageColors) -> Div {
    div().w(px(30.)).flex_none().flex().justify_center().child(
        svg()
            .path(Icon::Grip.path())
            .size(px(14.))
            .text_color(page.mu2),
    )
}

/// A fixed-width column of the table.
fn column(width: f32) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .min_w_0()
        .flex()
        .items_center()
}

/// None, some or all of `count` picked.
fn tri(picked: usize, count: usize) -> Toggled {
    match picked {
        0 => Toggled::False,
        n if n == count => Toggled::True,
        _ => Toggled::Mixed,
    }
}

/// The design's 16 px check box: ticked, partly ticked, or empty.
fn check_box(
    id: impl Into<ElementId>,
    selector: String,
    label: String,
    ticked: Toggled,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    tick_box(ticked, page)
        .id(id)
        .role(Role::CheckBox)
        .debug_selector(move || selector.clone())
        .aria_label(label)
        .aria_toggled(ticked)
        .clickable()
}

/// The 16 px box alone, for rows that carry the check role themselves (the Filter menu).
pub(super) fn tick_box(ticked: Toggled, page: &tokens::PageColors) -> Div {
    let on = ticked != Toggled::False;
    let mark = if ticked == Toggled::True {
        Icon::Tick
    } else {
        Icon::Dash
    };
    div()
        .flex_none()
        .size(px(16.))
        .rounded(px(5.))
        .border(px(1.5))
        .border_color(if on { page.pri } else { page.b4 })
        .bg(if on { page.pri } else { page.pri.opacity(0.) })
        .flex()
        .items_center()
        .justify_center()
        .when(on, |boxed| {
            boxed.child(svg().path(mark.path()).size(px(10.)).text_color(page.onpri))
        })
}

/// A group's chevron: down while open, turned left while folded.
fn fold_button(index: usize, open: bool, name: &str, page: &tokens::PageColors) -> Stateful<Div> {
    let label = if open {
        format!("Collapse {name}")
    } else {
        format!("Expand {name}")
    };
    let selector = format!("fold-{name}");
    let hov = page.hov;
    div()
        .id(("fold", index))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .aria_expanded(open)
        .flex_none()
        .size(px(22.))
        .ml(px(-4.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .hover(move |button| button.bg(hov))
        .child(crate::motion::fold(
            ("fold-turn", index),
            open,
            13.,
            page.tx2,
        ))
}

/// A status pill: a dot and the words (`Main.dc.html:182`).
fn pill(text: impl Into<SharedString>, fill: Rgba, ink: Rgba, dot: Rgba) -> Div {
    div()
        .flex_none()
        .h(px(24.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(div().flex_none().size(px(6.)).rounded_full().bg(dot))
        .child(text.into())
}

/// One of a group's people: 24 px, ringed in the card colour.
fn face(name: &SharedString, face: ui::Face, p: &theme::Palette) -> Div {
    ui::avatar_plain(name, Some(face), 24., p)
        .border_2()
        .border_color(tokens::page(p.mode).card)
}

/// A group's people, overlapping by 7 px (`Main.dc.html:186`).
fn stack(people: &[(SharedString, ui::Face)], p: &theme::Palette) -> Div {
    div().flex().items_center().children(
        people
            .iter()
            .enumerate()
            .map(|(at, (name, slot))| face(name, *slot, p).when(at > 0, |face| face.ml(px(-7.)))),
    )
}

/// An issue's assignee, or a dashed ring for nobody.
fn person(
    index: usize,
    assignee: Option<(SharedString, ui::Face)>,
    p: &theme::Palette,
) -> Stateful<Div> {
    match assignee {
        Some((name, slot)) => div()
            .id(("row-assignee", index))
            .role(Role::Image)
            .aria_label(format!("Assigned to {name}"))
            .child(ui::avatar(&name, Some(slot), 24., p)),
        None => div()
            .id(("row-unassigned", index))
            .role(Role::Image)
            .aria_label("No assignee")
            .size(px(24.))
            .rounded_full()
            .border_1()
            .border_dashed()
            .border_color(tokens::page(p.mode).b4),
    }
}

/// The priority's flag and name (`Main.dc.html:189`).
fn priority_text(id: impl Into<ElementId>, priority: Priority, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .whitespace_nowrap()
        .text_color(if priority == Priority::None {
            page.mu
        } else {
            page.tx2
        })
        .children(crate::components::priority::flag(id, priority, 14., p.mode))
        .child(priority_label(priority))
}

/// The Task column: the tree line inside a group, the ID and the title.
fn task_cell(
    number: &SharedString,
    title: SharedString,
    (done, archived): (bool, bool),
    branch: Option<bool>,
    p: &theme::Palette,
) -> Div {
    let page = tokens::page(p.mode);
    let line = page.b4;
    div()
        .relative()
        .flex_none()
        .min_w_0()
        .h_full()
        .pl(px(30.))
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .when_some(branch, |cell, last| {
            cell.child(
                div()
                    .absolute()
                    .left(px(8.))
                    .top_0()
                    .w(px(12.))
                    .h(relative(0.5))
                    .border_l_1()
                    .border_b_1()
                    .border_color(line)
                    .rounded_bl(px(7.)),
            )
            .when(!last, |cell| {
                cell.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .top(relative(0.5))
                        .bottom_0()
                        .border_l_1()
                        .border_color(line),
                )
            })
        })
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(11.))
                .text_color(page.mu)
                .child(number.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if done || archived { page.mu } else { page.tx })
                .child(title),
        )
        .when(archived, |cell| cell.child(planning::archived_tag(p)))
}

/// A column's name, read out as its header.
fn named(name: &'static str) -> Stateful<Div> {
    div()
        .id(name)
        .role(Role::ColumnHeader)
        .aria_label(name)
        .child(name)
}

/// The table's head: select all, then each column's name (`Main.dc.html:156-166`).
fn table_head(this: &Workspace, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let list = &this.list;
    let picked = list
        .shown
        .iter()
        .filter(|id| list.chosen.contains(id))
        .count();
    let ticked = tri(picked, list.shown.len());
    let columns = list.columns();
    let all = list.shown.clone();
    let check = check_box(
        "check-all",
        "check-all".to_owned(),
        "Select all tasks".to_owned(),
        ticked,
        &page,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        this.list.choose(&all, ticked != Toggled::True);
        cx.notify();
    }));
    div()
        .flex_none()
        .h(px(42.))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(page.b1)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
        .child(div().w(px(30.)).flex_none())
        .child(div().w(px(34.)).flex_none().child(check))
        .child(columns.task(div()).min_w_0().child(named("Task")))
        .child(column(128.).child(named("Status")))
        .children((columns.extra()).map(|(name, width)| column(width).child(named(name))))
        .when(columns.description, |head| {
            let cell = div().flex_1().min_w_0().truncate();
            head.child(cell.child(named("Description")))
        })
        .child(column(104.).child(named("Assignees")))
        .child(column(150.).child(named("Due date")))
        .child(column(118.).pr(px(14.)).child(named("Priority")))
}

/// A row's status, priority or assignee: a click opens that picker for the row's issue. Not a
/// Tab stop: from the keyboard, S, P and A do the same for the selected row.
fn cell(
    id: IssueId,
    number: &SharedString,
    name: &'static str,
    property: Property,
    value: &str,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = theme::palette(cx);
    let fill = (ElementId::from(name), number.clone());
    let number = number.clone();
    div()
        .id(name)
        .debug_selector(move || format!("{name}-{number}"))
        .role(Role::Button)
        .aria_label(format!("Change {name}, {value}"))
        .h(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .relative()
        .clickable()
        .on_click(cx.listener(move |this, _, window, cx| {
            // The row underneath would open the panel too.
            cx.stop_propagation();
            this.list.active = Some(id);
            this.open_picker_on(vec![id], property, window, cx);
        }))
        .child(ui::hover_fill(fill, 4., p.border.opacity(0.), p.border))
        .child(spots::spot(None))
}

/// The least height the board or the list keeps; a shorter window scrolls the page instead.
pub(super) const BODY_MIN: f32 = 340.;

/// The page itself: a header, then the board or the table.
pub(super) fn frame() -> Stateful<Div> {
    div()
        .id("main")
        .flex_1()
        // Lets the board scroll sideways inside the card instead of widening it.
        .min_w_0()
        .flex()
        .flex_col()
        .min_h_0()
        // Short windows: the header scrolls away and the board or list keeps its height.
        .overflow_y_scroll()
}

/// The width of the page beside the sidebar.
pub(super) fn page_width(this: &Workspace, window: &Window) -> f32 {
    crate::scale::design(window.viewport_size().width)
        - if this.folded() { 68. } else { this.width }
}

pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = theme::palette(cx);
    let card = frame();
    let project = this.selected.and_then(|id| {
        this.engine
            .model()
            .project(id)
            .map(|p| (p.id, p.key.clone()))
    });
    let Some((project, key)) = project else {
        return card
            .items_center()
            .justify_center()
            .child(no_project(&this.engine.model(), &p));
    };
    this.list.settle_drag(cx.has_active_drag());
    if this.layout == Layout::Board {
        let (engine, view) = (&this.engine, &this.view);
        this.list.refresh_for_board(engine, project, &key, view);
        this.board.refresh(engine, project, &key, view);
    } else {
        this.list.refresh(&this.engine, project, &key, &this.view);
    }
    this.list.width = page_width(this, window);
    this.ensure_search(window, cx);
    let bar = view_bar::render(this, cx);
    let header = project_header::render(this, project, bar, window, &p, cx);
    let filtered = !this.view.filter.is_empty() || this.view.period.is_some();
    let searched = !this.view.query.trim().is_empty();
    let list = &this.list;
    let count = list.entries.len();
    let has_target = list.target.is_some();
    let picked = list.chosen.len();
    let card = card.child(header).children(view_bar::naming(this));
    if this.layout == Layout::Board {
        return card
            .track_scroll(&this.board.page)
            .child(board::body(this, cx));
    }
    let bare = count == 0 && has_target && !searched && !filtered;
    let bare = bare.then(|| nothing_yet(&p, cx));
    card.when(count == 0 && has_target && (searched || filtered), |card| {
        let only_dates = this.view.filter.is_empty() && !searched;
        let text = match (searched, filtered, this.view.period) {
            (_, _, Some(period)) if only_dates => view_bar::nothing_text(period).into(),
            (true, true, _) => SharedString::from(hint("No tasks match this search and these filters. Clear the search, or press Shift+F to clear the filters.")),
            (true, false, _) => "No tasks match this search.".into(),
            (false, ..) => hint("No tasks match these filters. Press Shift+F to clear them.").into(),
        };
        card.child(
            div()
                .id("no-issues")
                .role(Role::Label)
                .aria_label(text.clone())
                .p_6()
                .text_color(p.text_muted)
                .child(text),
        )
    })
    .when(picked > 0, |card| card.child(bulk_bar(picked, Vec::new(), &p, cx)))
    .child(table(this, bare, &p, cx))
}

/// The list before its first task: what it is for, and the button that starts it.
fn nothing_yet(p: &theme::Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(p.mode);
    let text = "A task is one piece of work with somebody to do it and a day to have it done.";
    let press = |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        window.dispatch_action(Box::new(CreateIssue), cx);
    };
    let new = button("list-first", "Create the first task", &page, press, cx)
        .child(ui::icon(Icon::Plus, 14., page.tx3))
        .child("Create the first task");
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(nothing("No tasks yet", text, &page).pb(px(14.)))
        .child(new)
        .into_any_element()
}

/// The table's card: its head, then the rows, or `empty` in their place.
pub(super) fn table(
    this: &mut Workspace,
    empty: Option<AnyElement>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let head = div()
        .flex_none()
        .bg(tokens::page(p.mode).card)
        .child(table_head(this, p, cx));
    this.list.settle_stop();
    let least = this.list.columns().min();
    let scroll = this.list.scroll.clone();
    let rows = empty.unwrap_or_else(|| {
        gpui_kit::list(
            scroll,
            cx.processor(|this, index: usize, _, cx| {
                div()
                    .child(this.list.row(index, &this.engine, cx))
                    .into_any_element()
            }),
        )
        .size_full()
        .into_any_element()
    });
    let rows = div()
        .id("issue-list")
        .debug_selector(|| "issue-list".to_owned())
        .role(Role::List)
        .aria_label("Tasks")
        .flex_1()
        .min_h_0()
        .child(rows);
    let card = div()
        .flex_1()
        .min_h(px(BODY_MIN))
        .mx(px(28.))
        .mt(px(2.))
        .mb(px(32.))
        .flex()
        .flex_col()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .relative()
        .overflow_hidden();
    let columns = div()
        .min_w(px(least))
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(head)
        .child(rows);
    let across = div()
        .id("table-across")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_x_scroll()
        // The wheel goes down the rows, not sideways too.
        .restrict_scroll_to_axis();
    card.child(across.child(columns))
        .children(ui::corners(14., page.b1, p.surface))
}

/// What of a task its menu's words depend on.
#[derive(Clone, Copy, Default)]
struct Now {
    timed: bool,
    pinned: bool,
    archived: bool,
}

impl Workspace {
    fn menu_now(&self, id: IssueId) -> Now {
        let model = self.engine.model();
        Now {
            timed: model.running_timer().is_some_and(|on| on.issue == id),
            pinned: self.prefs.pinned(PinTarget::Issue(id)),
            archived: model.issue(id).is_some_and(|issue| issue.archived),
        }
    }
}

/// The issue menu, from a right-click or Shift+F10 on a row or card. Each item is the action
/// its key runs on the selected issue, so the menu shows that key too.
fn issue_menu(menu: PopupMenu, focus: FocusHandle, now: Now) -> PopupMenu {
    let timer = if now.timed {
        row(Icon::Stop, "Stop timer", ToggleTimer)
    } else {
        row(Icon::Play, "Start timer", ToggleTimer)
    };
    let pin = if now.pinned { "Unpin" } else { "Pin" };
    let end = if now.archived {
        row(Icon::Undo, "Restore", ArchiveIssue)
    } else {
        row(Icon::Trash, "Delete", ArchiveIssue).danger()
    };
    menu.action_context(focus)
        .item(row(Icon::StatusTodo, "Status…", PickStatus))
        .item(row(Icon::Bars, "Priority…", PickPriority))
        .item(row(Icon::User, "Assignee…", PickAssignee))
        .item(row(Icon::Tag, "Labels…", PickLabels))
        .separator()
        .item(row(Icon::Clock, "Start date…", PickStart))
        .item(row(Icon::Calendar, "Due date…", PickDue))
        .item(row(Icon::Sprint, "Sprint…", PickCycle))
        .item(row(Icon::Flag, "Milestone…", PickMilestone))
        .item(row(Icon::Release, "Release…", PickRelease))
        .separator()
        .item(timer)
        .item(row(Icon::PullOpen, "Copy branch name", CopyBranch))
        .item(row(Icon::Pin, pin, TogglePin))
        .separator()
        .item(end)
}

/// The issue menu on a row or card. A right-press first selects the issue with `select` and
/// focuses `focus`, so the menu acts on it.
pub(super) fn with_issue_menu(
    element: Stateful<Div>,
    id: IssueId,
    focus: &FocusHandle,
    select: fn(&mut Workspace, IssueId),
    cx: &mut Context<Workspace>,
) -> ContextMenu<Stateful<Div>> {
    let target = focus.clone();
    element
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| {
                select(this, id);
                target.focus(window, cx);
                cx.notify();
            }),
        )
        .context_menu({
            let focus = focus.clone();
            let workspace = cx.weak_entity();
            move |menu, _, cx| {
                let now = workspace.read_with(cx, |this, _| this.menu_now(id));
                issue_menu(menu, focus.clone(), now.unwrap_or_default())
            }
        })
}

impl Workspace {
    /// The bulk bar's Mark done and Move to In review: every picked task goes to its project's
    /// status for it, with Undo, and the picks clear once that is written (`Main.dc.html:150-151`).
    /// Focus goes back to the page, as the bar goes away.
    fn bulk_move(&mut self, to: BulkMove, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.list.chosen.clone();
        let targets: Vec<(IssueId, WorkflowStateId)> = {
            let model = self.engine.model();
            let mut by_project: HashMap<ProjectId, Option<WorkflowStateId>> = HashMap::new();
            picked
                .iter()
                .filter_map(|&id| {
                    let issue = model.issue(id)?;
                    let target = *by_project
                        .entry(issue.project)
                        .or_insert_with(|| move_target(&model, issue.project, to));
                    Some((id, target?))
                })
                .collect()
        };
        if targets.is_empty() {
            return self.show_toast("This project has no status to move them to.", cx);
        }
        let ops: Vec<_> = targets
            .into_iter()
            .filter_map(|(id, state)| self.pick_op(id, Value::State(state)))
            .collect();
        let moved = ops.len();
        if moved == 0 {
            self.clear_chosen(window, cx);
            return self.show_toast(
                match to {
                    BulkMove::Done => "They are already done.",
                    BulkMove::Review => "They are already in review.",
                },
                cx,
            );
        }
        // Nothing written (offline and full, or refused) keeps the picks; `edit` says why.
        if let Some(step) = self.edit(ops, cx) {
            let noun = if moved == 1 { "task" } else { "tasks" };
            let did = match to {
                BulkMove::Done => "marked done",
                BulkMove::Review => "moved to In review",
            };
            self.clear_chosen(window, cx);
            self.show_undo(format!("{moved} {noun} {did}."), step, cx);
        }
    }

    pub(super) fn clear_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list.chosen.clear();
        self.page_focus().focus(window, cx);
        cx.notify();
    }
}

/// The status a bulk move (or Home's done box) puts `project`'s issues in; `None` when the
/// project has none.
pub(super) fn move_target(
    model: &client::Model,
    project: ProjectId,
    to: BulkMove,
) -> Option<WorkflowStateId> {
    let mut states: Vec<_> = model
        .states()
        .filter(|state| state.project == project)
        .collect();
    states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    let named: Vec<_> = states
        .iter()
        .map(|state| (state.id, state.category, state.name.as_str()))
        .collect();
    bulk_target(&named, to)
}

/// One of the bulk bar's buttons, outlined on `pri`.
pub(super) fn bulk_action(
    id: &'static str,
    label: &'static str,
    page: &tokens::PageColors,
) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .accessibility_label(label)
        .flex_none()
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(tokens::BULK_EDGE)
        .bg(transparent_black())
        .text_color(page.onpri)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .child(ui::words(label))
}

/// The bulk bar over the list while tasks are picked: how many, Mark done, Move to In review,
/// the page's `more` and Clear, on `pri` (`Main.dc.html:147-154`).
pub(super) fn bulk_bar(
    count: usize,
    more: Vec<AnyElement>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let noun = if count == 1 { "task" } else { "tasks" };
    div()
        .id("bulk-bar")
        .role(Role::Toolbar)
        .aria_label("Bulk actions")
        .mx(px(28.))
        .mb(px(10.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .py(px(8.))
        .pr(px(8.))
        .pl(px(14.))
        .rounded(px(12.))
        .bg(page.pri)
        .text_color(page.onpri)
        .text_size(px(13.))
        .child({
            let text = format!("{count} {noun} selected");
            div()
                .id("chosen")
                .role(Role::Status)
                .aria_label(text.clone())
                .aria_description("S, P or A changes them all. Esc clears.")
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        })
        .child(div().flex_1())
        .child(bulk_action("bulk-done", "Mark done", &page).on_click(
            cx.listener(|this, _, window, cx| this.bulk_move(BulkMove::Done, window, cx)),
        ))
        .child(
            bulk_action("bulk-review", "Move to In review", &page).on_click(
                cx.listener(|this, _, window, cx| this.bulk_move(BulkMove::Review, window, cx)),
            ),
        )
        .children(more)
        .child(
            Button::new("bulk-clear")
                .debug_selector(|| "bulk-clear".to_owned())
                .accessibility_label("Clear selection, Esc")
                .flex_none()
                .size(px(30.))
                .px_0()
                .border_0()
                .rounded(px(8.))
                .bg(transparent_black())
                .child(ui::icon(Icon::X, 14., page.onpri))
                .on_click(cx.listener(|this, _, window, cx| this.clear_chosen(window, cx))),
        )
}

impl Workspace {
    /// A row dragged onto another lands just above it and joins its group (`Main.dc.html:402`,
    /// `moveTo`): its status, priority, assignee or milestone becomes the group's. Within a
    /// status the drop also sets its place, when the list keeps the manual order or it changes
    /// status. Undo puts it back.
    fn drop_row(
        &mut self,
        card: &board::DraggedCard,
        before: IssueId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list.drag = None;
        self.list.over = None;
        cx.notify();
        let id = card.id;
        if id == before {
            return;
        }
        // My tasks keeps its own order: the drop only joins the group.
        if self.showing(Kind::MyIssues) {
            if let Some(group) = self.list.group_of(before) {
                self.put_in(&[id], group, cx);
                self.list.focus_row(id, window, cx);
            }
            return;
        }
        let Some(ops) = self.row_drop_ops(id, before) else {
            return;
        };
        if ops.is_empty() {
            return;
        }
        if let Some(step) = self.edit(ops, cx) {
            self.list.active = Some(id);
            self.show_undo(format!("{} moved.", card.number), step, cx);
            if let Some(focus) = self.list.rows.get(&id) {
                focus.focus(window, cx);
            }
        }
    }

    /// The writes that put `id` just above `before`, in `before`'s group.
    fn row_drop_ops(&self, id: IssueId, before: IssueId) -> Option<Vec<Op>> {
        let model = self.engine.model();
        let moving = model.issue(id)?;
        let target = model.issue(before)?;
        let live = !moving.archived && !target.archived;
        if !live || moving.project != target.project || Some(moving.project) != self.selected {
            return None;
        }
        let group = group_key(&self.view, target);
        let state = match group {
            GroupKey::State(state) => state,
            _ => moving.state,
        };
        let mut ops = Vec::new();
        // Sort keys are per status: a place is written only beside a row of the same status,
        // for the manual order or a new status.
        let placed =
            target.state == state && (self.view.order == Order::Manual || state != moving.state);
        if placed {
            let mut column: Vec<_> = model
                .issues()
                .filter(|issue| issue.state == state && !issue.archived)
                .map(|issue| (issue.id, &issue.sort_key))
                .collect();
            column.sort_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(&b.0)));
            let slot = column.iter().position(|(at, _)| *at == before)?;
            if let Some(sort_key) = domain::place(&column, id, slot) {
                ops.push(Op::MoveIssue {
                    id,
                    state,
                    sort_key,
                });
            }
        }
        let new_status = state != moving.state && ops.is_empty();
        drop(model);
        if new_status {
            // No key between its new neighbours: it joins the status at the bottom.
            ops.extend(self.pick_op(id, Value::State(state)));
        }
        let value = match group {
            GroupKey::Priority(priority) => Some(Value::Priority(priority)),
            GroupKey::Assignee(user) => Some(Value::Assignee(user)),
            GroupKey::Milestone(milestone) => Some(Value::Milestone(milestone)),
            GroupKey::Release(release) => Some(Value::Release(release)),
            GroupKey::State(_)
            | GroupKey::All
            | GroupKey::Stage(_)
            | GroupKey::Due(_)
            | GroupKey::Project(_)
            | GroupKey::Finished => None,
        };
        ops.extend(value.and_then(|value| self.pick_op(id, value)));
        Some(ops)
    }
}

/// The page without a project: the way to a first one, or to the sidebar's.
fn no_project(model: &client::Model, p: &theme::Palette) -> Div {
    let page = div().text_color(p.text_muted);
    // Until this user's own row is here, nothing says whether there are projects.
    let Some(actor) = model.actor(None) else {
        return page.child("Loading your workspace…");
    };
    if model.projects().any(|project| !project.archived) {
        return page.child("Pick a project in the sidebar to see its tasks.");
    }
    if !can_create_project(&actor) {
        return page.child("No projects yet. Ask an admin to add you to one.");
    }
    let title = "Create your first project";
    page.max_w(px(380.))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(8.))
        .child(
            div()
                .id("first-project-title")
                .role(Role::Heading)
                .aria_label(title)
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(title),
        )
        .child("A project holds its tasks, timeline, sprints, documents and budget in one place.")
        .child(
            ui::sheet_button("first-project", "Create project", true, p)
                .child(ui::words("Create project"))
                .mt(px(8.))
                .tooltip(hint("Create project, Ctrl+Shift+N"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateProject), cx)),
        )
}
