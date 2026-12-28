//! Labels, parent, milestone, due date and estimate; archive, restore and purge; attachments.
//! Views and view state only: the rules come from `domain`, every write goes through the engine.
use crate::keys::hint;
use std::{cell::RefCell, collections::HashMap, path::Path};

use crate::scale::px;
use client::AuthError;
use domain::{
    ATTACHMENT_MAX_BYTES, Action, AttachmentId, CYCLE_DAYS_MAX, CycleId, CyclePhase, Day, IssueId,
    LabelId, MilestoneId, SortKey, Target, can, can_purge, creates_cycle, cycle_dates, estimate,
    issue_labels, label_name, milestone_name, parse_dates, phase,
};
use gpui_kit::{
    AnyElement, FocusHandle, FontWeight, PathPromptOptions, Role, SharedString, Window, div,
    prelude::*,
};
use protocol::{AttachTo, CycleRow, IssuePatch, IssueRow, Op, Set};
use uuid::Uuid;

use super::{
    AttachFile, SetMilestoneTarget, Workspace,
    confirm::{self, Question},
    panel::{Aim, Property},
    picker::{Choice, Picker, Typed, Value},
    sidebar::control,
    sprints::sprint_name,
};
use crate::{icons::Icon, shell, theme, ui, ui::tokens};
use gpui_kit::component::button::ButtonVariants as _;

pub(super) const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub(super) const LONG_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub(super) const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// 0 for Monday … 6 for Sunday; day 0 (1970-01-01) was a Thursday.
pub(super) const fn weekday(day: Day) -> i32 {
    (day.days().rem_euclid(7) + 3) % 7
}

/// What a picker for one of these properties offers.
pub(super) struct Options {
    pub(super) title: &'static str,
    pub(super) choices: Vec<Choice>,
    pub(super) current: Option<Value>,
    /// What a multi-select picker has on.
    pub(super) checked: Option<Vec<Value>>,
    pub(super) typed: Option<Typed>,
}

thread_local! {
    /// The workspace's time zone: days (due dates, cycles, "today") are its days, not this
    /// computer's, so everyone in the workspace agrees on them. Views are drawn and take input
    /// on one thread, the only one that asks for days.
    // ponytail: one zone per window thread; pass it explicitly if two workspaces ever share one.
    static ZONE: RefCell<Option<(String, jiff::tz::TimeZone)>> = const { RefCell::new(None) };
}

/// Follows the workspace's zone; an unknown name keeps this computer's.
pub(super) fn follow_zone(name: &str) {
    ZONE.with_borrow_mut(|zone| {
        if zone.as_ref().is_some_and(|(known, _)| known == name) {
            return;
        }
        *zone = jiff::tz::TimeZone::get(name)
            .ok()
            .map(|tz| (name.to_owned(), tz));
    });
}

/// The workspace's time zone; this computer's before the first sync.
fn zone() -> jiff::tz::TimeZone {
    ZONE.with_borrow(|zone| zone.as_ref().map(|(_, tz)| tz.clone()))
        .unwrap_or_else(jiff::tz::TimeZone::system)
}

fn zoned(at: jiff::Timestamp) -> jiff::ZonedDateTime {
    at.to_zoned_datetime(zone())
}

/// When the workspace's wall clock reads `minute` minutes after midnight on `day`, in
/// milliseconds since 1970.
pub(super) fn ms_at(day: Day, minute: u16) -> Option<i64> {
    let (year, month, date) = day.ymd();
    let date = jiff::civil::Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(date).ok()?,
    );
    let (hour, minute) = (minute / 60, minute % 60);
    let time = jiff::civil::Time::new(hour.try_into().ok()?, minute.try_into().ok()?, 0, 0);
    let at = date.ok()?.to_datetime(time.ok()?).to_zoned_datetime(zone());
    Some(at.ok()?.timestamp().as_millisecond())
}

/// "Until tomorrow" is over at eight in the morning, in minutes.
const MORNING: u16 = 8 * 60;

/// When the morning after `now_ms` begins.
pub(super) fn morning_after(now_ms: i64) -> i64 {
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    ms_at(day_at(now_ms).plus(1), MORNING).unwrap_or(now_ms + DAY_MS)
}

/// Now in the workspace's time zone; this computer's before the first sync.
pub(super) fn now() -> jiff::ZonedDateTime {
    zoned(jiff::Timestamp::from_millisecond(client::now_ms()).unwrap_or_default())
}

/// "09:05": the workspace's wall clock at `ms` (since 1970); empty if it can't be read.
pub(super) fn clock_at(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(
        |_| String::new(),
        |at| zoned(at).strftime("%H:%M").to_string(),
    )
}

