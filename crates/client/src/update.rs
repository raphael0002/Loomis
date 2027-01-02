//! Finding, fetching and starting a new version (ADR 0014). Nothing about the person or the
//! workspace is sent. Only a file that one of the owner's keys signed is ever started; a build
//! without keys, or a release without a signature, is only told about.
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::{Engine, engine::general_purpose::STANDARD};
use domain::{UpdateStep, Version, asks_about_update, server_matters, update_step};
use reqwest::{Response, StatusCode};
use sha2::{Digest, Sha256};

/// The version of this build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where releases are, unless this build was made with another place in `LOOMIS_RELEASES`.
const RELEASES: &str = match option_env!("LOOMIS_RELEASES") {
    Some(url) if !url.is_empty() => url,
    _ => "https://github.com/raphael0002/loomis-downloads/releases",
};
/// The public keys this build trusts, with a comma between them: each the one line of letters in
/// its PEM file.
const KEYS: &str = match option_env!("LOOMIS_UPDATE_KEYS") {
    Some(keys) => keys,
    None => "",
};
/// What an Ed25519 public key starts with in a PEM file, before its 32 bytes (RFC 8410).
const KEY_HEAD: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// A signed file of a release, made by `.github/workflows/release.yml`.
#[derive(Clone, Copy)]
struct Signed {
    file: &'static str,
    /// It keeps the file for one system from vouching for the app of another.
    first_line: &'static str,
    /// Whether it comes after the release itself.
    late: bool,
}

const WINDOWS: Signed = Signed {
    file: "Loomis-update.txt",
    first_line: "loomis-update 1",
    late: false,
};
const PHONE: Signed = Signed {
    file: "Loomis-phone-update.txt",
    first_line: "loomis-phone-update 1",
    late: true,
};
const SIGNED_MAX: usize = 4 * 1024;
/// No installer is this large; a wrong size must not fill the disk.
const INSTALLER_MAX: u64 = 200 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a download may stand still.
const READ_TIMEOUT: Duration = Duration::from_mins(1);

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("no answer: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the answer was {0}")]
    Status(u16),
    /// GitHub answers as if there were nothing where a repository is private.
    #[error("the page with its versions is private or has moved, so nobody can look there")]
    Hidden,
    /// This version is out, but not vouched for. No page is told: whoever replaced a release must
    /// not get people sent to it.
    #[error(
        "Loomis {0} is out, but it is not signed with a key this Loomis knows, so it was not used"
    )]
    Signature(Version),
    /// Releases come out before their file for phones does.
    #[error("Loomis {0} is out, but not for phones yet")]
    NotYet(Version),
    #[error("the download is not the file that was signed, so it was deleted")]
    Changed,
    #[error("the update could not be saved or started: {0}")]
    Io(#[from] io::Error),
}

/// A version newer than the running one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    /// Its release page.
    pub page: String,
    pub way: Way,
}

/// How it gets here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// By hand, from its page.
    Page,
    /// Once the server is this new.
    ServerFirst(Version),
    Install(Installer),
}

/// An installer, or an app file for phones, as one of the trusted keys signed it. Only `signed`
/// makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installer {
    version: Version,
    size: u64,
    sha256: [u8; 32],
    /// The signed file itself: kept beside the download, it vouches for it at the next start.
    signed: String,
}

