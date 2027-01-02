use std::collections::HashSet;

use super::*;

#[test]
fn every_command_is_registered_once() {
    let mut names = HashSet::new();
    let mut keys = HashSet::new();
    let mut actions = HashSet::new();
    for command in &COMMANDS {
        assert!(names.insert(command.name), "{} twice", command.name);
        assert!(
            actions.insert((command.action)().name()),
            "{} has a second row",
            command.name
        );
        assert!(!command.keys.is_empty(), "{} has no shortcut", command.name);
        for key in command.keys {
            assert!(
                keys.insert((command.scope, *key)),
                "{key} is bound twice in one scope"
            );
        }
    }
}

#[test]
fn settings_lists_every_listed_command_once() {
    let headings = by_heading();
    let mut shown = HashSet::new();
    for (heading, commands) in &headings {
        assert!(!commands.is_empty(), "{heading} is empty");
        for command in commands {
            assert!(shown.insert(command.name), "{} twice", command.name);
        }
    }
    let listed: HashSet<_> = COMMANDS
        .iter()
        .filter(|command| command.listed)
        .map(|command| command.name)
        .collect();
    assert_eq!(shown, listed);
    for name in HEADINGS.iter().flat_map(|(_, names)| *names) {
        assert!(listed.contains(name), "no command is called {name}");
    }
}

/// Keys macOS keeps for itself, whatever app is in front.
const MAC_OWNS: [&str; 14] = [
    "cmd-q",
    "cmd-w",
    "cmd-h",
    "cmd-m",
    "cmd-alt-h",
    "cmd-tab",
    "cmd-space",
    "cmd-`",
    "cmd-shift-3",
    "cmd-shift-4",
    "cmd-shift-5",
    "cmd-shift-q",
    "cmd-alt-d",
    "cmd-,",
];

#[test]
fn on_a_mac_no_shortcut_is_taken_twice_or_belongs_to_the_system() {
    let mut taken = HashSet::new();
    for command in &COMMANDS {
        for keys in command.keys {
            let mac = crate::keys::native_on(true, keys);
            assert!(!mac.contains("ctrl"), "{} still uses Ctrl", command.name);
            assert!(
                !MAC_OWNS.contains(&mac.as_str()),
                "{} takes {mac}",
                command.name
            );
            assert!(
                taken.insert((command.scope, mac.clone())),
                "{mac} is bound twice"
            );
        }
    }
}