/// "14:20" today, and "14:20 on 4 Jan" on another day.
pub(crate) fn moment(ms: i64) -> String {
    let (day, today) = (day_at(ms), today());
    if day == today {
        clock_at(ms)
    } else {
        format!("{} on {}", clock_at(ms), date_text(day, today))
    }
}

/// "4:10 pm": the workspace's wall clock at `ms`, as a conversation says it
/// (`Inbox.dc.html:184`); empty if it can't be read.
pub(super) fn chat_clock_at(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms).map_or_else(
        |_| String::new(),
        |at| zoned(at).strftime("%-I:%M %P").to_string(),
    )
}

/// A conversation's day divider: "Today", "Yesterday", or "Wednesday, Dec 9".
pub(super) fn day_heading(day: Day, today: Day) -> String {
    if day == today {
        "Today".to_owned()
    } else if day == today.plus(-1) {
        "Yesterday".to_owned()
    } else {
        let at = usize::try_from(weekday(day)).unwrap_or(0);
        let name = WEEKDAYS.get(at).copied().unwrap_or_default();
        format!("{name}, {}", date_text(day, today))
    }
}

/// The calendar day of `at`.
fn day_of(at: &jiff::ZonedDateTime) -> Option<Day> {
    let date = at.date();
    Day::from_ymd(
        i32::from(date.year()),
        u32::from(date.month().unsigned_abs()),
        u32::from(date.day().unsigned_abs()),
    )
}

/// The workspace day `ms` (since 1970) falls on; UTC's if that can't be read.
pub(super) fn day_at(ms: i64) -> Day {
    jiff::Timestamp::from_millisecond(ms)
        .ok()
        .and_then(|at| day_of(&zoned(at)))
        .unwrap_or_else(|| Day::from_ms(ms))
}

/// Minutes after midnight on the workspace's clock at `ms`.
pub(super) fn minute_of_day(ms: i64) -> Option<u16> {
    let clock = clock_at(ms);
    let (hours, minutes) = clock.split_once(':')?;
    Some(hours.parse::<u16>().ok()? * 60 + minutes.parse::<u16>().ok()?)
}

/// Today in the workspace's time zone; this computer's before the first sync.
pub(super) fn today() -> Day {
    day_at(client::now_ms())
}

/// `day` as people say it: "today", "tomorrow", or "Jan 15".
pub(super) fn day_text(day: Day, today: Day) -> String {
    if day == today {
        "today".to_owned()
    } else if day == today.plus(1) {
        "tomorrow".to_owned()
    } else {
        date_text(day, today)
    }
}

/// How far off a due date is, as the sheet says it beside the date, and whether that is late:
/// "Completed" once the work is closed, else "Due today", "In 3 days" or "Overdue by 1 day"
/// (`Main.dc.html:436`).
pub(super) fn due_note(due: Day, today: Day, closed: bool) -> (String, bool) {
    let left = due.days() - today.days();
    let days = |n: i32| {
        if n == 1 {
            "1 day".to_owned()
        } else {
            format!("{n} days")
        }
    };
    let note = match left {
        _ if closed => "Completed".to_owned(),
        0 => "Due today".to_owned(),
        left if left < 0 => format!("Overdue by {}", days(-left)),
        left => format!("In {}", days(left)),
    };
    (note, left < 0 && !closed)
}

/// A sprint as the sheet names it: "Sprint 14 · Dec 7 – 20", or "Sprint 15 · Dec 21 – Jan 3"
/// across a month (`Main.dc.html:233`).
pub(super) fn sprint_text(cycle: &CycleRow) -> String {
    let (_, from_month, from) = cycle.starts.ymd();
    let (_, to_month, to) = cycle.ends.ymd();
    let month = |m: u32| MONTHS[(m as usize).saturating_sub(1) % 12];
    let end = if to_month == from_month {
        to.to_string()
    } else {
        format!("{} {to}", month(to_month))
    };
    format!(
        "{} · {} {from} – {end}",
        sprint_name(cycle),
        month(from_month)
    )
}

/// "December 20, 2026", as the list's Due date column shows it (`Main.dc.html:366`).
pub(super) fn long_date(day: Day) -> String {
    let (year, month, date) = day.ymd();
    let index = usize::try_from(month.saturating_sub(1)).unwrap_or(0);
    format!("{} {date}, {year}", LONG_MONTHS[index.min(11)])
}

