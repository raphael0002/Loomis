// Loomis: H.264 from the encoder of the graphics card, through Media
// Foundation, which has one from NVIDIA, AMD, Intel and Qualcomm alike. Not
// part of LiveKit's own webrtc-sys.

#include <codecapi.h>
#include <icodecapi.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mftransform.h>
#include <wrl/implements.h>

#include <algorithm>
#include <chrono>
#include <condition_variable>
#include <cstring>
#include <deque>
#include <optional>
#include <span>

#include "api/video/encoded_image.h"
#include "api/video_codecs/video_encoder_factory_template_open_h264_adapter.h"
#include "api/video_codecs/video_encoder_software_fallback_wrapper.h"
#include "common_video/h264/h264_bitstream_parser.h"
#include "common_video/h264/h264_common.h"
#include "libyuv/convert_from.h"
#include "livekit/windows_gpu.h"
#include "modules/video_coding/codecs/h264/include/h264.h"
#include "modules/video_coding/include/video_codec_interface.h"
#include "modules/video_coding/include/video_error_codes.h"
#include "rtc_base/logging.h"

namespace livekit_ffi {

using Microsoft::WRL::ComPtr;
using webrtc::EncodedImage;
using webrtc::VideoFrameType;

namespace {

// A card that needs longer for one picture is stuck.
constexpr auto kLimit = std::chrono::milliseconds(500);
// Media Foundation counts time in steps of 100 ns.
constexpr LONGLONG kSecond = 10'000'000;
// Between two whole pictures nobody asked for, in seconds: whoever comes in
// asks for one.
constexpr UINT32 kKeyEvery = 600;

HRESULT Set(ICodecAPI* codec, const GUID& what, UINT32 value) {
  VARIANT to;
  VariantInit(&to);
  to.vt = VT_UI4;
  to.ulVal = value;
  return codec->SetValue(&what, &to);
}

// How much more than its share one picture may take, in bytes. A large one takes
// long to arrive, and whoever watches then waits as long for every other.
UINT32 Room(uint32_t bits) {
  return bits / 8 / 8;
}

HRESULT SetFlag(ICodecAPI* codec, const GUID& what, bool value) {
  VARIANT to;
  VariantInit(&to);
  to.vt = VT_BOOL;
  to.boolVal = value ? VARIANT_TRUE : VARIANT_FALSE;
  return codec->SetValue(&what, &to);
}

// The encoder that belongs to the card of `gpu`.
ComPtr<IMFActivate> Find(const Gpu& gpu) {
  MFT_REGISTER_TYPE_INFO in = {MFMediaType_Video, MFVideoFormat_NV12};
  MFT_REGISTER_TYPE_INFO out = {MFMediaType_Video, MFVideoFormat_H264};
  ComPtr<IMFAttributes> where;
  if (FAILED(MFCreateAttributes(&where, 1)) ||
      FAILED(where->SetBlob(MFT_ENUM_ADAPTER_LUID,
                            reinterpret_cast<const UINT8*>(&gpu.luid()),
                            sizeof(LUID)))) {
    return nullptr;
  }
  IMFActivate** found = nullptr;
  UINT32 count = 0;
  if (FAILED(MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER,
                      MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                      &in, &out, where.Get(), &found, &count))) {
    return nullptr;
  }
  ComPtr<IMFActivate> first;
  for (UINT32 at = 0; at < count; ++at) {
    if (at == 0) {
      first = found[at];
    }
    found[at]->Release();
  }
  CoTaskMemFree(found);
  return first;
}

// Counts what the encoder says: that it takes a picture, or has one ready.
class Listener final
    : public Microsoft::WRL::RuntimeClass<
          Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>,
          IMFAsyncCallback> {
 public:
  explicit Listener(ComPtr<IMFMediaEventGenerator> events)
      : events_(std::move(events)) {}

  HRESULT Begin() { return events_->BeginGetEvent(this, nullptr); }

  void Stop() {
    std::lock_guard<std::mutex> lock(mutex_);
    stopped_ = true;
    told_.notify_all();
  }

  bool WaitForRoom(std::chrono::milliseconds limit) {
    return Wait(limit, wanted_);
  }

  bool WaitForPicture(std::chrono::milliseconds limit) {
    return Wait(limit, ready_);
  }

  STDMETHODIMP GetParameters(DWORD*, DWORD*) override { return E_NOTIMPL; }

  STDMETHODIMP Invoke(IMFAsyncResult* result) override {
    ComPtr<IMFMediaEvent> event;
    MediaEventType type = MEUnknown;
    const bool came = SUCCEEDED(events_->EndGetEvent(result, &event)) &&
                      SUCCEEDED(event->GetType(&type));
    {
      std::lock_guard<std::mutex> lock(mutex_);
      if (!came || type == MEError) {
        stopped_ = true;
      } else if (type == METransformNeedInput) {
        ++wanted_;
      } else if (type == METransformHaveOutput) {
        ++ready_;
      }
      told_.notify_all();
      if (stopped_) {
        return S_OK;
      }
    }
    return events_->BeginGetEvent(this, nullptr);
  }

 private:
  bool Wait(std::chrono::milliseconds limit, int& count) {
    std::unique_lock<std::mutex> lock(mutex_);
    told_.wait_for(lock, limit, [&] { return stopped_ || count > 0; });
    if (stopped_ || count == 0) {
      return false;
    }
    --count;
    return true;
  }

  const ComPtr<IMFMediaEventGenerator> events_;
  std::mutex mutex_;
  std::condition_variable told_;
  int wanted_ = 0;
  int ready_ = 0;
  bool stopped_ = false;
};

class GpuH264Encoder final : public webrtc::VideoEncoder {
 public:
  ~GpuH264Encoder() override { Release(); }

