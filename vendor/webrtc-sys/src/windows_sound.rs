//! Loomis: what programs play on a Windows computer, captured without a loudspeaker or microphone
//! between.

use crate::impl_thread_safety;

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/windows_sound.h");

        type SoundCapturer;

        fn is_sound_capture_supported() -> bool;
        fn new_sound_capturer(window: u64) -> UniquePtr<SoundCapturer>;
        fn next_sound(self: Pin<&mut SoundCapturer>, into: &mut [i16], wait_ms: u32) -> bool;
        fn is_over(self: &SoundCapturer) -> bool;
    }
}

impl_thread_safety!(ffi::SoundCapturer, Send);
