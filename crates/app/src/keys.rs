//! Shortcuts as this system has them. Every shortcut is written once, the Windows way
//! (`ctrl-shift-n`, "Ctrl+Shift+N"). On a Mac they are bound to and shown with Command, and the
//! few keys a Mac has other habits for are changed.
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

use gpui_kit::{Action, KeyBinding};

pub(crate) mod talk;

pub(crate) const MAC: bool = cfg!(target_os = "macos");

/// Binds `keys`, written the Windows way.
pub(crate) fn bind<A: Action>(keys: &'static str, action: A, context: Option<&str>) -> KeyBinding {
    let keys = if MAC {
        kept(keys, |keys| native_on(true, keys))
    } else {
        keys
    };
    KeyBinding::new(keys, action, context)
}

/// `ctrl-shift-n` as "Ctrl+Shift+N" or "⇧⌘N", and `g i` as "G then I".
pub(crate) fn label(keys: &str) -> String {
    label_on(MAC, keys)
}

/// `text` with the shortcuts it names, such as "Undo, Ctrl+Z", written this system's way.
pub(crate) fn hint(text: &'static str) -> &'static str {
    if MAC { kept(text, mac_hint) } else { text }
}

/// `keys`, such as "Control+B", as a screen reader is told them.
pub(crate) fn aria(keys: &'static str) -> &'static str {
    if MAC {
        kept(keys, |keys| keys.replace("Control+", "Meta+"))
    } else {
        keys
    }
}

/// What `write` makes of `text`. Only the app's own shortcuts and texts come here, a few hundred,
/// so each is written once and kept for good.
fn kept(text: &'static str, write: fn(&str) -> String) -> &'static str {
    static KEPT: Mutex<BTreeMap<&str, &str>> = Mutex::new(BTreeMap::new());
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    kept.entry(text).or_insert_with(|| write(text).leak())
}

pub(crate) fn native_on(mac: bool, keys: &str) -> String {
    match keys {
        _ if !mac => keys.to_owned(),
        // Option with an arrow moves by words in a Mac's text fields.
        "alt-left" => "cmd-[".to_owned(),
        "alt-right" => "cmd-]".to_owned(),
        _ => keys.replace("ctrl-", "cmd-").replace("delete", "backspace"),
    }
}

fn label_on(mac: bool, keys: &str) -> String {
    let chord = if mac { mac_chord } else { windows_chord };
    keys.split(' ')
        .map(chord)
        .collect::<Vec<_>>()
        .join(" then ")
}

/// The modifiers of `keys` and its key, which may itself be a dash.
fn parts(keys: &str) -> (Vec<&str>, &str) {
    let at = keys
        .char_indices()
        .rev()
        .skip(1)
        .find(|(_, c)| *c == '-')
        .map(|(at, _)| at);
    match at {
        Some(at) => (keys[..at].split('-').collect(), &keys[at + 1..]),
        None => (Vec::new(), keys),
    }
}

fn arrow(key: &str) -> Option<&'static str> {
    Some(match key {
        "up" => "↑",
        "down" => "↓",
        "left" => "←",
        "right" => "→",
        _ => return None,
    })
}

fn windows_chord(keys: &str) -> String {
    let (modifiers, key) = parts(keys);
    let mut shown: Vec<String> = modifiers
        .into_iter()
        .map(|modifier| match modifier {
            "ctrl" => "Ctrl".to_owned(),
            "shift" => "Shift".to_owned(),
            "alt" => "Alt".to_owned(),
            other => other.to_uppercase(),
        })
        .collect();
    shown.push(match key {
        "escape" => "Esc".to_owned(),
        "delete" => "Delete".to_owned(),
        "tab" => "Tab".to_owned(),
        key => arrow(key).map_or_else(|| key.to_uppercase(), str::to_owned),
    });
    shown.join("+")
}

fn mac_chord(keys: &str) -> String {
    let keys = native_on(true, keys);
    let (modifiers, key) = parts(&keys);
    // The order Apple's menus use.
    let mut shown: String = [("alt", '⌥'), ("shift", '⇧'), ("cmd", '⌘')]
        .into_iter()
        .filter(|(name, _)| modifiers.contains(name))
        .map(|(_, symbol)| symbol)
        .collect();
    shown.push_str(&match key {
        "escape" => "Esc".to_owned(),
        "backspace" => "⌫".to_owned(),
        "tab" => "⇥".to_owned(),
        "enter" => "↩".to_owned(),
        key => arrow(key).map_or_else(|| key.to_uppercase(), str::to_owned),
    });
    shown
}

fn mac_hint(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            if word == "Ctrl" {
                return "⌘".to_owned();
            }
            let named = ["Ctrl+", "Alt+", "Shift+"];
            if !named.iter().any(|modifier| word.starts_with(modifier)) {
                return word.to_owned();
            }
            let shortcut = word.trim_end_matches(['.', ',']);
            let keys: Vec<_> = shortcut.split('+').map(str::to_lowercase).collect();
            let keys = keys
                .iter()
                .map(|key| if key == "del" { "delete" } else { key });
            let keys = keys.collect::<Vec<_>>().join("-");
            format!("{}{}", mac_chord(&keys), &word[shortcut.len()..])
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests;
