#include "../output/coreaudio/CoreAudioBackend.h"
#include "../output/coreaudio/CoreAudioExclusiveBackend.h"
#include "../output/coreaudio/CoreAudioRenderUtils.h"
#include "../output/coreaudio/MockCoreAudioHost.h"

#ifdef NDEBUG
#undef NDEBUG
#endif
#include <cassert>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <memory>
#include <sstream>
#include <string>
#include <vector>
#include <cmath>

using namespace twilight::audio;

namespace {

AudioFormat sourceFormat(
    int sampleRate = 48000,
    int bitDepth = 32,
    int channels = 2,
    AudioSampleFormat sampleFormat = AudioSampleFormat::Float32Interleaved) {
  AudioFormat format;
  format.sampleRate = sampleRate;
  format.bitDepth = bitDepth;
  format.channelCount = channels;
  format.sampleFormat = sampleFormat;
  return format;
}

std::unique_ptr<MockCoreAudioHost> makeHost(double nominalRate = 48000.0) {
  auto host = std::make_unique<MockCoreAudioHost>();
  MockCoreAudioHost::Device device;
  device.id = 42;
  device.name = "Mock CoreAudio DAC";
  device.channelCount = 2;
  device.nominalSampleRate = nominalRate;
  device.availableSampleRates = {44100.0, 48000.0, 96000.0};
  host->devices.push_back(device);
  return host;
}

std::string readTextFile(const std::filesystem::path& path) {
  std::ifstream in(path, std::ios::binary);
  std::ostringstream buffer;
  buffer << in.rdbuf();
  return buffer.str();
}

std::string extractFunctionBody(const std::string& source, const std::string& signature) {
  const size_t signaturePos = source.find(signature);
  assert(signaturePos != std::string::npos);
  const size_t bodyStart = source.find('{', signaturePos);
  assert(bodyStart != std::string::npos);
  int depth = 0;
  for (size_t i = bodyStart; i < source.size(); ++i) {
    if (source[i] == '{') {
      ++depth;
    } else if (source[i] == '}') {
      --depth;
      if (depth == 0) return source.substr(bodyStart, i - bodyStart + 1);
    }
  }
  assert(false);
  return {};
}

void testCoreAudioRenderCallbacksDoNotResizeScratchBuffers() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path coreAudioPath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "CoreAudioBackend.cpp";
  const std::filesystem::path exclusivePath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "CoreAudioExclusiveBackend.cpp";

  const std::string sharedRender = extractFunctionBody(
      readTextFile(coreAudioPath),
      "size_t render(uint32_t frameCount, CoreAudioBufferList* ioData)");
  const std::string exclusiveRender = extractFunctionBody(
      readTextFile(exclusivePath),
      "size_t render(uint32_t frameCount, CoreAudioBufferList* ioData)");

  assert(sharedRender.find(".resize(") == std::string::npos);
  assert(exclusiveRender.find(".resize(") == std::string::npos);
}

void testCoreAudioRenderCallbacksDoNotBlockOnBackendMutex() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path coreAudioPath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "CoreAudioBackend.cpp";
  const std::filesystem::path exclusivePath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "CoreAudioExclusiveBackend.cpp";

  const std::string sharedRender = extractFunctionBody(
      readTextFile(coreAudioPath),
      "size_t render(uint32_t frameCount, CoreAudioBufferList* ioData)");
  const std::string exclusiveRender = extractFunctionBody(
      readTextFile(exclusivePath),
      "size_t render(uint32_t frameCount, CoreAudioBufferList* ioData)");

  assert(sharedRender.find("mutex") != std::string::npos);
  assert(exclusiveRender.find("mutex") != std::string::npos);
  assert(sharedRender.find("std::lock_guard lock(mutex)") == std::string::npos);
  assert(exclusiveRender.find("std::lock_guard lock(mutex)") == std::string::npos);
}

void testCoreAudioRenderCallbacksDoNotCopyStringDiagnostics() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path coreAudioPath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "CoreAudioBackend.cpp";
  const std::filesystem::path exclusivePath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "CoreAudioExclusiveBackend.cpp";

  const std::string sharedRender = extractFunctionBody(
      readTextFile(coreAudioPath),
      "size_t render(uint32_t frameCount, CoreAudioBufferList* ioData)");
  const std::string exclusiveRender = extractFunctionBody(
      readTextFile(exclusivePath),
      "size_t render(uint32_t frameCount, CoreAudioBufferList* ioData)");

  assert(sharedRender.find("lastError =") == std::string::npos);
  assert(exclusiveRender.find("lastError =") == std::string::npos);
  assert(sharedRender.find("outputInfo.diagnostics =") == std::string::npos);
  assert(exclusiveRender.find("outputInfo.diagnostics =") == std::string::npos);
}

void testRealCoreAudioHostAudioUnitCallbackUsesNonOwningBuffers() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "RealCoreAudioHost.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string setCallbackBody =
      extractFunctionBody(source, "bool RealCoreAudioHost::setRenderCallback(CoreAudioAudioUnit unit, CoreAudioRenderCallback callback, std::string* error)");

  assert(setCallbackBody.find("toHostBufferList(ioData)") == std::string::npos);
  assert(setCallbackBody.find("copyToNative(ioData, hostList)") == std::string::npos);
  assert(source.find("buffer.data.assign") == std::string::npos);
  assert(source.find("out.buffers.resize") == std::string::npos);
}

