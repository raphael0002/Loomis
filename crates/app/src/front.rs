//! The window of Loomis out of sight and back. Closed to the tray it is not gone: calls ring,
//! messages come in, and the timer goes on.
use gpui_kit::{App, Window};

#[cfg(windows)]
mod system {
    #![allow(unsafe_code, reason = "gpui hides no open window and hears no event")]
    use std::{ffi::c_void, ptr, thread};

    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const FOREVER: u32 = u32::MAX;
    pub(super) const HIDE: i32 = 0;
    pub(super) const SHOW: i32 = 5;
    pub(super) const MINIMISED: i32 = 7;
    pub(super) const SHOW_BEHIND: i32 = 8;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindowAsync(window: *mut c_void, how: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(
            security: *const c_void,
            manual: i32,
            set: i32,
            name: *const u16,
        ) -> *mut c_void;
        fn WaitForSingleObject(event: *mut c_void, limit: u32) -> u32;
    }

    /// Does `then` once another program of this person sets the event `name`.
    pub(super) fn wait_for(name: &str, then: impl FnOnce() + Send + 'static) {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let thread = thread::Builder::new().name("quit".to_owned());
        // Without the thread the installer says that Loomis has to be closed.
        let _ = thread.spawn(move || {
            // SAFETY: `name` ends with a zero and lives through the call. The event is this
            // thread's and stays open until Loomis ends.
            let asked = unsafe {
                let event = CreateEventW(ptr::null(), 1, 0, name.as_ptr());
                !event.is_null() && WaitForSingleObject(event, FOREVER) == 0
            };
            if asked {
                then();
            }
        });
    }

    /// Windows does it once this window has nothing else to do: it asks the window back, which
    /// gpui cannot answer now.
    pub(super) fn show(window: &Window, how: i32) {
        if cfg!(test) {
            return;
        }
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            // SAFETY: a window of this thread that is open, as its handle is borrowed from it.
            unsafe { ShowWindowAsync(handle.hwnd.get() as *mut c_void, how) };
        }
    }
}

/// Takes `window` off the screen and the taskbar; in a call with nothing else to show it, only off
/// the screen (`in_call`), so nobody forgets an open microphone.
pub(crate) fn put_away(window: &Window, in_call: bool, cx: &App) {
    if in_call {
        return window.minimize_window();
    }
    #[cfg(windows)]
    {
        let _ = cx;
        system::show(window, system::HIDE);
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        cx.hide();
    }
}

/// Brings `window` in front of everything, from wherever it is. Windows may only flash it in the
/// taskbar; on a Mac the app has to come forward too.
pub(crate) fn bring(window: &Window, cx: &App) {
    #[cfg(windows)]
    system::show(window, system::SHOW);
    cx.activate(true);
    window.activate_window();
}

/// Puts `window` in the taskbar, also from the tray, without taking the keyboard.
pub(crate) fn to_taskbar(window: &Window) {
    #[cfg(windows)]
    system::show(window, system::MINIMISED);
    #[cfg(not(windows))]
    window.minimize_window();
}

/// Shows `window` again without taking the keyboard, when what it was closed for is over: nothing
/// in the tray leads back to it then. A Mac's Dock always does.
pub(crate) fn reappear(window: &Window) {
    #[cfg(windows)]
    system::show(window, system::SHOW_BEHIND);
    #[cfg(not(windows))]
    let _ = window;
}

/// Quits once the installer asks for it: closing the window would only put it away. The name is
/// made in `installer/loomis.iss` too.
#[cfg(windows)]
pub(crate) fn quit_when_asked(cx: &mut App) {
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let program = program.to_string_lossy();
    let program = program.to_ascii_lowercase().replace('\\', "/");
    let (tell, asked) = tokio::sync::oneshot::channel();
    system::wait_for(&format!("Local\\Loomis-quit-{program}"), move || {
        // Loomis may be closing already.
        let _ = tell.send(());
    });
    cx.spawn(async move |cx| {
        if asked.await.is_ok() {
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
