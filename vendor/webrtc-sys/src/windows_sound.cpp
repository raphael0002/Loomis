// Loomis: what programs play on a Windows computer. Not part of LiveKit's own
// webrtc-sys.

#include "livekit/windows_sound.h"

#include <audioclientactivationparams.h>
#include <mmdeviceapi.h>
#include <wrl/implements.h>

#include <algorithm>
#include <atomic>
#include <cwchar>

#include "rtc_base/logging.h"
#include "webrtc-sys/src/windows_sound.rs.h"

namespace livekit_ffi {

using Microsoft::WRL::ComPtr;

namespace {

constexpr WORD kChannels = 2;
constexpr DWORD kRate = 48000;
// The first Windows that has it: version 2004.
constexpr DWORD kFirstBuild = 19041;
// In steps of 100 ns.
constexpr REFERENCE_TIME kBuffer = 20 * 10000;
constexpr DWORD kOpenLimitMs = 3000;
// More than this is late: it would be heard long after its picture.
constexpr size_t kMostWaiting = kRate / 5 * kChannels;

// Waits for Windows to hand the capturing over.
class Opened
    : public Microsoft::WRL::RuntimeClass<
          Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>,
          Microsoft::WRL::FtmBase,
          IActivateAudioInterfaceCompletionHandler> {
 public:
  Opened() : done_(CreateEventW(nullptr, TRUE, FALSE, nullptr)) {}
  ~Opened() override {
    if (done_) {
      CloseHandle(done_);
    }
  }

  STDMETHOD(ActivateCompleted)
  (IActivateAudioInterfaceAsyncOperation* operation) override {
    ComPtr<IUnknown> given;
    HRESULT result = E_FAIL;
    if (SUCCEEDED(operation->GetActivateResult(&result, &given)) &&
        SUCCEEDED(result) && given) {
      given.As(&client_);
    }
    SetEvent(done_);
    return S_OK;
  }

  // Null when Windows refused or did not answer.
  ComPtr<IAudioClient> Wait() {
    if (!done_ || WaitForSingleObject(done_, kOpenLimitMs) != WAIT_OBJECT_0) {
      return nullptr;
    }
    return client_;
  }

 private:
  HANDLE done_;
  ComPtr<IAudioClient> client_;
};

// Hears from Windows for as long as the program runs.
class Notices
    : public Microsoft::WRL::RuntimeClass<
          Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>,
          IMMNotificationClient> {
 public:
  bool Listen() {
    HRESULT result = CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr,
                                      CLSCTX_ALL, IID_PPV_ARGS(&devices_));
    if (SUCCEEDED(result)) {
      result = devices_->RegisterEndpointNotificationCallback(this);
    }
    return SUCCEEDED(result);
  }

  SoundChanges Now() const {
    return {true, came_or_went_, microphone_, speaker_};
  }

  STDMETHOD(OnDeviceStateChanged)(LPCWSTR, DWORD) override { return Count(); }
  STDMETHOD(OnDeviceAdded)(LPCWSTR) override { return Count(); }
  STDMETHOD(OnDeviceRemoved)(LPCWSTR) override { return Count(); }
  STDMETHOD(OnDefaultDeviceChanged)
  (EDataFlow flow, ERole role, LPCWSTR) override {
    if (role == eCommunications) {
      ++(flow == eCapture ? microphone_ : speaker_);
    }
    return S_OK;
  }
  STDMETHOD(OnPropertyValueChanged)(LPCWSTR, const PROPERTYKEY) override {
    return S_OK;
  }

 private:
  HRESULT Count() {
    ++came_or_went_;
    return S_OK;
  }

  ComPtr<IMMDeviceEnumerator> devices_;
  std::atomic<uint32_t> came_or_went_{0};
  std::atomic<uint32_t> microphone_{0};
  std::atomic<uint32_t> speaker_{0};
};

// Every thread without an apartment of its own is in this one.
HRESULT Apartment() {
  static const HRESULT apartment = [] {
    static CO_MTA_USAGE_COOKIE cookie;
    return CoIncrementMTAUsage(&cookie);
  }();
  return apartment;
}

struct FindInner {
  DWORD frame;
  DWORD found;
};

// The process a window belongs to. Windows puts apps of the Store into a frame
// of another process.
DWORD ProcessOf(HWND window) {
  DWORD process = 0;
  GetWindowThreadProcessId(window, &process);
  wchar_t kind[64] = {};
  GetClassNameW(window, kind, 64);
  if (process == 0 || std::wcscmp(kind, L"ApplicationFrameWindow") != 0) {
    return process;
  }
  FindInner find{process, 0};
  EnumChildWindows(
      window,
      [](HWND inner, LPARAM data) -> BOOL {
        auto* find = reinterpret_cast<FindInner*>(data);
        DWORD process = 0;
        GetWindowThreadProcessId(inner, &process);
        if (process != 0 && process != find->frame) {
          find->found = process;
          return FALSE;
        }
        return TRUE;
      },
      reinterpret_cast<LPARAM>(&find));
  return find.found ? find.found : process;
}

}  // namespace

SoundChanges sound_changes() {
  // Never let go of: Windows may tell something while the program ends.
  static const Notices* const notices = [] {
    auto made = SUCCEEDED(Apartment()) ? Microsoft::WRL::Make<Notices>()
                                       : ComPtr<Notices>();
    return made && made->Listen() ? made.Detach() : nullptr;
  }();
  return notices ? notices->Now() : SoundChanges{};
}