void testRealCoreAudioHostInstallsNativeDeviceLostListeners() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath =
      testFilePath.parent_path().parent_path() / "output" / "coreaudio" / "RealCoreAudioHost.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string addListenerBody =
      extractFunctionBody(source, "CoreAudioListenerToken RealCoreAudioHost::addDeviceLostListener(");
  const std::string removeListenerBody =
      extractFunctionBody(source, "void RealCoreAudioHost::removeDeviceLostListener(");

  assert(addListenerBody.find("(void)callback") == std::string::npos);
  assert(addListenerBody.find("AudioObjectAddPropertyListener") != std::string::npos);
  assert(addListenerBody.find("deviceAlivePropertyAddress()") != std::string::npos);
  assert(addListenerBody.find("hardwareDevicesPropertyAddress()") != std::string::npos);
  assert(source.find("kAudioDevicePropertyDeviceIsAlive") != std::string::npos);
  assert(source.find("kAudioHardwarePropertyDevices") != std::string::npos);
  assert(addListenerBody.find("coreAudioDeviceLostListenerProc") != std::string::npos);
  assert(removeListenerBody.find("AudioObjectRemovePropertyListener") != std::string::npos);
  assert(addListenerBody.find("hogModeAddress()") != std::string::npos);
  assert(addListenerBody.find("kAudioDevicePropertyNominalSampleRate") != std::string::npos);
  assert(addListenerBody.find("kAudioStreamPropertyPhysicalFormat") != std::string::npos);
  assert(addListenerBody.find("kAudioStreamPropertyVirtualFormat") != std::string::npos);
  assert(addListenerBody.find("AudioUnitAddPropertyListener") != std::string::npos);
  assert(removeListenerBody.find("AudioUnitRemovePropertyListenerWithUserData") != std::string::npos);
}

void testCoreAudioHogPrecheckRejectsOwnedDevice() {
  auto host = makeHost();
  auto* rawHost = host.get();
  rawHost->existingHogOwnerPid = 1234;
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(!backend.open("auto", sourceFormat(), &error));
  assert(backend.outputInfo().perfectReasonCode == "hog_mode_failed");
  assert(backend.outputInfo().capabilityReason.find("already hogged by pid 1234") != std::string::npos);
  assert(error.find("already hogged by pid 1234") != std::string::npos);
  assert(rawHost->hogModeOwnerPidCalls == 1);
  assert(rawHost->acquireHogModeCalls == 0);
}

void testCoreAudioHogAcquireRelease() {
  auto host = makeHost();
  auto* rawHost = host.get();
  rawHost->existingHogOwnerPid = -1;
  rawHost->devices[0].uid = "AppleUSBAudioEngine:Clarinet:1";
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.outputInfo().actualDeviceId == "AppleUSBAudioEngine:Clarinet:1");
  assert(rawHost->hogModeOwnerPidCalls == 1);
  assert(rawHost->acquireHogModeCalls == 1);
  assert(rawHost->releaseHogModeCalls == 0);
  backend.close();
  assert(rawHost->releaseHogModeCalls == 1);
  assert(rawHost->setNominalSampleRateCalls == 0);
  assert(rawHost->applyBufferSizeCalls == 0);
}

void testCoreAudioSharedDoesNotReconfigureOtherClients() {
  auto host = makeHost(44100);
  auto* raw = host.get();
  CoreAudioBackend backend(std::move(host));
  OutputConfig config;
  config.preferredBufferSize = 128;
  std::string error;
  assert(backend.setOutputConfig(config, &error));
  assert(backend.open("auto", sourceFormat(96000), &error));
  assert(backend.outputInfo().actualSampleRate == 44100);
  assert(backend.outputInfo().bufferSizeFrames == 512);
  assert(backend.outputInfo().resampled);
  backend.close();
  assert(raw->setNominalSampleRateCalls == 0 && raw->applyBufferSizeCalls == 0);
}

void testCoreAudioExclusiveRestoresOnlyOwnedSettings() {
  for (const std::string scenario : {"close", "init", "start", "startTyped", "lost", "owner", "rateRejected"}) {
    auto host = makeHost(44100);
    auto* raw = host.get();
    raw->failAudioUnitInitialize = scenario == "init";
    raw->failAudioUnitStart = scenario == "start" || scenario == "startTyped";
    raw->failNominalRateSet = scenario == "rateRejected";
    CoreAudioExclusiveBackend backend(std::move(host));
    OutputConfig config;
    config.preferredBufferSize = 128;
    std::string error;
    assert(backend.setOutputConfig(config, &error));
    assert(backend.open("auto", sourceFormat(96000), &error) == (scenario != "init"));
    if (scenario != "init") {
      assert(backend.outputInfo().actualSampleRate == (raw->failNominalRateSet ? 44100 : 96000));
      assert(backend.outputInfo().bufferSizeFrames == 128);
    }
    if (scenario == "owner" || scenario == "lost") {
      if (scenario == "owner") raw->existingHogOwnerPid = 4567;
      else raw->devices.clear();
      assert(!backend.start(nullptr, nullptr, &error));
      assert(raw->audioUnitStartCalls == 0);
      backend.close();
      assert(raw->releaseHogModeCalls == 0);
      assert(raw->setNominalSampleRateCalls == 1 && raw->applyBufferSizeCalls == 1);
      continue;
    }
    if (scenario == "start") assert(!backend.start(nullptr, nullptr, &error));
    if (scenario == "startTyped") assert(!backend.startTyped(nullptr, nullptr, nullptr, &error));
    if (scenario == "close" || scenario == "rateRejected") backend.close();
    assert(raw->devices.front().nominalSampleRate == 44100);
    assert(raw->devices.front().bufferFrameSize == 512);
    assert(raw->setNominalSampleRateCalls == (raw->failNominalRateSet ? 1 : 2));
    assert(raw->applyBufferSizeCalls == 2);
    assert(raw->callLog.back() == "releaseHogMode:42");
    backend.close();
    assert(raw->releaseHogModeCalls == 1);
  }
}

