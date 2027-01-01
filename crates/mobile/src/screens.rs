//! What each screen shows, read from the local copy of the workspace.
use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap},
};

use client::{Hit, Model, Unread};
use domain::{
    Action, AttachmentId, ChannelId, Day, DueGroup as Due, FileKind, Health, IssueId,
    MembershipStatus, MilestoneKind, ProjectId, REACTIONS, REVIEW_STATE, StatusCategory, Target,
    UserId, WorkflowStateId, can, can_change_file, can_create_project, can_delete_comment,
    can_edit_comment, can_track_time, due_as, has_copies, health, leaf_progress, opens_outside,
    progress_percent, progress_step, shown_health, urgency,
};
use protocol::{AttachmentRow, IssueRow, LabelRow, MessageRow, ProjectRow, StateRow};

use crate::{
    message::{
        Column, Comment, ComposeData, ComposeProject, DueGroup, Event, File, Label, Looking,
        Options, Person, Progress, ProjectCard, ProjectData, ProjectRef, ProjectsData,
        ReactionCount, Screen, SearchHits, Showing, Stage, StageState, State, Task, TaskChanged,
        TaskData, TaskFile, TaskGroup, TasksData,
    },
    rich::Texts,
};

mod calls;
mod channel;
mod chat;
mod documents;
mod extras;
mod github;
pub(crate) mod home;
mod insights;
mod listing;
mod money;
mod plans;
mod project;
mod reports;
mod schedule;
mod setup;
mod sprints;
mod storage;
mod subscriptions;
mod team;
mod time;
mod triage;
mod voice;

pub(crate) use extras::enough;
pub(crate) use setup::{known_hook, may_set_currency, may_set_own_week};
pub(crate) use sprints::sprint_name;

/// How many finished tasks a list shows.
const DONE_SHOWN: usize = 30;
/// Faces on a project's card.
const FACES: usize = 5;
const HITS: usize = 30;

/// The columns of a board of tasks from several projects, and whether each is the one for reviews.
const STAGES: [(&str, StatusCategory, bool); 5] = [
    ("Backlog", StatusCategory::Backlog, false),
    ("To do", StatusCategory::Todo, false),
    ("In progress", StatusCategory::InProgress, false),
    (REVIEW_STATE, StatusCategory::InProgress, true),
    ("Done", StatusCategory::Done, false),
];

/// The model with what every screen looks up, worked out once per round of drawing.
pub(crate) struct View<'a> {
    pub(crate) model: &'a Model,
    pub(crate) today: Day,
    /// Minutes since midnight.
    minute: u16,
    states: HashMap<WorkflowStateId, &'a StateRow>,
    slots: HashMap<UserId, usize>,
    /// Each parent's sub-tasks, finished and counted.
    subtasks: HashMap<IssueId, (u32, u32)>,
    timing: Option<IssueId>,
    /// Every project's tasks, archived ones too, gone over once for all that asks by project.
    issues: OnceCell<HashMap<ProjectId, Vec<&'a IssueRow>>>,
    unread: OnceCell<HashMap<ChannelId, Unread>>,
    last: OnceCell<HashMap<ChannelId, &'a MessageRow>>,
    /// Who has which `@handle`.
    handles: OnceCell<HashMap<String, UserId>>,
    pub(crate) texts: Texts,
    pub(crate) showings: HashMap<ProjectId, Showing>,
    pub(crate) lookings: HashMap<ProjectId, Looking>,
}

