//! Where a profile keeps its files, and which server it uses.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BadProfile;

impl std::fmt::Display for BadProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a profile name is 1 to 32 letters, digits, '-' or '_'")
    }
}

impl std::error::Error for BadProfile {}

/// The folder apps keep their data in: `%LOCALAPPDATA%` on Windows, `~/Library/Application
/// Support` on a Mac, else the home folder.
pub(crate) fn local_data(
    mac: bool,
    local_app_data: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    if mac {
        return home.map(|home| Path::new(&home).join("Library/Application Support"));
    }
    local_app_data.or(home).map(PathBuf::from)
}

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

/// The server chosen on this profile's sign-in screen, if any.
pub(crate) fn saved_server(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("server")).ok()?;
    let server = text.trim();
    (!server.is_empty()).then(|| server.to_owned())
}

pub(crate) fn save_server(dir: &Path, server: &str) -> std::io::Result<()> {
    std::fs::write(dir.join("server"), server)
}

/// Where exports are offered to go: the user's Documents folder, else their home, else the working directory.
pub(crate) fn documents() -> PathBuf {
    at_home("Documents")
}

/// Where a file is offered to be downloaded to.
pub(crate) fn downloads() -> PathBuf {
    at_home("Downloads")
}

fn at_home(folder: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    match home {
        Some(home) if home.join(folder).is_dir() => home.join(folder),
        Some(home) => home,
        None => std::env::current_dir().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
