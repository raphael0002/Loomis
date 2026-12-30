//! Loomis: what programs play on a Windows computer, 48 kHz in two channels. Not part of
//! `LiveKit`'s own libwebrtc.

use cxx::UniquePtr;
use webrtc_sys::windows_sound as sys;

/// Listens until it is dropped.
pub struct SoundCapturer {
    sys_handle: UniquePtr<sys::ffi::SoundCapturer>,
}

impl SoundCapturer {
    /// Whether this Windows can keep the sound of programs apart.
    pub fn is_supported() -> bool {
        sys::ffi::is_sound_capture_supported()
    }

    /// What the program of `window` plays, or without one everything but what this program plays.
    /// `None` when the window is gone or Windows refuses.
    pub fn new(window: Option<u64>) -> Option<Self> {
        let sys_handle = sys::ffi::new_sound_capturer(window.unwrap_or(0));
        (!sys_handle.is_null()).then_some(Self { sys_handle })
    }

    /// Fills `into`; `false` when that much did not come within `wait_ms`, which is so while
    /// nothing plays.
    pub fn next(&mut self, into: &mut [i16], wait_ms: u32) -> bool {
        self.sys_handle.pin_mut().next_sound(into, wait_ms)
    }

    /// Whether Windows ended it.
    pub fn is_over(&self) -> bool {
        self.sys_handle.is_over()
    }
}
