//! What is heard at this computer: Loomis's own sounds, how loud others are, and the talk key.
use std::{collections::BTreeSet, time::Duration};

use client::CallPrefs;
use domain::UserId;
use gpui_kit::{Context, Task};
use voice::{Stage, Talking};

use super::{super::Workspace, Current, Why};
use crate::{
    keys,
    sound::{Recorder, Sound, Speaking, Way},
};

/// The talk key of the call.
#[derive(Default)]
pub(super) enum Talk {
    /// Not in a call, or heard without a key.
    #[default]
    Off,
    /// Another program has the key.
    Taken(String),
    On {
        keys: String,
        held: bool,
        /// Has the key as long as it lives.
        _follow: Task<()>,
        /// The microphone goes off a moment after the key was let go.
        release: Task<()>,
    },
}

impl Talk {
    fn keys(&self) -> Option<&str> {
        match self {
            Self::Off => None,
            Self::Taken(keys) | Self::On { keys, .. } => Some(keys),
        }
    }

    pub(super) const fn talking(&self) -> Talking {
        match self {
            Self::Off => Talking::Always,
            Self::Taken(_) => Talking::Key { held: false },
            Self::On { held, .. } => Talking::Key { held: *held },
        }
    }
}

impl Workspace {
    /// Opens the loudspeaker for what may be heard soon, or keeps it open.
    pub(in crate::views) fn ready_to_hear(&mut self) {
        let way = self.sound_way();
        (self.calls.sound.ready)(way);
    }

    /// Plays `sound` as it is set here.
    pub(in crate::views) fn hear(&mut self, sound: Sound) {
        if !self.prefs.calls().silent.contains(sound.id()) {
            self.play_sound(sound);
        }
    }

    /// Plays `sound`, also one that is turned off: to know what it is.
    pub(in crate::views) fn play_sound(&mut self, sound: Sound) {
        let way = self.sound_way();
        let call = self.calls.current.as_ref();
        // Beside the call the others would hear it too, through this microphone.
        let within = (call.and_then(|current| current.call.as_ref()))
            .is_some_and(|call| way.loud > 0. && call.play(&sound.within_a_call(way.loud)));
        if !within {
            (self.calls.sound.play)(sound, way);
        }
    }

    /// Records with the microphone that calls use.
    pub(in crate::views) fn record(&self) -> Recorder {
        let wanted = self.prefs.microphone().map(|device| device.id.clone());
        (self.calls.sound.record)(wanted)
    }

    /// Plays a spoken message from sample `from` on, as loud as calls are.
    pub(in crate::views) fn speak(&mut self, samples: Vec<i16>, from: usize) -> Speaking {
        let way = Way {
            loud: f32::from(self.prefs.calls().volume.min(100)) / 100.,
            ..self.sound_way()
        };
        (self.calls.sound.speak)(samples, from, way)
    }

    /// How loud, and where, the sounds of Loomis are heard.
    pub(super) fn sound_way(&self) -> Way {
        Way {
            loud: loud(self.prefs.calls().sounds),
            speaker: self.prefs.speaker().map(|device| device.id.clone()),
        }
    }

    /// Changes how calls sound here, for this one and later ones.
    pub(in crate::views) fn change_calls(
        &mut self,
        change: impl FnOnce(&mut CallPrefs),
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.prefs.change_calls(change) {
            self.show_toast(format!("Loomis could not save that: {error}"), cx);
        }
        self.follow_talk_key(cx);
        self.pass_setup(cx);
    }

    /// Takes the talk key for a call that uses one, and gives it back after.
    pub(super) fn follow_talk_key(&mut self, cx: &mut Context<Self>) {
        let set = self.prefs.calls();
        let used = self.calls.current.is_some() && set.push_to_talk;
        let wanted = used.then(|| set.talk_key.clone());
        if self.calls.talk.keys() == wanted.as_deref() {
            return;
        }
        // Gives back the old one first.
        self.calls.talk = Talk::Off;
        let Some(keys) = wanted else {
            return;
        };
        let Some(key) = (self.calls.sound.hold)(&keys) else {
            let shown = keys::label(&keys);
            let text =
                format!("Another program uses {shown}. Choose another talk key in Settings.");
            self.show_toast(text, cx);
            self.calls.talk = Talk::Taken(keys);
            return;
        };
        let mut held = key.watch();
        let follow = cx.spawn(async move |this, cx| {
            let _key = key;
            while held.changed().await.is_ok() {
                let now = *held.borrow_and_update();
                if this.update(cx, |this, cx| this.talk_key(now, cx)).is_err() {
                    return;
                }
            }
        });
        self.calls.talk = Talk::On {
            keys,
            held: false,
            _follow: follow,
            release: Task::ready(()),
        };
    }

    /// The talk key was pressed or let go.
    fn talk_key(&mut self, now: bool, cx: &mut Context<Self>) {
        let after = Duration::from_millis(self.prefs.calls().release_ms.into());
        let heard = !self.calls.silent();
        let Talk::On { held, release, .. } = &mut self.calls.talk else {
            return;
        };
        if now {
            *release = Task::ready(());
            if !std::mem::replace(held, true) {
                self.pass_setup(cx);
                if heard {
                    self.hear(Sound::Talk);
                }
            }
        } else {
            *release = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(after).await;
                let _ = this.update(cx, |this, cx| {
                    if let Talk::On { held, .. } = &mut this.calls.talk {
                        *held = false;
                    }
                    this.pass_setup(cx);
                    if heard {
                        this.hear(Sound::TalkEnd);
                    }
                });
            });
        }
    }

    /// People came into the call or left it.
    pub(super) fn hear_people(&mut self) {
        let Some(current) = &mut self.calls.current else {
            return;
        };
        if current.state.stage != Stage::In || !super::online(&self.engine.watch().borrow()) {
            // Who is there once it is back did not come just now.
            current.people = None;
            return;
        }
        let model = self.engine.model();
        let me = model.me();
        let now: BTreeSet<UserId> = model.in_voice(current.channel).iter().copied().collect();
        drop(model);
        // The list knows of a call only a moment after it began.
        if !now.contains(&me) {
            return;
        }
        let before = current.people.replace(now);
        let now = current.people.as_ref();
        let sound = before
            .zip(now)
            .and_then(|(old, now)| Sound::between(&old, now));
        if let Some(sound) = sound {
            self.hear(sound);
        }
    }
}

/// What one's own call sounds like when it goes from `before` to `now`.
pub(super) fn change(current: &Current, before: Stage, now: Stage) -> Option<Sound> {
    match (before, now) {
        (Stage::Joining, Stage::In) if !current.tries.began => Some(Sound::Join),
        (Stage::In, Stage::Reconnecting) => Some(Sound::Lost),
        _ => None,
    }
}

/// What the end of a call sounds like that this person did not leave.
pub(super) const fn end(why: Why) -> Sound {
    match why {
        Why::NoAccess | Why::TakenOut => Sound::Moved,
        Why::Elsewhere => Sound::Leave,
        _ => Sound::Lost,
    }
}

/// Loudness as the ear takes it: the middle of the scale sounds half as loud.
fn loud(percent: u8) -> f32 {
    let share = f32::from(percent.min(100)) / 100.;
    share * share
}
