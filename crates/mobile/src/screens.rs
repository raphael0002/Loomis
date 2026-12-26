//! What each screen shows, read from the local copy of the workspace.
use std::collections::HashMap;

use client::{Hit, Model};
use domain::{
    Action, DAY_TARGET_MINUTES, Day, DueGroup as Due, FocusRange, IssueId, MembershipStatus,
    ProjectId, REACTIONS, StatusCategory, Target, UserId, WorkflowStateId, can, can_create_project,
    can_track_time, health, home_counts, leaf_progress, progress_percent, progress_step,
    shown_health, week_hours, week_start,
};
use protocol::{IssueRow, LabelRow, NotificationKind, ProjectRow, StateRow};

use crate::message::{
    Column, Comment, ComposeData, ComposeProject, DueGroup, Entry, Event, HomeData, InboxData,
    InboxItem, InboxKind, Label, Options, Person, Progress, ProjectCard, ProjectData, ProjectRef,
    ProjectsData, ReactionCount, Screen, SearchHits, State, Task, TaskData, TaskGroup, TasksData,
    TimeData, TimeDay, Timer, Week,
};

/// How many finished tasks a list shows.
const DONE_SHOWN: usize = 30;
/// Faces on a project's card.
const FACES: usize = 5;
const HITS: usize = 30;

/// The model with what every screen looks up, worked out once per round of drawing.
pub(crate) struct View<'a> {
    model: &'a Model,
    pub(crate) today: Day,
    states: HashMap<WorkflowStateId, &'a StateRow>,
    slots: HashMap<UserId, usize>,
    /// Each parent's sub-tasks, finished and counted.
    subtasks: HashMap<IssueId, (u32, u32)>,
    timing: Option<IssueId>,
}

impl<'a> View<'a> {
    pub(crate) fn new(model: &'a Model) -> Self {
        let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
        // UUIDv7 ids sort in the order people joined, so a colour never changes hands.
        let mut users: Vec<_> = model.members().map(|member| member.user).collect();
        users.sort_unstable();
        let mut subtasks: HashMap<IssueId, (u32, u32)> = HashMap::new();
        for issue in model.issues().filter(|issue| !issue.archived) {
            if let (Some(parent), Some(state)) = (issue.parent, states.get(&issue.state)) {
                let (done, counted) = progress_step(state.category);
                let sums = subtasks.entry(parent).or_default();
                *sums = (sums.0 + done, sums.1 + counted);
            }
        }
        Self {
            model,
            today: today(model),
            states,
            slots: users.into_iter().zip(0..).collect(),
            subtasks,
            timing: model.running_timer().map(|entry| entry.issue),
        }
    }

    pub(crate) fn screen(&self, screen: Screen) -> Event {
        match screen {
            Screen::Home => Event::Home(Box::new(self.home())),
            Screen::Tasks => Event::Tasks(self.tasks()),
            Screen::Projects => Event::Projects(self.projects()),
            Screen::Project { id } => self
                .project(id)
                .map_or(Event::Gone { screen }, Event::Project),
            Screen::Task { id } => self
                .task_data(id)
                .map_or(Event::Gone { screen }, |data| Event::Task(Box::new(data))),
            Screen::Inbox => Event::Inbox(self.inbox()),
            Screen::Time => Event::Time(self.time()),
            Screen::Compose => Event::Compose(self.compose()),
        }
    }

    pub(crate) fn person(&self, user: UserId) -> Option<Person> {
        let member = self.model.member(user)?;
        Some(Person {
            id: user,
            name: member.name.clone(),
            slot: self.slots.get(&user).copied().unwrap_or(0),
        })
    }

    /// Whether this person may do `action` in `project`, on a task of `assignee`'s if one is
    /// named. An archived project takes no changes.
    pub(crate) fn may(&self, project: ProjectId, assignee: Option<UserId>, action: Action) -> bool {
        let (Some(row), Some(actor)) =
            (self.model.project(project), self.model.actor(Some(project)))
        else {
            return false;
        };
        let target = Target {
            visibility: row.visibility,
            assignee,
        };
        !row.archived && can(&actor, action, &target)
    }

    pub(crate) fn tracks(&self) -> bool {
        self.model.actor(None).is_some_and(|me| can_track_time(&me))
    }

