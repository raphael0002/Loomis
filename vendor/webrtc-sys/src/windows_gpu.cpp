// Loomis: screens and windows captured on the graphics card of a Windows
// computer. Not part of LiveKit's own webrtc-sys.

#include "livekit/windows_gpu.h"

#include <mfapi.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <winrt/Windows.Foundation.Metadata.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>
#include <winrt/Windows.Graphics.DirectX.h>

#include <algorithm>
#include <atomic>
#include <chrono>

#include "libyuv/convert.h"
#include "rtc_base/logging.h"

namespace livekit_ffi {

using Microsoft::WRL::ComPtr;

namespace {

namespace capture = winrt::Windows::Graphics::Capture;
namespace directx = winrt::Windows::Graphics::DirectX;
using winrt::Windows::Foundation::Metadata::ApiInformation;

// How many textures a scaler keeps at most: one is drawn into, one is encoded,
// one is shown to the person who shares and one waits.
constexpr size_t kPool = 6;

// A multiple of four, so that half of it is even too, as NV12 needs it, and
// never larger than it was.
SIZE Fit(int width, int height, int most_width, int most_height) {
  double by = std::min({1.0, static_cast<double>(most_width) / width,
                        static_cast<double>(most_height) / height});
  auto fours = [&](int side) {
    return std::max(4, static_cast<int>(side * by + 0.5) & ~3);
  };
  return SIZE{fours(width), fours(height)};
}

struct FindMonitor {
  std::wstring name;
  HMONITOR found = nullptr;
};

BOOL CALLBACK IsMonitor(HMONITOR monitor, HDC, LPRECT, LPARAM data) {
  auto* find = reinterpret_cast<FindMonitor*>(data);
  MONITORINFOEXW info = {};
  info.cbSize = sizeof(info);
  if (GetMonitorInfoW(monitor, &info) && find->name == info.szDevice) {
    find->found = monitor;
    return FALSE;
  }
  return TRUE;
}

// libwebrtc names a screen by its place among the display devices.
HMONITOR MonitorOf(uint64_t id) {
  DISPLAY_DEVICEW device = {};
  device.cb = sizeof(device);
  if (!EnumDisplayDevicesW(nullptr, static_cast<DWORD>(id), &device, 0)) {
    return nullptr;
  }
  FindMonitor find{device.DeviceName};
  EnumDisplayMonitors(nullptr, nullptr, IsMonitor,
                      reinterpret_cast<LPARAM>(&find));
  return find.found;
}

bool HasProperty(const wchar_t* name) {
  return ApiInformation::IsPropertyPresent(
      L"Windows.Graphics.Capture.GraphicsCaptureSession", name);
}

std::atomic<bool> stuck = false;

}  // namespace

bool Gpu::IsStuck() {
  return stuck;
}

std::shared_ptr<Gpu> Gpu::Get() {
  static std::mutex mutex;
  static std::shared_ptr<Gpu> gpu;
  std::lock_guard<std::mutex> lock(mutex);
  if (gpu && gpu->device()->GetDeviceRemovedReason() == DXGI_ERROR_DEVICE_HUNG) {
    RTC_LOG(LS_ERROR) << "The graphics card got stuck and is left alone.";
    stuck = true;
    gpu = nullptr;
  }
  if (stuck) {
    return nullptr;
  }
  if (!gpu || gpu->lost()) {
    auto opened = std::make_shared<Gpu>();
    gpu = opened->Open() ? opened : nullptr;
  }
  return gpu;
}

bool Gpu::Open() {
  static const HRESULT started = MFStartup(MF_VERSION, MFSTARTUP_LITE);
  if (FAILED(started)) {
    return false;
  }
  const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1,
                                      D3D_FEATURE_LEVEL_11_0};
  if (FAILED(D3D11CreateDevice(
          nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr,
          D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
          levels, ARRAYSIZE(levels), D3D11_SDK_VERSION, &device_, nullptr,
          &context_)) ||
      FAILED(device_.As(&video_)) || FAILED(context_.As(&video_context_))) {
    return false;
  }
  ComPtr<ID3D11Multithread> threads;
  if (FAILED(context_.As(&threads))) {
    return false;
  }
  threads->SetMultithreadProtected(TRUE);
  ComPtr<IDXGIDevice1> dxgi;
  ComPtr<IDXGIAdapter> adapter;
  DXGI_ADAPTER_DESC desc = {};
  if (FAILED(device_.As(&dxgi)) || FAILED(dxgi->GetAdapter(&adapter)) ||
      FAILED(adapter->GetDesc(&desc))) {
    return false;
  }
  luid_ = desc.AdapterLuid;
  // A game that takes all of the card must not make what is shared stutter.
  // Windows may refuse; it runs without as well.
  dxgi->SetGPUThreadPriority(5);
  UINT token = 0;
  return SUCCEEDED(MFCreateDXGIDeviceManager(&token, &manager_)) &&
         SUCCEEDED(manager_->ResetDevice(device_.Get(), token));
}

