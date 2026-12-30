//! Issue threads: comments and reactions as rows like any other, kept only for issues whose
//! history was loaded (they are not in snapshots), plus each issue's activity.
use std::collections::{HashMap, HashSet};

use domain::{CommentId, IssueId, REACTIONS, Reaction, UserId};
use protocol::{ActivityRow, CommentRow, Op, ReactionRow, Row};

use super::{Model, Rows};

/// What the server sent with an issue's history, besides its comments and reactions.
#[derive(Debug, Clone)]
pub struct History {
    /// Oldest first.
    pub activity: Vec<ActivityRow>,
    /// False when older activity, or a reaction, did not fit in the reply.
    pub complete: bool,
    /// The oldest comment loaded, while the server has older ones.
    older: Option<CommentId>,
    /// When the oldest comment loaded was written.
    since_ms: i64,
    /// Older comments were asked for and are not here yet.
    pub asked: bool,
    /// How many replies are on their way that only bring the newest activity.
    newer: u32,
}

impl History {
    pub fn has_older(&self) -> bool {
        self.older.is_some()
    }
}

/// One reply with an issue's history: its newest part, or the comments older than `before`.
#[derive(Default)]
pub(crate) struct Page {
    /// Oldest first.
    pub(crate) comments: Vec<CommentRow>,
    pub(crate) reactions: Vec<ReactionRow>,
    pub(crate) activity: Vec<ActivityRow>,
    pub(crate) complete: bool,
    pub(crate) before: Option<CommentId>,
    pub(crate) older: Option<CommentId>,
    pub(crate) cut: bool,
}

impl Model {
    /// `None` until the issue's history loads.
    pub fn history(&self, issue: IssueId) -> Option<&History> {
        self.histories.get(&issue)
    }

    /// The issue's comments, oldest first; ones being sent come last.
    pub fn comments(&self, issue: IssueId) -> Vec<&CommentRow> {
        let mut comments: Vec<&CommentRow> = self
            .shown
            .comments
            .values()
            .filter(|comment| comment.issue == issue)
            .collect();
        comments.sort_by_key(|comment| (comment.created_ms, comment.id));
        comments
    }

    pub fn comment(&self, id: CommentId) -> Option<&CommentRow> {
        self.shown.comments.get(&id)
    }

    /// Each reaction on `comment` with its count and whether it is this user's, in picker order.
    pub fn reactions(&self, comment: CommentId) -> Vec<(Reaction, usize, bool)> {
        tally(
            self.me,
            self.shown
                .reactions
                .iter()
                .filter(|&&(on, ..)| on == comment)
                .map(|&(_, user, reaction)| (user, reaction)),
        )
    }

    /// [`Model::reactions`] for every comment on `issue`, in one pass.
    pub fn reactions_on(&self, issue: IssueId) -> HashMap<CommentId, Vec<(Reaction, usize, bool)>> {
        let mut by_comment: HashMap<CommentId, Vec<(UserId, Reaction)>> = HashMap::new();
        for &(comment, user, reaction) in &self.shown.reactions {
            if self
                .shown
                .comments
                .get(&comment)
                .is_some_and(|c| c.issue == issue)
            {
                by_comment
                    .entry(comment)
                    .or_default()
                    .push((user, reaction));
            }
        }
        by_comment
            .into_iter()
            .map(|(comment, reactions)| (comment, tally(self.me, reactions.into_iter())))
            .collect()
    }

    /// Takes a page of the issue's thread, keeping this user's pending writes on top. The newest
    /// page replaces what was loaded; an older one goes before it, unless the thread was loaded
    /// anew after it was asked for: then there could be a gap between them.
    pub(crate) fn load_history(&mut self, issue: IssueId, page: Page) {
        // Older comments can be asked for; what was cut cannot.
        let complete = page.complete || (page.older.is_some() && !page.cut);
        let since_ms = page.comments.first().map_or(i64::MIN, |c| c.created_ms);
        if page.before.is_some() {
            let Some(history) = self.histories.get_mut(&issue) else {
                return;
            };
            if history.older != page.before {
                return;
            }
            history.complete &= complete;
            history.older = page.older;
            history.since_ms = since_ms;
            history.asked = false;
        } else if let Some(history) = (self.histories.get_mut(&issue)).filter(|h| h.newer > 0) {
            history.newer -= 1;
            history.activity = page.activity;
            history.complete &= complete;
        } else {
            for rows in [&mut self.confirmed, &mut self.shown] {
                forget(rows, issue);
            }
            let history = History {
                activity: page.activity,
                complete,
                older: page.older,
                since_ms,
                asked: false,
                newer: 0,
            };
            self.histories.insert(issue, history);
        }
        // One taken back while its comment was still on the server was never here to remove.
        let ids: HashSet<CommentId> = page.comments.iter().map(|c| c.id).collect();
        for rows in [&mut self.confirmed, &mut self.shown] {
            rows.reactions
                .retain(|(comment, _, _)| !ids.contains(comment));
        }
        let rows = page
            .comments
            .into_iter()
            .map(Row::Comment)
            .chain(page.reactions.into_iter().map(Row::Reaction));
        for row in rows {
            self.confirmed.put(row.clone());
            self.shown.put(row);
        }
        for pending in &self.pending {
            if matches!(
                pending.mutation.op,
                Op::CreateComment { .. }
                    | Op::EditComment { .. }
                    | Op::ArchiveComment { .. }
                    | Op::React { .. }
            ) {
                apply_comment_op(self.me, &mut self.shown, &pending.mutation.op);
            }
        }
    }

