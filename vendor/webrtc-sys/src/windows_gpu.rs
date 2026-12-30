//! Loomis: screens and windows captured on the graphics card of a Windows computer.

use crate::impl_thread_safety;

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/windows_gpu.h");
        include!("livekit/video_frame_buffer.h");

        type GpuCapturer;
        type VideoFrameBuffer = crate::video_frame_buffer::ffi::VideoFrameBuffer;

        fn is_gpu_capture_supported() -> bool;
        fn new_gpu_capturer(
            is_window: bool,
            id: u64,
            most_width: u32,
            most_height: u32,
            rate: u32,
        ) -> UniquePtr<GpuCapturer>;
        fn next_frame(self: Pin<&mut GpuCapturer>, wait_ms: u32) -> UniquePtr<VideoFrameBuffer>;
        fn frame_time_us(self: &GpuCapturer) -> i64;
        fn is_over(self: &GpuCapturer) -> bool;
    }
}

impl_thread_safety!(ffi::GpuCapturer, Send);