void testCoreAudioSharedCloseStopsAudioUnitBeforeDispose() {
  auto host = makeHost();
  auto* rawHost = host.get();
  rawHost->devices[0].uid = "BuiltInSpeakerDevice";
  CoreAudioBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.outputInfo().actualDeviceId == "BuiltInSpeakerDevice");
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  backend.close();

  assert(rawHost->audioUnitStopCalls == 1);
  const auto findCall = [&](const std::string& prefix) {
    for (size_t index = 0; index < rawHost->callLog.size(); ++index) {
      if (rawHost->callLog[index].find(prefix) == 0) return index;
    }
    return rawHost->callLog.size();
  };
  const size_t stopIndex = findCall("audioUnitStop:");
  const size_t uninitializeIndex = findCall("audioUnitUninitialize:");
  const size_t disposeIndex = findCall("disposeAudioUnit:");
  assert(stopIndex < uninitializeIndex);
  assert(stopIndex < disposeIndex);
}

void testCoreAudioSharedDeviceLostCloseStopsBeforeDispose() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  rawHost->triggerDeviceLost("mock device lost");
  backend.close();

  const auto findCall = [&](const std::string& prefix) {
    for (size_t index = 0; index < rawHost->callLog.size(); ++index) {
      if (rawHost->callLog[index].find(prefix) == 0) return index;
    }
    return rawHost->callLog.size();
  };
  const size_t stopIndex = findCall("audioUnitStop:");
  const size_t uninitializeIndex = findCall("audioUnitUninitialize:");
  const size_t disposeIndex = findCall("disposeAudioUnit:");
  assert(rawHost->audioUnitStopCalls == 1);
  assert(stopIndex < uninitializeIndex);
  assert(stopIndex < disposeIndex);
}

void testCoreAudioSharedRejectsRepeatedStart() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  error.clear();
  assert(!backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  assert(!error.empty());
  assert(rawHost->audioUnitStartCalls == 1);
  backend.stop();
  assert(rawHost->audioUnitStopCalls == 1);
}

template <class Backend>
void testLostDeviceCannotStart() {
  for (const std::string stage : {"register", "before", "during"}) {
    auto host = makeHost();
    auto* raw = host.get();
    raw->deviceLostOnRegistration = stage == "register";
    raw->deviceLostOnStart = stage == "during";
    Backend backend(std::move(host));
    std::string error;
    assert(backend.open("auto", sourceFormat(), &error) == (stage != "register"));
    if (stage == "before") raw->triggerDeviceLost();
    if (stage != "register") assert(!backend.start(nullptr, nullptr, &error));
    assert(!error.empty());
    backend.close();
    assert(raw->audioUnitStartCalls == (stage == "during" ? 1 : 0));
    assert(raw->audioUnitStopCalls == raw->audioUnitStartCalls);
    assert(raw->removeDeviceLostListenerCalls == 1 && raw->disposeAudioUnitCalls == 1);
    assert(raw->releaseHogModeCalls == raw->acquireHogModeCalls);
  }
}

void testSharedDeviceLossSilencesPendingAndFutureBuffers() {
  for (int planes : {1, 2}) {
    auto host = makeHost();
    auto* raw = host.get();
    CoreAudioBackend backend(std::move(host));
    std::string error;
    assert(backend.open("auto", sourceFormat(), &error));
    assert(raw->clientFormat.formatFlags == 9);
    int renders = 0, events = 0;
    assert(backend.start([&](float* out, size_t frames) {
      ++renders;
      std::fill_n(out, frames * 2, 0.75f);
      raw->triggerDeviceLost("disconnected");
      return frames;
    }, [&](OutputBackendEvent event, const std::string& reason) {
      ++events;
      assert(event == OutputBackendEvent::DeviceInvalidated && reason == "disconnected");
      assert(backend.outputInfo().accessMode == "unavailable");
    }, &error));
    CoreAudioBufferList list;
    list.buffers.resize(planes);
    for (int iteration = 0; iteration < 2; ++iteration) {
      for (auto& plane : list.buffers) {
        plane.numberChannels = 2 / planes;
        plane.data.assign(plane.numberChannels * 32 * sizeof(float), 0xff);
      }
      assert(raw->renderCallback(32, list) == 0);
      for (auto& plane : list.buffers) {
        for (auto byte : plane.data) assert(byte == 0);
      }
      raw->triggerDeviceLost("duplicate");
    }
    const auto info = backend.outputInfo();
    assert(events == 1 && renders == 1 && !info.deviceRecovered);
    assert(info.diagnostics.deviceLostCount == 1 && info.diagnostics.lastError == "disconnected");
    assert(info.diagnostics.sessionUnderrunCount == 0);
    assert(backend.open("auto", sourceFormat(), &error));
    assert(backend.start([](float*, size_t n) { return n; }, nullptr, &error));
    assert(raw->triggerRender(32) == 32 && backend.outputInfo().diagnostics.deviceLostCount == 0);
  }
}