impl Installer {
    #[must_use]
    pub fn version(&self) -> Version {
        self.version
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    fn name(&self) -> String {
        format!("Loomis-Setup-{}.exe", self.version)
    }

    /// In 64 small hexadecimal digits.
    pub fn sha256(&self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.sha256 {
            let _ = write!(text, "{byte:02x}");
        }
        text
    }
}

/// Holds the version someone chose Later for; when is the file's own time.
const PUT_OFF: &str = "update-later";

/// The version put off in the app's folder `dir`, and when.
#[must_use]
pub fn put_off(dir: &Path) -> Option<(Version, SystemTime)> {
    let file = dir.join(PUT_OFF);
    let version = fs::read_to_string(&file).ok()?.parse().ok()?;
    Some((version, fs::metadata(&file).ok()?.modified().ok()?))
}

/// Keeps for the next start that `version` was put off now.
pub fn keep_put_off(dir: &Path, version: Version) -> io::Result<()> {
    fs::write(dir.join(PUT_OFF), version.to_string())
}

/// Holds the version that was last put in place by itself.
const TRIED: &str = "update-tried";

/// Whether `version` may be put in place without asking: once, so that one which cannot be
/// installed does not keep Loomis from opening. That is kept in the app's folder `dir`.
pub fn first_try(dir: &Path, version: Version) -> bool {
    was_tried(dir) != Some(version) && fs::write(dir.join(TRIED), version.to_string()).is_ok()
}

/// The version that `first_try` was last asked about.
#[must_use]
pub fn was_tried(dir: &Path) -> Option<Version> {
    fs::read_to_string(dir.join(TRIED)).ok()?.parse().ok()
}

/// Whether to ask about `version` now, or it was put off not long ago.
#[must_use]
pub fn asks_now(version: Version, put_off: Option<(Version, SystemTime)>) -> bool {
    let ago = |(was, at): (Version, SystemTime)| at.elapsed().ok().map(|ago| (was, ago));
    asks_about_update(version, put_off.and_then(ago))
}

/// The releases a build looks at and the keys it trusts.
#[derive(Clone)]
pub struct Updates {
    http: reqwest::Client,
    releases: String,
    keys: Vec<[u8; 32]>,
    signed: Signed,
    running: Version,
    /// Whether an installer brings the next version; else it is got by hand from its page.
    installs: bool,
}

impl Updates {
    /// `None` when this build's own version is not a released one's.
    pub fn new() -> Option<Self> {
        let mut updates = Self::at(RELEASES, KEYS, VERSION.parse().ok()?).ok()?;
        updates.installs = is_installed(&std::env::current_exe().ok()?);
        Some(updates)
    }

