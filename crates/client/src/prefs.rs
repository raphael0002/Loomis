//! This device's sidebar settings for one user in one workspace: width, hidden, pins and recent
//! issues. Kept in a file beside the cache and owned by the UI thread; never sent to the server.
use std::path::Path;

use domain::{IssueId, ProjectId, ViewId};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::cache::CacheError;

/// Recent issues shown at most.
pub(crate) const RECENT_MAX: usize = 8;
/// Seconds an opened issue stays in Recent.
pub(crate) const RECENT_FOR: i64 = 24 * 60 * 60;
/// Characters kept of a folder name.
pub(crate) const FOLDER_MAX: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinTarget {
    Issue(IssueId),
    View(ViewId),
}

impl PinTarget {
    fn key(self) -> (&'static str, [u8; 16]) {
        match self {
            Self::Issue(id) => ("issue", id.as_uuid().into_bytes()),
            Self::View(id) => ("view", id.as_uuid().into_bytes()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub project: ProjectId,
    pub target: PinTarget,
    /// Empty when the pin is in no folder.
    pub folder: String,
}

pub struct Prefs {
    conn: Connection,
    width: Option<f32>,
    hidden: bool,
    /// Moving your issue into or out of a started status starts or stops your timer.
    auto_timer: bool,
    /// Loose pins first, then by folder name; pinning order inside each. With pinning time.
    pins: Vec<(Pin, i64)>,
    /// Newest first, at most `RECENT_MAX`.
    recent: Vec<(IssueId, i64)>,
}

impl Prefs {
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // Recent from before it kept its order holds only a day of history: it starts over.
        let unordered: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'recent') \
             AND NOT EXISTS (SELECT 1 FROM pragma_table_info('recent') WHERE name = 'rank')",
            [],
            |row| row.get(0),
        )?;
        if unordered {
            conn.execute_batch("DROP TABLE recent;")?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value NOT NULL);
             CREATE TABLE IF NOT EXISTS pins (kind TEXT NOT NULL, target BLOB NOT NULL,
                 project BLOB NOT NULL, folder TEXT NOT NULL, at INTEGER NOT NULL,
                 PRIMARY KEY (kind, target)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS recent (issue BLOB PRIMARY KEY, at INTEGER NOT NULL,
                 rank INTEGER NOT NULL) WITHOUT ROWID;",
        )?;
        let setting = |key: &str| {
            conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get::<_, f64>(0)
            })
            .optional()
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the stored value is an f32"
        )]
        let width = setting("width")?
            .map(|width| width as f32)
            .filter(|width| width.is_finite());
        let hidden = setting("hidden")?.is_some_and(|hidden| hidden != 0.0);
        let auto_timer = setting("auto_timer")?.is_some_and(|on| on != 0.0);
        let mut prefs = Self {
            width,
            hidden,
            auto_timer,
            pins: load_pins(&conn)?,
            recent: Vec::new(),
            conn,
        };
        prefs.recent = load_recent(&prefs.conn)?;
        prefs.sort_pins();
        Ok(prefs)
    }

    pub fn width(&self) -> Option<f32> {
        self.width
    }

    pub fn set_width(&mut self, width: f32) -> Result<(), CacheError> {
        self.set("width", f64::from(width))?;
        self.width = Some(width);
        Ok(())
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    pub fn set_hidden(&mut self, hidden: bool) -> Result<(), CacheError> {
        self.set("hidden", f64::from(u8::from(hidden)))?;
        self.hidden = hidden;
        Ok(())
    }

    /// Whether moving your issue into or out of a started status starts or stops your timer.
    pub fn auto_timer(&self) -> bool {
        self.auto_timer
    }

    /// Turns the auto timer on or off, for this and later runs.
    pub fn set_auto_timer(&mut self, on: bool) -> Result<(), CacheError> {
        self.set("auto_timer", f64::from(u8::from(on)))?;
        self.auto_timer = on;
        Ok(())
    }

    /// `project`'s pins: loose ones first, then folder by folder.
    pub fn pins(&self, project: ProjectId) -> impl Iterator<Item = &Pin> {
        self.pins
            .iter()
            .map(|(pin, _)| pin)
            .filter(move |pin| pin.project == project)
    }

    pub fn pinned(&self, target: PinTarget) -> bool {
        self.pins.iter().any(|(pin, _)| pin.target == target)
    }

    /// Pins `target`, or unpins it when it is pinned. True when it is pinned now.
    pub fn toggle_pin(
        &mut self,
        project: ProjectId,
        target: PinTarget,
        now: i64,
    ) -> Result<bool, CacheError> {
        let (kind, id) = target.key();
        if self.pinned(target) {
            self.conn.execute(
                "DELETE FROM pins WHERE kind = ?1 AND target = ?2",
                params![kind, id],
            )?;
            self.pins.retain(|(pin, _)| pin.target != target);
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO pins (kind, target, project, folder, at) VALUES (?1, ?2, ?3, '', ?4)",
            params![kind, id, project.as_uuid().into_bytes(), now],
        )?;
        self.pins.push((
            Pin {
                project,
                target,
                folder: String::new(),
            },
            now,
        ));
        self.sort_pins();
        Ok(true)
    }

    /// Moves a pin into `folder` (trimmed, at most `FOLDER_MAX` characters); a blank name takes
    /// it out of its folder.
    pub fn file_pin(&mut self, target: PinTarget, folder: &str) -> Result<(), CacheError> {
        let folder: String = folder.trim().chars().take(FOLDER_MAX).collect();
        let folder = folder.trim_end();
        let (kind, id) = target.key();
        self.conn.execute(
            "UPDATE pins SET folder = ?3 WHERE kind = ?1 AND target = ?2",
            params![kind, id, folder],
        )?;
        for (pin, _) in &mut self.pins {
            if pin.target == target {
                folder.clone_into(&mut pin.folder);
            }
        }
        self.sort_pins();
        Ok(())
    }

    /// Moves a pin `step` places within its folder (or the loose group). Out of range does
    /// nothing. The folder's pins are renumbered in the new order.
    pub fn move_pin(&mut self, target: PinTarget, step: isize) -> Result<(), CacheError> {
        self.sort_pins();
        let Some(folder) = self
            .pins
            .iter()
            .find(|(pin, _)| pin.target == target)
            .map(|(pin, _)| pin.folder.clone())
        else {
            return Ok(());
        };
        let group: Vec<usize> = self
            .pins
            .iter()
            .enumerate()
            .filter(|(_, (pin, _))| pin.folder == folder)
            .map(|(at, _)| at)
            .collect();
        let Some(place) = group
            .iter()
            .position(|at| self.pins[*at].0.target == target)
        else {
            return Ok(());
        };
        let Some(other) = place
            .checked_add_signed(step)
            .filter(|to| *to < group.len())
        else {
            return Ok(());
        };
        let mut order = group.clone();
        order.swap(place, other);
        let base = group.iter().map(|at| self.pins[*at].1).min().unwrap_or(0);
        for (n, at) in order.iter().enumerate() {
            let when = base + i64::try_from(n).unwrap_or(0);
            let (kind, id) = self.pins[*at].0.target.key();
            self.conn.execute(
                "UPDATE pins SET at = ?3 WHERE kind = ?1 AND target = ?2",
                params![kind, id, when],
            )?;
            self.pins[*at].1 = when;
        }
        self.sort_pins();
        Ok(())
    }

    /// Records that `issue` was opened at `now` (seconds).
    pub fn touch(&mut self, issue: IssueId, now: i64) -> Result<(), CacheError> {
        let mut recent = self.recent.clone();
        recent.retain(|(id, _)| *id != issue);
        recent.insert(0, (issue, now));
        recent.truncate(RECENT_MAX);
        // The table mirrors the list in order, so issues opened in the same second keep theirs.
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM recent", [])?;
        for (rank, (id, at)) in (0_i64..).zip(&recent) {
            tx.execute(
                "INSERT INTO recent (issue, at, rank) VALUES (?1, ?2, ?3)",
                params![id.as_uuid().into_bytes(), at, rank],
            )?;
        }
        tx.commit()?;
        self.recent = recent;
        Ok(())
    }

    /// Drops `issue`'s pin and Recent entry once it is deleted for good.
    pub fn forget(&mut self, issue: IssueId) -> Result<(), CacheError> {
        let target = PinTarget::Issue(issue);
        let (kind, id) = target.key();
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM pins WHERE kind = ?1 AND target = ?2",
            params![kind, id],
        )?;
        tx.execute(
            "DELETE FROM recent WHERE issue = ?1",
            params![issue.as_uuid().into_bytes()],
        )?;
        tx.commit()?;
        self.pins.retain(|(pin, _)| pin.target != target);
        self.recent.retain(|(recent, _)| *recent != issue);
        Ok(())
    }

    /// Issues opened in the last day, newest first.
    pub fn recent(&self, now: i64) -> Vec<IssueId> {
        self.recent
            .iter()
            .take_while(|(_, at)| now - at < RECENT_FOR)
            .map(|(id, _)| *id)
            .collect()
    }

    fn set(&self, key: &str, value: f64) -> Result<(), CacheError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    fn sort_pins(&mut self) {
        self.pins
            .sort_by(|(a, a_at), (b, b_at)| (&a.folder, a_at).cmp(&(&b.folder, b_at)));
    }
}

