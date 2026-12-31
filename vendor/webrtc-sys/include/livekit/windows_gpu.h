// Loomis: screens and windows captured, scaled and encoded on the graphics
// card of a Windows computer. Not part of LiveKit's own webrtc-sys.
#pragma once

#include <d3d11_4.h>
#include <mfobjects.h>
#include <wrl/client.h>

#include <memory>
#include <mutex>
#include <vector>

#include "api/make_ref_counted.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_frame_buffer.h"
#include "api/video_codecs/video_encoder_factory.h"
#include "livekit/video_frame_buffer.h"

namespace livekit_ffi {

// The graphics card that Windows draws with, and how it is used by everything
// here: the capturer fills textures that the encoder reads without a copy.
class Gpu {
 public:
  // The one of this process; a new one when Windows took the last away.
  // Null without a card that can do this, and once it got stuck here.
  static std::shared_ptr<Gpu> Get();
  // Whether the card got stuck with what this process gave it. Windows then
  // stops the whole screen for seconds, so it is not tried a second time.
  static bool IsStuck();

  ID3D11Device* device() const { return device_.Get(); }
  ID3D11DeviceContext* context() const { return context_.Get(); }
  ID3D11VideoDevice* video() const { return video_.Get(); }
  ID3D11VideoContext* video_context() const { return video_context_.Get(); }
  IMFDXGIDeviceManager* manager() const { return manager_.Get(); }
  const LUID& luid() const { return luid_; }
  bool lost() const { return FAILED(device_->GetDeviceRemovedReason()); }

 private:
  bool Open();

  Microsoft::WRL::ComPtr<ID3D11Device> device_;
  Microsoft::WRL::ComPtr<ID3D11DeviceContext> context_;
  Microsoft::WRL::ComPtr<ID3D11VideoDevice> video_;
  Microsoft::WRL::ComPtr<ID3D11VideoContext> video_context_;
  Microsoft::WRL::ComPtr<IMFDXGIDeviceManager> manager_;
  LUID luid_ = {};
};

// Turns a texture into an NV12 one of another size. The textures it gives are
// used again once nobody holds them any more. For one thread at a time.
class GpuScaler {
 public:
  explicit GpuScaler(std::shared_ptr<Gpu> gpu) : gpu_(std::move(gpu)) {}

  // `part` of `from` as an NV12 texture of `width` x `height`; null when the
  // card refuses. A part begins at the left top corner.
  Microsoft::WRL::ComPtr<ID3D11Texture2D> Scale(ID3D11Texture2D* from,
                                                const RECT& part,
                                                int width,
                                                int height);

  // `part` of `from`, an NV12 texture, as it is. All sides are even.
  Microsoft::WRL::ComPtr<ID3D11Texture2D> Cut(ID3D11Texture2D* from,
                                              const RECT& part);

  // An empty NV12 texture.
  Microsoft::WRL::ComPtr<ID3D11Texture2D> Take(int width, int height);

 private:
  bool Prepare(int from_width, int from_height, int width, int height);

  std::shared_ptr<Gpu> gpu_;
  Microsoft::WRL::ComPtr<ID3D11VideoProcessorEnumerator> kinds_;
  Microsoft::WRL::ComPtr<ID3D11VideoProcessor> processor_;
  int from_width_ = 0;
  int from_height_ = 0;
  int width_ = 0;
  int height_ = 0;
  std::vector<Microsoft::WRL::ComPtr<ID3D11Texture2D>> pool_;
};

// A picture that stays on the graphics card until somebody asks for its pixels.
class GpuFrameBuffer : public webrtc::VideoFrameBuffer {
 public:
  // Null when `buffer` is another kind.
  static GpuFrameBuffer* From(webrtc::VideoFrameBuffer* buffer);

  Type type() const override { return Type::kNative; }
  int width() const override { return width_; }
  int height() const override { return height_; }
  webrtc::scoped_refptr<webrtc::I420BufferInterface> ToI420() override;
  webrtc::scoped_refptr<webrtc::VideoFrameBuffer> CropAndScale(
      int offset_x,
      int offset_y,
      int crop_width,
      int crop_height,
      int scaled_width,
      int scaled_height) override;

  ID3D11Texture2D* texture() const { return texture_.Get(); }
  const std::shared_ptr<Gpu>& gpu() const { return gpu_; }

 protected:
  GpuFrameBuffer(std::shared_ptr<Gpu> gpu,
                 Microsoft::WRL::ComPtr<ID3D11Texture2D> texture,
                 int width,
                 int height)
      : gpu_(std::move(gpu)),
        texture_(std::move(texture)),
        width_(width),
        height_(height) {}
  ~GpuFrameBuffer() override = default;

 private:
  const std::shared_ptr<Gpu> gpu_;
  const Microsoft::WRL::ComPtr<ID3D11Texture2D> texture_;
  const int width_;
  const int height_;
  std::mutex mutex_;
  webrtc::scoped_refptr<webrtc::I420BufferInterface> unpacked_;
};

// Encodes H.264 with what the maker of the graphics card gives Windows.
class GpuVideoEncoderFactory : public webrtc::VideoEncoderFactory {
 public:
  static bool IsSupported();

  std::vector<webrtc::SdpVideoFormat> GetSupportedFormats() const override;
  std::unique_ptr<webrtc::VideoEncoder> Create(
      const webrtc::Environment& env,
      const webrtc::SdpVideoFormat& format) override;
};

class GpuCapturer;

}  // namespace livekit_ffi

#include "webrtc-sys/src/windows_gpu.rs.h"

namespace livekit_ffi {

// Follows one screen or window.
class GpuCapturer {
 public:
  ~GpuCapturer();

  // The newest picture, once there is one that was not given before; null when
  // none came within `wait_ms`.
  std::unique_ptr<VideoFrameBuffer> next_frame(uint32_t wait_ms);
  // When the last picture was on the screen, in microseconds.
  int64_t frame_time_us() const;
  // The window was closed, or the screen unplugged.
  bool is_over() const;

 private:
  friend std::unique_ptr<GpuCapturer> new_gpu_capturer(bool, uint64_t, uint32_t,
                                                       uint32_t, uint32_t);
  struct Session;
  explicit GpuCapturer(std::unique_ptr<Session> session);

  std::unique_ptr<Session> session_;
};

// Whether this computer captures without a border and encodes on its card.
bool is_gpu_capture_supported();

// Pictures no larger than `most_width` x `most_height`, at most `rate` a
// second. Null when the source is gone or Windows refuses.
std::unique_ptr<GpuCapturer> new_gpu_capturer(bool is_window,
                                              uint64_t id,
                                              uint32_t most_width,
                                              uint32_t most_height,
                                              uint32_t rate);

}  // namespace livekit_ffi