    /// Releases at `releases`, signed with one of `keys`, for an app of version `running`.
    pub fn at(releases: &str, keys: &str, running: Version) -> Result<Self, UpdateError> {
        let http = crate::http::builder()
            .user_agent("Loomis")
            .https_only(releases.starts_with("https://"))
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            releases: releases.to_owned(),
            keys: keys.split(',').filter_map(public_key).collect(),
            signed: WINDOWS,
            running,
            installs: cfg!(windows),
        })
    }

    /// The same releases for Android phones, which fetch `phone_file` themselves.
    #[must_use]
    pub fn for_phones(self) -> Self {
        Self {
            signed: PHONE,
            installs: true,
            ..self
        }
    }

    pub fn running(&self) -> Version {
        self.running
    }

    /// Where `version` for Android phones is.
    pub fn phone_file(&self, version: Version) -> String {
        format!(
            "{0}/download/v{version}/Loomis-{version}.apk",
            self.releases
        )
    }

    /// The running version's release page.
    pub fn page(&self) -> String {
        format!("{}/tag/v{}", self.releases, self.running)
    }

    /// The newest release if it is newer than this app; `server` is the one this app works with.
    pub async fn look(&self, server: &str) -> Result<Option<Update>, UpdateError> {
        // GitHub sends this address on to the newest release's page, which names it.
        let latest = self.http.head(format!("{}/latest", self.releases));
        let answer = latest.send().await?;
        if answer.status() == StatusCode::NOT_FOUND {
            return Err(UpdateError::Hidden);
        }
        let page = answered(answer)?.url().to_string();
        let tag = page
            .rsplit_once("/tag/v")
            .and_then(|(_, tag)| tag.parse().ok());
        let Some(version) = tag.filter(|version| *version > self.running) else {
            return Ok(None);
        };
        let mut update = Update {
            version,
            page,
            way: Way::Page,
        };
        let Some((needs, installer)) = self.signed(version).await? else {
            return Ok(Some(update));
        };
        let server = if server_matters(needs) {
            self.server_version(server).await?
        } else {
            None
        };
        match update_step(self.running, version, Some(needs), server) {
            UpdateStep::Stay => return Ok(None),
            UpdateStep::ServerFirst(needs) => update.way = Way::ServerFirst(needs),
            UpdateStep::Take if self.installs => update.way = Way::Install(installer),
            UpdateStep::Take => {}
        }
        Ok(Some(update))
    }

    /// What the server says it is; `None` from one that does not tell yet.
    async fn server_version(&self, server: &str) -> Result<Option<Version>, UpdateError> {
        let server = server.trim_end_matches('/');
        let response = crate::http::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()?
            .get(format!("{server}/version"))
            .send()
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let text = short(answered(response)?).await?.unwrap_or_default();
        Ok(std::str::from_utf8(&text)
            .ok()
            .and_then(|text| text.parse().ok()))
    }

    /// The server `version` needs, and its installer; `None` when this build trusts nobody. A build
    /// that does is not sent to a release without a signature: anyone could have made that.
    async fn signed(&self, version: Version) -> Result<Option<(Version, Installer)>, UpdateError> {
        if self.keys.is_empty() {
            return Ok(None);
        }
        let response = self
            .http
            .get(self.file(version, self.signed.file))
            .send()
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Err(if self.signed.late {
                UpdateError::NotYet(version)
            } else {
                UpdateError::Signature(version)
            });
        }
        let text = short(answered(response)?).await?.unwrap_or_default();
        let signed = signed(&text, &self.keys, self.signed.first_line)
            // The signed file of another release does not vouch for this one.
            .filter(|(_, installer)| installer.version == version)
            .ok_or(UpdateError::Signature(version))?;
        Ok(Some(signed))
    }

    fn file(&self, version: Version, name: &str) -> String {
        format!("{}/download/v{version}/{name}", self.releases)
    }

    /// The newest installer that `fetch` left in `folder`, if it is still what was signed, newer
    /// than this app and not `tried`. Asks nobody. Deletes those that are in place by now.
    #[must_use]
    pub fn waiting(&self, folder: &Path, tried: Option<Version>) -> Option<(Installer, PathBuf)> {
        if !self.installs {
            return None;
        }
        let vouched = |file: fs::DirEntry| {
            let file = file.path();
            let small =
                file.extension()? == "txt" && file.metadata().ok()?.len() <= SIGNED_MAX as u64;
            let text = small.then(|| fs::read(&file).ok()).flatten()?;
            let (_, installer) = signed(&text, &self.keys, self.signed.first_line)?;
            if installer.version <= self.running {
                // What an installer that still ends holds on to, the next start deletes.
                fs::remove_file(folder.join(installer.name())).ok();
                return None;
            }
            Some(installer)
        };
        let found = fs::read_dir(folder).ok()?.flatten().filter_map(vouched);
        let installer = found.max_by_key(|installer| installer.version)?;
        if tried == Some(installer.version) {
            return None;
        }
        let file = folder.join(installer.name());
        verified(&file, &installer).ok()?;
        Some((installer, file))
    }

    /// Fetches `installer` into `folder`, tells `done` how many bytes are here, and returns where
    /// it is. What does not match the signature is deleted; one that is there already is not
    /// fetched again. Others stay: one of them may be started meanwhile (`clear_updates`). Only
    /// one fetch at a time may write there.
    pub async fn fetch(
        &self,
        installer: &Installer,
        folder: &Path,
        done: impl Fn(u64) + Send + Sync,
    ) -> Result<PathBuf, UpdateError> {
        let whole = folder.join(installer.name());
        let vouches = whole.with_extension("txt");
        if verify(&whole, installer).await.is_ok() {
            fs::write(vouches, &installer.signed)?;
            return Ok(whole);
        }
        fs::create_dir_all(folder)?;
        let part = folder.join("download.part");
        let got = match self.download(installer, &part, done).await {
            Ok(()) => verify(&part, installer).await,
            Err(error) => Err(error),
        };
        if let Err(error) = got {
            fs::remove_file(&part).ok();
            // Only when nothing else is in it.
            fs::remove_dir(folder).ok();
            return Err(error);
        }
        fs::rename(&part, &whole)?;
        fs::write(vouches, &installer.signed)?;
        Ok(whole)
    }

    async fn download(
        &self,
        installer: &Installer,
        to: &Path,
        done: impl Fn(u64) + Send + Sync,
    ) -> Result<(), UpdateError> {
        let address = self.file(installer.version, &installer.name());
        let mut response = answered(self.http.get(address).send().await?)?;
        let mut file = File::create(to)?;
        let mut left = installer.size;
        while let Some(chunk) = response.chunk().await? {
            left = left
                .checked_sub(chunk.len() as u64)
                .ok_or(UpdateError::Changed)?;
            file.write_all(&chunk)?;
            done(installer.size - left);
        }
        apart(move || Ok(file.sync_all()?)).await
    }
}