void testCoreAudioExclusiveStopIsIdempotentAcrossClose() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  backend.stop();
  backend.close();

  assert(rawHost->audioUnitStopCalls == 1);
}

void testCoreAudioExclusiveDeviceLostCloseStopsBeforeDispose() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  rawHost->triggerDeviceLost("mock device lost");
  backend.close();

  const auto findCall = [&](const std::string& prefix) {
    for (size_t index = 0; index < rawHost->callLog.size(); ++index) {
      if (rawHost->callLog[index].find(prefix) == 0) return index;
    }
    return rawHost->callLog.size();
  };
  const size_t stopIndex = findCall("audioUnitStop:");
  const size_t uninitializeIndex = findCall("audioUnitUninitialize:");
  const size_t disposeIndex = findCall("disposeAudioUnit:");
  assert(rawHost->audioUnitStopCalls == 1);
  assert(stopIndex < uninitializeIndex);
  assert(stopIndex < disposeIndex);
}

void testCoreAudioExclusiveRejectsRepeatedStart() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));

  error.clear();
  assert(!backend.startTyped(
      [](PcmBlock& block) { return block.frames; },
      [](float*, size_t frames) { return frames; },
      nullptr,
      &error));

  assert(!error.empty());
  assert(rawHost->audioUnitStartCalls == 1);
  backend.stop();
  assert(rawHost->audioUnitStopCalls == 1);
}

void testCoreAudioExclusiveTypedZeroFallsBackToFloatCallback() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  bool fallbackCalled = false;
  assert(backend.startTyped(
      [](PcmBlock&) { return static_cast<size_t>(0); },
      [&](float* output, size_t frames) {
        fallbackCalled = true;
        for (size_t sample = 0; sample < frames * 2; ++sample) {
          output[sample] = 0.25f;
        }
        return frames;
      },
      nullptr,
      &error));

  const size_t rendered = rawHost->triggerRender(64);
  assert(fallbackCalled);
  assert(rendered == 64);
}

void testCoreAudioSharedUsesDeviceBufferSizeForRenderAndLatency() {
  auto host = makeHost();
  auto* rawHost = host.get();
  rawHost->devices.front().bufferFrameSize = 1024;
  CoreAudioBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  const auto openedInfo = backend.outputInfo();
  assert(openedInfo.bufferSizeFrames == 1024);
  assert(openedInfo.latencyFrames == 1024);
  assert(std::fabs(openedInfo.latencyInfo.bufferLatencyMs - (1024.0 * 1000.0 / 48000.0)) < 0.001);
  assert(std::fabs(openedInfo.latencyInfo.outputLatencyMs - (128.0 * 1000.0 / 48000.0)) < 0.001);
  assert(std::fabs(openedInfo.latencyInfo.totalLatencyMs -
                   (openedInfo.latencyInfo.bufferLatencyMs + openedInfo.latencyInfo.outputLatencyMs)) < 0.001);
  assert(openedInfo.latencyMs == openedInfo.latencyInfo.totalLatencyMs);

  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));
  const size_t rendered = rawHost->triggerRender(1024);
  assert(rendered == 1024);
  assert(backend.outputInfo().diagnostics.sessionUnderrunCount == 0);
  assert(rawHost->currentBufferFrameSizeCalls >= 1);
}

void testCoreAudioExclusiveUsesDeviceBufferSizeForRenderAndLatency() {
  auto host = makeHost();
  auto* rawHost = host.get();
  rawHost->devices.front().bufferFrameSize = 1024;
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  const auto openedInfo = backend.outputInfo();
  assert(openedInfo.bufferSizeFrames == 1024);
  assert(openedInfo.latencyFrames == 1024);
  assert(std::fabs(openedInfo.latencyInfo.bufferLatencyMs - (1024.0 * 1000.0 / 48000.0)) < 0.001);
  assert(std::fabs(openedInfo.latencyInfo.outputLatencyMs - (128.0 * 1000.0 / 48000.0)) < 0.001);
  assert(std::fabs(openedInfo.latencyInfo.totalLatencyMs -
                   (openedInfo.latencyInfo.bufferLatencyMs + openedInfo.latencyInfo.outputLatencyMs)) < 0.001);
  assert(openedInfo.latencyMs == openedInfo.latencyInfo.totalLatencyMs);

  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));
  const size_t rendered = rawHost->triggerRender(1024);
  assert(rendered == 1024);
  assert(backend.outputInfo().diagnostics.sessionUnderrunCount == 0);
  assert(rawHost->currentBufferFrameSizeCalls >= 1);
}

void testCoreAudioDeviceLostFiresInvalidated() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  bool invalidated = false;
  assert(backend.start(
      [](float*, size_t frames) { return frames; },
      [&](OutputBackendEvent event, const std::string& message) {
        invalidated = event == OutputBackendEvent::DeviceInvalidated &&
                      message.find("mock device lost") != std::string::npos;
      },
      &error));
  rawHost->triggerDeviceLost("mock device lost");
  const auto info = backend.outputInfo();
  assert(invalidated);
  assert(info.diagnostics.deviceLostCount == 1);
  assert(!info.deviceRecovered);
}