  int32_t InitEncode(const webrtc::VideoCodec* codec,
                     const Settings& settings) override;
  int32_t RegisterEncodeCompleteCallback(
      webrtc::EncodedImageCallback* callback) override;
  int32_t Release() override;
  int32_t Encode(const webrtc::VideoFrame& frame,
                 const std::vector<VideoFrameType>* types) override;
  void SetRates(const RateControlParameters& parameters) override;
  EncoderInfo GetEncoderInfo() const override;

 private:
  // What of a picture has to be known again when it comes out.
  struct Waiting {
    LONGLONG time;
    webrtc::VideoFrame frame;
  };

  bool Open();
  bool SetTypes();
  ComPtr<ID3D11Texture2D> Upload(webrtc::VideoFrameBuffer& buffer);
  ComPtr<ID3D11Texture2D> Texture(webrtc::VideoFrameBuffer& buffer);
  int32_t Collect();
  int32_t Give(std::span<const uint8_t> bytes, const webrtc::VideoFrame& from);

  std::shared_ptr<Gpu> gpu_;
  std::unique_ptr<GpuScaler> scaler_;
  ComPtr<IMFActivate> activate_;
  ComPtr<IMFTransform> transform_;
  ComPtr<ICodecAPI> codec_;
  ComPtr<Listener> listener_;
  webrtc::EncodedImageCallback* callback_ = nullptr;
  webrtc::H264BitstreamParser parser_;
  std::vector<uint8_t> packed_;
  std::deque<Waiting> waiting_;
  int width_ = 0;
  int height_ = 0;
  uint32_t rate_ = 0;
  uint32_t bits_ = 0;
  LONGLONG time_ = 0;
  bool sending_ = false;
  bool wants_key_ = false;
  bool is_screen_ = false;
};

int32_t GpuH264Encoder::InitEncode(const webrtc::VideoCodec* codec,
                                   const Settings&) {
  if (!codec || codec->codecType != webrtc::kVideoCodecH264 ||
      codec->maxFramerate == 0 || codec->width < 2 || codec->height < 2) {
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  if (codec->numberOfSimulcastStreams > 1) {
    return WEBRTC_VIDEO_CODEC_ERR_SIMULCAST_PARAMETERS_NOT_SUPPORTED;
  }
  Release();
  // The card packs even sides only.
  if (codec->width % 2 != 0 || codec->height % 2 != 0) {
    return WEBRTC_VIDEO_CODEC_ERR_PARAMETER;
  }
  width_ = codec->width;
  height_ = codec->height;
  rate_ = codec->maxFramerate;
  bits_ = std::max(codec->startBitrate, 100u) * 1000;
  is_screen_ = codec->mode == webrtc::VideoCodecMode::kScreensharing;
  if (!Open()) {
    RTC_LOG(LS_WARNING) << "The graphics card does not encode " << width_
                        << " x " << height_;
    Release();
    return WEBRTC_VIDEO_CODEC_ERROR;
  }
  sending_ = true;
  wants_key_ = true;
  return WEBRTC_VIDEO_CODEC_OK;
}

bool GpuH264Encoder::Open() {
  gpu_ = Gpu::Get();
  if (!gpu_) {
    return false;
  }
  scaler_ = std::make_unique<GpuScaler>(gpu_);
  activate_ = Find(*gpu_);
  if (!activate_ || FAILED(activate_->ActivateObject(
                        IID_PPV_ARGS(&transform_)))) {
    return false;
  }
  ComPtr<IMFAttributes> attributes;
  if (FAILED(transform_->GetAttributes(&attributes)) ||
      FAILED(attributes->SetUINT32(MF_TRANSFORM_ASYNC_UNLOCK, TRUE))) {
    return false;
  }
  attributes->SetUINT32(MF_LOW_LATENCY, TRUE);
  if (FAILED(transform_->ProcessMessage(
          MFT_MESSAGE_SET_D3D_MANAGER,
          reinterpret_cast<ULONG_PTR>(gpu_->manager()))) ||
      FAILED(transform_.As(&codec_))) {
    return false;
  }
  // Not every card knows each of these, and all work without.
  Set(codec_.Get(), CODECAPI_AVEncCommonRateControlMode,
      eAVEncCommonRateControlMode_CBR);
  Set(codec_.Get(), CODECAPI_AVEncCommonMeanBitRate, bits_);
  Set(codec_.Get(), CODECAPI_AVEncCommonBufferSize, Room(bits_));
  Set(codec_.Get(), CODECAPI_AVEncMPVDefaultBPictureCount, 0);
  Set(codec_.Get(), CODECAPI_AVEncMPVGOPSize, rate_ * kKeyEvery);
  Set(codec_.Get(), CODECAPI_AVEncCommonQualityVsSpeed, 66);
  SetFlag(codec_.Get(), CODECAPI_AVLowLatencyMode, true);
  SetFlag(codec_.Get(), CODECAPI_AVEncH264CABACEnable, true);
  if (!SetTypes()) {
    return false;
  }
  ComPtr<IMFMediaEventGenerator> events;
  if (FAILED(transform_.As(&events))) {
    return false;
  }
  listener_ = Microsoft::WRL::Make<Listener>(std::move(events));
  return SUCCEEDED(listener_->Begin()) &&
         SUCCEEDED(transform_->ProcessMessage(
             MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)) &&
         SUCCEEDED(transform_->ProcessMessage(
             MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0));
}

bool GpuH264Encoder::SetTypes() {
  ComPtr<IMFMediaType> out;
  if (FAILED(MFCreateMediaType(&out)) ||
      FAILED(out->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video)) ||
      FAILED(out->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_H264)) ||
      FAILED(out->SetUINT32(MF_MT_AVG_BITRATE, bits_)) ||
      FAILED(out->SetUINT32(MF_MT_INTERLACE_MODE,
                            MFVideoInterlace_Progressive)) ||
      FAILED(out->SetUINT32(MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High)) ||
      FAILED(MFSetAttributeSize(out.Get(), MF_MT_FRAME_SIZE, width_,
                                height_)) ||
      FAILED(MFSetAttributeRatio(out.Get(), MF_MT_FRAME_RATE, rate_, 1)) ||
      FAILED(
          MFSetAttributeRatio(out.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1))) {
    return false;
  }
  out->SetUINT32(MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601);
  out->SetUINT32(MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235);
  if (FAILED(transform_->SetOutputType(0, out.Get(), 0))) {
    return false;
  }
  ComPtr<IMFMediaType> in;
  return SUCCEEDED(MFCreateMediaType(&in)) &&
         SUCCEEDED(in->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video)) &&
         SUCCEEDED(in->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12)) &&
         SUCCEEDED(in->SetUINT32(MF_MT_INTERLACE_MODE,
                                 MFVideoInterlace_Progressive)) &&
         SUCCEEDED(MFSetAttributeSize(in.Get(), MF_MT_FRAME_SIZE, width_,
                                      height_)) &&
         SUCCEEDED(MFSetAttributeRatio(in.Get(), MF_MT_FRAME_RATE, rate_, 1)) &&
         SUCCEEDED(transform_->SetInputType(0, in.Get(), 0));
}