/// Whether the installer put `program` there: it leaves its uninstaller beside it. The portable
/// Loomis would otherwise get a second, installed one beside it.
fn is_installed(program: &Path) -> bool {
    cfg!(windows) && program.with_file_name("unins000.exe").exists()
}

/// Deletes what `fetch` left in `folder`, but for the installer `kept` and what vouches for it.
pub fn clear_updates(folder: &Path, kept: Option<&Path>) -> io::Result<()> {
    if let Some(kept) = kept {
        for entry in fs::read_dir(folder)? {
            let file = entry?.path();
            if file.file_stem() != kept.file_stem() {
                fs::remove_file(file)?;
            }
        }
        return Ok(());
    }
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Checks `file` once more and starts it. It waits for this app to close, shows how far it is, asks
/// nothing and opens Loomis again with `profile`, also when it could not install.
pub fn start_update(file: &Path, installer: &Installer, profile: &str) -> Result<(), UpdateError> {
    // Held until it runs: on Windows nobody can change the file while it is.
    let held = verified(file, installer).inspect_err(|error| {
        if matches!(error, UpdateError::Changed) {
            fs::remove_file(file).ok();
        }
    })?;
    Command::new(file)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .arg("/PROGRESS")
        .arg(format!("/REOPEN={profile}"))
        .spawn()?;
    drop(held);
    Ok(())
}

/// Runs `work`, which keeps the disk busy, where it holds up nothing else.
async fn apart(
    work: impl FnOnce() -> Result<(), UpdateError> + Send + 'static,
) -> Result<(), UpdateError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)?
}

async fn verify(file: &Path, installer: &Installer) -> Result<(), UpdateError> {
    let (file, installer) = (file.to_owned(), installer.clone());
    apart(move || verified(&file, &installer).map(drop)).await
}

/// `file` open for reading, if it is what was signed.
fn verified(file: &Path, installer: &Installer) -> Result<File, UpdateError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        /// `FILE_SHARE_READ`: others may read it, or run it, but not write or delete it.
        const SHARE_READ: u32 = 1;
        options.share_mode(SHARE_READ);
    }
    let mut file = options.open(file)?;
    if file.metadata()?.len() != installer.size {
        return Err(UpdateError::Changed);
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    if hash.finalize().as_slice() != installer.sha256 {
        return Err(UpdateError::Changed);
    }
    Ok(file)
}

/// Reads a signed file: the server that version needs, and its installer. `None` unless one of
/// `keys` signed everything above the last line, and it says all it must.
fn signed(text: &[u8], keys: &[[u8; 32]], first_line: &str) -> Option<(Version, Installer)> {
    let whole = std::str::from_utf8(text).ok()?;
    let (said, signature) = whole.trim_end().rsplit_once("\nsignature ")?;
    // The line break before the last line is signed too.
    let said = &whole[..=said.len()];
    let signature = STANDARD.decode(signature).ok()?;
    let by = |key: &[u8; 32]| {
        let key = UnparsedPublicKey::new(&ED25519, key);
        key.verify(said.as_bytes(), &signature).is_ok()
    };
    if !keys.iter().any(by) {
        return None;
    }
    let mut lines = said.lines();
    if lines.next() != Some(first_line) {
        return None;
    }
    let mut value = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
    let version = value("version")?.parse().ok()?;
    let needs = value("server")?.parse().ok()?;
    let size = value("size")?.parse().ok()?;
    let sha256 = hash(value("sha256")?)?;
    let installer = Installer {
        version,
        size,
        sha256,
        signed: whole.to_owned(),
    };
    (size <= INSTALLER_MAX).then_some((needs, installer))
}

/// 64 hexadecimal digits.
fn hash(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = [0; 32];
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()?;
    }
    Some(hash)
}

fn public_key(line: &str) -> Option<[u8; 32]> {
    let key = STANDARD.decode(line.trim()).ok()?;
    key.strip_prefix(&KEY_HEAD)?.try_into().ok()
}

fn answered(response: Response) -> Result<Response, UpdateError> {
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else {
        Err(UpdateError::Status(status.as_u16()))
    }
}

/// A small answer, whole; `None` when it is not small.
async fn short(mut response: Response) -> Result<Option<Vec<u8>>, UpdateError> {
    let mut text = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        text.extend_from_slice(&chunk);
        if text.len() > SIGNED_MAX {
            return Ok(None);
        }
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests;