    /// Notes that `issue`'s newest activity is being asked for, so that the reply leaves the
    /// older comments as they are.
    pub(crate) fn ask_newer(&mut self, issue: IssueId) {
        if let Some(history) = self.histories.get_mut(&issue) {
            history.newer += 1;
        }
    }

    /// Notes that no reply for `issue` is on its way any more, as the connection is a new one.
    pub(crate) fn ask_anew(&mut self, issue: IssueId) {
        if let Some(history) = self.histories.get_mut(&issue) {
            history.newer = 0;
        }
    }

    /// Notes that `issue`'s older comments are being asked for: the `before` to ask with. `None`
    /// when there are none, or they are on their way.
    pub(crate) fn ask_older(&mut self, issue: IssueId) -> Option<CommentId> {
        let history = self.histories.get_mut(&issue).filter(|h| !h.asked)?;
        history.asked = history.older.is_some();
        history.older
    }

    /// Keeps only `issue`'s thread loaded; the rest are dropped until opened again.
    pub(crate) fn watch(&mut self, issue: Option<IssueId>) {
        let gone: Vec<IssueId> = self
            .histories
            .keys()
            .filter(|&&loaded| Some(loaded) != issue)
            .copied()
            .collect();
        for loaded in gone {
            self.histories.remove(&loaded);
            for rows in [&mut self.confirmed, &mut self.shown] {
                forget(rows, loaded);
            }
        }
    }

    /// Whether a streamed row belongs here: thread rows only for loaded histories, and a changed
    /// comment only if it is not among the older ones still on the server.
    pub(super) fn keeps(&self, row: &Row) -> bool {
        match row {
            Row::Comment(comment) => self
                .histories
                .get(&comment.issue)
                .is_some_and(|h| !h.has_older() || comment.created_ms >= h.since_ms),
            Row::Reaction(reaction) => self.histories.contains_key(&reaction.issue),
            Row::Message(message) => self.keeps_message(message),
            _ => true,
        }
    }
}

/// Counts reactions per kind in picker order, leaving out kinds nobody used.
fn tally(
    me: UserId,
    reactions: impl Iterator<Item = (UserId, Reaction)>,
) -> Vec<(Reaction, usize, bool)> {
    let mut counts = [(0, false); REACTIONS.len()];
    for (user, reaction) in reactions {
        let slot = REACTIONS.iter().position(|&kind| kind == reaction);
        if let Some((count, mine)) = slot.and_then(|slot| counts.get_mut(slot)) {
            *count += 1;
            *mine |= user == me;
        }
    }
    REACTIONS
        .iter()
        .zip(counts)
        .filter(|(_, (count, _))| *count > 0)
        .map(|(&reaction, (count, mine))| (reaction, count, mine))
        .collect()
}

/// Drops `issue`'s comments and the reactions on them.
fn forget(rows: &mut Rows, issue: IssueId) {
    let Rows {
        comments,
        reactions,
        ..
    } = rows;
    reactions.retain(|(comment, ..)| comments.get(comment).is_none_or(|c| c.issue != issue));
    comments.retain(|_, comment| comment.issue != issue);
}

/// The optimistic effect of a comment op. A pending comment has no server time yet, so it sorts
/// last until the server's row arrives.
pub(super) fn apply_comment_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::CreateComment {
            id,
            issue,
            parent,
            body_md,
        } => {
            let Some(project) = rows.issues.get(issue).map(|issue| issue.project) else {
                return;
            };
            rows.comments.entry(*id).or_insert_with(|| CommentRow {
                id: *id,
                issue: *issue,
                project,
                author: me,
                parent: *parent,
                body_md: body_md.trim().to_owned(),
                created_ms: i64::MAX,
                edited: false,
                archived: false,
            });
        }
        Op::EditComment { id, body_md } => {
            if let Some(comment) = rows.comments.get_mut(id) {
                body_md.trim().clone_into(&mut comment.body_md);
                comment.edited = true;
            }
        }
        Op::ArchiveComment { id, archived } => {
            if let Some(comment) = rows.comments.get_mut(id) {
                comment.archived = *archived;
            }
        }
        Op::React {
            comment,
            reaction,
            on,
        } => super::restore_set(&mut rows.reactions, (*comment, me, *reaction), *on),
        _ => {}
    }
}
