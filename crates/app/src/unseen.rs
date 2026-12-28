//! Windows that a shared screen does not show to the others: the frame around it, who calls, the
//! small window of the call. The person at this computer sees them as ever. And which screen is the
//! shared one, for the frame.
#![allow(unsafe_code, reason = "the systems' own functions have no safe way in")]
use gpui_kit::{DisplayId, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    use super::RawWindowHandle;

    const STYLE: i32 = -16;
    const POPUP: isize = 0x8000_0000;
    /// Caption, border, menu, sizing frame and the buttons.
    const FRAME: isize = 0x00CF_0000;
    const SETTING_CHANGED: u32 = 0x1a;
    /// `SPI_GETBEEP`: asks for something, so nothing has changed.
    const NO_SETTING: usize = 1;
    /// A new frame, with neither another order nor the keyboard.
    const NEW_FRAME: u32 = 0x34;

    const NONE: u32 = 0;
    const EXCLUDE_FROM_CAPTURE: u32 = 0x11;

    /// `DISPLAY_DEVICEW`
    #[repr(C)]
    struct Device {
        bytes: u32,
        name: [u16; 32],
        text: [u16; 128],
        state: u32,
        id: [u16; 128],
        key: [u16; 128],
    }

    /// `MONITORINFOEXW`
    #[repr(C)]
    struct Monitor {
        bytes: u32,
        whole: [i32; 4],
        work: [i32; 4],
        flags: u32,
        name: [u16; 32],
    }

    const DEVICE: u32 = 840;
    const MONITOR: u32 = 104;
    const _: () = assert!(size_of::<Device>() == DEVICE as usize);
    const _: () = assert!(size_of::<Monitor>() == MONITOR as usize);

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowDisplayAffinity(window: *mut c_void, affinity: u32) -> i32;
        fn EnumDisplayDevicesW(
            device: *const u16,
            number: u32,
            found: *mut Device,
            flags: u32,
        ) -> i32;
        fn PostMessageW(window: *mut c_void, message: u32, how: usize, what: isize) -> i32;
        fn GetWindowRect(window: *mut c_void, whole: *mut [i32; 4]) -> i32;
        fn GetClientRect(window: *mut c_void, inside: *mut [i32; 4]) -> i32;
        fn GetWindowLongPtrW(window: *mut c_void, index: i32) -> isize;
        fn SetWindowLongPtrW(window: *mut c_void, index: i32, value: isize) -> isize;
        fn SetWindowPos(
            window: *mut c_void,
            after: *mut c_void,
            left: i32,
            top: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn GetMonitorInfoW(monitor: *mut c_void, info: *mut Monitor) -> i32;
    }

    /// The capturer numbers the graphics outputs, also those without a screen; a window knows the
    /// screen by its handle. Both have the name of the output.
    pub(super) fn is_screen(display: u64, source: u64) -> bool {
        let Ok(number) = u32::try_from(source) else {
            return false;
        };
        let mut device = Device {
            bytes: DEVICE,
            name: [0; 32],
            text: [0; 128],
            state: 0,
            id: [0; 128],
            key: [0; 128],
        };
        let mut monitor = Monitor {
            bytes: MONITOR,
            whole: [0; 4],
            work: [0; 4],
            flags: 0,
            name: [0; 32],
        };
        // SAFETY: both structs are as Windows describes them, with their size in the first field,
        // and live through the calls. A handle of a screen that is gone makes the call fail.
        let known = unsafe {
            EnumDisplayDevicesW(std::ptr::null(), number, &raw mut device, 0) != 0
                && GetMonitorInfoW(display as *mut c_void, &raw mut monitor) != 0
        };
        let name = |name: [u16; 32]| name.into_iter().take_while(|&unit| unit != 0);
        known && name(device.name).eq(name(monitor.name))
    }

    pub(super) fn bare(window: RawWindowHandle) {
        let RawWindowHandle::Win32(window) = window else {
            return;
        };
        let window = window.hwnd.get() as *mut c_void;
        let (mut whole, mut inside) = ([0; 4], [0; 4]);
        // SAFETY: both places are as large as Windows describes them. A handle of a window that is
        // gone makes the calls fail and nothing else.
        unsafe {
            if GetWindowRect(window, &raw mut whole) == 0
                || GetClientRect(window, &raw mut inside) == 0
            {
                return;
            }
            let [left, top, right, bottom] = whole;
            let [_, _, width, height] = inside;
            let style = GetWindowLongPtrW(window, STYLE) & !FRAME | POPUP;
            SetWindowLongPtrW(window, STYLE, style);
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                left + (right - left - width) / 2,
                top + (bottom - top - height) / 2,
                width,
                height,
                NEW_FRAME,
            );
            // gpui adds the frame to each size it is asked for, and measures it again only then.
            PostMessageW(window, SETTING_CHANGED, NO_SETTING, 0);
        }
    }

    pub(super) fn hide(window: RawWindowHandle, hidden: bool) {
        let RawWindowHandle::Win32(window) = window else {
            return;
        };
        let affinity = if hidden { EXCLUDE_FROM_CAPTURE } else { NONE };
        // SAFETY: a window of this thread that is open, as its handle is borrowed from it. Windows
        // that are too old for it answer with an error and go on showing the window.
        unsafe { SetWindowDisplayAffinity(window.hwnd.get() as *mut c_void, affinity) };
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_char, c_void};

    use super::RawWindowHandle;

    type Id = *mut c_void;

    const SHARING_NONE: usize = 0;
    const SHARING_READ_ONLY: usize = 1;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
    }

    pub(super) const fn is_screen(display: u64, source: u64) -> bool {
        display == source
    }

    pub(super) fn hide(window: RawWindowHandle, hidden: bool) {
        let RawWindowHandle::AppKit(window) = window else {
            return;
        };
        let sharing = if hidden {
            SHARING_NONE
        } else {
            SHARING_READ_ONLY
        };
        // SAFETY: the view is alive, as its handle is borrowed from its window, and this is the
        // main thread. `window` takes nothing and gives an object or nil, which takes every message;
        // `setSharingType:` takes a word and gives nothing.
        unsafe {
            let send = objc_msgSend as unsafe extern "C" fn();
            let get: unsafe extern "C" fn(Id, Id) -> Id = std::mem::transmute(send);
            let set: unsafe extern "C" fn(Id, Id, usize) = std::mem::transmute(send);
            let its = get(
                window.ns_view.as_ptr(),
                sel_registerName(c"window".as_ptr()),
            );
            set(its, sel_registerName(c"setSharingType:".as_ptr()), sharing);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use super::RawWindowHandle;

    pub(super) const fn is_screen(display: u64, source: u64) -> bool {
        display == source
    }

    pub(super) const fn hide(_: RawWindowHandle, _: bool) {}
}

/// Whether `display` is the screen that the capturer calls `source`.
pub(crate) fn is_screen(display: DisplayId, source: u64) -> bool {
    cfg!(test) || system::is_screen(u64::from(display), source)
}

/// Takes from a small window the frame that Windows gives every window, and the room for it: its
/// upper edge shows as a line where nothing is drawn. Windows asks the window back at once, so this must not be called
/// while gpui updates anything.
#[cfg(windows)]
pub(crate) fn bare(window: RawWindowHandle) {
    if !cfg!(test) {
        system::bare(window);
    }
}

/// Keeps `window` out of what is shared, or lets it be seen again.
pub(crate) fn hide(window: &Window, hidden: bool) {
    if cfg!(test) {
        return;
    }
    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        system::hide(handle.as_raw(), hidden);
    }
}
