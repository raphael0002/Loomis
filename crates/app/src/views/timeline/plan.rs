//! What the Timeline shows: tasks in groups, one line each, with the links between them, the ones
//! their dates break and how far each task can slip. The rules are `domain::Schedule`'s.
use std::collections::{HashMap, HashSet};

use domain::{
    Action, Day, IssueId, Link, LinkRule, MilestoneId, PlanItem, Planned, ProjectId, Schedule,
    Span, StatusCategory, Target, UserId, WorkflowStateId, can, unfinished,
};
use protocol::{IssueRow, MilestoneRow};

use super::super::{planning::MONTHS, view_bar::matches_query};

/// Unfinished work never shows more than this.
const NEARLY_DONE: u32 = 95;

/// The Filter and Display menus' switches.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Show {
    OnlyMine,
    HideDone,
    Links,
    Critical,
    FirstPlan,
    SkipDaysOff,
}

/// A group is a milestone, or the tasks in none.
pub(super) type GroupKey = Option<MilestoneId>;

pub(super) struct Group {
    pub(super) key: GroupKey,
    pub(super) name: String,
    pub(super) open: bool,
    /// From its first day to its last, once anything in it has dates.
    pub(super) span: Option<Span>,
    pub(super) days: i32,
    pub(super) percent: u32,
}

/// One task or milestone.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent fact of a line"
)]
pub(super) struct Item {
    #[expect(clippy::struct_field_names, reason = "what the line stands for")]
    pub(super) item: PlanItem,
    /// "WEB-101"; empty for a milestone.
    pub(super) key: String,
    pub(super) title: String,
    pub(super) span: Span,
    /// False for a task with no dates: its bar is a dashed place on today.
    pub(super) dated: bool,
    /// Working days it takes.
    pub(super) days: i32,
    pub(super) percent: u32,
    pub(super) done: bool,
    pub(super) locked: bool,
    pub(super) conflict: bool,
    /// Working days it can slip; only while the critical path shows.
    pub(super) spare: Option<i32>,
    /// Sub-task depth.
    pub(super) depth: usize,
    pub(super) people: Vec<UserId>,
    pub(super) color: Option<String>,
    /// The first dates it was given, and how many working days later it now ends.
    pub(super) first: Option<Span>,
    pub(super) late: i32,
}

impl Item {
    pub(super) const fn is_milestone(&self) -> bool {
        matches!(self.item, PlanItem::Milestone(_))
    }

    pub(super) fn critical(&self) -> bool {
        self.spare == Some(0) && !self.done && !self.is_milestone()
    }

    /// Its line's name for screen readers.
    pub(super) fn label(&self) -> String {
        let name = if self.key.is_empty() {
            self.title.clone()
        } else {
            format!("{} {}", self.key, self.title)
        };
        let dates = match (self.dated, self.is_milestone()) {
            (false, _) => "no dates".to_owned(),
            (true, true) => short(self.span.start),
            (true, false) => format!("{} to {}", short(self.span.start), short(self.span.end)),
        };
        let conflict = if self.conflict {
            ", dates break a link"
        } else {
            ""
        };
        let locked = if self.locked { ", dates locked" } else { "" };
        format!("{name}, {dates}{conflict}{locked}")
    }
}

pub(super) enum Line {
    Group(Group),
    Item(Box<Item>),
}

/// A link whose two ends both have a line.
pub(super) struct Joined {
    pub(super) link: Link<PlanItem>,
    pub(super) broken: bool,
    pub(super) critical: bool,
}

/// Dates that break a link: what is wrong, and the move that puts it right.
pub(super) struct Conflict {
    pub(super) link: Link<PlanItem>,
    pub(super) why: String,
    pub(super) fix: String,
}

pub(super) struct Plan {
    pub(super) lines: Vec<Line>,
    /// Each item's line.
    pub(super) at: HashMap<PlanItem, usize>,
    pub(super) links: Vec<Joined>,
    pub(super) conflicts: Vec<Conflict>,
    /// The first and last day anything shown takes.
    pub(super) reach: Option<Span>,
}