ComPtr<ID3D11Texture2D> GpuScaler::Take(int width, int height) {
  for (auto& kept : pool_) {
    D3D11_TEXTURE2D_DESC desc;
    kept->GetDesc(&desc);
    kept->AddRef();
    const bool free = kept->Release() == 1;
    if (free && desc.Width == static_cast<UINT>(width) &&
        desc.Height == static_cast<UINT>(height)) {
      return kept;
    }
  }
  D3D11_TEXTURE2D_DESC desc = {};
  desc.Width = width;
  desc.Height = height;
  desc.MipLevels = 1;
  desc.ArraySize = 1;
  desc.Format = DXGI_FORMAT_NV12;
  desc.SampleDesc.Count = 1;
  desc.Usage = D3D11_USAGE_DEFAULT;
  desc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
  ComPtr<ID3D11Texture2D> made;
  if (FAILED(gpu_->device()->CreateTexture2D(&desc, nullptr, &made))) {
    return nullptr;
  }
  if (pool_.size() >= kPool) {
    pool_.erase(pool_.begin());
  }
  pool_.push_back(made);
  return made;
}

bool GpuScaler::Prepare(int from_width,
                        int from_height,
                        int width,
                        int height) {
  if (processor_ && from_width == from_width_ && from_height == from_height_ &&
      width == width_ && height == height_) {
    return true;
  }
  processor_.Reset();
  D3D11_VIDEO_PROCESSOR_CONTENT_DESC content = {};
  content.InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
  content.InputFrameRate = {60, 1};
  content.InputWidth = from_width;
  content.InputHeight = from_height;
  content.OutputFrameRate = {60, 1};
  content.OutputWidth = width;
  content.OutputHeight = height;
  content.Usage = D3D11_VIDEO_USAGE_OPTIMAL_QUALITY;
  if (FAILED(gpu_->video()->CreateVideoProcessorEnumerator(&content, &kinds_)) ||
      FAILED(gpu_->video()->CreateVideoProcessor(kinds_.Get(), 0,
                                                 &processor_))) {
    return false;
  }
  auto* context = gpu_->video_context();
  context->VideoProcessorSetStreamAutoProcessingMode(processor_.Get(), 0,
                                                     FALSE);
  // As libyuv unpacks it on every other computer: BT.601 with 16 to 235.
  D3D11_VIDEO_PROCESSOR_COLOR_SPACE out = {};
  out.YCbCr_Matrix = 0;
  out.Nominal_Range = D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235;
  context->VideoProcessorSetOutputColorSpace(processor_.Get(), &out);
  from_width_ = from_width;
  from_height_ = from_height;
  width_ = width;
  height_ = height;
  return true;
}

ComPtr<ID3D11Texture2D> GpuScaler::Scale(ID3D11Texture2D* from,
                                         const RECT& part,
                                         int width,
                                         int height) {
  D3D11_TEXTURE2D_DESC desc;
  from->GetDesc(&desc);
  if (!Prepare(desc.Width, desc.Height, width, height)) {
    return nullptr;
  }
  auto to = Take(width, height);
  if (!to) {
    return nullptr;
  }
  D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC in_desc = {};
  in_desc.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
  D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC out_desc = {};
  out_desc.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
  ComPtr<ID3D11VideoProcessorInputView> in;
  ComPtr<ID3D11VideoProcessorOutputView> out;
  if (FAILED(gpu_->video()->CreateVideoProcessorInputView(
          from, kinds_.Get(), &in_desc, &in)) ||
      FAILED(gpu_->video()->CreateVideoProcessorOutputView(
          to.Get(), kinds_.Get(), &out_desc, &out))) {
    return nullptr;
  }
  auto* context = gpu_->video_context();
  D3D11_VIDEO_PROCESSOR_COLOR_SPACE in_colour = {};
  if (desc.Format == DXGI_FORMAT_NV12) {
    in_colour.Nominal_Range = D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235;
  }
  context->VideoProcessorSetStreamColorSpace(processor_.Get(), 0, &in_colour);
  context->VideoProcessorSetStreamSourceRect(processor_.Get(), 0, TRUE, &part);
  const RECT whole = {0, 0, width, height};
  context->VideoProcessorSetStreamDestRect(processor_.Get(), 0, TRUE, &whole);
  D3D11_VIDEO_PROCESSOR_STREAM stream = {};
  stream.Enable = TRUE;
  stream.pInputSurface = in.Get();
  if (FAILED(context->VideoProcessorBlt(processor_.Get(), out.Get(), 0, 1,
                                        &stream))) {
    return nullptr;
  }
  return to;
}

