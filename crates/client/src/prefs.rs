//! This device's sidebar settings for one user in one workspace: width, hidden and pins. Kept
//! in a file beside the cache and owned by the UI thread; never sent to the server.
use std::path::Path;

use domain::{IssueId, ProjectId, ViewId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cache::CacheError;

mod calls;

pub use calls::{CallPrefs, LOUDEST};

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
}

/// Time already logged on `issue` by a paused timer: Pause stops the timer and logs it, Resume
/// starts a new one on the same issue, and the card's clock adds `seconds` while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerCarry {
    pub issue: IssueId,
    pub seconds: u32,
    pub paused: bool,
}

/// A microphone or loudspeaker picked for calls. Its name is kept to show it while it is not
/// plugged in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundDevice {
    pub id: String,
    pub name: String,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "switches that have nothing to do with each other"
)]
pub struct Prefs {
    conn: Connection,
    timer_carry: Option<TimerCarry>,
    width: Option<f32>,
    hidden: bool,
    /// Moving your issue into or out of a started status starts or stops your timer.
    auto_timer: bool,
    /// Closing the window leaves Loomis in the tray.
    stays: bool,
    /// Whether someone was told so.
    told_stays: bool,
    /// How much larger than its fit the interface is drawn; 1 by default.
    zoom: f64,
    /// The theme picked, dark or light; `None` follows the computer.
    dark: Option<bool>,
    /// `None` until it is switched here.
    reduce_motion: Option<bool>,
    /// `None` leaves it to the computer.
    microphone: Option<SoundDevice>,
    speaker: Option<SoundDevice>,
    calls: CallPrefs,
    /// In pinning order, with pinning time. Folders from older builds are ignored.
    pins: Vec<(Pin, i64)>,
}

