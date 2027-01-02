use gpui_kit::Keystroke;

use super::{KEPT, PLAIN, UNKNOWN, refusal, written};

#[test]
fn a_talk_key_is_one_that_nobody_types_with() {
    for keys in [
        "f8",
        "f1",
        "f24",
        "shift-f8",
        "ctrl-shift-space",
        "ctrl-alt-t",
    ] {
        assert_eq!(refusal(keys), None, "{keys}");
    }
    for keys in ["a", "space", "shift-a", "ctrl-c", "alt-left", "f"] {
        assert_eq!(refusal(keys), Some(PLAIN), "{keys}");
    }
    for keys in ["ctrl-alt-delete", "alt-f4"] {
        assert_eq!(refusal(keys), Some(KEPT), "{keys}");
    }
    assert_eq!(refusal("ctrl-shift-ß"), Some(UNKNOWN));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn what_is_pressed_is_written_down() {
    let press = |keys: &'static str| written(&Keystroke::parse(keys).unwrap());
    assert_eq!(press("f8").as_deref(), Some("f8"));
    assert_eq!(
        press("shift-ctrl-space").as_deref(),
        Some("ctrl-shift-space")
    );
    assert_eq!(press("ctrl-alt--").as_deref(), Some("ctrl-alt--"));
    assert_eq!(press("ctrl"), None, "waits for the rest");
}

/// Registers a real key of this computer for a moment.
#[cfg(windows)]
#[test]
#[ignore = "takes a key from the whole computer"]
fn a_key_is_taken_once_and_given_back() {
    let first = super::TalkKey::take("ctrl-alt-shift-f23");
    assert!(first.is_some());
    assert!(super::TalkKey::take("ctrl-alt-shift-f23").is_none());
    drop(first);
    assert!(super::TalkKey::take("ctrl-alt-shift-f23").is_some());
}