void testCoreAudioUnderrunDiagnostics() {
  auto host = makeHost();
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(), &error));
  assert(backend.start([](float*, size_t frames) { return frames > 1 ? frames - 1 : 0; }, nullptr, &error));
  const size_t rendered = rawHost->triggerRender(64);
  assert(rendered == 63);
  const auto info = backend.outputInfo();
  assert(info.diagnostics.sessionUnderrunCount == 1);
  assert(info.diagnostics.lifetimeUnderrunCount == 1);
}

void testCoreAudioSampleRateMatch() {
  auto host = makeHost(44100.0);
  auto* rawHost = host.get();
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(48000), &error));
  assert(rawHost->supportsNominalSampleRateCalls == 1);
  assert(rawHost->setNominalSampleRateCalls >= 1);
  assert(backend.outputInfo().supportsOutputPerfect);
}

std::unique_ptr<MockCoreAudioHost> integerHost(uint32_t bytes = 3) {
  auto host = makeHost(176400);
  auto& d = host->devices.front();
  d.streamFormat = {176400, 0x6c70636d, bytes == 3 ? 12u : 20u, bytes * 2, 1, bytes * 2, 2, 24};
  d.physicalFormat = d.streamFormat;
  return host;
}

void testExclusiveIntegerPcmAndDop() {
  for (uint32_t bytes : {3u, 4u}) {
    auto host = integerHost(bytes);
    auto* raw = host.get();
    CoreAudioExclusiveBackend backend(std::move(host));
    auto format = sourceFormat(176400, 24, 2, AudioSampleFormat::Int24Interleaved);
    std::string error;
    assert(backend.open("auto", format, &error));
    assert(!backend.outputFormat().dopEncoded && backend.outputInfo().supportsOutputPerfect);
    assert(backend.dopRuntimeFacts().state == DopRuntimeFactState::Unsupported);
    assert(audioFormatBytesPerFrame(backend.outputFormat()) == 2 * bytes);
    assert(backend.start([](float* data, size_t) {
      data[0] = 0.5f;
      data[1] = -0.5f;
      return 1;
    }, nullptr, &error));
    CoreAudioBufferList list;
    list.buffers.resize(1);
    auto& b = list.buffers[0];
    b.numberChannels = 2;
    b.data.assign(6 * bytes, 0xcc);
    assert(raw->renderCallback(3, list) == 1);
    for (size_t i = 0; i < b.data.size(); ++i) {
      assert(b.data[i] == (i == bytes - 1 ? 0x40 : i == bytes * 2 - 1 ? 0xc0 : 0));
    }
    backend.close();

    format.dopEncoded = true;
    assert(backend.open("auto", format, &error));
    assert(!backend.outputInfo().supportsOutputPerfect);
    assert(backend.dopRuntimeFacts().state == DopRuntimeFactState::Candidate);
    uint8_t marker = 0x05;
    bool bad = false;
    assert(backend.startTyped([&](PcmBlock& block) {
      assert(block.format.dopEncoded && block.byteSize == 6 * bytes);
      std::memset(block.data, 0x96, block.byteSize);
      for (size_t frame = 0; frame < block.frames; ++frame, marker ^= 0xff) {
        for (size_t ch = 0; ch < 2; ++ch) {
          block.data[(frame * 2 + ch + 1) * bytes - 1] = marker;
        }
      }
      if (bad) block.data[2 * bytes - 1] ^= 0xff;
      return block.frames;
    }, [](float*, size_t) -> size_t { assert(false); return 0; }, nullptr, &error));
    assert(raw->renderCallback(3, list) == 3 && b.data[bytes - 1] == 0x05);
    assert(raw->renderCallback(3, list) == 3 && b.data[bytes - 1] == 0xfa);
    assert(backend.dopRuntimeFacts().state == DopRuntimeFactState::Proven);
    assert(backend.outputInfo().supportsOutputPerfect);
    bad = true;
    assert(raw->renderCallback(3, list) == 0);
    assert(std::all_of(b.data.begin(), b.data.end(), [](uint8_t v) { return v == 0; }));
    assert(backend.dopRuntimeFacts().state == DopRuntimeFactState::Mismatch);
    assert(!backend.outputInfo().supportsOutputPerfect);
    bad = false;
    assert(raw->renderCallback(3, list) == 0);
    backend.close();
    assert(raw->releaseHogModeCalls == 2);
  }
}

