//! Whether another program has the whole screen: a game, a film, a presentation. Nothing may cover
//! that, so a call only flashes in the taskbar then. Windows says it for all programs at once and
//! never which one it is; a Mac keeps such programs on a screen of their own.
#![allow(unsafe_code, reason = "the system's own functions have no safe way in")]

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    type Window = *mut c_void;

    /// A program fills the screen, plays in full screen, or presents.
    const FILLED: std::ops::RangeInclusive<i32> = 2..=4;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHQueryUserNotificationState(state: *mut i32) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(
            thread: u32,
            each: unsafe extern "system" fn(Window, isize) -> i32,
            with: isize,
        ) -> i32;
        fn FlashWindow(window: Window, on: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    pub(crate) fn presents() -> bool {
        let mut state = 0;
        // SAFETY: `state` is a live i32 that the call fills before it returns.
        let answer = unsafe { SHQueryUserNotificationState(&raw mut state) };
        answer == 0 && FILLED.contains(&state)
    }

    unsafe extern "system" fn flash_one(window: Window, _: isize) -> i32 {
        // SAFETY: Windows hands over a window of this thread, which cannot close meanwhile.
        unsafe { FlashWindow(window, 1) };
        1
    }

    pub(crate) fn flash() {
        // SAFETY: `flash_one` has the wanted form and takes nothing but the window it is given.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), flash_one, 0) };
    }
}

#[cfg(not(windows))]
mod system {
    pub(crate) const fn presents() -> bool {
        false
    }

    pub(crate) const fn flash() {}
}

/// Only for a window that is not in front: Loomis in full screen fills it, too.
pub(crate) fn presents() -> bool {
    !cfg!(test) && system::presents()
}

/// Flashes the windows of this thread in the taskbar. Only on the thread that draws them.
pub(crate) fn flash() {
    system::flash();
}