int32_t GpuH264Encoder::RegisterEncodeCompleteCallback(
    webrtc::EncodedImageCallback* callback) {
  callback_ = callback;
  return WEBRTC_VIDEO_CODEC_OK;
}

int32_t GpuH264Encoder::Release() {
  if (listener_) {
    listener_->Stop();
  }
  if (transform_) {
    transform_->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
    transform_->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
  }
  codec_.Reset();
  transform_.Reset();
  if (activate_) {
    activate_->ShutdownObject();
    activate_.Reset();
  }
  listener_.Reset();
  waiting_.clear();
  scaler_.reset();
  gpu_.reset();
  sending_ = false;
  return WEBRTC_VIDEO_CODEC_OK;
}

ComPtr<ID3D11Texture2D> GpuH264Encoder::Upload(
    webrtc::VideoFrameBuffer& buffer) {
  auto picture = buffer.ToI420();
  if (picture && (picture->width() != width_ || picture->height() != height_)) {
    auto scaled = picture->Scale(width_, height_);
    picture = scaled ? scaled->ToI420() : nullptr;
  }
  auto texture = scaler_->Take(width_, height_);
  if (!picture || !texture) {
    return nullptr;
  }
  const size_t light = static_cast<size_t>(width_) * height_;
  packed_.resize(light * 3 / 2);
  libyuv::I420ToNV12(picture->DataY(), picture->StrideY(), picture->DataU(),
                     picture->StrideU(), picture->DataV(), picture->StrideV(),
                     packed_.data(), width_, packed_.data() + light, width_,
                     width_, height_);
  gpu_->context()->UpdateSubresource(texture.Get(), 0, nullptr, packed_.data(),
                                     width_, 0);
  return texture;
}

