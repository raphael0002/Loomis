//! Keeps the access token fresh and forgets everything on sign-out. The engine never refreshes:
//! it only takes the new token (ADR 0004).
use std::{path::Path, time::Duration};

use client::{Auth, AuthError, Cache, TokenStore};
use tokio::sync::{Notify, mpsc::UnboundedSender};

use crate::paths::prefs_path;

pub(crate) type Error = Box<dyn std::error::Error + Send + Sync>;

pub(crate) const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_mins(1);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The server refused the refresh token; the user must sign in again.
    SignedOut,
    /// Nobody takes new access tokens any more.
    Dropped,
}

/// Refresh at four fifths of the access token's lifetime, leaving room for a slow network.
pub(crate) fn refresh_after(expires_in: u32) -> Duration {
    Duration::from_millis(u64::from(expires_in) * 800)
}

/// Sends a new access token on `fresh` before each one expires, until the session ends.
/// `wake` refreshes at once: the engine was refused (say, after the computer slept past expiry).
pub(crate) async fn keep_fresh(
    auth: &Auth,
    tokens: &TokenStore,
    mut refresh: String,
    expires_in: u32,
    fresh: &UnboundedSender<String>,
    wake: &Notify,
) -> Ended {
    let mut wait = refresh_after(expires_in);
    let mut retry = FIRST_RETRY;
    loop {
        // Either the timer ran out or someone asked for a token now; both mean refresh.
        let _ = tokio::time::timeout(wait, wake.notified()).await;
        match auth.refresh(&refresh).await {
            Ok(renewed) => {
                // The old refresh token stopped working; without the store the in-memory one
                // still lasts this run, and the next launch asks to sign in.
                let _ = tokens.save(&renewed.refresh_token);
                refresh = renewed.refresh_token;
                wait = refresh_after(renewed.access_expires_in);
                retry = FIRST_RETRY;
                if fresh.send(renewed.access_token).is_err() {
                    return Ended::Dropped;
                }
            }
            Err(AuthError::Server(400 | 401 | 403)) => return Ended::SignedOut,
            Err(_) => {
                wait = retry;
                retry = (retry * 2).min(LAST_RETRY);
            }
        }
    }
}

/// Sign-out: the refresh token, the local cache and the sidebar settings go, so the next person
/// on this machine sees nothing. `keep_unsent` leaves the changes the server never got in the
/// cache, for a session it ended. The engine must be dropped first. Each is tried even when
/// another fails.
pub(crate) fn forget(
    tokens: &TokenStore,
    cache: Option<&Path>,
    keep_unsent: bool,
) -> Result<(), Error> {
    let cleared = tokens.clear();
    let removed = cache.map_or(Ok(()), |cache| {
        if keep_unsent {
            Cache::keep_unsent(cache).map_err(Error::from)
        } else {
            Cache::remove(cache).map_err(Error::from)
        }
    });
    let prefs = cache.map_or(Ok(()), |cache| Cache::remove(&prefs_path(cache)));
    cleared?;
    removed?;
    prefs?;
    Ok(())
}

#[cfg(test)]
mod tests;
