//! Whether someone is at this computer: how long ago any key or the mouse was used, whether the
//! screen is locked, and that it goes to sleep. The systems say no more than that: never which key,
//! which program or what is on the screen.
//!
//! The one place that calls Windows and macOS itself. The library for the idle time
//! (`user-idle2`) needs a crate on macOS that nobody looks after any more (ADR 0015).
#![allow(unsafe_code, reason = "the systems' own functions have no safe way in")]
use std::{sync::OnceLock, time::Duration};

use domain::IDLE_AWAY_S;
use protocol::Here;
use tokio::sync::watch;

/// How often the system is asked, while someone is here and while not: whoever comes back is to be
/// seen at once.
const LOOK_HERE: Duration = Duration::from_secs(1);
const LOOK_GONE: Duration = Duration::from_millis(250);
/// How long the computer waits with its sleep, for the word of it to get out.
const LAST_WORD: Duration = Duration::from_millis(500);

static SAYS: OnceLock<watch::Sender<Here>> = OnceLock::new();

/// What the system says right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Look {
    idle: Duration,
    locked: bool,
}

/// A system that does not answer leaves this person here, as does a program without a window.
fn here(look: Option<Look>) -> Here {
    match look {
        Some(Look { locked: true, .. }) => Here::LOCKED,
        Some(Look { idle, .. }) if idle.as_secs() >= u64::from(IDLE_AWAY_S) => Here::IDLE,
        _ => Here::ACTIVE,
    }
}

/// Starts to look, for as long as Loomis runs.
pub(crate) fn start() {
    let (says, _) = watch::channel(Here::ACTIVE);
    if SAYS.set(says).is_err() {
        return;
    }
    system::follow_sleep();
    let looking = std::thread::Builder::new().name("loomis-idle".into());
    // Without the thread everyone stays here for as long as Loomis is open, as before.
    let _ = looking.spawn(|| {
        let mut gone = false;
        loop {
            if !system::is_asleep() {
                let now = here(system::look());
                gone = now != Here::ACTIVE;
                if !system::is_asleep() {
                    say(now);
                }
            }
            std::thread::sleep(if gone { LOOK_GONE } else { LOOK_HERE });
        }
    });
}

/// Tells of each change; `None` unless `start` ran.
pub(crate) fn watch() -> Option<watch::Receiver<Here>> {
    SAYS.get().map(watch::Sender::subscribe)
}

fn say(now: Here) {
    if let Some(says) = SAYS.get() {
        says.send_if_modified(|said| std::mem::replace(said, now) != now);
    }
}

/// The computer goes to sleep once this returns.
#[cfg(any(windows, target_os = "macos"))]
fn falls_asleep() {
    say(Here::ASLEEP);
    std::thread::sleep(LAST_WORD);
}

#[cfg(windows)]
mod system {
    use std::{
        ffi::c_void,
        ptr::null_mut,
        sync::atomic::{AtomicBool, Ordering},
        time::Duration,
    };

    use super::Look;

    #[repr(C)]
    struct LastInput {
        size: u32,
        tick: u32,
    }

    /// The start of `WTSINFOEXW`; what follows is not read.
    #[repr(C)]
    struct Session {
        level: u32,
        // The rest is a union that holds 64-bit numbers.
        _pad: u32,
        id: u32,
        state: i32,
        flags: i32,
    }

    #[repr(C)]
    struct PowerCallback {
        call: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> u32,
        context: *mut c_void,
    }

