//! Home with what waits for this person, and their Inbox.
use std::cmp::Reverse;

use domain::{Action, FocusRange, home_counts};
use protocol::{
    ChatNoticeKind, ChatNoticeRow, NotificationKind, NotificationRow, WeekNoticeKind, WeekNoticeRow,
};

use super::{View, time::approval};
use crate::{
    mentions::first_name,
    message::{HomeData, InboxData, InboxItem, InboxKind, Need, Person, Place, WeekRef},
};

impl View<'_> {
    pub(super) fn home(&self) -> HomeData {
        let mine: Vec<_> = self
            .model
            .mine()
            .filter_map(|issue| Some((self.category(issue)?, self.due_now(issue))))
            .collect();
        let counts = home_counts(&mine, self.today);
        let me = self.model.member(self.model.me());
        HomeData {
            today: self.today,
            name: first_name(me.map_or("", |me| me.name.as_str())).to_owned(),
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
            split: self.split(&self.entries_on(self.today)),
            needs: self.needs(),
            can_track: self.tracks(),
        }
    }

    /// Weeks to approve, then the newest word to them, milestones in danger by day, and budgets
    /// that are gone, the worst first.
    fn needs(&self) -> Vec<Need> {
        let mut people: Vec<Person> = Vec::new();
        for week in self.sent_weeks() {
            if !people.contains(&week.user) {
                people.push(week.user);
            }
        }
        let weeks = (!people.is_empty()).then_some(Need::Weeks { people });

        let word = self.inbox().items.into_iter().find(|item| {
            let to_them = matches!(
                item.kind,
                InboxKind::Mention | InboxKind::Named | InboxKind::Answered
            );
            !item.read && to_them
        });
        let word = word.map(|item| Need::Word {
            item: Box::new(item),
        });

        let live = self.live();
        let planned = live
            .iter()
            .filter(|row| self.may(row.id, None, Action::PlanTimeline));
        let mut late: Vec<_> = planned
            .filter_map(|row| Some((self.risk(row.id)?, super::project_ref(row))))
            .collect();
        late.sort_by_key(|(risk, _)| risk.milestone.day);
        let late = late
            .into_iter()
            .map(|(risk, project)| Need::Late { risk, project });

        let over = |row: &&&_| self.used(row).is_some_and(|(used, _)| used.is_over());
        let mut over: Vec<_> = live
            .iter()
            .filter(over)
            .map(|row| self.standing(row))
            .collect();
        over.sort_by_key(|standing| Reverse(standing.used));
        let over = over.into_iter().map(|standing| Need::Budget { standing });

        weeks
            .into_iter()
            .chain(word)
            .chain(late)
            .chain(over)
            .collect()
    }

    pub(crate) fn inbox(&self) -> InboxData {
        let tasks = self.model.inbox().into_iter();
        let notices = self.model.chat_notices().into_iter();
        let mut items: Vec<_> = tasks
            .filter_map(|row| self.about_task(row))
            .chain(notices.filter_map(|row| self.about_message(row)))
            .chain(
                self.model
                    .week_notices()
                    .filter_map(|row| self.about_week(row)),
            )
            .chain(
                (self.model.renewal_notices())
                    .filter_map(|(row, paid)| self.about_renewal(row, paid)),
            )
            .collect();
        items.sort_by_key(|item| Reverse((item.created_ms, item.id)));
        let unread = items.iter().filter(|item| !item.read).count();
        InboxData { items, unread }
    }

    fn about_task(&self, row: &NotificationRow) -> Option<InboxItem> {
        let comment = row.comment.and_then(|id| self.model.comment(id));
        Some(InboxItem {
            id: row.id,
            kind: match row.kind {
                NotificationKind::Mention => InboxKind::Mention,
                NotificationKind::Assigned => InboxKind::Assigned,
                NotificationKind::Comment => InboxKind::Commented,
                NotificationKind::Moved => InboxKind::Moved,
                NotificationKind::PullOpened => InboxKind::PullOpened,
                NotificationKind::PullMerged => InboxKind::PullMerged,
                NotificationKind::PullClosed => InboxKind::PullClosed,
                NotificationKind::Unknown => return None,
            },
            actor: row.actor.and_then(|user| self.person(user)),
            task: Some(self.known(row.issue)?),
            message: None,
            week: None,
            renewal: None,
            text: comment
                .filter(|comment| !comment.archived)
                .map_or_else(String::new, |comment| one_line(&comment.body_md)),
            created_ms: row.created_ms,
            read: row.read,
        })
    }

    fn about_message(&self, row: &ChatNoticeRow) -> Option<InboxItem> {
        let message = self.model.message(row.message);
        Some(InboxItem {
            id: row.id,
            kind: match row.kind {
                ChatNoticeKind::Mention => InboxKind::Named,
                ChatNoticeKind::Reply => InboxKind::Answered,
                ChatNoticeKind::Shout => InboxKind::Shouted,
                ChatNoticeKind::MissedCall => InboxKind::Called,
                ChatNoticeKind::Reminder => InboxKind::Reminded,
                ChatNoticeKind::Unknown => return None,
            },
            actor: self.person(row.actor),
            task: None,
            message: Some(Place {
                channel: row.channel,
                name: self
                    .model
                    .channel(row.channel)
                    .map_or_else(|| "a channel".into(), |channel| self.chat_name(channel)),
                thread: row.thread,
                message: Some(row.message),
            }),
            week: None,
            renewal: None,
            text: message.map_or_else(String::new, |message| self.said(message)),
            created_ms: row.created_ms,
            read: self.model.notice_read(row),
        })
    }

    fn about_week(&self, row: &WeekNoticeRow) -> Option<InboxItem> {
        let kind = match row.kind {
            WeekNoticeKind::Submitted => InboxKind::WeekSent,
            WeekNoticeKind::Approved => InboxKind::WeekApproved,
            WeekNoticeKind::Rejected => InboxKind::WeekReturned,
            WeekNoticeKind::Unknown => return None,
        };
        let week = self.model.week_approval(row.owner, row.week_start);
        let returned = week.filter(|_| kind == InboxKind::WeekReturned);
        Some(InboxItem {
            id: row.id,
            kind,
            actor: self.person(row.actor),
            task: None,
            message: None,
            week: Some(WeekRef {
                monday: row.week_start,
                approval: approval(week),
            }),
            renewal: None,
            text: returned.map_or_else(String::new, |week| one_line(&week.note)),
            created_ms: row.created_ms,
            read: row.read,
        })
    }
}

/// Characters of a comment or message in a list.
const LINE_MAX: usize = 160;

/// The first line of Markdown that says something, without the marks of a heading, quote or list.
pub(crate) fn one_line(markdown: &str) -> String {
    let lines = markdown
        .lines()
        .map(|line| line.trim_start_matches(['#', '>', '-', '*', ' ']).trim());
    let first = lines.into_iter().find(|line| !line.is_empty());
    first.unwrap_or_default().chars().take(LINE_MAX).collect()
}

#[cfg(test)]
mod tests;