    /// `project`'s statuses in board order.
    pub(crate) fn board(&self, project: ProjectId) -> Vec<&'a StateRow> {
        let mut states: Vec<_> = self
            .states
            .values()
            .copied()
            .filter(|state| state.project == project)
            .collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        states
    }

    /// The tasks in `state`, in board order.
    pub(crate) fn column(&self, state: WorkflowStateId) -> Vec<&'a IssueRow> {
        let mut tasks: Vec<_> = self
            .model
            .issues()
            .filter(|issue| issue.state == state && !issue.archived && !issue.triage)
            .collect();
        tasks.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        tasks
    }

    fn task(&self, issue: &IssueRow) -> Option<Task> {
        let project = self.model.project(issue.project)?;
        let state = self.states.get(&issue.state)?;
        let can_edit = self.may(issue.project, issue.assignee, Action::EditIssue);
        let (done, total) = self.subtasks.get(&issue.id).copied().unwrap_or_default();
        Some(Task {
            id: issue.id,
            key: issue_key(project, issue),
            title: issue.title.clone(),
            project: project_ref(project),
            state: state_of(state),
            priority: issue.priority,
            assignee: issue.assignee.and_then(|user| self.person(user)),
            labels: issue
                .labels
                .iter()
                .filter_map(|id| self.model.label(*id))
                .map(label)
                .collect(),
            due: issue.due,
            due_group: due_group(issue.due, self.today),
            estimate: issue.estimate,
            subtasks: progress(done, total),
            can_edit,
            can_track: can_edit && self.tracks(),
            timing: self.timing == Some(issue.id),
        })
    }

    fn known(&self, id: IssueId) -> Option<Task> {
        self.task(self.model.issue(id)?)
    }

    fn category(&self, issue: &IssueRow) -> Option<StatusCategory> {
        self.states.get(&issue.state).map(|state| state.category)
    }

    /// This person's open tasks: soonest due first, undated ones last.
    fn open(&self) -> Vec<&'a IssueRow> {
        let mut tasks: Vec<_> = self
            .model
            .mine()
            .filter(|issue| !issue.triage && !self.finished(issue))
            .collect();
        tasks.sort_by_key(|issue| (issue.due.is_none(), issue.due, issue.id));
        tasks
    }

    fn finished(&self, issue: &IssueRow) -> bool {
        self.category(issue).is_none_or(|category| {
            matches!(category, StatusCategory::Done | StatusCategory::Canceled)
        })
    }

    fn timer(&self) -> Option<Timer> {
        let entry = self.model.running_timer()?;
        let issue = self.model.issue(entry.issue)?;
        Some(Timer {
            entry: entry.id,
            task: issue.id,
            key: issue_key(self.model.project(issue.project)?, issue),
            title: issue.title.clone(),
            started_ms: entry.started_ms,
        })
    }

    fn week(&self) -> Week {
        let entries: Vec<_> = self
            .model
            .my_entries()
            .map(|entry| (entry.day, entry.minutes, entry.billable))
            .collect();
        let week = week_hours(&entries, self.today);
        Week {
            monday: week.monday,
            days: week.days,
            total: week.total,
            billable: week.billable,
            today: week.today,
            day_target: DAY_TARGET_MINUTES,
        }
    }

    fn home(&self) -> HomeData {
        let mine: Vec<_> = self
            .model
            .mine()
            .filter_map(|issue| Some((self.category(issue)?, issue.due)))
            .collect();
        let counts = home_counts(&mine, self.today);
        let me = self.model.member(self.model.me());
        let name = me.map_or("", |me| me.name.as_str());
        HomeData {
            today: self.today,
            name: name.split_whitespace().next().unwrap_or(name).to_owned(),
            open: counts.open,
            soon: counts.soon,
            overdue: counts.overdue,
            focus: self
                .open()
                .into_iter()
                .filter(|issue| FocusRange::Week.holds(issue.due, self.today))
                .filter_map(|issue| self.task(issue))
                .collect(),
            timer: self.timer(),
            week: self.week(),
            projects: self.cards(),
            can_track: self.tracks(),
        }
    }

    fn tasks(&self) -> TasksData {
        let open = self.open();
        let groups = Due::ALL
            .into_iter()
            .map(|group| TaskGroup {
                group: due(group),
                tasks: open
                    .iter()
                    .filter(|issue| Due::of(issue.due, self.today) == group)
                    .filter_map(|issue| self.task(issue))
                    .collect(),
            })
            .filter(|group| !group.tasks.is_empty())
            .collect();
        let mut done: Vec<_> = self
            .model
            .mine()
            .filter(|issue| self.category(issue) == Some(StatusCategory::Done))
            .collect();
        done.sort_by_key(|issue| std::cmp::Reverse(issue.id));
        TasksData {
            today: self.today,
            groups,
            done: done
                .into_iter()
                .take(DONE_SHOWN)
                .filter_map(|issue| self.task(issue))
                .collect(),
            timer: self.timer(),
        }
    }

    fn cards(&self) -> Vec<ProjectCard> {
        let mut projects: Vec<_> = self.model.projects().filter(|p| !p.archived).collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        projects.into_iter().map(|row| self.card(row)).collect()
    }

    fn card(&self, row: &ProjectRow) -> ProjectCard {
        let issues: Vec<_> = self
            .model
            .issues()
            .filter(|issue| issue.project == row.id && !issue.archived && !issue.triage)
            .filter_map(|issue| Some((issue.id, issue.parent, self.category(issue)?)))
            .collect();
        let (done, total) = leaf_progress(&issues);
        let worked_out = health(row.start, row.target, self.today, done, total);
        let mut team: Vec<_> = self
            .model
            .members()
            .filter(|member| member.status == MembershipStatus::Active)
            .filter(|member| self.model.project_role(row.id, member.user).is_some())
            .map(|member| member.user)
            .collect();
        team.sort_unstable();
        ProjectCard {
            project: project_ref(row),
            progress: progress(done, total),
            health: shown_health(row.health, worked_out),
            target: row.target,
            people: team.len(),
            team: team
                .into_iter()
                .take(FACES)
                .filter_map(|user| self.person(user))
                .collect(),
        }
    }

    fn projects(&self) -> ProjectsData {
        ProjectsData {
            projects: self.cards(),
            can_create: self
                .model
                .actor(None)
                .is_some_and(|me| can_create_project(&me)),
        }
    }

    fn project(&self, id: ProjectId) -> Option<ProjectData> {
        let row = self.model.project(id)?;
        Some(ProjectData {
            today: self.today,
            card: self.card(row),
            columns: self
                .board(id)
                .into_iter()
                .map(|state| Column {
                    state: state_of(state),
                    tasks: self
                        .column(state.id)
                        .into_iter()
                        .filter_map(|issue| self.task(issue))
                        .collect(),
                })
                .collect(),
            can_create_task: self.may(id, None, Action::CreateIssue),
        })
    }

    fn options(&self, project: ProjectId) -> Options {
        let mut people: Vec<_> = self
            .model
            .project(project)
            .into_iter()
            .flat_map(|row| self.model.readers(row))
            .filter_map(|member| self.person(member.user))
            .collect();
        people.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        Options {
            states: self.board(project).into_iter().map(state_of).collect(),
            labels: self.model.labels(project).into_iter().map(label).collect(),
            people,
        }
    }

    fn task_data(&self, id: IssueId) -> Option<TaskData> {
        let issue = self.model.issue(id)?;
        let history = self.model.history(id);
        Some(TaskData {
            today: self.today,
            task: self.task(issue)?,
            description: issue.description_md.clone(),
            start: issue.start,
            archived: issue.archived,
            parent: issue.parent.and_then(|parent| self.known(parent)),
            subtasks: self
                .model
                .sub_issues(id)
                .into_iter()
                .filter(|issue| !issue.archived)
                .filter_map(|issue| self.task(issue))
                .collect(),
            blocked_by: self
                .model
                .blockers(id)
                .into_iter()
                .filter_map(|blocker| self.known(blocker))
                .collect(),
            logged_minutes: issue.logged_minutes,
            options: self.options(issue.project),
            comments: self.comments(id),
            comments_loaded: history.is_some(),
            older_comments: history.is_some_and(client::History::has_older),
            can_comment: self.may(issue.project, issue.assignee, Action::Comment),
        })
    }

    fn comments(&self, issue: IssueId) -> Vec<Comment> {
        let mut reactions = self.model.reactions_on(issue);
        self.model
            .comments(issue)
            .into_iter()
            .map(|comment| {
                let mut counts = reactions.remove(&comment.id).unwrap_or_default();
                counts.sort_by_key(|(reaction, ..)| {
                    REACTIONS.iter().position(|known| known == reaction)
                });
                Comment {
                    id: comment.id,
                    author: self.person(comment.author),
                    parent: comment.parent,
                    body: comment.body_md.clone(),
                    created_ms: comment.created_ms,
                    edited: comment.edited,
                    deleted: comment.archived,
                    reactions: counts
                        .into_iter()
                        .map(|(reaction, count, mine)| ReactionCount {
                            reaction,
                            emoji: reaction.emoji().to_owned(),
                            count,
                            mine,
                        })
                        .collect(),
                }
            })
            .collect()
    }

    fn inbox(&self) -> InboxData {
        InboxData {
            items: self
                .model
                .inbox()
                .into_iter()
                .filter_map(|row| {
                    Some(InboxItem {
                        id: row.id,
                        kind: match row.kind {
                            NotificationKind::Mention => InboxKind::Mention,
                            NotificationKind::Assigned => InboxKind::Assigned,
                            NotificationKind::Unknown => return None,
                        },
                        actor: row.actor.and_then(|user| self.person(user)),
                        task: self.known(row.issue)?,
                        created_ms: row.created_ms,
                        read: row.read,
                    })
                })
                .collect(),
            unread: self.model.unread(),
        }
    }

    fn time(&self) -> TimeData {
        let since = week_start(self.today).plus(-7);
        let mut rows: Vec<_> = self
            .model
            .my_entries()
            .filter(|entry| entry.day >= since)
            .collect();
        rows.sort_by_key(|entry| std::cmp::Reverse((entry.day, entry.id)));
        let mut days: Vec<TimeDay> = Vec::new();
        for row in rows {
            let Some(issue) = self.model.issue(row.issue) else {
                continue;
            };
            let Some(project) = self.model.project(row.project) else {
                continue;
            };
            let entry = Entry {
                id: row.id,
                task: row.issue,
                key: issue_key(project, issue),
                title: issue.title.clone(),
                color: project.color.clone(),
                minutes: row.minutes.into(),
                note: row.note.clone(),
                billable: row.billable,
                locked: self.model.week_locked(row.day),
            };
            match days.last_mut().filter(|day| day.day == row.day) {
                Some(day) => {
                    day.minutes += entry.minutes;
                    day.entries.push(entry);
                }
                None => days.push(TimeDay {
                    day: row.day,
                    minutes: entry.minutes,
                    entries: vec![entry],
                }),
            }
        }
        TimeData {
            today: self.today,
            timer: self.timer(),
            week: self.week(),
            days,
            can_track: self.tracks(),
        }
    }

    fn compose(&self) -> ComposeData {
        let mut projects: Vec<_> = self
            .model
            .projects()
            .filter(|row| self.may(row.id, None, Action::CreateIssue))
            .collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        ComposeData {
            today: self.today,
            projects: projects
                .into_iter()
                .map(|row| ComposeProject {
                    project: project_ref(row),
                    options: self.options(row.id),
                })
                .collect(),
        }
    }

    pub(crate) fn search(&self, query: &str) -> SearchHits {
        let mut hits = SearchHits {
            projects: Vec::new(),
            tasks: Vec::new(),
        };
        for hit in self.model.search(query, HITS) {
            match hit {
                Hit::Project(id) => hits
                    .projects
                    .extend(self.model.project(id).map(project_ref)),
                Hit::Issue(id) => hits.tasks.extend(self.known(id)),
                // Saved views come with their own screen.
                Hit::View(_) => {}
            }
        }
        hits
    }
}

