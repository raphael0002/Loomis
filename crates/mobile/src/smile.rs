//! The client's emoji as the app gets them: in the skin tone this person chose.
use client::{Engine, emoji};

use crate::message::{Emoji, EmojiBook, EmojiGroup, Tone};

impl Emoji {
    pub(crate) fn of(one: &emoji::Emoji, tone: emoji::Tone) -> Self {
        Self {
            glyph: emoji::toned(one.glyph, tone).to_owned(),
            name: one.name.to_owned(),
            code: one.code.to_owned(),
        }
    }
}

impl EmojiBook {
    pub(crate) fn of(engine: &Engine) -> Self {
        let tone = engine.tone();
        let groups = emoji::groups().iter().map(|group| EmojiGroup {
            name: group.name.to_owned(),
            emoji: group.emoji.iter().map(|one| Emoji::of(one, tone)).collect(),
        });
        Self {
            tone: tone.into(),
            often: engine.often_used(),
            groups: groups.collect(),
        }
    }
}

macro_rules! same {
    ($($tone:ident),*) => {
        impl From<Tone> for emoji::Tone {
            fn from(tone: Tone) -> Self {
                match tone { $(Tone::$tone => Self::$tone),* }
            }
        }
        impl From<emoji::Tone> for Tone {
            fn from(tone: emoji::Tone) -> Self {
                match tone { $(emoji::Tone::$tone => Self::$tone),* }
            }
        }
    };
}
same!(None, Light, MediumLight, Medium, MediumDark, Dark);
