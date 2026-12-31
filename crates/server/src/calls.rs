//! Ringing, and the calls it begins: who rings whom, how each ring ended, and the line in the
//! channel that says how a call went. Who may ring, and what the one called gets, is decided by
//! `domain`. The database holds it all, so a restart loses nothing; who is in a call is kept in
//! `presence`. What someone's devices did stays here: the caller gets only what `going` says.
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    convert::Infallible,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{Json, extract::State};
use domain::{
    Called, ChannelId, ChannelKind, ChosenStatus, Going, MessageId, Notify, RING_MS, RINGS_AT_ONCE,
    RINGS_PAUSE_MS, RINGS_WITHIN_MS, Ringing, RingsFrom, UserId, WorkspaceId, can_call_people,
    can_post, can_read_channel, can_ring, direct_channel, has_calls, is_direct, rings_again_at,
    short_answer,
};
use protocol::{
    AnswerRing, CallRecord, CallState, Change, InCall, NotRung, Op, RingComing, RingGoing,
    RingPeople, RingState, Rings, RingsFromRow, Row, Rung, StopRing, WhyNotRung,
};
use sqlx::PgPool;
use tokio::sync::Notify as Bell;
use uuid::Uuid;

use crate::{
    MutationError,
    api::ApiError,
    chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    mutate,
    presence::AGAIN,
    push::PhoneRing,
    sync::{Hub, Writer},
    voice,
};

/// How many calls one person begins in a conversation within ten minutes.
const BEGUN_MOST: i64 = 10;
/// What the line about a call says at first, for apps that know no such lines.
const STARTED: &str = "Started a call";
const MISSED: &str = "Missed call";
/// How long after its call ended a caller is still told how a ring went.
const TOLD_FOR_MS: i64 = 60_000;
/// How long until the calls of a workspace are looked at again after that failed.
const RETRY: Duration = Duration::from_secs(5);

/// The workspaces whose calls may have changed.
#[derive(Default)]
pub(crate) struct Soon {
    workspaces: Mutex<HashSet<WorkspaceId>>,
    asked: Bell,
}

impl Soon {
    /// Has the calls of a workspace looked at now: someone came or left, or may not be there.
    pub(crate) fn look_at(&self, workspace: WorkspaceId) {
        self.workspaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(workspace);
        self.asked.notify_one();
    }

    fn take(&self) -> HashSet<WorkspaceId> {
        let mut asked = self
            .workspaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *asked)
    }
}

/// What someone chose about being reached.
#[derive(Debug, Clone, Copy, Default)]
struct Chosen {
    /// They chose Do not disturb.
    quiet: bool,
    /// Until then, if they said when.
    until_ms: Option<i64>,
    /// They chose to appear offline.
    hidden: bool,
}

impl Chosen {
    fn of(status: &ChosenStatus, now_ms: i64) -> Self {
        let quiet = status.quiet(now_ms);
        Self {
            quiet,
            until_ms: status.until_ms.filter(|_| quiet),
            hidden: status.hidden(now_ms),
        }
    }
}

fn rings_from(stored: &str) -> Result<RingsFrom, DbError> {
    match stored {
        "all" => Ok(RingsFrom::All),
        "shared" => Ok(RingsFrom::Shared),
        "nobody" => Ok(RingsFrom::Nobody),
        _ => Err(DbError::Stored("whose calls ring")),
    }
}

pub(crate) const fn rings_from_sql(from: RingsFrom) -> &'static str {
    match from {
        RingsFrom::All => "all",
        RingsFrom::Shared => "shared",
        RingsFrom::Nobody => "nobody",
    }
}

pub(crate) async fn rings_from_row(tx: &mut Tx, user: UserId) -> Result<RingsFromRow, DbError> {
    let stored = sqlx::query_scalar!(
        "SELECT rings_from FROM memberships WHERE user_id = $1",
        user.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(RingsFromRow {
        user,
        from: rings_from(&stored)?,
    })
}

const fn ringing_sql(ringing: Ringing) -> &'static str {
    match ringing {
        Ringing::Loud => "loud",
        Ringing::Soft => "soft",
        Ringing::Silent => "silent",
        Ringing::Quiet => "quiet",
    }
}

/// How a ring ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Accepted,
    Declined,
    Missed,
    /// The caller gave up.
    Stopped,
    /// One of the two may not be in the call any more.
    Gone,
}

impl Ended {
    const fn sql(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Declined => "declined",
            Self::Missed => "missed",
            Self::Stopped => "stopped",
            Self::Gone => "gone",
        }
    }
}

/// The calls behind these messages, by message.
pub(crate) async fn records(
    tx: &mut Tx,
    messages: &[Uuid],
) -> Result<HashMap<Uuid, CallRecord>, DbError> {
    let found = sqlx::query!(
        r#"SELECT c.message_id AS "message_id!", c.ended_at IS NOT NULL AS "over!",
               (extract(epoch FROM c.began_at) * 1000)::bigint AS "began_ms!",
               (extract(epoch FROM c.met_at) * 1000)::bigint AS met_ms,
               (extract(epoch FROM c.ended_at) * 1000)::bigint AS ended_ms,
               ARRAY(SELECT p.user_id FROM call_people p WHERE p.call_id = c.id
                     ORDER BY p.came_at, p.user_id) AS "people!"
           FROM calls c WHERE c.message_id = ANY($1)"#,
        messages
    )
    .fetch_all(&mut **tx)
    .await?;
    let calls = found.into_iter().map(|call| {
        let state = match (call.over, call.met_ms) {
            (false, _) => CallState::Runs,
            (true, Some(_)) => CallState::Over,
            (true, None) => CallState::Missed,
        };
        let record = CallRecord {
            state,
            began_ms: call.began_ms,
            met_ms: call.met_ms,
            ended_ms: call.ended_ms,
            people: call.people.into_iter().map(UserId::from_uuid).collect(),
        };
        (call.message_id, record)
    });
    Ok(calls.collect())
}