ComPtr<ID3D11Texture2D> GpuH264Encoder::Texture(
    webrtc::VideoFrameBuffer& buffer) {
  auto* there = GpuFrameBuffer::From(&buffer);
  if (!there || there->gpu() != gpu_) {
    return Upload(buffer);
  }
  if (there->width() == width_ && there->height() == height_) {
    return there->texture();
  }
  const RECT whole = {0, 0, there->width(), there->height()};
  return scaler_->Scale(there->texture(), 0, whole, width_, height_);
}

int32_t GpuH264Encoder::Encode(const webrtc::VideoFrame& frame,
                               const std::vector<VideoFrameType>* types) {
  if (!transform_ || !callback_) {
    return WEBRTC_VIDEO_CODEC_UNINITIALIZED;
  }
  const VideoFrameType type = types && !types->empty()
                                  ? types->front()
                                  : VideoFrameType::kVideoFrameDelta;
  if (!sending_ || type == VideoFrameType::kEmptyFrame) {
    return WEBRTC_VIDEO_CODEC_NO_OUTPUT;
  }
  if (type == VideoFrameType::kVideoFrameKey) {
    wants_key_ = true;
  }
  auto texture = Texture(*frame.video_frame_buffer());
  ComPtr<IMFMediaBuffer> buffer;
  ComPtr<IMF2DBuffer> flat;
  ComPtr<IMFSample> sample;
  DWORD length = 0;
  if (!texture ||
      FAILED(MFCreateDXGISurfaceBuffer(__uuidof(ID3D11Texture2D),
                                       texture.Get(), 0, FALSE, &buffer)) ||
      FAILED(buffer.As(&flat)) || FAILED(flat->GetContiguousLength(&length)) ||
      FAILED(buffer->SetCurrentLength(length)) ||
      FAILED(MFCreateSample(&sample)) || FAILED(sample->AddBuffer(buffer.Get()))) {
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  // Even steps: the encoder shares out its bits by them.
  time_ += kSecond / rate_;
  sample->SetSampleTime(time_);
  sample->SetSampleDuration(kSecond / rate_);
  if (!listener_->WaitForRoom(kLimit)) {
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  if (wants_key_ && SUCCEEDED(Set(codec_.Get(),
                                  CODECAPI_AVEncVideoForceKeyFrame, 1))) {
    wants_key_ = false;
  }
  waiting_.push_back({time_, frame});
  if (FAILED(transform_->ProcessInput(0, sample.Get(), 0)) ||
      !listener_->WaitForPicture(kLimit)) {
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  int32_t told = Collect();
  // Usually there is one for each; a card that was late has more.
  while (told == WEBRTC_VIDEO_CODEC_OK && !waiting_.empty() &&
         listener_->WaitForPicture(std::chrono::milliseconds(0))) {
    told = Collect();
  }
  return told;
}

int32_t GpuH264Encoder::Collect() {
  MFT_OUTPUT_STREAM_INFO info = {};
  if (FAILED(transform_->GetOutputStreamInfo(0, &info))) {
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  MFT_OUTPUT_DATA_BUFFER out = {};
  ComPtr<IMFSample> own;
  if (!(info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES |
                        MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES))) {
    ComPtr<IMFMediaBuffer> room;
    if (FAILED(MFCreateSample(&own)) ||
        FAILED(MFCreateMemoryBuffer(info.cbSize, &room)) ||
        FAILED(own->AddBuffer(room.Get()))) {
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
    out.pSample = own.Get();
  }
  DWORD status = 0;
  const HRESULT done = transform_->ProcessOutput(0, 1, &out, &status);
  ComPtr<IMFSample> sample;
  if (own) {
    sample = own;
  } else {
    sample.Attach(out.pSample);
  }
  if (out.pEvents) {
    out.pEvents->Release();
  }
  if (done == MF_E_TRANSFORM_STREAM_CHANGE) {
    // Said once by some before their first picture, which follows.
    ComPtr<IMFMediaType> type;
    if (FAILED(transform_->GetOutputAvailableType(0, 0, &type)) ||
        FAILED(transform_->SetOutputType(0, type.Get(), 0)) ||
        !listener_->WaitForPicture(kLimit)) {
      return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
    }
    return Collect();
  }
  ComPtr<IMFMediaBuffer> buffer;
  LONGLONG time = 0;
  BYTE* bytes = nullptr;
  DWORD length = 0;
  if (FAILED(done) || !sample || FAILED(sample->GetSampleTime(&time)) ||
      FAILED(sample->ConvertToContiguousBuffer(&buffer)) ||
      FAILED(buffer->Lock(&bytes, nullptr, &length))) {
    return WEBRTC_VIDEO_CODEC_ENCODER_FAILURE;
  }
  while (!waiting_.empty() && waiting_.front().time < time) {
    waiting_.pop_front();
  }
  int32_t told = WEBRTC_VIDEO_CODEC_OK;
  if (!waiting_.empty() && length > 0) {
    const Waiting from = std::move(waiting_.front());
    waiting_.pop_front();
    told = Give({bytes, length}, from.frame);
  }
  buffer->Unlock();
  return told;
}

int32_t GpuH264Encoder::Give(std::span<const uint8_t> bytes,
                             const webrtc::VideoFrame& from) {
  bool is_key = false;
  bool has_head = false;
  for (const auto& part : webrtc::H264::FindNaluIndices(bytes)) {
    const auto type = webrtc::H264::ParseNaluType(
        bytes[part.payload_start_offset]);
    is_key |= type == webrtc::H264::kIdr;
    has_head |= type == webrtc::H264::kSps;
  }
  std::vector<uint8_t> whole;
  if (is_key && !has_head) {
    // Nobody can read a whole picture without what is said about all of them.
    ComPtr<IMFMediaType> type;
    UINT32 length = 0;
    if (SUCCEEDED(transform_->GetOutputCurrentType(0, &type)) &&
        SUCCEEDED(type->GetBlobSize(MF_MT_MPEG_SEQUENCE_HEADER, &length))) {
      whole.resize(length);
      type->GetBlob(MF_MT_MPEG_SEQUENCE_HEADER, whole.data(), length, nullptr);
      whole.insert(whole.end(), bytes.begin(), bytes.end());
      bytes = whole;
    }
  }
  EncodedImage image;
  image._encodedWidth = width_;
  image._encodedHeight = height_;
  image.SetRtpTimestamp(from.rtp_timestamp());
  image.SetPresentationTimestamp(from.presentation_timestamp());
  image.SetSimulcastIndex(0);
  image.ntp_time_ms_ = from.ntp_time_ms();
  image.capture_time_ms_ = from.render_time_ms();
  image.rotation_ = from.rotation();
  image.content_type_ = is_screen_ ? webrtc::VideoContentType::SCREENSHARE
                                   : webrtc::VideoContentType::UNSPECIFIED;
  image.timing_.flags = webrtc::VideoSendTiming::kInvalid;
  image._frameType = is_key ? VideoFrameType::kVideoFrameKey
                            : VideoFrameType::kVideoFrameDelta;
  image.SetColorSpace(from.color_space());
  image.SetEncodedData(
      webrtc::EncodedImageBuffer::Create(bytes.data(), bytes.size()));
  image.set_size(bytes.size());
  parser_.ParseBitstream(bytes);
  image.qp_ = parser_.GetLastSliceQp().value_or(-1);
  webrtc::CodecSpecificInfo info;
  info.codecType = webrtc::kVideoCodecH264;
  info.codecSpecific.H264.packetization_mode =
      webrtc::H264PacketizationMode::NonInterleaved;
  // It was made either way: a failed send is not an encoder that failed.
  callback_->OnEncodedImage(image, &info);
  return WEBRTC_VIDEO_CODEC_OK;
}

void GpuH264Encoder::SetRates(const RateControlParameters& parameters) {
  if (!codec_) {
    return;
  }
  const uint32_t bits = parameters.bitrate.get_sum_bps();
  if (bits == 0) {
    sending_ = false;
    return;
  }
  if (!sending_) {
    sending_ = true;
    wants_key_ = true;
  }
  // The estimate moves all the time; the card is told what matters.
  const uint32_t moved = bits > bits_ ? bits - bits_ : bits_ - bits;
  if (moved > bits_ / 50 && SUCCEEDED(Set(codec_.Get(),
                                          CODECAPI_AVEncCommonMeanBitRate,
                                          bits))) {
    bits_ = bits;
    Set(codec_.Get(), CODECAPI_AVEncCommonBufferSize, Room(bits_));
  }
}

webrtc::VideoEncoder::EncoderInfo GpuH264Encoder::GetEncoderInfo() const {
  EncoderInfo info;
  info.implementation_name = "Windows graphics card";
  info.supports_native_handle = true;
  info.is_hardware_accelerated = true;
  info.supports_simulcast = false;
  info.has_trusted_rate_controller = false;
  info.requested_resolution_alignment = 2;
  info.scaling_settings = is_screen_ ? ScalingSettings(ScalingSettings::kOff)
                                     : ScalingSettings(24, 37);
  info.preferred_pixel_formats = {webrtc::VideoFrameBuffer::Type::kNative,
                                  webrtc::VideoFrameBuffer::Type::kI420};
  return info;
}

}  // namespace

bool GpuVideoEncoderFactory::IsSupported() {
  static const bool supported = [] {
    const auto gpu = Gpu::Get();
    return gpu && Find(*gpu);
  }();
  return supported;
}

std::vector<webrtc::SdpVideoFormat>
GpuVideoEncoderFactory::GetSupportedFormats() const {
  return webrtc::SupportedH264Codecs();
}

std::unique_ptr<webrtc::VideoEncoder> GpuVideoEncoderFactory::Create(
    const webrtc::Environment& env,
    const webrtc::SdpVideoFormat& format) {
  // Another program can hold every encoder the card has.
  return webrtc::CreateVideoEncoderSoftwareFallbackWrapper(
      env, webrtc::OpenH264EncoderTemplateAdapter::CreateEncoder(env, format),
      std::make_unique<GpuH264Encoder>(), false);
}

}  // namespace livekit_ffi
