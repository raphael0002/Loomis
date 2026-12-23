//! Where a profile keeps its caches. One cache file per (server, workspace, user), so switching
//! any of them never shows another account's data.
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use domain::{UserId, WorkspaceId};
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BadProfile;

impl std::fmt::Display for BadProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a profile name is 1 to 32 letters, digits, '-' or '_'")
    }
}

impl std::error::Error for BadProfile {}

/// `<local data>/Loomis/<profile>`; profile names never leave that folder.
pub(crate) fn profile_dir(local_data: &Path, profile: &str) -> Result<PathBuf, BadProfile> {
    let plain = (1..=32).contains(&profile.len())
        && profile
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    // Windows refuses folders named after devices (CON, NUL, COM1, ...), whatever the case.
    let upper = profile.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if !plain || device {
        return Err(BadProfile);
    }
    Ok(local_data.join("Loomis").join(profile))
}

pub(crate) fn cache_path(
    dir: &Path,
    server: &str,
    workspace: WorkspaceId,
    user: UserId,
) -> PathBuf {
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

/// The server chosen on this profile's sign-in screen, if any.
pub(crate) fn saved_server(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("server")).ok()?;
    let server = text.trim();
    (!server.is_empty()).then(|| server.to_owned())
}

pub(crate) fn save_server(dir: &Path, server: &str) -> std::io::Result<()> {
    std::fs::write(dir.join("server"), server)
}

/// The sidebar settings beside `cache`: same user, workspace and server, so sign-out removes both.
pub(crate) fn prefs_path(cache: &Path) -> PathBuf {
    cache.with_extension("prefs.sqlite")
}

/// Where exports are offered to go: the user's Documents folder, else their home, else the working directory.
pub(crate) fn documents() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    match home {
        Some(home) if home.join("Documents").is_dir() => home.join("Documents"),
        Some(home) => home,
        None => std::env::current_dir().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
