#pragma once

#include "../core/AudioTypes.h"
#include "UsbPcmPolicy.h"
#include "usb/UsbDirectHost.h"
#include "OutputClock.h"
#include "ClockedRender.h"

#include <cstddef>
#include <functional>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace twilight::audio {

using RenderCallback = std::function<size_t(float* interleaved, size_t frameCount)>;
using TypedRenderCallback = std::function<size_t(PcmBlock& block)>;

enum class OutputBackendEvent {
  DeviceInvalidated,
  RenderError
};

using OutputEventCallback = std::function<void(OutputBackendEvent event, const std::string& message)>;

enum class DopRuntimeFactState {
  Unsupported,
  Candidate,
  Unproven,
  Mismatch,
  Proven
};

struct DopRuntimeFacts {
  DopRuntimeFactState state = DopRuntimeFactState::Unsupported;
  AudioFormat candidateFormat;
  AudioFormat actualFormat;
  bool explicitlyCapable = false;
  std::string reason;
};

enum class NativeDsdRuntimeFactState {
  Unsupported,
  Candidate,
  Unproven,
  Mismatch,
  Proven
};

struct NativeDsdRuntimeFacts {
  NativeDsdRuntimeFactState state = NativeDsdRuntimeFactState::Unsupported;
  int requestedDsdRate = 0;
  int actualDsdRate = 0;
  int channelCount = 0;
  bool explicitlyCapable = false;
  std::vector<int> advertisedSampleRates;
  std::string reason;
};

inline NativeDsdRuntimeFacts unsupportedNativeDsdRuntimeFacts(const std::string& reason) {
  NativeDsdRuntimeFacts facts;
  facts.reason = reason;
  return facts;
}

inline bool hasConcreteAudioFormat(const AudioFormat& format) {
  return format.sampleRate > 0 && format.channelCount > 0 && effectivePcmBitDepth(format) > 0;
}

inline bool isDopCarrierSampleFormat(AudioSampleFormat format) {
  return format == AudioSampleFormat::Int24Interleaved || format == AudioSampleFormat::Int24In32Interleaved;
}

inline bool isDopCarrierFormat(const AudioFormat& format) {
  return format.sampleRate > 0 && format.channelCount > 0 &&
         (format.sampleRate == 176400 || format.sampleRate == 192000 || format.sampleRate == 352800 ||
          format.sampleRate == 384000 || format.sampleRate == 705600 || format.sampleRate == 768000 ||
          format.sampleRate == 1411200 || format.sampleRate == 1536000) &&
         effectivePcmBitDepth(format) == 24 && isDopCarrierSampleFormat(format.sampleFormat);
}

// The engine's interleaved DoP carriers are little-endian, with the marker in the high byte.
inline bool validDopMarkers(const uint8_t* data, size_t frames, size_t channels, size_t sampleBytes,
                            uint8_t& expected) {
  if (!data || frames == 0 || channels == 0 || (sampleBytes != 3 && sampleBytes != 4)) return false;
  if (!expected) expected = data[sampleBytes - 1];
  if (expected != 0x05 && expected != 0xfa) return false;
  for (size_t frame = 0; frame < frames; ++frame) {
    for (size_t channel = 0; channel < channels; ++channel, data += sampleBytes) {
      if (data[sampleBytes - 1] != expected) return false;
    }
    expected ^= 0xff;
  }
  return true;
}

class IOutputBackend {
 public:
  virtual ~IOutputBackend() = default;

  virtual const char* id() const = 0;
  virtual void setUsbPcmPolicy(std::shared_ptr<UsbPcmPolicy>) {}
  virtual void setUsbDirectHost(std::shared_ptr<UsbDirectHost>) {}
  virtual bool open(const std::string& deviceId, const AudioFormat& requestedFormat, std::string* error) = 0;
  virtual bool setOutputConfig(const OutputConfig& config, std::string* error) = 0;
  virtual bool start(RenderCallback callback, OutputEventCallback eventCallback, std::string* error) = 0;
  // Opt-in PCM route. Never substitute the legacy callback or consume media
  // during prefill. Existing backends and their ordinary start() stay usable.
  virtual bool supportsClockedRendering() const { return false; }
  virtual bool startClocked(ClockedRenderCallback, ClockedCommitCallback, OutputEventCallback, std::string* error) {
    if (error) *error = "Clocked rendering is unavailable on this output";
    return false;
  }
  virtual bool startTyped(
      TypedRenderCallback callback,
      RenderCallback fallbackCallback,
      OutputEventCallback eventCallback,
      std::string* error) {
    (void)callback;
    return start(std::move(fallbackCallback), std::move(eventCallback), error);
  }
  virtual void stop() = 0;
  virtual void close() = 0;

  virtual AudioFormat outputFormat() const = 0;
  virtual OutputInfo outputInfo() const = 0;
  // Unsupported backends keep their existing playback contract.
  virtual OutputClockSnapshot outputClock() const { return {}; }
  virtual DopRuntimeFacts dopRuntimeFacts() const = 0;
  virtual NativeDsdRuntimeFacts nativeDsdRuntimeFacts() const = 0;
  virtual std::string deviceName() const = 0;
};

}  // namespace twilight::audio
