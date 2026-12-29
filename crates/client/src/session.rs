//! A signed-in session on this device: who it was, where it keeps its files, how its access token
//! stays fresh and how all of it goes on sign-out. The engine never refreshes: it only takes the
//! new token (ADR 0004).
use std::{
    fmt::Write as _,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use domain::{UserId, WorkspaceId};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, mpsc::UnboundedSender};
use uuid::Uuid;

use crate::{Auth, AuthError, Cache, CacheError, StoreError, TokenStore, files::forget_seen};

/// Something of a session could not be removed.
#[derive(Debug, thiserror::Error)]
pub enum ForgetError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error(transparent)]
    File(#[from] io::Error),
}

/// Who signed in last here, so the next start opens the cache before the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastSession {
    pub workspace: WorkspaceId,
    pub user: UserId,
    pub workspace_name: String,
    pub user_name: String,
}

impl LastSession {
    fn path(dir: &Path) -> PathBuf {
        dir.join("last")
    }

    pub fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::path(dir)).ok()?;
        let mut lines = text.lines();
        Some(Self {
            workspace: WorkspaceId::from_uuid(lines.next()?.parse::<Uuid>().ok()?),
            user: UserId::from_uuid(lines.next()?.parse::<Uuid>().ok()?),
            workspace_name: lines.next()?.to_owned(),
            user_name: lines.next()?.to_owned(),
        })
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let one_line = |s: &str| s.replace(['\r', '\n'], " ");
        std::fs::write(
            Self::path(dir),
            format!(
                "{}\n{}\n{}\n{}\n",
                self.workspace.as_uuid(),
                self.user.as_uuid(),
                one_line(&self.workspace_name),
                one_line(&self.user_name)
            ),
        )
    }

    pub fn remove(dir: &Path) -> io::Result<()> {
        std::fs::remove_file(Self::path(dir))
    }
}

/// One cache file per server, workspace and user, so switching any of them never shows another
/// account's data.
pub fn cache_path(dir: &Path, server: &str, workspace: WorkspaceId, user: UserId) -> PathBuf {
    let digest = Sha256::new()
        .chain_update(server.trim_end_matches('/').as_bytes())
        .chain_update([0])
        .chain_update(workspace.as_uuid().as_bytes())
        .chain_update(user.as_uuid().as_bytes())
        .finalize();
    let name = digest[..16].iter().fold(String::new(), |mut name, b| {
        // Writing to a String cannot fail.
        let _ = write!(name, "{b:02x}");
        name
    });
    dir.join(format!("{name}.sqlite"))
}

/// The sidebar settings beside `cache`: same user, workspace and server, so sign-out removes both.
pub fn prefs_path(cache: &Path) -> PathBuf {
    cache.with_extension("prefs.sqlite")
}

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_mins(1);

#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The server refused the refresh token; the user must sign in again.
    SignedOut,
    /// Nobody takes new access tokens any more.
    Dropped,
}

/// Refresh at four fifths of the access token's lifetime, leaving room for a slow network.
fn refresh_after(expires_in: u32) -> Duration {
    Duration::from_millis(u64::from(expires_in) * 800)
}

/// Sends a new access token on `fresh` before each one expires, until the session ends.
/// `wake` refreshes at once: the engine was refused (say, after the computer slept past expiry).
pub async fn keep_fresh(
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

/// Sign-out: the refresh token, the local cache, the files seen and the sidebar settings go, so the next person
/// on this machine sees nothing. `keep_unsent` leaves the changes the server never got in the
/// cache, for a session it ended. The engine must be dropped first. Each is tried even when
/// another fails.
pub fn forget(
    tokens: &TokenStore,
    cache: Option<&Path>,
    keep_unsent: bool,
) -> Result<(), ForgetError> {
    let cleared = tokens.clear();
    let removed = cache.map_or(Ok(()), |cache| {
        if keep_unsent {
            Cache::keep_unsent(cache).map_err(ForgetError::from)
        } else {
            Cache::remove(cache).map_err(ForgetError::from)
        }
    });
    let prefs = cache.map_or(Ok(()), |cache| Cache::remove(&prefs_path(cache)));
    let seen = cache.map_or(Ok(()), forget_seen);
    cleared?;
    removed?;
    seen?;
    prefs?;
    Ok(())
}

#[cfg(test)]
mod tests;
