// Loomis: what programs play on a Windows computer, captured without a
// loudspeaker or microphone between. Not part of LiveKit's own webrtc-sys.
#pragma once

#include <audioclient.h>
#include <windows.h>
#include <wrl/client.h>

#include <cstdint>
#include <memory>
#include <vector>

#include "rust/cxx.h"

namespace livekit_ffi {

// 48 kHz, two channels. For one thread at a time.
class SoundCapturer {
 public:
  ~SoundCapturer();

  // Fills `into`; false when that much did not come within `wait_ms`, which is
  // so while nothing plays.
  bool next_sound(rust::Slice<int16_t> into, uint32_t wait_ms);
  // Windows ended it.
  bool is_over() const { return over_; }

 private:
  friend std::unique_ptr<SoundCapturer> new_sound_capturer(uint64_t);
  SoundCapturer() = default;
  bool Open(DWORD process, bool only);
  void Drain();

  Microsoft::WRL::ComPtr<IAudioClient> client_;
  Microsoft::WRL::ComPtr<IAudioCaptureClient> packets_;
  HANDLE ready_ = nullptr;
  std::vector<int16_t> waiting_;
  bool over_ = false;
};

struct SoundChanges;

// What changed among the microphones and loudspeakers. Costs nothing: Windows
// tells of it, while to list the devices holds up a call for 100 ms.
SoundChanges sound_changes();

// Whether this Windows can keep the sound of programs apart.
bool is_sound_capture_supported();

// What the program of `window` plays, or with 0 everything but what this
// program plays. Null when the window is gone or Windows refuses.
std::unique_ptr<SoundCapturer> new_sound_capturer(uint64_t window);

}  // namespace livekit_ffi