/// What to show, and how.
pub(super) struct Query<'a> {
    pub(super) project: ProjectId,
    pub(super) show: &'a HashSet<Show>,
    pub(super) closed: &'a HashSet<GroupKey>,
    /// Trimmed and in lower case.
    pub(super) text: &'a str,
    /// Only tasks someone in it works on; empty for all.
    pub(super) who: &'a [UserId],
    /// Where a drag would put things.
    pub(super) moved: &'a [(PlanItem, Span)],
    pub(super) today: Day,
}

struct Section {
    key: GroupKey,
    name: String,
    items: Vec<Item>,
}

impl Plan {
    pub(super) fn new(model: &client::Model, query: &Query<'_>) -> Self {
        let mut schedule = model.schedule(query.project, query.show.contains(&Show::SkipDaysOff));
        for (item, span) in query.moved {
            if let Some(task) = schedule.tasks.iter_mut().find(|task| task.id == *item) {
                task.span = *span;
            }
        }
        let planned: HashMap<PlanItem, &Planned<PlanItem>> =
            schedule.tasks.iter().map(|task| (task.id, task)).collect();
        let broken: HashSet<(PlanItem, PlanItem)> = schedule
            .links
            .iter()
            .filter(|link| {
                planned
                    .get(&link.before)
                    .zip(planned.get(&link.after))
                    .is_some_and(|(before, after)| schedule.calendar.broken(link, before, after))
            })
            .map(|link| (link.before, link.after))
            .collect();
        let spare = query.show.contains(&Show::Critical);
        let maker = Maker {
            model,
            query,
            schedule: &schedule,
            conflicts: broken.iter().map(|(_, after)| *after).collect(),
            spare: spare.then(|| schedule.spare_days()),
            planned,
        };
        let mut plan = Self {
            lines: Vec::new(),
            at: HashMap::new(),
            links: Vec::new(),
            conflicts: Vec::new(),
            reach: None,
        };
        for section in maker.sections() {
            plan.push(section, &schedule, query.closed);
        }
        for link in &schedule.links {
            let is_broken = broken.contains(&(link.before, link.after));
            if is_broken {
                plan.conflicts.extend(conflict(model, &schedule, *link));
            }
            let (Some(before), Some(after)) = (plan.item(link.before), plan.item(link.after))
            else {
                continue;
            };
            let critical = before.critical() && after.critical() && !is_broken;
            plan.links.push(Joined {
                link: *link,
                broken: is_broken,
                critical,
            });
        }
        plan
    }

    pub(super) fn item(&self, item: PlanItem) -> Option<&Item> {
        match self.lines.get(*self.at.get(&item)?)? {
            Line::Item(item) => Some(item),
            Line::Group(_) => None,
        }
    }

    pub(super) fn items(&self) -> impl Iterator<Item = &Item> {
        self.lines.iter().filter_map(|line| match line {
            Line::Item(item) => Some(&**item),
            Line::Group(_) => None,
        })
    }

    /// Adds one group and, while it is open, its items.
    fn push(
        &mut self,
        section: Section,
        schedule: &Schedule<PlanItem>,
        closed: &HashSet<GroupKey>,
    ) {
        let Section { key, name, items } = section;
        if items.is_empty() {
            return;
        }
        let dated = || items.iter().filter(|item| item.dated);
        let span = dated()
            .map(|item| item.span.start)
            .min()
            .zip(dated().map(|item| item.span.end).max())
            .map(|(start, end)| Span { start, end });
        let (mut done, mut all) = (0_i64, 0_i64);
        for item in items.iter().filter(|item| !item.is_milestone()) {
            let days = i64::from(item.span.days());
            done += days * i64::from(item.percent);
            all += days;
        }
        let percent = (2 * done + all).checked_div(2 * all).unwrap_or(0);
        if let Some(span) = span {
            let reach = self.reach.get_or_insert(span);
            reach.start = reach.start.min(span.start);
            reach.end = reach.end.max(span.end);
        }
        let open = !closed.contains(&key);
        self.lines.push(Line::Group(Group {
            key,
            name,
            open,
            span,
            days: span.map_or(0, |span| schedule.calendar.length(span)),
            percent: u32::try_from(percent).unwrap_or(0),
        }));
        if open {
            for item in items {
                self.at.insert(item.item, self.lines.len());
                self.lines.push(Line::Item(Box::new(item)));
            }
        }
    }
}

