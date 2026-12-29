//! What one person keeps on this device alone: messages they began to write, the emoji they use most
//! and their skin tone. The apps write here on every letter, so it lives in memory; the sync thread
//! copies what changed to the cache.
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use domain::{ChannelId, MESSAGE_EMOJI, MessageId};

use crate::emoji::{self, Tone};

/// A message someone began to write.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Draft {
    pub text: String,
    pub reply_to: Option<MessageId>,
    /// Whoever wrote the message in `reply_to` is not told.
    pub quiet: bool,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.reply_to.is_none()
    }
}

/// Where a draft belongs: a channel, or a thread in it.
pub(crate) type Place = (ChannelId, Option<MessageId>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Used {
    pub(crate) uses: u32,
    pub(crate) last_ms: i64,
}

/// What the cache has to write, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Changed {
    Draft(Place, Option<Draft>),
    Used(&'static str, Used),
    Tone(Tone),
}

#[derive(Debug, Default)]
pub(crate) struct Device {
    drafts: HashMap<Place, Draft>,
    /// By emoji without a skin tone.
    // ponytail: counts never fade; halve them now and then if old favourites get in the way.
    used: HashMap<&'static str, Used>,
    tone: Tone,
    unkept: Unkept,
}

/// What changed since the cache last took it.
#[derive(Debug, Default)]
struct Unkept {
    drafts: HashSet<Place>,
    used: HashSet<&'static str>,
    tone: bool,
    /// The sync thread was told, and has not looked yet.
    told: bool,
}

impl Device {
    pub(crate) fn load_draft(&mut self, place: Place, draft: Draft) {
        self.drafts.insert(place, draft);
    }

    pub(crate) fn load_used(&mut self, glyph: &str, used: Used) {
        // One this version does not know stays in the cache, for the next version.
        if let Some(glyph) = emoji::untoned(glyph) {
            self.used.insert(glyph, used);
        }
    }

    pub(crate) fn load_tone(&mut self, tone: Tone) {
        self.tone = tone;
    }

    pub(crate) fn draft(&self, place: Place) -> Option<Draft> {
        self.drafts.get(&place).cloned()
    }

    /// Whether anything waits to be sent in a channel or one of its threads.
    pub(crate) fn has_draft(&self, channel: ChannelId) -> bool {
        self.drafts.keys().any(|&(of, _)| of == channel)
    }

    /// Keeps `draft`, or drops the one there; true when there is one now and was none before, or
    /// the other way round.
    pub(crate) fn set_draft(&mut self, place: Place, draft: Option<Draft>) -> bool {
        let draft = draft.filter(|draft| !draft.is_empty());
        if self.drafts.get(&place) == draft.as_ref() {
            return false;
        }
        let is = draft.is_some();
        let was = match draft {
            Some(draft) => self.drafts.insert(place, draft),
            None => self.drafts.remove(&place),
        };
        self.unkept.drafts.insert(place);
        was.is_some() != is
    }

    /// The emoji used most, the last used first among equals, filled up with common ones.
    pub(crate) fn often_used(&self) -> Vec<String> {
        let mut used: Vec<_> = self.used.iter().collect();
        used.sort_by_key(|&(&glyph, used)| Reverse((used.uses, used.last_ms, glyph)));
        let own = used.into_iter().map(|(&glyph, _)| glyph);
        let common = MESSAGE_EMOJI.into_iter();
        own.chain(common.filter(|glyph| !self.used.contains_key(glyph)))
            .take(MESSAGE_EMOJI.len())
            .map(|glyph| emoji::toned(glyph, self.tone).to_owned())
            .collect()
    }

    pub(crate) fn use_emoji(&mut self, glyph: &str, now_ms: i64) {
        let Some(glyph) = emoji::untoned(glyph) else {
            return;
        };
        let used = self.used.entry(glyph).or_insert(Used {
            uses: 0,
            last_ms: 0,
        });
        used.uses = used.uses.saturating_add(1);
        used.last_ms = now_ms;
        self.unkept.used.insert(glyph);
    }

    pub(crate) const fn tone(&self) -> Tone {
        self.tone
    }

    pub(crate) fn set_tone(&mut self, tone: Tone) {
        self.unkept.tone |= self.tone != tone;
        self.tone = tone;
    }

    /// Whether the sync thread has to be told that something changed: once, until it looked.
    pub(crate) fn tells(&mut self) -> bool {
        let Unkept {
            drafts, used, tone, ..
        } = &self.unkept;
        let changed = *tone || !drafts.is_empty() || !used.is_empty();
        changed && !std::mem::replace(&mut self.unkept.told, changed)
    }

    /// What changed since the last call, for the cache.
    pub(crate) fn take_unkept(&mut self) -> Vec<Changed> {
        let unkept = std::mem::take(&mut self.unkept);
        let drafts = unkept.drafts.into_iter();
        let drafts = drafts.map(|place| Changed::Draft(place, self.draft(place)));
        let used = unkept.used.into_iter();
        let used = used.filter_map(|glyph| Some(Changed::Used(glyph, *self.used.get(glyph)?)));
        let tone = unkept.tone.then_some(Changed::Tone(self.tone));
        drafts.chain(used).chain(tone).collect()
    }

    /// The disk refused `changes`: they go along with the next ones.
    pub(crate) fn not_kept(&mut self, changes: &[Changed]) {
        for change in changes {
            match change {
                Changed::Draft(place, _) => {
                    self.unkept.drafts.insert(*place);
                }
                Changed::Used(glyph, _) => {
                    self.unkept.used.insert(glyph);
                }
                Changed::Tone(_) => self.unkept.tone = true,
            }
        }
    }
}

#[cfg(test)]
mod tests;