ComPtr<ID3D11Texture2D> GpuScaler::Cut(ID3D11Texture2D* from,
                                       const RECT& part) {
  auto to = Take(part.right - part.left, part.bottom - part.top);
  if (to) {
    const D3D11_BOX box = {static_cast<UINT>(part.left),
                           static_cast<UINT>(part.top),
                           0,
                           static_cast<UINT>(part.right),
                           static_cast<UINT>(part.bottom),
                           1};
    gpu_->context()->CopySubresourceRegion(to.Get(), 0, 0, 0, 0, from, 0, &box);
  }
  return to;
}

GpuFrameBuffer* GpuFrameBuffer::From(webrtc::VideoFrameBuffer* buffer) {
  if (!buffer || buffer->type() != Type::kNative) {
    return nullptr;
  }
  return dynamic_cast<GpuFrameBuffer*>(buffer);
}

webrtc::scoped_refptr<webrtc::I420BufferInterface> GpuFrameBuffer::ToI420() {
  std::lock_guard<std::mutex> lock(mutex_);
  if (unpacked_) {
    return unpacked_;
  }
  D3D11_TEXTURE2D_DESC desc;
  texture_->GetDesc(&desc);
  desc.Usage = D3D11_USAGE_STAGING;
  desc.BindFlags = 0;
  desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
  desc.MiscFlags = 0;
  ComPtr<ID3D11Texture2D> seen;
  D3D11_MAPPED_SUBRESOURCE pixels = {};
  auto unpacked = webrtc::I420Buffer::Create(width_, height_);
  if (FAILED(gpu_->device()->CreateTexture2D(&desc, nullptr, &seen))) {
    webrtc::I420Buffer::SetBlack(unpacked.get());
    return unpacked;
  }
  gpu_->context()->CopyResource(seen.Get(), texture_.Get());
  if (FAILED(gpu_->context()->Map(seen.Get(), 0, D3D11_MAP_READ, 0,
                                  &pixels))) {
    webrtc::I420Buffer::SetBlack(unpacked.get());
    return unpacked;
  }
  const auto* light = static_cast<const uint8_t*>(pixels.pData);
  libyuv::NV12ToI420(light, pixels.RowPitch,
                     light + static_cast<size_t>(pixels.RowPitch) * desc.Height,
                     pixels.RowPitch, unpacked->MutableDataY(),
                     unpacked->StrideY(), unpacked->MutableDataU(),
                     unpacked->StrideU(), unpacked->MutableDataV(),
                     unpacked->StrideV(), width_, height_);
  gpu_->context()->Unmap(seen.Get(), 0);
  unpacked_ = unpacked;
  return unpacked_;
}

webrtc::scoped_refptr<webrtc::VideoFrameBuffer> GpuFrameBuffer::CropAndScale(
    int offset_x,
    int offset_y,
    int crop_width,
    int crop_height,
    int scaled_width,
    int scaled_height) {
  if (scaled_width % 2 == 0 && scaled_height % 2 == 0 && crop_width % 2 == 0 &&
      crop_height % 2 == 0) {
    // Pictures are made smaller one after the other on the same thread.
    thread_local std::shared_ptr<Gpu> known;
    thread_local std::unique_ptr<GpuScaler> scaler;
    if (known != gpu_) {
      known = gpu_;
      scaler = std::make_unique<GpuScaler>(gpu_);
    }
    // Cut out by a copy: a card of NVIDIA gets stuck when its video processor
    // is to take a part from the middle of an NV12 texture.
    auto texture = texture_;
    if (crop_width != width_ || crop_height != height_) {
      const LONG left = offset_x & ~1;
      const LONG top = offset_y & ~1;
      texture = scaler->Cut(texture.Get(),
                            {left, top, left + crop_width, top + crop_height});
    }
    if (texture && (crop_width != scaled_width || crop_height != scaled_height)) {
      const RECT whole = {0, 0, crop_width, crop_height};
      texture =
          scaler->Scale(texture.Get(), whole, scaled_width, scaled_height);
    }
    if (texture) {
      return webrtc::make_ref_counted<GpuFrameBuffer>(
          gpu_, std::move(texture), scaled_width, scaled_height);
    }
  }
  return webrtc::VideoFrameBuffer::CropAndScale(offset_x, offset_y, crop_width,
                                                crop_height, scaled_width,
                                                scaled_height);
}