/// "Jan 15", with the year when it is not this one.
pub(super) fn date_text(day: Day, today: Day) -> String {
    let (year, month, date) = day.ymd();
    let index = usize::try_from(month.saturating_sub(1)).unwrap_or(0);
    let name = MONTHS[index.min(11)];
    if year == today.ymd().0 {
        format!("{name} {date}")
    } else {
        format!("{name} {date}, {year}")
    }
}

pub(super) fn points_text(points: u16) -> String {
    if points == 1 {
        "1 point".to_owned()
    } else {
        format!("{points} points")
    }
}

/// "12 KB": whole units, rounded up, as a file manager shows them.
pub(super) fn size_text(bytes: u64) -> String {
    match bytes {
        0..1_024 => format!("{bytes} B"),
        1_024..1_048_576 => format!("{} KB", bytes.div_ceil(1_024)),
        _ => format!("{} MB", bytes.div_ceil(1_048_576)),
    }
}

/// "WEB-12"; "WEB-…" until the server numbers it.
pub(super) fn issue_key(model: &client::Model, issue: &IssueRow) -> String {
    let key = model
        .project(issue.project)
        .map_or_else(String::new, |p| p.key.clone());
    if issue.number == 0 {
        format!("{key}-…")
    } else {
        format!("{key}-{}", issue.number)
    }
}

fn offer_label(query: &str) -> Option<String> {
    label_name(query)
        .ok()
        .map(|name| format!("Create label “{name}”"))
}

fn offer_milestone(query: &str) -> Option<String> {
    milestone_name(query)
        .ok()
        .map(|name| format!("Create milestone “{name}”"))
}

/// "Cycle 3, Jan 5 to Jan 18", or by its own name; "Cycle …" until the server numbers it.
pub(super) fn cycle_text(cycle: &CycleRow, today: Day) -> String {
    let name = match cycle.number {
        _ if !cycle.name.is_empty() => cycle.name.clone(),
        0 => "Cycle …".to_owned(),
        number => format!("Cycle {number}"),
    };
    format!(
        "{name}, {} to {}",
        day_text(cycle.starts, today),
        day_text(cycle.ends, today)
    )
}

/// A cycle's first and last day, typed as "today to 2027-01-10".
fn typed_cycle(text: &str, today: Day) -> Option<(Day, Day)> {
    let dates = parse_dates(text, today).ok()?;
    let days = dates.start.zip(dates.target)?;
    cycle_dates(days.0, days.1).ok()?;
    Some(days)
}

fn offer_cycle(query: &str) -> Option<String> {
    let today = today();
    let (starts, ends) = typed_cycle(query, today)?;
    Some(format!(
        "Create a cycle from {} to {}",
        day_text(starts, today),
        day_text(ends, today)
    ))
}

fn offer_due(query: &str) -> Option<String> {
    let day: Day = query.parse().ok()?;
    Some(format!("Due {}", date_text(day, today())))
}

fn offer_start(query: &str) -> Option<String> {
    let day: Day = query.parse().ok()?;
    Some(format!("Starts {}", date_text(day, today())))
}

fn offer_target(query: &str) -> Option<String> {
    let day: Day = query.parse().ok()?;
    Some(format!("Target {}", date_text(day, today())))
}

fn offer_estimate(query: &str) -> Option<String> {
    let points = estimate(query.parse().ok()?).ok()?;
    Some(points_text(points))
}

pub(super) fn plain(label: impl Into<SharedString>, value: Value) -> Choice {
    Choice {
        label: label.into(),
        value,
        icon: None,
        detail: None,
    }
}

/// A picked file, read whole; refused when too big to send.
fn read_attachment(path: &Path) -> Result<Vec<u8>, &'static str> {
    let unreadable = "it could not be read";
    let size = std::fs::metadata(path).map_err(|_| unreadable)?.len();
    if size > u64::try_from(ATTACHMENT_MAX_BYTES).unwrap_or(u64::MAX) {
        return Err("files can be at most 25 MB");
    }
    std::fs::read(path).map_err(|_| unreadable)
}

fn file_error(error: &AuthError) -> String {
    match error {
        AuthError::Server(413) => "files can be at most 25 MB".to_owned(),
        AuthError::Server(403 | 404) => "you cannot add files to this issue".to_owned(),
        AuthError::Server(401) => "your session is being renewed, try again".to_owned(),
        AuthError::Http(_) => "the server could not be reached".to_owned(),
        other => other.to_string(),
    }
}

