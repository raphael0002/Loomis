//! Timers, logged time, and sending and deciding weeks.
use client::Model;
use domain::{
    APPROVAL_NOTE_MAX, Action, Day, ENTRY_MAX_MINUTES, IssueId, NOTE_MAX, TimeEntryId, loggable,
    parse_worklog, week_start,
};
use protocol::{Op, TimeEntryRow};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, permit, sentence};
use crate::{message::Call, screens::View};

const WEEK_SENT: &str = "That week was sent for approval, so its time stands.";
const DAY_FULL: &str = "A day holds 24 hours at most.";

/// The writes of a call about time.
pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    // Someone may approve weeks without logging time.
    if let Call::DecideWeek {
        user,
        monday,
        approve,
        note,
    } = call
    {
        view.waits_for_me(user, monday)
            .ok_or("That week no longer waits for you.")?;
        return Ok(vec![Op::DecideWeek {
            user,
            week_start: monday,
            approved: approve,
            note: short_note(&note, APPROVAL_NOTE_MAX)?,
        }]);
    }
    if !view.tracks() {
        return Err(NOT_ALLOWED.into());
    }
    let op = match call {
        Call::StartTimer { task } => {
            permit(model, view, task, Action::EditIssue)?;
            if model.week_locked(view.today) {
                return Err(WEEK_SENT.into());
            }
            Op::StartTimer {
                id: TimeEntryId::from_uuid(Uuid::now_v7()),
                issue: task,
                day: view.today,
            }
        }
        Call::StopTimer => {
            let entry = model.running_timer().ok_or("No timer is running.")?;
            Op::StopTimer { id: entry.id }
        }
        Call::LogTime { task, text } => {
            let log = parse_worklog(&text, view.today).map_err(sentence)?;
            logged(model, view, task, log.day, log.minutes, log.note)?
        }
        Call::LogMinutes {
            task,
            minutes,
            day,
            note,
        } => {
            let note = short_note(&note, NOTE_MAX)?;
            logged(model, view, task, day, length(minutes)?, note)?
        }
        Call::EditEntry {
            id,
            minutes,
            note,
            day,
        } => {
            let entry = open_entry(model, id)?;
            let day = day.filter(|day| *day != entry.day);
            if let Some(day) = day {
                may_log(model, view, day)?;
            }
            let op = Op::UpdateTimeEntry {
                id,
                billable: None,
                minutes: Some(length(minutes)?),
                archived: None,
                note: Some(short_note(&note, NOTE_MAX)?),
                started_ms: None,
                day,
            };
            if !model.day_holds(&op) {
                return Err(DAY_FULL.into());
            }
            op
        }
        Call::DeleteEntry { id } => {
            open_entry(model, id)?;
            archive(id)
        }
        Call::SubmitWeek { monday } => {
            if monday.checked().map(week_start) != Ok(monday) {
                return Err(UNEXPECTED.into());
            }
            if model.week_locked(monday) {
                return Err("That week was sent already.".into());
            }
            Op::SubmitWeek {
                week_start: monday,
                note: String::new(),
            }
        }
        Call::WithdrawWeek { monday } => {
            let week = model.week_approval(model.me(), monday);
            if !week.is_some_and(|week| week.status.waits()) {
                return Err("That week is not waiting for approval.".into());
            }
            Op::WithdrawWeek { week_start: monday }
        }
        _ => return Err(UNEXPECTED.into()),
    };
    Ok(vec![op])
}

/// Takes an entry out of the week.
pub(super) fn archive(id: TimeEntryId) -> Op {
    Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes: None,
        archived: Some(true),
        note: None,
        started_ms: None,
        day: None,
    }
}

/// One of this person's entries, when it can still change.
fn open_entry(model: &Model, id: TimeEntryId) -> Result<&TimeEntryRow, &'static str> {
    let entry = model
        .time_entry(id)
        .filter(|entry| entry.user == model.me() && !entry.archived && !entry.running())
        .ok_or(GONE)?;
    if model.week_locked(entry.day) {
        return Err(WEEK_SENT);
    }
    Ok(entry)
}

/// Whether time can stand on `day`.
fn may_log(model: &Model, view: &View, day: Day) -> Result<(), &'static str> {
    if !loggable(day, view.today) {
        return Err("Time can be logged from 1 year back to 1 week ahead.");
    }
    if model.week_locked(day) {
        return Err(WEEK_SENT);
    }
    Ok(())
}

fn logged(
    model: &Model,
    view: &View,
    issue: IssueId,
    day: Day,
    minutes: u16,
    note: String,
) -> Result<Op, String> {
    permit(model, view, issue, Action::EditIssue)?;
    may_log(model, view, day)?;
    let op = Op::LogTime {
        id: TimeEntryId::from_uuid(Uuid::now_v7()),
        issue,
        day,
        minutes,
        note,
        billable: true,
        started_ms: None,
    };
    if !model.day_holds(&op) {
        return Err(DAY_FULL.into());
    }
    Ok(op)
}

fn length(minutes: u32) -> Result<u16, &'static str> {
    let minutes = u16::try_from(minutes).ok();
    minutes
        .filter(|minutes| (1..=ENTRY_MAX_MINUTES).contains(minutes))
        .ok_or("Time is between 1 minute and 24 hours.")
}

fn short_note(note: &str, most: usize) -> Result<String, String> {
    let note = note.trim();
    if note.chars().count() > most {
        return Err(format!("A note can have at most {most} characters."));
    }
    Ok(note.to_owned())
}
