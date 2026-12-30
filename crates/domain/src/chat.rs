//! Chat: who may read, write and manage which channel, what a message may hold, and which files
//! are programs.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Actor, ChannelId, DomainError, MembershipStatus, MessageId, Permission, Presence, RoleKind,
    UserId, allowed, call_places, can_moderate_channel, can_run_workspace, disk_name,
};

/// Longest message, in characters.
pub const MESSAGE_MAX: usize = 10_000;
pub const CHANNEL_NAME_MAX: usize = 80;
pub const CHANNEL_TOPIC_MAX: usize = 250;
/// Most people added while making a channel.
pub const CHANNEL_START_MAX: usize = 200;
pub const FILES_PER_MESSAGE_MAX: usize = 10;
pub const CHAT_FILE_MAX_BYTES: usize = 50 * 1024 * 1024;
/// Newest messages of each channel a device starts with; it asks for older ones.
pub const RECENT_MESSAGES: i64 = 30;
/// Most messages in one page of older ones.
pub const MESSAGE_PAGE: usize = 50;
/// Most decisions the log holds: the last ones decided.
// ponytail: page them, and search on the server, once a workspace has more.
pub const DECISIONS_SHOWN: u16 = 500;
/// How long a deleted message can still come back; then it is gone for good.
pub const DELETED_MESSAGE_DAYS: i32 = 30;
/// How long an uploaded file waits for its message.
pub const UNSENT_FILE_DAYS: i32 = 7;
/// Most files of one person that wait for their messages.
pub const UNSENT_FILES_MAX: i64 = 100;
/// The bytes of those together: two messages full of the largest files.
pub const UNSENT_BYTES_MAX: i64 = 1024 * 1024 * 1024;
/// Most different emoji on one message.
pub const REACTIONS_PER_MESSAGE_MAX: usize = 20;
/// Most pinned messages of one channel.
pub const PINS_MAX: i64 = 250;
/// Most channels and people a message is passed on to at once.
pub const FORWARD_MAX: usize = 5;
/// Most messages that pass on the same one: each of them changes with it.
pub const FORWARDS_MAX: i64 = 200;
/// Telling more people than this at once asks first.
pub const SHOUT_ASKS_ABOVE: usize = 10;
/// How long one person's messages in a row go under one heading.
pub const GROUPED_MS: i64 = 7 * 60 * 1000;
/// How far ahead a channel can be muted: a year.
pub const MUTE_MAX_MS: i64 = 366 * 24 * 60 * 60 * 1000;
/// How long "is typing" stays after the last word of it.
pub const TYPING_MS: i64 = 6_000;
/// Most people in one voice channel at once.
pub const VOICE_MAX: usize = 25;

/// Who a channel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChannelKind {
    /// Everyone but guests.
    Public,
    /// The people in it.
    Private,
    /// The people in it, who may be guests.
    Client,
    /// Two people.
    Direct,
}

/// What a person hears about a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum Notify {
    #[default]
    All,
    /// Mentions of them and replies to them.
    Mentions,
    Nothing,
}

impl Notify {
    /// Whether a new message rings; `to_them` is whether it mentions or answers them.
    pub const fn rings(self, to_them: bool) -> bool {
        match self {
            Self::All => true,
            Self::Mentions => to_them,
            Self::Nothing => false,
        }
    }
}

/// Who writes in a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum Writers {
    /// The people chosen for it, whoever made it and whoever runs the workspace.
    Chosen,
    /// Whoever reads it.
    #[default]
    #[serde(other)]
    Everyone,
}

/// Whom a message tells besides the people it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shout {
    /// Everyone in the channel.
    Everyone,
    /// Those of them who are online.
    Here,
}

impl Shout {
    /// Whether it tells someone seen like this. Being away is not being here; in a call or not to be
    /// disturbed is, as the notice waits for them without a sound.
    pub const fn reaches(self, presence: Presence) -> bool {
        matches!(self, Self::Everyone)
            || matches!(
                presence,
                Presence::Online | Presence::InCall | Presence::DoNotDisturb
            )
    }
}

/// How present a person is by a device of theirs, never stored. What others see is
/// [`Shown`](crate::Shown).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum Online {
    #[default]
    Offline,
    Away,
    Active,
}

/// A channel as one person stands to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each says one thing, and any of them go together"
)]
pub struct Room {
    pub kind: ChannelKind,
    pub member: bool,
    /// They are among those who write, which is everyone unless [`Writers::Chosen`].
    pub writes: bool,
    /// They made the channel or are one of its managers: they moderate it and its calls.
    pub manages: bool,
    /// Banned from it: it is closed to them, whatever its kind.
    pub banned: bool,
}