impl Workspace {
    /// True when the user may take `action` on `issue`, as far as this device knows. Nobody may
    /// in an archived project.
    pub(super) fn may(&self, issue: IssueId, action: Action) -> bool {
        let model = self.engine.model();
        let Some(issue) = model.issue(issue) else {
            return false;
        };
        let (Some(project), Some(actor)) = (
            model.project(issue.project).filter(|p| !p.archived),
            model.actor(Some(issue.project)),
        ) else {
            return false;
        };
        let target = Target {
            visibility: project.visibility,
            assignee: issue.assignee,
        };
        can(&actor, action, &target)
    }

    /// The picker for labels, parent, milestone, due date or estimate of issue `id`.
    pub(super) fn planning_options(&self, id: IssueId, property: Property) -> Option<Options> {
        let model = self.engine.model();
        let issue = model.issue(id)?;
        let options = match property {
            Property::Labels => Options {
                title: "Labels",
                choices: model
                    .labels(issue.project)
                    .into_iter()
                    .map(|label| plain(label.name.clone(), Value::Label(label.id)))
                    .collect(),
                current: issue.labels.first().map(|label| Value::Label(*label)),
                checked: Some(issue.labels.iter().map(|l| Value::Label(*l)).collect()),
                typed: Some(Typed {
                    offer: std::rc::Rc::new(offer_label),
                    hint: "Type a name to create a label.",
                }),
            },
            Property::Parent => parent_options(&model, issue),
            Property::Milestone => {
                let mut choices = vec![plain("No milestone", Value::Milestone(None))];
                choices.extend(
                    model
                        .milestones(issue.project)
                        .into_iter()
                        .map(|m| plain(m.name.clone(), Value::Milestone(Some(m.id)))),
                );
                // Only project managers create milestones, so only they are offered it.
                let typed = Typed {
                    offer: std::rc::Rc::new(offer_milestone),
                    hint: "Type a name to create a milestone.",
                };
                Options {
                    title: "Milestone",
                    choices,
                    current: Some(Value::Milestone(issue.milestone)),
                    checked: None,
                    typed: self.may(id, Action::ManageProject).then_some(typed),
                }
            }
            Property::Cycle => {
                let today = today();
                let mut choices = vec![plain("No cycle", Value::Cycle(None))];
                // Ended and completed cycles are history; only the issue's own stays listed.
                choices.extend(
                    model
                        .cycles(issue.project)
                        .into_iter()
                        .filter(|c| {
                            phase(c.starts, c.ends, c.completed, today) != CyclePhase::Ended
                                || issue.cycle == Some(c.id)
                        })
                        .map(|c| plain(cycle_text(c, today), Value::Cycle(Some(c.id)))),
                );
                let typed = Typed {
                    offer: std::rc::Rc::new(offer_cycle),
                    hint: "Type its days, such as today to 2027-01-10, to create a cycle.",
                };
                Options {
                    title: "Cycle",
                    choices,
                    current: Some(Value::Cycle(issue.cycle)),
                    checked: None,
                    typed: self.may(id, Action::ManageProject).then_some(typed),
                }
            }
            Property::Start => start_options(issue),
            Property::Due => {
                let mut options = due_options(issue);
                if let Some(days) = self.timeline_due(id) {
                    options.choices = days
                        .into_iter()
                        .map(|(name, day)| {
                            let label = format!("{name} · {}", date_text(day, today()));
                            plain(label, Value::Due(Some(day)))
                        })
                        .collect();
                }
                options
            }

            Property::Estimate => {
                let mut choices = vec![plain("No estimate", Value::Estimate(None))];
                choices.extend(
                    [1, 2, 3, 5, 8, 13]
                        .map(|points| plain(points_text(points), Value::Estimate(Some(points)))),
                );
                Options {
                    title: "Estimate",
                    choices,
                    current: Some(Value::Estimate(issue.estimate)),
                    checked: None,
                    typed: Some(Typed {
                        offer: std::rc::Rc::new(offer_estimate),
                        hint: "Or type a number of points, up to 1000.",
                    }),
                }
            }
            Property::Status | Property::Priority | Property::Assignee | Property::Type => {
                return None;
            }
        };
        Some(options)
    }

    /// Adds `label` to `ids`, or takes it off them all when the first has it.
    pub(super) fn toggle_label(&mut self, ids: &[IssueId], label: LabelId, cx: &mut Context<Self>) {
        let (ops, full) = {
            let model = self.engine.model();
            let Some(first) = ids.first().and_then(|id| model.issue(*id)) else {
                return;
            };
            let add = !first.labels.contains(&label);
            let mut full = false;
            let mut ops = Vec::new();
            for issue in ids.iter().filter_map(|id| model.issue(*id)) {
                if issue.labels.contains(&label) == add {
                    continue;
                }
                let mut labels = issue.labels.clone();
                if add {
                    labels.push(label);
                } else {
                    labels.retain(|l| *l != label);
                }
                match issue_labels(&labels) {
                    Ok(labels) => ops.push(labels_op(issue.id, labels)),
                    Err(_) => full = true,
                }
            }
            (ops, full)
        };
        if full {
            self.show_toast("An issue can have at most 20 labels.", cx);
        }
        let count = ops.len();
        if let Some(step) = self.edit(ops, cx)
            && count > 1
        {
            self.show_undo(format!("Changed labels on {count} issues."), step, cx);
        }
    }