impl Prefs {
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // The sidebar no longer keeps a Recent list: drop what older builds stored.
        conn.execute_batch(
            "DROP TABLE IF EXISTS recent;
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value NOT NULL);
             CREATE TABLE IF NOT EXISTS pins (kind TEXT NOT NULL, target BLOB NOT NULL,
                 project BLOB NOT NULL, folder TEXT NOT NULL, at INTEGER NOT NULL,
                 PRIMARY KEY (kind, target)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS sound (kind TEXT PRIMARY KEY, id TEXT NOT NULL,
                 name TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS timer_carry (one INTEGER PRIMARY KEY CHECK (one = 1),
                 issue BLOB NOT NULL, seconds INTEGER NOT NULL, paused INTEGER NOT NULL);",
        )?;
        let timer_carry = conn
            .query_row(
                "SELECT issue, seconds, paused FROM timer_carry",
                [],
                |row| {
                    Ok(TimerCarry {
                        issue: IssueId::from_uuid(Uuid::from_bytes(row.get(0)?)),
                        seconds: row.get(1)?,
                        paused: row.get(2)?,
                    })
                },
            )
            .optional()?;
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
        let stays = setting("stays")?.is_none_or(|on| on != 0.0);
        let told_stays = setting("told_stays")?.is_some();
        let zoom = setting("zoom")?
            .filter(|zoom| zoom.is_finite() && (0.5..=2.0).contains(zoom))
            .unwrap_or(1.0);
        let dark = setting("dark")?.filter(|dark| *dark >= 0.0);
        let reduce_motion = setting("reduce_motion")?;
        let sound = |kind: &str| {
            conn.query_row(
                "SELECT id, name FROM sound WHERE kind = ?1",
                [kind],
                |row| {
                    Ok(SoundDevice {
                        id: row.get(0)?,
                        name: row.get(1)?,
                    })
                },
            )
            .optional()
        };
        let mut prefs = Self {
            timer_carry,
            width,
            hidden,
            auto_timer,
            stays,
            told_stays,
            zoom,
            dark: dark.map(|dark| dark != 0.0),
            reduce_motion: reduce_motion.map(|on| on != 0.0),
            microphone: sound("microphone")?,
            speaker: sound("speaker")?,
            calls: calls::load(&conn)?,
            pins: load_pins(&conn)?,
            conn,
        };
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

    /// Whether Loomis goes on in the tray when its window is closed.
    pub fn stays(&self) -> bool {
        self.stays
    }

    pub fn set_stays(&mut self, on: bool) -> Result<(), CacheError> {
        self.set("stays", f64::from(u8::from(on)))?;
        self.stays = on;
        Ok(())
    }

    /// Whether to say that Loomis goes on; only the first time.
    pub fn tell_stays(&mut self) -> Result<bool, CacheError> {
        if self.told_stays {
            return Ok(false);
        }
        self.set("told_stays", 1.0)?;
        self.told_stays = true;
        Ok(true)
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Keeps the interface zoom for this and later runs.
    pub fn set_zoom(&mut self, zoom: f64) -> Result<(), CacheError> {
        self.set("zoom", zoom)?;
        self.zoom = zoom;
        Ok(())
    }

    /// The theme picked on this device: dark, or light. `None` follows the computer.
    pub fn dark(&self) -> Option<bool> {
        self.dark
    }

    pub fn set_dark(&mut self, dark: Option<bool>) -> Result<(), CacheError> {
        let value = dark.map_or(-1.0, |dark| f64::from(u8::from(dark)));
        self.set("dark", value)?;
        self.dark = dark;
        Ok(())
    }

    /// Whether motion was switched off or on here; `None` while it never was.
    pub fn reduce_motion(&self) -> Option<bool> {
        self.reduce_motion
    }

    pub fn set_reduce_motion(&mut self, on: bool) -> Result<(), CacheError> {
        self.set("reduce_motion", f64::from(u8::from(on)))?;
        self.reduce_motion = Some(on);
        Ok(())
    }

    /// The microphone picked for calls; `None` leaves it to the computer.
    pub fn microphone(&self) -> Option<&SoundDevice> {
        self.microphone.as_ref()
    }

    pub fn set_microphone(&mut self, device: Option<SoundDevice>) -> Result<(), CacheError> {
        self.set_sound("microphone", device.as_ref())?;
        self.microphone = device;
        Ok(())
    }

    /// The loudspeaker picked for calls; `None` leaves it to the computer.
    pub fn speaker(&self) -> Option<&SoundDevice> {
        self.speaker.as_ref()
    }

    pub fn set_speaker(&mut self, device: Option<SoundDevice>) -> Result<(), CacheError> {
        self.set_sound("speaker", device.as_ref())?;
        self.speaker = device;
        Ok(())
    }

    /// Turns the auto timer on or off, for this and later runs.
    pub fn set_auto_timer(&mut self, on: bool) -> Result<(), CacheError> {
        self.set("auto_timer", f64::from(u8::from(on)))?;
        self.auto_timer = on;
        Ok(())
    }

    /// Takes over how the app looks and works from `other`: that belongs to the computer, not to
    /// one workspace.
    pub fn follow(&mut self, other: &Self) -> Result<(), CacheError> {
        self.set_dark(other.dark)?;
        self.set_zoom(other.zoom)?;
        self.set_hidden(other.hidden)?;
        self.set_auto_timer(other.auto_timer)?;
        self.set_stays(other.stays)?;
        if other.told_stays {
            self.tell_stays()?;
        }
        self.set_microphone(other.microphone.clone())?;
        self.set_speaker(other.speaker.clone())?;
        self.change_calls(|calls| *calls = other.calls.clone())?;
        if let Some(width) = other.width {
            self.set_width(width)?;
        }
        if let Some(on) = other.reduce_motion {
            self.set_reduce_motion(on)?;
        }
        Ok(())
    }

    /// `project`'s pins, in pinning order.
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
        self.pins.push((Pin { project, target }, now));
        self.sort_pins();
        Ok(true)
    }

    /// The paused or resumed timer's carried time; `None` when no pause is in play.
    pub fn timer_carry(&self) -> Option<TimerCarry> {
        self.timer_carry
    }

    pub fn set_timer_carry(&mut self, carry: Option<TimerCarry>) -> Result<(), CacheError> {
        match carry {
            Some(carry) => self.conn.execute(
                "INSERT OR REPLACE INTO timer_carry (one, issue, seconds, paused)
                 VALUES (1, ?1, ?2, ?3)",
                params![
                    carry.issue.as_uuid().into_bytes(),
                    carry.seconds,
                    carry.paused
                ],
            )?,
            None => self.conn.execute("DELETE FROM timer_carry", [])?,
        };
        self.timer_carry = carry;
        Ok(())
    }

    /// Drops `issue`'s pin once it is deleted for good.
    pub fn forget(&mut self, issue: IssueId) -> Result<(), CacheError> {
        let target = PinTarget::Issue(issue);
        let (kind, id) = target.key();
        self.conn.execute(
            "DELETE FROM pins WHERE kind = ?1 AND target = ?2",
            params![kind, id],
        )?;
        self.pins.retain(|(pin, _)| pin.target != target);
        Ok(())
    }

    /// How this person last looked at the documents of a project: a number of the app's own.
    pub fn docs_look(&self, project: ProjectId) -> Option<u8> {
        let kept = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [docs_key(project)],
                |row| row.get::<_, f64>(0),
            )
            .ok()?;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it was stored from a u8, and anything else comes out as some other look"
        )]
        Some(kept as u8)
    }

    pub fn set_docs_look(&mut self, project: ProjectId, look: u8) -> Result<(), CacheError> {
        self.set(&docs_key(project), f64::from(look))
    }

    fn set(&self, key: &str, value: f64) -> Result<(), CacheError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    fn set_sound(&self, kind: &str, device: Option<&SoundDevice>) -> Result<(), CacheError> {
        match device {
            Some(device) => self.conn.execute(
                "INSERT OR REPLACE INTO sound (kind, id, name) VALUES (?1, ?2, ?3)",
                params![kind, device.id, device.name],
            )?,
            None => self
                .conn
                .execute("DELETE FROM sound WHERE kind = ?1", [kind])?,
        };
        Ok(())
    }

    fn sort_pins(&mut self) {
        self.pins.sort_by_key(|(_, at)| *at);
    }
}

fn load_pins(conn: &Connection) -> Result<Vec<(Pin, i64)>, CacheError> {
    let mut statement = conn.prepare("SELECT kind, target, project, at FROM pins")?;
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
            };
            Ok(Some((pin, row.get(3)?)))
        })?
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?;
    Ok(pins)
}

fn docs_key(project: ProjectId) -> String {
    format!("docs-{project}")
}

#[cfg(test)]
mod tests;
