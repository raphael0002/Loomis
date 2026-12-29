//! What the Timesheet shows of one week, read from the model.
use std::collections::{BTreeSet, HashMap};

use client::now_ms;
use domain::{
    Approval, Currency, Day, IssueId, Money, ProjectId, Rate, SheetRow, TimeEntryId, UserId,
    WeekHours, Work, bill_rate, billable_value, can_approve_week, elapsed_minutes, timesheet,
    week_hours, week_start,
};
use gpui_kit::gpui::Rgba;
use protocol::{TimeEntryRow, TimeSource, WeekApprovalRow};

use crate::ui;
use crate::views::{
    Workspace,
    planning::{issue_key, minute_of_day, today},
    project_header::avatar_slots,
    timeline::task_colour,
};

/// Where a row stands: rows already on the grid keep their place, others follow by project name,
/// then number.
type Place = (usize, usize, u32, IssueId);

/// One issue's row.
pub(super) struct Task {
    pub(super) issue: IssueId,
    pub(super) title: String,
    /// "WEB-101 · Website".
    pub(super) detail: String,
    pub(super) colour: String,
    pub(super) row: SheetRow<Place>,
}

/// A project's part of the week.
pub(super) struct Share {
    pub(super) name: String,
    pub(super) colour: String,
    pub(super) minutes: u32,
    /// Those minutes, Monday to Sunday.
    pub(super) days: [u32; 7],
    pub(super) billable: u32,
    /// What its billable time is worth, for finance members; none when nothing is.
    pub(super) value: Option<String>,
}

/// What the week's billable time is worth, for finance members.
pub(super) struct Value {
    pub(super) currency: Currency,
    pub(super) minor: i64,
    /// The bill rates in force on the billable entries.
    rates: BTreeSet<i64>,
    /// Billable minutes no bill rate covers.
    unrated: u32,
}

impl Value {
    /// "$85", when all the billable time has one rate.
    pub(super) fn per_hour(&self) -> Option<String> {
        let rate = self.rates.first().filter(|_| self.rates.len() == 1)?;
        let rate = Money::new(*rate, self.currency);
        let whole = Money::new(0, self.currency).to_string().contains('.');
        Some(if whole && rate.minor() % 100 != 0 {
            rate.to_string()
        } else {
            rate.short()
        })
    }

    pub(super) fn rate_text(&self) -> String {
        match self.per_hour() {
            _ if self.unrated > 0 => {
                format!("{} without a rate", domain::total_text(self.unrated))
            }
            Some(rate) => format!("{rate} an hour"),
            None if self.rates.is_empty() => String::new(),
            None => "At each project's rate".to_owned(),
        }
    }
}

/// An entry on the calendar.
#[derive(Clone)]
pub(super) struct Block {
    pub(super) id: TimeEntryId,
    pub(super) issue: IssueId,
    pub(super) title: String,
    pub(super) project: String,
    /// "WEB-101 · Website".
    pub(super) detail: String,
    /// The task's, as on the Timeline.
    pub(super) colour: Rgba,
    /// 0 for Monday.
    pub(super) day: usize,
    /// Minutes after midnight; none when nobody said when the work began.
    pub(super) start: Option<u16>,
    /// So far, for the timer still running.
    pub(super) minutes: u16,
    pub(super) billable: bool,
    pub(super) note: String,
    /// Logged by a timer, and one that still runs.
    pub(super) timed: bool,
    pub(super) running: bool,
}

/// Someone else's week, for an admin.
pub(super) struct Person {
    pub(super) user: UserId,
    pub(super) name: String,
    pub(super) slot: Option<ui::Face>,
    pub(super) monday: Day,
    pub(super) status: Option<Approval>,
    /// All its time, while it waits.
    pub(super) minutes: Option<u32>,
}

pub(super) struct Sheet {
    pub(super) monday: Day,
    pub(super) today: Day,
    pub(super) tasks: Vec<Task>,
    pub(super) week: WeekHours,
    /// Minutes logged the week before.
    pub(super) last: u32,
    /// Largest first.
    pub(super) projects: Vec<Share>,
    pub(super) money: Option<Value>,
    /// By day, then start.
    pub(super) blocks: Vec<Block>,
    /// Whose week it is, and their avatar's colours.
    pub(super) me: (String, ui::Face),
    pub(super) approval: Option<Approval>,
    pub(super) decided_by: Option<String>,
    /// Whether this person decides anyone's week, and those weeks.
    pub(super) approver: bool,
    pub(super) people: Vec<Person>,
}

impl Sheet {
    pub(super) fn day(&self, at: usize) -> Day {
        day_at(self.monday, at)
    }

