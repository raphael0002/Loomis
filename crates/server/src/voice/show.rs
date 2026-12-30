//! Screens and cameras in a call. A pass never opens them: whoever wants to show something asks here,
//! and `LiveKit` lets them send it from then on, if there is room. The look at each call takes away
//! again what nobody asked for.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, PoisonError},
};

use axum::{Json, extract::State, http::StatusCode};
use domain::{Show, Shows, UserId};
use protocol::ShowInCall;

use super::{Access, LiveKit, LiveKitError, Place, Showing, access, room_name};
use crate::{
    api::ApiError,
    db,
    http::{AppState, Authenticated},
    sync::Hub,
};

/// `POST /voice/show`.
pub(crate) async fn show(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<ShowInCall>,
) -> Result<StatusCode, ApiError> {
    let livekit = state.hub.voice().ok_or(ApiError::NoVoice)?;
    let mut tx = db::begin_read(&state.pool, ask.workspace).await?;
    let found = access(&mut tx, session.user, Some(session.id), ask.channel).await?;
    tx.commit().await?;
    let found = found.ok_or(ApiError::NotFound)?;
    if ask.on && !found.shows {
        return Err(ApiError::Forbidden);
    }
    livekit.show(&state.hub, session.user, found, ask).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What `user` was let show, by the list of a call.
pub(super) fn given(shown: &HashMap<UserId, Shows>, user: UserId) -> Shows {
    shown.get(&user).copied().unwrap_or_default()
}

/// Of what someone `has`, what they were `given` and still fits beside the `others`.
pub(super) fn fitting(others: &HashMap<UserId, Shows>, has: Shows, given: Shows) -> Shows {
    Show::ALL.into_iter().fold(Shows::default(), |all, show| {
        let others = others.values().filter(|shows| shows.has(show)).count();
        all.with(
            show,
            has.has(show) && given.has(show) && show.has_room(others),
        )
    })
}

/// What someone still shows: they may `send` it by `LiveKit`, and were let. Whoever came back with a
/// new pass sends nothing, whatever the list says; a call that was not looked at since the start has
/// no list, and `LiveKit` knows what went on before.
pub(super) fn still(shown: Option<&HashMap<UserId, Shows>>, user: UserId, send: Shows) -> Shows {
    shown.map_or(send, |shown| {
        fitting(&HashMap::new(), send, given(shown, user))
    })
}

impl LiveKit {
    async fn show(
        &self,
        hub: &Hub,
        user: UserId,
        access: Access,
        ask: ShowInCall,
    ) -> Result<(), ApiError> {
        let failed = |error: LiveKitError| {
            tracing::warn!(%error, "someone could not show something in a call");
            ApiError::NoVoice
        };
        let place = (ask.workspace, ask.channel);
        let (room, identity) = (room_name(place), user.to_string());
        let showing = self.showing(place);
        let mut shown = showing.lock().await;
        let people = self.people(&room).await.map_err(failed)?;
        let (me, others): (Vec<_>, Vec<_>) =
            (people.iter()).partition(|person| person.identity == identity);
        let me = me.first().ok_or(ApiError::NotFound)?;
        let others = others
            .iter()
            .filter(|person| person.permission.shows().has(ask.show));
        if ask.on && !ask.show.has_room(others.count()) {
            return Err(ApiError::Full);
        }
        let has = still(shown.as_ref(), user, me.permission.shows());
        let rights = access.rights(has.with(ask.show, ask.on));
        self.permit(&room, &identity, rights)
            .await
            .map_err(failed)?;
        if let Some(shown) = shown.as_mut() {
            shown.insert(user, rights.shows);
        }
        hub.show(place, user, rights.shows);
        // `LiveKit` renews the pass with every right it gives: one from before may come back.
        self.watch(ask.workspace);
        Ok(())
    }

    /// Tells `LiveKit` what someone may do from now on; what they were let show stays, as far as they
    /// may.
    pub(super) async fn change(
        &self,
        place: Place,
        user: UserId,
        access: Access,
    ) -> Result<(), LiveKitError> {
        let (room, identity) = (room_name(place), user.to_string());
        let showing = self.showing(place);
        let shown = showing.lock().await;
        let people = self.people(&room).await?;
        let me = people.iter().find(|person| person.identity == identity);
        let send = me.map_or_else(Shows::default, |me| me.permission.shows());
        let rights = access.rights(still(shown.as_ref(), user, send));
        self.permit(&room, &identity, rights).await
    }

    /// Keeps only the calls that go on.
    pub(super) fn forget_shown(&self, going: &HashSet<Place>) {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        shown.retain(|place, call| going.contains(place) || Arc::strong_count(call) > 1);
    }

    pub(super) fn showing(&self, place: Place) -> Showing {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(shown.entry(place).or_default())
    }
}