/// The day it is on the workspace's clock, as everyone in it counts days.
fn today(model: &Model) -> Day {
    let now = client::now_ms();
    let local = jiff::Timestamp::from_millisecond(now)
        .and_then(|at| at.in_tz(model.time_zone()))
        .ok()
        .and_then(|at| {
            Day::from_ymd(
                at.year().into(),
                u32::try_from(at.month()).ok()?,
                u32::try_from(at.day()).ok()?,
            )
        });
    local.unwrap_or_else(|| Day::from_ms(now))
}

fn issue_key(project: &ProjectRow, issue: &IssueRow) -> String {
    match issue.number {
        0 => project.key.clone(),
        number => format!("{}-{number}", project.key),
    }
}

fn project_ref(row: &ProjectRow) -> ProjectRef {
    ProjectRef {
        id: row.id,
        key: row.key.clone(),
        name: row.name.clone(),
        color: row.color.clone(),
    }
}

fn state_of(row: &StateRow) -> State {
    State {
        id: row.id,
        name: row.name.clone(),
        category: row.category,
    }
}

fn label(row: &LabelRow) -> Label {
    Label {
        id: row.id,
        name: row.name.clone(),
        color: row.color.clone(),
    }
}

fn progress(done: u32, total: u32) -> Progress {
    Progress {
        done,
        total,
        percent: progress_percent(done, total),
    }
}

fn due_group(day: Option<Day>, today: Day) -> DueGroup {
    due(Due::of(day, today))
}

fn due(group: Due) -> DueGroup {
    match group {
        Due::Overdue => DueGroup::Overdue,
        Due::Today => DueGroup::Today,
        Due::Week => DueGroup::Week,
        Due::Later => DueGroup::Later,
        Due::Undated => DueGroup::Undated,
    }
}
