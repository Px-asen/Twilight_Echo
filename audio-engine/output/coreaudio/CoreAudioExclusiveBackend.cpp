#include "CoreAudioExclusiveBackend.h"
#include "CoreAudioCommon.h"
#include "CoreAudioRenderUtils.h"

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <utility>
#include <vector>

namespace twilight::audio {
namespace {

AudioFormat audioFormatFromStreamDescription(const CoreAudioStreamBasicDescription& format) {
  AudioFormat out;
  out.sampleRate = format.sampleRate > 0.0 ? static_cast<int>(format.sampleRate + 0.5) : 0;
  out.channelCount = static_cast<int>(std::max<uint32_t>(1, format.channelsPerFrame));
  if ((format.formatFlags & 0x1) != 0 && format.bitsPerChannel == 32) {
    out.sampleFormat = AudioSampleFormat::Float32Interleaved;
  } else if (format.bitsPerChannel <= 16) {
    out.sampleFormat = AudioSampleFormat::Int16Interleaved;
  } else if (format.bitsPerChannel == 24 && format.bytesPerFrame == format.channelsPerFrame * 3) {
    out.sampleFormat = AudioSampleFormat::Int24Interleaved;
  } else if (format.bitsPerChannel == 24) {
    out.sampleFormat = AudioSampleFormat::Int24In32Interleaved;
  } else {
    out.sampleFormat = AudioSampleFormat::Int32Interleaved;
  }
  out.bitDepth = effectivePcmBitDepth(out);
  if (out.bitDepth <= 0) out.bitDepth = static_cast<int>(format.bitsPerChannel > 0 ? format.bitsPerChannel : 32);
  return out;
}

// Only accept the exact native interleaved layouts the typed engine can fill.
bool integerStream(const CoreAudioStreamBasicDescription& stream, const AudioFormat& requested) {
  constexpr uint32_t signedInteger = 4, packed = 8, alignedHigh = 16;
  if (stream.formatID != 0x6c70636d || stream.framesPerPacket != 1 ||
      stream.bytesPerPacket != stream.bytesPerFrame || stream.channelsPerFrame != requested.channelCount ||
      !(std::abs(stream.sampleRate - requested.sampleRate) < 0.5)) return false;
  const auto format = audioFormatFromStreamDescription(stream);
  const bool padded = format.sampleFormat == AudioSampleFormat::Int24In32Interleaved;
  return stream.formatFlags == (signedInteger | (padded ? alignedHigh : packed)) &&
      stream.bitsPerChannel == effectivePcmBitDepth(format) &&
      stream.bytesPerFrame == audioFormatBytesPerFrame(format) &&
      sampleFormatsSameIntegerPayload(requested.sampleFormat, format.sampleFormat) &&
      effectivePcmBitDepth(requested) == effectivePcmBitDepth(format);
}

bool matchesIntegerStream(const CoreAudioStreamBasicDescription& stream,
                          const CoreAudioStreamBasicDescription& expected) {
  return integerStream(stream, audioFormatFromStreamDescription(expected)) &&
      stream.bytesPerFrame == expected.bytesPerFrame;
}

std::string exclusiveReason(
    const AudioFormat& requested,
    const AudioFormat& actual,
    bool hogAcquired,
    bool sampleRateMatched) {
  if (!hogAcquired) return "CoreAudio Hog Mode 获取失败，无法进入独占路径";
  if (!sampleRateMatched) {
    return "CoreAudio 设备不支持请求的采样率 " + std::to_string(requested.sampleRate) +
           "Hz，实际 " + std::to_string(actual.sampleRate) + "Hz";
  }
  if (requested.sampleFormat != actual.sampleFormat ||
      effectivePcmBitDepth(requested) != effectivePcmBitDepth(actual)) {
    return "CoreAudio 独占路径格式转换：请求 " + sampleFormatToString(requested.sampleFormat) + " " +
           std::to_string(effectivePcmBitDepth(requested)) + "bit，实际 " +
           sampleFormatToString(actual.sampleFormat) + " " +
           std::to_string(effectivePcmBitDepth(actual)) + "bit";
  }
  return "CoreAudio 独占输出已就绪";
}

constexpr uint32_t kFallbackCoreAudioBufferFrames = 1024;

uint32_t resolvedCoreAudioBufferFrames(ICoreAudioHost& host, CoreAudioDeviceID deviceId, uint32_t preferredBufferSize) {
  const uint32_t currentFrames = host.currentBufferFrameSize(deviceId);
  if (currentFrames > 0) return currentFrames;
  if (preferredBufferSize > 0) return preferredBufferSize;
  return kFallbackCoreAudioBufferFrames;
}

double bufferLatencyMs(uint32_t frames, int sampleRate) {
  return sampleRate > 0 ? static_cast<double>(frames) * 1000.0 / static_cast<double>(sampleRate) : 0.0;
}

}  // namespace

struct CoreAudioExclusiveBackend::Impl {
  explicit Impl(std::unique_ptr<ICoreAudioHost> host) : host(std::move(host)) {}

