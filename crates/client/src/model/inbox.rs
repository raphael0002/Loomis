//! The Inbox and presence as the UI reads them.
use domain::{IssueId, NotificationId, UserId};
use protocol::{
    NotificationKind, NotificationRow, RenewalNoticeRow, WeekNoticeKind, WeekNoticeRow,
};

use super::{Model, Rows};

/// The optimistic effect of marking `ids` read or unread.
pub(super) fn mark(rows: &mut Rows, ids: &[NotificationId], read: bool) {
    for id in ids {
        if let Some(notification) = rows.notifications.get_mut(id) {
            notification.read = read;
        }
        if let Some(notice) = rows.chat_notices.get_mut(id) {
            notice.read = read;
        }
        if let Some(notice) = rows.week_notices.get_mut(id) {
            notice.read = read;
        }
        if let Some(notice) = rows.renewal_notices.get_mut(id) {
            notice.read = read;
        }
    }
}

impl Model {
    /// This user's notifications newest first, for issues of open projects this device has; kinds
    /// from a newer server are left out.
    pub fn inbox(&self) -> Vec<&NotificationRow> {
        let mut shown: Vec<&NotificationRow> = self.listed().collect();
        shown.sort_by_key(|n| std::cmp::Reverse((n.created_ms, n.id)));
        shown
    }

    /// This user's notifications about timesheet weeks, in no order; as [`Model::inbox`], without
    /// kinds from a newer server.
    pub fn week_notices(&self) -> impl Iterator<Item = &WeekNoticeRow> {
        let notices = self.shown.week_notices.values();
        notices.filter(|n| n.kind != WeekNoticeKind::Unknown)
    }

    /// The unread ones of [`Model::inbox`] about `issue`.
    pub fn unread_about(&self, issue: IssueId) -> Vec<NotificationId> {
        let about = self.listed().filter(|n| n.issue == issue && !n.read);
        about.map(|n| n.id).collect()
    }

    pub fn week_notice(&self, id: NotificationId) -> Option<&WeekNoticeRow> {
        self.shown.week_notices.get(&id)
    }

    pub fn renewal_notice(&self, id: NotificationId) -> Option<&RenewalNoticeRow> {
        self.shown.renewal_notices.get(&id)
    }

    /// How many of [`Model::inbox`], [`Model::week_notices`] and [`Model::renewal_notices`] are
    /// unread; the sidebar asks every frame, so no sorting.
    pub fn unread(&self) -> usize {
        self.listed().filter(|n| !n.read).count()
            + self.week_notices().filter(|n| !n.read).count()
            + self.renewal_notices().filter(|(n, _)| !n.read).count()
    }

    fn listed(&self) -> impl Iterator<Item = &NotificationRow> {
        self.shown.notifications.values().filter(|n| {
            let issue = self.issue(n.issue);
            n.kind != NotificationKind::Unknown && issue.is_some_and(|i| self.is_open(i.project))
        })
    }

    pub fn notification(&self, id: NotificationId) -> Option<&NotificationRow> {
        self.shown.notifications.get(&id)
    }

    /// Who else has `issue` open, in a stable order.
    pub fn viewers(&self, issue: IssueId) -> Vec<UserId> {
        let mut viewers: Vec<UserId> = self
            .presence
            .iter()
            .filter(|&(&user, &viewing)| viewing == issue && user != self.me)
            .map(|(&user, _)| user)
            .collect();
        viewers.sort_unstable();
        viewers
    }

    /// Where `user` looks now, as the server relays it.
    pub(crate) fn see(&mut self, user: UserId, viewing: Option<IssueId>) {
        match viewing {
            Some(issue) => self.presence.insert(user, issue),
            None => self.presence.remove(&user),
        };
    }

    /// Offline, nobody is known to look at anything or to type, and after a while nobody to be
    /// there; whether it has been that long.
    pub(crate) fn forget_presence(&mut self, now_ms: i64) -> bool {
        self.presence.clear();
        self.chat.forget_live();
        self.forget_statuses(now_ms)
    }
}