void testExclusiveRouteChangeMutesAndInvalidatesOnce() {
  for (const std::string change : {"owner", "clock", "physical", "virtual", "client", "unit", "removed"}) {
    auto host = integerHost();
    auto* raw = host.get();
    auto& device = raw->devices.front();
    CoreAudioExclusiveBackend backend(std::move(host));
    std::string error;
    assert(backend.open("auto", *dopCarrierFormatForDsd(64, 2822400, 2), &error));
    assert(raw->routeWatch.recheck && raw->routeWatch.integerStream && raw->routeWatch.unit == raw->lastAudioUnit);
    int rendered = 0;
    int events = 0;
    assert(backend.startTyped([&](PcmBlock& block) {
      ++rendered;
      std::memset(block.data, 0x96, block.byteSize);
      for (size_t i = 0; i < block.frames; ++i) {
        block.data[i * 6 + 2] = block.data[i * 6 + 5] = (i % 2) ? 0xfa : 0x05;
      }
      return block.frames;
    }, nullptr, [&](OutputBackendEvent event, const std::string& message) {
      assert(event == OutputBackendEvent::DeviceInvalidated && !message.empty());
      assert(!backend.outputInfo().supportsOutputPerfect);
      ++events;
    }, &error));
    CoreAudioBufferList list;
    list.buffers.resize(1);
    auto& buffer = list.buffers.front();
    buffer.numberChannels = 2;
    buffer.data.resize(12);
    assert(raw->renderCallback(2, list) == 2);
    raw->routeWatch.recheck();
    assert(events == 0 && backend.dopRuntimeFacts().state == DopRuntimeFactState::Proven);
    if (change == "owner") raw->existingHogOwnerPid = 982;
    if (change == "clock") device.nominalSampleRate = 96000;
    if (change == "physical") device.physicalFormat.formatFlags |= 2;
    if (change == "virtual") device.streamFormat.bitsPerChannel = 16;
    if (change == "client") raw->clientFormat.channelsPerFrame = 1;
    if (change == "unit") {
      raw->unitOutputOverride = device.streamFormat;
      raw->unitOutputOverride.formatFlags |= 32;
    }
    if (change == "removed") raw->triggerDeviceLost();
    raw->routeWatch.recheck();
    raw->triggerDeviceLost();
    assert(events == 1 && backend.outputInfo().diagnostics.deviceLostCount == 1);
    assert(!backend.outputInfo().exclusive && !backend.outputInfo().supportsOutputPerfect);
    assert(backend.dopRuntimeFacts().state == DopRuntimeFactState::Mismatch);
    assert(raw->renderCallback(2, list) == 0 && rendered == 1);
    assert(std::all_of(buffer.data.begin(), buffer.data.end(), [](uint8_t value) { return value == 0; }));
    backend.close();
    assert(!raw->routeWatch.recheck && !raw->deviceLostCallback);
    assert(raw->audioUnitStopCalls == 1 && raw->releaseHogModeCalls == (change == "owner" ? 0 : 1));
    if (change == "clock") assert(device.nominalSampleRate == 96000);
  }
}

void testOrdinaryPcmFallsBackAfterIntegerNegotiation() {
  auto host = integerHost();
  auto* raw = host.get();
  raw->unitOutputOverride = raw->devices.front().streamFormat;
  raw->unitOutputOverride.bitsPerChannel = 16;
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(backend.open("auto", sourceFormat(176400, 24, 2, AudioSampleFormat::Int24Interleaved), &error));
  assert(raw->audioUnitInitializeCalls == 2 && raw->audioUnitUninitializeCalls == 1);
  assert(backend.outputFormat().sampleFormat == AudioSampleFormat::Float32Interleaved);
  assert(!backend.outputInfo().supportsOutputPerfect && !raw->routeWatch.integerStream);
  assert(backend.start([](float*, size_t frames) { return frames; }, nullptr, &error));
  assert(raw->triggerRender(32) == 32);
  raw->devices.front().nominalSampleRate = 44100;
  raw->routeWatch.recheck();
  assert(raw->triggerRender(32) == 0 && !backend.outputInfo().exclusive);
  backend.close();
}

void testCoreAudioRejectsUnverifiedDop() {
  auto dop = *dopCarrierFormatForDsd(64, 2822400, 2);
  for (int scenario = 0; scenario < 7; ++scenario) {
    auto host = integerHost();
    auto* raw = host.get();
    auto& d = host->devices.front();
    switch (scenario) {
      case 0: d.physicalFormat.sampleRate = 48000; break;
      case 1: d.physicalFormat.formatFlags |= 2; break; // big endian
      case 2: d.streamFormat.formatFlags |= 32; break; // planar
      case 3: host->rejectIntegerClient = true; break;
      case 4: host->unitOutputOverride = d.streamFormat; host->unitOutputOverride.bitsPerChannel = 16; break;
    }
    CoreAudioExclusiveBackend backend(std::move(host));
    std::string error;
    if (scenario < 5) {
      assert(!backend.open("auto", dop, &error));
    } else {
      assert(backend.open("auto", dop, &error));
      if (scenario == 5) {
        d.physicalFormat.sampleRate = 48000;
        assert(!backend.startTyped([](PcmBlock& b) { return b.frames; }, nullptr, nullptr, &error));
      } else {
        assert(!backend.start(nullptr, nullptr, &error));
      }
    }
    assert(!error.empty() && raw->audioUnitStartCalls == 0);
    assert(raw->releaseHogModeCalls == 1);
  }
}