struct GpuCapturer::Session {
  Session(std::shared_ptr<Gpu> gpu, uint32_t most_width, uint32_t most_height)
      : gpu(gpu),
        scaler(std::move(gpu)),
        most_width(static_cast<int>(most_width)),
        most_height(static_cast<int>(most_height)),
        arrived(CreateEventW(nullptr, FALSE, FALSE, nullptr)) {}

  ~Session() {
    // Whatever Windows still says about it reaches nobody.
    try {
      if (pool) {
        pool.FrameArrived(on_arrived);
      }
      if (item) {
        item.Closed(on_closed);
      }
      if (session) {
        session.Close();
      }
      if (pool) {
        pool.Close();
      }
    } catch (const winrt::hresult_error&) {
      RTC_LOG(LS_WARNING) << "A capture did not close.";
    }
  }

  const std::shared_ptr<Gpu> gpu;
  GpuScaler scaler;
  const int most_width;
  const int most_height;
  // Shared with what Windows calls, which can come when this is gone.
  winrt::handle arrived;
  std::shared_ptr<std::atomic<bool>> over =
      std::make_shared<std::atomic<bool>>(false);
  directx::Direct3D11::IDirect3DDevice device{nullptr};
  capture::GraphicsCaptureItem item{nullptr};
  capture::Direct3D11CaptureFramePool pool{nullptr};
  capture::GraphicsCaptureSession session{nullptr};
  winrt::event_token on_arrived;
  winrt::event_token on_closed;
  winrt::Windows::Graphics::SizeInt32 size = {};
  int64_t time_us = 0;
};

GpuCapturer::GpuCapturer(std::unique_ptr<Session> session)
    : session_(std::move(session)) {}

GpuCapturer::~GpuCapturer() = default;

bool GpuCapturer::is_over() const {
  return *session_->over || session_->gpu->lost();
}

int64_t GpuCapturer::frame_time_us() const {
  return session_->time_us;
}

std::unique_ptr<VideoFrameBuffer> GpuCapturer::next_frame(uint32_t wait_ms) {
  auto& it = *session_;
  try {
    capture::Direct3D11CaptureFrame frame{nullptr};
    auto newest = [&] {
      while (auto next = it.pool.TryGetNextFrame()) {
        frame = next;
      }
    };
    newest();
    if (!frame) {
      WaitForSingleObject(it.arrived.get(), wait_ms);
      newest();
    }
    if (!frame) {
      return nullptr;
    }
    it.time_us =
        std::chrono::duration_cast<std::chrono::microseconds>(
            std::chrono::nanoseconds(frame.SystemRelativeTime().count() * 100))
            .count();
    winrt::com_ptr<ID3D11Texture2D> texture;
    auto access = frame.Surface()
                      .as<::Windows::Graphics::DirectX::Direct3D11::
                              IDirect3DDxgiInterfaceAccess>();
    winrt::check_hresult(access->GetInterface(IID_PPV_ARGS(texture.put())));
    D3D11_TEXTURE2D_DESC desc;
    texture->GetDesc(&desc);
    const auto now = frame.ContentSize();
    // A window that grew has more to show than this texture has room for.
    const int width = std::min<int>(now.Width, desc.Width);
    const int height = std::min<int>(now.Height, desc.Height);
    std::unique_ptr<VideoFrameBuffer> given;
    if (width >= 4 && height >= 4) {
      const SIZE to = Fit(width, height, it.most_width, it.most_height);
      // What fits is cut, not squeezed, by the pixels too many: it stays sharp.
      const bool fits = width <= it.most_width && height <= it.most_height;
      const RECT part = {0, 0, fits ? to.cx : width, fits ? to.cy : height};
      if (auto packed =
              it.scaler.Scale(texture.get(), part, to.cx, to.cy)) {
        given = std::make_unique<VideoFrameBuffer>(
            webrtc::make_ref_counted<GpuFrameBuffer>(it.gpu, std::move(packed),
                                                     to.cx, to.cy));
      }
    }
    if ((now.Width != it.size.Width || now.Height != it.size.Height) &&
        now.Width > 0 && now.Height > 0) {
      it.size = now;
      frame = nullptr;
      it.pool.Recreate(
          it.device, directx::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2,
          now);
    }
    return given;
  } catch (const winrt::hresult_error& error) {
    RTC_LOG(LS_WARNING) << "A picture was not captured: "
                        << winrt::to_string(error.message());
    *it.over = true;
    return nullptr;
  }
}

