use super::*;

#[test]
fn windows_keeps_the_table_as_it_is() {
    for keys in ["ctrl-shift-n", "alt-left", "ctrl-delete", "g i", "ctrl--"] {
        assert_eq!(native_on(false, keys), keys);
    }
    assert_eq!(label_on(false, "ctrl-shift-n"), "Ctrl+Shift+N");
    assert_eq!(label_on(false, "g i"), "G then I");
}

#[test]
fn a_mac_uses_command_and_its_own_delete_and_history_keys() {
    assert_eq!(native_on(true, "ctrl-shift-n"), "cmd-shift-n");
    assert_eq!(native_on(true, "ctrl-delete"), "cmd-backspace");
    assert_eq!(native_on(true, "alt-shift-delete"), "alt-shift-backspace");
    assert_eq!(native_on(true, "alt-left"), "cmd-[");
    assert_eq!(native_on(true, "alt-right"), "cmd-]");
    assert_eq!(native_on(true, "ctrl-alt-left"), "cmd-alt-left");
    assert_eq!(native_on(true, "ctrl--"), "cmd--");
    assert_eq!(native_on(true, "g i"), "g i");
}

#[test]
fn a_mac_shows_symbols_in_the_order_its_menus_do() {
    assert_eq!(label_on(true, "ctrl-shift-n"), "⇧⌘N");
    assert_eq!(label_on(true, "ctrl-alt-left"), "⌥⌘←");
    assert_eq!(label_on(true, "ctrl-delete"), "⌘⌫");
    assert_eq!(label_on(true, "ctrl--"), "⌘-");
    assert_eq!(label_on(true, "alt-left"), "⌘[");
    assert_eq!(label_on(true, "g i"), "G then I");
}

#[test]
fn shortcuts_named_in_a_sentence_follow_the_system() {
    let cases = [
        ("Create project, Ctrl+Shift+N", "Create project, ⇧⌘N"),
        ("Back, Alt+Left", "Back, ⌘["),
        ("Create one with Ctrl+Shift+N.", "Create one with ⇧⌘N."),
        ("Collapse sidebar  Ctrl+\\", "Collapse sidebar  ⌘\\"),
        (
            "Pinned WEB-12. Ctrl+K lists it.",
            "Pinned WEB-12. ⌘K lists it.",
        ),
        (
            "Ctrl with + or \u{2212} changes it",
            "⌘ with + or \u{2212} changes it",
        ),
        ("Ctrl Enter to send", "⌘ Enter to send"),
        ("Delete, Ctrl+Delete", "Delete, ⌘⌫"),
        ("Delete, Shift+Del", "Delete, ⇧⌫"),
        ("C++ and A+B stay", "C++ and A+B stay"),
    ];
    for (windows, mac) in cases {
        assert_eq!(mac_hint(windows), mac);
    }
}
