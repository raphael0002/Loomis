//! Issue threads: comments and reactions as rows like any other, kept only for issues whose
//! history was loaded (they are not in snapshots), plus each issue's activity.
use std::collections::HashMap;

use domain::{CommentId, IssueId, REACTIONS, Reaction, UserId};
use protocol::{ActivityRow, CommentRow, Op, ReactionRow, Row};

use super::{Model, Rows};

/// What the server sent with an issue's history, besides its comments and reactions.
#[derive(Debug, Clone)]
pub struct History {
    /// Oldest first.
    pub activity: Vec<ActivityRow>,
    /// False when older history did not fit in one reply.
    pub complete: bool,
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

    /// Replaces the issue's thread with the server's, keeping this user's pending writes on top.
    pub(crate) fn load_history(
        &mut self,
        issue: IssueId,
        comments: Vec<CommentRow>,
        reactions: Vec<ReactionRow>,
        activity: Vec<ActivityRow>,
        complete: bool,
    ) {
        for rows in [&mut self.confirmed, &mut self.shown] {
            forget(rows, issue);
        }
        self.histories.insert(issue, History { activity, complete });
        let rows = comments
            .into_iter()
            .map(Row::Comment)
            .chain(reactions.into_iter().map(Row::Reaction));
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

    /// Whether a streamed row belongs here: thread rows only for loaded histories.
    pub(super) fn keeps(&self, row: &Row) -> bool {
        match row {
            Row::Comment(comment) => self.histories.contains_key(&comment.issue),
            Row::Reaction(reaction) => self.histories.contains_key(&reaction.issue),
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