bool is_gpu_capture_supported() {
  static const bool supported = [] {
    // Every thread without an apartment of its own is in this one.
    static CO_MTA_USAGE_COOKIE apartment;
    if (FAILED(CoIncrementMTAUsage(&apartment))) {
      return false;
    }
    bool can = false;
    try {
      // Before Windows 11 there is a yellow border around what is shared.
      // The service itself is not asked: it can take minutes to answer.
      can = HasProperty(L"IsBorderRequired") &&
            HasProperty(L"IsCursorCaptureEnabled");
    } catch (const winrt::hresult_error&) {
      can = false;
    }
    return can && GpuVideoEncoderFactory::IsSupported();
  }();
  return supported && !Gpu::IsStuck();
}

std::unique_ptr<GpuCapturer> new_gpu_capturer(bool is_window,
                                              uint64_t id,
                                              uint32_t most_width,
                                              uint32_t most_height,
                                              uint32_t rate) {
  auto gpu = Gpu::Get();
  if (!gpu || rate == 0) {
    return nullptr;
  }
  try {
    auto it = std::make_unique<GpuCapturer::Session>(gpu, most_width,
                                                     most_height);
    auto make = winrt::get_activation_factory<capture::GraphicsCaptureItem,
                                              IGraphicsCaptureItemInterop>();
    const auto asked = winrt::guid_of<capture::GraphicsCaptureItem>();
    if (is_window) {
      winrt::check_hresult(make->CreateForWindow(
          reinterpret_cast<HWND>(id), asked, winrt::put_abi(it->item)));
    } else {
      winrt::check_hresult(make->CreateForMonitor(MonitorOf(id), asked,
                                                  winrt::put_abi(it->item)));
    }
    ComPtr<IDXGIDevice> dxgi;
    winrt::check_hresult(gpu->device()->QueryInterface(IID_PPV_ARGS(&dxgi)));
    winrt::com_ptr<::IInspectable> device;
    winrt::check_hresult(
        CreateDirect3D11DeviceFromDXGIDevice(dxgi.Get(), device.put()));
    it->device = device.as<directx::Direct3D11::IDirect3DDevice>();
    it->size = it->item.Size();
    it->pool = capture::Direct3D11CaptureFramePool::CreateFreeThreaded(
        it->device, directx::DirectXPixelFormat::B8G8R8A8UIntNormalized, 2,
        it->size);
    it->session = it->pool.CreateCaptureSession(it->item);
    it->session.IsCursorCaptureEnabled(true);
    it->session.IsBorderRequired(false);
    if (HasProperty(L"MinUpdateInterval")) {
      // A fast screen has more than are taken; those in between cost the card
      // something as well.
      it->session.MinUpdateInterval(
          std::chrono::microseconds(1'000'000 / rate / 2));
    }
    winrt::handle arrived;
    winrt::check_bool(DuplicateHandle(GetCurrentProcess(), it->arrived.get(),
                                      GetCurrentProcess(), arrived.put(), 0,
                                      FALSE, DUPLICATE_SAME_ACCESS));
    auto shared = std::make_shared<winrt::handle>(std::move(arrived));
    it->on_arrived = it->pool.FrameArrived(
        [shared](auto&&, auto&&) { SetEvent(shared->get()); });
    it->on_closed = it->item.Closed([shared, over = it->over](auto&&, auto&&) {
      *over = true;
      SetEvent(shared->get());
    });
    it->session.StartCapture();
    return std::unique_ptr<GpuCapturer>(new GpuCapturer(std::move(it)));
  } catch (const winrt::hresult_error& error) {
    RTC_LOG(LS_WARNING) << "Capturing on the graphics card did not start: "
                        << winrt::to_string(error.message());
    return nullptr;
  }
}

}  // namespace livekit_ffi