void testCoreAudioClientFormatMatchesAudioUnitForIntegerDevice() {
  for (bool exclusive : {false, true}) {
    auto host = makeHost();
    auto* rawHost = host.get();
    auto& physical = rawHost->devices.front().streamFormat;
    physical.sampleRate = 48000;
    physical.formatID = 0x6c70636d;
    physical.formatFlags = 0x4; // signed integer device virtual format
    physical.bitsPerChannel = 24;
    physical.channelsPerFrame = 2;
    physical.bytesPerFrame = 6;
    std::unique_ptr<IOutputBackend> backend;
    if (exclusive) backend = std::make_unique<CoreAudioExclusiveBackend>(std::move(host));
    else backend = std::make_unique<CoreAudioBackend>(std::move(host));
    std::string error;
    assert(backend->open("auto", sourceFormat(48000, 24, 2, AudioSampleFormat::Int24Interleaved), &error));
    assert(backend->outputFormat().sampleFormat == AudioSampleFormat::Float32Interleaved);
    assert(backend->outputInfo().actualBitDepth == 32);
    assert(backend->outputInfo().resampled);
    assert(!backend->outputInfo().outputPerfect);
    if (exclusive) {
      bool renderedFloat = false;
      assert(backend->startTyped([&](PcmBlock& block) {
        assert(block.format.sampleFormat == AudioSampleFormat::Float32Interleaved);
        assert(block.byteSize == block.frames * 2 * sizeof(float));
        auto* samples = reinterpret_cast<float*>(block.data);
        for (size_t i = 0; i < block.frames * 2; ++i) samples[i] = 0.25f;
        renderedFloat = true;
        return block.frames;
      }, nullptr, nullptr, &error));
      CoreAudioBufferList list;
      list.buffers.resize(1);
      list.buffers[0].numberChannels = 2;
      list.buffers[0].data.resize(4 * 2 * sizeof(float));
      assert(rawHost->renderCallback(4, list) == 4);
      float sample = 0;
      std::memcpy(&sample, list.buffers[0].data.data(), sizeof(sample));
      assert(sample == 0.25f && renderedFloat);
    }
  }
}

void testCoreAudioPlanarBuffersKeepChannelsAndSilenceTail() {
  for (bool exclusive : {false, true}) {
    auto host = makeHost();
    auto* rawHost = host.get();
    std::unique_ptr<IOutputBackend> backend;
    if (exclusive) backend = std::make_unique<CoreAudioExclusiveBackend>(std::move(host));
    else backend = std::make_unique<CoreAudioBackend>(std::move(host));
    std::string error;
    assert(backend->open("auto", sourceFormat(), &error));
    assert(backend->start([](float* samples, size_t) {
      samples[0] = 0.25f;
      samples[1] = -0.5f;
      return size_t{1};
    }, nullptr, &error));
    CoreAudioBufferList list;
    list.buffers.resize(2);
    for (auto& buffer : list.buffers) {
      buffer.numberChannels = 1;
      buffer.data.resize(3 * sizeof(float), 0xff);
    }
    assert(rawHost->renderCallback(3, list) == 1);
    for (size_t channel = 0; channel < 2; ++channel) {
      float samples[3];
      std::memcpy(samples, list.buffers[channel].data.data(), sizeof(samples));
      assert(samples[0] == (channel == 0 ? 0.25f : -0.5f));
      assert(samples[1] == 0 && samples[2] == 0);
    }
  }
}

void testCoreAudioFailedOpenRestoresRateAndReleasesHog() {
  auto host = makeHost(44100);
  auto* rawHost = host.get();
  rawHost->failAudioUnitInitialize = true;
  CoreAudioExclusiveBackend backend(std::move(host));
  std::string error;
  assert(!backend.open("auto", sourceFormat(48000), &error));
  assert(rawHost->devices.front().nominalSampleRate == 44100);
  assert(rawHost->releaseHogModeCalls == 1);
  backend.close();
  assert(rawHost->releaseHogModeCalls == 1);
}

void testCoreAudioNativeDsdUnsupported() {
  auto sharedHost = makeHost();
  CoreAudioBackend shared(std::move(sharedHost));
  assert(shared.nativeDsdRuntimeFacts().state == NativeDsdRuntimeFactState::Unsupported);
  assert(shared.nativeDsdRuntimeFacts().reason.find("no native DSD path") != std::string::npos);

  auto exclusiveHost = makeHost();
  CoreAudioExclusiveBackend exclusive(std::move(exclusiveHost));
  assert(exclusive.nativeDsdRuntimeFacts().state == NativeDsdRuntimeFactState::Unsupported);
  assert(exclusive.nativeDsdRuntimeFacts().reason.find("no native DSD path") != std::string::npos);
}

void testCoreAudioFloatRenderHelperZerosOnlyUnrenderedTail() {
  std::vector<float> buffer = {
      -1.0f, -1.0f,
      -1.0f, -1.0f,
      -1.0f, -1.0f,
  };

  const size_t rendered = coreaudio::renderFloatCallbackWithTailSilence(
      buffer.data(),
      3,
      2,
      [](float* output, size_t frames) {
        assert(frames == 3);
        output[0] = 0.125f;
        output[1] = -0.125f;
        return static_cast<size_t>(1);
      });

  assert(rendered == 1);
  assert(buffer[0] == 0.125f);
  assert(buffer[1] == -0.125f);
  for (size_t index = 2; index < buffer.size(); ++index) {
    assert(buffer[index] == 0.0f);
  }
}

void testCoreAudioFloatRenderHelperDoesNotPreclearFullRender() {
  std::vector<float> buffer = {
      -1.0f, -1.0f,
      -1.0f, -1.0f,
  };

  const size_t rendered = coreaudio::renderFloatCallbackWithTailSilence(
      buffer.data(),
      2,
      2,
      [](float* output, size_t frames) {
        assert(frames == 2);
        for (size_t sample = 0; sample < frames * 2; ++sample) {
          assert(output[sample] == -1.0f);
          output[sample] = static_cast<float>(sample + 1);
        }
        return frames;
      });

  assert(rendered == 2);
  assert(buffer[0] == 1.0f);
  assert(buffer[1] == 2.0f);
  assert(buffer[2] == 3.0f);
  assert(buffer[3] == 4.0f);
}

