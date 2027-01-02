use uuid::Uuid;

use super::*;

const ROOM: ChannelId = ChannelId::from_uuid(Uuid::from_u128(50));
const ROOT: MessageId = MessageId::from_uuid(Uuid::from_u128(60));

fn draft(text: &str) -> Draft {
    Draft {
        text: text.into(),
        ..Draft::default()
    }
}

#[test]
fn a_draft_is_there_until_it_is_empty() {
    let mut device = Device::default();
    assert!(device.set_draft((ROOM, None), Some(draft("hel"))));
    assert!(
        !device.set_draft((ROOM, None), Some(draft("hello"))),
        "the mark on the channel stays"
    );
    device.set_draft((ROOM, Some(ROOT)), Some(draft("in the thread")));
    assert_eq!(device.draft((ROOM, None)), Some(draft("hello")));
    assert!(device.set_draft((ROOM, None), Some(draft("  \n"))));
    assert_eq!(device.draft((ROOM, None)), None);
    assert!(device.has_draft(ROOM), "the thread still has one");
    device.set_draft((ROOM, Some(ROOT)), None);
    assert!(!device.has_draft(ROOM));
    // What it replies to is kept without a word.
    let reply = Draft {
        reply_to: Some(ROOT),
        quiet: true,
        ..Draft::default()
    };
    assert!(device.set_draft((ROOM, None), Some(reply.clone())));
    assert_eq!(device.draft((ROOM, None)), Some(reply));
}

#[test]
fn the_cache_is_told_once_and_gets_only_the_last_of_many_letters() {
    let mut device = Device::default();
    assert!(!device.tells(), "nothing changed");
    device.set_draft((ROOM, None), Some(draft("h")));
    assert!(device.tells());
    device.set_draft((ROOM, None), Some(draft("hi")));
    assert!(!device.tells(), "it was told, and has not looked yet");
    let changes = device.take_unkept();
    assert_eq!(changes, [Changed::Draft((ROOM, None), Some(draft("hi")))]);
    assert_eq!(device.take_unkept(), []);
    device.set_draft((ROOM, None), Some(draft("hi")));
    assert!(!device.tells(), "the same again is no change");

    device.not_kept(&changes);
    device.set_tone(Tone::Dark);
    assert!(device.tells(), "a refused one goes along with the next");
    assert_eq!(device.take_unkept().len(), 2);
}

#[test]
fn the_most_used_emoji_come_first_in_ones_own_tone() {
    let mut device = Device::default();
    assert_eq!(device.often_used(), MESSAGE_EMOJI);
    for (glyph, at) in [("🦩", 1), ("👍🏿", 2), ("🦩", 3), ("🐛", 4), ("words", 5)] {
        device.use_emoji(glyph, at);
    }
    device.set_tone(Tone::Medium);
    let often = device.often_used();
    assert_eq!(often[..4], ["🦩", "🐛", "👍🏽", "✅"]);
    assert_eq!(often.len(), MESSAGE_EMOJI.len());
    let mut once = often.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), often.len());
}
