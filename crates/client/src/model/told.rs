//! What happened to a task, in words: the same ones on the desktop and on the phone.
use domain::{Day, IssueType, Priority};
use protocol::{ActivityField, ActivityRow, IssueRow};

use super::Model;

pub const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub const fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::None => "No priority",
        Priority::Urgent => "Urgent",
        Priority::High => "High",
        Priority::Medium => "Medium",
        Priority::Low => "Low",
    }
}

pub const fn type_label(kind: IssueType) -> &'static str {
    match kind {
        IssueType::Task => "Task",
        IssueType::Bug => "Bug",
        IssueType::Feature => "Feature",
        IssueType::Improvement => "Improvement",
    }
}

/// "Jan 15", with the year when it is not this one.
pub fn date_text(day: Day, today: Day) -> String {
    let (year, month, date) = day.ymd();
    let index = usize::try_from(month.saturating_sub(1)).unwrap_or(0);
    let name = MONTHS[index.min(11)];
    if year == today.ymd().0 {
        format!("{name} {date}")
    } else {
        format!("{name} {date}, {year}")
    }
}

pub fn points_text(points: u16) -> String {
    if points == 1 {
        "1 point".to_owned()
    } else {
        format!("{points} points")
    }
}

/// "WEB-12"; "WEB-…" until the server numbers it.
pub fn issue_key(model: &Model, issue: &IssueRow) -> String {
    let key = model
        .project(issue.project)
        .map_or_else(String::new, |p| p.key.clone());
    if issue.number == 0 {
        format!("{key}-…")
    } else {
        format!("{key}-{}", issue.number)
    }
}

/// The same day twice says that only its time changed.
fn due_change(old: Option<&str>, new: Option<&str>, today: Day) -> String {
    match new.and_then(|day| day.parse().ok()) {
        Some(_) if new == old => "changed the time it is due".to_owned(),
        Some(day) => format!("set the due date to {}", date_text(day, today)),
        None => "removed the due date".to_owned(),
    }
}

impl Model {
    /// "moved it from Todo to In progress"; `None` for a change that a newer server knows of.
    pub fn told(&self, row: &ActivityRow, today: Day) -> Option<String> {
        let (old, new) = (row.old.as_deref(), row.new.as_deref());
        let state = |id: Option<&str>| {
            self.states()
                .find(|state| Some(state.id.to_string().as_str()) == id)
                .map_or_else(|| "a removed status".to_owned(), |s| s.name.clone())
        };
        let priority = |value: Option<&str>| {
            value
                .and_then(|n| n.parse::<u8>().ok())
                .and_then(|n| Priority::try_from(n).ok())
                .map_or("No priority", priority_label)
        };
        let kind = |value: Option<&str>| {
            type_label(match value {
                Some("bug") => IssueType::Bug,
                Some("feature") => IssueType::Feature,
                Some("improvement") => IssueType::Improvement,
                _ => IssueType::Task,
            })
        };
        let person = |value: Option<&str>| {
            value
                .and_then(|id| id.parse().ok())
                .and_then(|user| self.member(user))
                .map_or_else(|| "a former member".to_owned(), |m| m.name.clone())
        };
        let planned = |value: Option<&str>| {
            value
                .and_then(|id| id.parse().ok())
                .and_then(|id| self.milestone(id))
        };
        let did = match row.field {
            ActivityField::Created => "created this task".to_owned(),
            ActivityField::Title => format!("renamed it to “{}”", new.unwrap_or_default()),
            ActivityField::Description => "edited the description".to_owned(),
            ActivityField::State => format!("moved it from {} to {}", state(old), state(new)),
            ActivityField::Priority => format!(
                "changed priority from {} to {}",
                priority(old),
                priority(new)
            ),
            ActivityField::Type => format!("changed the type from {} to {}", kind(old), kind(new)),
            ActivityField::Assignee if new.is_some() => format!("assigned {}", person(new)),
            ActivityField::Assignee => format!("unassigned {}", person(old)),
            ActivityField::Archived if new == Some("true") => "archived this task".to_owned(),
            ActivityField::Archived => "restored this task".to_owned(),
            ActivityField::Labels => {
                let names: Vec<_> = new
                    .unwrap_or_default()
                    .split(',')
                    .filter_map(|id| id.parse().ok())
                    .filter_map(|id| self.label(id))
                    .map(|label| label.name.as_str())
                    .collect();
                if names.is_empty() {
                    "removed the labels".to_owned()
                } else {
                    format!("set the labels to {}", names.join(", "))
                }
            }
            ActivityField::Parent => match new
                .and_then(|id| id.parse().ok())
                .and_then(|id| self.issue(id))
            {
                Some(parent) => format!("made it a sub-task of {}", issue_key(self, parent)),
                None => "removed the parent task".to_owned(),
            },
            ActivityField::Milestone => match planned(new) {
                Some(milestone) => format!("moved it to the {} milestone", milestone.name),
                None => "removed the milestone".to_owned(),
            },
            ActivityField::Release => match planned(new) {
                Some(release) => format!("put it in the {} release", release.name),
                None => "took it out of its release".to_owned(),
            },
            ActivityField::Cycle => match new
                .and_then(|id| id.parse().ok())
                .and_then(|id| self.cycle(id))
            {
                Some(cycle) if !cycle.name.is_empty() => format!("moved it to {}", cycle.name),
                Some(cycle) if cycle.number > 0 => format!("moved it to Sprint {}", cycle.number),
                Some(_) => "moved it to a new sprint".to_owned(),
                None => "took it out of the sprint".to_owned(),
            },
            ActivityField::Due => due_change(old, new, today),
            ActivityField::Estimate => match new.and_then(|points| points.parse().ok()) {
                Some(points) => format!("estimated it at {}", points_text(points)),
                None => "removed the estimate".to_owned(),
            },
            ActivityField::Unknown => return None,
        };
        Some(did)
    }
}