    pub(super) fn this_week(&self) -> bool {
        self.monday >= week_start(self.today)
    }

    pub(super) fn locked(&self) -> bool {
        self.approval.is_some_and(Approval::locks)
    }

    /// Weeks waiting for a decision.
    pub(super) fn waiting(&self) -> usize {
        self.people
            .iter()
            .filter(|person| person.status.is_some_and(Approval::waits))
            .count()
    }
}

/// The day `at` places after `monday`.
pub(super) fn day_at(monday: Day, at: usize) -> Day {
    monday.plus(i32::try_from(at).unwrap_or(0))
}

/// `day`'s place in the week from `monday`, 0 for Monday; `None` outside it.
pub(super) fn place_in(monday: Day, day: Day) -> Option<usize> {
    usize::try_from(day.days() - monday.days())
        .ok()
        .filter(|at| *at < 7)
}

impl Workspace {
    /// The week from `monday`, with a row for each issue of `order` even when it holds no time.
    pub(super) fn sheet(&self, monday: Day, order: &[IssueId]) -> Sheet {
        let model = self.engine.model();
        let me = model.me();
        // Entries on issues or projects no longer shown stay out of every figure alike.
        let mine: Vec<&TimeEntryRow> = model
            .my_entries()
            .filter(|e| model.issue(e.issue).is_some() && model.project(e.project).is_some())
            .collect();
        let days: Vec<_> = mine
            .iter()
            .map(|e| (e.day, e.minutes, e.billable))
            .collect();
        let this_week: Vec<&TimeEntryRow> = mine
            .iter()
            .copied()
            .filter(|e| place_in(monday, e.day).is_some())
            .collect();
        let (projects, money) = shares(&model, &this_week, monday);
        let approval = model.week_approval(me, monday);
        let decided_by = approval
            .and_then(|week| week.decided_by)
            .and_then(|user| model.member(user))
            .map(|member| member.name.clone());
        let (approver, people) = team(&model, monday);
        Sheet {
            monday,
            today: today(),
            tasks: tasks(&model, &this_week, monday, order),
            week: week_hours(&days, monday),
            last: week_hours(&days, monday.plus(-7)).total,
            projects,
            money,
            blocks: blocks(&model, &this_week, monday),
            me: (
                model
                    .member(me)
                    .map_or_else(String::new, |member| member.name.clone()),
                avatar_slots(&model).get(&me).copied().unwrap_or_default(),
            ),
            approval: approval.map(|week| week.status),
            decided_by,
            approver,
            people,
        }
    }
}

fn tasks(
    model: &client::Model,
    entries: &[&TimeEntryRow],
    monday: Day,
    order: &[IssueId],
) -> Vec<Task> {
    let mut names: Vec<_> = model.projects().map(|p| (&p.name, &p.key, p.id)).collect();
    names.sort_unstable();
    let rank: HashMap<ProjectId, usize> = names
        .into_iter()
        .enumerate()
        .map(|(at, (_, _, id))| (id, at))
        .collect();
    let place = |issue: IssueId| -> Option<Place> {
        let row = model.issue(issue)?;
        let kept = order.iter().position(|id| *id == issue);
        Some((
            kept.unwrap_or(usize::MAX),
            *rank.get(&row.project)?,
            row.number,
            issue,
        ))
    };
    let keyed: Vec<_> = entries
        .iter()
        .filter_map(|e| Some((place(e.issue)?, e.day, e.minutes, e.billable)))
        .collect();
    let mut rows = timesheet(&keyed, monday);
    for issue in order {
        if let Some(key) = place(*issue).filter(|_| rows.iter().all(|row| row.key.3 != *issue)) {
            rows.push(SheetRow {
                key,
                days: [0; 7],
                total: 0,
                billable: 0,
            });
        }
    }
    rows.sort_unstable_by_key(|row| row.key);
    rows.into_iter()
        .filter_map(|row| {
            let issue = model.issue(row.key.3)?;
            let project = model.project(issue.project)?;
            Some(Task {
                issue: issue.id,
                title: issue.title.clone(),
                detail: format!("{} · {}", issue_key(model, issue), project.name),
                colour: project.color.clone(),
                row,
            })
        })
        .collect()
}

