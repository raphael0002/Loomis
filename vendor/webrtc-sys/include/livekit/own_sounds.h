// Loomis: the program's own sounds, mixed into what a call plays. Not part of
// LiveKit's own webrtc-sys.
#pragma once

#include <cstdint>
#include <vector>

#include "api/audio/audio_frame.h"
#include "api/audio/audio_mixer.h"
#include "rtc_base/synchronization/mutex.h"
#include "rtc_base/thread_annotations.h"
#include "rust/cxx.h"

namespace livekit_ffi {

// The echo canceller knows only what the call plays. A chime from elsewhere
// goes from the loudspeaker into the microphone and on to everybody, made
// louder on the way, because it seems to be the only thing there is to hear.
class OwnSounds : public webrtc::AudioMixer::Source {
 public:
  // Plays `samples` (48 kHz, one channel) from now on, beside those that still
  // play. False while the call plays nothing: they would be heard later.
  bool Play(rust::Slice<const int16_t> samples);

  AudioFrameInfo GetAudioFrameWithInfo(int sample_rate_hz,
                                       webrtc::AudioFrame* frame) override;
  int Ssrc() const override { return -1; }
  int PreferredSampleRate() const override { return kRate; }

 private:
  static constexpr int kRate = 48000;

  struct Sound {
    std::vector<int16_t> samples;
    size_t at = 0;
  };

  webrtc::Mutex mutex_;
  std::vector<Sound> sounds_ RTC_GUARDED_BY(mutex_);
  int64_t asked_ms_ RTC_GUARDED_BY(mutex_) = 0;
};

}  // namespace livekit_ffi