    /// A new label named `name` in the issues' project, put on all of them.
    pub(super) fn create_label(&mut self, ids: &[IssueId], name: &str, cx: &mut Context<Self>) {
        let Ok(name) = label_name(name) else {
            return self.show_toast("Label names are 1 to 40 characters.", cx);
        };
        let ops = {
            let model = self.engine.model();
            let Some(first) = ids.first().and_then(|id| model.issue(*id)) else {
                return;
            };
            let project = first.project;
            let colors = theme::PROJECT_COLORS;
            let color = colors[model.labels(project).len() % colors.len()];
            let id = LabelId::from_uuid(Uuid::now_v7());
            let mut ops = vec![Op::CreateLabel {
                id,
                project,
                name: name.to_owned(),
                color: color.to_owned(),
            }];
            for issue in ids.iter().filter_map(|id| model.issue(*id)) {
                let mut labels = issue.labels.clone();
                labels.push(id);
                if let Ok(labels) = issue_labels(&labels) {
                    ops.push(labels_op(issue.id, labels));
                }
            }
            ops
        };
        self.edit(ops, cx);
    }

    /// A new milestone named `name`, last in the project, set on `ids`.
    pub(super) fn create_milestone(&mut self, ids: &[IssueId], name: &str, cx: &mut Context<Self>) {
        let Ok(name) = milestone_name(name) else {
            return self.show_toast("Milestone names are 1 to 80 characters.", cx);
        };
        let ops = {
            let model = self.engine.model();
            let Some(first) = ids.first().and_then(|id| model.issue(*id)) else {
                return;
            };
            let project = first.project;
            let last = model.milestones(project).last().map(|m| m.sort_key.clone());
            let Ok(sort_key) = SortKey::between(last.as_ref(), None) else {
                return;
            };
            let id = MilestoneId::from_uuid(Uuid::now_v7());
            let mut ops = vec![Op::CreateMilestone {
                id,
                project,
                name: name.to_owned(),
                target: None,
                sort_key,
            }];
            ops.extend(ids.iter().map(|issue| Op::UpdateIssue {
                id: *issue,
                patch: IssuePatch {
                    milestone: Some(Set::To(id)),
                    ..IssuePatch::default()
                },
            }));
            ops
        };
        self.edit(ops, cx);
    }

    /// A new cycle over the typed days, set on those of `ids` in its project. Overlaps are
    /// refused here too, so the toast can name the cycle in the way.
    pub(super) fn create_cycle(&mut self, ids: &[IssueId], text: &str, cx: &mut Context<Self>) {
        let today = today();
        let Some((starts, ends)) = typed_cycle(text, today) else {
            return self.show_toast(
                format!(
                    "A cycle runs 1 to {CYCLE_DAYS_MAX} days: type them as today to 2027-01-10."
                ),
                cx,
            );
        };
        let ops = {
            let model = self.engine.model();
            let Some(project) = ids
                .first()
                .and_then(|id| model.issue(*id))
                .map(|i| i.project)
            else {
                return;
            };
            if let Some(other) = model.cycle_on(project, None, (starts, ends)) {
                Err(format!("Those days overlap {}.", cycle_text(other, today)))
            } else {
                let id = CycleId::from_uuid(Uuid::now_v7());
                let mut ops = vec![Op::CreateCycle {
                    id,
                    project,
                    starts,
                    ends,
                }];
                ops.extend(
                    ids.iter()
                        .filter(|i| model.issue(**i).is_some_and(|i| i.project == project))
                        .map(|issue| Op::UpdateIssue {
                            id: *issue,
                            patch: IssuePatch {
                                cycle: Some(Set::To(id)),
                                ..IssuePatch::default()
                            },
                        }),
                );
                Ok(ops)
            }
        };
        match ops {
            Ok(ops) => {
                if let Some(step) = self.edit(ops, cx) {
                    let text = format!(
                        "Created a cycle from {} to {}.",
                        day_text(starts, today),
                        day_text(ends, today)
                    );
                    self.show_undo(text, step, cx);
                }
            }
            Err(text) => self.show_toast(text, cx),
        }
    }

