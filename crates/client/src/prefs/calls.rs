//! How calls sound on this computer: the talk key, the sounds of Loomis, and how loud people are.
use std::collections::{BTreeMap, BTreeSet};

use domain::UserId;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use super::Prefs;
use crate::cache::CacheError;

/// The loudest a person or a whole call can be made, in percent.
pub const LOUDEST: u16 = 200;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of its own in Settings"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallPrefs {
    /// How loud all calls are, in percent.
    pub volume: u16,
    /// How the microphone was left; it is off in the very first call.
    pub microphone_off: bool,
    /// Heard only while the key is held.
    pub push_to_talk: bool,
    /// The key for that, written the Windows way (`ctrl-shift-space`).
    pub talk_key: String,
    /// How long the microphone stays on after the key was let go, so that no word is cut.
    pub release_ms: u16,
    /// How loud Loomis's own sounds are, in percent; 0 turns them all off.
    pub sounds: u8,
    /// Sounds turned off one by one, by their names.
    pub silent: BTreeSet<String>,
    /// The camera taken last, by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// The camera goes on without a look at what it shows first.
    pub camera_at_once: bool,
    /// A call goes on in a small window while Loomis is minimised.
    pub small_window: bool,
    /// Where that window and the cards of who calls were moved to on the screen.
    pub small_at: Option<(i32, i32)>,
    pub cards_at: Option<(i32, i32)>,
    people: BTreeMap<UserId, Person>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Person {
    percent: u16,
    muted: bool,
}

impl Default for Person {
    fn default() -> Self {
        Self {
            percent: 100,
            muted: false,
        }
    }
}

impl Default for CallPrefs {
    fn default() -> Self {
        Self {
            volume: 100,
            microphone_off: true,
            push_to_talk: false,
            talk_key: "f8".to_owned(),
            release_ms: 200,
            sounds: 60,
            silent: BTreeSet::new(),
            camera: None,
            camera_at_once: false,
            small_window: true,
            small_at: None,
            cards_at: None,
            people: BTreeMap::new(),
        }
    }
}

impl CallPrefs {
    /// How loud `person` was made here, in percent.
    pub fn percent(&self, person: UserId) -> u16 {
        self.person(person).percent
    }

    /// Whether `person` is not heard on this computer. They are not told.
    pub fn muted(&self, person: UserId) -> bool {
        self.person(person).muted
    }

    /// How loud `person` is played in the end.
    pub fn played(&self, person: UserId) -> u16 {
        let Person { percent, muted } = self.person(person);
        if muted {
            return 0;
        }
        let both = u32::from(percent) * u32::from(self.volume) / 100;
        u16::try_from(both).unwrap_or(LOUDEST).min(LOUDEST)
    }

    /// How loud everybody is played who was changed here.
    pub fn volumes(&self) -> BTreeMap<UserId, u16> {
        let people = self.people.keys();
        people.map(|who| (*who, self.played(*who))).collect()
    }

    pub fn set_percent(&mut self, person: UserId, percent: u16) {
        self.change(person, |it| it.percent = percent.min(LOUDEST));
    }

    pub fn set_muted(&mut self, person: UserId, muted: bool) {
        self.change(person, |it| it.muted = muted);
    }

    fn person(&self, person: UserId) -> Person {
        self.people.get(&person).copied().unwrap_or_default()
    }

    /// Only people who differ from everyone else are kept.
    fn change(&mut self, person: UserId, change: impl FnOnce(&mut Person)) {
        let mut now = self.person(person);
        change(&mut now);
        if now == Person::default() {
            self.people.remove(&person);
        } else {
            self.people.insert(person, now);
        }
    }
}

impl Prefs {
    pub fn calls(&self) -> &CallPrefs {
        &self.calls
    }

    /// Changes how calls sound here, and keeps it for later runs.
    pub fn change_calls(&mut self, change: impl FnOnce(&mut CallPrefs)) -> Result<(), CacheError> {
        let mut calls = self.calls.clone();
        change(&mut calls);
        if calls != self.calls {
            let text = serde_json::to_string(&calls)
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
            self.conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('calls', ?1)",
                [text],
            )?;
            self.calls = calls;
        }
        Ok(())
    }
}

/// What was kept; the usual settings when nothing was, or a newer build wrote what cannot be read.
pub(super) fn load(conn: &rusqlite::Connection) -> Result<CallPrefs, CacheError> {
    let kept = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'calls'",
            [],
            |row| {
                let text = row.get_ref(0)?.as_str().ok();
                Ok(text.and_then(|text| serde_json::from_str(text).ok()))
            },
        )
        .optional()?;
    Ok(kept.flatten().unwrap_or_default())
}