/// Makes the project's items.
struct Maker<'a> {
    model: &'a client::Model,
    query: &'a Query<'a>,
    schedule: &'a Schedule<PlanItem>,
    planned: HashMap<PlanItem, &'a Planned<PlanItem>>,
    conflicts: HashSet<PlanItem>,
    spare: Option<HashMap<PlanItem, i32>>,
}

impl Maker<'_> {
    /// The project's groups: its milestones that hold tasks, then the tasks in none. A milestone
    /// without tasks shows its date at the end of the group before it.
    fn sections(&self) -> Vec<Section> {
        let project = self.query.project;
        let states: HashMap<WorkflowStateId, StatusCategory> =
            self.model.states().map(|s| (s.id, s.category)).collect();
        let issues: Vec<&IssueRow> = self
            .model
            .issues()
            .filter(|issue| {
                issue.project == project
                    && !issue.archived
                    && !issue.triage
                    && states.get(&issue.state) != Some(&StatusCategory::Canceled)
            })
            .collect();
        let prefix = self
            .model
            .project(project)
            .map_or("", |row| row.key.as_str());
        let done = |issue: &IssueRow| {
            states
                .get(&issue.state)
                .is_some_and(|category| !unfinished(*category))
        };
        let mut parts: HashMap<IssueId, Vec<&IssueRow>> = HashMap::new();
        for issue in &issues {
            if let Some(parent) = issue.parent {
                parts.entry(parent).or_default().push(issue);
            }
        }
        let keys: Vec<_> = issues
            .iter()
            .map(|issue| (issue.id, issue.parent, order(issue)))
            .collect();
        let milestones: Vec<&MilestoneRow> = self
            .model
            .milestones(project)
            .into_iter()
            .filter(|milestone| !milestone.archived)
            .collect();
        let mut grouped: HashMap<GroupKey, Vec<Item>> = HashMap::new();
        let mut group = None;
        for (at, depth) in outline(&keys) {
            let issue = issues[at];
            if depth == 0 {
                group = issue
                    .milestone
                    .filter(|id| milestones.iter().any(|milestone| milestone.id == *id));
            }
            // Undated sub-tasks are steps of their task: they count in its progress and its sheet.
            if depth > 0 && issue.start.is_none() && issue.due.is_none() {
                continue;
            }
            let parts = parts.get(&issue.id).map_or(&[][..], Vec::as_slice);
            let finished = parts.iter().filter(|part| done(part)).count();
            let percent = if done(issue) {
                100
            } else {
                let share = (finished * 100).checked_div(parts.len()).unwrap_or(0);
                u32::try_from(share).unwrap_or(0).min(NEARLY_DONE)
            };
            let item = Item {
                key: format!("{prefix}-{}", issue.number),
                percent,
                done: done(issue),
                depth,
                ..self.task(issue, parts)
            };
            if self.shows(issue, &item, prefix) {
                grouped.entry(group).or_default().push(item);
            }
        }
        self.by_milestone(&milestones, grouped)
    }

    fn by_milestone(
        &self,
        milestones: &[&MilestoneRow],
        mut grouped: HashMap<GroupKey, Vec<Item>>,
    ) -> Vec<Section> {
        let mut sections: Vec<Section> = Vec::new();
        let mut waiting: Vec<Item> = Vec::new();
        for milestone in milestones {
            let key = Some(milestone.id);
            let mut date = self.date_of(milestone);
            if let Some(mut items) = grouped.remove(&key) {
                items.append(&mut waiting);
                items.extend(date);
                sections.push(Section {
                    key,
                    name: milestone.name.clone(),
                    items,
                });
            } else if let Some(last) = sections.last_mut() {
                last.items.extend(date.take());
            } else {
                waiting.extend(date);
            }
        }
        let mut items = grouped.remove(&None).unwrap_or_default();
        items.append(&mut waiting);
        sections.push(Section {
            key: None,
            name: "No milestone".to_owned(),
            items,
        });
        sections
    }

    fn shows(&self, issue: &IssueRow, item: &Item, prefix: &str) -> bool {
        let show = self.query.show;
        (!show.contains(&Show::HideDone) || !item.done)
            && (!show.contains(&Show::OnlyMine) || item.people.contains(&self.model.me()))
            && (self.query.who.is_empty()
                || item.people.iter().any(|user| self.query.who.contains(user)))
            && matches_query(self.query.text, prefix, issue)
    }

    fn task(&self, issue: &IssueRow, parts: &[&IssueRow]) -> Item {
        let mut people: Vec<UserId> = Vec::new();
        for user in std::iter::once(issue.assignee)
            .chain(parts.iter().map(|part| part.assignee))
            .flatten()
        {
            if !people.contains(&user) {
                people.push(user);
            }
        }
        let first = Span::planned(issue.first_start, issue.first_due);
        let made = self.item(PlanItem::Issue(issue.id), issue.title.clone());
        Item {
            locked: issue.dates_locked,
            people,
            color: issue.color.clone(),
            late: first.filter(|_| made.dated).map_or(0, |first| {
                self.schedule.calendar.between(first.end, made.span.end)
            }),
            first,
            ..made
        }
    }

    /// A milestone's diamond, once it has a date.
    fn date_of(&self, milestone: &MilestoneRow) -> Option<Item> {
        let named = milestone.name.to_lowercase().contains(self.query.text);
        (milestone.target.is_some() && named).then(|| Item {
            locked: milestone.dates_locked,
            ..self.item(PlanItem::Milestone(milestone.id), milestone.name.clone())
        })
    }

    fn item(&self, item: PlanItem, title: String) -> Item {
        let today = Span {
            start: self.query.today,
            end: self.query.today,
        };
        // A task without dates being dragged shows where it would go.
        let dragged = self.query.moved.iter().find(|(moved, _)| *moved == item);
        let planned = self.planned.get(&item).map(|task| task.span);
        let span = planned.or_else(|| dragged.map(|(_, span)| *span));
        Item {
            item,
            key: String::new(),
            title,
            dated: span.is_some(),
            span: span.unwrap_or(today),
            days: span.map_or(0, |span| self.schedule.calendar.length(span)),
            percent: 0,
            done: false,
            locked: false,
            conflict: self.conflicts.contains(&item),
            spare: self
                .spare
                .as_ref()
                .and_then(|spare| spare.get(&item).copied()),
            depth: 0,
            people: Vec::new(),
            color: None,
            first: None,
            late: 0,
        }
    }
}

