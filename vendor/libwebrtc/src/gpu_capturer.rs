//! Loomis: a screen or window of a Windows computer, captured on its graphics card. The pictures
//! stay there until they are encoded. Not part of `LiveKit`'s own libwebrtc.

use cxx::UniquePtr;
use webrtc_sys::windows_gpu as sys;

use crate::{
    imp::video_frame as imp,
    video_frame::BoxVideoBuffer,
};

/// Follows one screen or window until it is dropped.
pub struct GpuCapturer {
    sys_handle: UniquePtr<sys::ffi::GpuCapturer>,
}

/// A picture, and when it was on the screen.
pub struct GpuPicture {
    pub buffer: BoxVideoBuffer,
    pub timestamp_us: i64,
}

impl GpuCapturer {
    /// Whether this computer captures without a border and encodes on its graphics card.
    pub fn is_supported() -> bool {
        sys::ffi::is_gpu_capture_supported()
    }

    /// Pictures that fit into `room`, at most `rate` a second. `id` is that of a
    /// [`CaptureSource`](crate::desktop_capturer::CaptureSource). `None` when it is gone, or when
    /// Windows refuses.
    pub fn new(is_window: bool, id: u64, room: (u32, u32), rate: u32) -> Option<Self> {
        let sys_handle = sys::ffi::new_gpu_capturer(is_window, id, room.0, room.1, rate);
        (!sys_handle.is_null()).then_some(Self { sys_handle })
    }

    /// The newest picture, once there is one that was not given before; `None` when none came
    /// within `wait_ms`.
    pub fn next(&mut self, wait_ms: u32) -> Option<GpuPicture> {
        let buffer = self.sys_handle.pin_mut().next_frame(wait_ms);
        (!buffer.is_null()).then(|| GpuPicture {
            buffer: imp::new_video_frame_buffer(buffer),
            timestamp_us: self.sys_handle.frame_time_us(),
        })
    }

    /// Whether the window was closed or the screen unplugged.
    pub fn is_over(&self) -> bool {
        self.sys_handle.is_over()
    }
}