/// Forgets who rang whom after a day, and calls whose line in the channel is gone.
pub(crate) async fn purge(tx: &mut Tx) -> Result<(), DbError> {
    sqlx::query!(
        "DELETE FROM rings WHERE until < now() - interval '1 day' AND ended_at IS NOT NULL"
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM call_people p USING calls c \
         WHERE c.id = p.call_id AND c.message_id IS NULL AND c.ended_at < now() - interval '1 day'"
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM calls WHERE message_id IS NULL AND ended_at < now() - interval '1 day' \
             AND NOT EXISTS (SELECT 1 FROM rings r WHERE r.call_id = calls.id)"
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// What rings for `user` and whom they ring, as far as they may know.
pub(crate) async fn rings_of(tx: &mut Tx, user: UserId) -> Result<Rings, DbError> {
    // Read before the rings: what changes in between comes with a later message.
    let now_ms = clock(tx).await?;
    let found = sqlx::query!(
        r#"SELECT DISTINCT ON (c.channel_id) c.channel_id, r.by_id, r.how = 'soft' AS "soft!",
               (extract(epoch FROM r.at) * 1000)::bigint AS "at_ms!",
               (extract(epoch FROM r.until) * 1000)::bigint AS "until_ms!"
           FROM rings r JOIN calls c ON c.id = r.call_id
           WHERE r.user_id = $1 AND r.ended_at IS NULL AND r.how IN ('loud', 'soft')
             AND r.until > clock_timestamp()
           ORDER BY c.channel_id, r.at"#,
        user.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut coming: Vec<(i64, RingComing)> = (found.into_iter())
        .map(|ring| {
            let coming = RingComing {
                channel: ChannelId::from_uuid(ring.channel_id),
                by: UserId::from_uuid(ring.by_id),
                until_ms: ring.until_ms,
                soft: ring.soft,
            };
            (ring.at_ms, coming)
        })
        .collect();
    coming.sort_by_key(|&(at_ms, _)| at_ms);
    Ok(Rings {
        now_ms,
        coming: coming.into_iter().map(|(_, ring)| ring).collect(),
        going: going(tx, user, now_ms).await?,
    })
}

/// How each last ring of `by` went. Whoever was not rung at all, or could not be reached, looks as
/// if it rang there until its end.
async fn going(tx: &mut Tx, by: UserId, now_ms: i64) -> Result<Vec<RingGoing>, DbError> {
    let found = sqlx::query!(
        r#"SELECT DISTINCT ON (c.channel_id, r.user_id) c.channel_id, r.user_id, r.answer, r.said,
               r.in_call, r.how = 'quiet' AS "quiet!",
               (extract(epoch FROM r.until) * 1000)::bigint AS "until_ms!",
               (extract(epoch FROM r.quiet_until) * 1000)::bigint AS quiet_until_ms
           FROM rings r JOIN calls c ON c.id = r.call_id
           WHERE r.by_id = $1
             AND (c.ended_at IS NULL
                  OR c.ended_at > to_timestamp($2::bigint::float8 / 1000))
           ORDER BY c.channel_id, r.user_id, r.at DESC"#,
        by.as_uuid(),
        now_ms - TOLD_FOR_MS
    )
    .fetch_all(&mut **tx)
    .await?;
    let rings = found.into_iter().filter_map(|ring| {
        let state = match ring.answer.as_deref() {
            _ if ring.quiet => RingState::Quiet {
                until_ms: ring.quiet_until_ms,
            },
            Some("accepted") => RingState::Accepted,
            Some("declined") => RingState::Declined { said: ring.said },
            Some("stopped") => return None,
            _ if ring.until_ms > now_ms => RingState::Ringing,
            _ => RingState::NoAnswer,
        };
        Some(RingGoing {
            channel: ChannelId::from_uuid(ring.channel_id),
            user: UserId::from_uuid(ring.user_id),
            until_ms: ring.until_ms,
            state,
            in_call: ring.in_call,
        })
    });
    Ok(rings.collect())
}

pub(crate) async fn clock(tx: &mut Tx) -> Result<i64, DbError> {
    let now = sqlx::query_scalar!(
        r#"SELECT (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS "now!""#
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(now)
}

/// Someone who asks, and the sign-in they ask with.
type Me = (UserId, Option<Uuid>);

/// One change to the calls of a workspace: a transaction as its only writer, and whom to tell once
/// it is committed.
struct Desk<'a> {
    hub: &'a Hub,
    workspace: WorkspaceId,
    tx: Tx,
    writer: Writer,
    now_ms: i64,
    talking: HashMap<UserId, InCall>,
    changes: Vec<Change>,
    /// Whose rings are not as they were told.
    told: BTreeSet<UserId>,
    phones: Vec<PhoneRing>,
}

/// A ring that has not ended.
struct Open {
    id: Uuid,
    user: UserId,
    by: UserId,
    until_ms: i64,
    loud: bool,
}

/// A call that goes on.
struct Running {
    id: Uuid,
    channel: ChannelId,
    by: UserId,
    message: Option<Uuid>,
}

impl<'a> Desk<'a> {
    async fn open(hub: &'a Hub, pool: &PgPool, workspace: WorkspaceId) -> Result<Self, DbError> {
        let writer = hub.writer_soon(workspace).await?;
        let mut tx = db::begin_write(pool, workspace).await?;
        // After the lock, for which this may have waited.
        let now_ms = clock(&mut tx).await?;
        Ok(Self {
            hub,
            workspace,
            tx,
            writer,
            now_ms,
            talking: hub.in_calls_of(workspace),
            changes: Vec::new(),
            told: BTreeSet::new(),
            phones: Vec::new(),
        })
    }

    /// Commits, and tells everyone whom it is about.
    async fn close(self) -> Result<(), DbError> {
        if let Err(error) = self.tx.commit().await {
            // It may have committed all the same.
            self.writer.resync();
            return Err(error.into());
        }
        self.writer.publish(self.changes);
        for user in self.told {
            self.hub.tell_rings(self.workspace, user);
        }
        self.hub.ring_phones(self.workspace, self.phones);
        Ok(())
    }

    async fn log(&mut self, actor: UserId, row: Row, id: Uuid) -> Result<(), DbError> {
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            None,
            Some(actor),
            &row,
            id,
            "update",
        )
        .await?;
        self.changes.push(Change { sync_id, row });
        Ok(())
    }

    /// Runs one op of `me` within this change.
    async fn run(mut self, me: Me, op: Op) -> Result<Self, MutationError> {
        let (tx, made) = mutate::within(self.tx, self.workspace, me, op).await?;
        self.tx = tx;
        self.changes.extend(made);
        Ok(self)
    }

    async fn running(&mut self, channel: ChannelId) -> Result<Option<Running>, DbError> {
        let found = sqlx::query!(
            "SELECT id, by_id, message_id FROM calls WHERE channel_id = $1 AND ended_at IS NULL",
            channel.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(found.map(|call| Running {
            id: call.id,
            channel,
            by: UserId::from_uuid(call.by_id),
            message: call.message_id,
        }))
    }

    /// Begins the call of a channel, with its line there.
    async fn begin(
        &mut self,
        channel: ChannelId,
        by: UserId,
        began_ms: i64,
    ) -> Result<Running, DbError> {
        let line = Uuid::now_v7();
        sqlx::query!(
            "WITH numbered AS ( \
                 UPDATE channels SET message_counter = message_counter + 1 \
                 WHERE id = $2 RETURNING message_counter) \
             INSERT INTO messages (id, workspace_id, channel_id, author_id, number, body, event) \
             SELECT $1, $3, $2, $4, message_counter, $5, 'call' FROM numbered",
            line,
            channel.as_uuid(),
            self.workspace.as_uuid(),
            by.as_uuid(),
            STARTED
        )
        .execute(&mut *self.tx)
        .await?;
        let id = sqlx::query_scalar!(
            "INSERT INTO calls (workspace_id, channel_id, by_id, began_at, message_id) \
             VALUES ($1, $2, $3, to_timestamp($4::bigint::float8 / 1000), $5) RETURNING id",
            self.workspace.as_uuid(),
            channel.as_uuid(),
            by.as_uuid(),
            began_ms,
            line
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let call = Running {
            id,
            channel,
            by,
            message: Some(line),
        };
        self.log_line(&call).await?;
        Ok(call)
    }

    /// Logs the line about a call as it is now, in place of what was logged about it before.
    async fn log_line(&mut self, call: &Running) -> Result<(), DbError> {
        let Some(line) = call.message else {
            return Ok(());
        };
        sqlx::query!(
            "DELETE FROM change_log WHERE entity = 'message' AND entity_id = $1",
            line
        )
        .execute(&mut *self.tx)
        .await?;
        for message in chat::message_rows(&mut self.tx, &[line]).await? {
            self.log(call.by, Row::Message(message), line).await?;
        }
        Ok(())
    }

    /// The rings into a call that have not ended.
    async fn open_rings(&mut self, call: Uuid) -> Result<Vec<Open>, DbError> {
        let found = sqlx::query!(
            r#"SELECT id, user_id, by_id, how = 'loud' AS "loud!",
                   (extract(epoch FROM until) * 1000)::bigint AS "until_ms!"
               FROM rings WHERE call_id = $1 AND ended_at IS NULL"#,
            call
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let rings = found.into_iter().map(|ring| Open {
            id: ring.id,
            user: UserId::from_uuid(ring.user_id),
            by: UserId::from_uuid(ring.by_id),
            until_ms: ring.until_ms,
            loud: ring.loud,
        });
        Ok(rings.collect())
    }

    async fn end_ring(
        &mut self,
        call: &Running,
        ring: &Open,
        ended: Ended,
        said: &str,
    ) -> Result<(), DbError> {
        sqlx::query!(
            "UPDATE rings SET answer = $2, said = $3, \
                 ended_at = to_timestamp($4::bigint::float8 / 1000) WHERE id = $1",
            ring.id,
            ended.sql(),
            said,
            self.now_ms
        )
        .execute(&mut *self.tx)
        .await?;
        self.told.extend([ring.user, ring.by]);
        // A phone ends it by its own clock when the time is up.
        if ring.loud && ended != Ended::Missed {
            self.phones.push(PhoneRing {
                user: ring.user,
                by: ring.by,
                channel: call.channel,
                until_ms: ring.until_ms,
                stops: true,
            });
        }
        if matches!(ended, Ended::Missed | Ended::Stopped) {
            self.notice_missed(call, ring).await?;
        }
        Ok(())
    }

    /// Puts a missed call in someone's Inbox. A second one into the same call takes the place of
    /// the first, unread again.
    async fn notice_missed(&mut self, call: &Running, ring: &Open) -> Result<(), DbError> {
        let Some(line) = call.message else {
            return Ok(());
        };
        let id = sqlx::query_scalar!(
            "INSERT INTO notifications (id, workspace_id, user_id, kind, message_id, actor_id) \
             VALUES ($1, $2, $3, 'missed_call', $4, $5) \
             ON CONFLICT (message_id, user_id) WHERE message_id IS NOT NULL \
                 DO UPDATE SET created_at = now(), read_at = NULL, actor_id = EXCLUDED.actor_id \
             RETURNING id",
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            ring.user.as_uuid(),
            line,
            ring.by.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        for notice in chat::notice_rows(&mut self.tx, ring.user, Some(&[id])).await? {
            self.log(ring.by, Row::ChatNotice(notice), id).await?;
        }
        Ok(())
    }

    /// Rings `user` into a channel, or says why nothing is tried.
    async fn ring(
        &mut self,
        me: Me,
        channel: ChannelId,
        user: UserId,
        status: &impl Fn(UserId, i64) -> Chosen,
    ) -> Result<Option<WhyNotRung>, DbError> {
        let there = self.talking.get(&user);
        if there.is_some_and(|call| call.channel == channel) {
            return Ok(Some(WhyNotRung::InThisCall));
        }
        let by = me.0;
        if let Some(call) = self.running(channel).await? {
            let (open, over): (Vec<_>, Vec<_>) = (self.open_rings(call.id).await?.into_iter())
                .partition(|ring| ring.until_ms > self.now_ms);
            for ring in over {
                self.end_ring(&call, &ring, Ended::Missed, "").await?;
            }
            // They ring this person at the same moment: one call, and both are in it.
            if let Some(theirs) = open.iter().find(|ring| ring.by == user && ring.user == by) {
                self.end_ring(&call, theirs, Ended::Accepted, "").await?;
                return Ok(Some(WhyNotRung::InThisCall));
            }
            if open.iter().any(|ring| ring.by == by && ring.user == user) {
                return Ok(None);
            }
        }
        if !self.may_ring(me, channel, user).await? {
            return Ok(Some(WhyNotRung::NotInChannel));
        }
        if let Some(again_ms) = rings_again_at(&self.rang(by, user).await?, self.now_ms) {
            return Ok(Some(WhyNotRung::TooOften { again_ms }));
        }
        let chosen = status(user, self.now_ms);
        let called = self.called(channel, by, user, chosen).await?;
        let call = if let Some(call) = self.running(channel).await? {
            call
        } else {
            let began = self.hub.began(self.workspace, channel);
            let began = began.unwrap_or(self.now_ms);
            self.begin(channel, by, began).await?
        };
        self.insert(&call, by, called, (user, chosen.until_ms))
            .await?;
        Ok(None)
    }

    async fn insert(
        &mut self,
        call: &Running,
        by: UserId,
        called: Called,
        (user, quiet_until_ms): (UserId, Option<i64>),
    ) -> Result<(), DbError> {
        let (how, until_ms) = (called.ringing(), self.now_ms + RING_MS);
        let id = sqlx::query_scalar!(
            "INSERT INTO rings (workspace_id, call_id, user_id, by_id, at, until, how, \
                 quiet_until, in_call) \
             VALUES ($1, $2, $3, $4, to_timestamp($5::bigint::float8 / 1000), \
                 to_timestamp($6::bigint::float8 / 1000), $7, \
                 to_timestamp($8::bigint::float8 / 1000), $9) \
             RETURNING id",
            self.workspace.as_uuid(),
            call.id,
            user.as_uuid(),
            by.as_uuid(),
            self.now_ms,
            until_ms,
            ringing_sql(how),
            quiet_until_ms.filter(|_| how == Ringing::Quiet),
            called.told_in_call()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        self.told.extend([user, by]);
        let ring = Open {
            id,
            user,
            by,
            until_ms,
            loud: how == Ringing::Loud,
        };
        match how {
            Ringing::Loud => self.phones.push(PhoneRing {
                user,
                by,
                channel: call.channel,
                until_ms,
                stops: false,
            }),
            // The caller was told before that nothing rings.
            Ringing::Quiet => self.end_ring(call, &ring, Ended::Missed, "").await?,
            Ringing::Soft | Ringing::Silent => {}
        }
        Ok(())
    }

    async fn may_ring(
        &mut self,
        (by, session): Me,
        channel: ChannelId,
        user: UserId,
    ) -> Result<bool, DbError> {
        let Some((actor, _)) = db::acting(&mut self.tx, by, session).await? else {
            return Ok(false);
        };
        let Some((other, _)) = db::actor(&mut self.tx, user).await? else {
            return Ok(false);
        };
        let here = chat::standing(&mut self.tx, channel, by).await?;
        let there = chat::standing(&mut self.tx, channel, user).await?;
        Ok(here
            .zip(there)
            .is_some_and(|(here, there)| can_ring(&actor, here.room, &other, there.room)))
    }

    /// When `by` rang `user` before, as far back as that matters.
    async fn rang(&mut self, by: UserId, user: UserId) -> Result<Vec<i64>, DbError> {
        let before = sqlx::query_scalar!(
            r#"SELECT (extract(epoch FROM at) * 1000)::bigint AS "at!" FROM rings
               WHERE by_id = $1 AND user_id = $2
                 AND at > to_timestamp($3::bigint::float8 / 1000)"#,
            by.as_uuid(),
            user.as_uuid(),
            self.now_ms - RINGS_WITHIN_MS - RINGS_PAUSE_MS
        )
        .fetch_all(&mut *self.tx)
        .await?;
        Ok(before)
    }

    /// What `user` chose, as it matters for a ring of `by` into `channel`.
    async fn called(
        &mut self,
        channel: ChannelId,
        by: UserId,
        user: UserId,
        chosen: Chosen,
    ) -> Result<Called, DbError> {
        let found = sqlx::query!(
            r#"SELECT m.rings_from, cm.notify AS "notify?",
                   coalesce(cm.rings_off, false) AS "rings_off!",
                   coalesce(cm.muted_until > now(), false) AS "muted!",
                   EXISTS (SELECT 1 FROM channel_members a
                           JOIN channel_members b ON b.channel_id = a.channel_id
                           JOIN channels c ON c.id = a.channel_id
                           WHERE a.user_id = $1 AND b.user_id = $2 AND c.kind <> 'direct'
                             -- Not one the caller made just to ring them.
                             AND (c.creator_id IS DISTINCT FROM $2 OR c.created_at < now() - interval '1 day')
                             AND c.archived_at IS NULL) AS "shares!"
               FROM memberships m
               LEFT JOIN channel_members cm ON cm.channel_id = $3 AND cm.user_id = m.user_id
               WHERE m.user_id = $1"#,
            user.as_uuid(),
            by.as_uuid(),
            channel.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let hears = found.notify.as_deref();
        let hears = hears.map(|stored| chat::hears(stored, found.muted));
        Ok(Called {
            quiet: chosen.quiet,
            hidden: chosen.hidden,
            in_call: self.talking.contains_key(&user),
            from: rings_from(&found.rings_from)?,
            shares_channel: found.shares,
            muted: found.rings_off || hears.transpose()? == Some(Notify::Nothing),
        })
    }

    /// How many people `by` rings now, besides these in this channel: asked for twice they are
    /// rung once.
    async fn rings_besides(
        &mut self,
        by: UserId,
        channel: ChannelId,
        users: &[UserId],
    ) -> Result<usize, DbError> {
        let users: Vec<Uuid> = users.iter().map(|user| user.as_uuid()).collect();
        let many = sqlx::query_scalar!(
            r#"SELECT count(*) AS "many!" FROM rings r JOIN calls c ON c.id = r.call_id
               WHERE r.by_id = $1 AND r.ended_at IS NULL AND r.until > clock_timestamp()
                 AND NOT (c.channel_id = $2 AND r.user_id = ANY($3))"#,
            by.as_uuid(),
            channel.as_uuid(),
            &users
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(usize::try_from(many).unwrap_or(usize::MAX))
    }

    /// Whether the last ring for `user` into the call of a channel ended like this.
    async fn answered(
        &mut self,
        user: UserId,
        channel: ChannelId,
        ended: Ended,
    ) -> Result<bool, DbError> {
        let last = sqlx::query_scalar!(
            "SELECT r.answer FROM rings r JOIN calls c ON c.id = r.call_id \
             WHERE r.user_id = $1 AND c.channel_id = $2 AND c.ended_at IS NULL \
             ORDER BY r.at DESC LIMIT 1",
            user.as_uuid(),
            channel.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(last.flatten().as_deref() == Some(ended.sql()))
    }

    /// Brings calls and rings in line with who is where and what time it is now. When to look
    /// again, if nothing happens before. Someone is waited for in the calls of `awaited`. While
    /// this server is new that is every call from before it, until somebody is `back` there.
    async fn look(
        &mut self,
        awaited: &HashSet<ChannelId>,
        mut back: Option<&mut HashSet<ChannelId>>,
    ) -> Result<Option<i64>, DbError> {
        self.find_begun().await?;
        let running = sqlx::query!(
            r#"SELECT id, channel_id, by_id, message_id, stopped, met_at IS NOT NULL AS "met!",
                   (extract(epoch FROM began_at) * 1000)::bigint AS "began_ms!",
                   ARRAY(SELECT user_id FROM call_people p WHERE p.call_id = calls.id) AS "people!",
                   (SELECT (extract(epoch FROM max(r.ended_at)) * 1000)::bigint FROM rings r
                    WHERE r.call_id = calls.id AND r.answer = 'accepted'
                      AND NOT EXISTS (SELECT 1 FROM call_people p
                                      WHERE p.call_id = r.call_id AND p.user_id = r.user_id)
                   ) AS accepted_ms
               FROM calls WHERE ended_at IS NULL"#
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut next = None;
        for found in running {
            let call = Running {
                id: found.id,
                channel: ChannelId::from_uuid(found.channel_id),
                by: UserId::from_uuid(found.by_id),
                message: found.message_id,
            };
            let here = self.here(call.channel);
            self.count_in(&call, &here, (&found.people, found.met))
                .await?;
            let before = back.as_deref_mut().is_some_and(|back| {
                if !here.is_empty() {
                    back.insert(call.channel);
                }
                !found.people.is_empty() && !back.contains(&call.channel)
            });
            let returns = awaited.contains(&call.channel) || before;
            let left = here.is_empty() && !returns && !found.people.is_empty();
            let rings_until_ms = self.look_at_rings(&call, &here, left).await?;
            let going = Going {
                alive: !here.is_empty() || returns,
                was_alive: !found.people.is_empty(),
                stopped: found.stopped,
                began_ms: found.began_ms,
                rings_until_ms,
                accepted_ms: found.accepted_ms,
            };
            let ends = going.open_until();
            if ends.is_some_and(|until| until <= self.now_ms) {
                self.end(&call, found.met).await?;
                continue;
            }
            let gone = (here.is_empty() && returns)
                .then(|| self.now_ms + i64::try_from(AGAIN.as_millis()).unwrap_or(i64::MAX));
            let times = [next, ends, rings_until_ms, gone];
            next = times.into_iter().flatten().min();
        }
        Ok(next)
    }

    /// Who is in the call of a channel, in the order they came.
    fn here(&self, channel: ChannelId) -> Vec<UserId> {
        let talkers = self.talking.values();
        let mut here: Vec<_> = talkers
            .filter(|talker| talker.channel == channel)
            .map(|talker| (talker.since_ms, talker.user))
            .collect();
        here.sort_unstable();
        here.into_iter().map(|(_, user)| user).collect()
    }

    /// A conversation of two has a call as soon as one of them is in it, rung or not.
    async fn find_begun(&mut self) -> Result<(), DbError> {
        let talkers = self.talking.values().filter(|t| is_direct(t.channel));
        let mut begun: Vec<(i64, ChannelId, UserId)> = talkers
            .map(|talker| (talker.since_ms, talker.channel, talker.user))
            .collect();
        begun.sort_unstable();
        for (since_ms, channel, user) in begun {
            if self.running(channel).await?.is_none() && self.may_begin(channel, user).await? {
                self.begin(channel, user, since_ms).await?;
            }
        }
        Ok(())
    }

    /// Whether `user` may write the line a new call leaves in a conversation. Whoever may not is
    /// still heard in a call that someone else begins.
    async fn may_begin(&mut self, channel: ChannelId, user: UserId) -> Result<bool, DbError> {
        let Some((actor, _)) = db::actor(&mut self.tx, user).await? else {
            return Ok(false);
        };
        let Some(standing) = chat::standing(&mut self.tx, channel, user).await? else {
            return Ok(false);
        };
        if !can_post(&actor, standing.room) {
            return Ok(false);
        }
        let lately = sqlx::query_scalar!(
            r#"SELECT count(*) AS "lately!" FROM calls
               WHERE channel_id = $1 AND by_id = $2 AND began_at > now() - interval '10 minutes'"#,
            channel.as_uuid(),
            user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(lately < BEGUN_MOST)
    }

    /// Writes down who came, and since when there are two.
    async fn count_in(
        &mut self,
        call: &Running,
        here: &[UserId],
        (before, met): (&[Uuid], bool),
    ) -> Result<(), DbError> {
        for user in here.iter().filter(|user| !before.contains(&user.as_uuid())) {
            sqlx::query!(
                "INSERT INTO call_people (workspace_id, call_id, user_id, came_at) \
                 VALUES ($1, $2, $3, clock_timestamp()) ON CONFLICT DO NOTHING",
                self.workspace.as_uuid(),
                call.id,
                user.as_uuid()
            )
            .execute(&mut *self.tx)
            .await?;
        }
        if !met && here.len() > 1 {
            sqlx::query!(
                "UPDATE calls SET met_at = to_timestamp($2::bigint::float8 / 1000) WHERE id = $1",
                call.id,
                self.now_ms
            )
            .execute(&mut *self.tx)
            .await?;
            self.log_line(call).await?;
        }
        Ok(())
    }

    /// Ends the rings into a call that are over; when the last of the others ends. Nobody is rung
    /// into a call that everyone `left`.
    async fn look_at_rings(
        &mut self,
        call: &Running,
        here: &[UserId],
        left: bool,
    ) -> Result<Option<i64>, DbError> {
        let mut last = None;
        for ring in self.open_rings(call.id).await? {
            let ended = if here.contains(&ring.user) {
                Ended::Accepted
            } else if ring.until_ms <= self.now_ms {
                Ended::Missed
            } else if left {
                Ended::Stopped
            } else if self.may_join(call.channel, ring.user).await?
                && self.may_join(call.channel, ring.by).await?
            {
                last = last.max(Some(ring.until_ms));
                continue;
            } else {
                Ended::Gone
            };
            self.end_ring(call, &ring, ended, "").await?;
        }
        Ok(last)
    }

    async fn may_join(&mut self, channel: ChannelId, user: UserId) -> Result<bool, DbError> {
        let access = voice::access(&mut self.tx, user, None, channel).await?;
        Ok(access.is_some())
    }

    async fn end(&mut self, call: &Running, met: bool) -> Result<(), DbError> {
        sqlx::query!(
            "UPDATE calls SET ended_at = to_timestamp($2::bigint::float8 / 1000) WHERE id = $1",
            call.id,
            self.now_ms
        )
        .execute(&mut *self.tx)
        .await?;
        let Some(line) = call.message else {
            return Ok(());
        };
        let text = if met {
            self.how_it_went(line).await?
        } else {
            MISSED.to_owned()
        };
        sqlx::query!("UPDATE messages SET body = $2 WHERE id = $1", line, text)
            .execute(&mut *self.tx)
            .await?;
        self.log_line(call).await
    }

    /// "Call · 24 minutes · Aisha, Ravi", for apps that know no lines about calls.
    async fn how_it_went(&mut self, line: Uuid) -> Result<String, DbError> {
        let record = records(&mut self.tx, &[line]).await?.remove(&line);
        let record = record.ok_or(DbError::Stored("call"))?;
        let from = record.met_ms.unwrap_or(record.began_ms);
        let minutes = (self.now_ms - from) / 60_000;
        let lasted = match minutes {
            ..1 => "less than a minute".to_owned(),
            1 => "1 minute".to_owned(),
            _ => format!("{minutes} minutes"),
        };
        let mut names = Vec::new();
        for user in record.people {
            if let Some(member) = db::member_row(&mut self.tx, user).await? {
                names.push(member.name);
            }
        }
        Ok(format!("Call · {lasted} · {}", names.join(", ")))
    }
}

/// Strangers never queue on, or add a channel for, a workspace they are not in.
async fn let_in(pool: &PgPool, workspace: WorkspaceId, me: Me) -> Result<(), ApiError> {
    let mut tx = db::begin_read(pool, workspace).await?;
    let member = db::acting(&mut tx, me.0, me.1).await?;
    tx.commit().await.map_err(DbError::from)?;
    member.map(drop).ok_or(ApiError::NotMember)
}

fn refused(error: MutationError) -> ApiError {
    match error {
        MutationError::Rejected(code) => ApiError::Rejected(code),
        MutationError::Db(error) => ApiError::Db(error),
    }
}

/// `POST /calls/ring`.
pub(crate) async fn ring(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<RingPeople>,
) -> Result<Json<Rung>, ApiError> {
    let hub = &state.hub;
    let me = (session.user, Some(session.id));
    let_in(&state.pool, ask.workspace, me).await?;
    let known = hub.statuses(&state.pool, ask.workspace).await?;
    let status = |user, now_ms| Chosen::of(&known(user), now_ms);
    let rung = ring_people(hub, &state.pool, me, &ask, status).await?;
    Ok(Json(rung))
}

async fn ring_people(
    hub: &Hub,
    pool: &PgPool,
    me: Me,
    ask: &RingPeople,
    status: impl Fn(UserId, i64) -> Chosen,
) -> Result<Rung, ApiError> {
    if hub.voice().is_none() {
        return Err(ApiError::NoVoice);
    }
    let mut users = ask.users.clone();
    users.sort_unstable();
    users.dedup();
    if users.is_empty() || users.len() > RINGS_AT_ONCE || users.contains(&me.0) {
        return Err(ApiError::Invalid("users"));
    }
    let mut desk = Desk::open(hub, pool, ask.workspace).await?;
    if let Some(op) = first_op(&mut desk, me.0, ask, &users).await? {
        desk = desk.run(me, op).await.map_err(refused)?;
    }
    let (actor, _) = db::acting(&mut desk.tx, me.0, me.1)
        .await?
        .ok_or(ApiError::NotMember)?;
    let found = chat::standing(&mut desk.tx, ask.channel, me.0)
        .await?
        .filter(|found| !found.archived && has_calls(found.room.kind, found.voice))
        .filter(|found| can_read_channel(&actor, found.room))
        .ok_or(ApiError::NotFound)?;
    if !can_call_people(&actor, found.room) {
        return Err(ApiError::Forbidden);
    }
    let others = desk.rings_besides(me.0, ask.channel, &users).await?;
    if others + users.len() > RINGS_AT_ONCE {
        return Err(ApiError::Invalid("users"));
    }
    let mut refused = Vec::new();
    for user in users {
        if let Some(why) = desk.ring(me, ask.channel, user, &status).await? {
            refused.push(NotRung { user, why });
        }
    }
    let rings = rings_of(&mut desk.tx, me.0).await?;
    // Before it is known whether it was committed, as it may be even if that fails.
    hub.calls().look_at(ask.workspace);
    desk.close().await?;
    Ok(Rung { rings, refused })
}

/// What has to be made before anybody can be rung: the conversation of two that never wrote, or
/// the channel of a new call.
async fn first_op(
    desk: &mut Desk<'_>,
    me: UserId,
    ask: &RingPeople,
    users: &[UserId],
) -> Result<Option<Op>, DbError> {
    let there = chat::standing(&mut desk.tx, ask.channel, me).await?;
    if there.is_some() {
        return Ok(None);
    }
    if let Some(name) = &ask.name {
        return Ok(Some(Op::CreateChannel {
            id: ask.channel,
            kind: ChannelKind::Private,
            name: name.clone(),
            topic: String::new(),
            members: users.to_vec(),
            voice: true,
        }));
    }
    let mut others = users.iter();
    let other = others.find(|&&user| direct_channel(me, user) == ask.channel);
    Ok(other.map(|&user| Op::OpenDirect { user }))
}

/// `POST /calls/stop`.
pub(crate) async fn stop(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<StopRing>,
) -> Result<Json<Rings>, ApiError> {
    let me = session.user;
    let_in(&state.pool, ask.workspace, (me, Some(session.id))).await?;
    let mut desk = Desk::open(&state.hub, &state.pool, ask.workspace).await?;
    db::acting(&mut desk.tx, me, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    if let Some(call) = desk.running(ask.channel).await? {
        for ring in desk.open_rings(call.id).await? {
            let mine = ring.by == me && ask.user.is_none_or(|user| user == ring.user);
            if mine && ring.until_ms > desk.now_ms {
                desk.end_ring(&call, &ring, Ended::Stopped, "").await?;
            }
        }
        if ask.user.is_none() && call.by == me {
            sqlx::query!("UPDATE calls SET stopped = true WHERE id = $1", call.id)
                .execute(&mut *desk.tx)
                .await?;
        }
    }
    let rings = rings_of(&mut desk.tx, me).await?;
    state.hub.calls().look_at(ask.workspace);
    desk.close().await?;
    Ok(Json(rings))
}

/// `POST /calls/answer`.
pub(crate) async fn answer(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<AnswerRing>,
) -> Result<Json<Rings>, ApiError> {
    let said = short_answer(&ask.said).map_err(|_| ApiError::Invalid("said"))?;
    let me = (session.user, Some(session.id));
    let_in(&state.pool, ask.workspace, me).await?;
    let mut desk = Desk::open(&state.hub, &state.pool, ask.workspace).await?;
    let (actor, _) = db::acting(&mut desk.tx, me.0, me.1)
        .await?
        .ok_or(ApiError::NotMember)?;
    let found = chat::standing(&mut desk.tx, ask.channel, me.0)
        .await?
        .filter(|found| can_read_channel(&actor, found.room))
        .ok_or(ApiError::NotFound)?;
    let (ended, said) = if ask.accept {
        (Ended::Accepted, "")
    } else {
        (Ended::Declined, said)
    };
    let mut now = false;
    if let Some(call) = desk.running(ask.channel).await? {
        for ring in desk.open_rings(call.id).await? {
            if ring.user == me.0 && ring.until_ms > desk.now_ms {
                desk.end_ring(&call, &ring, ended, said).await?;
                now = true;
            }
        }
    }
    // Another of their devices answered the same, or this one asks again.
    if !now && !desk.answered(me.0, ask.channel, ended).await? {
        return Err(ApiError::NotFound);
    }
    if now && !said.is_empty() && can_post(&actor, found.room) {
        let op = Op::PostMessage {
            id: MessageId::from_uuid(Uuid::now_v7()),
            channel: ask.channel,
            thread: None,
            text: said.to_owned(),
            mentions: Vec::new(),
            files: Vec::new(),
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        };
        desk = desk.run(me, op).await.map_err(refused)?;
    }
    let rings = rings_of(&mut desk.tx, me.0).await?;
    state.hub.calls().look_at(ask.workspace);
    desk.close().await?;
    Ok(Json(rings))
}

/// Looks at the calls of a workspace whenever something about them may have changed and when a ring
/// ends, for as long as the server runs.
pub(crate) async fn work(pool: PgPool, hub: Arc<Hub>) -> Infallible {
    if hub.voice().is_none() {
        match std::future::pending::<Infallible>().await {}
    }
    let started = Instant::now();
    let mut due: HashMap<WorkspaceId, Instant> = HashMap::new();
    let mut back = HashSet::new();
    // What the server before this one left open.
    loop {
        match everywhere(&pool).await {
            Ok(all) => {
                due.extend(all.into_iter().map(|workspace| (workspace, started)));
                break;
            }
            Err(error) => {
                tracing::warn!(%error, "calls from before the start were not looked at");
                tokio::time::sleep(RETRY).await;
            }
        }
    }
    loop {
        tokio::select! {
            () = hub.calls().asked.notified() => {}
            () = sleep_until(due.values().min().copied()) => {}
        }
        let now = Instant::now();
        let asked = hub.calls().take();
        due.extend(asked.into_iter().map(|workspace| (workspace, now)));
        let ready: Vec<WorkspaceId> = (due.iter())
            .filter(|&(_, &at)| at <= now)
            .map(|(&workspace, _)| workspace)
            .collect();
        for workspace in ready {
            due.remove(&workspace);
            let again = {
                let new = started.elapsed() < AGAIN;
                settle(&pool, &hub, workspace, new.then_some(&mut back)).await
            };
            let wait = again.unwrap_or_else(|error| {
                tracing::warn!(%error, "calls were not looked at");
                Some(RETRY)
            });
            due.extend(wait.map(|wait| (workspace, Instant::now() + wait)));
        }
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

/// Every workspace: without knowing one, only its nightly job can be read.
async fn everywhere(pool: &PgPool) -> Result<Vec<WorkspaceId>, DbError> {
    let ids = sqlx::query_scalar!("SELECT workspace_id FROM jobs WHERE kind = 'nightly'")
        .fetch_all(pool)
        .await?;
    Ok(ids.into_iter().map(WorkspaceId::from_uuid).collect())
}

/// Looks at the calls of one workspace; how long until it has to be looked at again.
async fn settle(
    pool: &PgPool,
    hub: &Hub,
    workspace: WorkspaceId,
    back: Option<&mut HashSet<ChannelId>>,
) -> Result<Option<Duration>, DbError> {
    let mut desk = Desk::open(hub, pool, workspace).await?;
    let awaited = hub.awaited(workspace);
    let next = desk.look(&awaited, back).await?;
    let now_ms = desk.now_ms;
    desk.close().await?;
    // Not before it, whatever the clocks round to.
    Ok(next.map(|at| Duration::from_millis(u64::try_from(at - now_ms).unwrap_or(0) + 5)))
}

#[cfg(test)]
mod tests;