/// Whether this person may move and link the project's tasks.
pub(super) fn may_plan(model: &client::Model, project: ProjectId) -> bool {
    model
        .actor(Some(project))
        .zip(model.project(project))
        .is_some_and(|(actor, row)| {
            let target = Target {
                visibility: row.visibility,
                assignee: None,
            };
            !row.archived && can(&actor, Action::PlanTimeline, &target)
        })
}

/// Where a task stands among its siblings: by the first dates it was given, so moving a bar never
/// moves its line, then by number; tasks without dates come last.
fn order(issue: &IssueRow) -> (bool, Option<Day>, u32) {
    let first = issue
        .first_start
        .or(issue.first_due)
        .or(issue.start)
        .or(issue.due);
    (first.is_none(), first, issue.number)
}

/// Indices of `items` (id, parent, order key) in outline order with their depth: each issue
/// right after its parent, siblings by key. An issue whose parent is not listed is a root; one
/// caught in a parent loop is listed last, at the top level.
pub(super) fn outline<K: Ord>(items: &[(IssueId, Option<IssueId>, K)]) -> Vec<(usize, usize)> {
    let ids: HashSet<IssueId> = items.iter().map(|item| item.0).collect();
    let mut children: HashMap<Option<IssueId>, Vec<usize>> = HashMap::new();
    for (at, (_, parent, _)) in items.iter().enumerate() {
        let parent = parent.filter(|parent| ids.contains(parent));
        children.entry(parent).or_default().push(at);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| items[*a].2.cmp(&items[*b].2));
    }
    let mut out = Vec::with_capacity(items.len());
    let mut seen = vec![false; items.len()];
    let mut stack: Vec<(usize, usize)> = children.get(&None).map_or_else(Vec::new, |roots| {
        roots.iter().rev().map(|at| (*at, 0)).collect()
    });
    while let Some((at, depth)) = stack.pop() {
        if std::mem::replace(&mut seen[at], true) {
            continue;
        }
        out.push((at, depth));
        if let Some(kids) = children.get(&Some(items[at].0)) {
            stack.extend(kids.iter().rev().map(|kid| (*kid, depth + 1)));
        }
    }
    let mut loose: Vec<usize> = (0..items.len()).filter(|at| !seen[*at]).collect();
    loose.sort_by(|a, b| items[*a].2.cmp(&items[*b].2));
    out.extend(loose.into_iter().map(|at| (at, 0)));
    out
}