impl Room {
    /// One where everybody writes, seen by someone who neither manages it nor is banned from it.
    pub const fn new(kind: ChannelKind, member: bool) -> Self {
        Self {
            kind,
            member,
            writes: true,
            manages: false,
            banned: false,
        }
    }

    /// `chosen` is whether this person was chosen to write or made the channel.
    #[must_use]
    pub fn written_by(self, writers: Writers, chosen: bool) -> Self {
        Self {
            writes: writers == Writers::Everyone || chosen,
            ..self
        }
    }

    /// `manages` is whether this person made the channel or is one of its managers.
    #[must_use]
    pub const fn managed(self, manages: bool) -> Self {
        Self { manages, ..self }
    }

    #[must_use]
    pub const fn banned(self, banned: bool) -> Self {
        Self { banned, ..self }
    }
}

/// Reading a channel, its people and its files. A guest reads only what is meant for guests, also
/// when they were in a private channel before they became one.
pub fn can_read_channel(actor: &Actor, room: Room) -> bool {
    actor.status == MembershipStatus::Active
        && !room.banned
        && match room.kind {
            ChannelKind::Public => !actor.kind.guest(),
            ChannelKind::Private => room.member && !actor.kind.guest(),
            ChannelKind::Client | ChannelKind::Direct => room.member,
        }
}

/// Writing, answering and reacting; in a voice channel, speaking.
pub fn can_post(actor: &Actor, room: Room) -> bool {
    can_read_channel(actor, room)
        && !actor.timed_out
        && (room.kind != ChannelKind::Public || allowed(actor, Permission::PostPublicly))
        && (room.writes || can_run_workspace(actor))
}

/// Telling everyone in a channel at once.
pub fn can_shout(actor: &Actor, room: Room) -> bool {
    can_post(actor, room)
        && room.kind != ChannelKind::Direct
        && allowed(actor, Permission::TellEveryone)
}

/// Making a channel. A direct one opens with [`can_open_direct`] instead.
pub fn can_create_channel(actor: &Actor, kind: ChannelKind) -> bool {
    kind != ChannelKind::Direct
        && !actor.kind.guest()
        && !actor.timed_out
        && allowed(actor, Permission::CreateChannels)
}

/// Whether a channel of this kind can be a voice channel. Who reads one may listen, and who may
/// write in it may speak: [`can_read_channel`] and [`can_post`].
pub const fn can_have_voice(kind: ChannelKind) -> bool {
    !matches!(kind, ChannelKind::Direct)
}

/// Whether one more person fits beside the `others` into the call of a channel limited to `most`.
pub fn voice_has_room(others: usize, most: Option<u8>) -> bool {
    others < call_places(most)
}

/// Beginning conversations at all: a guest answers, but does not begin one.
pub fn can_start_chats(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active && !actor.kind.guest()
}

/// Starting a conversation with one other person.
pub fn can_open_direct(actor: &Actor, other: UserId, status: MembershipStatus) -> bool {
    can_start_chats(actor) && other != actor.user && status == MembershipStatus::Active
}

/// Bringing people into a channel at all; [`can_add_to_channel`] says whom.
pub fn can_add_people(actor: &Actor, room: Room) -> bool {
    room.kind != ChannelKind::Direct && !actor.kind.guest() && can_read_channel(actor, room)
}

/// Bringing `person`, who may be the actor, into a channel.
pub fn can_add_to_channel(
    actor: &Actor,
    room: Room,
    person: RoleKind,
    status: MembershipStatus,
) -> bool {
    can_add_people(actor, room)
        && status == MembershipStatus::Active
        && match room.kind {
            ChannelKind::Public | ChannelKind::Private => !person.guest(),
            ChannelKind::Client => true,
            ChannelKind::Direct => false,
        }
}

/// Renaming, archiving and taking people out: whoever made the channel or runs the workspace, if
/// they read it.
pub fn can_manage_channel(actor: &Actor, room: Room, creator: Option<UserId>) -> bool {
    can_read_channel(actor, room)
        && room.kind != ChannelKind::Direct
        && !actor.kind.guest()
        && !actor.timed_out
        && (creator == Some(actor.user) || can_run_workspace(actor))
}

/// Leaving, or taking someone out. Whoever moderates the channel takes out too: `powers_over`.
pub fn can_remove_from_channel(
    actor: &Actor,
    room: Room,
    creator: Option<UserId>,
    person: UserId,
) -> bool {
    if person == actor.user {
        room.kind != ChannelKind::Direct && can_read_channel(actor, room)
    } else {
        can_manage_channel(actor, room, creator)
    }
}