    /// Alt+A or the bar button: archived issues show in the list and board, or hide again.
    pub(super) fn toggle_show_archived(&mut self, cx: &mut Context<Self>) {
        self.view.archived = !self.view.archived;
        self.view.rev += 1;
        cx.notify();
    }

    /// Ctrl+Delete: asks before deleting `ids` (the archive keeps them), or restores them when the
    /// first is archived.
    pub(super) fn archive_or_restore(
        &mut self,
        ids: &[IssueId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (ops, archive, names, title) = {
            let model = self.engine.model();
            let Some(first) = ids.first().and_then(|id| model.issue(*id)) else {
                return;
            };
            let archive = !first.archived;
            let issues: Vec<_> = ids
                .iter()
                .filter_map(|id| model.issue(*id))
                .filter(|issue| issue.archived != archive)
                .collect();
            let ops: Vec<Op> = issues
                .iter()
                .map(|issue| Op::UpdateIssue {
                    id: issue.id,
                    patch: IssuePatch {
                        archived: Some(archive),
                        ..IssuePatch::default()
                    },
                })
                .collect();
            let names = match issues.as_slice() {
                [one] => issue_key(&model, one),
                many => format!("{} tasks", many.len()),
            };
            (ops, archive, names, first.title.clone())
        };
        if !archive {
            if let Some(step) = self.edit(ops, cx) {
                self.show_undo(format!("Restored {names}."), step, cx);
            }
            return;
        }
        let ops = self.permitted(ops, cx);
        if ops.is_empty() {
            return;
        }
        let text = if ops.len() == 1 {
            format!(
                "“{title}” leaves the board and every list. Its comments and time are kept, and \
                 you can restore it from the archived tasks."
            )
        } else {
            "They leave the board and every list. Their comments and time are kept, and you can \
             restore them from the archived tasks."
                .to_owned()
        };
        let question = Question {
            title: format!("Delete {names}?"),
            text,
            verb: "Delete",
            icon: Icon::Trash,
        };
        let ids = ids.to_vec();
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            // The panel closes now rather than reporting its issue gone.
            if !this.view.archived && this.panel.as_ref().is_some_and(|p| ids.contains(&p.issue)) {
                this.panel = None;
                this.release_thread();
                this.focus.focus(window, cx);
            }
            if let Some(step) = this.edit(ops, cx) {
                this.show_undo(format!("Deleted {names}."), step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Shift+Delete: asks before deleting an archived issue for good. Admins and owners only.
    pub(super) fn purge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.target() else {
            return;
        };
        let (allowed, archived, name) = {
            let model = self.engine.model();
            let Some(issue) = model.issue(id) else {
                return;
            };
            let allowed = model
                .actor(Some(issue.project))
                .is_some_and(|actor| can_purge(&actor));
            (allowed, issue.archived, issue_key(&model, issue))
        };
        if !allowed {
            return self.show_toast(
                "Only workspace admins and owners can delete tasks for good.",
                cx,
            );
        }
        if !archived {
            return self.show_toast(
                hint("Delete the task first with Ctrl+Delete. Only archived tasks can be deleted for good."),
                cx,
            );
        }
        let question = Question {
            title: format!("Delete {name} for good?"),
            text: "Its comments, files and time go with it. This can’t be undone.".to_owned(),
            verb: "Delete for good",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.purge_now(id, &name, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    fn purge_now(&mut self, id: IssueId, name: &str, cx: &mut Context<Self>) {
        if !self.can_write(cx) {
            return;
        }
        if self.panel.as_ref().is_some_and(|panel| panel.issue == id) {
            self.panel = None;
            self.release_thread();
        }
        if self.mutate(Op::PurgeIssue { id }, cx) {
            self.show_toast(format!("Deleted {name} for good."), cx);
            if let Err(error) = self.prefs.forget(id) {
                self.show_toast(format!("Loomis could not unpin {name}: {error}"), cx);
            }
        }
    }

    /// Shift+A: picks files and uploads each to the target issue.
    pub(super) fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(issue) = self.target() else {
            return;
        };
        self.attach_to(issue, window, cx);
    }

    /// Asks for files to add to `issue`, if this person may.
    pub(super) fn attach_to(
        &mut self,
        issue: IssueId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write(cx) {
            return;
        }
        if !self.may(issue, Action::Comment) {
            return self.show_toast("You can view this issue but not add files to it.", cx);
        }
        Self::pick_and_upload(AttachTo::Issue(issue), "Attach", window, cx);
    }

    /// Asks for files, then uploads each to `to`, saying how each went.
    pub(super) fn pick_and_upload(
        to: AttachTo,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |_, cx| Self::upload_paths(to, paths, cx));
        })
        .detach();
    }

    /// Reads and uploads each file to `to`, one after another, saying how each went.
    pub(super) fn upload_paths(
        to: AttachTo,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            for path in paths {
                let name = path.file_name().map_or_else(
                    || "file".to_owned(),
                    |name| name.to_string_lossy().into_owned(),
                );
                let read = cx
                    .background_executor()
                    .spawn(async move { read_attachment(&path) })
                    .await;
                let sent = this.update(cx, |this, cx| match read {
                    Ok(bytes) => {
                        this.show_toast(format!("Uploading {name}…"), cx);
                        Some(this.engine.upload(to, name.clone(), bytes))
                    }
                    Err(reason) => {
                        this.show_toast(format!("Could not upload {name}: {reason}."), cx);
                        None
                    }
                });
                let Ok(Some(sent)) = sent else {
                    continue;
                };
                let outcome = sent.await;
                // The window may have closed meanwhile; the upload still counts.
                let _ = this.update(cx, |this, cx| {
                    let text = match outcome {
                        Ok(Ok(_)) => format!("Uploaded {name}."),
                        Ok(Err(error)) => {
                            format!("Could not upload {name}: {}.", file_error(&error))
                        }
                        Err(_) => return,
                    };
                    this.show_toast(text, cx);
                });
            }
        })
        .detach();
    }