pub(crate) use documents::passes;
pub(crate) use storage::storage_rules;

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
        let (today, minute) = model.day_and_minute();
        Self {
            model,
            today,
            minute,
            states,
            slots: users.into_iter().zip(0..).collect(),
            subtasks,
            timing: model.running_timer().map(|entry| entry.issue),
            issues: OnceCell::new(),
            unread: OnceCell::new(),
            last: OnceCell::new(),
            handles: OnceCell::new(),
            texts: Texts::default(),
            showings: HashMap::new(),
            lookings: HashMap::new(),
        }
    }

    pub(crate) fn screen(&self, screen: Screen) -> Event {
        match screen {
            Screen::Home => Event::Home(Box::new(self.home())),
            Screen::Tasks => Event::Tasks(self.tasks()),
            Screen::Projects => Event::Projects(self.projects()),
            Screen::Project { id, .. } => self
                .project(id)
                .map_or(Event::Gone { screen }, Event::Project),
            Screen::Task { id } => self
                .task_data(id)
                .map_or(Event::Gone { screen }, |data| Event::Task(Box::new(data))),
            Screen::List { id } => self.list(id).map_or(Event::Gone { screen }, Event::List),
            Screen::Timeline { id } => self
                .timeline(id)
                .map_or(Event::Gone { screen }, Event::Timeline),
            Screen::Plans { id } => self.plans(id).map_or(Event::Gone { screen }, Event::Plans),
            Screen::Documents { id } => self
                .documents(id)
                .map_or(Event::Gone { screen }, Event::Documents),
            Screen::Sprints { id, order } => self
                .sprints(id, order)
                .map_or(Event::Gone { screen }, Event::Sprints),
            Screen::GitHub { id } => self
                .github(id)
                .map_or(Event::Gone { screen }, Event::GitHub),
            Screen::TaskGit { id } => self
                .task_git(id)
                .map_or(Event::Gone { screen }, Event::TaskGit),
            Screen::Schedule { id } => self
                .schedule(id)
                .map_or(Event::Gone { screen }, Event::Schedule),
            Screen::Triage { id } => self
                .triage(id)
                .map_or(Event::Gone { screen }, Event::Triage),
            Screen::People => Event::People(self.everyone()),
            Screen::Member { user } => self
                .member_data(user)
                .map_or(Event::Gone { screen }, |data| Event::Member(Box::new(data))),
            Screen::Roles => Event::Roles(self.roles()),
            Screen::Profile => self
                .profile()
                .map_or(Event::Gone { screen }, Event::Profile),
            Screen::Workspace => self.workspace().map_or(Event::Gone { screen }, |data| {
                Event::Workspace(Box::new(data))
            }),
            Screen::Security => self
                .security()
                .map_or(Event::Gone { screen }, Event::Security),
            Screen::Connections => self
                .connections()
                .map_or(Event::Gone { screen }, Event::Connections),
            Screen::Settings { id } => self.settings(id).map_or(Event::Gone { screen }, |data| {
                Event::Settings(Box::new(data))
            }),
            Screen::Inbox => Event::Inbox(self.inbox()),
            Screen::Chats => Event::Chats(self.chats()),
            Screen::Chat { channel, thread } => self
                .chat_data(channel, thread)
                .map_or(Event::Gone { screen }, |data| Event::Chat(Box::new(data))),
            Screen::Channel { id } => self.channel(id).map_or(Event::Gone { screen }, |data| {
                Event::Channel(Box::new(data))
            }),
            Screen::Decisions => Event::Decisions(self.decisions()),
            Screen::Pins { channel } => self
                .pins(channel)
                .map_or(Event::Gone { screen }, Event::Kept),
            Screen::Saved => Event::Kept(self.saved()),
            Screen::Calls => Event::Calls(self.calls()),
            Screen::Voice { channel } => self
                .voice(channel)
                .map_or(Event::Gone { screen }, |data| Event::Voice(Box::new(data))),
            Screen::Person { user, channel } => self
                .person_data(user, channel)
                .map_or(Event::Gone { screen }, |data| Event::Person(Box::new(data))),
            Screen::Reports => Event::Reports(self.reports()),
            Screen::Insights { project, weeks } => self
                .insights(project, weeks)
                .map_or(Event::Gone { screen }, |data| {
                    Event::Insights(Box::new(data))
                }),
            Screen::Budget { id } => self
                .budget(id)
                .map_or(Event::Gone { screen }, |data| Event::Budget(Box::new(data))),
            Screen::Subscriptions { id } => self
                .subscriptions(id)
                .map_or(Event::Gone { screen }, |data| {
                    Event::Subscriptions(Box::new(data))
                }),
            Screen::Rates => self
                .hour_rates()
                .map_or(Event::Gone { screen }, Event::Rates),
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
            picture: member.picture,
            presence: self.model.presence(user),
        })
    }

    /// `project`'s tasks in no order, archived ones and those in triage too.
    fn all_issues(&self, project: ProjectId) -> &[&'a IssueRow] {
        let issues = self.issues.get_or_init(|| {
            let mut issues: HashMap<ProjectId, Vec<&IssueRow>> = HashMap::new();
            for issue in self.model.issues() {
                issues.entry(issue.project).or_default().push(issue);
            }
            issues
        });
        issues.get(&project).map_or(&[], Vec::as_slice)
    }

    /// Those of them that boards and figures show.
    fn issues(&self, project: ProjectId) -> impl Iterator<Item = &'a IssueRow> {
        let issues = self.all_issues(project).iter().copied();
        issues.filter(|issue| !issue.archived && !issue.triage)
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

    /// Whether this person may rename `file`, move it to the trash or bring it back.
    pub(crate) fn may_change(&self, file: &AttachmentRow) -> bool {
        let project = self.model.project(file.project).filter(|row| !row.archived);
        let (Some(row), Some(actor)) = (project, self.model.actor(Some(file.project))) else {
            return false;
        };
        let task = file.issue.and_then(|id| self.model.issue(id));
        let target = Target {
            visibility: row.visibility,
            assignee: task.and_then(|task| task.assignee),
        };
        can_change_file(&actor, file.issue.is_some(), file.uploader, &target)
    }

    fn task_files(&self, files: Vec<&AttachmentRow>) -> Vec<TaskFile> {
        files.into_iter().map(|row| self.task_file(row)).collect()
    }

    fn task_file(&self, row: &AttachmentRow) -> TaskFile {
        TaskFile {
            file: file(row.id, &row.name, row.size, &row.mime),
            by: self.person(row.uploader),
            created_ms: row.created_ms,
            can_change: self.may_change(row),
        }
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
        let project = self.states.get(&state).map(|state| state.project);
        let mut tasks: Vec<_> = project
            .into_iter()
            .flat_map(|project| self.issues(project))
            .filter(|issue| issue.state == state)
            .collect();
        tasks.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        tasks
    }

    /// Late from the minute it was due, when it was due at one.
    fn due_group(&self, issue: &IssueRow) -> Due {
        Due::of(self.due_now(issue), self.today)
    }

    fn due_now(&self, issue: &IssueRow) -> Option<Day> {
        due_as(issue.due, issue.due_minute, (self.today, self.minute))
    }

    pub(crate) fn task(&self, issue: &IssueRow) -> Option<Task> {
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
            pressing: urgency(issue.priority, self.finished(issue), issue.due, self.today)
                .is_some_and(|urgency| urgency.pressing),
            assignee: issue.assignee.and_then(|user| self.person(user)),
            labels: issue
                .labels
                .iter()
                .filter_map(|id| self.model.label(*id))
                .map(label)
                .collect(),
            due: issue.due,
            due_minute: issue.due_minute,
            due_group: due(self.due_group(issue)),
            estimate: issue.estimate,
            subtasks: progress(done, total),
            can_edit,
            can_plan: can_edit && self.may(issue.project, None, Action::PlanTimeline),
            can_track: can_edit && self.tracks(),
            timing: self.timing == Some(issue.id),
        })
    }

    fn known(&self, id: IssueId) -> Option<Task> {
        self.task(self.model.issue(id)?)
    }

    fn known_all(&self, ids: Vec<IssueId>) -> Vec<Task> {
        ids.into_iter().filter_map(|id| self.known(id)).collect()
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
        tasks.sort_by_key(|issue| {
            (
                issue.due.is_none(),
                issue.due,
                issue.due_minute.unwrap_or(u16::MAX),
                issue.id,
            )
        });
        tasks
    }

    fn finished(&self, issue: &IssueRow) -> bool {
        self.category(issue).is_none_or(|category| {
            matches!(category, StatusCategory::Done | StatusCategory::Canceled)
        })
    }

    fn tasks(&self) -> TasksData {
        let open = self.open();
        let groups = Due::ALL
            .into_iter()
            .map(|group| TaskGroup {
                group: due(group),
                tasks: open
                    .iter()
                    .filter(|issue| self.due_group(issue) == group)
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
        done.truncate(DONE_SHOWN);
        let projects = open
            .iter()
            .chain(&done)
            .map(|issue| issue.project)
            .collect();
        TasksData {
            today: self.today,
            groups,
            done: done
                .into_iter()
                .filter_map(|issue| self.task(issue))
                .collect(),
            stages: self.stages(&projects),
            timer: self.timer(),
        }
    }

    /// What the statuses of `projects` are in any project. One that none of them has is left out.
    fn stages(&self, projects: &BTreeSet<ProjectId>) -> Vec<Stage> {
        let states: Vec<_> = projects.iter().flat_map(|id| self.board(*id)).collect();
        STAGES
            .into_iter()
            .map(|(name, category, reviews)| Stage {
                name: name.to_owned(),
                category,
                states: states
                    .iter()
                    .filter(|row| row.category == category)
                    .filter(|row| {
                        category != StatusCategory::InProgress
                            || (row.name == REVIEW_STATE) == reviews
                    })
                    .map(|row| StageState {
                        project: row.project,
                        state: state_of(row),
                    })
                    .collect(),
            })
            .filter(|stage| !stage.states.is_empty())
            .collect()
    }

    /// The open projects in the order every list has them.
    fn live(&self) -> Vec<&'a ProjectRow> {
        let mut projects: Vec<_> = self.model.projects().filter(|p| !p.archived).collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        projects
    }

    /// How far a project is, and how it does.
    fn state_of_play(&self, row: &ProjectRow) -> (Progress, Option<Health>) {
        let issues: Vec<_> = self
            .issues(row.id)
            .filter_map(|issue| Some((issue.id, issue.parent, self.category(issue)?)))
            .collect();
        let (done, total) = leaf_progress(&issues);
        let worked_out = health(row.start, row.target, self.today, done, total);
        (progress(done, total), shown_health(row.health, worked_out))
    }

    fn card(&self, row: &ProjectRow) -> ProjectCard {
        let (progress, health) = self.state_of_play(row);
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
            progress,
            health,
            target: row.target,
            people: team.len(),
            budget: self.opens_budget(row.id),
            subscriptions: self.opens_subscriptions(row.id),
            team: team
                .into_iter()
                .take(FACES)
                .filter_map(|user| self.person(user))
                .collect(),
        }
    }

    fn projects(&self) -> ProjectsData {
        ProjectsData {
            projects: self.live().into_iter().map(|row| self.card(row)).collect(),
            can_create: self
                .model
                .actor(None)
                .is_some_and(|me| can_create_project(&me)),
            archived: self.restorable(),
        }
    }

    fn project(&self, id: ProjectId) -> Option<ProjectData> {
        let row = self.model.project(id)?;
        let showing = self.showing(id);
        let within = self.within(id, &showing);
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
                        .filter(|issue| within(issue.id) && self.shows(&showing, issue))
                        .filter_map(|issue| self.task(issue))
                        .collect(),
                })
                .collect(),
            standing: self.standing(row),
            can_create_task: self.may(id, None, Action::CreateIssue),
            showing,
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
            milestones: self.plan_refs(project, MilestoneKind::Goal),
            releases: self.plan_refs(project, MilestoneKind::Release),
            sprints: self.sprint_refs(project),
            can_label: self.may(project, None, Action::CreateIssue),
            can_plan: self.may(project, None, Action::PlanTimeline),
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
            milestone: self.named_plan(issue.milestone),
            release: self.named_plan(issue.release),
            archived: issue.archived,
            triage: issue.triage,
            parent: issue.parent.and_then(|parent| self.known(parent)),
            subtasks: self
                .model
                .sub_issues(id)
                .into_iter()
                .filter(|issue| !issue.archived)
                .filter_map(|issue| self.task(issue))
                .collect(),
            blocked_by: self.known_all(self.model.blockers(id)),
            blocking: self.known_all(self.model.blocking(id)),
            logged_minutes: issue.logged_minutes,
            kind: issue.issue_type,
            sprint: issue
                .cycle
                .and_then(|id| self.model.cycle(id))
                .map(|cycle| self.sprint_ref(cycle)),
            options: self.options(issue.project),
            files: self.task_files(self.model.attachments(id)),
            trashed: self.task_files(self.model.trashed(issue.project, Some(id))),
            going: Vec::new(),
            comments: self.comments(issue),
            comments_loaded: history.is_some(),
            news: history.is_some() && !self.model.unread_about(id).is_empty(),
            older_comments: history.is_some_and(client::History::has_older),
            changes: history.map_or_else(Vec::new, |history| self.changes(history)),
            older_changes: history.is_some_and(|history| !history.complete),
            can_comment: self.may(issue.project, issue.assignee, Action::Comment),
        })
    }

    fn changes(&self, history: &client::History) -> Vec<TaskChanged> {
        let mut changes: Vec<_> = (history.activity.iter())
            .filter_map(|row| {
                let who = row.actor.and_then(|user| self.person(user));
                Some(TaskChanged {
                    name: match (&who, row.actor) {
                        (Some(who), _) => who.name.clone(),
                        (None, Some(_)) => "Former member".to_owned(),
                        (None, None) => "An integration".to_owned(),
                    },
                    who,
                    did: self.model.told(row, self.today)?,
                    at_ms: row.at_ms,
                })
            })
            .collect();
        changes.reverse();
        changes
    }

    fn comments(&self, issue: &IssueRow) -> Vec<Comment> {
        let mut reactions = self.model.reactions_on(issue.id);
        let me = self.model.actor(None);
        let me = me.filter(|_| self.may(issue.project, issue.assignee, Action::Comment));
        self.model
            .comments(issue.id)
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
                    can_edit: (me.as_ref()).is_some_and(|me| can_edit_comment(me, comment.author)),
                    can_delete: (me.as_ref())
                        .is_some_and(|me| can_delete_comment(me, comment.author)),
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

    fn compose(&self) -> ComposeData {
        ComposeData {
            today: self.today,
            projects: self
                .live()
                .into_iter()
                .filter(|row| self.may(row.id, None, Action::CreateIssue))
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
            people: self.found_people(query),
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

fn file(id: AttachmentId, name: &str, size: u64, mime: &str) -> File {
    let kind = FileKind::of_type(mime);
    File {
        id,
        name: name.to_owned(),
        size,
        kind,
        pictured: kind == FileKind::Picture || has_copies(kind, mime),
        opens: opens_outside(name, &[]),
        voice: None,
    }
}

fn progress(done: u32, total: u32) -> Progress {
    Progress {
        done,
        total,
        percent: progress_percent(done, total),
    }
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