bool is_sound_capture_supported() {
  using Version = LONG(WINAPI*)(OSVERSIONINFOW*);
  static const bool supported = [] {
    auto module = GetModuleHandleW(L"ntdll.dll");
    auto version = module ? reinterpret_cast<Version>(reinterpret_cast<void*>(
                                GetProcAddress(module, "RtlGetVersion")))
                          : nullptr;
    OSVERSIONINFOW info = {};
    info.dwOSVersionInfoSize = sizeof(info);
    return version && version(&info) == 0 && info.dwBuildNumber >= kFirstBuild;
  }();
  return supported;
}

SoundCapturer::~SoundCapturer() {
  if (client_) {
    client_->Stop();
  }
  packets_.Reset();
  client_.Reset();
  if (ready_) {
    CloseHandle(ready_);
  }
}

bool SoundCapturer::Open(DWORD process, bool only) {
  AUDIOCLIENT_ACTIVATION_PARAMS wanted = {};
  wanted.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
  wanted.ProcessLoopbackParams.TargetProcessId = process;
  wanted.ProcessLoopbackParams.ProcessLoopbackMode =
      only ? PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
           : PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE;
  PROPVARIANT params = {};
  params.vt = VT_BLOB;
  params.blob.cbSize = sizeof(wanted);
  params.blob.pBlobData = reinterpret_cast<BYTE*>(&wanted);

  auto opened = Microsoft::WRL::Make<Opened>();
  if (!opened) {
    return false;
  }
  ComPtr<IActivateAudioInterfaceAsyncOperation> operation;
  HRESULT result = ActivateAudioInterfaceAsync(
      VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, __uuidof(IAudioClient), &params,
      opened.Get(), &operation);
  if (SUCCEEDED(result)) {
    client_ = opened->Wait();
  }
  if (!client_) {
    RTC_LOG(LS_WARNING) << "Capturing sound was refused: " << result;
    return false;
  }

  WAVEFORMATEX format = {};
  format.wFormatTag = WAVE_FORMAT_PCM;
  format.nChannels = kChannels;
  format.nSamplesPerSec = kRate;
  format.wBitsPerSample = 16;
  format.nBlockAlign = kChannels * sizeof(int16_t);
  format.nAvgBytesPerSec = kRate * format.nBlockAlign;
  ready_ = CreateEventW(nullptr, FALSE, FALSE, nullptr);
  result = client_->Initialize(
      AUDCLNT_SHAREMODE_SHARED,
      AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
          AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
      kBuffer, 0, &format, nullptr);
  if (SUCCEEDED(result)) {
    result = client_->SetEventHandle(ready_);
  }
  if (SUCCEEDED(result)) {
    result = client_->GetService(IID_PPV_ARGS(&packets_));
  }
  if (SUCCEEDED(result)) {
    result = client_->Start();
  }
  if (FAILED(result)) {
    RTC_LOG(LS_WARNING) << "Capturing sound did not start: " << result;
  }
  return SUCCEEDED(result);
}

void SoundCapturer::Drain() {
  UINT32 frames = 0;
  HRESULT result = packets_->GetNextPacketSize(&frames);
  while (SUCCEEDED(result) && frames > 0) {
    BYTE* data = nullptr;
    DWORD flags = 0;
    result = packets_->GetBuffer(&data, &frames, &flags, nullptr, nullptr);
    if (result != S_OK) {
      break;
    }
    size_t count = static_cast<size_t>(frames) * kChannels;
    if (flags & AUDCLNT_BUFFERFLAGS_SILENT) {
      waiting_.insert(waiting_.end(), count, 0);
    } else {
      auto* samples = reinterpret_cast<const int16_t*>(data);
      waiting_.insert(waiting_.end(), samples, samples + count);
    }
    packets_->ReleaseBuffer(frames);
    result = packets_->GetNextPacketSize(&frames);
  }
  over_ = over_ || FAILED(result);
  if (waiting_.size() > kMostWaiting) {
    waiting_.erase(waiting_.begin(), waiting_.end() - kMostWaiting);
  }
}

bool SoundCapturer::next_sound(rust::Slice<int16_t> into, uint32_t wait_ms) {
  const ULONGLONG until = GetTickCount64() + wait_ms;
  while (waiting_.size() < into.size()) {
    Drain();
    if (waiting_.size() >= into.size()) {
      break;
    }
    const ULONGLONG now = GetTickCount64();
    if (over_ || now >= until) {
      return false;
    }
    WaitForSingleObject(ready_, static_cast<DWORD>(until - now));
  }
  auto end = waiting_.begin() + static_cast<ptrdiff_t>(into.size());
  std::copy(waiting_.begin(), end, into.begin());
  waiting_.erase(waiting_.begin(), end);
  return true;
}

std::unique_ptr<SoundCapturer> new_sound_capturer(uint64_t window) {
  if (!is_sound_capture_supported() || FAILED(Apartment())) {
    return nullptr;
  }
  const bool only = window != 0;
  const DWORD process =
      only ? ProcessOf(reinterpret_cast<HWND>(static_cast<uintptr_t>(window)))
           : GetCurrentProcessId();
  // The shell started most programs, so with the sound of an Explorer window
  // theirs would be heard too.
  DWORD shell = 0;
  GetWindowThreadProcessId(GetShellWindow(), &shell);
  if (process == 0 || (only && process == shell)) {
    return nullptr;
  }
  std::unique_ptr<SoundCapturer> it(new SoundCapturer());
  if (!it->Open(process, only)) {
    return nullptr;
  }
  return it;
}

}  // namespace livekit_ffi