    /// Asks for a short-lived link to the file and opens it in the browser.
    pub(super) fn open_attachment(
        &mut self,
        id: AttachmentId,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = self.engine.attachment_link(id);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = link.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(Ok(url)) if shell::browsable(url.as_str()) => cx.open_url(url.as_str()),
                Ok(Ok(_)) => this.show_toast(format!("Could not open {name}."), cx),
                Ok(Err(error)) => {
                    let reason = file_error(&error);
                    this.show_toast(format!("Could not open {name}: {reason}."), cx);
                }
                Err(_) => {}
            });
        })
        .detach();
    }
}

/// No parent, or an open issue of the project that would not make a loop.
fn parent_options(model: &client::Model, issue: &IssueRow) -> Options {
    let parent_of = |at: IssueId| model.issue(at).and_then(|i| i.parent);
    let mut candidates: Vec<_> = model
        .issues()
        .filter(|other| {
            other.project == issue.project
                && !other.archived
                && other.number > 0
                && !creates_cycle(issue.id, other.id, parent_of)
        })
        .collect();
    candidates.sort_by_key(|other| other.number);
    let mut choices = vec![plain("No parent", Value::Parent(None))];
    choices.extend(candidates.iter().map(|other| {
        let label = format!("{} {}", issue_key(model, other), other.title);
        plain(label, Value::Parent(Some(other.id)))
    }));
    Options {
        title: "Parent issue",
        choices,
        current: Some(Value::Parent(issue.parent)),
        checked: None,
        typed: None,
    }
}

/// `none`, then today, tomorrow and one and two weeks on, each carrying its day as `value`.
fn day_choices(none: &'static str, value: fn(Option<Day>) -> Value) -> Vec<Choice> {
    let today = today();
    let presets = [
        ("Today", 0),
        ("Tomorrow", 1),
        ("In a week", 7),
        ("In two weeks", 14),
    ];
    let mut choices = vec![plain(none, value(None))];
    choices.extend(presets.iter().map(|(name, days)| {
        let day = today.plus(*days);
        let label = format!("{name} · {}", date_text(day, today));
        plain(label, value(Some(day)))
    }));
    choices
}

/// No due date, a few dates from today, or a typed one.
fn due_options(issue: &IssueRow) -> Options {
    Options {
        title: "Due date",
        choices: day_choices("No due date", Value::Due),
        current: Some(Value::Due(issue.due)),
        checked: None,
        typed: Some(Typed {
            offer: std::rc::Rc::new(offer_due),
            hint: "Or type a date as YYYY-MM-DD.",
        }),
    }
}

/// As `due_options`, for the day work starts.
fn start_options(issue: &IssueRow) -> Options {
    Options {
        title: "Start date",
        choices: day_choices("No start date", Value::Start),
        current: Some(Value::Start(issue.start)),
        checked: None,
        typed: Some(Typed {
            offer: std::rc::Rc::new(offer_start),
            hint: "Or type a date as YYYY-MM-DD.",
        }),
    }
}

/// Ctrl+K "Set a milestone's target date" (UX-06 D11).
pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &SetMilestoneTarget, window, cx| {
        this.open_milestone_for(window, cx);
    }))
}