void testCoreAudioFloatRenderHelperZerosAllWithoutCallback() {
  std::vector<float> buffer = {
      -1.0f, -1.0f,
      -1.0f, -1.0f,
  };

  const size_t rendered = coreaudio::renderFloatCallbackWithTailSilence(
      buffer.data(),
      2,
      2,
      RenderCallback{});

  assert(rendered == 0);
  for (float sample : buffer) {
    assert(sample == 0.0f);
  }
}

void testCoreAudioTypedRenderHelperDoesNotPreclearFullRender() {
  std::vector<uint8_t> buffer = {
      0xee, 0xee,
      0xee, 0xee,
      0xee, 0xee,
      0xee, 0xee,
  };

  AudioFormat format = sourceFormat(48000, 16, 2, AudioSampleFormat::Int16Interleaved);
  const size_t rendered = coreaudio::renderTypedCallbackWithTailSilence(
      buffer.data(),
      2,
      format,
      [&](PcmBlock& block) {
        assert(block.frames == 2);
        assert(block.byteSize == buffer.size());
        for (uint8_t byte : buffer) {
          assert(byte == 0xee);
        }
        const uint8_t bytes[] = {0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08};
        std::memcpy(block.data, bytes, sizeof(bytes));
        return block.frames;
      });

  assert(rendered == 2);
  const std::vector<uint8_t> expected = {0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08};
  assert(buffer == expected);
}

void testCoreAudioTypedRenderHelperZerosOnlyUnrenderedTail() {
  std::vector<uint8_t> buffer = {
      0xee, 0xee,
      0xee, 0xee,
      0xee, 0xee,
      0xee, 0xee,
  };

  AudioFormat format = sourceFormat(48000, 16, 2, AudioSampleFormat::Int16Interleaved);
  const size_t rendered = coreaudio::renderTypedCallbackWithTailSilence(
      buffer.data(),
      2,
      format,
      [&](PcmBlock& block) {
        assert(block.frames == 2);
        const uint8_t bytes[] = {0x11, 0x22, 0x33, 0x44};
        std::memcpy(block.data, bytes, sizeof(bytes));
        return static_cast<size_t>(1);
      });

  assert(rendered == 1);
  const std::vector<uint8_t> expected = {0x11, 0x22, 0x33, 0x44, 0x00, 0x00, 0x00, 0x00};
  assert(buffer == expected);
}

}  // namespace

int main() {
  testCoreAudioRenderCallbacksDoNotResizeScratchBuffers();
  testCoreAudioRenderCallbacksDoNotBlockOnBackendMutex();
  testCoreAudioRenderCallbacksDoNotCopyStringDiagnostics();
  testRealCoreAudioHostAudioUnitCallbackUsesNonOwningBuffers();
  testRealCoreAudioHostInstallsNativeDeviceLostListeners();
  testCoreAudioHogPrecheckRejectsOwnedDevice();
  testCoreAudioHogAcquireRelease();
  testCoreAudioSharedDoesNotReconfigureOtherClients();
  testCoreAudioExclusiveRestoresOnlyOwnedSettings();
  testCoreAudioSharedCloseStopsAudioUnitBeforeDispose();
  testCoreAudioSharedDeviceLostCloseStopsBeforeDispose();
  testCoreAudioSharedRejectsRepeatedStart();
  testLostDeviceCannotStart<CoreAudioBackend>();
  testLostDeviceCannotStart<CoreAudioExclusiveBackend>();
  testSharedDeviceLossSilencesPendingAndFutureBuffers();
  testCoreAudioExclusiveStopIsIdempotentAcrossClose();
  testCoreAudioExclusiveDeviceLostCloseStopsBeforeDispose();
  testCoreAudioExclusiveRejectsRepeatedStart();
  testCoreAudioExclusiveTypedZeroFallsBackToFloatCallback();
  testCoreAudioSharedUsesDeviceBufferSizeForRenderAndLatency();
  testCoreAudioExclusiveUsesDeviceBufferSizeForRenderAndLatency();
  testCoreAudioDeviceLostFiresInvalidated();
  testCoreAudioUnderrunDiagnostics();
  testCoreAudioSampleRateMatch();
  testCoreAudioNativeDsdUnsupported();
  testCoreAudioClientFormatMatchesAudioUnitForIntegerDevice();
  testExclusiveIntegerPcmAndDop();
  testExclusiveRouteChangeMutesAndInvalidatesOnce();
  testOrdinaryPcmFallsBackAfterIntegerNegotiation();
  testCoreAudioRejectsUnverifiedDop();
  testCoreAudioFailedOpenRestoresRateAndReleasesHog();
  testCoreAudioPlanarBuffersKeepChannelsAndSilenceTail();
  testCoreAudioFloatRenderHelperZerosOnlyUnrenderedTail();
  testCoreAudioFloatRenderHelperDoesNotPreclearFullRender();
  testCoreAudioFloatRenderHelperZerosAllWithoutCallback();
  testCoreAudioTypedRenderHelperDoesNotPreclearFullRender();
  testCoreAudioTypedRenderHelperZerosOnlyUnrenderedTail();
  return 0;
}
