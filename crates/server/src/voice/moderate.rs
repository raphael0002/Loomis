//! What moderators do to people in a call: taking away their microphone or what they hear, sending
//! them to another call, and ending their part in this one. Who may is decided by `domain`.
use std::sync::Arc;

use axum::{Json, extract::State, http::StatusCode};
use domain::{
    ChannelId, Held, Powers, UserId, can_read_channel, has_calls, powers_over, voice_has_room,
};
use protocol::{CallAction, ModerateCall};

use super::{Access, LiveKit, Place, access, room_name};
use crate::{
    api::ApiError,
    audit::{self, By, Kind},
    chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    presence::Limits,
    sync::Hub,
};

/// Someone in a call, as the one who acts on them stands to them.
struct Over {
    powers: Powers,
    name: String,
    /// The channel as the audit log calls it.
    called: String,
}

/// `POST /voice/moderate`.
pub(crate) async fn moderate(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<ModerateCall>,
) -> Result<StatusCode, ApiError> {
    let livekit = state.hub.voice().ok_or(ApiError::NoVoice)?;
    let by = By {
        user: session.user,
        session: Some(session.id),
    };
    let place = (ask.workspace, ask.channel);
    let mut tx = db::begin_read(&state.pool, ask.workspace).await?;
    let over = over(&mut tx, by, ask.channel, ask.user).await?;
    tx.commit().await?;
    if !over.powers.call {
        return Err(ApiError::Forbidden);
    }
    let gives = matches!(
        ask.action,
        CallAction::Mute { on: false } | CallAction::SoundOff { on: false }
    );
    // What was taken can be given back while they are away.
    if !gives && !is_there(livekit, &state.hub, place, ask.user).await? {
        return Err(ApiError::NotFound);
    }
    match ask.action {
        CallAction::Mute { on } => {
            let change = |limits: &mut Limits| limits.muted_by = on.then_some(by.user);
            let done = if on {
                "Muted"
            } else {
                "Gave the microphone back to"
            };
            limit(&state, livekit, &ask, by, &over, (change, done)).await?;
        }
        CallAction::SoundOff { on } => {
            let change = |limits: &mut Limits| limits.sound_off_by = on.then_some(by.user);
            let done = if on {
                "Turned off the sound of"
            } else {
                "Gave the sound back to"
            };
            limit(&state, livekit, &ask, by, &over, (change, done)).await?;
        }
        CallAction::Move { to } => send_on(&state, livekit, &ask, by, &over, to).await?,
        CallAction::Disconnect => {
            let what = format!("Took {} out of the call of {}", over.name, over.called);
            note(&state, place, by, &what).await?;
            state.hub.take_out(place, ask.user, None);
            livekit.put_out(place, ask.user);
        }
        CallAction::Unknown => return Err(ApiError::Invalid("action")),
    }
    Ok(StatusCode::NO_CONTENT)
}

/// What `by` may do to `user` in `channel`'s call. A voice channel they do not read, and someone who
/// is no member, do not exist for them.
async fn over(tx: &mut Tx, by: By, channel: ChannelId, user: UserId) -> Result<Over, ApiError> {
    let (actor, _) = db::acting(tx, by.user, by.session)
        .await?
        .ok_or(ApiError::NotFound)?;
    let found = chat::standing(tx, channel, by.user)
        .await?
        .filter(|found| has_calls(found.room.kind, found.voice) && !found.archived)
        .filter(|found| can_read_channel(&actor, found.room))
        .ok_or(ApiError::NotFound)?;
    let member = db::member_row(tx, user).await?.ok_or(ApiError::NotFound)?;
    let role = db::role_rows(tx, member.role_id)
        .await?
        .pop()
        .ok_or(DbError::Stored("member role"))?;
    let held = Held {
        kind: role.kind,
        rights: role.rights,
    };
    Ok(Over {
        powers: powers_over(&actor, Some((found.room, Some(found.creator))), user, &held),
        name: member.name,
        called: chat::called(found.room.kind, &found.name),
    })
}

/// Whether someone is in a call, by what `LiveKit` or their app says.
async fn is_there(
    livekit: &LiveKit,
    hub: &Hub,
    place: Place,
    user: UserId,
) -> Result<bool, ApiError> {
    let identity = user.to_string();
    let people = livekit.people(&room_name(place)).await.map_err(|error| {
        tracing::warn!(%error, "nobody could be moderated in a call");
        ApiError::NoVoice
    })?;
    Ok(people.iter().any(|person| person.identity == identity)
        || hub.talking(place.0).get(&user) == Some(&place.1))
}

async fn note(state: &AppState, (workspace, _): Place, by: By, what: &str) -> Result<(), DbError> {
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    audit::record(&mut tx, workspace, by, Kind::Member, what).await?;
    tx.commit().await?;
    Ok(())
}