/// Each project's part of `entries`, and for finance members what their billable time is worth.
fn shares(
    model: &client::Model,
    entries: &[&TimeEntryRow],
    monday: Day,
) -> (Vec<Share>, Option<Value>) {
    let me = model.me();
    let currency = model.currency().filter(|_| model.finance());
    let rates: Vec<Rate> = model
        .rates()
        .into_iter()
        .filter(|rate| rate.user == me)
        .map(|rate| Rate {
            user: rate.user,
            project: rate.project,
            per_hour: rate.cost_minor,
            bill: rate.bill_minor,
            from: rate.from,
        })
        .collect();
    let mut money = currency.map(|currency| Value {
        currency,
        minor: 0,
        rates: BTreeSet::new(),
        unrated: 0,
    });
    let mut works: HashMap<ProjectId, Vec<Work>> = HashMap::new();
    for entry in entries {
        let minutes = u32::from(entry.minutes);
        let work = Work {
            user: me,
            day: entry.day,
            minutes,
            billable_minutes: if entry.billable { minutes } else { 0 },
        };
        if let Some(money) = money.as_mut().filter(|_| entry.billable) {
            money.rates.extend(bill_rate(entry.project, &work, &rates));
        }
        works.entry(entry.project).or_default().push(work);
    }
    let mut shares: Vec<Share> = works
        .into_iter()
        .filter_map(|(id, works)| {
            let project = model.project(id)?;
            let billable = works.iter().map(|work| work.billable_minutes).sum();
            let worth = currency.map(|currency| billable_value(currency, id, &works, &rates));
            if let Some((money, worth)) = money.as_mut().zip(worth) {
                money.minor = money.minor.saturating_add(worth.value.minor());
                money.unrated = money.unrated.saturating_add(worth.unrated_minutes);
            }
            let mut days = [0; 7];
            for work in &works {
                if let Some(day) = place_in(monday, work.day).and_then(|at| days.get_mut(at)) {
                    *day += work.minutes;
                }
            }
            Some(Share {
                days,
                name: project.name.clone(),
                colour: project.color.clone(),
                minutes: works.iter().map(|work| work.minutes).sum(),
                billable,
                value: worth
                    .filter(|worth| worth.value.minor() > 0)
                    .map(|worth| worth.value.short()),
            })
        })
        .collect();
    shares.sort_unstable_by(|a, b| b.minutes.cmp(&a.minutes).then(a.name.cmp(&b.name)));
    (shares, money)
}

/// The week's entries, the running timer among them as long as it has run.
fn blocks(model: &client::Model, entries: &[&TimeEntryRow], monday: Day) -> Vec<Block> {
    let mut blocks: Vec<Block> = entries
        .iter()
        .copied()
        .chain(model.running_timer())
        .filter_map(|e| {
            let (issue, project) = (model.issue(e.issue)?, model.project(e.project)?);
            let running = e.running();
            let ran = || elapsed_minutes(e.started_ms?, now_ms());
            Some(Block {
                id: e.id,
                issue: e.issue,
                title: issue.title.clone(),
                project: project.name.clone(),
                detail: format!("{} · {}", issue_key(model, issue), project.name),
                colour: task_colour(issue.color.as_deref(), issue.number),
                day: place_in(monday, e.day)?,
                start: e.started_ms.and_then(minute_of_day),
                minutes: if running {
                    ran().unwrap_or(0)
                } else {
                    e.minutes
                },
                billable: e.billable,
                note: e.note.clone(),
                timed: e.source == TimeSource::Timer,
                running,
            })
        })
        .collect();
    blocks.sort_unstable_by_key(|block| (block.day, block.start, block.id));
    blocks
}

/// Whether this person decides anyone's week; everyone's shown week, by name, and any other week
/// still waiting.
fn team(model: &client::Model, monday: Day) -> (bool, Vec<Person>) {
    let Some(actor) = model.actor(None) else {
        return (false, Vec::new());
    };
    let slots = avatar_slots(model);
    let person = |user: UserId, monday: Day, week: Option<&WeekApprovalRow>| Person {
        user,
        name: model
            .member(user)
            .map_or_else(|| "Someone".to_owned(), |m| m.name.clone()),
        slot: slots.get(&user).copied(),
        monday,
        status: week.map(|week| week.status),
        minutes: week.and_then(|week| week.minutes),
    };
    let mut people: Vec<Person> = model
        .members()
        .filter(|m| m.status == domain::MembershipStatus::Active)
        .filter(|m| can_approve_week(&actor, m.user, model.leads(m.user)))
        .map(|m| person(m.user, monday, model.week_approval(m.user, monday)))
        .collect();
    people.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.user.cmp(&b.user)));
    let others = model
        .week_approvals()
        .into_iter()
        .filter(|week| {
            week.status.waits() && can_approve_week(&actor, week.user, model.leads(week.user))
        })
        .filter(|week| {
            !people
                .iter()
                .any(|p| (p.user, p.monday) == (week.user, week.week_start))
        })
        .map(|week| person(week.user, week.week_start, Some(week)))
        .collect::<Vec<_>>();
    people.extend(others);
    (!people.is_empty(), people)
}
