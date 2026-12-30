//! Loomis: whether the microphones and loudspeakers of the computer changed. Not part of
//! `LiveKit`'s own libwebrtc.

/// How often they changed since the first look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundChanges {
    /// Devices that came, went, or were turned on or off.
    pub devices: u32,
    /// The microphone that the computer uses for calls.
    pub microphone: u32,
    /// The loudspeaker that the computer uses for calls.
    pub speaker: u32,
}

impl SoundChanges {
    /// Costs nothing. `None` where nothing tells of changes: everywhere but on Windows.
    pub fn now() -> Option<Self> {
        #[cfg(target_os = "windows")]
        {
            let now = webrtc_sys::windows_sound::ffi::sound_changes();
            now.told.then_some(Self {
                devices: now.devices,
                microphone: now.microphone,
                speaker: now.speaker,
            })
        }
        #[cfg(not(target_os = "windows"))]
        None
    }
}