impl Workspace {
    /// Which of the open project's milestones to date.
    fn open_milestone_for(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_set_dates(project) {
            return self.show_toast("Only admins and the project lead date its milestones.", cx);
        }
        let choices: Vec<Choice> = self
            .engine
            .model()
            .milestones(project)
            .into_iter()
            .map(|m| plain(m.name.clone(), Value::Milestone(Some(m.id))))
            .collect();
        if choices.is_empty() {
            return self.show_toast("This project has no milestones yet.", cx);
        }
        self.show_picker(Aim::MilestoneFor, window, cx, |window, cx| {
            Picker::new("Date which milestone?", choices, None, window, cx)
        });
    }

    /// The target date for milestone `id`: a preset, none, or a typed day.
    pub(super) fn open_milestone_target(
        &mut self,
        id: MilestoneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((name, target)) = self
            .engine
            .model()
            .milestone(id)
            .map(|m| (m.name.clone(), m.target))
        else {
            return;
        };
        self.show_picker(Aim::MilestoneTarget(id), window, cx, |window, cx| {
            Picker::new(
                format!("Target date for {name}"),
                day_choices("No target date", Value::Due),
                Value::Due(target),
                window,
                cx,
            )
            .typed(Typed {
                offer: std::rc::Rc::new(offer_target),
                hint: "Or type a date as YYYY-MM-DD.",
            })
        });
    }

    /// Dates milestone `id`, or clears its date, with an Undo toast.
    pub(super) fn set_milestone_target(
        &mut self,
        id: MilestoneId,
        target: Option<Day>,
        cx: &mut Context<Self>,
    ) {
        let Some((project, name, was)) = self
            .engine
            .model()
            .milestone(id)
            .map(|m| (m.project, m.name.clone(), m.target))
        else {
            return;
        };
        if !self.may_set_dates(project) {
            return self.show_toast("Only admins and the project lead date its milestones.", cx);
        }
        if was == target {
            return;
        }
        let toast = match target {
            Some(day) => format!("{name} is due {}.", date_text(day, today())),
            None => format!("{name} has no target date now."),
        };
        if let Some(step) = self.edit(vec![Op::SetMilestoneTarget { id, target }], cx) {
            self.show_undo(toast, step, cx);
        }
    }
}

fn labels_op(id: IssueId, labels: Vec<LabelId>) -> Op {
    Op::UpdateIssue {
        id,
        patch: IssuePatch {
            labels: Some(labels),
            ..IssuePatch::default()
        },
    }
}

/// The issue's attachments, as the sheet lists them under its subtasks.
pub(super) struct Sections {
    files: Vec<(AttachmentId, SharedString, String)>,
}

pub(super) fn sections(model: &client::Model, issue: &IssueRow) -> Sections {
    Sections {
        files: model
            .attachments(issue.id)
            .into_iter()
            .map(|file| (file.id, file.name.clone().into(), size_text(file.size)))
            .collect(),
    }
}

/// Attachments, each a button, then Attach file; `focus` keeps their Tab stops across frames.
pub(super) fn render_sections(
    sections: Sections,
    focus: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut handle = |id: Uuid, cx: &mut Context<Workspace>| {
        focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    };
    let files: Vec<_> = sections
        .files
        .into_iter()
        .map(|(id, name, size)| {
            let focus = handle(id.as_uuid(), cx);
            let element = SharedString::from(format!("file-{id}"));
            let opened = name.clone();
            control(element, Role::Button, format!("{name}, {size}"), &focus, p)
                .debug_selector({
                    let name = name.clone();
                    move || format!("file-{name}")
                })
                .h(px(28.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_attachment(id, opened.clone(), window, cx);
                }))
                .child(div().flex_1().truncate().child(name))
                .child(div().text_color(p.text_muted).child(size))
        })
        .collect();
    // The design has no attachments; they follow the subtasks, headed the same way.
    div()
        .id("attachments")
        .role(Role::List)
        .aria_label("Attachments")
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens::page(p.mode).tx)
                .child("Attachments"),
        )
        .children(files)
        .child(div().flex().child(
            ui::action_button("attach-file", "Attach file", hint("Shift+A"), AttachFile).ghost(),
        ))
        .into_any_element()
}

/// The word "Archived" beside an archived issue in the list and on the board.
pub(super) fn archived_tag(p: &theme::Palette) -> gpui_kit::Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded(px(4.))
        .bg(p.raised)
        .text_size(px(12.))
        .text_color(p.text_muted)
        .child("Archived")
}