/// "Dec 8": the year is in the months over the chart.
pub(super) fn short(day: Day) -> String {
    let (_, month, date) = day.ymd();
    let month = usize::try_from(month.saturating_sub(1)).unwrap_or(0);
    format!("{} {date}", MONTHS[month.min(MONTHS.len() - 1)])
}

/// "1 day", "3 days".
pub(super) fn count(n: i32, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// "Beta release starts after Accessibility pass finishes".
pub(super) fn sentence(rule: LinkRule, before: &str, after: &str) -> String {
    let does = if rule.to_start() {
        "starts"
    } else {
        "finishes"
    };
    let when = if rule.from_finish() {
        "finishes"
    } else {
        "starts"
    };
    format!("{after} {does} after {before} {when}")
}

/// A task's or milestone's name.
pub(super) fn title(model: &client::Model, item: PlanItem) -> Option<String> {
    match item {
        PlanItem::Issue(id) => model.issue(id).map(|issue| issue.title.clone()),
        PlanItem::Milestone(id) => model.milestone(id).map(|milestone| milestone.name.clone()),
    }
}

/// Why `link` is broken and the move that would keep it; `None` while it holds.
pub(super) fn conflict(
    model: &client::Model,
    schedule: &Schedule<PlanItem>,
    link: Link<PlanItem>,
) -> Option<Conflict> {
    let (_, to) = schedule.fix(&link)?;
    let (before, after) = (schedule.task(link.before)?, schedule.task(link.after)?);
    let (first, then) = (title(model, link.before)?, title(model, link.after)?);
    let held = if after.milestone {
        format!("{then} is {}", short(after.span.start))
    } else if link.rule.to_start() {
        format!("{then} starts {}", short(after.span.start))
    } else {
        format!("{then} finishes {}", short(after.span.end))
    };
    let waits = if link.rule.from_finish() {
        format!("{first} finishes {}", short(before.span.end))
    } else {
        format!("{first} starts {}", short(before.span.start))
    };
    Some(Conflict {
        link,
        why: format!("{held}, but {waits}."),
        fix: format!("Move {then} to {}", short(to.start)),
    })
}
