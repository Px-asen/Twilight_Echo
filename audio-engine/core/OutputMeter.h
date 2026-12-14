#pragma once

#include "FixedSpscQueue.h"
#include "../dsp/DspWorkspaceProcessors.h"

#include <algorithm>
#include <chrono>
#include <memory>

namespace twilight::audio {

// One render producer; the graph status reader owns the analyzer. A gap starts
// a fresh integration window, never an average across unrelated audio.
class OutputMeter {
 public:
  void prepare(const AudioFormat& format) {
    format_ = format;
    discontinuity();
  }

  void setEnabled(bool enabled) {
    if (enabled_.exchange(enabled) != enabled) discontinuity();
  }

  void discontinuity() noexcept { epoch_.fetch_add(1, std::memory_order_release); }

  void capture(const float* samples, size_t frames, int channels, size_t clips = 0) noexcept {
    if (!enabled_.load(std::memory_order_acquire) || channels != format_.channelCount ||
        channels < 1 || channels > 8 || format_.sampleRate <= 0) return;
    Packet packet;
    packet.epoch = epoch_.load(std::memory_order_acquire);
    packet.clips = clips;
    while (frames) {
      packet.frames = std::min(frames, packet.samples.size() / channels);
      const size_t count = packet.frames * channels;
      std::copy_n(samples, count, packet.samples.data());
      if (!queue_->push(packet)) {
        discontinuity();
        return;
      }
      samples += count;
      packet.clips = 0;
      frames -= packet.frames;
    }
  }

  std::string readJson() {
    Packet packet;
    bool received = false;
    for (size_t i = 0; i < kCapacity && queue_->pop(packet); ++i) {
      if (packet.epoch != epoch_.load(std::memory_order_acquire)) continue;
      if (packet.epoch != readerEpoch_) {
        DspConfig config;
        config.enabled = config.meterEnabled = true;
        meter_.configure(config);
        meter_.prepare(format_);
        clippedSamples_ = 0;
        readerEpoch_ = packet.epoch;
      }
      clippedSamples_ += packet.clips;
      meter_.process(packet.samples.data(), packet.frames);
      received = true;
    }
    if (readerEpoch_ != epoch_.load(std::memory_order_acquire) || !enabled_.load()) return "null";
    if (received) {
      updatedAt_ = std::chrono::duration_cast<std::chrono::milliseconds>(
          std::chrono::system_clock::now().time_since_epoch()).count();
    }
    return meter_.snapshotJson(updatedAt_, clippedSamples_);
  }

 private:
  struct Packet {
    uint64_t epoch;
    size_t frames;
    size_t clips;
    std::array<float, 1024> samples{};
  };
  static constexpr size_t kCapacity = 512;
  using Queue = FixedSpscQueue<Packet, kCapacity>;
  std::unique_ptr<Queue> queue_ = std::make_unique<Queue>();
  AudioFormat format_;
  std::atomic<bool> enabled_{true};
  std::atomic<uint64_t> epoch_{1};
  uint64_t readerEpoch_ = 0;
  uint64_t updatedAt_ = 0;
  uint64_t clippedSamples_ = 0;
  LoudnessMeterProcessor meter_;
};

}  // namespace twilight::audio