    const SESSION_INFO: i32 = 25;
    const THIS_SESSION: u32 = u32::MAX;
    const SESSION_ACTIVE: i32 = 0;
    const SESSION_LOCKED: i32 = 0;
    const BY_CALLBACK: u32 = 2;
    const SUSPENDS: u32 = 4;
    const RESUMED: u32 = 18;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(info: *mut LastInput) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
    }
    #[link(name = "wtsapi32")]
    unsafe extern "system" {
        fn WTSQuerySessionInformationW(
            server: *mut c_void,
            session: u32,
            class: i32,
            buffer: *mut *mut Session,
            bytes: *mut u32,
        ) -> i32;
        fn WTSFreeMemory(memory: *mut c_void);
    }
    #[link(name = "powrprof")]
    unsafe extern "system" {
        fn PowerRegisterSuspendResumeNotification(
            flags: u32,
            recipient: *const PowerCallback,
            handle: *mut *mut c_void,
        ) -> u32;
    }

    static ASLEEP: AtomicBool = AtomicBool::new(false);

    pub(super) fn is_asleep() -> bool {
        ASLEEP.load(Ordering::Relaxed)
    }

    pub(super) fn look() -> Option<Look> {
        let mut last = LastInput {
            size: size_of::<LastInput>().try_into().ok()?,
            tick: 0,
        };
        // SAFETY: `last` is the structure this function fills, with its size in it.
        if unsafe { GetLastInputInfo(&raw mut last) } == 0 {
            return None;
        }
        // SAFETY: takes nothing and always answers.
        let now = unsafe { GetTickCount() };
        let idle = since(last.tick, now);
        let locked = is_locked().unwrap_or(false);
        Some(Look { idle, locked })
    }

    /// How long ago `tick` was. The clock starts again at zero every 49 days; input that a program
    /// made can be a little ahead of it, which is now.
    pub(super) fn since(tick: u32, now: u32) -> Duration {
        let ms = now.wrapping_sub(tick);
        let ahead = ms > u32::MAX - 60_000;
        Duration::from_millis(if ahead { 0 } else { ms.into() })
    }

    /// Also when another person of this computer is in front.
    fn is_locked() -> Option<bool> {
        let (mut found, mut bytes) = (null_mut::<Session>(), 0);
        // SAFETY: the server is this computer, and both places to write to are ours.
        let answered = unsafe {
            WTSQuerySessionInformationW(
                null_mut(),
                THIS_SESSION,
                SESSION_INFO,
                &raw mut found,
                &raw mut bytes,
            )
        };
        if answered == 0 || found.is_null() {
            return None;
        }
        let whole = usize::try_from(bytes).is_ok_and(|bytes| bytes >= size_of::<Session>());
        // SAFETY: Windows gave at least as many bytes as are read, aligned for this structure.
        let locked = whole.then(|| unsafe {
            let session = &*found;
            session.level == 1
                && (session.state != SESSION_ACTIVE || session.flags == SESSION_LOCKED)
        });
        // SAFETY: the memory is Windows' own, given back once and not used after.
        unsafe { WTSFreeMemory(found.cast()) };
        locked
    }

    pub(super) fn follow_sleep() {
        // Windows keeps the address for as long as the process runs.
        let to: &'static PowerCallback = Box::leak(Box::new(PowerCallback {
            call: on_power,
            context: null_mut(),
        }));
        let mut handle = null_mut();
        // SAFETY: `to` lives for ever, and `handle` is ours. When it fails nobody hears of a
        // sleep, and the server finds the connection gone.
        let _ = unsafe { PowerRegisterSuspendResumeNotification(BY_CALLBACK, to, &raw mut handle) };
    }

    unsafe extern "system" fn on_power(_: *mut c_void, what: u32, _: *mut c_void) -> u32 {
        match what {
            SUSPENDS => {
                ASLEEP.store(true, Ordering::Relaxed);
                super::falls_asleep();
            }
            RESUMED => ASLEEP.store(false, Ordering::Relaxed),
            _ => {}
        }
        0
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::{
        ffi::{CStr, c_char, c_void},
        ptr::null_mut,
        sync::atomic::{AtomicBool, AtomicU32, Ordering},
        time::Duration,
    };

    use super::Look;

    type Ref = *const c_void;

    const COMBINED_SESSION: i32 = 0;
    const ANY_INPUT: u32 = u32::MAX;
    const UTF8: u32 = 0x0800_0100;
    const MAY_SLEEP: u32 = 0xe000_0270;
    const WILL_SLEEP: u32 = 0xe000_0280;
    const WOKE: u32 = 0xe000_0300;
    const LOCKED: &CStr = c"CGSSessionScreenIsLocked";

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
        fn CGSessionCopyCurrentDictionary() -> Ref;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: Ref;
        static kCFRunLoopCommonModes: Ref;
        fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
        fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
        fn CFRelease(object: Ref);
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: Ref);
        fn CFRunLoopRun();
    }
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IORegisterForSystemPower(
            context: *mut c_void,
            port: *mut *mut c_void,
            call: unsafe extern "C" fn(*mut c_void, u32, u32, *mut c_void),
            notifier: *mut u32,
        ) -> u32;
        fn IONotificationPortGetRunLoopSource(port: *mut c_void) -> *mut c_void;
        fn IOAllowPowerChange(root: u32, change: isize) -> i32;
    }

    static ASLEEP: AtomicBool = AtomicBool::new(false);
    static ROOT: AtomicU32 = AtomicU32::new(0);

    pub(super) fn is_asleep() -> bool {
        ASLEEP.load(Ordering::Relaxed)
    }

    // The `Option` is for Windows, which may not answer.
    #[expect(clippy::unnecessary_wraps, reason = "the same on every system")]
    pub(super) fn look() -> Option<Look> {
        // SAFETY: takes two numbers and always answers; it needs no permission of the user.
        let idle = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION, ANY_INPUT) };
        Some(Look {
            idle: Duration::try_from_secs_f64(idle).unwrap_or_default(),
            locked: is_locked(),
        })
    }

    fn is_locked() -> bool {
        // SAFETY: both objects are ours by the rule for "Copy" and "Create", used only while they
        // are, and given back once; the value belongs to the dictionary.
        unsafe {
            let session = CGSessionCopyCurrentDictionary();
            if session.is_null() {
                return false;
            }
            let key = CFStringCreateWithCString(null_mut(), LOCKED.as_ptr(), UTF8);
            let locked = !key.is_null() && CFDictionaryGetValue(session, key) == kCFBooleanTrue;
            if !key.is_null() {
                CFRelease(key);
            }
            CFRelease(session);
            locked
        }
    }

    /// macOS tells a run loop, which gets a thread of its own.
    pub(super) fn follow_sleep() {
        let listening = std::thread::Builder::new().name("loomis-sleep".into());
        // Without it nobody hears of a sleep, and the server finds the connection gone.
        let _ = listening.spawn(|| {
            let (mut port, mut notifier) = (null_mut(), 0);
            // SAFETY: the places to write to are ours, and the port lives as long as the process.
            unsafe {
                let root = IORegisterForSystemPower(
                    null_mut(),
                    &raw mut port,
                    on_power,
                    &raw mut notifier,
                );
                if root == 0 || port.is_null() {
                    return;
                }
                ROOT.store(root, Ordering::Relaxed);
                let source = IONotificationPortGetRunLoopSource(port);
                CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
                CFRunLoopRun();
            }
        });
    }

    unsafe extern "C" fn on_power(_: *mut c_void, _: u32, what: u32, change: *mut c_void) {
        match what {
            WILL_SLEEP => {
                ASLEEP.store(true, Ordering::Relaxed);
                super::falls_asleep();
            }
            MAY_SLEEP => {}
            WOKE => {
                ASLEEP.store(false, Ordering::Relaxed);
                return;
            }
            _ => return,
        }
        // SAFETY: answers this very question; without an answer macOS would wait 30 seconds.
        let _ = unsafe { IOAllowPowerChange(ROOT.load(Ordering::Relaxed), change as isize) };
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use super::Look;

    pub(super) const fn is_asleep() -> bool {
        false
    }

    pub(super) const fn look() -> Option<Look> {
        None
    }

    pub(super) const fn follow_sleep() {}
}

#[cfg(test)]
mod tests;