/// Only the author changes what a message says.
pub fn can_edit_message(actor: &Actor, room: Room, author: UserId) -> bool {
    can_post(actor, room) && actor.user == author
}

/// The author, also while they may not write, or whoever moderates the channel. Nobody moderates
/// a direct one.
pub fn can_delete_message(actor: &Actor, room: Room, author: UserId) -> bool {
    can_read_channel(actor, room) && (actor.user == author || can_moderate_channel(actor, room))
}

/// Bringing a deleted message back: whoever deleted it, or moderates people. Who only made or
/// manages the channel could else undo what an admin took down, their own words among it.
pub fn can_restore_message(actor: &Actor, room: Room, deleter: UserId) -> bool {
    let by_right = allowed(actor, Permission::ModeratePeople) && can_moderate_channel(actor, room);
    can_read_channel(actor, room) && !actor.timed_out && (actor.user == deleter || by_right)
}

/// Pinning a message, marking it as a decision, or putting a task on it.
pub fn can_mark_message(actor: &Actor, room: Room) -> bool {
    can_post(actor, room) && !actor.kind.guest()
}

/// Whether `actor` sees who is online: guests only for people they share a channel with.
pub fn can_see_online(actor: &Actor, shares_channel: bool) -> bool {
    actor.status == MembershipStatus::Active && (!actor.kind.guest() || shares_channel)
}

/// Whether a message in `thread`, or in the channel itself, may reply to `to`, which is in
/// `its_thread`: both stand in the same place, and a thread begins with the message it is about.
pub fn can_reply(thread: Option<MessageId>, to: MessageId, its_thread: Option<MessageId>) -> bool {
    its_thread == thread || thread == Some(to)
}

/// Whether a channel can be muted until then.
pub const fn can_mute(until_ms: i64, now_ms: i64) -> bool {
    until_ms <= now_ms.saturating_add(MUTE_MAX_MS)
}

/// Set in the id of every direct channel. In others this bit belongs to the time they were made,
/// and stays unset for thousands of years.
const DIRECT: u128 = 1 << 127;

/// The id of the direct channel of two people, the same whoever asks and whatever device is
/// offline, so a pair never gets two. Shaped like every other id, but see [`is_direct`].
pub fn direct_channel(a: UserId, b: UserId) -> ChannelId {
    let (a, b) = (a.as_uuid(), b.as_uuid());
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    let mixed = low
        .as_u128()
        .rotate_left(41)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835)
        .wrapping_add(high.as_u128());
    let bits = mixed ^ (mixed >> 67);
    // Version 7 and the variant every UUID has.
    let shaped = bits & !(0xF << 76) & !(0x3 << 62) | (0x7 << 76) | (0x2 << 62);
    ChannelId::from_uuid(Uuid::from_u128(shaped | DIRECT))
}

/// Whether `id` is one [`direct_channel`] makes; no other channel may take it.
pub const fn is_direct(id: ChannelId) -> bool {
    id.as_uuid().as_u128() & DIRECT != 0
}

/// Whether one more file of `size` bytes may wait for its message beside those that do.
pub const fn may_wait(files: i64, bytes: i64, size: i64) -> bool {
    files < UNSENT_FILES_MAX && bytes.saturating_add(size) <= UNSENT_BYTES_MAX
}

/// `raw` without surrounding space. A message needs text unless it `carries` a file, a task or
/// another message.
pub fn message_text(raw: &str, carries: bool) -> Result<&str, DomainError> {
    let text = raw.trim();
    if text.is_empty() && !carries {
        Err(DomainError::EmptyMessage)
    } else if text.chars().count() > MESSAGE_MAX {
        Err(DomainError::MessageTooLong)
    } else {
        Ok(text)
    }
}

/// A channel's name as it is kept: lowercase words joined by dashes.
pub fn channel_name(raw: &str) -> Result<String, DomainError> {
    let words = raw
        .split(|c: char| !c.is_alphanumeric() && !is_mark(c))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let name = words.join("-").to_lowercase();
    if !name.chars().any(char::is_alphanumeric) {
        Err(DomainError::EmptyName)
    } else if name.chars().count() > CHANNEL_NAME_MAX {
        Err(DomainError::NameTooLong)
    } else {
        Ok(name)
    }
}

/// Vowel signs and joins inside words of Indic scripts, which are not letters on their own.
const fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0DFF}' | '\u{200C}' | '\u{200D}')
}

