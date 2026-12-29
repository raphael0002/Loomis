//! The talk key: held while another program is in front as well, it opens the microphone.
use std::sync::{Mutex, Once, PoisonError};

use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use gpui_kit::Keystroke;
use tokio::sync::watch;

use super::{MAC, native_on, parts};

/// Whom the library's one handler tells about the key that is registered now.
static HELD: Mutex<Option<watch::Sender<bool>>> = Mutex::new(None);

/// Why a key cannot be the talk key. The computer gives it to Loomis alone during a call, so it
/// must be one that nobody types with.
const PLAIN: &str = if MAC {
    "Use a function key, or a key with two of Command, Option and Shift."
} else {
    "Use a function key, or a key with two of Ctrl, Alt and Shift."
};
const UNKNOWN: &str = "This key cannot be used. Try another one.";
const KEPT: &str = "The computer keeps this key for itself. Try another one.";

/// A talk key that is registered; dropping it gives the key back to other programs.
pub(crate) struct TalkKey {
    registered: Option<(GlobalHotKeyManager, HotKey)>,
    held: watch::Receiver<bool>,
}

impl TalkKey {
    /// Takes `keys`, written the Windows way, from every other program. `None` when one of them
    /// has it already. Only on the thread that draws the windows.
    pub(crate) fn take(keys: &str) -> Option<Self> {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                if let Some(held) = &*HELD.lock().unwrap_or_else(PoisonError::into_inner) {
                    held.send_replace(event.state == HotKeyState::Pressed);
                }
            }));
        });
        let key = key(keys)?;
        let manager = GlobalHotKeyManager::new().ok()?;
        manager.register(key).ok()?;
        let (tell, held) = watch::channel(false);
        *HELD.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell);
        Some(Self {
            registered: Some((manager, key)),
            held,
        })
    }

    /// Made up by a test: nothing is registered.
    #[cfg(test)]
    pub(crate) fn played() -> (Self, watch::Sender<bool>) {
        let (tell, held) = watch::channel(false);
        let key = Self {
            registered: None,
            held,
        };
        (key, tell)
    }

    /// Whether it is held, from now on.
    pub(crate) fn watch(&self) -> watch::Receiver<bool> {
        self.held.clone()
    }
}

impl Drop for TalkKey {
    fn drop(&mut self) {
        if let Some((manager, key)) = self.registered.take() {
            // The computer takes it back with the program at the latest.
            let _ = manager.unregister(key);
        }
    }
}

/// `keys` as the library writes them, `Ctrl+Shift+Space`.
fn key(keys: &str) -> Option<HotKey> {
    let keys = native_on(MAC, keys);
    let (mut all, last) = parts(&keys);
    all.push(last);
    all.join("+").parse().ok()
}

/// What was pressed, written the Windows way. `None` for a key that only goes with others.
pub(crate) fn written(pressed: &Keystroke) -> Option<String> {
    let held = &pressed.modifiers;
    let ctrl = if MAC { held.platform } else { held.control };
    let key = pressed.key.as_str();
    if [
        "ctrl", "control", "alt", "shift", "cmd", "platform", "win", "fn", "function", "",
    ]
    .contains(&key)
    {
        return None;
    }
    let mut keys = String::new();
    for (on, name) in [(ctrl, "ctrl-"), (held.alt, "alt-"), (held.shift, "shift-")] {
        if on {
            keys.push_str(name);
        }
    }
    keys.push_str(key);
    Some(keys)
}

/// Why `keys` cannot be the talk key; `None` when they can.
pub(crate) fn refusal(keys: &str) -> Option<&'static str> {
    let (held, last) = parts(keys);
    let function = last
        .strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number));
    let locks = ["ctrl-alt-delete", "alt-f4"].contains(&keys);
    // Windows gives F12 to programs that look for faults in others.
    if locks || (!MAC && last == "f12") {
        return Some(KEPT);
    }
    if !function && held.len() < 2 {
        return Some(PLAIN);
    }
    key(keys).is_none().then_some(UNKNOWN)
}

#[cfg(test)]
mod tests;