  std::unique_ptr<ICoreAudioHost> host;
  mutable std::mutex mutex;
  RenderCallback callback;
  TypedRenderCallback typedCallback;
  OutputEventCallback eventCallback;
  OutputConfig outputConfig;
  AudioFormat outputFormat;
  OutputInfo outputInfo;
  OutputInfo::Diagnostics diagnostics;
  DopRuntimeFacts dopRuntimeFacts;
  std::atomic<DopRuntimeFactState> dopState{DopRuntimeFactState::Unsupported};
  uint8_t expectedMarker = 0;
  CoreAudioStreamBasicDescription integerClient{};
  std::atomic<bool> invalidated{false};

  bool integerRouteMatches() const {
    CoreAudioStreamBasicDescription client{}, output{}, physical{}, virtualStream{};
    return host->audioUnitFormat(unit, true, &client) && matchesIntegerStream(client, integerClient) &&
        host->audioUnitFormat(unit, false, &output) && matchesIntegerStream(output, integerClient) &&
        host->deviceOutputStreamFormat(deviceId, &virtualStream, nullptr) && matchesIntegerStream(virtualStream, integerClient) &&
        host->physicalOutputFormat(deviceId, &physical) && matchesIntegerStream(physical, integerClient) &&
        std::abs(host->getNominalSampleRate(deviceId) - integerClient.sampleRate) < 0.5;
  }

  bool routeFormatMatches() const {
    if (integerClient.sampleRate > 0.0) return integerRouteMatches();
    CoreAudioStreamBasicDescription client{};
    return host->audioUnitFormat(unit, true, &client) && client.formatID == 0x6c70636d &&
        client.formatFlags == (0x1 | 0x8) && client.bitsPerChannel == 32 && client.framesPerPacket == 1 &&
        client.channelsPerFrame == outputFormat.channelCount && client.bytesPerFrame == client.channelsPerFrame * 4 &&
        client.bytesPerPacket == client.bytesPerFrame && std::abs(client.sampleRate - outputFormat.sampleRate) < 0.5 &&
        std::abs(host->getNominalSampleRate(deviceId) - client.sampleRate) < 0.5;
  }

  void recheckRoute() {
    if (invalidated.load()) return;
    if (!host->ownsHogMode(deviceId)) handleDeviceLost("CoreAudio 设备独占已失效");
    else if (!routeFormatMatches()) handleDeviceLost("CoreAudio 设备时钟或输出流格式已改变");
  }
  std::string deviceName = "CoreAudio";
  std::atomic<bool> running{false};
  CoreAudioAudioUnit unit = 0;
  CoreAudioDeviceID deviceId = 0;
  double savedNominalSampleRate = 0.0;
  double requestedDeviceRate = 0.0;
  uint32_t savedBufferFrames = 0;
  bool bufferRequested = false;
  bool hogAcquired = false;
  CoreAudioListenerToken listenerToken = 0;
  std::vector<float> floatScratch;
  bool underrunObserved = false;

  void resetState() {
    outputFormat = {};
    outputInfo = {};
    diagnostics = {};
    dopRuntimeFacts = {};
    dopState = DopRuntimeFactState::Unsupported;
    expectedMarker = 0;
    integerClient = {};
    invalidated = false;
    deviceName = "CoreAudio";
    underrunObserved = false;
  }

  void recordFailure(const char* reasonCode, const std::string& reason, std::string* error = nullptr) {
    diagnostics.lastError = reason;
    std::lock_guard lock(mutex);
    outputInfo.backend = "coreaudio-exclusive";
    outputInfo.actualBackend = "coreaudio-exclusive";
    outputInfo.perfectReasonCode = reasonCode ? reasonCode : "backend_open_failure";
    outputInfo.capabilityReason = reason;
    outputInfo.perfectReason = reason;
    outputInfo.diagnostics = diagnostics;
    if (error) *error = reason;
  }

  bool fail(std::string* error, const std::string& reason) {
    recordFailure("backend_open_failure", reason, error);
    return false;
  }

  void handleDeviceLost(const std::string& message) {
    if (invalidated.exchange(true)) return;
    OutputEventCallback notify;
    {
      std::lock_guard lock(mutex);
      ++diagnostics.deviceLostCount;
      diagnostics.lastError = message;
      outputInfo.diagnostics = diagnostics;
      outputInfo.deviceRecovered = false;
      outputInfo.exclusive = false;
      outputInfo.accessMode = "unavailable";
      outputInfo.supportsOutputPerfect = false;
      outputInfo.perfectReasonCode = "device_invalidated";
      outputInfo.capabilityReason = outputInfo.perfectReason = message;
      notify = eventCallback;
    }
    if (notify) notify(OutputBackendEvent::DeviceInvalidated, message);
  }

