//! Which released version may take the place of the running one, and when to say so.
use std::{fmt, str::FromStr, time::Duration};

use crate::DomainError;

/// How often a running app looks for a new version; it also looks at each start.
pub const UPDATE_LOOK_EVERY: Duration = Duration::from_hours(24);
/// The same while a new version is out whose file for this system is still to come.
pub const UPDATE_LOOK_SOON: Duration = Duration::from_hours(1);

/// Whether an app asks about `version` now. `put_off` is the one someone chose Later for, and how
/// long ago.
#[must_use]
pub fn asks_about_update(version: Version, put_off: Option<(Version, Duration)>) -> bool {
    put_off.is_none_or(|(was, ago)| was != version || ago >= UPDATE_LOOK_EVERY)
}

/// Servers up to here do not tell their version.
const SILENT_SERVER: Version = Version(0, 2, 0);

/// A released version: `0.6.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u16, u16, u16);

impl FromStr for Version {
    type Err = DomainError;

    fn from_str(text: &str) -> Result<Self, DomainError> {
        let mut parts = text.split('.');
        let mut next = || {
            let part = parts.next()?;
            let plain = part.bytes().all(|b| b.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'));
            plain.then(|| part.parse().ok()).flatten()
        };
        match (next(), next(), next(), parts.next()) {
            (Some(major), Some(minor), Some(patch), None) => Ok(Self(major, minor, patch)),
            _ => Err(DomainError::InvalidVersion),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStep {
    /// The running version is as new, or newer: an older one is never taken.
    Stay,
    /// The server has to be this new before the app may be updated.
    ServerFirst(Version),
    Take,
}

/// What to do about the version `offered`, which `needs` a server that new. `server` is what the
/// server says it is; `None` is one that does not tell.
pub fn update_step(
    running: Version,
    offered: Version,
    needs: Option<Version>,
    server: Option<Version>,
) -> UpdateStep {
    if offered <= running {
        return UpdateStep::Stay;
    }
    match needs {
        Some(needs) if server.unwrap_or(SILENT_SERVER) < needs => UpdateStep::ServerFirst(needs),
        _ => UpdateStep::Take,
    }
}

/// Whether the server has to be asked for its version before a version that `needs` one that new is
/// taken. Every server is as new as the ones that do not tell.
pub fn server_matters(needs: Version) -> bool {
    needs > SILENT_SERVER
}

#[cfg(test)]
mod tests;