/// Takes something from someone in a call or gives it back. It is stored, so that neither coming
/// back into the call nor a new start of this server ends it, and `LiveKit` itself keeps it.
async fn limit(
    state: &AppState,
    livekit: &Arc<LiveKit>,
    ask: &ModerateCall,
    by: By,
    over: &Over,
    (change, done): (impl Fn(&mut Limits), &str),
) -> Result<(), ApiError> {
    let place = (ask.workspace, ask.channel);
    let mut tx = db::begin_write(&state.pool, ask.workspace).await?;
    let was = super::limits(&mut tx, ask.channel, ask.user).await?;
    let mut limits = was;
    change(&mut limits);
    if limits == was {
        return Ok(());
    }
    store(&mut tx, place, ask.user, limits).await?;
    let what = format!("{done} {} in the call of {}", over.name, over.called);
    audit::record(&mut tx, ask.workspace, by, Kind::Member, &what).await?;
    let now = access(&mut tx, ask.user, None, ask.channel).await?;
    tx.commit().await?;
    state.hub.limit(place, ask.user, limits);
    // A pass from before still says what was taken.
    livekit.watch(ask.workspace);
    livekit.look_soon();
    if let Some(now) = now {
        apply(livekit, place, ask.user, now).await;
    }
    Ok(())
}

async fn apply(livekit: &LiveKit, place: Place, user: UserId, now: Access) {
    let done = livekit
        .permit(&room_name(place), &user.to_string(), now)
        .await;
    if let Err(error) = done {
        tracing::warn!(%error, "someone keeps old rights in a call until the next look");
    }
}

async fn store(
    tx: &mut Tx,
    (workspace, channel): Place,
    user: UserId,
    limits: Limits,
) -> Result<(), DbError> {
    if limits == Limits::default() {
        sqlx::query!(
            "DELETE FROM call_limits WHERE channel_id = $1 AND user_id = $2",
            channel.as_uuid(),
            user.as_uuid()
        )
        .execute(&mut **tx)
        .await?;
        return Ok(());
    }
    sqlx::query!(
        "INSERT INTO call_limits (workspace_id, channel_id, user_id, muted_by, sound_off_by) \
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (workspace_id, channel_id, user_id) DO UPDATE \
             SET muted_by = EXCLUDED.muted_by, sound_off_by = EXCLUDED.sound_off_by",
        workspace.as_uuid(),
        channel.as_uuid(),
        user.as_uuid(),
        limits.muted_by.map(UserId::as_uuid),
        limits.sound_off_by.map(UserId::as_uuid)
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Sends someone to the call of another channel they may join. `LiveKit` cannot do that on a server
/// of one's own, so their app joins there; whose app does not, leaves this call.
async fn send_on(
    state: &AppState,
    livekit: &Arc<LiveKit>,
    ask: &ModerateCall,
    by: By,
    from: &Over,
    to: ChannelId,
) -> Result<(), ApiError> {
    if to == ask.channel {
        return Err(ApiError::Invalid("channel"));
    }
    let mut tx = db::begin_read(&state.pool, ask.workspace).await?;
    // Both of them have to know the channel: nobody learns of one by being sent there.
    let there = over(&mut tx, by, to, ask.user).await?;
    let theirs = access(&mut tx, ask.user, None, to).await?;
    tx.commit().await?;
    let theirs = theirs.ok_or(ApiError::NotFound)?;
    let identity = ask.user.to_string();
    let people = livekit.people(&room_name((ask.workspace, to))).await;
    let people = people.map_err(|error| {
        tracing::warn!(%error, "someone could not be moved to another call");
        ApiError::NoVoice
    })?;
    let others = people.iter().filter(|person| person.identity != identity);
    if !voice_has_room(others.count(), theirs.places) {
        return Err(ApiError::Full);
    }
    let place = (ask.workspace, ask.channel);
    let what = format!(
        "Moved {} from the call of {} to that of {}",
        from.name, from.called, there.called
    );
    note(state, place, by, &what).await?;
    let Some(since_ms) = state.hub.send_on(place, to, ask.user, by.user) else {
        state.hub.take_out(place, ask.user, None);
        livekit.put_out(place, ask.user);
        return Ok(());
    };
    let (hub, livekit, user) = (Arc::clone(&state.hub), Arc::clone(livekit), ask.user);
    tokio::spawn(async move {
        tokio::time::sleep(livekit.every / 3).await;
        // Still there by their app, or no longer by their app but in the call all the same. Whoever
        // came back since is there again of their own will.
        let left = hub.talking(place.0).get(&user) != Some(&place.1);
        if left || hub.take_out(place, user, Some(since_ms)) {
            livekit.put_out(place, user);
        }
    });
    Ok(())
}