  size_t render(uint32_t frameCount, CoreAudioBufferList* ioData) {
    if (!ioData || frameCount == 0) return 0;
    const auto fillOutputSilence = [&]() {
      for (size_t index = 0; index < ioData->bufferCount(); ++index) {
        auto& buffer = ioData->bufferAt(index);
        if (buffer.hasData()) {
          std::memset(buffer.writableData(), 0, buffer.byteSize());
          buffer.dataByteSize = static_cast<uint32_t>(buffer.byteSize());
        }
      }
    };

    const TypedRenderCallback* typedCb = nullptr;
    const RenderCallback* floatCb = nullptr;
    AudioFormat format;
    {
      std::unique_lock lock(mutex, std::try_to_lock);
      if (!lock.owns_lock() || invalidated.load() || !running.load()) {
        fillOutputSilence();
        return 0;
      }
      typedCb = &typedCallback;
      floatCb = &callback;
      format = outputFormat;
    }

    const int channels = std::max(1, format.channelCount);
    const size_t frames = static_cast<size_t>(frameCount);
    const size_t bytesPerFrame = audioFormatBytesPerFrame(format);

    if (format.sampleFormat != AudioSampleFormat::Float32Interleaved &&
        (ioData->bufferCount() != 1 || ioData->bufferAt(0).numberChannels != channels ||
         !ioData->bufferAt(0).hasData() || ioData->bufferAt(0).byteSize() / bytesPerFrame < frames)) {
      if (format.dopEncoded) dopState = DopRuntimeFactState::Mismatch;
      fillOutputSilence();
      return 0;
    }

    if (ioData->bufferCount() == 1 && ioData->bufferAt(0).hasData()) {
      auto& buffer = ioData->bufferAt(0);
      const size_t writableFrames =
          bytesPerFrame > 0 ? std::min(frames, buffer.byteSize() / bytesPerFrame) : static_cast<size_t>(0);
      const size_t writableByteCount = writableFrames * bytesPerFrame;

      size_t rendered = 0;
      if (format.dopEncoded && dopState.load() == DopRuntimeFactState::Mismatch) {
        fillOutputSilence();
        return 0;
      }
      if (*typedCb) {
        rendered = coreaudio::renderTypedCallbackWithTailSilence(buffer.writableData(), writableFrames, format, *typedCb);
      }
      if (format.dopEncoded) {
        if (rendered != frames || !validDopMarkers(buffer.readableData(), frames, channels,
                                                  audioSampleFormatBytes(format.sampleFormat), expectedMarker)) {
          dopState = DopRuntimeFactState::Mismatch;
          fillOutputSilence();
          return 0;
        }
        dopState = DopRuntimeFactState::Proven;
      } else if ((!*typedCb || rendered == 0) && *floatCb) {
        const size_t scratchFrames = std::min(writableFrames, floatScratch.size() / static_cast<size_t>(channels));
        rendered = coreaudio::renderFloatCallbackWithTailSilence(floatScratch.data(), scratchFrames, channels, *floatCb);
        const size_t copiedBytes = scratchFrames * bytesPerFrame;
        coreaudio::packFloatToPcm(floatScratch.data(), scratchFrames, channels, format.sampleFormat, buffer.writableData());
        if (copiedBytes < writableByteCount) {
          std::memset(buffer.writableData() + copiedBytes, 0, writableByteCount - copiedBytes);
        }
      } else if (!*typedCb && !*floatCb) {
        std::memset(buffer.writableData(), 0, writableByteCount);
      }

      if (invalidated.load()) {
        fillOutputSilence();
        return 0;
      }
      if (rendered < frames || writableFrames < frames) {
        std::unique_lock lock(mutex, std::try_to_lock);
        if (lock.owns_lock()) {
          ++diagnostics.sessionUnderrunCount;
          ++diagnostics.lifetimeUnderrunCount;
          ++outputInfo.diagnostics.sessionUnderrunCount;
          ++outputInfo.diagnostics.lifetimeUnderrunCount;
          outputInfo.deviceRecovered = false;
          underrunObserved = true;
        }
      } else if (underrunObserved) {
        std::unique_lock lock(mutex, std::try_to_lock);
        if (lock.owns_lock() && underrunObserved) {
          outputInfo.deviceRecovered = true;
        }
      }
      buffer.dataByteSize = static_cast<uint32_t>(writableByteCount);
      return rendered;
    }

    const size_t scratchFrames = std::min(frames, floatScratch.size() / static_cast<size_t>(channels));
    size_t rendered = 0;
    if (*typedCb) {
      rendered = coreaudio::renderTypedCallbackWithTailSilence(
          reinterpret_cast<uint8_t*>(floatScratch.data()), scratchFrames, format, *typedCb);
    }
    if ((!*typedCb || rendered == 0) && *floatCb) {
      rendered = coreaudio::renderFloatCallbackWithTailSilence(floatScratch.data(), scratchFrames, channels, *floatCb);
    } else if (!*typedCb && !*floatCb) {
      std::fill(floatScratch.begin(), floatScratch.end(), 0.0f);
    }
    if (rendered < frames || scratchFrames < frames) {
      std::unique_lock lock(mutex, std::try_to_lock);
      if (lock.owns_lock()) {
        ++diagnostics.sessionUnderrunCount;
        ++diagnostics.lifetimeUnderrunCount;
        ++outputInfo.diagnostics.sessionUnderrunCount;
        ++outputInfo.diagnostics.lifetimeUnderrunCount;
        outputInfo.deviceRecovered = false;
        underrunObserved = true;
      }
    } else if (underrunObserved) {
      std::unique_lock lock(mutex, std::try_to_lock);
      if (lock.owns_lock() && underrunObserved) {
        outputInfo.deviceRecovered = true;
      }
    }

    if (invalidated.load()) {
      fillOutputSilence();
      return 0;
    }
    coreaudio::scatterFloatOutput(floatScratch.data(), scratchFrames, channels, *ioData);
    return rendered;
  }
};

CoreAudioExclusiveBackend::CoreAudioExclusiveBackend() : CoreAudioExclusiveBackend(createRealCoreAudioHost()) {}

CoreAudioExclusiveBackend::CoreAudioExclusiveBackend(std::unique_ptr<ICoreAudioHost> host)
    : impl_(std::make_unique<Impl>(std::move(host))) {}

CoreAudioExclusiveBackend::~CoreAudioExclusiveBackend() {
  close();
}

const char* CoreAudioExclusiveBackend::id() const {
  return "coreaudio-exclusive";
}

bool CoreAudioExclusiveBackend::open(const std::string& deviceId, const AudioFormat& requestedFormat, std::string* error) {
  close();
  if (!impl_->host) {
    if (error) *error = "当前构建未启用 CoreAudio 独占输出";
    return false;
  }
  if (requestedFormat.sampleRate <= 0 || requestedFormat.channelCount <= 0 ||
      isDsdSampleFormat(requestedFormat.sampleFormat) ||
      (requestedFormat.dopEncoded && !isDopCarrierFormat(requestedFormat))) {
    if (error) *error = "请求的 CoreAudio 独占输出格式无效";
    return false;
  }

  CoreAudioDeviceID selectedDevice = 0;
  if (!impl_->host->findOutputDevice(deviceId, &selectedDevice, error)) return false;
  if (selectedDevice == 0) {
    if (error) *error = "CoreAudio 默认输出设备不可用";
    return false;
  }

  impl_->deviceId = selectedDevice;
  int32_t existingOwnerPid = -1;
  std::string ownerError;
  if (!impl_->host->hogModeOwnerPid(selectedDevice, &existingOwnerPid, &ownerError)) {
    impl_->recordFailure("hog_mode_failed", ownerError.empty() ? "无法读取 CoreAudio Hog Mode 现有拥有者" : ownerError, error);
    impl_->deviceId = 0;
    return false;
  }
  if (existingOwnerPid != -1) {
    const std::string reason = "device already hogged by pid " + std::to_string(existingOwnerPid);
    impl_->recordFailure("hog_mode_failed", reason, error);
    impl_->deviceId = 0;
    return false;
  }
  if (!impl_->host->acquireHogMode(selectedDevice, &existingOwnerPid, error)) {
    impl_->recordFailure("hog_mode_failed", error && !error->empty() ? *error : "无法获取 CoreAudio Hog Mode", error);
    impl_->deviceId = 0;
    return false;
  }
  impl_->hogAcquired = true;
  impl_->savedNominalSampleRate = impl_->host->getNominalSampleRate(selectedDevice);
  impl_->savedBufferFrames = impl_->host->currentBufferFrameSize(selectedDevice);

  bool sampleRateMatched = std::abs(impl_->savedNominalSampleRate - requestedFormat.sampleRate) < 0.5;
  if (!sampleRateMatched && impl_->savedNominalSampleRate > 0.0 &&
      impl_->host->supportsNominalSampleRate(selectedDevice, requestedFormat.sampleRate) &&
      impl_->host->ownsHogMode(selectedDevice)) {
    // Even a timed-out HAL write may take effect before close(). Check the actual rate then.
    impl_->requestedDeviceRate = requestedFormat.sampleRate;
    sampleRateMatched = impl_->host->setNominalSampleRate(selectedDevice, impl_->requestedDeviceRate, nullptr);
  }

  CoreAudioStreamBasicDescription deviceFormat{};
  std::string formatError;
  if (!impl_->host->deviceOutputStreamFormat(selectedDevice, &deviceFormat, &formatError)) {
    releaseResources();
    return impl_->fail(error, formatError.empty() ? "无法读取 CoreAudio 设备流格式" : formatError);
  }

  const int deviceChannels = impl_->host->outputChannelCount(selectedDevice);
  const int channels = deviceChannels > 0 ? std::min(requestedFormat.channelCount, deviceChannels)
                                          : requestedFormat.channelCount;
  AudioFormat actualFormat = audioFormatFromStreamDescription(deviceFormat);
  if (actualFormat.sampleRate <= 0) actualFormat.sampleRate = sampleRateMatched ? requestedFormat.sampleRate : static_cast<int>(impl_->savedNominalSampleRate + 0.5);
  if (actualFormat.channelCount <= 0) actualFormat.channelCount = channels;

  const double confirmedRate = impl_->host->getNominalSampleRate(selectedDevice);
  if (confirmedRate > 0.0) actualFormat.sampleRate = static_cast<int>(confirmedRate + 0.5);
  sampleRateMatched = std::abs(confirmedRate - requestedFormat.sampleRate) < 0.5;

  CoreAudioStreamBasicDescription inputFormat{};
  inputFormat.sampleRate = static_cast<double>(actualFormat.sampleRate);
  inputFormat.formatID = 0x6c70636d;
  inputFormat.formatFlags = 0x1 | 0x8; // native packed float
  inputFormat.framesPerPacket = 1;
  inputFormat.channelsPerFrame = static_cast<uint32_t>(channels);
  inputFormat.bitsPerChannel = 32;
  inputFormat.bytesPerPacket = static_cast<uint32_t>(channels * sizeof(float));
  inputFormat.bytesPerFrame = static_cast<uint32_t>(channels * sizeof(float));

  if (!impl_->host->newAudioUnit(&impl_->unit, error)) {
    releaseResources();
    return false;
  }
  if (!impl_->host->enableIOBus(impl_->unit, false, true, error) ||
      !impl_->host->enableIOBus(impl_->unit, true, false, error) ||
      !impl_->host->bindDevice(impl_->unit, selectedDevice, error)) {
    releaseResources();
    return false;
  }
  const auto preferred = impl_->outputConfig.preferredBufferSize;
  if (preferred > 0 && impl_->savedBufferFrames > 0 &&
      preferred != impl_->host->currentBufferFrameSize(selectedDevice) && impl_->host->ownsHogMode(selectedDevice)) {
    impl_->bufferRequested = impl_->host->applyBufferSize(selectedDevice, preferred, nullptr);
  }

  CoreAudioStreamBasicDescription physical{};
  const auto floatClient = inputFormat;
  const bool integer = sampleRateMatched && channels == requestedFormat.channelCount &&
      integerStream(deviceFormat, requestedFormat) &&
      impl_->host->physicalOutputFormat(selectedDevice, &physical) && matchesIntegerStream(physical, deviceFormat) &&
      impl_->host->setStreamFormat(impl_->unit, true, deviceFormat, nullptr);
  if (integer) {
    inputFormat = deviceFormat;
    impl_->integerClient = deviceFormat;
  } else if (requestedFormat.dopEncoded) {
    releaseResources();
    return impl_->fail(error, "DoP carrier mismatch: CoreAudio requires a matching signed 24-bit hardware stream");
  } else if (!impl_->host->setStreamFormat(impl_->unit, true, inputFormat, error)) {
    releaseResources();
    return false;
  }
  if (!impl_->host->setRenderCallback(
          impl_->unit,
          [this](uint32_t frameCount, CoreAudioBufferList& ioData) {
            return impl_->render(frameCount, &ioData);
          },
          error)) {
    releaseResources();
    return false;
  }
  if (!impl_->host->audioUnitInitialize(impl_->unit, error)) {
    releaseResources();
    return false;
  }

  if (!impl_->host->ownsHogMode(selectedDevice)) {
    releaseResources();
    impl_->recordFailure("hog_mode_failed", "CoreAudio 设备独占已失效", error);
    return false;
  }

  if (integer && !impl_->integerRouteMatches()) {
    if (requestedFormat.dopEncoded) {
      releaseResources();
      return impl_->fail(error, "CoreAudio 整数输出格式在初始化后发生变化");
    }
    impl_->host->audioUnitUninitialize(impl_->unit);
    impl_->integerClient = {};
    inputFormat = floatClient;
    if (!impl_->host->setStreamFormat(impl_->unit, true, inputFormat, error) ||
        !impl_->host->audioUnitInitialize(impl_->unit, error)) {
      releaseResources();
      return false;
    }
  }
  actualFormat = audioFormatFromStreamDescription(inputFormat);
  actualFormat.dopEncoded = requestedFormat.dopEncoded;
  const bool formatMatched = sampleRateMatched &&
                             effectivePcmBitDepth(requestedFormat) == effectivePcmBitDepth(actualFormat) &&
                             requestedFormat.channelCount == actualFormat.channelCount &&
                             (requestedFormat.sampleFormat == actualFormat.sampleFormat ||
                              sampleFormatsSameIntegerPayload(
                                  requestedFormat.sampleFormat,
                                  actualFormat.sampleFormat));
  const AudioFormat deviceClientFormat = audioFormatFromStreamDescription(deviceFormat);
  const bool supportsPerfect = impl_->hogAcquired && sampleRateMatched &&
      deviceClientFormat.sampleRate == actualFormat.sampleRate &&
      deviceClientFormat.channelCount == actualFormat.channelCount &&
      deviceClientFormat.sampleFormat == actualFormat.sampleFormat &&
      effectivePcmBitDepth(deviceClientFormat) == effectivePcmBitDepth(actualFormat);

  const uint32_t bufferFrames =
      resolvedCoreAudioBufferFrames(*impl_->host, selectedDevice, impl_->outputConfig.preferredBufferSize);
  impl_->outputFormat = actualFormat;
  if (impl_->outputFormat.sampleRate <= 0) impl_->outputFormat.sampleRate = requestedFormat.sampleRate;
  impl_->outputFormat.channelCount = channels;
  if (impl_->outputFormat.bitDepth <= 0) impl_->outputFormat.bitDepth = effectivePcmBitDepth(impl_->outputFormat);
  if (impl_->outputFormat.bitDepth <= 0) impl_->outputFormat.bitDepth = 32;
  impl_->floatScratch.resize(static_cast<size_t>(bufferFrames) * static_cast<size_t>(std::max(1, channels)));
  impl_->deviceName = impl_->host->deviceName(selectedDevice);
  if (impl_->deviceName.empty()) impl_->deviceName = "CoreAudio Exclusive Output";

  impl_->outputInfo = {};
  impl_->outputInfo.exclusive = true;
  impl_->outputInfo.accessMode = "exclusive";
  impl_->outputInfo.supportsOutputPerfect = supportsPerfect;
  impl_->outputInfo.sourceExact = false;
  impl_->outputInfo.outputPerfect = false;
  impl_->outputInfo.pcmPassthrough = false;
  impl_->outputInfo.resampled = !formatMatched;
  impl_->outputInfo.outputSampleRate = impl_->outputFormat.sampleRate;
  impl_->outputInfo.outputBitDepth = impl_->outputFormat.bitDepth;
  impl_->outputInfo.outputChannels = impl_->outputFormat.channelCount;
  impl_->outputInfo.backend = "coreaudio-exclusive";
  impl_->outputInfo.actualBackend = "coreaudio-exclusive";
  impl_->outputInfo.devicePathKind = "hal";
  impl_->outputInfo.deviceName = impl_->deviceName;
  impl_->outputInfo.actualDeviceName = impl_->deviceName;
  std::string actualDeviceId = impl_->host->deviceUid(selectedDevice);
  if (actualDeviceId.empty() && !deviceId.empty() && deviceId != "auto" && deviceId != "default") {
    actualDeviceId = deviceId;
  }
  impl_->outputInfo.actualDeviceId = actualDeviceId;
  impl_->outputInfo.actualOutputFormat = sampleFormatToString(impl_->outputFormat.sampleFormat);
  impl_->outputInfo.actualSampleRate = impl_->outputFormat.sampleRate;
  impl_->outputInfo.actualBitDepth = impl_->outputFormat.bitDepth;
  impl_->outputInfo.actualChannels = impl_->outputFormat.channelCount;
  impl_->outputInfo.bufferSizeFrames = bufferFrames;
  impl_->outputInfo.latencyFrames = bufferFrames;
  impl_->outputInfo.latencyInfo.bufferLatencyMs = bufferLatencyMs(bufferFrames, impl_->outputFormat.sampleRate);
  const uint32_t outputLatencyFrames = impl_->host->estimatedOutputLatencyFrames(selectedDevice);
  const double outputLatencyMsValue = bufferLatencyMs(outputLatencyFrames, impl_->outputFormat.sampleRate);
  impl_->outputInfo.latencyInfo.outputLatencyMs = outputLatencyMsValue;
  impl_->outputInfo.latencyInfo.totalLatencyMs =
      impl_->outputInfo.latencyInfo.bufferLatencyMs + impl_->outputInfo.latencyInfo.outputLatencyMs;
  impl_->outputInfo.latencyMs = impl_->outputInfo.latencyInfo.totalLatencyMs;
  impl_->outputInfo.channelRoutingMode = channelRoutingModeToString(impl_->outputConfig.routingMode);
  impl_->outputInfo.diagnostics = impl_->diagnostics;

  if (supportsPerfect && formatMatched) {
    impl_->outputInfo.perfectReasonCode.clear();
    impl_->outputInfo.perfectReason.clear();
    impl_->outputInfo.capabilityReason = "CoreAudio 独占输出 (Hog Mode) 已就绪";
  } else if (!impl_->hogAcquired) {
    impl_->outputInfo.perfectReasonCode = "hog_mode_failed";
    impl_->outputInfo.perfectReason = exclusiveReason(requestedFormat, impl_->outputFormat, false, sampleRateMatched);
    impl_->outputInfo.capabilityReason = impl_->outputInfo.perfectReason;
  } else if (!sampleRateMatched) {
    impl_->outputInfo.perfectReasonCode = "sample_rate_unsupported";
    impl_->outputInfo.perfectReason = exclusiveReason(requestedFormat, impl_->outputFormat, true, false);
    impl_->outputInfo.capabilityReason = impl_->outputInfo.perfectReason;
  } else {
    impl_->outputInfo.perfectReasonCode = "pcm_converted";
    impl_->outputInfo.perfectReason = !supportsPerfect
        ? "CoreAudio Hog Mode 已取得；AudioUnit float32 与设备格式之间存在转换"
        : exclusiveReason(requestedFormat, impl_->outputFormat, true, true);
    impl_->outputInfo.capabilityReason = impl_->outputInfo.perfectReason;
  }

  if (requestedFormat.dopEncoded) {
    impl_->dopState = DopRuntimeFactState::Candidate;
    impl_->dopRuntimeFacts.candidateFormat = requestedFormat;
    impl_->dopRuntimeFacts.actualFormat = impl_->outputFormat;
    impl_->dopRuntimeFacts.explicitlyCapable = true;
  }
  impl_->listenerToken = impl_->host->addDeviceLostListener(
      selectedDevice, [this](const std::string& message) { impl_->handleDeviceLost(message); }, error,
      {impl_->unit, impl_->integerClient.sampleRate > 0.0, [this] { impl_->recheckRoute(); }});
  if (!impl_->listenerToken) {
    close();
    return false;
  }
  impl_->recheckRoute();
  if (impl_->invalidated.load()) {
    releaseResources();
    if (error) *error = impl_->diagnostics.lastError;
    return false;
  }
  return true;
}

void CoreAudioExclusiveBackend::releaseResources() {
  if (!impl_->host) {
    impl_->running = false;
    return;
  }
  if (impl_->listenerToken != 0) {
    impl_->host->removeDeviceLostListener(impl_->deviceId, impl_->listenerToken);
    impl_->listenerToken = 0;
  }
  stop();
  if (impl_->unit) {
    impl_->host->audioUnitUninitialize(impl_->unit);
    impl_->host->disposeAudioUnit(impl_->unit);
    impl_->unit = 0;
  }
  if (impl_->hogAcquired && impl_->deviceId != 0 && impl_->host->ownsHogMode(impl_->deviceId)) {
    const bool rateChanged = impl_->requestedDeviceRate > 0.0 &&
        std::abs(impl_->host->getNominalSampleRate(impl_->deviceId) - impl_->requestedDeviceRate) < 0.5;
    if (rateChanged) {
      impl_->host->setNominalSampleRate(impl_->deviceId, impl_->savedNominalSampleRate, nullptr);
    }
    // A clock change may also change the supported frame sizes. Restore the clock first.
    if ((rateChanged || impl_->bufferRequested) && impl_->savedBufferFrames > 0 &&
        impl_->host->ownsHogMode(impl_->deviceId)) {
      const auto current = impl_->host->currentBufferFrameSize(impl_->deviceId);
      if (current > 0 && current != impl_->savedBufferFrames) {
        impl_->host->applyBufferSize(impl_->deviceId, impl_->savedBufferFrames, nullptr);
      }
    }
    impl_->host->releaseHogMode(impl_->deviceId);
  }
  impl_->hogAcquired = false;
  impl_->deviceId = 0;
  impl_->savedNominalSampleRate = 0.0;
  impl_->requestedDeviceRate = 0.0;
  impl_->savedBufferFrames = 0;
  impl_->bufferRequested = false;
  std::lock_guard lock(impl_->mutex);
  impl_->callback = nullptr;
  impl_->typedCallback = nullptr;
  impl_->eventCallback = nullptr;
  impl_->floatScratch.clear();
  impl_->underrunObserved = false;
}

bool CoreAudioExclusiveBackend::setOutputConfig(const OutputConfig& config, std::string* error) {
  (void)error;
  std::lock_guard lock(impl_->mutex);
  impl_->outputConfig = config;
  impl_->outputInfo.channelRoutingMode = channelRoutingModeToString(impl_->outputConfig.routingMode);
  return true;
}

bool CoreAudioExclusiveBackend::start(RenderCallback callback, OutputEventCallback eventCallback, std::string* error) {
  return startTyped(nullptr, std::move(callback), std::move(eventCallback), error);
}

bool CoreAudioExclusiveBackend::startTyped(
    TypedRenderCallback callback,
    RenderCallback fallbackCallback,
    OutputEventCallback eventCallback,
    std::string* error) {
  if (!impl_->unit) {
    if (error) *error = "CoreAudio 独占后端尚未打开";
    return false;
  }
  if (impl_->running.exchange(true)) {
    if (error) *error = "CoreAudio 独占后端已经在运行";
    return false;
  }
  if (impl_->outputFormat.dopEncoded && !callback) {
    impl_->running = false;
    close();
    if (error) *error = "CoreAudio DoP requires a typed render callback";
    return false;
  }
  if (impl_->invalidated.load() || !impl_->routeFormatMatches()) {
    impl_->running = false;
    close();
    if (error) *error = "CoreAudio 设备或输出流格式在启动前发生变化";
    return false;
  }
  if (impl_->outputFormat.dopEncoded) {
    impl_->expectedMarker = 0;
    impl_->dopState = DopRuntimeFactState::Candidate;
  }
  {
    std::lock_guard lock(impl_->mutex);
    impl_->typedCallback = std::move(callback);
    impl_->callback = std::move(fallbackCallback);
    impl_->eventCallback = std::move(eventCallback);
  }
  const bool stillOwned = impl_->host->ownsHogMode(impl_->deviceId);
  if (!stillOwned || impl_->invalidated.load() || !impl_->host->audioUnitStart(impl_->unit, error)) {
    impl_->running = false;
    close();
    if (!stillOwned) impl_->recordFailure("hog_mode_failed", "CoreAudio 设备独占已失效", error);
    else if (error && error->empty()) *error = "CoreAudio 输出在启动时失效";
    return false;
  }
  if (impl_->invalidated.load()) {
    close();
    if (error) *error = "CoreAudio 独占输出设备在启动时失效";
    return false;
  }
  return true;
}

void CoreAudioExclusiveBackend::stop() {
  const bool wasRunning = impl_->running.exchange(false);
  if (wasRunning && impl_->unit) impl_->host->audioUnitStop(impl_->unit);
}

void CoreAudioExclusiveBackend::close() {
  releaseResources();
  impl_->resetState();
}

AudioFormat CoreAudioExclusiveBackend::outputFormat() const {
  std::lock_guard lock(impl_->mutex);
  return impl_->outputFormat;
}

OutputInfo CoreAudioExclusiveBackend::outputInfo() const {
  std::lock_guard lock(impl_->mutex);
  OutputInfo info = impl_->outputInfo;
  if (impl_->outputFormat.dopEncoded) info.supportsOutputPerfect = impl_->dopState.load() == DopRuntimeFactState::Proven;
  if (impl_->invalidated.load()) {
    info.supportsOutputPerfect = false;
    info.deviceRecovered = false;
    info.exclusive = false;
  }
  if (info.diagnostics.lastError.empty() && info.diagnostics.sessionUnderrunCount > 0) {
    info.diagnostics.lastError = "CoreAudio IOProc underrun";
  }
  synchronizeOutputConversionInfo(info);
  return info;
}

DopRuntimeFacts CoreAudioExclusiveBackend::dopRuntimeFacts() const {
  std::lock_guard lock(impl_->mutex);
  auto facts = impl_->dopRuntimeFacts;
  if (impl_->outputFormat.dopEncoded) {
    facts.state = impl_->dopState.load();
    if (facts.state == DopRuntimeFactState::Candidate) facts.reason = "CoreAudio awaiting first DoP buffer";
    if (facts.state == DopRuntimeFactState::Mismatch) facts.reason = "CoreAudio DoP marker or buffer mismatch";
    if (impl_->invalidated.load()) {
      facts.state = DopRuntimeFactState::Mismatch;
      facts.reason = impl_->diagnostics.lastError;
      facts.explicitlyCapable = false;
    }
  }
  return facts;
}

NativeDsdRuntimeFacts CoreAudioExclusiveBackend::nativeDsdRuntimeFacts() const {
  return unsupportedNativeDsdRuntimeFacts("CoreAudio has no native DSD path");
}

std::string CoreAudioExclusiveBackend::deviceName() const {
  std::lock_guard lock(impl_->mutex);
  return impl_->deviceName;
}

bool coreAudioExclusiveBackendAvailable() {
#if defined(__APPLE__) && defined(TAE_ENABLE_COREAUDIO)
  return true;
#else
  return false;
#endif
}

}  // namespace twilight::audio
