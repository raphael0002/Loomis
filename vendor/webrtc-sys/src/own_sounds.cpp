// Loomis: the program's own sounds, mixed into what a call plays. Not part of
// LiveKit's own webrtc-sys.

#include "livekit/own_sounds.h"

#include <algorithm>
#include <limits>

#include "rtc_base/time_utils.h"

namespace livekit_ffi {

namespace {

// A call asks for sound every 10 ms while it plays.
constexpr int64_t kPlaysMs = 200;

}  // namespace

bool OwnSounds::Play(rust::Slice<const int16_t> samples) {
  webrtc::MutexLock lock(&mutex_);
  if (asked_ms_ == 0 || webrtc::TimeMillis() - asked_ms_ > kPlaysMs) {
    sounds_.clear();
    return false;
  }
  sounds_.push_back({std::vector<int16_t>(samples.begin(), samples.end())});
  return true;
}

webrtc::AudioMixer::Source::AudioFrameInfo OwnSounds::GetAudioFrameWithInfo(
    int sample_rate_hz,
    webrtc::AudioFrame* frame) {
  webrtc::MutexLock lock(&mutex_);
  asked_ms_ = webrtc::TimeMillis();
  const size_t count = static_cast<size_t>(sample_rate_hz) / 100;
  frame->UpdateFrame(0, nullptr, count, sample_rate_hz,
                     webrtc::AudioFrame::kNormalSpeech,
                     webrtc::AudioFrame::kVadUnknown, 1);
  if (sounds_.empty()) {
    return AudioFrameInfo::kMuted;
  }
  // The mixer runs at the rate it is asked for above; a slower one leaves
  // samples out, which nobody hears in a chime.
  const size_t step =
      static_cast<size_t>(std::max(1, kRate / std::max(1, sample_rate_hz)));
  int16_t* data = frame->mutable_data();
  for (size_t i = 0; i < count; ++i) {
    int32_t sum = 0;
    for (Sound& sound : sounds_) {
      if (sound.at < sound.samples.size()) {
        sum += sound.samples[sound.at];
        sound.at += step;
      }
    }
    data[i] = static_cast<int16_t>(
        std::clamp<int32_t>(sum, std::numeric_limits<int16_t>::min(),
                            std::numeric_limits<int16_t>::max()));
  }
  sounds_.erase(std::remove_if(sounds_.begin(), sounds_.end(),
                               [](const Sound& sound) {
                                 return sound.at >= sound.samples.size();
                               }),
                sounds_.end());
  return AudioFrameInfo::kNormal;
}

}  // namespace livekit_ffi