/// One line about a channel; may be empty.
pub fn channel_topic(raw: &str) -> Result<&str, DomainError> {
    let topic = raw.trim();
    if topic.chars().any(char::is_control) {
        Err(DomainError::InvalidName)
    } else if topic.chars().count() > CHANNEL_TOPIC_MAX {
        Err(DomainError::NoteTooLong)
    } else {
        Ok(topic)
    }
}

/// What a message is answered with until this person has their own favourites; the first three are
/// the quick ones. Any other emoji works too, see [`message_emoji`].
pub const MESSAGE_EMOJI: [&str; 32] = [
    "👍", "✅", "🎉", "❤️", "😄", "👀", "🙏", "🚀", "💯", "🔥", "👏", "🤔", "😅", "😮", "😢", "💡",
    "⭐", "⚠️", "❌", "➕", "📌", "📎", "📅", "⏰", "🐛", "🧪", "🎨", "💰", "📈", "☕", "🌱", "🏁",
];

/// The emoji `raw` is, as it is stored.
pub fn message_emoji(raw: &str) -> Option<&'static str> {
    emojis::get(raw).map(emojis::Emoji::as_str)
}

/// Emoji of its own one workspace may have.
pub const WORKSPACE_EMOJI_MAX: usize = 200;

/// The name of a workspace's own emoji: not one that every emoji list knows.
pub fn emoji_name(raw: &str) -> Result<&str, DomainError> {
    let name = raw.trim().trim_matches(':');
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    if name.len() < 2 {
        Err(DomainError::EmptyName)
    } else if name.len() > 32 {
        Err(DomainError::NameTooLong)
    } else if !name.bytes().all(plain) || emojis::get_by_shortcode(name).is_some() {
        Err(DomainError::EmojiName)
    } else {
        Ok(name)
    }
}

/// The name in ":name:", as a message or reaction carries a workspace's own emoji.
pub fn custom_emoji(raw: &str) -> Option<&str> {
    let name = raw.strip_prefix(':')?.strip_suffix(':')?;
    (emoji_name(name) == Ok(name)).then_some(name)
}

/// Adding a workspace's own emoji and taking them away.
pub fn can_add_emoji(actor: &Actor) -> bool {
    can_create_channel(actor, ChannelKind::Public)
}

/// Endings a computer runs when the file is opened.
const PROGRAM_ENDINGS: [&str; 56] = [
    "apk",
    "app",
    "appimage",
    "application",
    "appref-ms",
    "appx",
    "appxbundle",
    "bash",
    "bat",
    "chm",
    "cmd",
    "com",
    "command",
    "cpl",
    "deb",
    "dll",
    "dmg",
    "dylib",
    "elf",
    "exe",
    "gadget",
    "hta",
    "inf",
    "jar",
    "js",
    "jse",
    "lnk",
    "msc",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "mst",
    "ocx",
    "pif",
    "pkg",
    "ps1",
    "psd1",
    "psm1",
    "reg",
    "rpm",
    "run",
    "scf",
    "scr",
    "sh",
    "so",
    "sys",
    "url",
    "vb",
    "vbe",
    "vbs",
    "ws",
    "wsc",
    "wsf",
    "wsh",
    "zsh",
];

/// How many bytes from its start [`is_program`] needs of a file.
pub const PROGRAM_HEAD: usize = 64;

/// Whether a file is a program, by its name, by the one it gets on a disk, or by how it starts
/// whatever it is called.
pub fn is_program(name: &str, head: &[u8]) -> bool {
    let kept = disk_name(name);
    // Windows drops dots and spaces at the end, and what follows a colon names a hidden stream.
    let named = name.split(':').chain([kept.as_str()]).any(|part| {
        part.trim_end_matches(['.', ' '])
            .rsplit_once('.')
            .is_some_and(|(_, ending)| {
                PROGRAM_ENDINGS.contains(&ending.trim().to_ascii_lowercase().as_str())
            })
    });
    let head = &head[..head.len().min(PROGRAM_HEAD)];
    // Windows, Linux, macOS (and Java), Android, a shortcut, a script.
    let windows = head.starts_with(b"MZ") && head.contains(&0);
    let others: [&[u8]; 9] = [
        b"\x7fELF",
        b"\xfe\xed\xfa\xce",
        b"\xfe\xed\xfa\xcf",
        b"\xce\xfa\xed\xfe",
        b"\xcf\xfa\xed\xfe",
        b"\xca\xfe\xba\xbe",
        b"dex\n",
        b"L\0\0\0\x01\x14\x02\0",
        b"#!",
    ];
    named || windows || others.iter().any(|magic| head.starts_with(magic))
}

#[cfg(test)]
mod tests;