fn load_pins(conn: &Connection) -> Result<Vec<(Pin, i64)>, CacheError> {
    let mut statement = conn.prepare("SELECT kind, target, project, folder, at FROM pins")?;
    let pins = statement
        .query_map([], |row| {
            let id = Uuid::from_bytes(row.get(1)?);
            // A kind from a newer build is skipped, not misread.
            let target = match row.get::<_, String>(0)?.as_str() {
                "issue" => PinTarget::Issue(IssueId::from_uuid(id)),
                "view" => PinTarget::View(ViewId::from_uuid(id)),
                _ => return Ok(None),
            };
            let pin = Pin {
                project: ProjectId::from_uuid(Uuid::from_bytes(row.get(2)?)),
                target,
                folder: row.get(3)?,
            };
            Ok(Some((pin, row.get(4)?)))
        })?
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?;
    Ok(pins)
}

fn load_recent(conn: &Connection) -> Result<Vec<(IssueId, i64)>, CacheError> {
    let mut statement = conn.prepare("SELECT issue, at FROM recent ORDER BY rank")?;
    let recent = statement
        .query_map([], |row| {
            Ok((
                IssueId::from_uuid(Uuid::from_bytes(row.get(0)?)),
                row.get(1)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    Ok(recent)
}

#[cfg(test)]
mod tests;
