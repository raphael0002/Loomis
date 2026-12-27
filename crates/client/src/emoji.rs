//! The emoji an app offers: in groups, by name, and in the skin tone someone picked. The list is
//! the `emojis` crate's, the same on the server and on every device.
use std::sync::LazyLock;

use domain::MESSAGE_EMOJI;
use emojis::{Group as Kind, SkinTone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Emoji {
    pub glyph: &'static str,
    pub name: &'static str,
    /// What one types between colons; the name for the few that have none.
    pub code: &'static str,
}

#[derive(Debug)]
pub struct Group {
    pub name: &'static str,
    pub emoji: Vec<Emoji>,
}

/// The skin tone for every emoji that has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tone {
    /// The yellow one.
    #[default]
    None,
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

impl Tone {
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Light,
        Self::MediumLight,
        Self::Medium,
        Self::MediumDark,
        Self::Dark,
    ];

    const fn skin(self) -> SkinTone {
        match self {
            Self::None => SkinTone::Default,
            Self::Light => SkinTone::Light,
            Self::MediumLight => SkinTone::MediumLight,
            Self::Medium => SkinTone::Medium,
            Self::MediumDark => SkinTone::MediumDark,
            Self::Dark => SkinTone::Dark,
        }
    }

    /// As the cache keeps it.
    pub(crate) const fn number(self) -> u8 {
        self as u8
    }

    pub(crate) fn from_number(number: u8) -> Self {
        let tones = Self::ALL.into_iter();
        tones
            .clone()
            .find(|tone| tone.number() == number)
            .unwrap_or_default()
    }
}

const KINDS: [(Kind, &str); 9] = [
    (Kind::SmileysAndEmotion, "Smileys"),
    (Kind::PeopleAndBody, "People"),
    (Kind::AnimalsAndNature, "Animals and nature"),
    (Kind::FoodAndDrink, "Food and drink"),
    (Kind::TravelAndPlaces, "Travel and places"),
    (Kind::Activities, "Activities"),
    (Kind::Objects, "Objects"),
    (Kind::Symbols, "Symbols"),
    (Kind::Flags, "Flags"),
];

static GROUPS: LazyLock<Vec<Group>> = LazyLock::new(|| {
    let group = |(kind, name): (Kind, &'static str)| Group {
        name,
        emoji: kind.emojis().filter(|e| is_drawn(e)).map(shown).collect(),
    };
    KINDS.into_iter().map(group).collect()
});

/// An emoji with the lowercase words it is found by.
struct Entry {
    emoji: Emoji,
    /// Its codes, then its name.
    keys: Vec<String>,
    common: bool,
}

static INDEX: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let entry = |found: &'static emojis::Emoji| Entry {
        emoji: shown(found),
        keys: found
            .shortcodes()
            .chain([found.name()])
            .map(searched)
            .collect(),
        common: MESSAGE_EMOJI.contains(&found.as_str()),
    };
    emojis::iter().filter(|e| is_drawn(e)).map(entry).collect()
});

fn shown(emoji: &'static emojis::Emoji) -> Emoji {
    Emoji {
        glyph: emoji.as_str(),
        name: emoji.name(),
        code: emoji.shortcode().unwrap_or(emoji.name()),
    }
}

/// Windows has no pictures for the flags of countries: it shows their letters instead.
fn is_drawn(emoji: &emojis::Emoji) -> bool {
    let of_country = |c| matches!(c, '\u{1F1E6}'..='\u{1F1FF}' | '\u{E0020}'..='\u{E007F}');
    !cfg!(windows) || !emoji.as_str().contains(of_country)
}

/// As both sides of a search are compared: lowercase, words apart by one space.
fn searched(raw: &str) -> String {
    let words = raw.split(|c: char| c.is_whitespace() || matches!(c, '_' | ':' | ','));
    let words: Vec<String> = words
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join(" ")
}

/// Every emoji this computer draws, without skin tones, group by group.
pub fn groups() -> &'static [Group] {
    &GROUPS
}

/// The emoji a name, a code such as `:roc`, or the emoji itself stands for, the best match first.
pub fn search(query: &str, limit: usize) -> Vec<Emoji> {
    if let Some(glyph) = untoned(query.trim()) {
        let itself = INDEX.iter().filter(|entry| entry.emoji.glyph == glyph);
        return itself.map(|entry| entry.emoji).take(limit).collect();
    }
    let query = searched(query);
    if query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<_> = INDEX
        .iter()
        .filter_map(|entry| {
            let ranks = entry.keys.iter().filter_map(|key| rank(key, &query));
            let (rank, length) = ranks.min()?;
            Some(((rank, !entry.common, length), entry.emoji))
        })
        .collect();
    // Stable: equals stay in the order of the groups.
    found.sort_by_key(|&(rank, _)| rank);
    found.into_iter().map(|(_, e)| e).take(limit).collect()
}

/// How well `query` finds `key`, best first: all of it, its start, the starts of its words, or a
/// part. Shorter keys go first.
fn rank(key: &str, query: &str) -> Option<(u8, usize)> {
    let starts = |word: &str| key.split(' ').any(|of| of.starts_with(word));
    let rank = if key == query {
        0
    } else if key.starts_with(query) {
        1
    } else if query.split(' ').all(starts) {
        2
    } else if key.contains(query) {
        3
    } else {
        return None;
    };
    Some((rank, key.len()))
}

/// `glyph` in `tone`; as it is when it has no tones.
pub fn toned(glyph: &str, tone: Tone) -> &str {
    let toned = emojis::get(glyph).and_then(|emoji| emoji.with_skin_tone(tone.skin()));
    toned.map_or(glyph, emojis::Emoji::as_str)
}

/// Whether `glyph` came with the emoji of 2020 or later, which older computers have no pictures for.
pub fn is_recent(glyph: &str) -> bool {
    emojis::get(glyph).is_some_and(|emoji| emoji.unicode_version().major() >= 13)
}

/// The emoji `glyph` is, without its skin tone; `None` when it is none.
pub(crate) fn untoned(glyph: &str) -> Option<&'static str> {
    let emoji = emojis::get(glyph)?;
    let plain = emoji.with_skin_tone(SkinTone::Default);
    Some(plain.unwrap_or(emoji).as_str())
}

#[cfg(test)]
mod tests;
