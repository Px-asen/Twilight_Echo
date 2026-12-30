#include "../core/TwilightAudioEngine.h"
#include "../core/AudioPipeline.h"
#include "../output/android/AndroidPcmCallback.h"
#include "../core/AudioPipelineRenderUtils.h"
#include "../core/PcmSampleRatePolicy.h"
#include "../core/FixedSpscQueue.h"
#include "../decoder/DsdReader.h"
#include "../decoder/FFmpegDecoder.h"
#include "../dsp/Vst3BridgeProcessor.h"
#include "../output/IOutputBackend.h"
#include "../output/OutputBackendFactory.h"

#include <algorithm>
#include <atomic>
#include <barrier>
#ifdef NDEBUG
#undef NDEBUG
#endif
#include <cassert>
#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iostream>
#include <memory>
#include <mutex>
#include <optional>
#include <regex>
#include <string>
#include <thread>
#include <vector>

#ifdef _WIN32
#ifndef PSAPI_VERSION
#define PSAPI_VERSION 1
#endif
#include <windows.h>
#include <psapi.h>
#include <tlhelp32.h>
#endif

using namespace twilight::audio;

namespace {

constexpr int kDsd64Rate = 2822400;
constexpr int kDsd128Rate = 5644800;
constexpr int kDsd256Rate = 11289600;
constexpr int kDsd512Rate = 22579200;

#ifdef _WIN32
constexpr size_t kMaxDspGraphStressWorkingSetGrowthBytes = 96u * 1024u * 1024u;

size_t currentProcessWorkingSetBytes() {
  PROCESS_MEMORY_COUNTERS_EX counters{};
  counters.cb = sizeof(counters);
  assert(GetProcessMemoryInfo(
      GetCurrentProcess(),
      reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&counters),
      sizeof(counters)) != 0);
  return counters.WorkingSetSize;
}

size_t countProcessesNamed(const wchar_t* executableName) {
  HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
  assert(snapshot != INVALID_HANDLE_VALUE);
  PROCESSENTRY32W entry{};
  entry.dwSize = sizeof(entry);
  size_t count = 0;
  if (Process32FirstW(snapshot, &entry)) {
    do {
      if (lstrcmpiW(entry.szExeFile, executableName) == 0) ++count;
    } while (Process32NextW(snapshot, &entry));
  }
  CloseHandle(snapshot);
  return count;
}

bool waitForProcessCountAtMost(const wchar_t* executableName, size_t maximum) {
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
  do {
    if (countProcessesNamed(executableName) <= maximum) return true;
    Sleep(10);
  } while (std::chrono::steady_clock::now() < deadline);
  return countProcessesNamed(executableName) <= maximum;
}
#endif

void testFixedSpscQueuePreservesFifoAndReportsFull() {
  FixedSpscQueue<uint32_t, 3> queue;
  uint32_t value = 0;

  assert(queue.push(10));
  assert(queue.push(20));
  assert(queue.push(30));
  assert(!queue.push(40));
  assert(queue.pop(value) && value == 10);
  assert(queue.pop(value) && value == 20);
  assert(queue.push(40));
  assert(queue.pop(value) && value == 30);
  assert(queue.pop(value) && value == 40);
  assert(!queue.pop(value));
}

void testFloatScratchResizeForOverwritePreservesSameSizedScratch() {
  std::vector<float> scratch = {0.25f, -0.5f, 0.75f};
  const float* before = scratch.data();

  render::resizeFloatScratchForOverwrite(scratch, scratch.size());

  assert(scratch.data() == before);
  assert(scratch[0] == 0.25f);
  assert(scratch[1] == -0.5f);
  assert(scratch[2] == 0.75f);
}

void testVisualizationFftResolutionMatchesWebAudioReference() {
  assert(visualizationFftResolutionForConfig(0) == 8192);
  assert(visualizationFftResolutionForConfig(2048) == 8192);
  assert(visualizationFftResolutionForConfig(4096) == 8192);
  assert(visualizationFftResolutionForConfig(8192) == 8192);
}

std::string readTextFile(const std::filesystem::path& path) {
  std::ifstream in(path, std::ios::binary);
  std::ostringstream buffer;
  buffer << in.rdbuf();
  std::string text = buffer.str();
  text = std::regex_replace(text, std::regex("\r\n"), "\n");
  text = std::regex_replace(text, std::regex("\r"), "\n");
  return text;
}

std::string extractFunctionBody(const std::string& source, const std::string& signature) {
  const size_t signaturePos = source.find(signature);
  if (signaturePos == std::string::npos)
    std::fprintf(stderr, "Source guard cannot find function: %s\n", signature.c_str());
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

void testRenderCallbacksDoNotResizePipelineScratchBuffers() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");
  const std::string realtimeBodies = renderBody + renderTypedBody;

  assert(!std::regex_search(realtimeBodies, std::regex(R"((routingScratch_|preloadRoutingScratch_|preloadMixScratch_|typedVisualizationScratch_)\.resize\s*\()")));
  assert(!std::regex_search(realtimeBodies, std::regex(R"(resizeFloatScratchForOverwrite\s*\((preloadMixScratch_|routingScratch_|preloadRoutingScratch_|typedVisualizationScratch_))")));
}

void testDecodeStreamReadFloatDoesNotResizeTypedScratch() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string readFloatBody = extractFunctionBody(source, "size_t readFloat(float* output, size_t frameCount)");

  assert(readFloatBody.find("floatReadScratch") != std::string::npos);
  assert(!std::regex_search(readFloatBody, std::regex(R"(floatReadScratch\.resize\s*\()")));
}

void testRenderCallbacksDoNotReconfigureDspChains() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");
  const std::string realtimeBodies = renderBody + renderTypedBody;

  assert(!std::regex_search(realtimeBodies, std::regex(R"(\.configure\s*\()")));
  assert(!std::regex_search(realtimeBodies, std::regex(R"(\.prepare\s*\()")));
  assert(!std::regex_search(realtimeBodies, std::regex(R"(\.setTrackContext\s*\()")));
}

void testRenderCallbackDoesNotCopyDspConfig() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");

  assert(renderBody.find("DspConfig dspConfig") == std::string::npos);
  assert(renderBody.find("dspConfig = dspConfig_") == std::string::npos);
}

void testRenderCallbacksDoNotBlockOnPipelineMutex() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");
  const std::string realtimeBodies = renderBody + renderTypedBody;

  assert(!std::regex_search(realtimeBodies, std::regex(R"(std::lock_guard\s+lock\s*\(\s*mutex_\s*\))")));
  assert(realtimeBodies.find("mutex_") == std::string::npos);
  assert(realtimeBodies.find("std::try_to_lock") == std::string::npos);
}

void testRenderCallbacksDoNotWaitForDecoderBuffers() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");
  const std::string realtimeBodies = renderBody + renderTypedBody;

  assert(realtimeBodies.find("waitForRenderFrames") == std::string::npos);
  assert(realtimeBodies.find("waitForAvailableFrames") == std::string::npos);
}

void testNativeDsdRenderPositionAccountsForBitsPerByte() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");

  assert(renderTypedBody.find("renderedFrames_ += read;") == std::string::npos);
  assert(renderTypedBody.find("dsdRenderedFrameUnits") != std::string::npos);
}

// A plain hi-rate 24-bit PCM stream is wire-identical to a DoP carrier, so
// `isDopCarrierFormat(output.format)` alone cannot authorize marker writes.
// Every marker/idle write in the typed render path must be gated on the
// pipeline's own DSD-transport flags: a 24/192 (or 176.4/352.8/384k) PCM track
// would otherwise lose its top byte to alternating 0x05/0xFA markers.
void testRenderTypedGatesDopMarkerWritesOnDsdTransport() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");

  assert(renderTypedBody.find("dsdTransportActive = dopPathActive || nativeDsdPathActive || pcmToDsdPathActive") !=
         std::string::npos);
  // The stopped/idle and post-read finalize sites must be transport-gated, not
  // bare carrier-format checks.
  assert(renderTypedBody.find("if (isDopCarrierFormat(output.format)) {\n        if (dsdTransportActive) {") !=
         std::string::npos);
  assert(renderTypedBody.find("if (isDopCarrierFormat(output.format)) {\n    if (dsdTransportActive) {") !=
         std::string::npos);
  // The mismatch fallback stays transport-gated too.
  const size_t mismatchGate = renderTypedBody.find("typedPassthroughActive && dsdTransportActive &&");
  assert(mismatchGate != std::string::npos);
}

void testTypedDsdFormatMismatchEmitsTransportIdleInsteadOfPcmFallback() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderTypedBody =
      extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");
  const std::string mismatchBody = extractFunctionBody(
      renderTypedBody,
      "if (!typedPassthroughActive || !outputMatches || !bufferMatches)");

  assert(mismatchBody.find("fillDsdTransportIdle(output, &renderDopMarkerIndex_)") != std::string::npos);
  assert(mismatchBody.find("return output.frames") != std::string::npos);
  const size_t idlePos = mismatchBody.find("fillDsdTransportIdle");
  const size_t zeroPos = mismatchBody.find("std::memset");
  assert(idlePos != std::string::npos);
  assert(zeroPos == std::string::npos || idlePos < zeroPos);
}

void testChannelRouterStateIsOwnedByRenderCallback() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::filesystem::path headerPath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.h";
  const std::string source = readTextFile(sourcePath);
  const std::string header = readTextFile(headerPath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string setOutputConfigBody =
      extractFunctionBody(source, "bool AudioPipeline::setOutputConfig(const OutputConfig& config, std::string* error)");

  assert(header.find("channelRouterMutex_") == std::string::npos);
  assert(header.find("LatestRoutingCommandSlot") != std::string::npos);
  assert(setOutputConfigBody.find("enqueueControlCommand(routingCommand)") != std::string::npos);
  assert(source.find("channelRouter_.prepareForRealtime") != std::string::npos);
  assert(source.find("preloadChannelRouter_.prepareForRealtime") != std::string::npos);
  assert(renderBody.find("mutex_") == std::string::npos);
  assert(renderBody.find("std::try_to_lock") == std::string::npos);
  // Each deck retains its own filter/delay history across promotion. Both
  // routers are selected and used only by the render callback.
  assert(header.find("ChannelRouter preloadChannelRouter_") != std::string::npos);
  assert(renderBody.find("currentRouter->route") != std::string::npos);
  assert(renderBody.find("nextRouter->route") != std::string::npos);
  assert(renderBody.find("activeUsesPreloadDspChain ? &preloadChannelRouter_ : &channelRouter_") != std::string::npos);
  assert(renderBody.find("activeUsesPreloadDspChain ? &channelRouter_ : &preloadChannelRouter_") != std::string::npos);
}

void testRenderCallbacksUseNonBlockingSpectrumReset() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");
  const std::string realtimeBodies = renderBody + renderTypedBody;

  assert(realtimeBodies.find("spectrum_.resetCapture()") == std::string::npos);
}


void testSetDspConfigParsesJsonOutsidePipelineMutex() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string body = extractFunctionBody(source, "void AudioPipeline::setDspConfig(const std::string& dspConfigJson)");
  const size_t parsePos = body.find("const DspConfig nextConfig = DspChain::parseConfigJson(dspConfigJson);");
  const size_t lockPos = body.find("std::lock_guard lock(mutex_);");
  assert(parsePos != std::string::npos);
  assert(lockPos != std::string::npos);
  assert(parsePos < lockPos);
}

void testSetVolumeAvoidsBlockingOnPipelineMutex() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string body = extractFunctionBody(source, "void AudioPipeline::setVolume(double volume)");
  assert(body.find("enqueueControlCommand") != std::string::npos);
  assert(body.find("mutex_") == std::string::npos);
  assert(body.find("std::unique_lock") == std::string::npos);
  assert(body.find("std::lock_guard lock(mutex_)") == std::string::npos);
}

void testFallbackStatusPreservesStableTransportState() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string body = extractFunctionBody(source, "PipelineStatus AudioPipeline::fallbackStatus() const");
  assert(body.find("PipelineStatus status = lastStatus_;") != std::string::npos);
  assert(body.find("status.state = renderState_.load") == std::string::npos);
}

void testVolumeCommandApplicationIsRealtimeSafe() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string applyBody = extractFunctionBody(source, "void AudioPipeline::applyPendingControlCommands()");
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const std::string renderTypedBody = extractFunctionBody(source, "size_t AudioPipeline::renderTyped(PcmBlock& output)");

  assert(applyBody.find("mutex_") == std::string::npos);
  assert(applyBody.find("std::lock") == std::string::npos);
  assert(applyBody.find("wait") == std::string::npos);
  assert(applyBody.find("new ") == std::string::npos);
  assert(applyBody.find("make_shared") == std::string::npos);
  assert(applyBody.find("make_unique") == std::string::npos);

  const size_t floatApply = renderBody.find("applyPendingControlCommands();");
  assert(floatApply != std::string::npos);
  assert(renderBody.find("mutex_") == std::string::npos);
  assert(renderBody.find("std::try_to_lock") == std::string::npos);

  const size_t typedApply = renderTypedBody.find("applyPendingControlCommands();");
  assert(typedApply != std::string::npos);
  assert(renderTypedBody.find("mutex_") == std::string::npos);
  assert(renderTypedBody.find("std::try_to_lock") == std::string::npos);
}

void testVolumeCommandCallbackWorkIsBoundedAndUsesPortableAtomics() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path corePath = testFilePath.parent_path().parent_path() / "core";
  const std::string source = readTextFile(corePath / "AudioPipeline.cpp");
  const std::string header = readTextFile(corePath / "AudioPipeline.h");
  const std::string queueHeader = readTextFile(corePath / "FixedSpscQueue.h");
  const std::string applyBody = extractFunctionBody(source, "void AudioPipeline::applyPendingControlCommands()");

  assert(applyBody.find("processed < kControlCommandCapacity") != std::string::npos);
  assert(applyBody.find("while (controlCommands_.pop(command))") == std::string::npos);
  assert(applyBody.find("latestOverflowCommand_.read(&command)") != std::string::npos);
  assert(header.find("std::atomic<double>") == std::string::npos);
  assert(header.find("std::atomic<uint64_t> requestedVolumeBits_") != std::string::npos);
  assert(header.find("std::atomic<uint64_t> appliedVolumeBits_") != std::string::npos);
  assert(header.find("std::atomic<uint64_t>::is_always_lock_free") != std::string::npos);
  assert(queueHeader.find("std::atomic<uint64_t>::is_always_lock_free") != std::string::npos);
}

void testDecodeStreamReaperRetiresOutsideAudioCallback() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  assert(source.find("struct AudioPipeline::DecodeStreamReaper") != std::string::npos);
  assert(source.find("decodeStreamReaper().retire") != std::string::npos);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  assert(!std::regex_search(renderBody, std::regex(R"(->\s*stop\s*\()")));
  assert(renderBody.find("decodeThread.join") == std::string::npos);
}

void testRenderCallbackDoesNotStopDecodeStreams() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");

  assert(!std::regex_search(renderBody, std::regex(R"(->\s*stop\s*\()")));
}

void testCrossfadePromotionClearsStaleLocalPreloadState() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  const size_t promotion = renderBody.find("renderActiveStream_.store(active");
  assert(promotion != std::string::npos);
  const std::string promotionTail = renderBody.substr(promotion);

  assert(promotionTail.find("renderPreloadStream_.store(nullptr") != std::string::npos);
  assert(promotionTail.find("renderPromotionPending_.store(true") != std::string::npos);
  assert(promotionTail.find("crossfadeMixActive = false") != std::string::npos);
  assert(promotionTail.find("crossfadeFramesProcessed = 0") != std::string::npos);
  assert(promotionTail.find("crossfadeTotalFrames = 0") != std::string::npos);
}

void testRenderSideDecodeStreamRetirementDoesNotAllocateOrDestroy() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string renderBody = extractFunctionBody(source, "size_t AudioPipeline::render(float* output, size_t frameCount)");
  assert(renderBody.find("retireDecodeStreamLocked") == std::string::npos);
  assert(!std::regex_search(renderBody, std::regex(R"(\.(push_back|emplace_back|resize|reserve)\s*\()")));
}

void testSetDspConfigPreparesActiveChainForPreRoutingDecodeFormat() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string body = extractFunctionBody(source, "void AudioPipeline::setDspConfig(const std::string& dspConfigJson)");

  assert(body.find("activeDspChain.prepare(decodeFormat_)") != std::string::npos);
  assert(body.find("activeDspChain.prepare(outputFormat_)") == std::string::npos);
  assert(body.find("spareDspChain.prepare(decodeFormat_)") != std::string::npos);
  assert(body.find("spareDspChain.prepare(outputFormat_)") == std::string::npos);
}

void testDsdProcessingPcmDecisionUsesSharedHelper() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath = testFilePath.parent_path().parent_path() / "core" / "AudioPipeline.cpp";
  const std::string source = readTextFile(sourcePath);
  const std::string helperBody = extractFunctionBody(source, "bool dspConfigProcessingRequiresPcm(");
  const std::string dopBody = extractFunctionBody(source, "bool AudioPipeline::shouldAttemptDopForCurrentConfig(");
  const std::string nativeBody = extractFunctionBody(source, "bool AudioPipeline::shouldAttemptNativeDsdForCurrentConfig(");
  const std::string reasonBody = extractFunctionBody(source, "std::string AudioPipeline::determineDsdPcmFallbackReason(");

  assert(helperBody.find("dspConfig.replayGainMode") != std::string::npos);
  assert(helperBody.find("dspConfig.eqEnabled") != std::string::npos);
  assert(helperBody.find("dspConfig.convolverEnabled") != std::string::npos);
  assert(helperBody.find("dspConfig.crossfeedEnabled") != std::string::npos);
  assert(helperBody.find("dspConfig.crossfadeSeconds") != std::string::npos);
  assert(helperBody.find("outputConfig.routingMode") != std::string::npos);
  assert(helperBody.find("std::abs(volume - 1.0)") != std::string::npos);

  assert(dopBody.find("dspConfigProcessingRequiresPcm") != std::string::npos);
  assert(nativeBody.find("dspConfigProcessingRequiresPcm") != std::string::npos);
  assert(reasonBody.find("dspConfigProcessingRequiresPcm") != std::string::npos);
  assert(dopBody.find("dspConfig.replayGainMode") == std::string::npos);
  assert(nativeBody.find("dspConfig.replayGainMode") == std::string::npos);
  assert(reasonBody.find("dspConfig.replayGainMode") == std::string::npos);
}

void testTwilightAudioEngineReusesParsedDspConfigSnapshot() {
  const std::filesystem::path testFilePath(__FILE__);
  const std::filesystem::path sourcePath =
      testFilePath.parent_path().parent_path() / "core" / "TwilightAudioEngine.cpp";
  const std::filesystem::path headerPath =
      testFilePath.parent_path().parent_path() / "core" / "TwilightAudioEngine.h";
  const std::string source = readTextFile(sourcePath);
  const std::string header = readTextFile(headerPath);
  const std::string playBody =
      extractFunctionBody(source, "TAE_Result TwilightAudioEngine::play(");
  const std::string playQueueBody =
      extractFunctionBody(source, "TAE_Result TwilightAudioEngine::playQueueItem(const QueueItem& item, double startTimeSeconds)");
  const std::string perfectBody = extractFunctionBody(source, "void TwilightAudioEngine::updatePerfectLocked()");
  const std::string rerouteBody = extractFunctionBody(source, "bool TwilightAudioEngine::shouldReroutePipelineLocked(");
  const std::string setDspBody = extractFunctionBody(source, "TAE_Result TwilightAudioEngine::setDspConfig(");

  assert(header.find("DspConfig dspConfig_") != std::string::npos);
  assert(source.find("bool gaplessEnabledFromConfig(const DspConfig& config)") != std::string::npos);
  assert(source.find("dspConfigRequiresProcessing") == std::string::npos);
  assert(setDspBody.find("dspConfig_ = nextConfig") != std::string::npos);
  assert(playBody.find("gaplessEnabledFromConfig(dspConfig_)") != std::string::npos);
  assert(playQueueBody.find("gaplessEnabledFromConfig(dspConfig_)") != std::string::npos);
  assert(perfectBody.find("DspChain::parseConfigJson(dspConfigJson_)") == std::string::npos);
  assert(rerouteBody.find("DspChain::parseConfigJson(dspConfigJson_)") == std::string::npos);
  assert(rerouteBody.find("const DspConfig& config = dspConfig_") != std::string::npos);
}

void writeLe16(std::ofstream& out, uint16_t value) {
  out.put(static_cast<char>(value & 0xff));
  out.put(static_cast<char>((value >> 8) & 0xff));
}

void writeLe32(std::ofstream& out, uint32_t value) {
  writeLe16(out, static_cast<uint16_t>(value & 0xffff));
  writeLe16(out, static_cast<uint16_t>((value >> 16) & 0xffff));
}

void writeLe64(std::ofstream& out, uint64_t value) {
  writeLe32(out, static_cast<uint32_t>(value & 0xffffffffULL));
  writeLe32(out, static_cast<uint32_t>((value >> 32) & 0xffffffffULL));
}

void writeLe32To(uint8_t* data, uint32_t value) {
  data[0] = static_cast<uint8_t>(value & 0xff);
  data[1] = static_cast<uint8_t>((value >> 8) & 0xff);
  data[2] = static_cast<uint8_t>((value >> 16) & 0xff);
  data[3] = static_cast<uint8_t>((value >> 24) & 0xff);
}

void writeBe32To(uint8_t* data, uint32_t value) {
  data[0] = static_cast<uint8_t>((value >> 24) & 0xff);
  data[1] = static_cast<uint8_t>((value >> 16) & 0xff);
  data[2] = static_cast<uint8_t>((value >> 8) & 0xff);
  data[3] = static_cast<uint8_t>(value & 0xff);
}

void writeDirectoryRecord(
    std::vector<uint8_t>& directory,
    size_t offset,
    uint32_t extent,
    uint32_t size,
    bool isDirectory,
    const std::string& name) {
  const size_t nameLength = name.size();
  const size_t recordLength = 33 + nameLength + ((nameLength % 2) == 0 ? 1 : 0);
  assert(offset + recordLength <= directory.size());
  directory[offset] = static_cast<uint8_t>(recordLength);
  writeLe32To(directory.data() + offset + 2, extent);
  writeBe32To(directory.data() + offset + 6, extent);
  writeLe32To(directory.data() + offset + 10, size);
  writeBe32To(directory.data() + offset + 14, size);
  directory[offset + 25] = isDirectory ? 0x02 : 0x00;
  directory[offset + 28] = 1;
  directory[offset + 31] = 1;
  directory[offset + 32] = static_cast<uint8_t>(nameLength);
  std::copy(name.begin(), name.end(), directory.begin() + static_cast<std::ptrdiff_t>(offset + 33));
}

void writeSpecialDirectoryRecord(
    std::vector<uint8_t>& directory,
    size_t offset,
    uint32_t extent,
    uint32_t size,
    uint8_t name) {
  directory[offset] = 34;
  writeLe32To(directory.data() + offset + 2, extent);
  writeBe32To(directory.data() + offset + 6, extent);
  writeLe32To(directory.data() + offset + 10, size);
  writeBe32To(directory.data() + offset + 14, size);
  directory[offset + 25] = 0x02;
  directory[offset + 28] = 1;
  directory[offset + 31] = 1;
  directory[offset + 32] = 1;
  directory[offset + 33] = name;
}

void writeTwilightTrack(
    std::vector<uint8_t>& toc,
    size_t offset,
    int trackNumber,
    uint32_t startSector,
    uint32_t sectorCount,
    uint32_t channelCount,
    uint32_t sampleRate,
    bool dst,
    const std::string& fileName) {
  std::memcpy(toc.data() + offset, "TWTE1", 5);
  writeLe32To(toc.data() + offset + 8, static_cast<uint32_t>(trackNumber));
  writeLe32To(toc.data() + offset + 12, startSector);
  writeLe32To(toc.data() + offset + 16, sectorCount);
  writeLe32To(toc.data() + offset + 20, channelCount);
  writeLe32To(toc.data() + offset + 24, sampleRate);
  writeLe32To(toc.data() + offset + 28, dst ? 1U : 0U);
  std::copy(fileName.begin(), fileName.end(), toc.begin() + static_cast<std::ptrdiff_t>(offset + 32));
}

std::filesystem::path writeSacdIsoFixture(const std::string& name) {
  const auto path = std::filesystem::temp_directory_path() / name;
  constexpr uint32_t kRootSector = 20;
  constexpr uint32_t kSacdSector = 21;
  constexpr uint32_t kSectorSize = 2048;
  std::vector<uint8_t> image(27 * kSectorSize, 0);
  uint8_t* pvd = image.data() + 16 * kSectorSize;
  pvd[0] = 1;
  std::memcpy(pvd + 1, "CD001", 5);
  pvd[6] = 1;
  writeLe32To(pvd + 156 + 2, kRootSector);
  writeBe32To(pvd + 156 + 6, kRootSector);
  writeLe32To(pvd + 156 + 10, kSectorSize);
  writeBe32To(pvd + 156 + 14, kSectorSize);
  pvd[156] = 34;
  pvd[156 + 25] = 0x02;
  pvd[156 + 28] = 1;
  pvd[156 + 31] = 1;
  pvd[156 + 32] = 1;
  uint8_t* terminator = image.data() + 17 * kSectorSize;
  terminator[0] = 255;
  std::memcpy(terminator + 1, "CD001", 5);
  terminator[6] = 1;

  std::vector<uint8_t> root(kSectorSize, 0);
  writeSpecialDirectoryRecord(root, 0, kRootSector, kSectorSize, 0);
  writeSpecialDirectoryRecord(root, 34, kRootSector, kSectorSize, 1);
  writeDirectoryRecord(root, 68, kSacdSector, kSectorSize, true, "SACD");
  std::copy(root.begin(), root.end(), image.begin() + kRootSector * kSectorSize);

  std::vector<uint8_t> sacd(kSectorSize, 0);
  writeSpecialDirectoryRecord(sacd, 0, kSacdSector, kSectorSize, 0);
  writeSpecialDirectoryRecord(sacd, 34, kRootSector, kSectorSize, 1);
  writeDirectoryRecord(sacd, 68, 22, 128, false, "MASTER.TOC");
  writeDirectoryRecord(sacd, 112, 23, 2048, false, "TWOCH_AREA.TOC");
  writeDirectoryRecord(sacd, 160, 25, 256, false, "TRACK01.DSD");
  std::copy(sacd.begin(), sacd.end(), image.begin() + kSacdSector * kSectorSize);

  std::vector<uint8_t> twoch(kSectorSize, 0);
  std::memcpy(twoch.data(), "TWTEAREA", 8);
  writeLe32To(twoch.data() + 8, 1);
  writeTwilightTrack(twoch, 16, 1, 25, 1, 2, kDsd64Rate, false, "TRACK01.DSD");
  std::copy(twoch.begin(), twoch.end(), image.begin() + 23 * kSectorSize);
  for (int i = 0; i < 256; ++i) image[25 * kSectorSize + i] = static_cast<uint8_t>(0x80 + (i & 0x3f));
  std::ofstream out(path, std::ios::binary);
  if (!out) {
    std::fprintf(stderr, "DSF fixture create failed (%d): %s\n", errno, path.string().c_str());
    std::_Exit(1);
  }
  out.write(reinterpret_cast<const char*>(image.data()), static_cast<std::streamsize>(image.size()));
  return path;
}

std::filesystem::path writeDsfFixture(const std::string& name, int sampleRate = kDsd64Rate) {
  const auto path = std::filesystem::temp_directory_path() / name;
  constexpr uint32_t kChannels = 2;
  constexpr uint32_t kBlockSizePerChannel = 8;
  constexpr uint64_t kDataBytes = static_cast<uint64_t>(kChannels) * kBlockSizePerChannel;
  constexpr uint64_t kFileSize = 28 + 52 + 12 + kDataBytes;

  std::ofstream out(path, std::ios::binary);
  out.write("DSD ", 4);
  writeLe64(out, 28);
  writeLe64(out, kFileSize);
  writeLe64(out, 0);
  out.write("fmt ", 4);
  writeLe64(out, 52);
  writeLe32(out, 1);
  writeLe32(out, 0);
  writeLe32(out, 2);
  writeLe32(out, kChannels);
  writeLe32(out, static_cast<uint32_t>(sampleRate));
  writeLe32(out, 1);
  writeLe64(out, kBlockSizePerChannel * 8);
  writeLe32(out, kBlockSizePerChannel);
  writeLe32(out, 0);
  out.write("data", 4);
  writeLe64(out, 12 + kDataBytes);
  for (uint8_t byte : {0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88}) out.put(static_cast<char>(byte));
  for (uint8_t byte : {0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xf0, 0x0f}) out.put(static_cast<char>(byte));
  out.close();
  if (!out) {
    std::fprintf(stderr, "DSF fixture write failed (%d): %s\n", errno, path.string().c_str());
    std::_Exit(1);
  }
  return path;
}

AudioFormat makePcmFormat(
    int sampleRate = 44100,
    int channels = 2,
    int bitDepth = 24,
    AudioSampleFormat sampleFormat = AudioSampleFormat::Int24Interleaved) {
  AudioFormat format;
  format.sampleRate = sampleRate;
  format.channelCount = channels;
  format.bitDepth = bitDepth;
  format.sampleFormat = sampleFormat;
  return format;
}

struct BackendSnapshot {
  int serial = 0;
  std::string backendId;
  AudioFormat requestedFormat;
  AudioFormat openedFormat;
  OutputInfo info;
  bool started = false;
  bool typedStarted = false;
  bool stopped = false;
  bool closed = false;
  int openCalls = 0;
  int setOutputConfigCalls = 0;
  int startCalls = 0;
  int stopCalls = 0;
  int closeCalls = 0;
  OutputConfig outputConfig;
  int typedRenderCalls = 0;
  int floatRenderCalls = 0;
};

struct BackendState {
  int serial = 0;
  std::string backendId;
  AudioFormat requestedFormat;
  AudioFormat openedFormat;
  OutputInfo info;
  RenderCallback render;
  TypedRenderCallback typedRender;
  OutputEventCallback event;
  bool started = false;
  bool typedStarted = false;
  bool stopped = false;
  bool closed = false;
  int openCalls = 0;
  int setOutputConfigCalls = 0;
  int startCalls = 0;
  int stopCalls = 0;
  int closeCalls = 0;
  OutputConfig outputConfig;
  int typedRenderCalls = 0;
  int floatRenderCalls = 0;
};

struct BackendRegistry {
  mutable std::mutex mutex;
  int nextSerial = 1;
  std::vector<std::shared_ptr<BackendState>> states;

  void reset() {
    std::lock_guard lock(mutex);
    nextSerial = 1;
    states.clear();
  }

  int registerState(const std::shared_ptr<BackendState>& state) {
    std::lock_guard lock(mutex);
    state->serial = nextSerial++;
    states.push_back(state);
    return state->serial;
  }

  std::vector<BackendSnapshot> snapshots() const {
    std::lock_guard lock(mutex);
    std::vector<BackendSnapshot> result;
    result.reserve(states.size());
    for (const auto& state : states) {
      BackendSnapshot snapshot;
      snapshot.serial = state->serial;
      snapshot.backendId = state->backendId;
      snapshot.requestedFormat = state->requestedFormat;
      snapshot.openedFormat = state->openedFormat;
      snapshot.info = state->info;
      snapshot.started = state->started;
      snapshot.typedStarted = state->typedStarted;
      snapshot.stopped = state->stopped;
      snapshot.closed = state->closed;
      snapshot.openCalls = state->openCalls;
      snapshot.setOutputConfigCalls = state->setOutputConfigCalls;
      snapshot.startCalls = state->startCalls;
      snapshot.stopCalls = state->stopCalls;
      snapshot.closeCalls = state->closeCalls;
      snapshot.outputConfig = state->outputConfig;
      snapshot.typedRenderCalls = state->typedRenderCalls;
      snapshot.floatRenderCalls = state->floatRenderCalls;
      result.push_back(snapshot);
    }
    return result;
  }

  std::shared_ptr<BackendState> latestStarted() const {
    std::lock_guard lock(mutex);
    for (auto it = states.rbegin(); it != states.rend(); ++it) {
      if ((*it)->started && !(*it)->closed) return *it;
    }
    return nullptr;
  }
};

BackendRegistry g_backendRegistry;

enum class FakeDopBehavior {
  Proven,
  CandidateUntilStart,
  CandidateAfterStart,
  Mismatch,
  Unproven
};

enum class FakeNativeDsdBehavior {
  Proven,
  CandidateAfterStart,
  AlsaTransportRate,
  Unsupported,
  Mismatch
};

FakeDopBehavior g_fakeDopBehavior = FakeDopBehavior::Proven;
FakeNativeDsdBehavior g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Proven;
std::atomic<int> g_fakeTopologyOpenFailures{0};
std::atomic<int> g_fakeTopologyStartFailures{0};
std::atomic<bool> g_fakeTopologyDeviceInvalidated{false};
std::atomic<size_t> g_renderFramesDuringStart{0};
std::atomic<int> g_maxNativeDsdSampleRate{0};
std::atomic<int> g_maxDopCarrierSampleRate{0};
std::atomic<int> g_negotiatedPcmSampleRate{0};
// Simulates a compatibility-route device that is configured but not present
// (proxy driver uninstalled, or the device is busy). Any open() for this id fails.
constexpr const char* kMissingDsdProxyDeviceId = "missing-dsd-proxy";
std::atomic<int> g_decodeFirstReadDelayMs{0};
std::atomic<int> g_decodeEveryReadDelayMs{0};
std::atomic<int> g_blockedDecodeReaders{0};
std::atomic<int> g_injectedRemoteReadFailures{0};
std::atomic<bool> g_blockNextReconnect{false};
std::atomic<int> g_blockedReconnects{0};
std::atomic<bool> g_blockSeekPreloadOpen{false};
std::atomic<bool> g_seekPreloadOpenBlocked{false};
std::atomic<bool> g_releaseSeekPreloadOpen{false};
std::atomic<bool> g_failNextSeek{false};
std::mutex g_decoderSeekMutex;
std::vector<double> g_decoderSeekSeconds;
void resetDecoderSeekProbe() {
  std::lock_guard lock(g_decoderSeekMutex);
  g_decoderSeekSeconds.clear();
}

bool decoderSeekObserved(double expected, double tolerance = 0.000001) {
  std::lock_guard lock(g_decoderSeekMutex);
  return std::any_of(g_decoderSeekSeconds.begin(), g_decoderSeekSeconds.end(), [&](double value) {
    return std::abs(value - expected) <= tolerance;
  });
}

bool formatLooksDopCarrier(const AudioFormat& format) {
  return (format.sampleRate == 176400 || format.sampleRate == 192000 ||
          format.sampleRate == 352800 || format.sampleRate == 384000 ||
          format.sampleRate == 705600 || format.sampleRate == 768000 ||
          format.sampleRate == 1411200 || format.sampleRate == 1536000) &&
         format.channelCount == 2 &&
         format.bitDepth == 24 &&
         (format.sampleFormat == AudioSampleFormat::Int24Interleaved ||
          format.sampleFormat == AudioSampleFormat::Int24In32Interleaved);
}

bool formatLooksDsdSourceRequest(const AudioFormat& format) {
  return (format.sampleRate == kDsd64Rate || format.sampleRate == kDsd128Rate ||
          format.sampleRate == kDsd256Rate || format.sampleRate == kDsd512Rate) &&
         format.channelCount == 2 && format.bitDepth == 1 && isDsdSampleFormat(format.sampleFormat);
}

bool formatLooksPcmTrackRequest(const AudioFormat& format) {
  return format.sampleRate == 44100 && format.channelCount == 2 && format.bitDepth == 24;
}

bool formatLooksPcm192kTrackRequest(const AudioFormat& format) {
  return format.sampleRate == 192000 && format.channelCount == 2 && format.bitDepth == 24 &&
         format.sampleFormat == AudioSampleFormat::Int24Interleaved;
}

bool formatLooksDsdPcmFallbackRequest(const AudioFormat& format, int sampleRate = 176400) {
  return format.sampleRate == sampleRate && format.channelCount == 2 && format.bitDepth == 32 &&
         format.sampleFormat == AudioSampleFormat::Float32Interleaved;
}

void assertFormatLooksDsdPcmFallbackRequest(const AudioFormat& format, int sampleRate = 176400) {
  assert(formatLooksDsdPcmFallbackRequest(format, sampleRate));
}

bool jsonContains(const std::string& json, const std::string& needle) {
  return json.find(needle) != std::string::npos;
}

int32_t floatToSignedInt(double sample, int bits) {
  const double clamped = std::clamp(sample, -1.0, 1.0);
  if (bits == 16) {
    return static_cast<int32_t>(std::clamp(std::llround(clamped * 32768.0), -32768LL, 32767LL));
  }
  if (bits == 24) {
    return static_cast<int32_t>(std::clamp(std::llround(clamped * 8388608.0), -8388608LL, 8388607LL));
  }
  return static_cast<int32_t>(std::clamp(std::llround(clamped * 2147483648.0), -2147483648LL, 2147483647LL));
}

void writeSample(double sample, AudioSampleFormat format, uint8_t* output) {
  switch (format) {
    case AudioSampleFormat::Int16Interleaved: {
      const int16_t value = static_cast<int16_t>(floatToSignedInt(sample, 16));
      std::memcpy(output, &value, sizeof(value));
      break;
    }
    case AudioSampleFormat::Int24Interleaved: {
      const auto value = static_cast<uint32_t>(floatToSignedInt(sample, 24));
      output[0] = static_cast<uint8_t>(value & 0xff);
      output[1] = static_cast<uint8_t>((value >> 8) & 0xff);
      output[2] = static_cast<uint8_t>((value >> 16) & 0xff);
      break;
    }
    case AudioSampleFormat::Int24In32Interleaved: {
      const int32_t value = static_cast<int32_t>(static_cast<uint32_t>(floatToSignedInt(sample, 24)) << 8);
      std::memcpy(output, &value, sizeof(value));
      break;
    }
    case AudioSampleFormat::Int32Interleaved: {
      const int32_t value = floatToSignedInt(sample, 32);
      std::memcpy(output, &value, sizeof(value));
      break;
    }
    case AudioSampleFormat::Float32Interleaved:
    default: {
      const float value = static_cast<float>(sample);
      std::memcpy(output, &value, sizeof(value));
      break;
    }
  }
}

int32_t signed24FromBytes(uint8_t low, uint8_t mid, uint8_t high) {
  int32_t value = static_cast<int32_t>(low) | (static_cast<int32_t>(mid) << 8) |
                  (static_cast<int32_t>(high) << 16);
  if ((value & 0x800000) != 0) value |= ~0x00ffffff;
  return value;
}

float signedSampleToFloat(int32_t value, double scale) {
  return static_cast<float>(std::clamp(static_cast<double>(value) / scale, -1.0, 1.0));
}

void typedPcmToFloat(const PcmBlock& block, std::vector<float>* output) {
  if (!block.data || !output || block.frames == 0 || block.format.channelCount <= 0) return;
  const size_t channels = static_cast<size_t>(std::max(1, block.format.channelCount));
  const size_t samples = block.frames * channels;
  if (output->size() < samples) output->resize(samples, 0.0f);

  switch (block.format.sampleFormat) {
    case AudioSampleFormat::Int16Interleaved: {
      const auto* input = reinterpret_cast<const int16_t*>(block.data);
      for (size_t i = 0; i < samples; ++i) (*output)[i] = signedSampleToFloat(input[i], 32768.0);
      break;
    }
    case AudioSampleFormat::Int24Interleaved: {
      for (size_t i = 0; i < samples; ++i) {
        const size_t offset = i * 3;
        (*output)[i] =
            signedSampleToFloat(signed24FromBytes(block.data[offset], block.data[offset + 1], block.data[offset + 2]), 8388608.0);
      }
      break;
    }
    case AudioSampleFormat::Int24In32Interleaved: {
      const auto* input = reinterpret_cast<const int32_t*>(block.data);
      for (size_t i = 0; i < samples; ++i) (*output)[i] = signedSampleToFloat(input[i] >> 8, 8388608.0);
      break;
    }
    case AudioSampleFormat::Int32Interleaved: {
      const auto* input = reinterpret_cast<const int32_t*>(block.data);
      for (size_t i = 0; i < samples; ++i) (*output)[i] = signedSampleToFloat(input[i], 2147483648.0);
      break;
    }
    case AudioSampleFormat::Float32Interleaved:
    default: {
      const auto* input = reinterpret_cast<const float*>(block.data);
      std::copy(input, input + samples, output->begin());
      break;
    }
  }
}

bool waitUntil(const std::function<bool()>& predicate, int timeoutMs = 1500) {
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(timeoutMs);
  while (std::chrono::steady_clock::now() < deadline) {
    if (predicate()) return true;
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
  }
  return predicate();
}

bool waitForStartedBackendCount(size_t count, int timeoutMs = 1500) {
  return waitUntil(
      [count] {
        const auto snapshots = g_backendRegistry.snapshots();
        return snapshots.size() >= count && snapshots[count - 1].started && !snapshots[count - 1].closed;
      },
      timeoutMs);
}

std::shared_ptr<BackendState> waitForLatestStartedBackendState(int timeoutMs = 1500) {
  std::shared_ptr<BackendState> started;
  const bool ready = waitUntil(
      [&started] {
        started = g_backendRegistry.latestStarted();
        return static_cast<bool>(started);
      },
      timeoutMs);
  return ready ? started : nullptr;
}

std::vector<float> renderBackendFrames(const std::shared_ptr<BackendState>& state, size_t frames = 256) {
  assert(state);
  assert(state->openedFormat.channelCount > 0);
  const size_t channels = static_cast<size_t>(std::max(1, state->openedFormat.channelCount));
  std::vector<float> buffer(frames * channels, 0.0f);
  std::vector<uint8_t> typedBuffer(frames * audioFormatBytesPerFrame(state->openedFormat));

  RenderCallback render;
  TypedRenderCallback typedRender;
  {
    std::lock_guard lock(g_backendRegistry.mutex);
    render = state->render;
    typedRender = state->typedRender;
  }

  bool renderedTyped = false;
  if (typedRender && !typedBuffer.empty()) {
    PcmBlock block;
    block.format = state->openedFormat;
    block.data = typedBuffer.data();
    block.frames = frames;
    block.byteSize = typedBuffer.size();
    renderedTyped = typedRender(block) > 0;
    if (renderedTyped) {
      typedPcmToFloat(block, &buffer);
      std::lock_guard lock(g_backendRegistry.mutex);
      ++state->typedRenderCalls;
    }
  }
  if (!renderedTyped) {
    assert(render);
    render(buffer.data(), frames);
    std::lock_guard lock(g_backendRegistry.mutex);
    ++state->floatRenderCalls;
  }

  return buffer;
}

std::vector<uint8_t> renderBackendTypedBytes(
    const std::shared_ptr<BackendState>& state,
    size_t frames) {
  assert(state);
  const size_t bytesPerFrame = audioFormatBytesPerFrame(state->openedFormat);
  assert(bytesPerFrame > 0);
  std::vector<uint8_t> bytes(frames * bytesPerFrame, 0);
  TypedRenderCallback typedRender;
  {
    std::lock_guard lock(g_backendRegistry.mutex);
    typedRender = state->typedRender;
  }
  assert(typedRender);
  PcmBlock block;
  block.format = state->openedFormat;
  block.data = bytes.data();
  block.frames = frames;
  block.byteSize = bytes.size();
  assert(typedRender(block) > 0);
  return bytes;
}

void pumpBackend(const std::shared_ptr<BackendState>& state, size_t iterations, size_t frames = 256) {
  assert(state);
  for (size_t i = 0; i < iterations; ++i) {
    renderBackendFrames(state, frames);
    std::this_thread::sleep_for(std::chrono::milliseconds(2));
  }
}

class FakeOutputBackend final : public IOutputBackend {
 public:
  explicit FakeOutputBackend(std::string backendId)
      : state_(std::make_shared<BackendState>()) {
    state_->backendId = std::move(backendId);
    g_backendRegistry.registerState(state_);
  }

  const char* id() const override {
    return state_->backendId.c_str();
  }

  void setUsbPcmPolicy(std::shared_ptr<UsbPcmPolicy> policy) override { usbPolicy_ = std::move(policy); }
  void setUsbDirectHost(std::shared_ptr<UsbDirectHost> host) override { directHost_ = std::move(host); }
  ~FakeOutputBackend() override { if (usbLease_ && usbPolicy_) usbPolicy_->release(); releaseDirect(); }

  bool open(const std::string& deviceId, const AudioFormat& requestedFormat, std::string* error) override {
    std::lock_guard lock(g_backendRegistry.mutex);
    ++state_->openCalls;
    state_->started = false;
    state_->stopped = false;
    state_->closed = false;
    state_->requestedFormat = requestedFormat;
    if ((state_->backendId == "wasapi-exclusive" || state_->backendId == "asio") && g_fakeTopologyOpenFailures.load() > 0) {
      g_fakeTopologyOpenFailures.fetch_sub(1);
      if (error) *error = "fake WASAPI topology open failure";
      return false;
    }
    if (deviceId == kMissingDsdProxyDeviceId) {
      state_->info.deviceName = deviceId;
      state_->info.actualDeviceName = deviceId;
      if (error) *error = "Fake DSD proxy device is not installed";
      return false;
    }
    if (state_->outputConfig.usbPcmPassthrough) {
      if (!usbPolicy_ || usbPolicy_->acquire(deviceId, requestedFormat, error) <= 0) return false;
      usbLease_ = true;
    }
    if (state_->backendId == "usb-direct") {
      assert(directHost_); // The pipeline must forward its per-engine host to the backend.
      const auto acquired = directHost_->acquire(deviceId, requestedFormat);
      if (acquired.find("error") != std::string::npos) { if (error) *error = acquired; return false; }
      directLease_ = true;
      const auto configured = directHost_->configure(0, requestedFormat.sampleRate);
      if (!configured.empty()) { if (error) *error = configured; return false; }
    }
    AudioFormat opened = requestedFormat;
    if (formatLooksDopCarrier(requestedFormat) && g_maxDopCarrierSampleRate.load() > 0 &&
        requestedFormat.sampleRate > g_maxDopCarrierSampleRate.load()) {
      if (error) *error = "fake DoP rate unsupported";
      return false;
    }
    if (formatLooksDsdSourceRequest(requestedFormat) && g_maxNativeDsdSampleRate.load() > 0 &&
        requestedFormat.sampleRate > g_maxNativeDsdSampleRate.load()) {
      if (error) *error = "fake Native DSD rate unsupported";
      return false;
    }
    if (formatLooksDopCarrier(requestedFormat)) {
      opened = requestedFormat;
      if (g_fakeDopBehavior == FakeDopBehavior::Mismatch) {
        opened.sampleFormat = AudioSampleFormat::Int24In32Interleaved;
      }
    } else if (formatLooksDsdSourceRequest(requestedFormat)) {
      if (g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::Proven ||
          g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::CandidateAfterStart) {
        opened = requestedFormat;
      } else if (g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::AlsaTransportRate) {
        opened = requestedFormat;
        opened.sampleRate = requestedFormat.sampleRate / 8;
      } else if (g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::Mismatch) {
        opened = requestedFormat;
        opened.sampleFormat = AudioSampleFormat::Float32Interleaved;
        opened.bitDepth = 32;
      } else {
        opened = makePcmFormat(requestedFormat.sampleRate / 16, 2, 32, AudioSampleFormat::Float32Interleaved);
      }
    } else {
      opened = requestedFormat;
      if (g_negotiatedPcmSampleRate.load() > 0) opened.sampleRate = g_negotiatedPcmSampleRate.load();
    }
    state_->openedFormat = opened;

    OutputInfo info;
    info.exclusive = state_->backendId == "wasapi-exclusive" || state_->backendId == "usb-direct" ||
                     (state_->backendId == "alsa" && deviceId.starts_with("hw:"));
    info.supportsOutputPerfect =
        state_->backendId == "wasapi-exclusive" || state_->backendId == "asio" || state_->backendId == "alsa";
    info.backend = state_->backendId;
    info.actualBackend = state_->backendId;
    info.deviceName = deviceId.empty() ? "Test Device" : deviceId;
    info.actualDeviceName = info.deviceName;
    info.driverName = "Test Driver";
    info.actualDriverName = info.driverName;
    info.outputSampleRate = opened.sampleRate;
    info.outputBitDepth = opened.bitDepth;
    info.actualSampleRate = opened.sampleRate;
    info.actualBitDepth = opened.bitDepth;
    info.actualChannels = opened.channelCount;
    info.actualOutputFormat = sampleFormatToString(opened.sampleFormat);
    info.requestedSampleRate = requestedFormat.sampleRate;
    info.requestedSampleFormat = sampleFormatToString(requestedFormat.sampleFormat);
    info.bufferSizeFrames = state_->outputConfig.preferredBufferSize == 0
                                ? 256
                                : static_cast<int>(state_->outputConfig.preferredBufferSize);
    info.latencyFrames = info.bufferSizeFrames;
    info.driverDopCapable = formatLooksDopCarrier(requestedFormat);
    info.driverDopCarrierSampleRates = {176400, 192000, 352800, 384000, 705600, 768000, 1411200, 1536000};
    info.driverDopCarrierFormats = {"int24", "int24-in32"};
    info.driverNativeDsdCapable = state_->backendId == "asio" || state_->backendId == "alsa";
    info.driverNativeDsdSampleRates = {kDsd64Rate, kDsd128Rate, kDsd256Rate, kDsd512Rate};
    info.channelRoutingMode = "auto";
    info.usbPcmPreferenceAccepted = state_->outputConfig.usbPcmPassthrough;
    info.usbPcmFormatMatched = info.usbPcmPreferenceAccepted;
    state_->info = info;
    return true;
  }

  bool setOutputConfig(const OutputConfig& config, std::string* error) override {
    (void)error;
    std::lock_guard lock(g_backendRegistry.mutex);
    ++state_->setOutputConfigCalls;
    state_->outputConfig = config;
    state_->info.channelRoutingMode = channelRoutingModeToString(config.routingMode);
    return true;
  }

  bool start(RenderCallback callback, OutputEventCallback eventCallback, std::string* error) override {
    std::unique_lock lock(g_backendRegistry.mutex);
    ++state_->startCalls;
    if ((state_->backendId == "wasapi-exclusive" || state_->backendId == "asio") && g_fakeTopologyStartFailures.load() > 0) {
      g_fakeTopologyStartFailures.fetch_sub(1);
      if (error) *error = "fake WASAPI topology start failure";
      return false;
    }
    state_->render = std::move(callback);
    state_->typedRender = nullptr;
    state_->event = std::move(eventCallback);
    state_->started = true;
    state_->typedStarted = false;
    if (state_->backendId == "wasapi-exclusive" && g_fakeTopologyDeviceInvalidated.exchange(false)) {
      const auto event = state_->event;
      lock.unlock();
      event(OutputBackendEvent::DeviceInvalidated, "fake WASAPI device invalidated");
      if (error) *error = "fake WASAPI device invalidated";
      return false;
    }
    return true;
  }

  bool startTyped(
      TypedRenderCallback callback,
      RenderCallback fallbackCallback,
      OutputEventCallback eventCallback,
      std::string* error) override {
    std::unique_lock lock(g_backendRegistry.mutex);
    ++state_->startCalls;
    if ((state_->backendId == "wasapi-exclusive" || state_->backendId == "asio") && g_fakeTopologyStartFailures.load() > 0) {
      g_fakeTopologyStartFailures.fetch_sub(1);
      if (error) *error = "fake WASAPI topology start failure";
      return false;
    }
    state_->typedRender = std::move(callback);
    state_->render = std::move(fallbackCallback);
    state_->event = std::move(eventCallback);
    state_->started = true;
    state_->typedStarted = true;
    if (const auto frames = g_renderFramesDuringStart.load()) {
      lock.unlock();
      // DSD frames are one byte per channel; the float view would over-read.
      if (isDsdSampleFormat(state_->openedFormat.sampleFormat)) {
        renderBackendTypedBytes(state_, frames);
      } else {
        renderBackendFrames(state_, frames);
      }
      lock.lock();
    }
    if (state_->backendId == "wasapi-exclusive" && g_fakeTopologyDeviceInvalidated.exchange(false)) {
      const auto event = state_->event;
      lock.unlock();
      event(OutputBackendEvent::DeviceInvalidated, "fake WASAPI device invalidated");
      if (error) *error = "fake WASAPI device invalidated";
      return false;
    }
    return true;
  }

  void stop() override {
    std::lock_guard lock(g_backendRegistry.mutex);
    ++state_->stopCalls;
    state_->stopped = true;
  }

  void close() override {
    std::lock_guard lock(g_backendRegistry.mutex);
    ++state_->closeCalls;
    state_->closed = true;
    if (usbLease_ && usbPolicy_) usbPolicy_->release();
    usbLease_ = false;
    releaseDirect();
  }

  AudioFormat outputFormat() const override {
    std::lock_guard lock(g_backendRegistry.mutex);
    return state_->openedFormat;
  }

  OutputInfo outputInfo() const override {
    std::lock_guard lock(g_backendRegistry.mutex);
    auto info = state_->info;
    if (usbLease_ && usbPolicy_ && !usbPolicy_->valid()) info.usbPcmInvalid = true;
    return info;
  }

  DopRuntimeFacts dopRuntimeFacts() const override {
    std::lock_guard lock(g_backendRegistry.mutex);
    DopRuntimeFacts facts;
    if (!formatLooksDopCarrier(state_->requestedFormat)) return facts;

    facts.candidateFormat = state_->requestedFormat;
    facts.explicitlyCapable = true;
    if ((g_fakeDopBehavior == FakeDopBehavior::CandidateUntilStart && !state_->started) ||
        g_fakeDopBehavior == FakeDopBehavior::CandidateAfterStart) {
      facts.state = DopRuntimeFactState::Candidate;
      facts.reason = "DoP carrier candidate selected; waiting for runtime confirmation";
      return facts;
    }
    if (g_fakeDopBehavior == FakeDopBehavior::Unproven) {
      facts.actualFormat = state_->openedFormat;
      facts.state = DopRuntimeFactState::Unproven;
      facts.reason = "DoP backend could not prove passthrough";
      return facts;
    }
    if (!formatLooksDopCarrier(state_->openedFormat)) {
      facts.state = DopRuntimeFactState::Unproven;
      facts.reason = "DoP backend could not prove passthrough";
      return facts;
    }

    facts.actualFormat = state_->openedFormat;
    if (!pcmFormatsExactMatch(facts.candidateFormat, facts.actualFormat)) {
      facts.state = DopRuntimeFactState::Mismatch;
      facts.reason = "DoP carrier mismatch";
      return facts;
    }

    facts.state = DopRuntimeFactState::Proven;
    facts.reason = "Fake backend accepted an exact DoP carrier";
    return facts;
  }

  NativeDsdRuntimeFacts nativeDsdRuntimeFacts() const override {
    std::lock_guard lock(g_backendRegistry.mutex);
    NativeDsdRuntimeFacts facts;
    if (!formatLooksDsdSourceRequest(state_->requestedFormat)) {
      return unsupportedNativeDsdRuntimeFacts("No Native DSD stream was requested");
    }
    facts.requestedDsdRate = state_->requestedFormat.sampleRate;
    facts.channelCount = state_->requestedFormat.channelCount;
    facts.explicitlyCapable = state_->backendId == "asio" || state_->backendId == "alsa" || state_->backendId == "usb-direct";
    facts.advertisedSampleRates = {kDsd64Rate, kDsd128Rate, kDsd256Rate, kDsd512Rate};
    if (!facts.explicitlyCapable || g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::Unsupported) {
      facts.state = NativeDsdRuntimeFactState::Unsupported;
      facts.reason = "Fake ASIO backend does not advertise Native DSD support";
      return facts;
    }
    if (!isDsdSampleFormat(state_->openedFormat.sampleFormat)) {
      facts.state = NativeDsdRuntimeFactState::Mismatch;
      facts.actualDsdRate = state_->openedFormat.sampleRate >= kDsd64Rate ? state_->openedFormat.sampleRate : 0;
      facts.reason = "Fake ASIO runtime sample type is not Native DSD";
      return facts;
    }
    if (g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::AlsaTransportRate) {
      facts.state = NativeDsdRuntimeFactState::Proven;
      facts.actualDsdRate = facts.requestedDsdRate;
      facts.reason = "Fake ALSA Native DSD stream started with a matching runtime bit-clock";
      return facts;
    }
    if (!dsdFormatsExactMatch(state_->requestedFormat, state_->openedFormat)) {
      facts.state = NativeDsdRuntimeFactState::Mismatch;
      facts.actualDsdRate = state_->openedFormat.sampleRate;
      facts.reason = "Fake ASIO actual Native DSD format does not exactly match the negotiated format";
      return facts;
    }
    if (g_fakeNativeDsdBehavior == FakeNativeDsdBehavior::CandidateAfterStart) {
      facts.state = NativeDsdRuntimeFactState::Candidate;
      facts.actualDsdRate = facts.requestedDsdRate;
      facts.reason = "Fake Native DSD stream is waiting for runtime lock confirmation";
      return facts;
    }
    facts.state = NativeDsdRuntimeFactState::Proven;
    facts.actualDsdRate = facts.requestedDsdRate;
    facts.reason = "Fake ASIO Native DSD stream started with a matching runtime rate";
    return facts;
  }

  std::string deviceName() const override {
    std::lock_guard lock(g_backendRegistry.mutex);
    return state_->info.deviceName;
  }

 private:
  std::shared_ptr<UsbPcmPolicy> usbPolicy_;
  bool usbLease_ = false;
  std::shared_ptr<UsbDirectHost> directHost_;
  bool directLease_ = false;
  void releaseDirect() {
    if (directLease_) { directHost_->restore(); directHost_->release(); directLease_ = false; }
  }
  std::shared_ptr<BackendState> state_;
};

struct TrackProfile {
  AudioStreamInfo stream;
  AudioFormat defaultOutput;
  size_t totalFrames = 8192;
  float sampleValue = 0.25f;
};

// Raw, varying samples include low integer bits that a Float32 round-trip loses.
void writeTypedGaplessSample(
    const std::string& source, AudioSampleFormat format, size_t frame, size_t channel, uint8_t* output) {
  const uint32_t ordinal = static_cast<uint32_t>(frame * 2 + channel +
      (source.find("-next") != std::string::npos ? 17003 : 0));
  uint32_t bits = ordinal * 100003u + 12345u;
  if (format == AudioSampleFormat::Float32Interleaved) {
    bits = 0x3e000000u | (bits & 0x007fffffu) | ((ordinal & 1u) << 31);
  } else if (format == AudioSampleFormat::Int24In32Interleaved) {
    bits <<= 8;
  }
  for (size_t byte = 0; byte < audioSampleFormatBytes(format); ++byte) {
    output[byte] = static_cast<uint8_t>(bits >> (byte * 8));
  }
}

TrackProfile buildTrackProfile(const std::string& source) {
  TrackProfile profile;
  profile.stream.source = source;
  profile.stream.durationSeconds = 30.0;
  profile.stream.sourceLossless = true;
  if ((source.size() >= 4 && source.substr(source.size() - 4) == ".dsf") || source.find(".iso") != std::string::npos) {
    const bool isDsd512 = source.find("dsd512") != std::string::npos;
    const bool isDsd256 = source.find("dsd256") != std::string::npos;
    const bool isDsd128 = source.find("dsd128") != std::string::npos;
    const int dsdSampleRate = isDsd512 ? kDsd512Rate : (isDsd256 ? kDsd256Rate : (isDsd128 ? kDsd128Rate : kDsd64Rate));
    const int dsdRate = isDsd512 ? 512 : (isDsd256 ? 256 : (isDsd128 ? 128 : 64));
    profile.stream.codec = "dsd";
    profile.stream.sourceFormat.sampleRate = dsdSampleRate;
    profile.stream.sourceFormat.channelCount = 2;
    profile.stream.sourceFormat.bitDepth = 1;
    profile.stream.sourceFormat.sampleFormat = AudioSampleFormat::Float32Interleaved;
    profile.stream.decodedFormat = makePcmFormat(dsdSampleRate / 16, 2, 32, AudioSampleFormat::Float32Interleaved);
    profile.stream.isDsd = true;
    profile.stream.dsdMode = DsdMode::Pcm;
    profile.stream.dsdRate = dsdRate;
    profile.defaultOutput = profile.stream.decodedFormat;
    profile.sampleValue = 0.5f;
    return profile;
  }

  profile.stream.codec = "flac";
  profile.stream.sourceFormat =
      source.find("pcm-192k") != std::string::npos
          ? makePcmFormat(192000, 2, 24, AudioSampleFormat::Int24Interleaved)
          : makePcmFormat(44100, 2, 24, AudioSampleFormat::Int24Interleaved);
  if (source.find("pcm-mono-16") != std::string::npos) {
    profile.stream.sourceFormat = makePcmFormat(48000, 1, 16, AudioSampleFormat::Int16Interleaved);
  } else if (source.find("pcm-surround") != std::string::npos) {
    profile.stream.sourceFormat = makePcmFormat(96000, 6, 24, AudioSampleFormat::Int24Interleaved);
  } else if (source.find("pcm-88k") != std::string::npos) {
    profile.stream.sourceFormat.sampleRate = 88200;
  } else if (source.find("pcm-48k") != std::string::npos) {
    profile.stream.sourceFormat.sampleRate = 48000;
  } else if (source.find("pcm-float") != std::string::npos) {
    profile.stream.sourceFormat = makePcmFormat(44100, 2, 32, AudioSampleFormat::Float32Interleaved);
  }
  profile.stream.decodedFormat = profile.stream.sourceFormat;
  profile.defaultOutput = profile.stream.decodedFormat;
  profile.totalFrames = 65536;
  profile.sampleValue = 0.25f;
  if (source.find("fractional-duration-") != std::string::npos) {
    profile.stream.durationSeconds = source.find("-current") != std::string::npos
        ? 338.040123456789 : 298.701234567891;
    profile.totalFrames = static_cast<uint64_t>(profile.stream.durationSeconds * 44100);
  }
  if (source.find("typed-gapless-") != std::string::npos) {
    if (source.find("-s16-") != std::string::npos) {
      profile.stream.sourceFormat = makePcmFormat(44100, 2, 16, AudioSampleFormat::Int16Interleaved);
    } else if (source.find("-s24in32-") != std::string::npos) {
      profile.stream.sourceFormat = makePcmFormat(44100, 2, 24, AudioSampleFormat::Int24In32Interleaved);
    } else if (source.find("-s32-") != std::string::npos) {
      profile.stream.sourceFormat = makePcmFormat(44100, 2, 32, AudioSampleFormat::Int32Interleaved);
    } else if (source.find("-f32-") != std::string::npos) {
      profile.stream.sourceFormat = makePcmFormat(44100, 2, 32, AudioSampleFormat::Float32Interleaved);
    }
    if (source.find("-192k-") != std::string::npos) profile.stream.sourceFormat.sampleRate = 192000;
    profile.stream.decodedFormat = profile.stream.sourceFormat;
    profile.defaultOutput = profile.stream.decodedFormat;
    profile.totalFrames = source.find("-current") != std::string::npos ? 1031 : 8193;
    profile.stream.durationSeconds = static_cast<double>(profile.totalFrames) / profile.defaultOutput.sampleRate;
    return profile;
  }
  if (source.find("empty-track") != std::string::npos) {
    profile.totalFrames = 0;
    profile.stream.durationSeconds = 0.0;
  } else if (source.find("exclusive-live") != std::string::npos) {
    profile.stream.durationSeconds = 0.0;
  } else if (source.find("crossfade-current") != std::string::npos ||
             source.find("auto-promote-current") != std::string::npos) {
    profile.stream.durationSeconds = 0.08;
    profile.totalFrames = 4096;
    profile.sampleValue = 0.25f;
  } else if (source.find("crossfade-next") != std::string::npos ||
             source.find("auto-promote-next") != std::string::npos) {
    profile.stream.durationSeconds = 0.20;
    profile.totalFrames = 8192;
    profile.sampleValue = 0.75f;
  }
  return profile;
}

class EngineHarness {
 public:
  EngineHarness(
      std::string fixtureName = "twilight-phase6d-runtime-reroute-dsd64.dsf",
      int sampleRate = kDsd64Rate)
      : dsdPath_(std::filesystem::temp_directory_path() / fixtureName),
        dsdSampleRate_(sampleRate) {
    dsdPathString_ = dsdPath_.string();
    g_backendRegistry.reset();
    g_fakeDopBehavior = FakeDopBehavior::Proven;
    g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Proven;
    g_fakeTopologyOpenFailures = 0;
    g_fakeTopologyStartFailures = 0;
    g_fakeTopologyDeviceInvalidated = false;
    g_renderFramesDuringStart = 0;
    g_maxNativeDsdSampleRate = 0;
    g_maxDopCarrierSampleRate = 0;
    g_negotiatedPcmSampleRate = 0;
    engine_.setOutputBackend("wasapi-exclusive");
  }

  ~EngineHarness() {
    engine_.stop();
    g_fakeDopBehavior = FakeDopBehavior::Proven;
    g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Proven;
    g_fakeTopologyOpenFailures = 0;
    g_fakeTopologyStartFailures = 0;
    g_fakeTopologyDeviceInvalidated = false;
    g_renderFramesDuringStart = 0;
    g_maxNativeDsdSampleRate = 0;
    g_maxDopCarrierSampleRate = 0;
    g_negotiatedPcmSampleRate = 0;
    g_decodeFirstReadDelayMs = 0;
    g_decodeEveryReadDelayMs = 0;
    std::error_code ignored;
    if (dsdFixtureCreated_) std::filesystem::remove(dsdPath_, ignored);
  }

  TwilightAudioEngine& engine() { return engine_; }
  const std::string& dsdPath() const {
    // PCM-only cases need neither a DSD file nor permission to create one.
    // DSD cases still use the original Temp path and must successfully write it.
    if (!dsdFixtureCreated_) {
      writeDsfFixture(dsdPathString_, dsdSampleRate_);
      dsdFixtureCreated_ = true;
    }
    return dsdPathString_;
  }

 private:
  TwilightAudioEngine engine_;
  std::filesystem::path dsdPath_;
  std::string dsdPathString_;
  int dsdSampleRate_;
  mutable bool dsdFixtureCreated_ = false;
};

void assertLatestPlaybackContains(TwilightAudioEngine& engine, const std::string& needle) {
  const std::string json = engine.getPlaybackInfoJson();
  if (!jsonContains(json, needle)) {
    std::fprintf(stderr, "Missing playback JSON fragment: %s\nPlayback JSON: %s\n", needle.c_str(), json.c_str());
  }
  assert(jsonContains(json, needle));
}

double playbackJsonNumber(const std::string& json, const std::string& key) {
  const std::string marker = "\"" + key + "\":";
  const size_t start = json.find(marker);
  assert(start != std::string::npos);
  const size_t valueStart = start + marker.size();
  const size_t valueEnd = json.find_first_of(",}", valueStart);
  assert(valueEnd != std::string::npos);
  return std::stod(json.substr(valueStart, valueEnd - valueStart));
}

float dopCarrierFloat(uint8_t first, uint8_t second, uint8_t marker) {
  int32_t value = static_cast<int32_t>(first) |
                  (static_cast<int32_t>(second) << 8) |
                  (static_cast<int32_t>(marker) << 16);
  if ((value & 0x800000) != 0) value |= ~0x00ffffff;
  return static_cast<float>(static_cast<double>(value) / 8388608.0);
}

bool bufferHasSampleAbove(const std::vector<float>& samples, float threshold);

// A DSP configuration that keeps the Float32 path engaged without touching the
// signal level. The passthrough gate judges each module by what it would do, so
// an enabled-but-flat equalizer is transparent and would leave these tests on
// the typed passthrough path, where software volume is not applied at all. A
// ReplayGain stage with no tags and no offsets resolves to exactly 0 dB, so the
// amplitude assertions below still measure software volume alone.
constexpr const char* kUnityGainProcessingConfigJson =
    "{\"dspEnabled\":true,\"volumeNormalization\":\"track\","
    "\"replayGainPreamp\":0,\"replayGainFallback\":0}";

void testResamplerStatusUsesTheCurrentDecodeStream() {
  for (const int targetRate : {0, 96000}) {
    g_backendRegistry.reset();
    AudioPipeline pipeline;
    std::string error;
    const std::string processing = std::string("{\"dspEnabled\":true,\"resamplerQuality\":\"soxrVhq\",\"outputStage\":{\"resamplerQuality\":\"soxrVhq\",\"targetSampleRate\":") +
        std::to_string(targetRate) + "}}";
    const std::string state = std::string("{\"revision\":1,\"processing\":") + processing +
        ",\"graph\":{\"version\":2,\"nodes\":[],\"outputStage\":{\"resamplerQuality\":\"soxrVhq\",\"targetSampleRate\":" +
        std::to_string(targetRate) + "}}}";
    assert(pipeline.applyDspState(1, state, &error));
    assert(pipeline.play("resampler-observation.flac", 0.0, "wasapi-exclusive", "auto", 1.0,
        processing, &error) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState();
    assert(backend);
    renderBackendFrames(backend, 128);
    const std::string json = pipeline.dspGraphStatusJson();
    assert(json.find(targetRate ? "\"effectiveResampler\":\"swr\"" : "\"effectiveResampler\":\"none\"") != std::string::npos);
    assert(json.find(targetRate ? "\"resampled\":true" : "\"resampled\":false") != std::string::npos);
    assert(json.find("\"effectiveResamplerQuality\":\"ultra\"") != std::string::npos);
    assert(json.find("\"effectiveResamplerFallback\":true") != std::string::npos);
    pipeline.stop();
  }
}

void testResamplerPhaseStatusSeparatesRequestFromActiveFilter() {
  for (const int targetRate : {0, 96000}) {
    for (const auto* phase : {"linear", "minimum", "linear-smooth", "minimum-smooth"}) {
      g_backendRegistry.reset();
      AudioPipeline pipeline;
      std::string error;
      const std::string stage = std::string("{\"resamplerQuality\":\"high\",\"resamplerPhase\":\"") + phase +
          "\",\"targetSampleRate\":" + std::to_string(targetRate) + "}";
      const std::string processing = "{\"dspEnabled\":true,\"outputStage\":" + stage + "}";
      const std::string state = "{\"revision\":1,\"processing\":" + processing +
          ",\"graph\":{\"version\":2,\"nodes\":[],\"outputStage\":" + stage + "}}";
      assert(pipeline.applyDspState(1, state, &error));
      assert(pipeline.play("phase-observation.flac", 0.0, "wasapi-exclusive", "auto", 1.0,
          processing, &error) == TAE_RESULT_OK);
      auto backend = waitForLatestStartedBackendState(); assert(backend);
      renderBackendFrames(backend, 128);
      const auto status = pipeline.dspGraphStatusJson();
      const bool smooth = std::string(phase).find("smooth") != std::string::npos;
      const std::string effective = targetRate ? (smooth ? "\"linear-smooth\"" : "\"linear\"") : "null";
      assert(status.find("\"effectiveResamplerPhase\":" + effective) != std::string::npos);
      const bool fallback = targetRate && std::string(phase).find("minimum") != std::string::npos;
      assert(status.find(std::string("\"effectiveResamplerPhaseFallback\":") + (fallback ? "true" : "false")) != std::string::npos);
      pipeline.stop();
      const auto stopped = pipeline.dspGraphStatusJson();
      assert(stopped.find("\"effectiveResamplerPhase\":null") != std::string::npos);
      assert(stopped.find("\"effectiveResamplerPhaseFallback\":false") != std::string::npos);
    }
  }
}

void testVolumeCommandAppliesAtRenderBoundary() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  assert(
      pipeline.play(
          "volume-boundary.flac",
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          kUnityGainProcessingConfigJson,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  const PipelineStatus before = pipeline.status();
  pipeline.setVolume(0.4);
  const PipelineStatus accepted = pipeline.status();
  assert(accepted.requestedConfigRevision > before.requestedConfigRevision);
  assert(accepted.appliedConfigRevision == before.appliedConfigRevision);
  assert(accepted.requestedConfigRevision > accepted.appliedConfigRevision);

  renderBackendFrames(backend, 128);
  const PipelineStatus applied = pipeline.status();
  assert(applied.appliedConfigRevision == accepted.requestedConfigRevision);
  pipeline.stop();
}

void testVolumeCommandStormCoalescesToNewestValue() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  assert(
      pipeline.play(
          "volume-command-storm.flac",
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          kUnityGainProcessingConfigJson,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  for (int i = 0; i < 128; ++i) {
    pipeline.setVolume(static_cast<double>(i) / 200.0);
  }
  pipeline.setVolume(0.37);
  const PipelineStatus accepted = pipeline.status();
  assert(accepted.requestedConfigRevision > accepted.appliedConfigRevision);

  std::vector<float> rendered;
  const bool renderedAudio = waitUntil([&] {
    rendered = renderBackendFrames(backend, 128);
    return bufferHasSampleAbove(rendered, 0.08f);
  });
  const PipelineStatus applied = pipeline.status();
  assert(applied.appliedConfigRevision == accepted.requestedConfigRevision);
  assert(renderedAudio);
  assert(!bufferHasSampleAbove(rendered, 0.10f));
  pipeline.stop();
}

void testDspGraphCommandAppliesAtRenderBoundary() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  assert(
      pipeline.play(
          "dsp-graph-boundary.flac",
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          "{\"dspEnabled\":true}",
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  const PipelineStatus before = pipeline.status();
  pipeline.setDspConfig("{\"dspEnabled\":true,\"crossfeedEnabled\":true,\"crossfeedStrength\":0.6}");
  const PipelineStatus accepted = pipeline.status();
  assert(accepted.requestedConfigRevision > before.requestedConfigRevision);
  assert(accepted.requestedConfigRevision > accepted.appliedConfigRevision);

  renderBackendFrames(backend, 128);
  const PipelineStatus applied = pipeline.status();
  assert(applied.appliedConfigRevision == accepted.requestedConfigRevision);
  pipeline.stop();
}

void testDspGraphEpochRetirementStaysBoundedAcrossOneThousandUpdates() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  assert(
      pipeline.play(
          "dsp-graph-retirement.flac",
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          "{\"dspEnabled\":true,\"fftEnabled\":false}",
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  const size_t vst3Before = Vst3BridgeProcessor::liveInstanceCountForTests();
#ifdef _WIN32
  // `twilight-vst3-host.exe` is a test-only controlled helper copied next to
  // this binary by CMake. It runs the production bridge protocol but does not
  // load a third-party module; real module coverage remains `smoke:vst3-msvc`.
  constexpr const wchar_t* kVst3HostExecutableName = L"twilight-vst3-host.exe";
  const size_t hostProcessBefore = countProcessesNamed(kVst3HostExecutableName);
  const size_t workingSetBefore = currentProcessWorkingSetBytes();
  size_t maxWorkingSet = workingSetBefore;
  size_t maxHostProcessCount = hostProcessBefore;
  bool observedFixtureHost = false;
#endif
  uint64_t previousEpoch = pipeline.appliedRenderDspEpochForTests();
  for (uint64_t revision = 1; revision <= 1000; ++revision) {
    const bool includeVst3 = revision % 100 == 0;
    const std::string nodes = includeVst3
                                  ? "[{\"id\":\"stress-vst3\",\"type\":\"vst3Plugin\",\"enabled\":true,"
                                    "\"params\":{\"vst3ModulePath\":\"Z:/missing/stress.vst3\","
                                    "\"vst3ClassId\":\"0123456789ABCDEF0123456789ABCDEF\"}}]"
                                  : "[{\"id\":\"balance\",\"type\":\"stereoField\",\"enabled\":true,"
                                    "\"params\":{\"balance\":0.25,\"width\":1.1}}]";
    const std::string state =
        "{\"revision\":" + std::to_string(revision) +
        ",\"processing\":{\"dspEnabled\":true,\"fftEnabled\":false,\"gapless\":true},"
        "\"sceneId\":\"retirement-stress\",\"graph\":{\"version\":2,\"nodes\":" + nodes + "}}";

    error.clear();
    assert(pipeline.applyDspState(revision, state, &error));
    assert(playbackJsonNumber(pipeline.dspGraphStatusJson(), "revision") <
           static_cast<double>(revision));

    renderBackendFrames(backend, 64);
    assert(playbackJsonNumber(pipeline.dspGraphStatusJson(), "revision") ==
           static_cast<double>(revision));
    assert(pipeline.appliedRenderDspEpochForTests() > previousEpoch);
    previousEpoch = pipeline.appliedRenderDspEpochForTests();
    assert(
        pipeline.renderDspGraphGenerationCountForTests() <=
        pipeline.maxRenderDspGraphGenerationCountForTests());
    assert(
        Vst3BridgeProcessor::liveInstanceCountForTests() <=
        vst3Before + pipeline.maxRenderDspGraphGenerationCountForTests() * 2 + 2);
#ifdef _WIN32
    const size_t hostProcessCount = countProcessesNamed(kVst3HostExecutableName);
    if (includeVst3) observedFixtureHost = observedFixtureHost || hostProcessCount > hostProcessBefore;
    assert(hostProcessCount <=
           hostProcessBefore + pipeline.maxRenderDspGraphGenerationCountForTests() + 1);
    maxHostProcessCount = std::max(maxHostProcessCount, hostProcessCount);
    maxWorkingSet = std::max(maxWorkingSet, currentProcessWorkingSetBytes());
#endif
  }

  error.clear();
  assert(pipeline.applyDspState(
      1001,
      "{\"revision\":1001,\"processing\":{\"dspEnabled\":true,\"fftEnabled\":false},"
      "\"sceneId\":\"retirement-stress\",\"graph\":{\"version\":2,\"nodes\":[]}}",
      &error));
  renderBackendFrames(backend, 64);
  (void)pipeline.dspGraphStatusJson();
  assert(Vst3BridgeProcessor::liveInstanceCountForTests() == vst3Before);
  pipeline.stop();
  assert(pipeline.renderDspGraphGenerationCountForTests() == 0);
#ifdef _WIN32
  assert(observedFixtureHost);
  assert(waitForProcessCountAtMost(kVst3HostExecutableName, hostProcessBefore));
  assert(maxWorkingSet <= workingSetBefore + kMaxDspGraphStressWorkingSetGrowthBytes);
  std::cout << "dsp-graph-stress workingSetBaselineBytes=" << workingSetBefore
            << " maxWorkingSetBytes=" << maxWorkingSet << " hostProcessesBaseline="
            << hostProcessBefore << " maxHostProcesses=" << maxHostProcessCount << '\n';
#endif
}

// ENG-1: retired decode streams used to be reclaimed only once the pipeline
// reached Stopped, so every manual skip / re-preload during a long session
// parked a live decoder + ring buffer until the user pressed stop. The render
// thread now ACKs a retirement epoch per callback and the control thread
// reclaims behind that ACK while playback keeps running.
void testStopAndSeekInterruptBlockedDecodeAndExposeLiveHealth() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  assert(pipeline.play("interruptible-read.flac", 0.0, "wasapi-exclusive", "auto", 0.5,
      kUnityGainProcessingConfigJson, &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([] { return g_blockedDecodeReaders.load() == 1; }));
  OutputInfo::Diagnostics health;
  pipeline.sampleDecodeHealth(health);
  assert(health.decodeHealthAvailable);
  assert(health.decodeRunning && !health.decodeEof && !health.decodeStopRequested);
  assert(health.decodeStage == "reading");
  assert(health.decodeProducedFrames == 4096);
  renderBackendFrames(backend, 256);
  pipeline.sampleDecodeHealth(health);
  assert(health.liveRenderedFrames == 256);
  assert(health.liveRenderCallbackCount > 0);
  assert(health.sourceConsumedFrames == 256);
  assert(health.outputProducedFrames == 256);
  // Drain the initial block while the decode worker is intentionally blocked.
  renderBackendFrames(backend, 3840);
  pipeline.sampleDecodeHealth(health);
  const auto consumed = health.sourceConsumedFrames;
  const auto empty = health.emptyOutputCount;
  const auto zero = health.zeroFilledFrames;
  renderBackendFrames(backend, 256);
  pipeline.sampleDecodeHealth(health);
  assert(health.sourceConsumedFrames == consumed);
  assert(health.emptyOutputCount == empty + 1);
  assert(health.zeroFilledFrames == zero + 256);
  assert(health.decodeRunning && !health.decodeEof && health.decodeBufferedFrames == 0);
  const auto seekStarted = std::chrono::steady_clock::now();
  assert(pipeline.seek(0.0, &error) == TAE_RESULT_OK);
  assert(std::chrono::steady_clock::now() - seekStarted < std::chrono::milliseconds(300));
  assert(waitUntil([] { return g_blockedDecodeReaders.load() == 1; }));
  const auto stopStarted = std::chrono::steady_clock::now();
  assert(pipeline.stop() == TAE_RESULT_OK);
  assert(std::chrono::steady_clock::now() - stopStarted < std::chrono::milliseconds(300));
  assert(g_blockedDecodeReaders.load() == 0);
}

void testRetiredDecodeStreamsAreReclaimedWhilePlaying() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  const auto item = [](int index) {
    QueueItem queueItem;
    queueItem.id = "reclaim-" + std::to_string(index);
    // "auto-promote-current" selects the short 4096-frame fake profile.
    queueItem.source = "auto-promote-current-" + std::to_string(index) + ".flac";
    queueItem.durationSeconds = 0.09;
    return queueItem;
  };
  // Exercise the Float32 gapless path here; typed PCM is covered separately.
  assert(
      pipeline.play(
          item(0),
          item(1),
          0.0,
          "wasapi-exclusive",
          "auto",
          0.5,
          "{\"dspEnabled\":true,\"fftEnabled\":false,\"gapless\":true}",
          true,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&pipeline] { return pipeline.status().preloadReady; }));
  assert(pipeline.retiredDecodeStreamCountForTests() == 0);

  constexpr int kTracks = 20;
  for (int index = 1; index <= kTracks; ++index) {
    renderBackendFrames(backend, 64);
    error.clear();
    // Manual-next path: the previous active stream is withdrawn from the
    // render pointers and parked as retired.
    assert(pipeline.skipToPreloaded(item(index), &error));
    assert(pipeline.status().state == PipelineState::Playing);
    assert(pipeline.retiredDecodeStreamCountForTests() == 1);

    // A control-thread sweep before any callback ran must keep holding it: the
    // in-flight callback may still be reading from that stream.
    (void)pipeline.status();
    assert(pipeline.retiredDecodeStreamCountForTests() == 1);

    // One callback samples the new epoch and ACKs it on exit; the next control
    // sweep reclaims without the transport ever leaving Playing.
    renderBackendFrames(backend, 64);
    (void)pipeline.status();
    assert(pipeline.retiredDecodeStreamCountForTests() == 0);
    assert(pipeline.status().state == PipelineState::Playing);

    error.clear();
    assert(pipeline.preloadNext(item(index + 1), &error));
    assert(waitUntil([&pipeline] { return pipeline.status().preloadReady; }));
  }

  // Re-arming a different upcoming item retires the previous preload stream
  // through the same gate.
  error.clear();
  assert(pipeline.preloadNext(item(kTracks + 5), &error));
  assert(pipeline.retiredDecodeStreamCountForTests() == 1);
  renderBackendFrames(backend, 64);
  (void)pipeline.status();
  assert(pipeline.retiredDecodeStreamCountForTests() == 0);
  assert(pipeline.status().state == PipelineState::Playing);

  pipeline.stop();
  assert(pipeline.retiredDecodeStreamCountForTests() == 0);
}

void testRemoteRecoveryKeepsQueuedFramesAndResumesAtNextSourceFrame() {
  for (const std::string source : {"http://test/read-failure.flac", "http://test/partial-read-failure.flac",
                                   "twilight-provider://audio/read-failure", "twilight-provider://audio/partial-read-failure"}) {
    g_backendRegistry.reset();
    g_injectedRemoteReadFailures = 1;
    AudioPipeline pipeline;
    std::string error;
    assert(pipeline.play(source, 0.0, "wasapi-exclusive", "auto", 0.5,
        kUnityGainProcessingConfigJson, &error) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState();
    assert(backend);
    size_t consumed = 0;
    while (consumed < 65536) {
      OutputInfo::Diagnostics health;
      assert(waitUntil([&] {
        pipeline.sampleDecodeHealth(health);
        return health.decodeHealthAvailable && health.decodeBufferedFrames >= 256;
      }));
      const auto samples = renderBackendFrames(backend, 256);
      for (size_t frame = 0; frame < 256; ++frame) {
        const float expected = (0.125f + static_cast<float>(consumed + frame) / 65536.0f) * 0.5f;
        assert(std::abs(samples[frame * 2] - expected) < 0.00001f);
        assert(std::abs(samples[frame * 2 + 1] - expected) < 0.00001f);
      }
      consumed += 256;
    }
    assert(g_injectedRemoteReadFailures == 0);
    assert(!pipeline.consumeDecodeError(&error));
    pipeline.stop();
  }
}

void testProviderReadFailureStopsAfterTwoReconnects() {
  g_backendRegistry.reset();
  g_injectedRemoteReadFailures = 4;
  AudioPipeline pipeline;
  std::string error;
  assert(pipeline.play("twilight-provider://audio/read-failure", 0.0, "wasapi-exclusive", "auto",
      0.5, kUnityGainProcessingConfigJson, &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  OutputInfo::Diagnostics health;
  assert(waitUntil([&] {
    pipeline.sampleDecodeHealth(health);
    return health.decodeStage == "exited";
  }));
  assert(!health.decodeEof && health.decodeBufferedFrames == 4096);
  assert(g_injectedRemoteReadFailures == 1);
  assert(!pipeline.consumeDecodeError(&error));
  for (int block = 0; block < 16; ++block) renderBackendFrames(backend, 256);
  assert(pipeline.consumeDecodeError(&error) && error == "Injected source read failure");
  assert(!pipeline.consumeDecodeError(&error));
  pipeline.stop();
  g_injectedRemoteReadFailures = 0;
}

void testReadFailureCannotPromotePreloadOrReportNormalEnd() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.loadQueue("[{\"id\":\"broken\",\"source\":\"read-failure.flac\"},"
      "{\"id\":\"next\",\"source\":\"healthy-next.flac\"}]", 0) == TAE_RESULT_OK);
  assert(engine.play("read-failure.flac", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  for (int block = 0; block < 16; ++block) renderBackendFrames(backend, 256);
  assert(waitUntil([&] { return engine.getPlaybackInfoJson().find("\"state\":\"stopped\"") != std::string::npos; }));
  const auto info = engine.getPlaybackInfoJson();
  assert(info.find("read-failure.flac") != std::string::npos);
  assert(playbackJsonNumber(info, "queueIndex") == 0);
  assert(info.find("Injected source read failure") != std::string::npos);
  assert(engine.getLastErrorJson().find("\"context\":\"decode\"") != std::string::npos);
}

void testStopAndSeekCancelBlockedRemoteReconnect() {
  for (const bool seek : {false, true}) {
    g_backendRegistry.reset();
    g_injectedRemoteReadFailures = 1;
    g_blockNextReconnect = true;
    AudioPipeline pipeline;
    std::string error;
    assert(pipeline.play("http://test/blocked-reconnect-read-failure.flac", 0.0,
        "wasapi-exclusive", "auto", 0.5, kUnityGainProcessingConfigJson, &error) == TAE_RESULT_OK);
    assert(waitUntil([] { return g_blockedReconnects.load() == 1; }));
    OutputInfo::Diagnostics health;
    pipeline.sampleDecodeHealth(health);
    assert(health.decodeStage == "reconnecting" && !health.decodeEof);
    const auto started = std::chrono::steady_clock::now();
    assert((seek ? pipeline.seek(0.0, &error) : pipeline.stop()) == TAE_RESULT_OK);
    assert(std::chrono::steady_clock::now() - started < std::chrono::milliseconds(300));
    assert(g_blockedReconnects == 0);
    assert(!pipeline.consumeDecodeError(&error));
    if (seek) {
      assert(waitUntil([&] {
        pipeline.sampleDecodeHealth(health);
        return health.decodeHealthAvailable && health.decodeBufferedFrames >= 4096;
      }));
      const auto samples = renderBackendFrames(waitForLatestStartedBackendState(), 256);
      assert(std::abs(samples.front() - 0.0625f) < 0.00001f);
    }
    pipeline.stop();
  }
}

void testApplyDspStateGraphPreparationFailureIsTransactional() {
  TwilightAudioEngine engine;
  const std::string acceptedState =
      "{\"revision\":41,\"processing\":{\"dspEnabled\":true,\"fftEnabled\":false,"
      "\"crossfeedEnabled\":true,\"crossfeedStrength\":0.25},"
      "\"sceneId\":\"transaction-baseline\",\"graph\":{\"version\":2,\"nodes\":["
      "{\"id\":\"crossfeed\",\"type\":\"crossfeed\",\"enabled\":true,"
      "\"params\":{\"strength\":0.25}}]}}";
  assert(engine.applyDspState(41, acceptedState) == TAE_RESULT_OK);

  const std::string configBefore = engine.getDspConfig();
  const std::string graphBefore = engine.getDspGraphStatusJson();
  const std::string playbackBefore = engine.getPlaybackInfoJson();
  assert(playbackJsonNumber(graphBefore, "revision") == 41.0);
  assert(playbackJsonNumber(playbackBefore, "appliedConfigRevision") == 41.0);

  const std::string rejectedState =
      "{\"revision\":42,\"processing\":{\"dspEnabled\":true,\"fftEnabled\":false,"
      "\"crossfeedEnabled\":true,\"crossfeedStrength\":0.9},"
      "\"sceneId\":\"transaction-rejected\",\"graph\":{\"version\":2,\"nodes\":["
      "{\"id\":\"missing-ir\",\"type\":\"convolver\",\"enabled\":true,"
      "\"params\":{\"impulseResponsePath\":"
      "\"Z:/twilight-definitely-missing/transaction-failure.wav\"}}]}}";
  assert(engine.applyDspState(42, rejectedState) == TAE_RESULT_INVALID_ARGUMENT);
  assert(engine.getDspConfig() == configBefore);
  assert(engine.getDspGraphStatusJson() == graphBefore);
  const std::string playbackAfter = engine.getPlaybackInfoJson();
  assert(
      playbackJsonNumber(playbackAfter, "requestedConfigRevision") ==
      playbackJsonNumber(playbackBefore, "requestedConfigRevision"));
  assert(
      playbackJsonNumber(playbackAfter, "appliedConfigRevision") ==
      playbackJsonNumber(playbackBefore, "appliedConfigRevision"));
}

void testApplyDspStateCapacityFailureKeepsLastAcceptedState() {
  g_backendRegistry.reset();
  AudioPipeline pipeline;
  std::string error;
  assert(
      pipeline.play(
          "dsp-transaction-capacity.flac",
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          "{\"dspEnabled\":true,\"fftEnabled\":false}",
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  uint64_t lastAcceptedRevision = 0;
  double lastAcceptedStrength = 0.0;
  while (
      pipeline.renderDspGraphGenerationCountForTests() <
      pipeline.maxRenderDspGraphGenerationCountForTests()) {
    ++lastAcceptedRevision;
    lastAcceptedStrength = static_cast<double>(lastAcceptedRevision) / 20.0;
    const std::string state =
        "{\"revision\":" + std::to_string(lastAcceptedRevision) +
        ",\"processing\":{\"dspEnabled\":true,\"fftEnabled\":false},"
        "\"sceneId\":\"capacity-baseline\",\"graph\":{\"version\":2,\"nodes\":["
        "{\"id\":\"crossfeed\",\"type\":\"crossfeed\",\"enabled\":true,"
        "\"params\":{\"strength\":" + std::to_string(lastAcceptedStrength) + "}}]}}";
    error.clear();
    assert(pipeline.applyDspState(lastAcceptedRevision, state, &error));
  }

  const PipelineStatus beforeFailure = pipeline.status();
  const std::string graphBeforeFailure = pipeline.dspGraphStatusJson();
  const uint64_t rejectedRevision = lastAcceptedRevision + 1;
  const std::string rejectedState =
      "{\"revision\":" + std::to_string(rejectedRevision) +
      ",\"processing\":{\"dspEnabled\":true,\"fftEnabled\":false},"
      "\"sceneId\":\"capacity-rejected\",\"graph\":{\"version\":2,\"nodes\":["
      "{\"id\":\"crossfeed\",\"type\":\"crossfeed\",\"enabled\":true,"
      "\"params\":{\"strength\":0.99}}]}}";
  error.clear();
  assert(!pipeline.applyDspState(rejectedRevision, rejectedState, &error));
  assert(error.find("waiting for render-thread ACK") != std::string::npos);

  const PipelineStatus afterFailure = pipeline.status();
  assert(afterFailure.requestedConfigRevision == beforeFailure.requestedConfigRevision);
  assert(afterFailure.appliedConfigRevision == beforeFailure.appliedConfigRevision);
  assert(std::abs(afterFailure.crossfeedStrength - lastAcceptedStrength) < 0.0001);
  assert(pipeline.dspGraphStatusJson() == graphBeforeFailure);

  renderBackendFrames(backend, 64);
  assert(
      playbackJsonNumber(pipeline.dspGraphStatusJson(), "revision") ==
      static_cast<double>(lastAcceptedRevision));
  assert(pipeline.status().appliedConfigRevision == lastAcceptedRevision);
  pipeline.stop();
}

void testStoppedVolumeAcceptanceIsVisibleBeforePlayback() {
  TwilightAudioEngine engine;
  const std::string beforeJson = engine.getPlaybackInfoJson();
  const double requestedBefore = playbackJsonNumber(beforeJson, "requestedConfigRevision");
  const double appliedBefore = playbackJsonNumber(beforeJson, "appliedConfigRevision");

  assert(engine.setVolume(0.42) == TAE_RESULT_OK);
  const std::string acceptedJson = engine.getPlaybackInfoJson();
  const double requestedAfter = playbackJsonNumber(acceptedJson, "requestedConfigRevision");
  const double appliedAfter = playbackJsonNumber(acceptedJson, "appliedConfigRevision");

  assert(requestedAfter > requestedBefore);
  assert(appliedAfter == appliedBefore);
  assert(requestedAfter > appliedAfter);
}

void testPauseFadeEnvelopePreservesLevelAcrossBlocksAndReachesSilence() {
  PauseFade fade;
  fade.begin(20);  // Four stereo frames at a deliberately small test rate.
  float first[] = {0.6f, -0.6f};
  fade.process(first, 1, 2);
  assert(first[0] == 0.6f && first[1] == -0.6f);
  float middle[] = {0.6f, -0.6f, 0.6f, -0.6f};
  fade.process(middle, 2, 2);
  assert(std::abs(middle[0] - 0.4f) < 0.00001f);
  assert(std::abs(middle[2] - 0.2f) < 0.00001f);
  assert(!fade.complete());
  float last[] = {0.6f, -0.6f, 0.6f, -0.6f};
  fade.process(last, 2, 2);
  assert(std::all_of(std::begin(last), std::end(last), [](float value) { return value == 0; }));
  assert(fade.complete());
  float waiting[] = {0.6f, -0.6f};
  fade.process(waiting, 1, 2);
  assert(waiting[0] == 0 && waiting[1] == 0);
  fade.clear();
  float resumed[] = {0.6f, -0.6f};
  fade.process(resumed, 1, 2);
  assert(resumed[0] == 0.6f && resumed[1] == -0.6f);
}

void testPauseFadeSupportsAllPcmFormatsWithoutTouchingDsdPayloads() {
  for (const auto format : {AudioSampleFormat::Float32Interleaved, AudioSampleFormat::Int16Interleaved,
                           AudioSampleFormat::Int24Interleaved, AudioSampleFormat::Int24In32Interleaved,
                           AudioSampleFormat::Int32Interleaved}) {
    PauseFade fade;
    const AudioFormat audioFormat = makePcmFormat(20, 2, 32, format);
    const size_t sampleBytes = audioSampleFormatBytes(format);
    std::vector<uint8_t> bytes(4 * 2 * sampleBytes);
    for (size_t sample = 0; sample < 8; ++sample) {
      uint8_t* destination = bytes.data() + sample * sampleBytes;
      if (format == AudioSampleFormat::Float32Interleaved) {
        const float value = (sample % 2 == 0) ? 0.5f : -0.5f;
        std::memcpy(destination, &value, 4);
      } else {
        const uint32_t positive = format == AudioSampleFormat::Int16Interleaved ? 0x7fffu :
            (format == AudioSampleFormat::Int24Interleaved ? 0x7fffffu : 0x7fffffffu);
        const uint32_t negative = format == AudioSampleFormat::Int16Interleaved ? 0x8000u :
            (format == AudioSampleFormat::Int24Interleaved ? 0x800000u : 0x80000000u);
        const uint32_t value = (sample % 2 == 0) ? positive : negative;
        const uint32_t packed = format == AudioSampleFormat::Int24In32Interleaved ? value & 0xffffff00u : value;
        std::memcpy(destination, &packed, sampleBytes);
      }
    }
    const auto original = bytes;
    PcmBlock block{audioFormat, bytes.data(), 4, bytes.size()};
    fade.process(block);
    assert(bytes == original);
    fade.begin(20);
    fade.process(block);
    assert(fade.complete());
    assert(std::equal(bytes.begin(), bytes.begin() + 2 * sampleBytes, original.begin()));
    assert(std::all_of(bytes.end() - 2 * sampleBytes, bytes.end(), [](uint8_t value) { return value == 0; }));
    assert(bytes != original);
  }
  for (const auto format : {AudioSampleFormat::DsdInt8Lsb1, AudioSampleFormat::DsdInt8Msb1,
                           AudioSampleFormat::DsdInt8Ner8, AudioSampleFormat::Int24Interleaved}) {
    PauseFade fade;
    fade.begin(20);
    AudioFormat audioFormat = makePcmFormat(20, 2, 24, format);
    audioFormat.dopEncoded = format == AudioSampleFormat::Int24Interleaved;
    std::vector<uint8_t> bytes(24, 0x69);
    const auto original = bytes;
    PcmBlock block{audioFormat, bytes.data(), 4, bytes.size()};
    fade.process(block);
    assert(bytes == original);
    assert(!fade.complete());
  }
}

void testPauseFadesPcmBeforeTransportStopsAndRestoresVolumeOnResume() {
  for (const double volume : {1.0, 0.6}) {
    EngineHarness harness;
    auto& engine = harness.engine();
    assert(engine.setVolume(volume) == TAE_RESULT_OK);
    assert(engine.play("pause-fade.flac", 0.0) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState();
    assert(backend);
    renderBackendFrames(backend, 256);
    std::atomic<bool> paused{false};
    std::thread pause([&] {
      assert(engine.pause() == TAE_RESULT_OK);
      paused.store(true, std::memory_order_release);
    });
    std::vector<float> fading;
    // Supply 40 ms of PCM per mock callback so coarse Windows sleep timers
    // cannot stretch a 200 ms envelope past the missing-callback timeout.
    const size_t callbackFrames = std::max<size_t>(256, backend->openedFormat.sampleRate / 25);
    while (!paused.load(std::memory_order_acquire)) {
      const auto block = renderBackendFrames(backend, callbackFrames);
      fading.insert(fading.end(), block.begin(), block.end());
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    pause.join();
    const float level = static_cast<float>(0.25 * volume);
    assert(std::any_of(fading.begin(), fading.end(), [level](float value) { return value > 0 && value < level * 0.9f; }));
    assert(std::abs(fading.back()) < 0.00001f);
    for (size_t index = 2; index < fading.size(); index += 2) {
      assert(fading[index] <= fading[index - 2] + 0.00001f);
    }
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
    assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"pause_fade_active\"");
    assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "volume") == volume);
    const double pausedPosition = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
    const auto silence = renderBackendFrames(backend, 256);
    assert(std::all_of(silence.begin(), silence.end(), [](float value) { return value == 0; }));
    assert(engine.pause() == TAE_RESULT_OK);
    const auto resumed = renderBackendFrames(backend, 256);
    assert(std::abs(resumed.front() - level) < 0.00001f);
    assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
    if (volume == 1.0) assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
    assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") >= pausedPosition);
    // New playback must also discard the completed envelope.
    assert(engine.play("pause-fade-next.flac", 0.0) == TAE_RESULT_OK);
    const auto replacement = renderBackendFrames(waitForLatestStartedBackendState(), 256);
    assert(std::abs(replacement.front() - level) < 0.00001f);
  }
}

struct ConfigEventCapture {
  std::mutex mutex;
  std::vector<std::pair<std::string, std::string>> events;
};

void captureConfigEvent(const char* eventType, const char* payloadJson, void* userData) {
  auto* capture = static_cast<ConfigEventCapture*>(userData);
  if (!capture || !eventType) return;
  std::lock_guard lock(capture->mutex);
  capture->events.emplace_back(eventType, payloadJson ? payloadJson : "{}");
}

size_t capturedEventCount(ConfigEventCapture& capture, const std::string& eventType) {
  std::lock_guard lock(capture.mutex);
  return static_cast<size_t>(std::count_if(
      capture.events.begin(),
      capture.events.end(),
      [&eventType](const auto& event) { return event.first == eventType; }));
}

std::string capturedEventPayload(ConfigEventCapture& capture, const std::string& eventType) {
  std::lock_guard lock(capture.mutex);
  for (auto it = capture.events.rbegin(); it != capture.events.rend(); ++it) {
    if (it->first == eventType) return it->second;
  }
  return {};
}

void testConfigAppliedEventFollowsRenderApplication() {
  EngineHarness harness;
  auto& engine = harness.engine();
  ConfigEventCapture capture;
  engine.setEventCallback(captureConfigEvent, &capture);
  assert(engine.setDspConfig(kUnityGainProcessingConfigJson) == TAE_RESULT_OK);
  assert(engine.play("config-applied-event.flac", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  // The stopped setDspConfig above is already applied when playback starts,
  // so let the clock publish that independent baseline ACK before measuring
  // the render-boundary volume revision below.
  assert(waitUntil([&capture] { return capturedEventCount(capture, "config-applied") >= 1; }));
  const size_t baselineAppliedEvents = capturedEventCount(capture, "config-applied");

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  const std::string acceptedJson = engine.getPlaybackInfoJson();
  const double requested = playbackJsonNumber(acceptedJson, "requestedConfigRevision");
  const double appliedBeforeRender = playbackJsonNumber(acceptedJson, "appliedConfigRevision");
  assert(requested > appliedBeforeRender);
  std::this_thread::sleep_for(std::chrono::milliseconds(150));
  assert(capturedEventCount(capture, "config-applied") == baselineAppliedEvents);

  renderBackendFrames(backend, 128);
  assert(waitUntil([&capture, baselineAppliedEvents] {
    return capturedEventCount(capture, "config-applied") == baselineAppliedEvents + 1;
  }));
  const std::string payload = capturedEventPayload(capture, "config-applied");
  assert(playbackJsonNumber(payload, "requestedConfigRevision") >= requested);
  assert(playbackJsonNumber(payload, "appliedConfigRevision") == requested);
  // capture is declared after the harness and is therefore destroyed first;
  // detach it before the engine's clock thread is stopped by harness teardown.
  engine.setEventCallback(nullptr, nullptr);
}

void testClockSnapshotCannotUndoCompletedPause() {
  struct Capture {
    std::mutex mutex;
    std::condition_variable cv;
    bool entered = false;
    bool release = false;
    std::string property;
  } capture;
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setDspConfig(kUnityGainProcessingConfigJson) == TAE_RESULT_OK);
  assert(engine.play("clock-pause-race.flac", 0.0) == TAE_RESULT_OK);
  auto backend = waitForLatestStartedBackendState();
  assert(backend);
  engine.setEventCallback(
      [](const char* event, const char* payload, void* data) {
        auto& capture = *static_cast<Capture*>(data);
        std::unique_lock lock(capture.mutex);
        if (std::string(event) == "config-applied" && !capture.release) {
          // This clock tick has already read a playing pipeline snapshot.
          capture.entered = true;
          capture.cv.notify_all();
          capture.cv.wait(lock, [&] { return capture.release; });
        } else if (std::string(event) == "property-change" && capture.release) {
          capture.property = payload;
        }
      },
      &capture);
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  renderBackendFrames(backend, 128);
  assert(waitUntil([&] {
    std::lock_guard lock(capture.mutex);
    return capture.entered;
  }));
  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  {
    std::lock_guard lock(capture.mutex);
    capture.release = true;
  }
  capture.cv.notify_all();
  assert(waitUntil([&] {
    std::lock_guard lock(capture.mutex);
    return !capture.property.empty();
  }));
  {
    std::lock_guard lock(capture.mutex);
    assert(jsonContains(capture.property, "\"state\":\"paused\""));
  }
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  engine.setEventCallback(nullptr, nullptr);
}

void testClockSnapshotCannotUndoCompletedDopReroute() {
  struct Capture {
    std::mutex mutex;std::condition_variable cv;
    bool entered=false,release=false;std::string property;
  } capture;
  EngineHarness harness;
  auto& engine=harness.engine();
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}")==TAE_RESULT_OK);
  assert(engine.setVolume(.5)==TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(),0)==TAE_RESULT_OK);
  const auto backend=waitForLatestStartedBackendState();assert(backend);
  engine.setEventCallback([](const char* event,const char* payload,void* data) {
    auto& capture=*static_cast<Capture*>(data);std::unique_lock lock(capture.mutex);
    if(std::string_view(event)=="config-applied"&&!capture.release) {
      capture.entered=true;capture.cv.notify_all();capture.cv.wait(lock,[&]{return capture.release;});
    } else if(std::string_view(event)=="property-change"&&capture.release)capture.property=payload;
  },&capture);
  assert(engine.setVolume(.6)==TAE_RESULT_OK);renderBackendFrames(backend,128);
  assert(waitUntil([&]{std::lock_guard lock(capture.mutex);return capture.entered;}));
  assert(engine.setVolume(1)==TAE_RESULT_OK);
  assertLatestPlaybackContains(engine,"\"dsdMode\":\"dop\"");
  {std::lock_guard lock(capture.mutex);capture.release=true;}capture.cv.notify_all();
  assert(waitUntil([&]{std::lock_guard lock(capture.mutex);return !capture.property.empty();}));
  {std::lock_guard lock(capture.mutex);assert(jsonContains(capture.property,"\"dsdMode\":\"dop\""));}
  assertLatestPlaybackContains(engine,"\"dsdMode\":\"dop\"");
  engine.setEventCallback(nullptr,nullptr);
}

// NAT-1: the stopped/paused clock waits on a slow 1 s tick. Transport commands
// must wake it at once, and shutdown must not wait out the idle interval.
void testIdleClockWakesPromptlyOnPlayAndShutdown() {
  for (const int warmupMs : {0, 150}) {
    EngineHarness harness;
    auto& engine = harness.engine();
    ConfigEventCapture capture;
    engine.setEventCallback(captureConfigEvent, &capture);
    // Cover both immediate startup and an already settled idle wait.
    std::this_thread::sleep_for(std::chrono::milliseconds(warmupMs));
    assert(capturedEventCount(capture, "property-change") == 0);
    const auto playStarted = std::chrono::steady_clock::now();
    assert(engine.play("clock-wake-idle.flac", 0.0) == TAE_RESULT_OK);
    assert(waitForLatestStartedBackendState());
    assert(waitUntil([&capture] { return capturedEventCount(capture, "property-change") >= 1; }, 1500));
    const auto firstTickMs = std::chrono::duration_cast<std::chrono::milliseconds>(
                                 std::chrono::steady_clock::now() - playStarted)
                                 .count();
    assert(firstTickMs < 400);
    engine.setEventCallback(nullptr, nullptr);
  }

  auto engine = std::make_unique<TwilightAudioEngine>();
  std::this_thread::sleep_for(std::chrono::milliseconds(150));
  const auto destroyStarted = std::chrono::steady_clock::now();
  engine.reset();
  const auto destroyMs = std::chrono::duration_cast<std::chrono::milliseconds>(
                             std::chrono::steady_clock::now() - destroyStarted)
                             .count();
  assert(destroyMs < 400);
}

// NAT-1: a host that polls GetPlaybackInfo opts out of snapshot events, and the
// clock then stops serializing them while config-applied still arrives.
void testDisabledStateEventsSkipPlaybackSnapshots() {
  EngineHarness harness;
  auto& engine = harness.engine();
  ConfigEventCapture capture;
  engine.setStateEventsEnabled(false);
  engine.setEventCallback(captureConfigEvent, &capture);
  assert(engine.setDspConfig(kUnityGainProcessingConfigJson) == TAE_RESULT_OK);
  assert(engine.play("state-events-disabled.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForLatestStartedBackendState());
  assert(waitUntil([&capture] { return capturedEventCount(capture, "config-applied") >= 1; }));
  std::this_thread::sleep_for(std::chrono::milliseconds(350));
  assert(capturedEventCount(capture, "property-change") == 0);
  assert(capturedEventCount(capture, "playback-info") == 0);
  assert(engine.getPlaybackInfoJson().find("\"state\":\"playing\"") != std::string::npos);

  engine.setStateEventsEnabled(true);
  assert(waitUntil([&capture] { return capturedEventCount(capture, "property-change") >= 1; }));
  engine.setEventCallback(nullptr, nullptr);
}

bool bufferHasSampleAbove(const std::vector<float>& samples, float threshold) {
  return std::any_of(samples.begin(), samples.end(), [threshold](float sample) { return sample > threshold; });
}

void testPcmToDsdWireContinuityAndClock() {
  for (const bool native : {false, true}) {
    for (const auto mode : {PcmToDsdMode::Dsd64, PcmToDsdMode::Dsd128, PcmToDsdMode::Dsd256}) {
      const int multiplier = pcmToDsdModeRateMultiplier(mode);
      const int rate = !native && multiplier == 128 ? 48000 : 44100;
      const int wireRate = rate * multiplier / (native ? 8 : 16);
      const auto render = [&](const std::vector<size_t>& blocks) {
        g_backendRegistry.reset();
        AudioPipeline pipeline;
        OutputConfig config;
        config.pcmToDsdMode = mode;
        config.dsdMutePreRollFrames = config.dsdMutePostRollFrames = 0;
        std::string error;
        assert(pipeline.setOutputConfig(config, &error));
        assert(pipeline.play(rate == 48000 ? "pcm-48k.flac" : "pcm.flac", 0.0,
            native ? "asio" : "wasapi-exclusive", "auto", 1.0, "{}", &error) == TAE_RESULT_OK);
        const auto backend = waitForLatestStartedBackendState();
        assert(backend && backend->typedStarted);
        const auto status = pipeline.status();
        const auto& out = status.outputInfo;
        assert(status.stream.sourceFormat.sampleRate == rate && status.stream.sourceFormat.bitDepth == 24);
        assert(status.stream.decodedFormat.sampleRate == rate);
        assert(out.dsdMode == (native ? "native" : "dop") && out.actualDsdRate == multiplier);
        assert(out.dsdConversion == "pcm-to-dsd" && out.perfectReasonCode == "pcm_to_dsd");
        assert(!out.outputPerfect && !out.sourceExact && !out.diagnostics.processingBypassed);
        assert(out.diagnostics.semanticSampleRate == rate * multiplier);
        std::vector<uint8_t> all;
        size_t sent = 0;
        for (size_t frames : blocks) {
          const auto bytes = renderBackendTypedBytes(backend, frames);
          all.insert(all.end(), bytes.begin(), bytes.end());
          sent += frames;
          assert(std::abs(pipeline.status().positionSeconds - static_cast<double>(sent) / wireRate) < 1e-9);
        }
        pipeline.stop();
        return all;
      };
      const auto aligned = render({256, 256, 256, 256});
      const auto split = render({1, 2, 255, 7, 257, 502});
      assert(split == aligned);
      assert(std::any_of(split.begin(), split.end(), [](uint8_t byte) {
        return byte != 0x96 && byte != 0x05 && byte != 0xfa;
      }));
      if (!native) {
        for (size_t frame = 0; frame < 1024; ++frame) {
          const int marker = frame % 2 ? 0xfa : 0x05;
          assert(split[frame * 6 + 2] == marker && split[frame * 6 + 5] == marker);
        }
      }
    }
  }
}

void testPcmToDsdRuntimeControlsAndFallback() {
  {
    EngineHarness harness;
    AudioPipeline pipeline;
    OutputConfig config;
    config.routingMode = ChannelRoutingMode::MonoToStereo;
    config.pcmToDsdMode = PcmToDsdMode::Dsd64;
    config.dsdMutePreRollFrames = config.dsdMutePostRollFrames = 0;
    std::string error;
    assert(pipeline.setOutputConfig(config, &error));
    assert(pipeline.play("pcm-mono-16.flac", 0.0, "wasapi-exclusive", "auto", 1.0, "{}", &error) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState();
    assert(backend && backend->outputConfig.routingMode == ChannelRoutingMode::Auto);
    assert(backend->openedFormat.channelCount == 2 && backend->openedFormat.sampleRate == 192000);
    assert(pipeline.status().stream.decodedFormat.channelCount == 1);
    const auto bytes = renderBackendTypedBytes(backend, 1024);
    for (size_t offset = 0; offset < bytes.size(); offset += 6)
      assert(std::memcmp(&bytes[offset], &bytes[offset + 3], 3) == 0);
  }
  {
    EngineHarness harness;
    auto& engine = harness.engine();
    assert(engine.setOutputConfig(R"({"pcmToDsdMode":"dsd64"})") == TAE_RESULT_OK);
    assert(engine.play("pcm.flac", 0.0) == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, R"("dsdConversion":"pcm-to-dsd")");
    assert(engine.setVolume(0.7) == TAE_RESULT_OK);
    assert(engine.setDspConfig(kUnityGainProcessingConfigJson) == TAE_RESULT_OK);
    assert(g_backendRegistry.snapshots().size() == 1);
    assertLatestPlaybackContains(engine, R"("perfectReasonCode":"pcm_to_dsd")");
    assert(engine.setPlaybackRate(1.25) == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, R"("dsdConversionReason":"playback_rate_not_unity")");
    assert(engine.setPlaybackRate(1.0) == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, R"("dsdMode":"dop")");
    assert(engine.setOutputConfig(R"({"pcmToDsdMode":"off"})") == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, R"("dsdMode":"pcm")");
    assertLatestPlaybackContains(engine, R"("dsdConversion":"exact")");
  }
  for (const auto failure : {FakeDopBehavior::Proven, FakeDopBehavior::Unproven, FakeDopBehavior::CandidateAfterStart}) {
    const bool shared = failure == FakeDopBehavior::Proven;
    EngineHarness harness;
    auto& engine = harness.engine();
    if (shared) assert(engine.setOutputBackend("wasapi") == TAE_RESULT_OK);
    else g_fakeDopBehavior = failure;
    assert(engine.setOutputConfig(R"({"pcmToDsdMode":"dsd64"})") == TAE_RESULT_OK);
    assert(engine.play("pcm.flac", 0.0) == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, R"("dsdMode":"pcm")");
    assertLatestPlaybackContains(engine, R"("dsdConversion":"pcm-fallback")");
    assertLatestPlaybackContains(engine, shared ? "pcm_to_dsd_transport_unavailable" : "DoP backend could not prove");
    assert(g_backendRegistry.snapshots().size() == (shared ? 1u : 2u));
  }
}

void testDsd64StartsOnDop() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

void testVisualizationDemandDisablesCaptureWithoutChangingDspPreference() {
  EngineHarness harness;
  auto& engine = harness.engine();
  engine.setVisualizationDemand(false);
  assert(engine.play("typed-passthrough.flac", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  const auto read = [&] { return engine.getVisualizationDataJson("{\"spectrumPoints\":64}"); };
  pumpBackend(backend, 2, 128);
  assert(read().find("\"tapStatus\":\"disabled\"") != std::string::npos);
  engine.setVisualizationDemand(true);
  pumpBackend(backend, 2, 128);
  assert(read().find("\"active\":true") != std::string::npos);
  engine.setVisualizationDemand(false);
  engine.setDspConfig("{\"fftEnabled\":true}");
  pumpBackend(backend, 2, 128);
  assert(read().find("\"tapStatus\":\"disabled\"") != std::string::npos);
  engine.setDspConfig("{\"fftEnabled\":false}");
  engine.setVisualizationDemand(true);
  pumpBackend(backend, 2, 128);
  assert(read().find("\"tapStatus\":\"disabled\"") != std::string::npos);
  engine.setDspConfig("{\"fftEnabled\":true}");
  pumpBackend(backend, 2, 128);
  assert(read().find("\"active\":true") != std::string::npos);
  const auto monitor = engine.getVisualizationDataJson(
      R"({"spectrumPoints":4096,"visualizerBarCount":48,"visualizerBarMode":"peak","waveformPoints":16,"spectrogramFrames":0,"oscilloscopePoints":0})");
  assert(monitor.find("\"visualizerBarMode\":\"peak\"") != std::string::npos);
  assert(monitor.find("\"spectrum\":[]") != std::string::npos);
  assert(monitor.find("\"oscilloscope\":[]") != std::string::npos);
  assert(monitor.find("\"spectrogram\":[]") != std::string::npos);
  const size_t barsStart = monitor.find("\"visualizerBars\":[");
  assert(barsStart != std::string::npos);
  const size_t barsEnd = monitor.find(']', barsStart);
  assert(std::count(monitor.begin() + barsStart, monitor.begin() + barsEnd, ',') == 47);
  const auto legacy = engine.getVisualizationDataJson(R"({"visualizerBarCount":48})");
  assert(legacy.find("\"visualizerBarMode\":\"interpolated\"") != std::string::npos);
  assert(g_backendRegistry.snapshots().size() == 1);
  assertLatestPlaybackContains(engine, "\"pcmPassthrough\":true");
}

void testLoopRangeKeepsSameOccurrenceButClearsDuplicateAndCue() {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem first;
  first.id = "duplicate";
  first.queueEntryId = "first";
  first.source = "single-file-cue.flac";
  std::string error;
  const auto play = [&](const QueueItem& item) {
    assert(pipeline.play(item, std::nullopt, 0.02, "wasapi-exclusive", "auto", 0.5,
        "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
  };
  play(first);
  pipeline.setLoopRange(0.001, 0.01);
  play(first);
  assert(pipeline.enforceLoopRange(&error));
  assert(std::abs(pipeline.status().positionSeconds - 0.001) < 0.001);
  pipeline.setLoopRange(0.001, 0.01);
  QueueItem second = first;
  second.queueEntryId = "second";
  play(second);
  assert(!pipeline.enforceLoopRange(&error));
  pipeline.setLoopRange(0.001, 0.01);
  second.cueStartSeconds = 0.04;
  second.cueEndSeconds = 0.11;
  play(second);
  assert(!pipeline.enforceLoopRange(&error));
  pipeline.setLoopRange(0.001, 0.01);
  assert(pipeline.togglePause() == TAE_RESULT_OK);
  assert(!pipeline.enforceLoopRange(&error));
  pipeline.stop();
}

void testLoopRangeClearsBeforePromotedDuplicateCanSeek(bool typed, bool manual) {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem first;
  first.id = "duplicate";
  first.queueEntryId = "first";
  first.source = typed ? "typed-gapless-current.flac" : "auto-promote-current.flac";
  QueueItem next = first;
  next.queueEntryId = "second";
  std::string error;
  assert(pipeline.play(first, next, 0, "wasapi-exclusive", "auto", typed ? 1.0 : 0.5,
      "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  pipeline.setLoopRange(0.0, 0.001);
  if (manual) {
    assert(pipeline.skipToPreloaded(next, &error));
    pumpBackend(backend, 1, 128);
  } else {
    pumpBackend(backend, 20);
  }
  assert(!pipeline.enforceLoopRange(&error));
  assert(pipeline.status().currentItem.queueEntryId == "second");
  pipeline.stop();
}

void testExternalStopClearsLoopRangeAndRetainsOccurrenceJson() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.loadQueue("[{\"id\":\"track\",\"queueEntryId\":\"row-1\",\"source\":\"typed-passthrough.flac\"}]", 0) == TAE_RESULT_OK);
  assert(engine.getQueueJson().find("\"queueEntryId\":\"row-1\"") != std::string::npos);
  assert(engine.play("typed-passthrough.flac", 0) == TAE_RESULT_OK);
  assert(engine.setLoopRange(0.001, 0.01) == TAE_RESULT_OK);
  assert(engine.stop() == TAE_RESULT_OK);
  assert(engine.play("typed-passthrough.flac", 0.02) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  pumpBackend(backend, 4, 128);
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") >= 0.02);
}

void testPcmTypedPassthroughIsOutputPerfect() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play("typed-passthrough.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  pumpBackend(backend, 2, 128);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksPcmTrackRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().typedStarted);
  assert(snapshots.front().typedRenderCalls > 0);
  assert(snapshots.front().floatRenderCalls == 0);
  assertLatestPlaybackContains(engine, "\"isDsd\":false");
  assertLatestPlaybackContains(engine, "\"decodedBitDepth\":24");
  assertLatestPlaybackContains(engine, "\"decodedSampleFormat\":\"int24\"");
  assertLatestPlaybackContains(engine, "\"pcmPassthrough\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"\"");
}

void testPcm192kTypedPassthroughIsOutputPerfect() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play("pcm-192k-typed-passthrough.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  pumpBackend(backend, 2, 128);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksPcm192kTrackRequest(snapshots.front().requestedFormat));
  assert(formatLooksPcm192kTrackRequest(snapshots.front().openedFormat));
  assert(snapshots.front().typedStarted);
  assert(snapshots.front().typedRenderCalls > 0);
  assert(snapshots.front().floatRenderCalls == 0);
  assertLatestPlaybackContains(engine, "\"sourceSampleRate\":192000");
  assertLatestPlaybackContains(engine, "\"decodedSampleRate\":192000");
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":192000");
  assertLatestPlaybackContains(engine, "\"decodedBitDepth\":24");
  assertLatestPlaybackContains(engine, "\"decodedChannels\":2");
  assertLatestPlaybackContains(engine, "\"decodedSampleFormat\":\"int24\"");
  assertLatestPlaybackContains(engine, "\"sourceExact\":true");
  assertLatestPlaybackContains(engine, "\"pcmPassthrough\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
  assertLatestPlaybackContains(engine, "\"resampled\":false");
}

void testPcmTypedGaplessPreservesBytesWithoutReopen() {
  for (const auto* backendId : {"wasapi-exclusive", "asio"}) {
    for (const auto* formatName : {"s16", "s24", "s24in32", "s32", "f32", "s24-192k"}) {
      EngineHarness harness;
      AudioPipeline pipeline;
      QueueItem current, next;
      current.id = "current";
      current.source = std::string("typed-gapless-") + formatName + "-current.flac";
      next.id = "next";
      next.source = std::string("typed-gapless-") + formatName + "-next.flac";
      std::string error;
      assert(pipeline.play(current, next, 0, backendId, "auto", 1.0,
                           "{\"gapless\":true,\"fftEnabled\":false}", true, &error) == TAE_RESULT_OK);
      const auto backend = waitForLatestStartedBackendState();
      assert(backend);
      assert(waitUntil([&] { return pipeline.status().preloadReady; }));
      assert(pipeline.status().gaplessActive);
      assert(pipeline.status().gaplessBlockedReason.empty());

      // Neither settings application path may disarm a compatible typed preload.
      pipeline.setDspConfig("{\"gapless\":true,\"fftEnabled\":false}");
      assert(pipeline.applyDspState(42,
          "{\"revision\":42,\"processing\":{\"gapless\":true,\"fftEnabled\":false},"
          "\"graph\":{\"version\":2,\"nodes\":[]}}", &error));
      assert(pipeline.status().preloadReady);

      const size_t bytesPerFrame = audioFormatBytesPerFrame(backend->openedFormat);
      const size_t bytesPerSample = audioSampleFormatBytes(backend->openedFormat.sampleFormat);
      std::vector<uint8_t> expected(1280 * bytesPerFrame);
      for (size_t frame = 0; frame < 1280; ++frame) {
        const bool inNext = frame >= 1031;
        for (size_t channel = 0; channel < 2; ++channel) {
          writeTypedGaplessSample(inNext ? next.source : current.source,
              backend->openedFormat.sampleFormat, inNext ? frame - 1031 : frame, channel,
              expected.data() + frame * bytesPerFrame + channel * bytesPerSample);
        }
      }
      std::vector<uint8_t> actual;
      for (int callback = 0; callback < 5; ++callback) {
        const auto bytes = renderBackendTypedBytes(backend, 256);
        actual.insert(actual.end(), bytes.begin(), bytes.end());
      }
      assert(actual == expected);  // 7 old frames + 249 new frames in the boundary callback.
      const auto status = pipeline.status();
      assert(status.currentItem.id == next.id);
      assert(status.state == PipelineState::Playing);
      assert(std::abs(status.positionSeconds - 249.0 / backend->openedFormat.sampleRate) < 1e-9);
      assert(status.outputInfo.pcmPassthrough);
      assert(status.outputPerfect);
      assert(status.sourceExact);
      assert(!status.outputInfo.resampled);
      assert(!pipeline.consumeEnded());
      const auto snapshots = g_backendRegistry.snapshots();
      assert(snapshots.size() == 1);
      assert(snapshots.front().openCalls == 1 && snapshots.front().startCalls == 1);
      assert(snapshots.front().stopCalls == 0 && snapshots.front().closeCalls == 0);
      assert(snapshots.front().floatRenderCalls == 0);
      pipeline.stop();
    }
  }
}

void testPcmTypedGaplessRejectsIncompatiblePreloads() {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem current, next;
  current.id = "current";
  current.source = "typed-gapless-s32-current.flac";
  next.id = "next";
  next.source = "typed-gapless-s32-next.flac";
  std::string error;
  assert(pipeline.play(current, next, 0, "wasapi-exclusive", "auto", 1.0,
                       "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  for (const auto* source : {"typed-gapless-s16-next.flac", "pcm-192k.flac",
                             "pcm-mono-16.flac", "pcm-surround.flac", harness.dsdPath().c_str()}) {
    QueueItem incompatible;
    incompatible.id = source;
    incompatible.source = source;
    assert(!pipeline.preloadNext(incompatible, &error));
    const auto status = pipeline.status();
    assert(!status.preloadReady);
    assert(status.gaplessBlockedReason == "format_mismatch");
    assert(status.currentItem.id == current.id && status.outputPerfect);
    assert(pipeline.preloadNext(next, &error));
    assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  }
  pipeline.setDspConfig("{\"gapless\":false}");
  assert(!pipeline.status().preloadReady);
  assert(pipeline.status().gaplessBlockedReason == "disabled");
  assert(!pipeline.preloadNext(next, &error));
  pipeline.stop();
}

void testPcmTypedGaplessQueueAndManualNextKeepDevice() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.loadQueue(
      "[{\"id\":\"current\",\"source\":\"typed-gapless-s32-current.flac\"},"
      "{\"id\":\"next\",\"source\":\"typed-gapless-s32-next.flac\"},"
      "{\"id\":\"last\",\"source\":\"typed-gapless-s32-last.flac\"}]", 0) == TAE_RESULT_OK);
  assert(engine.play("typed-gapless-s32-current.flac", 0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  for (int callback = 0; callback < 5; ++callback) renderBackendTypedBytes(backend, 256);
  assert(waitUntil([&] {
    const auto json = engine.getPlaybackInfoJson();
    return jsonContains(json, "\"queueIndex\":1") && jsonContains(json, "\"preloadReady\":true");
  }));
  assertLatestPlaybackContains(engine, "\"source\":\"typed-gapless-s32-next.flac\",\"codec\"");
  assertLatestPlaybackContains(engine, "\"pcmPassthrough\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
  assert(engine.seek(0) == TAE_RESULT_OK);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  assert(engine.next() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"queueIndex\":2");
  assertLatestPlaybackContains(engine, "\"source\":\"typed-gapless-s32-last.flac\",\"codec\"");
  const auto bytes = renderBackendTypedBytes(backend, 1);
  std::vector<uint8_t> expected(bytes.size());
  for (size_t channel = 0; channel < 2; ++channel) {
    writeTypedGaplessSample("typed-gapless-s32-last.flac", AudioSampleFormat::Int32Interleaved,
        0, channel, expected.data() + channel * sizeof(int32_t));
  }
  assert(bytes == expected);
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(snapshots.front().openCalls == 1 && snapshots.front().startCalls == 1);
  assert(snapshots.front().stopCalls == 0 && snapshots.front().closeCalls == 0);
}

void testPcmExactFormatWithoutTypedRuntimeIsNotPassthrough() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setOutputBackend("wasapi") == TAE_RESULT_OK);
  assert(engine.play("pcm-192k-shared-output.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  pumpBackend(backend, 2, 128);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksPcm192kTrackRequest(snapshots.front().requestedFormat));
  assert(formatLooksPcm192kTrackRequest(snapshots.front().openedFormat));
  assert(snapshots.front().typedStarted);
  assert(snapshots.front().typedRenderCalls == 0);
  assert(snapshots.front().floatRenderCalls > 0);
  assertLatestPlaybackContains(engine, "\"sourceSampleRate\":192000");
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":192000");
  assertLatestPlaybackContains(engine, "\"pcmPassthrough\":false");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
}

void testPcmTypedPassthroughKeepsTypedPathDuringTransientDecoderLag() {
  EngineHarness harness;
  auto& engine = harness.engine();

  g_decodeEveryReadDelayMs = 50;
  assert(engine.play("typed-transient-decoder-lag.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  renderBackendFrames(backend, 2048);
  renderBackendFrames(backend, 2048);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(snapshots.front().typedStarted);
  assert(snapshots.front().typedRenderCalls == 2);
  assert(snapshots.front().floatRenderCalls == 0);
}

void testOutputStartWaitsForFirstDecodedFrames() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  g_decodeFirstReadDelayMs = 150;
  std::atomic<int> result{TAE_RESULT_INTERNAL_ERROR};
  std::thread playThread([&] {
    result = engine.play("typed-preroll.flac", 0.0);
  });

  std::this_thread::sleep_for(std::chrono::milliseconds(40));
  const auto earlySnapshots = g_backendRegistry.snapshots();
  assert(earlySnapshots.size() == 1);
  assert(!earlySnapshots.front().started);

  playThread.join();
  assert(result == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  const auto rendered = renderBackendFrames(backend, 128);
  assert(bufferHasSampleAbove(rendered, 0.10f));
}

void testOutputStartDoesNotWaitForPrerollTimeoutAtEof() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const auto start = std::chrono::steady_clock::now();
  assert(engine.play("empty-track.flac", 0.0) == TAE_RESULT_OK);
  const auto elapsed = std::chrono::duration_cast<std::chrono::milliseconds>(
      std::chrono::steady_clock::now() - start);

  assert(elapsed < std::chrono::milliseconds(250));
  assert(waitForStartedBackendCount(1));
}

void testBackendRenderErrorIsReportedThroughLastError() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play("backend-render-error.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  OutputEventCallback event;
  {
    std::lock_guard lock(g_backendRegistry.mutex);
    event = backend->event;
  }
  assert(static_cast<bool>(event));
  // Pipeline status reads take the pipeline lock before querying this registry.
  // Invoke outside the fixture lock, matching the render callback hand-off.
  event(OutputBackendEvent::RenderError, "fake backend render failed");

  assert(waitUntil([&] {
    const std::string errorJson = engine.getLastErrorJson();
    return jsonContains(errorJson, "\"hasError\":true") &&
           jsonContains(errorJson, "fake backend render failed") &&
           jsonContains(errorJson, "\"context\":\"render\"");
  }));
}

void testStoppedSetOutputDeviceKeepsOutputInfoDeviceNamesConsistent() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setOutputDevice("device-a") == TAE_RESULT_OK);
  assert(engine.play("device-consistency.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"outputDevice\":\"device-a\"");
  assertLatestPlaybackContains(engine, "\"deviceName\":\"device-a\"");
  assert(engine.stop() == TAE_RESULT_OK);

  assert(engine.setOutputDevice("device-b") == TAE_RESULT_OK);
  const std::string json = engine.getPlaybackInfoJson();
  assert(jsonContains(json, "\"outputDevice\":\"device-b\""));
  assert(jsonContains(json, "\"deviceName\":\"device-b\""));
  assert(jsonContains(json, "\"actualDeviceName\":\"device-b\""));
}

void testOutputRouteTransactionCommitsOnceAfterBackendDeviceConfig() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setOutputDevice("device-a") == TAE_RESULT_OK);
  assert(engine.play("route-transaction.flac", 12.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setOutputDevice("device-b") == TAE_RESULT_OK);
  assert(g_backendRegistry.snapshots().size() == 1);

  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));
  assert(waitUntil([] { return g_backendRegistry.snapshots().size() == 2; }));
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots[0].closed);
  assert(snapshots[1].backendId == "asio");
  assert(snapshots[1].info.actualDeviceName == "device-b");
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"outputBackend\":\"asio\"");
  assertLatestPlaybackContains(engine, "\"outputDevice\":\"device-b\"");
}

void testAutoOutputDeviceRefreshCommitsRouteTransaction() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setOutputDevice("auto") == TAE_RESULT_OK);
  assert(engine.play("auto-route-refresh.flac", 7.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  const size_t backendCountBefore = g_backendRegistry.snapshots().size();

  assert(engine.setOutputDevice("auto") == TAE_RESULT_OK);
  assert(g_backendRegistry.snapshots().size() == backendCountBefore);
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assert(waitUntil([&] {
    return g_backendRegistry.snapshots().size() == backendCountBefore + 1;
  }));
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"source\":\"auto-route-refresh.flac\"");
  assertLatestPlaybackContains(engine, "\"outputDevice\":\"auto\"");
}

void testPausedRerouteNeverConsumesPcmDuringBackendStartup() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0) == TAE_RESULT_OK);
  assert(engine.setOutputDevice("device-a") == TAE_RESULT_OK);
  assert(engine.play("paused-route.flac", 12) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  const double frozen = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
  g_renderFramesDuringStart = 4096;
  assert(engine.setOutputDevice("device-b") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - frozen) < .00005);
  renderBackendFrames(waitForLatestStartedBackendState(), 4096);
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - frozen) < .00005);
  assert(engine.pause() == TAE_RESULT_OK);
  renderBackendFrames(waitForLatestStartedBackendState(), 4096);
  assert(waitUntil([&] {
    return playbackJsonNumber(engine.getPlaybackInfoJson(), "position") > frozen + .05;
  }));
}

void testRenderWaitsForTransientDecoderLag() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  g_decodeEveryReadDelayMs = 3;
  assert(engine.play("transient-decoder-lag.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  const auto first = renderBackendFrames(backend, 2048);
  assert(bufferHasSampleAbove(first, 0.10f));
  bool recovered = false;
  for (int attempt = 0; attempt < 8 && !recovered; ++attempt) {
    const auto next = renderBackendFrames(backend, 2048);
    recovered = bufferHasSampleAbove(next, 0.10f);
    if (!recovered) std::this_thread::sleep_for(std::chrono::milliseconds(4));
  }
  assert(recovered);
}

void testRoutedRenderHandlesCallbacksLargerThanPreparedScratch() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setOutputConfig("{\"routingMode\":\"stereo-to-5.1\"}") == TAE_RESULT_OK);
  assert(engine.play("large-routed-render.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(backend->openedFormat.channelCount == 6);

  assert(waitUntil([&] {
    const auto rendered = renderBackendFrames(backend, 2048);
    return bufferHasSampleAbove(rendered, 0.10f);
  }));
  assertLatestPlaybackContains(engine, "\"channelRoutingMode\":\"stereo-to-5.1\"");
}

void testPcmVolumeFallsBackToFloatProcessing() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.play("typed-volume-fallback.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  pumpBackend(backend, 2, 128);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksPcmTrackRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().typedStarted);
  assert(snapshots.front().typedRenderCalls == 0);
  assert(snapshots.front().floatRenderCalls > 0);
  assertLatestPlaybackContains(engine, "\"decodedBitDepth\":32");
  assertLatestPlaybackContains(engine, "\"decodedSampleFormat\":\"float32\"");
  assertLatestPlaybackContains(engine, "\"pcmPassthrough\":false");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"volume_not_unity\"");
}

void testDsd128StartsOnDop() {
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd128.dsf", kDsd128Rate);
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(snapshots.front().requestedFormat.sampleRate == 352800);
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":128");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

void testAsioAutoPrefersNativeDsd() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().requestedFormat.sampleRate == kDsd64Rate);
  assert(snapshots.front().typedStarted);
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"proven\"");
  assertLatestPlaybackContains(engine, "\"sourceExact\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

// ---- DSD compatibility route -----------------------------------------------
// The user's main output cannot carry Native DSD (harness default is
// wasapi-exclusive, which the fake backend reports as non-DSD-capable), so DSD
// would normally degrade to DoP. An override sends only the DSD stream to a
// separate ASIO backend/device, which is exactly the foo_dsd_asio proxy case.

void testDsdRouteOverrideCarriesNativeDsdOffMainBackend() {
  EngineHarness harness;
  auto& engine = harness.engine();
  // Main output stays on wasapi-exclusive; only DSD is rerouted to asio.
  assert(
      engine.setDspConfig(
          "{\"dsdRoute\":{\"enabled\":true,\"backend\":\"asio\",\"device\":\"dsd-proxy\"}}") ==
      TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  // The DSD request went out over the override backend and device, not the main one.
  assert(snapshots.front().backendId == "asio");
  assert(snapshots.front().info.deviceName == "dsd-proxy");
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().typedStarted);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"dsdRouteOverrideActive\":true");
  assertLatestPlaybackContains(engine, "\"dsdRouteBackend\":\"asio\"");
  assertLatestPlaybackContains(engine, "\"dsdRouteDevice\":\"dsd-proxy\"");
}

void testDsdRouteOverrideFallsBackToMainRouteWhenProxyMissing() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  // Points at a device the fake backend always refuses to open.
  const std::string config = std::string("{\"dsdRoute\":{\"enabled\":true,\"device\":\"") +
                             kMissingDsdProxyDeviceId + "\"}}";
  assert(engine.setDspConfig(config) == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  // First attempt targets the missing proxy and fails to open.
  assert(snapshots[0].info.deviceName == kMissingDsdProxyDeviceId);
  assert(!snapshots[0].started && !snapshots[0].typedStarted);
  // Non-strict mode retries the main route rather than degrading straight to DoP.
  assert(snapshots[1].info.deviceName != kMissingDsdProxyDeviceId);
  assert(formatLooksDsdSourceRequest(snapshots[1].requestedFormat));
  assert(snapshots[1].typedStarted);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  // The stream did NOT leave over the override, so status must not claim it did.
  assertLatestPlaybackContains(engine, "\"dsdRouteOverrideActive\":false");
}

void testDsdRouteStrictPassthroughFailsInsteadOfDegradingToPcm() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  // Native DSD cannot be proven and DoP is unproven, so the only remaining
  // option would be a silent PCM downgrade -- which strict mode forbids.
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Mismatch;
  g_fakeDopBehavior = FakeDopBehavior::Unproven;
  assert(
      engine.setDspConfig(
          "{\"dsdRoute\":{\"enabled\":true,\"device\":\"dsd-proxy\",\"strictPassthrough\":true}}") ==
      TAE_RESULT_OK);

  // Playback fails outright instead of opening a PCM stream behind the user's back.
  assert(engine.play(harness.dsdPath(), 0.0) != TAE_RESULT_OK);

  const auto snapshots = g_backendRegistry.snapshots();
  // Whatever was attempted, nothing was ever started and no PCM fallback ran.
  for (const auto& snapshot : snapshots) {
    assert(!snapshot.started);
    assert(!snapshot.typedStarted);
    assert(!formatLooksPcmTrackRequest(snapshot.requestedFormat));
  }
}

void testDsdRouteOverrideIsNotUsedForPlainPcmSources() {
  EngineHarness harness("twilight-dsd-route-pcm-source.dsf", kDsd64Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  // Force PCM output mode: the source is DSD but the user asked for PCM, so the
  // compatibility route must not be involved at all.
  assert(
      engine.setDspConfig(
          "{\"dsdOutputMode\":\"pcm\",\"dsdRoute\":{\"enabled\":true,\"backend\":\"asio\","
          "\"device\":\"dsd-proxy\"}}") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.front().requestedFormat);
  // PCM never rides the proxy device.
  assert(snapshots.front().info.deviceName != "dsd-proxy");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"dsdRouteOverrideActive\":false");
}

void testDsdKeepsSelectedWasapiDevice(const std::string& mode) {
  EngineHarness harness("twilight-issue218-dsd256.dsf", kDsd256Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputDevice("moonriver-endpoint") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"" + mode + "\"}") == TAE_RESULT_OK);
  assert(engine.play("pcm-192k.flac", 0.0) == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);

  const auto snapshots = g_backendRegistry.snapshots();
  for (const auto& snapshot : snapshots) {
    assert(snapshot.backendId == "wasapi-exclusive");
    assert(snapshot.info.deviceName == "moonriver-endpoint");
  }
  assert(snapshots.back().typedStarted);
  assert(formatLooksDopCarrier(snapshots.back().openedFormat));
  assert(snapshots.back().openedFormat.sampleRate == 705600);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":256");
  assertLatestPlaybackContains(engine, "\"actualSampleRate\":705600");
  assertLatestPlaybackContains(engine, "\"dsdRouteOverrideActive\":false");
}

void testAlsaNativeDsdAcceptsTransportFrameRate() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("alsa") == TAE_RESULT_OK);
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::AlsaTransportRate;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().openedFormat.sampleRate == kDsd64Rate / 8);
  assert(isDsdSampleFormat(snapshots.front().openedFormat.sampleFormat));
  assert(snapshots.front().typedStarted);
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdActualRate\":2822400");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"proven\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

void testUnixDoPRequiresExplicitSelection() {
  for (const std::string backend : {"alsa", "coreaudio-exclusive"}) {
    for (const std::string mode : {"auto", "dop"}) {
      EngineHarness harness;
      auto& engine = harness.engine();
      assert(engine.setOutputBackend(backend) == TAE_RESULT_OK);
      assert(engine.setOutputDevice(backend == "alsa" ? "hw:0,0" : "core-test") == TAE_RESULT_OK);
      assert(engine.setDspConfig("{\"dsdOutputMode\":\"" + mode + "\"}") == TAE_RESULT_OK);
      g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Unsupported;
      g_fakeDopBehavior = FakeDopBehavior::CandidateUntilStart;
      assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
      const size_t expected = mode == "auto" && backend == "alsa" ? 2 : 1;
      assert(waitForStartedBackendCount(expected));
      const auto snapshots = g_backendRegistry.snapshots();
      if (mode == "dop") {
        assert(snapshots.size() == 1 && snapshots.front().typedStarted);
        assert(snapshots.front().requestedFormat.dopEncoded);
        assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
      } else {
        assert(snapshots.size() == expected);
        if (backend == "alsa") {
          assert(!snapshots.front().started && snapshots.front().closed);
          assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
        }
        assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
        for (const auto& snapshot : snapshots) assert(!snapshot.requestedFormat.dopEncoded);
        assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
      }
    }
  }
}

void testAsioDopModeDoesNotTryNativeDsd() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testAsioDopCandidateIsProvenAfterStart() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}") == TAE_RESULT_OK);
  g_fakeDopBehavior = FakeDopBehavior::CandidateUntilStart;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(snapshots.front().started);
  assert(snapshots.front().typedStarted);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testAsioDopCandidateAfterStartFallsBackToPcm() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}") == TAE_RESULT_OK);
  g_fakeDopBehavior = FakeDopBehavior::CandidateAfterStart;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(snapshots.front().started);
  assert(snapshots.front().typedStarted);
  assert(snapshots.front().stopped);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
  assert(snapshots.back().started);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dop_passthrough_unproven\"");
}

void testNativeDsdMuteTimeoutStopsWithoutAdvancingPosition() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setOutputConfig(
             "{\"dsdMutePreRollFrames\":0,\"dsdMutePostRollFrames\":0,\"dsdMuteTimeoutFrames\":3}") ==
         TAE_RESULT_OK);
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::CandidateAfterStart;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(backend->typedStarted);
  renderBackendTypedBytes(backend, 4);

  assert(waitUntil([&] {
    const auto snapshots = g_backendRegistry.snapshots();
    return jsonContains(engine.getPlaybackInfoJson(), "\"perfectReasonCode\":\"dsd_mute_lock_timeout\"") &&
           !snapshots.empty() && snapshots.back().stopCalls > 0 && snapshots.back().closeCalls > 0;
  }));
  assertLatestPlaybackContains(engine, "\"state\":\"stopped\"");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dsd_mute_lock_timeout\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assertLatestPlaybackContains(engine, "\"sourceExact\":false");
  assertLatestPlaybackContains(engine, "\"position\":0");

  const auto snapshots = g_backendRegistry.snapshots();
  assert(!snapshots.empty());
  assert(snapshots.back().stopCalls > 0);
  assert(snapshots.back().closeCalls > 0);
}

void testNativeDsdLargeCallbackBeforeLockConfirmationKeepsPlaying() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"dsdMutePreRollFrames\":0,\"dsdMutePostRollFrames\":0}") == TAE_RESULT_OK);
  // ASIO native DSD callbacks are commonly 8192+ byte frames and the IPC host
  // renders ahead before start() returns, i.e. before the pipeline can read the
  // Proven runtime facts. That callback alone exceeds the default 4096-frame
  // lock timeout and must not stop playback.
  g_renderFramesDuringStart = 8192;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(backend->typedStarted);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"proven\"");
  renderBackendTypedBytes(backend, 8192);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"dsdMuteState\":\"ready\""); }));
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assert(!jsonContains(engine.getPlaybackInfoJson(), "dsd_mute_lock_timeout"));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(snapshots.back().stopCalls == 0);
}

void assertDsdToPcmTransitionMutesFloat(DsdMode sourceMode, const char* expectedTransition) {
  EngineHarness harness;
  AudioPipeline pipeline;

  QueueItem dsd;
  dsd.id = sourceMode == DsdMode::Native ? "native-to-pcm" : "dop-to-pcm";
  dsd.source = harness.dsdPath();

  std::string error;
  const char* dsdConfig = sourceMode == DsdMode::Native
                              ? "{\"dsdOutputMode\":\"native\"}"
                              : "{\"dsdOutputMode\":\"dop\"}";
  assert(
      pipeline.play(dsd, std::nullopt, 0.0, "asio", "auto", 1.0, dsdConfig, true, &error) ==
      TAE_RESULT_OK);
  pipeline.stop();

  QueueItem pcm;
  pcm.id = "pcm-after-dsd";
  pcm.source = "pcm-after-dsd.flac";
  assert(
      pipeline.play(pcm, std::nullopt, 0.0, "asio", "auto", 0.5, "{}", true, &error) ==
      TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  const PipelineStatus opened = pipeline.status();
  assert(opened.outputInfo.diagnostics.dsdMuteTransition == expectedTransition);
  const auto preRoll = renderBackendFrames(backend, 256);
  const auto postRoll = renderBackendFrames(backend, 256);
  assert(std::all_of(preRoll.begin(), preRoll.end(), [](float sample) { return sample == 0.0f; }));
  assert(std::all_of(postRoll.begin(), postRoll.end(), [](float sample) { return sample == 0.0f; }));
  assert(std::abs(pipeline.status().positionSeconds) < 0.0000001);

  const auto media = renderBackendFrames(backend, 1);
  assert(bufferHasSampleAbove(media, 0.01f));
  assert(pipeline.status().positionSeconds > 0.0);
  pipeline.stop();
}

void testDsdToPcmTransitionsMuteFloatWithoutAdvancingPosition() {
  assertDsdToPcmTransitionMutesFloat(DsdMode::Native, "native-to-pcm");
  assertDsdToPcmTransitionMutesFloat(DsdMode::Dop, "dop-to-pcm");
}

void testAsioPcmModeDoesNotTryNativeDsd() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"pcm\"}") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.front().requestedFormat);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReason\":\"DSD output mode forced PCM\"");
}

void testAsioNativeDsdMismatchFallsBackToDop() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Mismatch;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assert(!snapshots.front().started);
  assert(!snapshots.front().typedStarted);
  assert(formatLooksDopCarrier(snapshots.back().requestedFormat));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"mismatch\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRequestedRate\":2822400");
  assertLatestPlaybackContains(engine, "Fake ASIO runtime sample type is not Native DSD");
}

void testAsioNativeDsdAndDopFailureFallsBackToPcm() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Mismatch;
  g_fakeDopBehavior = FakeDopBehavior::Unproven;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(3));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 3);
  assert(formatLooksDsdSourceRequest(snapshots[0].requestedFormat));
  assert(!snapshots[0].started);
  assert(!snapshots[0].typedStarted);
  assert(formatLooksDopCarrier(snapshots[1].requestedFormat));
  assert(!snapshots[1].started);
  assert(!snapshots[1].typedStarted);
  assertFormatLooksDsdPcmFallbackRequest(snapshots[2].requestedFormat);
  assert(snapshots[2].started);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"mismatch\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRequestedRate\":2822400");
  assertLatestPlaybackContains(engine, "Fake ASIO runtime sample type is not Native DSD");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dop_passthrough_unproven\"");
}

void testAsioNativeDsdUnsupportedAndDopFailureFallsBackToPcm() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Unsupported;
  g_fakeDopBehavior = FakeDopBehavior::Unproven;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(3));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 3);
  assert(formatLooksDsdSourceRequest(snapshots[0].requestedFormat));
  assert(!snapshots[0].started);
  assert(!snapshots[0].typedStarted);
  assert(formatLooksDopCarrier(snapshots[1].requestedFormat));
  assert(!snapshots[1].started);
  assert(!snapshots[1].typedStarted);
  assertFormatLooksDsdPcmFallbackRequest(snapshots[2].requestedFormat);
  assert(snapshots[2].started);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"unsupported\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRequestedRate\":2822400");
  assertLatestPlaybackContains(engine, "Fake ASIO backend does not advertise Native DSD support");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dop_passthrough_unproven\"");
}

void testDsd256StartsOnWasapiExclusiveDop() {
  // After G2 (DoP DSD256/512 support), DSD256 on wasapi-exclusive now enters
  // DoP with a 705600 carrier instead of falling back to PCM. The fake
  // wasapi-exclusive backend proves DoP passthrough when the carrier is
  // accepted, so dsdMode resolves to "dop".
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd256.dsf", kDsd256Rate);
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(snapshots.front().requestedFormat.sampleRate == 705600);
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":256");
}

void testDsd512StartsOnWasapiExclusiveDop() {
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd512-dop.dsf", kDsd512Rate);
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(snapshots.front().requestedFormat.sampleRate == 1411200);
  assert(snapshots.front().requestedFormat.bitDepth == 24);
  assert(snapshots.front().requestedFormat.sampleFormat == AudioSampleFormat::Int24Interleaved);
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":512");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

void testDsd256StartsOnAsioNativeDsd() {
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd256.dsf", kDsd256Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().requestedFormat.sampleRate == kDsd256Rate);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":256");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"proven\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

void testNativeDsdPositionUsesBitSampleFrames() {
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd64-position.dsf", kDsd64Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  // This 8-byte source isolates bit-frame position conversion; mute-roll
  // progression is covered by the separate guard tests, not host scheduling.
  assert(engine.setOutputConfig(
             "{\"dsdMutePreRollFrames\":0,\"dsdMutePostRollFrames\":0}") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  auto state = waitForLatestStartedBackendState();
  assert(state);
  const bool positionAdvanced = waitUntil([&] {
    renderBackendFrames(state, 8);
    return playbackJsonNumber(engine.getPlaybackInfoJson(), "position") > 0.0;
  });
  if (!positionAdvanced) {
    std::fprintf(stderr, "Native DSD position did not advance: %s\n", engine.getPlaybackInfoJson().c_str());
  }
  assert(positionAdvanced);

  const std::string json = engine.getPlaybackInfoJson();
  const double position = playbackJsonNumber(json, "position");
  const double expected = (8.0 * 8.0) / static_cast<double>(kDsd64Rate);
  if (std::abs(position - expected) > 0.000001) {
    std::fprintf(stderr, "Native DSD position mismatch: expected %.12f got %.12f\nPlayback JSON: %s\n", expected, position, json.c_str());
    std::abort();
  }
}

void testDsd512StartsOnAsioNativeDsd() {
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd512.dsf", kDsd512Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assert(snapshots.front().requestedFormat.sampleRate == kDsd512Rate);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":512");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"proven\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
}

void testDsd512ForcedPcmUsesExplicitFallbackRate() {
  EngineHarness harness("twilight-phase6d-runtime-reroute-dsd512-pcm.dsf", kDsd512Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"pcm\"}") == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.front().requestedFormat, 1411200);
  assert(snapshots.front().requestedFormat.sampleFormat == AudioSampleFormat::Float32Interleaved);
  assertLatestPlaybackContains(engine, "\"isDsd\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"dsdRate\":512");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dsd_output_mode_pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReason\":\"DSD output mode forced PCM\"");
}

void testSacdIsoTrackUsesAsioNativeDsd() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  const auto iso = writeSacdIsoFixture("twilight-sacd-runtime-native.iso");
  const std::string source = iso.string() + "?area=stereo&track=1";

  assert(engine.play(source, 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assert(formatLooksDsdSourceRequest(snapshots.front().requestedFormat));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdRuntimeState\":\"proven\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":true");
  std::error_code ignored;
  std::filesystem::remove(iso, ignored);
}

void testSacdIsoTrackFallsBackToPcmWhenProcessingActive() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  const auto iso = writeSacdIsoFixture("twilight-sacd-runtime-pcm.iso");
  const std::string source = iso.string() + "?area=stereo&track=1";

  assert(engine.play(source, 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.front().requestedFormat);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  // Volume is a transport control, not the DSP chain, so it reports its own code.
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dsd_volume_pcm_fallback\"");
  std::error_code ignored;
  std::filesystem::remove(iso, ignored);
}

void testDsdDownratePolicyNegotiatesRateFirstAndReportsActualRate() {
  EngineHarness harness("twilight-ap105-downrate-dsd256.dsf", kDsd256Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"auto\",\"dsdRatePolicy\":\"downrate\"}") ==
         TAE_RESULT_OK);
  g_maxNativeDsdSampleRate = kDsd128Rate;
  g_maxDopCarrierSampleRate = kDsd128Rate / 16;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(3));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() >= 3);
  assert(snapshots[0].requestedFormat.sampleRate == kDsd256Rate);
  assert(formatLooksDsdSourceRequest(snapshots[0].requestedFormat));
  assert(snapshots[1].requestedFormat.sampleRate == kDsd256Rate / 16);
  assert(formatLooksDopCarrier(snapshots[1].requestedFormat));
  assert(snapshots[2].requestedFormat.sampleRate == kDsd128Rate);
  assert(formatLooksDsdSourceRequest(snapshots[2].requestedFormat));
  assertLatestPlaybackContains(engine, "\"dsdRate\":256");
  assertLatestPlaybackContains(engine, "\"actualDsdRate\":128");
  assertLatestPlaybackContains(engine, "\"dsdRatePolicy\":\"downrate\"");
  assertLatestPlaybackContains(engine, "\"dsdConversion\":\"downrate\"");
  assertLatestPlaybackContains(engine, "\"dsdConversionReason\":\"dsd_downrated\"");
  assertLatestPlaybackContains(engine, "\"sourceExact\":false");
  assertLatestPlaybackContains(engine, "\"resampled\":true");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dsd_downrated\"");
}

void testDsdDownratePolicyFallsBackToPcmAfterAllDsdRatesAreRejected() {
  EngineHarness harness("twilight-ap105-downrate-pcm-dsd256.dsf", kDsd256Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"auto\",\"dsdRatePolicy\":\"downrate\"}") ==
         TAE_RESULT_OK);
  g_maxNativeDsdSampleRate = kDsd64Rate - 1;
  g_maxDopCarrierSampleRate = (kDsd64Rate / 16) - 1;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(7));
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() >= 7);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat, kDsd256Rate / 16);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"dsdRatePolicy\":\"downrate\"");
  assertLatestPlaybackContains(engine, "\"dsdConversion\":\"pcm-fallback\"");
  assertLatestPlaybackContains(engine, "\"dsdConversionReason\":\"dsd_converted_to_pcm\"");
}

void testDsdExactPolicyRejectsUnavailableSourceRateWithoutPcmFallback() {
  EngineHarness harness("twilight-ap105-exact-dsd256.dsf", kDsd256Rate);
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"auto\",\"dsdRatePolicy\":\"exact\"}") ==
         TAE_RESULT_OK);
  g_maxNativeDsdSampleRate = kDsd128Rate;
  g_maxDopCarrierSampleRate = kDsd128Rate / 16;

  assert(engine.play(harness.dsdPath(), 0.0) != TAE_RESULT_OK);
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  assert(formatLooksDsdSourceRequest(snapshots[0].requestedFormat));
  assert(formatLooksDopCarrier(snapshots[1].requestedFormat));
  assert(!snapshots[0].started);
  assert(!snapshots[1].started);
}

void testDopMismatchFallsBackWithStableCode() {
  EngineHarness harness;
  auto& engine = harness.engine();
  g_fakeDopBehavior = FakeDopBehavior::Mismatch;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(!snapshots.front().started);
  assert(!snapshots.front().typedStarted);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
  assert(snapshots.back().started);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dop_carrier_mismatch\"");
}

void testDopUnprovenFallsBackWithStableCode() {
  EngineHarness harness;
  auto& engine = harness.engine();
  g_fakeDopBehavior = FakeDopBehavior::Unproven;

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  assert(formatLooksDopCarrier(snapshots.front().requestedFormat));
  assert(!snapshots.front().started);
  assert(!snapshots.front().typedStarted);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
  assert(snapshots.back().started);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dop_passthrough_unproven\"");
}

void testInitialNonUnityVolumeUsesPcmFallback() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  assertFormatLooksDsdPcmFallbackRequest(snapshots.front().requestedFormat);
  assertLatestPlaybackContains(engine, "\"volume\":0.5");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  // Non-unity volume is the one blocker a listener hits by default (70%), and
  // the DSP-chain advice does not apply to it: direct mode leaves volume alone.
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dsd_volume_pcm_fallback\"");
}

/**
 * A DSD track parked in PCM fallback by non-unity volume must not reopen the
 * device on every volume tick.
 *
 * The reroute decision asked "we want Native DSD and we are on PCM, so restart"
 * without checking whether the restart could possibly reach DSD. The open path
 * re-applied the volume check and landed back in PCM, so each tick of the volume
 * slider cost a full device close/open and an audible gap, forever.
 */
void testNonUnityVolumeTicksDoNotRestartDsdPlayback() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");

  const size_t backendCountBefore = g_backendRegistry.snapshots().size();
  for (int step = 0; step < 6; ++step) {
    assert(engine.setVolume(0.30 + 0.05 * static_cast<double>(step)) == TAE_RESULT_OK);
  }

  // Still non-unity, so still PCM — but not one extra device open.
  assert(g_backendRegistry.snapshots().size() == backendCountBefore);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"dsd_volume_pcm_fallback\"");

  // Reaching unity clears the blocker, so re-negotiation must still happen.
  assert(engine.setVolume(1.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(backendCountBefore + 1));
  assertLatestPlaybackContains(engine, "\"volume\":1");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testEqEnableRequestsPcmReroute() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const char* eqJson =
      "{\"dspEnabled\":true,\"eqEnabled\":true,\"eqMode\":\"parametric\","
      "\"eqBands\":[{\"frequency\":1000,\"gain\":3,\"q\":1,\"filterType\":\"peak\"}]}";
  assert(engine.setDspConfig(eqJson) == TAE_RESULT_OK);

  assert(waitForStartedBackendCount(2));
  const auto snapshots = g_backendRegistry.snapshots();
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
  assertLatestPlaybackContains(engine, "\"eqActive\":true");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReason\":\"DSD processing active; falling back to PCM\"");
}

/**
 * A scene whose nodes are all disabled must not cost a DSD source its
 * passthrough.
 *
 * ApplyDspState carries two descriptions of the DSP: the graph that runs, and
 * the renderer's legacy module toggles. A scene with the equalizer node off
 * still ships `eqEnabled: true`, and the passthrough gate used to read the
 * toggle - so anyone who had ever switched the EQ on lost DSD passthrough
 * permanently while the graph processed nothing at all.
 */
void testDisabledGraphKeepsDsdPassthroughDespiteLegacyEqFlag() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const char* flatSceneState =
      "{\"revision\":1,\"processing\":{\"dspEnabled\":true,\"eqEnabled\":true,\"eqMode\":\"graphic\","
      "\"eqPreamp\":0,\"gapless\":true},\"sceneId\":\"flat\",\"graph\":{\"version\":2,\"nodes\":["
      "{\"id\":\"equalizer\",\"type\":\"equalizer\",\"enabled\":false,"
      "\"params\":{\"mode\":\"graphic\",\"preampDb\":0,\"bands\":[]}},"
      "{\"id\":\"meter\",\"type\":\"meter\",\"enabled\":true,\"params\":{}}],"
      "\"outputStage\":{\"targetSampleRate\":\"device\",\"resamplerQuality\":\"native\","
      "\"dither\":\"off\",\"safetyClamp\":true}}}";
  assert(engine.applyDspState(1, flatSceneState) == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

/**
 * The same scene with one node switched back on must still force PCM: the graph
 * is the authority in both directions.
 */
void testEnabledGraphNodeStillForcesDsdPcmFallback() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const char* activeSceneState =
      "{\"revision\":1,\"processing\":{\"dspEnabled\":true,\"eqEnabled\":false,\"gapless\":true},"
      "\"sceneId\":\"active\",\"graph\":{\"version\":2,\"nodes\":["
      "{\"id\":\"equalizer\",\"type\":\"equalizer\",\"enabled\":true,"
      "\"params\":{\"mode\":\"parametric\",\"preampDb\":0,"
      "\"bands\":[{\"frequency\":1000,\"gain\":3,\"q\":1,\"filterType\":\"peak\"}]}}]}}";
  assert(engine.applyDspState(1, activeSceneState) == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
}

/**
 * A scene generated from the module toggles enables the equalizer node as soon as
 * the toggle is on. An untouched 10-band EQ is still bit-transparent, so it must
 * not cost the source its passthrough either.
 */
void testEnabledButFlatGraphEqKeepsDsdPassthrough() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const char* flatBandsState =
      "{\"revision\":1,\"processing\":{\"dspEnabled\":true,\"eqEnabled\":true,\"gapless\":true},"
      "\"sceneId\":\"flat-bands\",\"graph\":{\"version\":2,\"nodes\":["
      "{\"id\":\"equalizer\",\"type\":\"equalizer\",\"enabled\":true,"
      "\"params\":{\"mode\":\"graphic\",\"preampDb\":0,\"bands\":["
      "{\"frequency\":31,\"gain\":0,\"q\":1,\"filterType\":\"peak\",\"enabled\":true},"
      "{\"frequency\":1000,\"gain\":0,\"q\":1,\"filterType\":\"peak\",\"enabled\":true}]}}]}}";
  assert(engine.applyDspState(1, flatBandsState) == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

/**
 * A flat equalizer is bit-transparent, so the legacy config-only path must not
 * report it as processing either.
 */
void testFlatLegacyEqKeepsDsdPassthrough() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const char* flatEqJson =
      "{\"dspEnabled\":true,\"eqEnabled\":true,\"eqMode\":\"graphic\",\"eqPreamp\":0,"
      "\"eqBands\":[{\"frequency\":1000,\"gain\":0,\"q\":1,\"filterType\":\"peak\"},"
      "{\"frequency\":4000,\"gain\":0,\"q\":1,\"filterType\":\"peak\"}]}";
  assert(engine.setDspConfig(flatEqJson) == TAE_RESULT_OK);

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testVolumeChangeRequestsPcmReroute() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);

  assert(waitForStartedBackendCount(2));
  const auto snapshots = g_backendRegistry.snapshots();
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
  assertLatestPlaybackContains(engine, "\"volume\":0.5");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
}

void testUnityVolumeReentersForcedDopFromPcm() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}") == TAE_RESULT_OK);
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertFormatLooksDsdPcmFallbackRequest(g_backendRegistry.snapshots().front().requestedFormat);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");

  assert(engine.setVolume(1.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(formatLooksDopCarrier(snapshots.back().requestedFormat));
  assert(snapshots.back().started);
  assert(snapshots.back().typedStarted);
  assertLatestPlaybackContains(engine, "\"volume\":1");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testDsdOutputModePcmRequestsPcmReroute() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.setDspConfig("{\"dsdOutputMode\":\"pcm\"}") == TAE_RESULT_OK);

  assert(waitForStartedBackendCount(2));
  const auto snapshots = g_backendRegistry.snapshots();
  assertFormatLooksDsdPcmFallbackRequest(snapshots.back().requestedFormat);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assertLatestPlaybackContains(engine, "\"perfectReason\":\"DSD output mode forced PCM\"");
}

void testDsdOutputModeDopReentersDopPath() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setDspConfig("{\"dsdOutputMode\":\"pcm\"}") == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertFormatLooksDsdPcmFallbackRequest(g_backendRegistry.snapshots().back().requestedFormat);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");

  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}") == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));
  const auto snapshots = g_backendRegistry.snapshots();
  assert(formatLooksDopCarrier(snapshots.back().requestedFormat));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testSeekReevaluatesDsdPath() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.seek(5.0) == TAE_RESULT_OK);

  assert(waitForStartedBackendCount(2));
  const auto snapshots = g_backendRegistry.snapshots();
  assert(formatLooksDopCarrier(snapshots.back().requestedFormat));
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
}

void testPausedSettingsFallbackBeforeResume() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");

  const char* eqJson =
      "{\"dspEnabled\":true,\"eqEnabled\":true,\"eqMode\":\"parametric\","
      "\"eqBands\":[{\"frequency\":1000,\"gain\":3,\"q\":1,\"filterType\":\"peak\"}]}";
  assert(engine.setDspConfig(eqJson) == TAE_RESULT_OK);

  assert(waitForStartedBackendCount(2));
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");

  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
  assert(g_backendRegistry.snapshots().size() == 2);
}

void testExclusiveAutoReleasePreservesPauseAcrossBackends() {
  for (const std::string backendId : {"wasapi-exclusive", "asio", "coreaudio-exclusive", "alsa"}) {
    EngineHarness harness;
    auto& engine = harness.engine();
    assert(engine.setOutputBackend(backendId) == TAE_RESULT_OK);
    if (backendId == "alsa") assert(engine.setOutputDevice("hw:0,0") == TAE_RESULT_OK);
    assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
    assert(engine.loadQueue("[{\"id\":\"track\",\"source\":\"exclusive-release.flac\"}]", 0) == TAE_RESULT_OK);
    assert(engine.setVolume(0.4) == TAE_RESULT_OK);
    assert(engine.setPlaybackRate(1.25) == TAE_RESULT_OK);
    assert(engine.play("exclusive-release.flac", 0.25) == TAE_RESULT_OK);
    assert(engine.pause() == TAE_RESULT_OK);
    const double position = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assertLatestPlaybackContains(engine, "\"outputReleased\":true");
    assertLatestPlaybackContains(engine, "\"exclusive\":false");
    assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
    const auto released = g_backendRegistry.snapshots();
    assert(released.size() == 1 && released.front().closed);
    std::this_thread::sleep_for(std::chrono::milliseconds(1100));
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") == position);
    assert(engine.pause() == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
    assertLatestPlaybackContains(engine, "\"outputReleased\":false");
    assertLatestPlaybackContains(engine, "\"queueIndex\":0");
    assertLatestPlaybackContains(engine, "\"volume\":0.4");
    assertLatestPlaybackContains(engine, "\"playbackRate\":1.25");
    assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - position) < 0.001);
    const auto resumed = g_backendRegistry.snapshots();
    assert(resumed.size() == 2 && !resumed.back().closed);
    assert(resumed.back().backendId == backendId);
  }
}

void testExclusiveAutoReleaseDefaultsOffAndIgnoresSharedOutput() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.play("exclusive-manual.flac", 0.0) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(!g_backendRegistry.snapshots().back().closed);
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(g_backendRegistry.snapshots().back().closed);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":false}") == TAE_RESULT_OK);
  assert(g_backendRegistry.snapshots().size() == 1);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(!g_backendRegistry.snapshots().back().closed);
  assert(engine.stop() == TAE_RESULT_OK);
  assert(engine.setOutputBackend("wasapi") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(engine.play("exclusive-shared.flac", 0.0) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(!g_backendRegistry.snapshots().back().closed);
}

void testExclusiveReleasedPauseEditsAndResumeFailureRetainContext() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(engine.play("exclusive-resume.flac", 0.15) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(engine.seek(0.5) == TAE_RESULT_OK);
  assert(engine.setVolume(0.3) == TAE_RESULT_OK);
  assert(engine.setPlaybackRate(1.5) == TAE_RESULT_OK);
  assert(engine.setOutputDevice("second-dac") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true,\"preferredBufferSize\":512}") == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dspEnabled\":true,\"crossfeedStrength\":0.4}") == TAE_RESULT_OK);
  assert(g_backendRegistry.snapshots().size() == 1);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  g_fakeTopologyOpenFailures = 1;
  assert(engine.pause() != TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assertLatestPlaybackContains(engine, "\"outputReleased\":true");
  assertLatestPlaybackContains(engine, "\"position\":0.5");
  assertLatestPlaybackContains(engine, "\"source\":\"exclusive-resume.flac\"");
  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"position\":0.5");
  assertLatestPlaybackContains(engine, "\"volume\":0.3");
  assertLatestPlaybackContains(engine, "\"playbackRate\":1.5");
  assertLatestPlaybackContains(engine, "\"outputDevice\":\"second-dac\"");
  assert(g_backendRegistry.snapshots().back().outputConfig.preferredBufferSize == 512);
}

void testExclusiveReleasedPausePreservesCueQueueIdentity() {
  EngineHarness harness;
  auto& engine = harness.engine();
  const std::string queue =
      "[{\"id\":\"cue-1\",\"source\":\"exclusive-cue.flac\",\"duration\":0.5,"
      "\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.5}},"
      "{\"id\":\"cue-2\",\"source\":\"exclusive-cue.flac\",\"duration\":0.5,"
      "\"cueRange\":{\"startSeconds\":0.5,\"endSeconds\":1}}]";
  assert(engine.loadQueue(queue, 1) == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(engine.play("exclusive-cue.flac", 0.1) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(engine.seek(0.2) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
  assertLatestPlaybackContains(engine, "\"position\":0.2");
  assert(decoderSeekObserved(0.7));
}

void testExclusiveAutoReleasePreservesDsdTransport() {
  for (const std::string backendId : {"wasapi-exclusive", "asio"}) {
    EngineHarness harness;
    auto& engine = harness.engine();
    assert(engine.setOutputBackend(backendId) == TAE_RESULT_OK);
    assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
    assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
    assert(engine.pause() == TAE_RESULT_OK);
    assert(engine.pause() == TAE_RESULT_OK);
    const auto resumed = g_backendRegistry.snapshots().back();
    if (backendId == "asio") {
      assert(formatLooksDsdSourceRequest(resumed.requestedFormat));
      assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
    } else {
      assert(formatLooksDopCarrier(resumed.requestedFormat));
      assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
    }
  }
}

void testQueueCursorSelectsSameFileCueWithoutReloadingContent() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.selectQueueIndex(0) == TAE_RESULT_INVALID_ARGUMENT);
  const std::string queue =
      "[{\"id\":\"cue-1\",\"source\":\"cursor-cue.flac\",\"duration\":0.5,"
      "\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.5}},"
      "{\"id\":\"cue-2\",\"source\":\"cursor-cue.flac\",\"duration\":0.5,"
      "\"cueRange\":{\"startSeconds\":0.5,\"endSeconds\":1}}]";
  assert(engine.loadQueue(queue, 0) == TAE_RESULT_OK);
  assert(engine.selectQueueIndex(1) == TAE_RESULT_OK);
  assert(engine.selectQueueIndex(2) == TAE_RESULT_INVALID_ARGUMENT);
  assert(engine.selectQueueIndex(-1) == TAE_RESULT_INVALID_ARGUMENT);
  assert(engine.play("cursor-cue.flac", 0.1) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
  assert(decoderSeekObserved(0.6));
  assert(engine.selectQueueIndex(0) == TAE_RESULT_OK);
  assert(engine.play("cursor-cue.flac", 0.1) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"queueIndex\":0");
  assert(decoderSeekObserved(0.1));
}

void testSleepPauseAtTrackEndBlocksNativeSuccessors() {
  for (const double volume : {1.0, 0.42}) {
    for (const std::string mode : {"sequential", "repeat"}) {
      for (const double overlap : {0.0, 0.05}) {
        EngineHarness harness;
        auto& engine = harness.engine();
        assert(engine.setVolume(volume) == TAE_RESULT_OK);
        assert(engine.setDspConfig("{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":" + std::to_string(overlap) + "}") == TAE_RESULT_OK);
        const std::string item = "\"source\":\"sleep-boundary.flac\",\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.08}";
        assert(engine.loadQueue("[{\"id\":\"one\"," + item + "},{\"id\":\"two\"," + item + "}]", 0) == TAE_RESULT_OK);
        assert(engine.setPlayMode(mode) == TAE_RESULT_OK);
        assert(engine.play("sleep-boundary.flac", 0.0) == TAE_RESULT_OK);
        const auto backend = waitForLatestStartedBackendState();
        assert(backend);
        assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
        assert(engine.setPauseAtTrackEnd(true) == TAE_RESULT_OK);
        renderBackendFrames(backend, 4000);
        renderBackendFrames(backend, 256);
        assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"state\":\"paused\""); }));
        assertLatestPlaybackContains(engine, "\"queueIndex\":0");
        assertLatestPlaybackContains(engine, "\"trackSerial\":1");
        assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") >= 0.079);
        assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "volume") - volume) < 0.001);
        assert(engine.setPauseAtTrackEnd(false) == TAE_RESULT_OK);
        assert(engine.play("sleep-boundary.flac", 0.0) == TAE_RESULT_OK);
        assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
      }
    }
  }
}

void testNaturalBoundariesCountIdenticalOccurrencesAndLogicalCycles() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":0}") == TAE_RESULT_OK);
  const std::string item = "\"id\":\"duplicate\",\"source\":\"boundary-cue.flac\","
      "\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.08}";
  // Both occurrences intentionally have identical ids, source, and CUE range.
  // Logical last -> first is native 0 -> 1, not a native queue wrap.
  assert(engine.loadQueue("[{" + item + ",\"logicalQueueEnd\":true},{" + item +
      ",\"logicalQueueEnd\":false}]", 0) == TAE_RESULT_OK);
  assert(engine.play("boundary-cue.flac", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  const auto revision = playbackJsonNumber(engine.getPlaybackInfoJson(), "queueRevision");
  renderBackendFrames(backend, 3600);
  assert(waitUntil([&] { return playbackJsonNumber(engine.getPlaybackInfoJson(), "trackSerial") == 1; }));
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
  assertLatestPlaybackContains(engine, "\"queueSerial\":1");
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "trackTimeMs") > 0);
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "queueTimeMs") > 0);
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "queueRevision") == revision);
  renderBackendFrames(backend, 3600);
  // Float output declares EOF on its next empty callback, after its last PCM.
  renderBackendFrames(backend, 256);
  const bool ended = waitUntil([&] { return playbackJsonNumber(engine.getPlaybackInfoJson(), "trackSerial") == 2; });
  if (!ended) std::fprintf(stderr, "boundary snapshot: %s\n", engine.getPlaybackInfoJson().c_str());
  assert(ended);
  assertLatestPlaybackContains(engine, "\"state\":\"stopped\"");
  assertLatestPlaybackContains(engine, "\"queueSerial\":1");
  // Explicit transport is not EOF, even if source/index/position would look like a wrap.
  assert(engine.selectQueueIndex(0) == TAE_RESULT_OK);
  assert(engine.play("boundary-cue.flac", 0.0) == TAE_RESULT_OK);
  assert(engine.seek(0.02) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(engine.next() == TAE_RESULT_OK);
  assert(engine.stop() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"trackSerial\":2");
  assertLatestPlaybackContains(engine, "\"queueSerial\":1");
}

void testNaturalSameIndexRepeatBoundaries(bool logicalQueueEnd) {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":0}") == TAE_RESULT_OK);
  assert(engine.loadQueue("[{\"id\":\"one\",\"source\":\"repeat-boundary.flac\","
      "\"logicalQueueEnd\":" + std::string(logicalQueueEnd ? "true" : "false") +
      ",\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.08}}]", 0) == TAE_RESULT_OK);
  assert(engine.setPlayMode("repeat") == TAE_RESULT_OK);
  assert(engine.play("repeat-boundary.flac", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  for (int boundary = 1; boundary <= 3; ++boundary) {
    assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
    renderBackendFrames(backend, 3600);
    assert(waitUntil([&] { return playbackJsonNumber(engine.getPlaybackInfoJson(), "trackSerial") == boundary; }));
    assertLatestPlaybackContains(engine, "\"queueIndex\":0");
    assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "queueSerial") == (logicalQueueEnd ? boundary : 0));
  }
}

void testQueueRebindKeepsDecoderAndTransport(bool paused, bool releaseOutput = false) {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputConfig(std::string("{\"releaseExclusiveOnPause\":") +
      (releaseOutput ? "true}" : "false}")) == TAE_RESULT_OK);
  const std::string selected = "{\"id\":\"current\",\"source\":\"rebind-current.flac\"}";
  const std::string next = "{\"id\":\"new\",\"source\":\"rebind-next.flac\"}";
  assert(engine.loadQueue("[{\"id\":\"previous\",\"source\":\"previous.flac\"}," + selected + "]", 1) == TAE_RESULT_OK);
  assert(engine.setPlayMode("listLoop") == TAE_RESULT_OK);
  assert(engine.play("rebind-current.flac", 0.25) == TAE_RESULT_OK);
  if (paused) assert(engine.pause() == TAE_RESULT_OK);
  std::string before = engine.getPlaybackInfoJson();
  if (!releaseOutput) assert(waitUntil([&] {
    before = engine.getPlaybackInfoJson();
    return jsonContains(before, "\"decodeHealthAvailable\":true");
  }));
  const auto backends = g_backendRegistry.snapshots();
  const auto oldRevision = playbackJsonNumber(engine.getQueueStateJson(), "revision");
  int applied = -1;
  assert(engine.rebindQueue("[" + selected + "," + next + "]", 0, "sequential", selected, 1, &applied) == TAE_RESULT_OK);
  assert(applied == 1);
  std::string after = engine.getPlaybackInfoJson();
  if (!releaseOutput) assert(waitUntil([&] {
    after = engine.getPlaybackInfoJson();
    return jsonContains(after, "\"decodeHealthAvailable\":true");
  }));
  assertLatestPlaybackContains(engine, paused ? "\"state\":\"paused\"" : "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"queueIndex\":0");
  assertLatestPlaybackContains(engine, "\"playMode\":\"sequential\"");
  assertLatestPlaybackContains(engine, "\"source\":\"rebind-current.flac\"");
  assert(playbackJsonNumber(after, "position") == playbackJsonNumber(before, "position"));
  if (!releaseOutput)
    assert(playbackJsonNumber(after, "decodeStreamToken") == playbackJsonNumber(before, "decodeStreamToken"));
  assert(playbackJsonNumber(engine.getQueueStateJson(), "revision") > oldRevision);
  const auto afterBackends = g_backendRegistry.snapshots();
  assert(afterBackends.size() == backends.size());
  for (size_t i = 0; i < backends.size(); ++i) {
    assert(afterBackends[i].openCalls == backends[i].openCalls);
    assert(afterBackends[i].startCalls == backends[i].startCalls);
    assert(afterBackends[i].stopCalls == backends[i].stopCalls);
    assert(afterBackends[i].closeCalls == backends[i].closeCalls);
  }
  // A stale occurrence cannot restore the previous queue, even for the same source.
  const auto committed = engine.getQueueStateJson();
  assert(engine.rebindQueue("[" + selected + "]", 0, "repeat", selected, 1, &applied) == TAE_RESULT_OK);
  assert(applied == 0 && engine.getQueueStateJson() == committed);
}

void testQueueRebindRejectsMalformedReplacementAndCueMismatch() {
  EngineHarness harness;
  auto& engine = harness.engine();
  const std::string current = "{\"id\":\"cue\",\"source\":\"rebind-cue.flac\",\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.5}}";
  const std::string other = "{\"id\":\"cue\",\"source\":\"rebind-cue.flac\",\"cueRange\":{\"startSeconds\":0.5,\"endSeconds\":1}}";
  assert(engine.loadQueue("[" + current + "]", 0) == TAE_RESULT_OK);
  assert(engine.play("rebind-cue.flac", 0.1) == TAE_RESULT_OK);
  const auto before = engine.getQueueStateJson();
  int applied = -1;
  assert(engine.rebindQueue("[" + other + "]", 0, "sequential", current, 0, &applied) == TAE_RESULT_INVALID_ARGUMENT);
  assert(applied == 0 && engine.getQueueStateJson() == before);
  assert(engine.rebindQueue("[" + current + "]", 0, "sequential", other, 0, &applied) == TAE_RESULT_OK);
  assert(applied == 0 && engine.getQueueStateJson() == before);
  assert(engine.rebindQueue("[" + current + "]", 5, "sequential", current, 0, &applied) == TAE_RESULT_INVALID_ARGUMENT);
  assert(applied == 0 && engine.getQueueStateJson() == before);
  assert(engine.rebindQueue("broken", 0, "sequential", current, 0, &applied) == TAE_RESULT_INVALID_ARGUMENT);
  assert(applied == 0 && engine.getQueueStateJson() == before);
}

void testQueueRebindClearsObsoletePreloadWithoutRestartingCurrent() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setDspConfig("{\"gapless\":true}") == TAE_RESULT_OK);
  const std::string selected = "{\"id\":\"current\",\"source\":\"auto-promote-current.flac\"}";
  assert(engine.loadQueue("[" + selected + ",{\"id\":\"old-next\",\"source\":\"auto-promote-next.flac\"}]", 0) == TAE_RESULT_OK);
  assert(engine.play("auto-promote-current.flac", 0) == TAE_RESULT_OK);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  const auto backend = waitForLatestStartedBackendState();
  int applied = 0;
  assert(engine.rebindQueue("[" + selected + "]", 0, "sequential", selected, 0, &applied) == TAE_RESULT_OK);
  assert(applied == 1);
  assertLatestPlaybackContains(engine, "\"preloadReady\":false");
  pumpBackend(backend, 64);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"state\":\"stopped\""); }));
  assertLatestPlaybackContains(engine, "\"source\":\"auto-promote-current.flac\"");
  assert(g_backendRegistry.snapshots().size() == 1);
}

void testPipelineRebindFencesPendingIdenticalOccurrencePromotion(bool typed) {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem first;
  first.id = "duplicate";
  first.source = typed ? "typed-gapless-current.flac" : "auto-promote-current.flac";
  std::string error;
  assert(pipeline.play(first, first, 0, "wasapi-exclusive", "auto", typed ? 1.0 : 0.5,
      "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  pumpBackend(backend, 20);
  int commits = 0;
  assert(!pipeline.rebindQueue(first, first, [&] { ++commits; }));
  assert(commits == 0);
  pipeline.stop();
}

void testQueueRebindPreservesMatchingLookaheadAcrossCursorRebase() {
  EngineHarness harness;
  auto& engine = harness.engine();
  const std::string current = "{\"id\":\"current\",\"source\":\"auto-promote-current.flac\"}";
  const std::string next = "{\"id\":\"next\",\"source\":\"auto-promote-next.flac\"}";
  assert(engine.loadQueue("[{\"id\":\"previous\",\"source\":\"previous.flac\"}," + current + "," + next + "]", 1) == TAE_RESULT_OK);
  assert(engine.play("auto-promote-current.flac", 0) == TAE_RESULT_OK);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  const auto backend = waitForLatestStartedBackendState();
  int applied = 0;
  assert(engine.rebindQueue("[" + current + "," + next + "]", 0, "sequential", current, 1, &applied) == TAE_RESULT_OK);
  assert(applied == 1);
  pumpBackend(backend, 20);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"queueIndex\":1"); }));
  assertLatestPlaybackContains(engine, "\"source\":\"auto-promote-next.flac\"");
  pumpBackend(backend, 64);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"state\":\"stopped\""); }));
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
  assert(g_backendRegistry.snapshots().size() == 1);
}

void testPipelineRebindDoesNotBlockDeviceCallback(bool typed) {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem current, next;
  current.id = "current";
  current.source = typed ? "typed-gapless-current.flac" : "auto-promote-current.flac";
  next.id = "next";
  next.source = typed ? "typed-gapless-next.flac" : "auto-promote-next.flac";
  std::string error;
  assert(pipeline.play(current, next, 0, "wasapi-exclusive", "auto", typed ? 1.0 : 0.5,
      "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  std::atomic<bool> entered{false}, release{false};
  bool applied = false;
  std::thread control([&] {
    applied = pipeline.rebindQueue(current, std::nullopt, [&] {
      entered = true;
      while (!release.load()) std::this_thread::yield();
    });
  });
  const bool ready = waitUntil([&] { return entered.load(); });
  // A real callback runs while control holds the pipeline mutex and the
  // transition gate. It must keep rendering the current stream without either
  // waiting for control or reading the obsolete upcoming stream.
  const auto started = std::chrono::steady_clock::now();
  const auto block = ready ? renderBackendFrames(backend, 64) : std::vector<float>{};
  const auto elapsed = std::chrono::steady_clock::now() - started;
  release = true;
  control.join();
  assert(ready && applied);
  assert(elapsed < std::chrono::milliseconds(100));
  assert(bufferHasSampleAbove(block, 0.01f));
  assert(pipeline.status().currentItem.id == current.id);
  assert(!pipeline.status().preloadReady);
  assert(g_backendRegistry.snapshots().size() == 1);
  pipeline.stop();
}

void testExclusiveAutoReleaseKeepsGaplessDeviceUntilQueueEnd(double volume) {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(engine.setVolume(volume) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"dspEnabled\":true,\"gapless\":true}") == TAE_RESULT_OK);
  assert(engine.loadQueue(
      "[{\"id\":\"first\",\"source\":\"auto-promote-current.flac\"},"
      "{\"id\":\"last\",\"source\":\"auto-promote-next.flac\"}]", 0) == TAE_RESULT_OK);
  assert(engine.play("auto-promote-current.flac", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&engine] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  pumpBackend(backend, 20);
  assert(waitUntil([&engine] { return jsonContains(engine.getPlaybackInfoJson(), "\"queueIndex\":1"); }));
  assert(g_backendRegistry.snapshots().size() == 1);
  assert(!g_backendRegistry.snapshots().front().closed);
  pumpBackend(backend, 64);
  assert(waitUntil([] { return g_backendRegistry.snapshots().front().closed; }));
  assertLatestPlaybackContains(engine, "\"state\":\"stopped\"");
  assertLatestPlaybackContains(engine, "\"outputReleased\":true");
}

void testExclusiveAutoReleaseRapidPauseResumeAndStop() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(engine.play("exclusive-rapid.flac", 0.25) == TAE_RESULT_OK);
  for (int i = 0; i < 8; ++i) {
    assert(engine.pause() == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assert(engine.pause() == TAE_RESULT_OK);
  }
  assert(engine.stop() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"stopped\"");
  assertLatestPlaybackContains(engine, "\"position\":0");
  for (const auto& backend : g_backendRegistry.snapshots()) assert(backend.closed);
  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"stopped\"");
}

void testExclusiveReleasedLiveStreamReconnectsAtCurrentStream() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputConfig("{\"releaseExclusiveOnPause\":true}") == TAE_RESULT_OK);
  assert(engine.play("https://radio.example/exclusive-live", 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  pumpBackend(backend, 8);
  assert(engine.pause() == TAE_RESULT_OK);
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") > 0.0);
  assertLatestPlaybackContains(engine, "\"duration\":0");
  assert(engine.pause() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"source\":\"https://radio.example/exclusive-live\"");
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") == 0.0);
  assert(g_backendRegistry.snapshots().size() == 2);
}

void testWasapiExclusiveTopologyUpdateReopensAndResumesPlaying() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play("wasapi-topology-playing.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.setOutputConfig("{\"preferredBufferSize\":512,\"wasapiExclusivePushMode\":true}") == TAE_RESULT_OK);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  const auto& backend = snapshots.front();
  assert(backend.openCalls == 2);
  assert(backend.setOutputConfigCalls == 2);
  assert(backend.startCalls == 2);
  assert(backend.stopCalls >= 1);
  assert(backend.closeCalls >= 1);
  assert(backend.outputConfig.preferredBufferSize == 512);
  assert(backend.outputConfig.wasapiExclusivePushMode);
  assert(backend.info.bufferSizeFrames == 512);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"bufferSizeFrames\":512");
}

void testAsioBufferAndOutputChannelChangesReopenWithoutConsumingPausedAudio() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assert(engine.play("asio-topology.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assert(engine.setOutputConfig("{\"preferredBufferSize\":8192,\"asioOutputChannelStart\":0}") == TAE_RESULT_OK);
  auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1 && snapshots.front().openCalls == 2);
  assert(snapshots.front().startCalls == 2 && snapshots.front().info.bufferSizeFrames == 8192);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"bufferSizeFrames\":8192");

  assert(engine.pause() == TAE_RESULT_OK);
  const double position = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
  g_renderFramesDuringStart = 256;
  assert(engine.setOutputConfig("{\"preferredBufferSize\":8192,\"asioOutputChannelStart\":4}") == TAE_RESULT_OK);
  snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1 && snapshots.front().openCalls == 3);
  assert(snapshots.front().outputConfig.asioOutputChannelStart == 4);
  assert(snapshots.front().info.bufferSizeFrames == 8192);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") == position);

  // Applying the same geometry must not interrupt the driver again.
  assert(engine.setOutputConfig("{\"preferredBufferSize\":8192,\"asioOutputChannelStart\":4}") == TAE_RESULT_OK);
  assert(g_backendRegistry.snapshots().front().openCalls == 3);
}

void testAsioTopologyFailureRestoresPreviousChannelsBufferAndPause() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setOutputBackend("asio") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"preferredBufferSize\":512,\"asioOutputChannelStart\":2}") == TAE_RESULT_OK);
  assert(engine.play("asio-topology-rollback.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assert(engine.pause() == TAE_RESULT_OK);
  g_fakeTopologyStartFailures = 1;
  assert(engine.setOutputConfig("{\"preferredBufferSize\":1024,\"asioOutputChannelStart\":4}") == TAE_RESULT_INVALID_ARGUMENT);
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1 && snapshots.front().openCalls == 3);
  assert(snapshots.front().startCalls == 3);
  assert(snapshots.front().outputConfig.asioOutputChannelStart == 2);
  assert(snapshots.front().outputConfig.preferredBufferSize == 512);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assertLatestPlaybackContains(engine, "\"bufferSizeFrames\":512");
}

void testWasapiExclusiveTopologyStartFailureRollsBackAndPreservesPausedState() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play("wasapi-topology-paused.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assert(engine.pause() == TAE_RESULT_OK);
  g_fakeTopologyStartFailures = 1;

  assert(engine.setOutputConfig("{\"preferredBufferSize\":1024,\"wasapiExclusivePushMode\":true}") ==
         TAE_RESULT_INVALID_ARGUMENT);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  const auto& backend = snapshots.front();
  assert(backend.openCalls == 3);
  assert(backend.startCalls == 3);
  assert(backend.outputConfig.preferredBufferSize == 0);
  assert(!backend.outputConfig.wasapiExclusivePushMode);
  assert(backend.info.bufferSizeFrames == 256);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
}

void testWasapiExclusiveTopologyDeviceInvalidationRollsBack() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.play("wasapi-topology-device-invalidated.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  g_fakeTopologyDeviceInvalidated = true;

  assert(engine.setOutputConfig("{\"preferredBufferSize\":128,\"wasapiExclusivePushMode\":true}") ==
         TAE_RESULT_INVALID_ARGUMENT);

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 1);
  const auto& backend = snapshots.front();
  assert(backend.openCalls == 3);
  assert(backend.outputConfig.preferredBufferSize == 0);
  assert(!backend.outputConfig.wasapiExclusivePushMode);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
}

void testManualNextDoesNotInheritDsdPath() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const std::string queueJson = "[{\"id\":\"dsd\",\"source\":\"" + harness.dsdPath() +
                                "\",\"duration\":30},{\"id\":\"pcm\",\"source\":\"next.flac\",\"duration\":30}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  assert(engine.next() == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(2));
  const auto snapshots = g_backendRegistry.snapshots();
  assert(formatLooksPcmTrackRequest(snapshots.back().requestedFormat));
  assertLatestPlaybackContains(engine, "\"source\":\"next.flac\"");
  assertLatestPlaybackContains(engine, "\"isDsd\":false");
}

void testAutoNextDoesNotInheritDsdPath() {
  EngineHarness harness;
  auto& engine = harness.engine();

  const std::string queueJson = "[{\"id\":\"dsd\",\"source\":\"" + harness.dsdPath() +
                                "\",\"duration\":30},{\"id\":\"pcm\",\"source\":\"auto-next.flac\",\"duration\":30}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  pumpBackend(backend, 96);
  assert(waitUntil([&engine] {
    return jsonContains(engine.getPlaybackInfoJson(), "\"source\":\"auto-next.flac\"");
  }));

  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() >= 2);
  assert(formatLooksPcmTrackRequest(snapshots.back().requestedFormat));
  assertLatestPlaybackContains(engine, "\"isDsd\":false");
  assertLatestPlaybackContains(engine, "\"source\":\"auto-next.flac\"");
}

void testNativeCrossfadeOverlapMixesPreloadAndPromotes(bool equalPower = false) {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setDspConfig(std::string("{\"gapless\":true,\"crossfadeSeconds\":0.04,\"crossfadeContent\":\"all\",\"crossfadeCurve\":\"") + (equalPower ? "equal-power" : "linear") + "\"}") == TAE_RESULT_OK);
  const std::string queueJson =
      "[{\"id\":\"current\",\"source\":\"crossfade-current.flac\",\"duration\":0.08},"
      "{\"id\":\"next\",\"source\":\"crossfade-next.flac\",\"duration\":0.20}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play("crossfade-current.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));

  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assertLatestPlaybackContains(engine, "\"crossfadeActive\":true");
  assert(waitUntil([&engine] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assertLatestPlaybackContains(engine, "\"perfectReasonCode\":\"crossfade_active\"");

  bool sawOverlapMix = false;
  for (int i = 0; i < 24; ++i) {
    const auto rendered = renderBackendFrames(backend, 256);
    if (bufferHasSampleAbove(rendered, 0.30f)) {
      sawOverlapMix = true;
      break;
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(2));
  }
  assert(sawOverlapMix);

  const auto afterMixSnapshots = g_backendRegistry.snapshots();
  assert(afterMixSnapshots.size() == 1);
  assert(afterMixSnapshots.front().typedStarted);
  assert(afterMixSnapshots.front().typedRenderCalls == 0);
  assert(afterMixSnapshots.front().floatRenderCalls > 0);

  bool promoted = false;
  for (int i = 0; i < 80; ++i) {
    renderBackendFrames(backend, 256);
    if (jsonContains(engine.getPlaybackInfoJson(), "\"source\":\"crossfade-next.flac\",\"codec\"")) {
      promoted = true;
      break;
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  assert(promoted);
  assertLatestPlaybackContains(engine, "\"source\":\"crossfade-next.flac\",\"codec\"");
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") >= 0.039);
}

void testCrossfadeDiscontinuitiesRestartPreloadAtItsBeginning() {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem current, next;
  current.id = "current";
  current.source = "crossfade-current.flac";
  current.durationSeconds = 0.08;
  next.id = "next";
  next.source = "crossfade-next.flac";
  next.durationSeconds = 0.20;
  std::string error;
  assert(pipeline.play(current, next, 0, "wasapi-exclusive", "auto", 1,
      "{\"gapless\":true,\"crossfadeSeconds\":0.04,\"crossfadeContent\":\"all\",\"crossfadeCurve\":\"equal-power\"}", true, &error) == TAE_RESULT_OK);
  auto backend = waitForLatestStartedBackendState();
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  for (int i = 0; i < 12 && !pipeline.status().crossfadeMixActive; ++i) renderBackendFrames(backend, 256);
  assert(pipeline.status().crossfadeMixActive);
  assert(!pipeline.skipToPreloaded(next, &error));
  assert(pipeline.seek(0, &error) == TAE_RESULT_OK);
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  const auto restarted = renderBackendFrames(backend, 256);
  assert(!bufferHasSampleAbove(restarted, 0.3f));
  assert(!pipeline.status().crossfadeMixActive);
  for (int i = 0; i < 12 && !pipeline.status().crossfadeMixActive; ++i) renderBackendFrames(backend, 256);
  assert(pipeline.status().crossfadeMixActive);
  assert(pipeline.togglePause() == TAE_RESULT_OK);
  pipeline.setPlaybackRate(1.5);
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  renderBackendFrames(backend, 256);
  assert(pipeline.status().crossfadeBlockedReason == "playback_rate");
  assert(pipeline.skipToPreloaded(next, &error));
  assert(pipeline.status().positionSeconds < 0.001);
  pipeline.stop();
}

void testPreloadedPromotionKeepsRuntimeReplayGainSettings() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"enabled\":true,\"gapless\":true}") == TAE_RESULT_OK);
  const std::string queueJson =
      "[{\"id\":\"current\",\"source\":\"runtime-replaygain-current.flac\",\"duration\":30},"
      "{\"id\":\"next\",\"source\":\"runtime-replaygain-next.flac\",\"duration\":30}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play("runtime-replaygain-current.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assert(waitUntil([&engine] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));

  assert(engine.setReplayGainMode("track", 0.0, -6.0, true) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"replayGainActive\":true");

  assert(engine.next() == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"source\":\"runtime-replaygain-next.flac\"");
  assertLatestPlaybackContains(engine, "\"replayGainActive\":true");
  assertLatestPlaybackContains(engine, "\"replayGainDb\":-6");
}

void testGaplessBlockedReasonReportsCrossfadeAndDisabled() {
  EngineHarness harness;
  auto& engine = harness.engine();

  assert(engine.setDspConfig("{\"gapless\":false,\"crossfadeSeconds\":0}") == TAE_RESULT_OK);
  const std::string queueJson =
      "[{\"id\":\"current\",\"source\":\"gapless-status-a.flac\",\"duration\":30},"
      "{\"id\":\"next\",\"source\":\"gapless-status-b.flac\",\"duration\":30}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play("gapless-status-a.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  assertLatestPlaybackContains(engine, "\"gaplessBlockedReason\":\"disabled\"");
  assertLatestPlaybackContains(engine, "\"gaplessActive\":false");
  assertLatestPlaybackContains(engine, "\"preloadReady\":false");

  // Crossfade always wins over other path gates for blocked reason.
  assert(engine.setDspConfig("{\"gapless\":true,\"crossfadeSeconds\":0.05}") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"gaplessBlockedReason\":\"crossfade\"");
  assertLatestPlaybackContains(engine, "\"crossfadeActive\":true");

  // Also verify the status after moving to the Float32 volume-processing path.
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":0}") == TAE_RESULT_OK);
  assert(waitUntil([&engine] {
    return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true");
  }));
  assertLatestPlaybackContains(engine, "\"gaplessActive\":true");
  assertLatestPlaybackContains(engine, "\"gaplessBlockedReason\":\"\"");
}

void testDecodedTimelineOverridesRoundedQueueDurations() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"gapless\":true,\"crossfadeSeconds\":0}") == TAE_RESULT_OK);
  assert(engine.loadQueue(
      "[{\"id\":\"a\",\"source\":\"fractional-duration-current.flac\",\"duration\":338},"
      "{\"id\":\"b\",\"source\":\"fractional-duration-next.flac\",\"duration\":299}]", 0) == TAE_RESULT_OK);
  assert(engine.play("fractional-duration-current.flac", 0) == TAE_RESULT_OK);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  assert(playbackJsonNumber(engine.getPlaybackInfoJson(), "duration") == 338.040123456789);
  assert(playbackJsonNumber(engine.getUpcomingTrackJson(), "duration") == 298.701234567891);
  const auto info = engine.getPlaybackInfoJson();
  const auto upcoming = info.find("\"upcomingTrack\":");
  assert(upcoming != std::string::npos);
  assert(playbackJsonNumber(info.substr(upcoming), "duration") == 298.701234567891);
}

void testPcmSampleRateSelection() {
  OutputConfig config;
  config.deviceSampleRates = {48000};
  assert(selectPcmSampleRate(44100, 44100, config) == 44100); // Legacy auto is not gated.
  assert(selectPcmSampleRate(44100, 96000, config, true) == 96000); // Legacy fixed too.
  config.sampleRateFamilySync = true;
  config.deviceSampleRates = {48000, 88200, 96000, 176400};
  assert(selectPcmSampleRate(44100, 44100, config) == 88200);
  assert(selectPcmSampleRate(88200, 88200, config) == 88200);
  assert(selectPcmSampleRate(352800, 352800, config) == 176400);
  assert(selectPcmSampleRate(192000, 192000, config) == 96000);
  config.allowedSampleRates = {48000, 96000};
  assert(selectPcmSampleRate(44100, 44100, config) == 48000);
  config.deviceSampleRates = {44100};
  assert(!selectPcmSampleRate(44100, 44100, config));
  config.deviceSampleRates.clear();
  config.allowedSampleRates.clear();
  assert(selectPcmSampleRate(44100, 44100, config) == 44100); // Undeclared is not unavailable.
  config.allowedSampleRates = {40000, 56000};
  assert(selectPcmSampleRate(48000, 48000, config) == 56000); // Nearest tie goes up.
  config.sampleRateFamilySync = false;
  assert(!selectPcmSampleRate(44100, 96000, config, true));
  config.allowedSampleRates = {96000, 48000};
  assert(selectPcmSampleRate(44100, 48000, config, true) == 48000);
  assert(!validPcmSampleRates({7999}) && !validPcmSampleRates({768001}));
  assert(validPcmSampleRates({8000, 384001, 705600, 768000}));
  config.sampleRateFamilySync = true;
  config.allowedSampleRates = {705600, 768000};
  assert(selectPcmSampleRate(44100, 44100, config) == 705600);
  assert(selectPcmSampleRate(48000, 48000, config) == 768000);
  assert(selectPcmSampleRate(705600, 705600, config) == 705600);
  assert(selectPcmSampleRate(768000, 768000, config) == 768000);
  assert(!validPcmSampleRates({48000, 48000}) && !validPcmSampleRates(std::vector<int>(33, 48000)));
  config.sampleRateFamilySync = config.continuityFirst = true;
  assert(!pcmSampleRateConstraintsCompatible(config));
}

void testPcmRateCapabilityChangePreservesPauseAndNegotiatedFacts() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setOutputConfig(R"({"sampleRateFamilySync":true,"deviceSampleRates":[88200,96000]})") == TAE_RESULT_OK);
  g_negotiatedPcmSampleRate = 48000;
  assert(engine.play("current.flac", 0.1) == TAE_RESULT_OK);
  auto backend = waitForLatestStartedBackendState();
  assert(backend && backend->requestedFormat.sampleRate == 88200 && backend->openedFormat.sampleRate == 48000);
  assertLatestPlaybackContains(engine, "\"requestedSampleRate\":88200");
  assertLatestPlaybackContains(engine, "\"actualSampleRate\":48000");
  assertLatestPlaybackContains(engine, "\"decodedSampleRate\":48000");
  assertLatestPlaybackContains(engine, "\"resampled\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assert(engine.pause() == TAE_RESULT_OK);
  const auto position = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
  g_negotiatedPcmSampleRate = 0;
  assert(engine.setOutputConfig(R"({"sampleRateFamilySync":true,"deviceSampleRates":[96000]})") == TAE_RESULT_OK);
  backend = waitForLatestStartedBackendState();
  assert(backend && backend->requestedFormat.sampleRate == 96000);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - position) < 0.001);
  const auto count = g_backendRegistry.snapshots().size();
  for (const auto& invalid : {R"({"allowedSampleRates":[44100],"deviceSampleRates":[48000]})",
       R"({"allowedSampleRates":"bad"})", R"({"allowedSampleRates":[48000,]})",
       R"({"sampleRateFamilySync":"true"})", R"({"allowedSampleRates":[48000.5]})",
       R"({"allowedSampleRates":[48000,48000]})"}) {
    assert(engine.setOutputConfig(invalid) == TAE_RESULT_INVALID_ARGUMENT);
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assertLatestPlaybackContains(engine, "\"outputSampleRate\":96000");
    assert(g_backendRegistry.snapshots().size() == count);
  }
  assert(engine.play("current.flac", position) == TAE_RESULT_OK);
  assert(engine.setOutputConfig(R"({"sampleRateFamilySync":true,"deviceSampleRates":[88200,96000]})") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"requestedSampleRate\":88200");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - position) < 0.001);
}

void testPcmRatePreloadUsesRequestsRatherThanNegotiatedRate() {
  for (const bool family : {false, true}) {
    EngineHarness harness;
    AudioPipeline pipeline;
    OutputConfig config;
    config.sampleRateFamilySync = family;
    config.allowedSampleRates = {88200, 96000};
    std::string error;
    assert(pipeline.setOutputConfig(config, &error));
    QueueItem current, next, other;
    current.id = "current"; current.source = "current.flac";
    next.id = "same-family"; next.source = "pcm-88k.flac";
    other.id = "other-family"; other.source = "pcm-192k.flac";
    g_negotiatedPcmSampleRate = 48000;
    assert(pipeline.play(current, next, 0, "wasapi-exclusive", "auto", 0.5,
                         "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
    assert(waitUntil([&] { return pipeline.status().preloadReady; }));
    assert(!pipeline.preloadNext(other, &error));
    assert(pipeline.status().gaplessBlockedReason == "format_mismatch");
    pipeline.stop();
  }
}

void testPcmGraphAndAllowedSetCommitTogether() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.play("current.flac", 0.1) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  for (const int rate : {48000, 96000}) {
    const auto state = "{\"revision\":" + std::to_string(rate) +
        ",\"processing\":{\"gapless\":true},\"graph\":{\"nodes\":[],\"outputStage\":{\"targetSampleRate\":" +
        std::to_string(rate) + "}},\"outputConfig\":{\"allowedSampleRates\":[" + std::to_string(rate) + "]}}";
    assert(engine.applyDspState(rate, state) == TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assert(waitForLatestStartedBackendState()->requestedFormat.sampleRate == rate);
  }
  const auto count = g_backendRegistry.snapshots().size();
  assert(engine.setOutputConfig(R"({"allowedSampleRates":[48000]})") == TAE_RESULT_INVALID_ARGUMENT);
  assert(g_backendRegistry.snapshots().size() == count);
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":96000");
  assert(engine.applyDspState(100000, R"({"revision":100000,"processing":{},"graph":{"nodes":[],"outputStage":{"targetSampleRate":48000}},"outputConfig":{"allowedSampleRates":[96000]}})") == TAE_RESULT_INVALID_ARGUMENT);
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":96000");
  // A graph preparation failure must roll the proposed policy back too.
  assert(engine.applyDspState(100001, R"({"revision":100001,"processing":{},"graph":{"nodes":[{"id":"missing","type":"convolver","enabled":true,"params":{"impulseResponsePath":"Z:/twilight-definitely-missing/p2.wav"}}],"outputStage":{"targetSampleRate":48000}},"outputConfig":{"allowedSampleRates":[48000]}})") == TAE_RESULT_INVALID_ARGUMENT);
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":96000");
  assert(waitForLatestStartedBackendState()->outputConfig.allowedSampleRates == std::vector<int>{96000});
  assert(engine.seek(0.1) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
}

void testHighPcmRequestsPreserveNegotiatedFormatAndPause() {
  EngineHarness harness;
  auto& engine = harness.engine();
  // Use a float PCM source: this shared fake otherwise classifies high-rate
  // stereo Int24 requests as DoP and skips its PCM negotiation override.
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  g_negotiatedPcmSampleRate = 48000;
  assert(engine.play("pcm-float.flac", 0.1) == TAE_RESULT_OK);
  assert(engine.pause() == TAE_RESULT_OK);
  for (const int rate : {705600, 768000}) {
    const auto text = std::to_string(rate);
    const auto state = "{\"revision\":" + text +
        ",\"processing\":{},\"graph\":{\"nodes\":[],\"outputStage\":{\"targetSampleRate\":" + text +
        "}},\"outputConfig\":{\"allowedSampleRates\":[" + text + "],\"deviceSampleRates\":[705600,768000]}}";
    assert(engine.applyDspState(rate, state) == TAE_RESULT_OK);
    auto backend = waitForLatestStartedBackendState();
    if (backend) std::cerr << "high PCM requested=" << backend->requestedFormat.sampleRate
        << " actual=" << backend->openedFormat.sampleRate << " depth=" << backend->requestedFormat.bitDepth
        << " format=" << static_cast<int>(backend->requestedFormat.sampleFormat) << '\n';
    assert(backend && backend->requestedFormat.sampleRate == rate && backend->openedFormat.sampleRate == 48000);
    assertLatestPlaybackContains(engine, "\"requestedSampleRate\":" + text);
    assertLatestPlaybackContains(engine, "\"actualSampleRate\":48000");
    assertLatestPlaybackContains(engine, "\"decodedSampleRate\":48000");
    assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - 0.1) < 0.001);
    // Independent capability refresh must validate the saved target at full precision too.
    assert(engine.setOutputConfig("{\"allowedSampleRates\":[" + text + "],\"deviceSampleRates\":[" + text + "]}") == TAE_RESULT_OK);
  }
  const auto count = g_backendRegistry.snapshots().size();
  assert(engine.setOutputConfig(R"({"allowedSampleRates":[768001]})") == TAE_RESULT_INVALID_ARGUMENT);
  assert(engine.setOutputConfig(R"({"allowedSampleRates":[768000],"deviceSampleRates":[384000]})") == TAE_RESULT_INVALID_ARGUMENT);
  assert(g_backendRegistry.snapshots().size() == count);
  assertLatestPlaybackContains(engine, "\"requestedSampleRate\":768000");
  assert(engine.applyDspState(768001, R"({"revision":768001,"processing":{},"graph":{"nodes":[{"id":"missing","type":"convolver","enabled":true,"params":{"impulseResponsePath":"Z:/twilight-definitely-missing/p2.wav"}}],"outputStage":{"targetSampleRate":705600}},"outputConfig":{"allowedSampleRates":[705600]}})") == TAE_RESULT_INVALID_ARGUMENT);
  assert(waitForLatestStartedBackendState()->outputConfig.allowedSampleRates == std::vector<int>{768000});
  assertLatestPlaybackContains(engine, "\"requestedSampleRate\":768000");
  assert(engine.seek(0.1) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
}

void testContinuityPolicyConvertsMixedFormatsAndRejectsDsdPreload() {
  for (const auto& nextSource : {"pcm-192k.flac", "pcm-mono-16.flac", "pcm-surround.flac"}) {
    EngineHarness harness;
    AudioPipeline pipeline;
    OutputConfig config;
    config.continuityFirst = true;
    config.continuitySampleRate = 48000;
    std::string error;
    assert(pipeline.setOutputConfig(config, &error));
    QueueItem current;
    current.id = "current";
    current.source = "auto-promote-current.flac";
    current.durationSeconds = 0.08;
    QueueItem next;
    next.id = "next";
    next.source = nextSource;
    next.durationSeconds = 0.20;
    assert(pipeline.play(current, next, 0, "wasapi-exclusive", "auto", 1.0,
                         "{\"gapless\":true}", true, &error) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState();
    assert(backend);
    assert(backend->requestedFormat.sampleRate == 48000);
    assert(backend->requestedFormat.channelCount == 2);
    assert(backend->requestedFormat.bitDepth == 32);
    assert(waitUntil([&] { return pipeline.status().preloadReady; }));
    assert(!pipeline.status().outputPerfect);
    const size_t backendCount = g_backendRegistry.snapshots().size();
    for (int i = 0; i < 96 && pipeline.status().currentItem.id != next.id; ++i) {
      renderBackendFrames(backend, 256);
      std::this_thread::sleep_for(std::chrono::milliseconds(2));
    }
    assert(pipeline.status().currentItem.id == next.id);
    assert(g_backendRegistry.snapshots().size() == backendCount);
    QueueItem dsd;
    dsd.id = "dsd";
    dsd.source = harness.dsdPath();
    assert(!pipeline.preloadNext(dsd, &error));
    assert(!pipeline.status().preloadReady);
    assert(pipeline.status().gaplessBlockedReason == "format_mismatch");
    pipeline.stop();
  }
}

void testOriginalPolicyRejectsMixedFormatAndPolicySwitchRetainsPause() {
  EngineHarness harness;
  auto& engine = harness.engine();
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"gapless\":true}") == TAE_RESULT_OK);
  assert(engine.loadQueue("[{\"id\":\"a\",\"source\":\"current.flac\"},{\"id\":\"b\",\"source\":\"pcm-192k.flac\"}]", 0) == TAE_RESULT_OK);
  assert(engine.play("current.flac", 0.1) == TAE_RESULT_OK);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"gaplessBlockedReason\":\"format_mismatch\""); }));
  assert(engine.pause() == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"playbackPolicy\":\"continuity-first\",\"continuitySampleRate\":96000}") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":96000");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - 0.1) < 0.001);
  assert(waitUntil([&] { return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true"); }));
  assert(engine.setOutputConfig("{\"playbackPolicy\":\"continuity-first\",\"routingMode\":\"stereo\"}") == TAE_RESULT_INVALID_ARGUMENT);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"outputSampleRate\":44100");
}

void testAutoNextPrefersPreloadedPromoteWithoutReopen() {
  EngineHarness harness;
  auto& engine = harness.engine();

  // Exercise the Float32 promotion path; typed PCM is covered separately.
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig("{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":0}") == TAE_RESULT_OK);
  const std::string queueJson =
      "[{\"id\":\"current\",\"source\":\"auto-promote-current.flac\",\"duration\":0.08},"
      "{\"id\":\"next\",\"source\":\"auto-promote-next.flac\",\"duration\":0.20}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play("auto-promote-current.flac", 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&engine] {
    return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true");
  }));
  assertLatestPlaybackContains(engine, "\"gaplessActive\":true");
  assertLatestPlaybackContains(engine, "\"gaplessBlockedReason\":\"\"");

  const size_t backendCountBefore = g_backendRegistry.snapshots().size();
  pumpBackend(backend, 96);
  assert(waitUntil([&engine] {
    return jsonContains(engine.getPlaybackInfoJson(), "\"source\":\"auto-promote-next.flac\"");
  }));

  // Promote must not reopen the output device (no second backend start).
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == backendCountBefore);
  assertLatestPlaybackContains(engine, "\"source\":\"auto-promote-next.flac\"");
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
}

void testSingleFileCueSegmentsSeekPromoteGaplesslyAndRetainReplayGain() {
  EngineHarness harness;
  auto& engine = harness.engine();
  resetDecoderSeekProbe();

  // Non-unity volume selects the float DSP path, where gapless preload is available.
  assert(engine.setVolume(0.5) == TAE_RESULT_OK);
  assert(engine.setDspConfig(
      "{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":0,"
      "\"volumeNormalization\":\"track\"}") == TAE_RESULT_OK);
  const std::string source = "single-file-cue.flac";
  const std::string queueJson =
      "[{\"id\":\"cue-1\",\"source\":\"" + source +
      "\",\"duration\":0.04,\"replayGainTrackGainDb\":-3,"
      "\"cueRange\":{\"startSeconds\":0,\"endSeconds\":0.04,\"pregapSeconds\":0}},"
      "{\"id\":\"cue-2\",\"source\":\"" + source +
      "\",\"duration\":0.08,\"replayGainTrackGainDb\":-9,"
      "\"cueRange\":{\"startSeconds\":0.04,\"endSeconds\":0.11,\"pregapSeconds\":0.01,"
      "\"virtualPregapSeconds\":0.01,\"sourcePregapSeconds\":0}}]";
  assert(engine.loadQueue(queueJson, 0) == TAE_RESULT_OK);
  assert(engine.play(source, 0.0) == TAE_RESULT_OK);
  assert(waitForStartedBackendCount(1));
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&engine] {
    return jsonContains(engine.getPlaybackInfoJson(), "\"preloadReady\":true");
  }));
  assertLatestPlaybackContains(engine, "\"gaplessActive\":true");
  assertLatestPlaybackContains(engine, "\"replayGainDb\":-3");
  assert(decoderSeekObserved(0.04));

  const size_t backendCountBefore = g_backendRegistry.snapshots().size();
  bool promoted = false;
  for (int i = 0; i < 80; ++i) {
    renderBackendFrames(backend, 256);
    if (jsonContains(engine.getPlaybackInfoJson(), "\"queueIndex\":1")) {
      promoted = true;
      break;
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(5));
  }
  assert(promoted);
  assert(g_backendRegistry.snapshots().size() == backendCountBefore);
  assertLatestPlaybackContains(engine, "\"source\":\"single-file-cue.flac\"");
  assertLatestPlaybackContains(engine, "\"queueIndex\":1");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "duration") - 0.08) < 1e-12);
  assertLatestPlaybackContains(engine, "\"replayGainDb\":-9");

  // Public positions are segment-relative. The decoder probe proves that a relative seek is
  // translated to the second segment's absolute source offset before decoding.
  assert(engine.seek(0.02) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"position\":0.02");
  assert(decoderSeekObserved(0.05));
  assert(engine.seek(99.0) == TAE_RESULT_OK);
  const double clampedPosition = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
  // Playback JSON is rounded after the seconds-to-frame quantization, so allow
  // one frame plus its serialized decimal rounding error.
  assert(std::abs(clampedPosition - 0.08) <= (1.1 / 44100.0));
  assert(decoderSeekObserved(0.11));
}

void testSeekEndSurvivesSlowPreloadReset(bool paused, bool cue, double volume) {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem current;
  current.id = "seek-current";
  current.source = "seek-current.flac";
  if (cue) {
    current.cueStartSeconds = 0.02;
    current.cueEndSeconds = 0.04;
  }
  QueueItem next;
  next.id = "seek-next";
  next.source = "seek-preload-next.flac";
  std::string error;
  assert(pipeline.play(current, next, 0.0, "wasapi-exclusive", "auto", volume,
      kUnityGainProcessingConfigJson, true, &error, paused) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);

  // Hold the successor's reopen after the active decoder has sought to EOF.
  // Real network sources can take much longer than the former 300 ms lead.
  g_seekPreloadOpenBlocked = false;
  g_releaseSeekPreloadOpen = false;
  g_blockSeekPreloadOpen = true;
  TAE_Result result = TAE_RESULT_INTERNAL_ERROR;
  std::thread seeker([&] { result = pipeline.seek(cue ? 99.0 : 30.0, &error); });
  assert(waitUntil([] { return g_seekPreloadOpenBlocked.load(); }));
  const auto callbackStarted = std::chrono::steady_clock::now();
  const auto duringSeek = renderBackendFrames(backend, 256);
  const auto callbackTime = std::chrono::steady_clock::now() - callbackStarted;
  std::this_thread::sleep_for(std::chrono::milliseconds(350));
  renderBackendFrames(backend, 256);
  g_releaseSeekPreloadOpen = true;
  seeker.join();
  assert(result == TAE_RESULT_OK);
  assert(pipeline.preloadNext(std::nullopt, &error));
  assert(callbackTime < std::chrono::milliseconds(100));
  assert(std::all_of(duringSeek.begin(), duringSeek.end(), [](float value) { return value == 0.0f; }));
  assert(!pipeline.consumeEnded());
  assert(pipeline.status().state == (paused ? PipelineState::Paused : PipelineState::Playing));
  if (paused) {
    renderBackendFrames(backend, 256);
    assert(!pipeline.consumeEnded());
    assert(pipeline.togglePause() == TAE_RESULT_OK);
  }
  // EOF must be observed on the resumed callback, not cleared after a callback
  // has stopped rendering. Promotion is disabled in this direct pipeline test.
  renderBackendFrames(backend, 256);
  assert(pipeline.status().state == PipelineState::Stopped);
  assert(pipeline.consumeEnded());
  pipeline.stop();
}

void testFailedSeekRestoresRenderState(bool paused) {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem item;
  item.id = item.source = "seek-failure.flac";
  std::string error;
  assert(pipeline.play(item, std::nullopt, 0.0, "wasapi-exclusive", "auto", 0.5,
      kUnityGainProcessingConfigJson, true, &error, paused) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  g_failNextSeek = true;
  assert(pipeline.seek(2.0, &error) == TAE_RESULT_INTERNAL_ERROR);
  assert(error == "Injected seek failure");
  assert(pipeline.status().state == (paused ? PipelineState::Paused : PipelineState::Playing));
  if (paused) {
    const auto silence = renderBackendFrames(backend, 256);
    assert(std::all_of(silence.begin(), silence.end(), [](float value) { return value == 0.0f; }));
    assert(pipeline.togglePause() == TAE_RESULT_OK);
  }
  assert(waitUntil([&] { return bufferHasSampleAbove(renderBackendFrames(backend, 256), 0.01f); }));
  pipeline.stop();
}

void testCueVirtualPregapRendersExactPcmSilenceAndMapsSeek() {
  EngineHarness harness;
  AudioPipeline pipeline;
  resetDecoderSeekProbe();

  QueueItem segment;
  segment.id = "cue-pcm-pregap";
  segment.source = "cue-pregap-pcm.flac";
  segment.title = "CUE virtual pregap";
  segment.cueStartSeconds = 0.02;
  segment.cueEndSeconds = 0.05;
  segment.cuePregapSeconds = 0.01;
  segment.cueVirtualPregapSeconds = 0.01;
  segment.durationSeconds = 0.04;
  segment.replayGainTrackGainDb = -9.0;

  std::string error;
  assert(
      pipeline.play(
          segment,
          std::nullopt,
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          "{\"enabled\":true,\"volumeNormalization\":\"track\",\"dither\":\"tpdf\"}",
          true,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(std::abs(pipeline.status().stream.durationSeconds - 0.04) < 0.000000001);

  const auto beforeBoundary = renderBackendFrames(backend, 440);
  assert(std::all_of(beforeBoundary.begin(), beforeBoundary.end(), [](float sample) {
    return sample == 0.0f;
  }));
  const auto boundary = renderBackendFrames(backend, 4);
  assert(boundary[0] == 0.0f && boundary[1] == 0.0f);
  assert(std::abs(boundary[2]) > 0.01f && std::abs(boundary[3]) > 0.01f);

  resetDecoderSeekProbe();
  assert(pipeline.seek(0.005, &error) == TAE_RESULT_OK);
  assert(decoderSeekObserved(0.02));
  std::this_thread::sleep_for(std::chrono::milliseconds(10));
  const auto seekPregap = renderBackendFrames(backend, 221);
  assert(std::all_of(seekPregap.begin(), seekPregap.end(), [](float sample) {
    return sample == 0.0f;
  }));
  const auto seekBoundary = renderBackendFrames(backend, 2);
  assert(std::abs(seekBoundary[2]) > 0.01f && std::abs(seekBoundary[3]) > 0.01f);

  resetDecoderSeekProbe();
  assert(pipeline.seek(0.02, &error) == TAE_RESULT_OK);
  assert(decoderSeekObserved(0.03));
  std::this_thread::sleep_for(std::chrono::milliseconds(10));
  const auto sourceSeek = renderBackendFrames(backend, 2);
  assert(bufferHasSampleAbove(sourceSeek, 0.01f));
  pipeline.stop();
}

void testCueSameSourcePreloadPreservesFullVirtualPregapWithCrossfadeEnabled() {
  EngineHarness harness;
  AudioPipeline pipeline;
  QueueItem first;
  first.id = "cue-gapless-first";
  first.source = "cue-gapless-pregap.flac";
  first.cueStartSeconds = 0.0;
  first.cueEndSeconds = 0.005;
  first.durationSeconds = 0.005;

  QueueItem second;
  second.id = "cue-gapless-second";
  second.source = first.source;
  second.cueStartSeconds = 0.005;
  second.cueEndSeconds = 0.015;
  second.cuePregapSeconds = 0.005;
  second.cueVirtualPregapSeconds = 0.005;
  second.durationSeconds = 0.015;

  std::string error;
  assert(
      pipeline.play(
          first,
          second,
          0.0,
          "wasapi-exclusive",
          "auto",
          0.5,
          "{\"enabled\":true,\"gapless\":true,\"crossfadeSeconds\":0.004,\"crossfadeContent\":\"all\",\"crossfadeCurve\":\"equal-power\"}",
          true,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(waitUntil([&] { return pipeline.status().preloadReady; }));
  const size_t backendCountBefore = g_backendRegistry.snapshots().size();

  const auto promotedBlock = renderBackendFrames(backend, 256);
  assert(bufferHasSampleAbove(
      std::vector<float>(promotedBlock.begin(), promotedBlock.begin() + 440),
      0.01f));
  assert(std::all_of(promotedBlock.begin() + 442, promotedBlock.end(), [](float sample) {
    return sample == 0.0f;
  }));
  assert(waitUntil([&] { return pipeline.status().currentItem.id == second.id; }));
  assert(g_backendRegistry.snapshots().size() == backendCountBefore);
  assert(std::abs(pipeline.status().stream.durationSeconds - 0.015) < 0.000000001);

  const auto remainingPregap = renderBackendFrames(backend, 186);
  assert(std::all_of(remainingPregap.begin(), remainingPregap.end(), [](float sample) {
    return sample == 0.0f;
  }));
  const auto nextBoundary = renderBackendFrames(backend, 2);
  assert(std::abs(nextBoundary[2]) > 0.01f && std::abs(nextBoundary[3]) > 0.01f);
  pipeline.stop();
}

void testCueNativeDsdSegmentUsesBitSampleFrameRate() {
  EngineHarness harness("twilight-cue-native-dsd-frame-rate.dsf", kDsd64Rate);
  AudioPipeline pipeline;
  QueueItem segment;
  segment.id = "cue-dsd-1";
  segment.source = harness.dsdPath();
  segment.title = "Native DSD CUE segment";
  segment.cueStartSeconds = 0.0;
  segment.cueEndSeconds = 16.0 / static_cast<double>(kDsd64Rate);
  segment.cuePregapSeconds = 8.0 / static_cast<double>(kDsd64Rate);
  segment.cueVirtualPregapSeconds = 8.0 / static_cast<double>(kDsd64Rate);
  segment.durationSeconds = 24.0 / static_cast<double>(kDsd64Rate);

  std::string error;
  assert(
      pipeline.play(
          segment,
          std::nullopt,
          0.0,
          "asio",
          "auto",
          1.0,
          "{\"dsdOutputMode\":\"native\"}",
          true,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(backend->typedStarted);
  assert(isDsdSampleFormat(backend->openedFormat.sampleFormat));

  const double expectedDuration = 24.0 / static_cast<double>(kDsd64Rate);
  const double expectedSourceEnd = 16.0 / static_cast<double>(kDsd64Rate);
  const PipelineStatus opened = pipeline.status();
  assert(std::abs(opened.stream.durationSeconds - expectedDuration) < 0.000000001);
  assert(opened.currentItem.cueStartSeconds && *opened.currentItem.cueStartSeconds == 0.0);
  assert(opened.currentItem.cueEndSeconds &&
         std::abs(*opened.currentItem.cueEndSeconds - expectedSourceEnd) < 0.000000001);

  const auto silence = renderBackendTypedBytes(backend, 1);
  assert(silence.size() == 2);
  assert(silence[0] == 0x69 && silence[1] == 0x69);
  // The first callback is the guard's transition pre-roll. Continue pumping
  // callbacks so the bounded pre-roll/post-roll can complete before checking
  // media position; mute callbacks must not advance it.
  for (size_t i = 0; i < 8; ++i) renderBackendTypedBytes(backend, 64);
  renderBackendTypedBytes(backend, 1);
  assert(waitUntil([&] { return pipeline.status().positionSeconds > 0.0; }));
  const double expectedOneByteFrame = 8.0 / static_cast<double>(kDsd64Rate);
  const double position = pipeline.status().positionSeconds;
  if (std::abs(position - expectedOneByteFrame) > 0.000000001) {
    std::fprintf(
        stderr,
        "Native DSD CUE position mismatch: expected %.12f got %.12f\n",
        expectedOneByteFrame,
        position);
    std::abort();
  }
  pipeline.stop();
}

void testCueDopPregapOutputsCanonicalCarrierAndResetsMarkerAfterSeek() {
  EngineHarness harness("twilight-cue-dop-pregap.dsf", kDsd64Rate);
  AudioPipeline pipeline;
  constexpr int kCarrierRate = kDsd64Rate / 16;
  constexpr double kVirtualPregap = 2.0 / static_cast<double>(kCarrierRate);

  QueueItem segment;
  segment.id = "cue-dop-pregap";
  segment.source = harness.dsdPath();
  segment.title = "DoP CUE pregap";
  segment.cueStartSeconds = 0.0;
  segment.cueEndSeconds = 2.0 / static_cast<double>(kCarrierRate);
  segment.cuePregapSeconds = kVirtualPregap;
  segment.cueVirtualPregapSeconds = kVirtualPregap;
  segment.durationSeconds = 4.0 / static_cast<double>(kCarrierRate);

  std::string error;
  assert(
      pipeline.play(
          segment,
          std::nullopt,
          0.0,
          "wasapi-exclusive",
          "auto",
          1.0,
          "{\"dsdOutputMode\":\"dop\"}",
          true,
          &error) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState();
  assert(backend);
  assert(backend->typedStarted);
  assert(formatLooksDopCarrier(backend->openedFormat));

  const auto transition = renderBackendFrames(backend, 2);
  assert(transition.size() == 4);
  // DSD idle is the 0x69 alternating pattern, but a DoP payload carries it
  // MSB-first, so the byte on the wire is its bit reversal 0x96. The source
  // here is DSF (LSB-first), so the packer reverses the 0x69 pregap fill onto
  // 0x96 - unlike the native DSD path above, which passes 0x69 through raw.
  const float marker05Silence = dopCarrierFloat(0x96, 0x96, 0x05);
  const float markerFaSilence = dopCarrierFloat(0x96, 0x96, 0xfa);
  assert(std::abs(transition[0] - marker05Silence) < 0.0000001f);
  assert(std::abs(transition[1] - marker05Silence) < 0.0000001f);
  assert(std::abs(transition[2] - markerFaSilence) < 0.0000001f);
  assert(std::abs(transition[3] - markerFaSilence) < 0.0000001f);
  const auto renderedPath = g_backendRegistry.snapshots();
  assert(!renderedPath.empty());
  assert(renderedPath.back().typedRenderCalls == 1);
  assert(renderedPath.back().floatRenderCalls == 0);

  renderBackendFrames(backend, 254);
  renderBackendFrames(backend, 256);
  assert(std::abs(pipeline.status().positionSeconds) < 0.0000001);

  const auto pregap = renderBackendFrames(backend, 2);
  assert(pregap.size() == 4);
  assert(std::abs(pregap[0] - marker05Silence) < 0.0000001f);
  assert(std::abs(pregap[1] - marker05Silence) < 0.0000001f);
  assert(std::abs(pregap[2] - markerFaSilence) < 0.0000001f);
  assert(std::abs(pregap[3] - markerFaSilence) < 0.0000001f);

  const auto source = renderBackendFrames(backend, 1);
  // Compare at carrier-LSB resolution, not with a coarse absolute tolerance.
  // A 24-bit carrier word is exact in float32, and the source payload here
  // (0x8844 / 0x9955) sits only ~700 LSBs from the 0x9696 idle word, which a
  // 1e-4 epsilon cannot resolve even though the words plainly differ.
  assert(std::abs(source[0] - marker05Silence) > 0.0000001f);
  assert(std::abs(source[1] - marker05Silence) > 0.0000001f);

  // Seeking back into the virtual prefix must neither advance source time nor
  // inherit an arbitrary marker phase from decoder prefetch.
  assert(pipeline.seek(0.0, &error) == TAE_RESULT_OK);
  std::this_thread::sleep_for(std::chrono::milliseconds(10));
  const auto afterSeek = renderBackendFrames(backend, 1);
  assert(std::abs(afterSeek[0] - marker05Silence) < 0.0000001f);
  assert(std::abs(afterSeek[1] - marker05Silence) < 0.0000001f);
  pipeline.stop();
}


struct UsbPolicyFixture {
  std::atomic<bool> accepted{true}, active{false}, valid{true};
  std::atomic<int> acquires{0}, releases{0};
  std::shared_ptr<UsbPcmPolicy> policy = std::make_shared<UsbPcmPolicy>();
  UsbPolicyFixture() {
    policy->acquire = [this](const std::string&, const AudioFormat&, std::string* error) {
      ++acquires;
      if (!accepted) { if (error) *error = "USB preference rejected"; return 0; }
      active = true; return 7;
    };
    policy->valid = [this] { return active && valid; };
    policy->release = [this] { if (active.exchange(false)) ++releases; return true; };
  }
};

struct UsbDirectFixture {
  std::atomic<int> acquires{0}, configures{0}, restores{0}, releases{0};
  std::atomic<bool> accepted{true}, active{false};
  std::shared_ptr<UsbDirectHost> host = std::make_shared<UsbDirectHost>();
  UsbDirectFixture() {
    host->acquire = [this](const std::string& device, const AudioFormat&) {
      assert(device == "usb-direct:/dev/bus/usb/001/002");
      ++acquires;
      if (!accepted) return std::string("{\"error\":\"USB permission denied\"}");
      active = true; return std::string("{}");
    };
    host->configure = [this](int profile, int rate) {
      assert(profile == 0 && rate > 0); ++configures; return std::string{};
    };
    host->restore = [this] { ++restores; return std::string{}; };
    host->release = [this] { assert(active.exchange(false)); ++releases; };
  }
  void install(TwilightAudioEngine& engine) {
    engine.setUsbDirectHost(host);
    assert(engine.setOutputBackend("usb-direct") == TAE_RESULT_OK);
    assert(engine.setOutputDevice("usb-direct:/dev/bus/usb/001/002") == TAE_RESULT_OK);
  }
};

void testUsbDirectPausedRestoreDefersOwnershipAndResumeReacquires() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  assert(engine.play("typed-gapless-s32-next.flac", .05, true) == TAE_RESULT_OK);
  assert(usb.acquires == 0 && g_backendRegistry.snapshots().empty());
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(engine.seek(.1) == TAE_RESULT_OK);
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assert(usb.active && usb.acquires == 1 && usb.configures == 1);
  assertLatestPlaybackContains(engine, "\"typedRawPath\":true");
  assertLatestPlaybackContains(engine, "\"exclusive\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assert(engine.setPaused(true) == TAE_RESULT_OK);
  assert(!usb.active && usb.releases == 1 && usb.restores == 1);
  assertLatestPlaybackContains(engine, "\"exclusive\":false");
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assert(usb.active && usb.acquires == 2);
  assert(engine.stop() == TAE_RESULT_OK);
  assert(!usb.active && usb.releases == 2 && usb.restores == 2);
}

void testUsbDirectFailuresKeepPositionWithoutOpeningAnotherBackend() {
  for (const auto event : {OutputBackendEvent::DeviceInvalidated, OutputBackendEvent::RenderError}) {
    UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
    assert(engine.play("typed-gapless-s32-next.flac", .1) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState(); assert(backend);
    OutputEventCallback notify;
    { std::lock_guard lock(g_backendRegistry.mutex); notify = backend->event; }
    notify(event, "USB transfer failed");
    assert(waitUntil([&] { return !usb.active; }));
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
    assert(usb.acquires == 1 && g_backendRegistry.snapshots().size() == 1);
    assert(engine.setPaused(false) == TAE_RESULT_OK); assert(usb.acquires == 2);
  }
}

void testUsbDirectRejectedOpenRemainsPausedAndExplicitRetryWorks() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  usb.accepted = false;
  assert(engine.play("typed-gapless-s32-next.flac", .1) != TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
  assert(usb.acquires == 1 && usb.releases == 0 && !usb.active);
  usb.accepted = true;
  assert(engine.setPaused(false) == TAE_RESULT_OK); assert(usb.acquires == 2 && usb.active);
  for (const auto& backend : g_backendRegistry.snapshots()) assert(backend.backendId == "usb-direct");
}

void testLeavingUsbDirectReleasesAndWaitsForExplicitPlayback() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  assert(engine.play("typed-gapless-s32-next.flac", .1) == TAE_RESULT_OK);
  assert(engine.setOutputBackend("oboe") == TAE_RESULT_OK);
  assert(!usb.active && usb.releases == 1);
  assert(engine.setOutputDevice("auto") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(g_backendRegistry.snapshots().size() == 1);
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assert(usb.acquires == 1 && g_backendRegistry.snapshots().back().backendId == "oboe");
}

void testUsbDirectBufferEditReopensTheSameOwnedDevice() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  assert(engine.play("typed-gapless-s32-next.flac", .1) == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"preferredBufferSize\":512}") == TAE_RESULT_OK);
  assert(usb.acquires == 2 && usb.releases == 1 && usb.active);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"bufferSizeFrames\":512");
}

void testUsbDirectDopReceivesTheHostAndReleasesOnPause() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"dop\"}") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"dsdMutePreRollFrames\":0,\"dsdMutePostRollFrames\":0}") == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState(); assert(backend && backend->typedStarted);
  assert(backend->requestedFormat.dopEncoded && backend->requestedFormat.sampleRate == 176400);
  const auto bytes = renderBackendTypedBytes(backend, 1);
  const std::vector<uint8_t> expected{0x44, 0x88, 0x05, 0x55, 0x99, 0x05};
  assert(bytes == expected);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"dop\"");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assert(engine.setPaused(true) == TAE_RESULT_OK);
  assert(!usb.active && usb.releases == 1);
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assert(usb.acquires == 2 && usb.active);
  for (const auto& state : g_backendRegistry.snapshots()) assert(state.backendId == "usb-direct");
}

void testUsbDirectNativeDsdReceivesTheHostWithoutPcmConversion() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"native\"}") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"dsdMutePreRollFrames\":0,\"dsdMutePostRollFrames\":0}") == TAE_RESULT_OK);
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  const auto backend = waitForLatestStartedBackendState(); assert(backend && backend->typedStarted);
  assert(isDsdSampleFormat(backend->requestedFormat.sampleFormat));
  assert(backend->requestedFormat.sampleRate == kDsd64Rate);
  const auto bytes = renderBackendTypedBytes(backend, 2);
  const std::vector<uint8_t> expected{0x11, 0x99, 0x22, 0xaa};
  assert(bytes == expected);
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"native\"");
  assertLatestPlaybackContains(engine, "\"nativeDsdActualRate\":2822400");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assert(engine.setPaused(true) == TAE_RESULT_OK);
  assert(!usb.active && usb.releases == 1);
}

void testUsbDirectAutoDoesNotInferDopSupportFromAHighRatePcmCarrier() {
  UsbDirectFixture usb; EngineHarness harness; auto& engine = harness.engine(); usb.install(engine);
  assert(engine.setDspConfig("{\"dsdOutputMode\":\"auto\"}") == TAE_RESULT_OK);
  g_fakeNativeDsdBehavior = FakeNativeDsdBehavior::Unsupported;
  assert(engine.play(harness.dsdPath(), 0.0) == TAE_RESULT_OK);
  const auto snapshots = g_backendRegistry.snapshots();
  assert(snapshots.size() == 2);
  assert(isDsdSampleFormat(snapshots.front().requestedFormat.sampleFormat));
  assert(!isDsdSampleFormat(snapshots.back().requestedFormat.sampleFormat));
  for (const auto& state : snapshots) {
    assert(!state.requestedFormat.dopEncoded && state.backendId == "usb-direct");
  }
  assertLatestPlaybackContains(engine, "\"dsdMode\":\"pcm\"");
}

void testAndroidTypedCallbackPreservesBytesAndSilencesTail() {
  for (const auto sample : {AudioSampleFormat::Int16Interleaved, AudioSampleFormat::Int24Interleaved,
                           AudioSampleFormat::Int32Interleaved, AudioSampleFormat::Float32Interleaved}) {
    for (const int channels : {1, 2}) {
      AudioFormat format = makePcmFormat(48000, channels,
          sample == AudioSampleFormat::Int16Interleaved ? 16 : sample == AudioSampleFormat::Int24Interleaved ? 24 : 32, sample);
      const size_t stride = audioFormatBytesPerFrame(format);
      std::vector<uint8_t> output(9 * stride + 16, 0xa5), source(5 * stride);
      for (size_t i = 0; i < source.size(); ++i) source[i] = static_cast<uint8_t>(i * 103 + 1);
      int floatCalls = 0;
      const auto typed = [&](PcmBlock& block) {
        assert(block.format.sampleFormat == sample && block.frames == 9 && block.byteSize == 9 * stride);
        std::memcpy(block.data, source.data(), source.size()); return size_t(5);
      };
      const auto floats = [&](float*, size_t frames) { ++floatCalls; return frames; };
      renderAndroidPcm(output.data(), 9, format, true, true, typed, floats);
      assert(std::equal(source.begin(), source.end(), output.begin()));
      assert(std::all_of(output.begin() + source.size(), output.begin() + 9 * stride, [](auto b) { return b == 0; }));
      assert(std::all_of(output.begin() + 9 * stride, output.end(), [](auto b) { return b == 0xa5; }));
      assert(floatCalls == 0);
      renderAndroidPcm(output.data(), 9, format, false, true, typed, floats);
      assert(std::all_of(output.begin(), output.begin() + 9 * stride, [](auto b) { return b == 0; }));
      renderAndroidPcm(output.data(), 9, format, true, true, {}, floats);
      assert(floatCalls == 0); // raw mode cannot enter the float fallback, even on a missing callback
    }
  }
  AudioFormat floats = makePcmFormat(48000, 2, 32, AudioSampleFormat::Float32Interleaved);
  std::vector<float> buffer(18, 1.0f); int calls = 0;
  renderAndroidPcm(buffer.data(), 9, floats, true, false, {}, [&](float* out, size_t) {
    ++calls; std::fill_n(out, 10, .25f); return size_t(5);
  });
  assert(calls == 1 && buffer[0] == .25f && buffer[9] == .25f && buffer[10] == 0 && buffer[17] == 0);
}

void testUsbPcmTypedTransportAndPauseResume() {
  UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
  engine.setUsbPcmPolicy(usb.policy);
  assert(engine.setOutputBackend("oboe") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
  const std::string source = "typed-gapless-s32-next.flac";
  assert(engine.play(source, 0) == TAE_RESULT_OK);
  auto backend = waitForLatestStartedBackendState(); assert(backend);
  const auto bytes = renderBackendTypedBytes(backend, 13);
  std::vector<uint8_t> expected(bytes.size());
  for (size_t frame = 0; frame < 13; ++frame) for (size_t ch = 0; ch < 2; ++ch)
    writeTypedGaplessSample(source, AudioSampleFormat::Int32Interleaved, frame, ch, expected.data() + (frame * 2 + ch) * 4);
  assert(bytes == expected);
  assertLatestPlaybackContains(engine, "\"usbPcmPreferenceAccepted\":true");
  assertLatestPlaybackContains(engine, "\"usbPcmFormatMatched\":true");
  assertLatestPlaybackContains(engine, "\"outputPerfect\":false");
  assertLatestPlaybackContains(engine, "\"typedRawPath\":true");
  assert(engine.setPaused(true) == TAE_RESULT_OK); assert(!usb.active && usb.releases == 1);
  assertLatestPlaybackContains(engine, "\"usbPcmPreferenceAccepted\":false");
  assert(engine.seek(.1) == TAE_RESULT_OK);
  assert(engine.setPaused(false) == TAE_RESULT_OK); assert(usb.acquires == 2 && usb.active);
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
  assert(engine.stop() == TAE_RESULT_OK); assert(!usb.active && usb.releases == 2);
}

void testUsbPcmPauseNeverAppliesTheOrdinaryPcmFade() {
  for (const auto* format : {"s16", "s24", "s32", "f32"}) {
    UsbPolicyFixture usb; EngineHarness harness; AudioPipeline pipeline;
    pipeline.setUsbPcmPolicy(usb.policy);
    OutputConfig config; config.usbPcmPassthrough = true;
    std::string error;
    assert(pipeline.setOutputConfig(config, &error));
    const std::string source = std::string("typed-gapless-") + format + "-next.flac";
    assert(pipeline.play(source, 0, "oboe", "auto", 1.0,
                         "{\"fftEnabled\":false}", &error) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState(); assert(backend);
    const auto sampleFormat = backend->openedFormat.sampleFormat;
    const size_t sampleBytes = audioSampleFormatBytes(sampleFormat);
    const size_t frameBytes = audioFormatBytesPerFrame(backend->openedFormat);
    size_t nextFrame = 0;
    const auto exactOrSilent = [&] {
      const auto actual = renderBackendTypedBytes(backend, 64);
      if (std::all_of(actual.begin(), actual.end(), [](auto byte) { return byte == 0; })) return;
      std::vector<uint8_t> expected(actual.size());
      for (size_t frame = 0; frame < 64; ++frame) for (size_t channel = 0; channel < 2; ++channel)
        writeTypedGaplessSample(source, sampleFormat, nextFrame + frame, channel,
            expected.data() + frame * frameBytes + channel * sampleBytes);
      assert(actual == expected); // No fractional-gain samples, including the integer low bits.
      nextFrame += 64;
    };
    exactOrSilent(); assert(nextFrame == 64);
    std::atomic<bool> pausing{false};
    std::thread control([&] { pausing = true; assert(pipeline.togglePause() == TAE_RESULT_OK); });
    assert(waitUntil([&] { return pausing.load(); }));
    // Pump concurrently so an incorrectly enabled 200 ms fade changes the next block.
    for (int callback = 0; callback < 25; ++callback) {
      exactOrSilent(); std::this_thread::sleep_for(std::chrono::milliseconds(2));
    }
    control.join();
    assert(pipeline.status().state == PipelineState::Paused);
    const auto silence = renderBackendTypedBytes(backend, 64);
    assert(std::all_of(silence.begin(), silence.end(), [](auto byte) { return byte == 0; }));
    assert(pipeline.togglePause() == TAE_RESULT_OK);
    exactOrSilent();
    pipeline.stop();
  }
}

void testUsbPcmNegotiatedMismatchReleasesWithoutFallback() {
  UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
  engine.setUsbPcmPolicy(usb.policy); engine.setOutputBackend("oboe");
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
  g_negotiatedPcmSampleRate = 48000; // Source is 44100: acceptance alone is insufficient.
  assert(engine.play("typed-gapless-s32-next.flac", .1) != TAE_RESULT_OK);
  assert(!usb.active && usb.acquires == 1 && usb.releases == 1);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assertLatestPlaybackContains(engine, "\"usbPcmFormatMatched\":false");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
  assert(g_backendRegistry.snapshots().size() == 1);
  g_negotiatedPcmSampleRate = 0;
  assert(engine.setPaused(false) == TAE_RESULT_OK); assert(usb.acquires == 2);
}

void testUsbPcmBackendFailurePausesWithoutAutomaticReopen() {
  for (const auto event : {OutputBackendEvent::DeviceInvalidated, OutputBackendEvent::RenderError}) {
    UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
    engine.setUsbPcmPolicy(usb.policy); engine.setOutputBackend("oboe");
    assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
    assert(engine.play("typed-gapless-s32-next.flac", .1) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState(); assert(backend);
    OutputEventCallback notify;
    { std::lock_guard lock(g_backendRegistry.mutex); notify = backend->event; }
    notify(event, "USB stream invalidated");
    assert(waitUntil([&] { return !usb.active; }));
    assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
    assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
    assert(usb.acquires == 1 && g_backendRegistry.snapshots().size() == 1);
    assert(engine.setPaused(false) == TAE_RESULT_OK); assert(usb.acquires == 2);
  }
}

void testUsbPcmPreferenceLossPausesWithoutFallbackAndKeepsPosition() {
  UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
  engine.setUsbPcmPolicy(usb.policy); engine.setOutputBackend("oboe");
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
  assert(engine.play("typed-gapless-s32-next.flac", .1) == TAE_RESULT_OK);
  usb.valid = false;
  assert(waitUntil([&] { return !usb.active; }));
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assertLatestPlaybackContains(engine, "\"usbPcmFormatMatched\":false");
  assert(usb.acquires == 1 && g_backendRegistry.snapshots().size() == 1);
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
  // Explicitly leave strict mode, retain the paused position, then resume ordinary output.
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assert(usb.acquires == 1);
}

void testUsbPcmFailedOpenAndProcessingEditsNeverFallback() {
  UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
  engine.setUsbPcmPolicy(usb.policy); engine.setOutputBackend("oboe");
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
  usb.accepted = false;
  assert(engine.play("typed-gapless-s32-next.flac", .1) != TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - .1) < .0001);
  assert(!usb.active);
  usb.accepted = true;
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assert(engine.setVolume(.5) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\""); assert(!usb.active);
  const int attempts = usb.acquires;
  assert(engine.setPaused(false) != TAE_RESULT_OK); // processing precondition checked before policy acquire
  assert(usb.acquires == attempts);
  assert(engine.setVolume(1) == TAE_RESULT_OK);
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assert(engine.setOutputDevice("8") == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\""); assert(!usb.active);
}

void testUsbPcmInitialPausedLoadAndModeChangeRelease() {
  UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
  engine.setUsbPcmPolicy(usb.policy); engine.setOutputBackend("oboe");
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
  assert(engine.play("typed-gapless-s32-next.flac", .1, true) == TAE_RESULT_OK);
  assert(!usb.active && usb.releases == 1);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(engine.setPaused(false) == TAE_RESULT_OK); assert(usb.active);
  const auto state = "{\"revision\":1,\"processing\":{},\"graph\":{\"nodes\":[],\"outputStage\":{}},\"outputConfig\":{}}";
  assert(engine.applyDspState(1, state) == TAE_RESULT_OK);
  assert(!usb.active);
  assertLatestPlaybackContains(engine, "\"state\":\"paused\"");
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
}

void testAutoMixFailedRerouteKeepsAcceptedModeAndTransport() {
  for (const bool paused : {false, true}) {
    EngineHarness harness; auto& engine = harness.engine();
    assert(engine.play("automix-mode-rollback.flac", 6.25, paused) == TAE_RESULT_OK);
    const auto backend = waitForLatestStartedBackendState(); assert(backend);
    g_failNextSeek = true;
    assert(engine.setAutoMixMode("natural") != TAE_RESULT_OK);
    assertLatestPlaybackContains(engine, "\"autoMixMode\":\"off\"");
    assertLatestPlaybackContains(engine, paused ? "\"state\":\"paused\"" : "\"state\":\"playing\"");
    assert(std::abs(playbackJsonNumber(engine.getPlaybackInfoJson(), "position") - 6.25) < .001);
    const auto restoredBackend = waitForLatestStartedBackendState(); assert(restoredBackend);
    renderBackendFrames(restoredBackend, 128);
    if (!paused) assert(waitUntil([&] { return playbackJsonNumber(engine.getPlaybackInfoJson(), "position") > 6.25; }));
    else std::this_thread::sleep_for(std::chrono::milliseconds(30));
    const auto after = playbackJsonNumber(engine.getPlaybackInfoJson(), "position");
    assert(paused ? std::abs(after - 6.25) < .001 : after > 6.25);
  }
}

void testAutoMixAndUsbPcmRejectEachOtherBeforeChangingOutput() {
  UsbPolicyFixture usb; EngineHarness harness; auto& engine = harness.engine();
  engine.setUsbPcmPolicy(usb.policy); assert(engine.setOutputBackend("oboe") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
  assert(engine.play("typed-gapless-s32-next.flac", .1) == TAE_RESULT_OK);
  assert(engine.setAutoMixMode("natural") != TAE_RESULT_OK);
  assert(usb.active && usb.acquires == 1 && usb.releases == 0);
  assertLatestPlaybackContains(engine, "\"autoMixMode\":\"off\"");
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assert(engine.setOutputConfig("{}") == TAE_RESULT_OK);
  assert(engine.setAutoMixMode("natural") == TAE_RESULT_OK);
  assert(engine.setPaused(false) == TAE_RESULT_OK);
  const int releases = usb.releases;
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") != TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"autoMixMode\":\"natural\"");
  assert(usb.releases == releases && !usb.active);
  assert(engine.applyDspState(1, "{\"revision\":1,\"processing\":{},\"graph\":{\"nodes\":[],\"outputStage\":{}},\"outputConfig\":{\"usbPcmPassthrough\":true}}") != TAE_RESULT_OK);
  assertLatestPlaybackContains(engine, "\"state\":\"playing\"");
  assertLatestPlaybackContains(engine, "\"autoMixMode\":\"natural\"");
  assert(engine.setAutoMixMode("off") == TAE_RESULT_OK);
  assert(engine.setOutputConfig("{\"usbPcmPassthrough\":true}") == TAE_RESULT_OK);
}

}  // namespace

namespace twilight::audio {
std::string defaultBackendId() {
  return "wasapi-exclusive";
}

bool isOutputBackendAvailable(const std::string&) {
  return true;  // This fixture supplies fake backends independently of the host OS.
}

std::unique_ptr<IOutputBackend> createOutputBackend(const std::string& backendId, std::string*) {
  return std::make_unique<FakeOutputBackend>(backendId);
}

PcmOutputProviderStatus validatePcmOutputProviderForBackend(const std::string&, std::string*) {
  return PcmOutputProviderStatus::Ready;
}

std::string enumeratePlatformDevicesJson() {
  return "[]";
}

std::string readMetadataJson(const std::string& source, std::shared_ptr<const SeekableInputFactory>) {
  return "{\"source\":\"" + source + "\"}";
}

struct FFmpegDecoder::Impl {
  TrackProfile profile;
  AudioFormat outputFormat;
  size_t positionFrames = 0;
  int (*interrupt)(void*) = nullptr;
  void* interruptContext = nullptr;
  bool opened = false;
  FFmpegDecoder::ResamplerQuality quality = FFmpegDecoder::ResamplerQuality::Native;
  FFmpegDecoder::ResamplerPhase phase = FFmpegDecoder::ResamplerPhase::Linear;

  bool injectedReadFailure(std::string* error) {
    if (positionFrames < 4096 || profile.stream.source.find("read-failure") == std::string::npos) return false;
    const bool remote = profile.stream.source.starts_with("http://") ||
        profile.stream.source.starts_with("twilight-provider://audio/");
    if (remote) {
      int remaining = g_injectedRemoteReadFailures.load();
      while (remaining > 0 && !g_injectedRemoteReadFailures.compare_exchange_weak(remaining, remaining - 1)) {}
      if (remaining <= 0) return false;
    }
    if (error) *error = "Injected source read failure";
    return true;
  }

  bool interruptedRead(std::string* error) {
    if (profile.stream.source.find("interruptible-read") == std::string::npos || positionFrames < 4096) return false;
    g_blockedDecodeReaders.fetch_add(1);
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(1);
    while (std::chrono::steady_clock::now() < deadline) {
      if (interrupt && interrupt(interruptContext)) {
        g_blockedDecodeReaders.fetch_sub(1);
        if (error) *error = "decode_cancelled";
        return true;
      }
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    g_blockedDecodeReaders.fetch_sub(1);
    return false;
  }
};

FFmpegDecoder::FFmpegDecoder()
    : impl_(std::make_unique<Impl>()) {}

FFmpegDecoder::~FFmpegDecoder() = default;
void FFmpegDecoder::setInterrupt(int (*callback)(void*), void* context) {
  impl_->interrupt = callback;
  impl_->interruptContext = context;
}

// Synthetic sources have no host input; blocked reads use the interrupt above.
void FFmpegDecoder::setInputFactory(std::shared_ptr<const SeekableInputFactory>) {}
bool FFmpegDecoder::cancelInput() { return false; }
bool FFmpegDecoder::inputRecoveryExhausted() const { return false; }

bool FFmpegDecoder::open(const std::string& source, std::string* error) {
  if (source == "seek-preload-next.flac" && g_blockSeekPreloadOpen.exchange(false)) {
    g_seekPreloadOpenBlocked = true;
    while (!g_releaseSeekPreloadOpen.load()) std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  if (impl_->positionFrames > 0 && source.find("blocked-reconnect") != std::string::npos &&
      g_blockNextReconnect.exchange(false)) {
    // A real reopen closes its previous AVFormatContext before new IO starts.
    impl_->opened = false;
    g_blockedReconnects.fetch_add(1);
    while (!impl_->interrupt || !impl_->interrupt(impl_->interruptContext)) {
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    g_blockedReconnects.fetch_sub(1);
    if (error) *error = "decode_cancelled";
    return false;
  }
  if (impl_->interrupt && impl_->interrupt(impl_->interruptContext)) {
    if (error) *error = "decode_cancelled";
    return false;
  }
  impl_->profile = buildTrackProfile(source);
  impl_->outputFormat = impl_->profile.defaultOutput;
  impl_->positionFrames = 0;
  impl_->opened = true;
  impl_->profile.stream.decodedFormat = impl_->outputFormat;
  return true;
}

void FFmpegDecoder::close() {
  impl_->positionFrames = impl_->profile.totalFrames;
}

bool FFmpegDecoder::setOutputFormat(const AudioFormat& format, std::string* error) {
  (void)error;
  impl_->outputFormat = format;
  impl_->profile.stream.decodedFormat = format;
  return true;
}

void FFmpegDecoder::setResamplerQuality(ResamplerQuality quality) {
  impl_->quality = quality;
}

void FFmpegDecoder::setResamplerPhase(ResamplerPhase phase) {
  impl_->phase = phase;
}

FFmpegDecoder::ResamplerPhase FFmpegDecoder::resamplerPhase() const {
  return impl_->phase;
}

FFmpegDecoder::ResamplerPhase FFmpegDecoder::effectiveResamplerPhase() const {
  return effectiveResamplerQuality() != ResamplerQuality::Native &&
      (impl_->phase == ResamplerPhase::LinearSmooth || impl_->phase == ResamplerPhase::MinimumSmooth)
      ? ResamplerPhase::LinearSmooth : ResamplerPhase::Linear;
}

FFmpegDecoder::ResamplerEngine FFmpegDecoder::resamplerEngine() const {
  if (!impl_->opened) return ResamplerEngine::Unknown;
  return impl_->outputFormat.sampleRate == impl_->profile.stream.sourceFormat.sampleRate
      ? ResamplerEngine::None : ResamplerEngine::Swr;
}

FFmpegDecoder::ResamplerQuality FFmpegDecoder::effectiveResamplerQuality() const {
  return impl_->quality == ResamplerQuality::SoxrHq || impl_->quality == ResamplerQuality::SoxrVhq
      ? ResamplerQuality::Ultra : impl_->quality;
}

size_t FFmpegDecoder::readFrames(float* output, size_t frameCount, std::string* error) {
  if (impl_->interruptedRead(error)) return 0;
  if (impl_->profile.stream.source.find("partial-read-failure") == std::string::npos && impl_->injectedReadFailure(error)) return 0;
  if (impl_->outputFormat.sampleFormat != AudioSampleFormat::Float32Interleaved) return 0;
  const int delayMs = g_decodeFirstReadDelayMs.exchange(0);
  if (delayMs > 0 && impl_->positionFrames == 0) {
    std::this_thread::sleep_for(std::chrono::milliseconds(delayMs));
  }
  const int everyReadDelayMs = g_decodeEveryReadDelayMs.load();
  if (everyReadDelayMs > 0) {
    std::this_thread::sleep_for(std::chrono::milliseconds(everyReadDelayMs));
  }
  const size_t channels = static_cast<size_t>(std::max(1, impl_->outputFormat.channelCount));
  const size_t remaining = impl_->profile.totalFrames > impl_->positionFrames
                               ? impl_->profile.totalFrames - impl_->positionFrames
                               : 0;
  const size_t read = std::min(frameCount, remaining);
  for (size_t frame = 0; frame < read; ++frame) {
    for (size_t channel = 0; channel < channels; ++channel) {
      output[frame * channels + channel] = impl_->profile.sampleValue;
      if (impl_->profile.stream.source.find("read-failure") != std::string::npos) {
        output[frame * channels + channel] = 0.125f + static_cast<float>(impl_->positionFrames + frame) / 65536.0f;
      }
      if (impl_->profile.stream.source.find("typed-gapless-") != std::string::npos) {
        writeTypedGaplessSample(impl_->profile.stream.source, impl_->outputFormat.sampleFormat,
            impl_->positionFrames + frame, channel,
            reinterpret_cast<uint8_t*>(output + frame * channels + channel));
      }
    }
  }
  impl_->positionFrames += read;
  if (impl_->profile.stream.source.find("partial-read-failure") != std::string::npos) impl_->injectedReadFailure(error);
  return read;
}

size_t FFmpegDecoder::readFrames(PcmBlock& output, std::string* error) {
  if (impl_->interruptedRead(error)) return 0;
  if (!output.data || output.frames == 0) return 0;
  if (output.byteSize > 0) std::memset(output.data, 0, output.byteSize);
  if (!pcmFormatsExactMatch(output.format, impl_->outputFormat)) return 0;
  const int delayMs = g_decodeFirstReadDelayMs.exchange(0);
  if (delayMs > 0 && impl_->positionFrames == 0) {
    std::this_thread::sleep_for(std::chrono::milliseconds(delayMs));
  }
  const int everyReadDelayMs = g_decodeEveryReadDelayMs.load();
  if (everyReadDelayMs > 0) {
    std::this_thread::sleep_for(std::chrono::milliseconds(everyReadDelayMs));
  }

  const size_t channels = static_cast<size_t>(std::max(1, impl_->outputFormat.channelCount));
  const size_t bytesPerSample = audioSampleFormatBytes(impl_->outputFormat.sampleFormat);
  const size_t remaining = impl_->profile.totalFrames > impl_->positionFrames
                               ? impl_->profile.totalFrames - impl_->positionFrames
                               : 0;
  const size_t read = std::min(output.frames, remaining);
  for (size_t frame = 0; frame < read; ++frame) {
    for (size_t channel = 0; channel < channels; ++channel) {
      const size_t offset = (frame * channels + channel) * bytesPerSample;
      writeSample(impl_->profile.sampleValue, impl_->outputFormat.sampleFormat, output.data + offset);
      if (impl_->profile.stream.source.find("typed-gapless-") != std::string::npos) {
        writeTypedGaplessSample(impl_->profile.stream.source, impl_->outputFormat.sampleFormat,
            impl_->positionFrames + frame, channel, output.data + offset);
      }
    }
  }
  impl_->positionFrames += read;
  return read;
}

bool FFmpegDecoder::seek(double seconds, std::string* error) {
  if (g_failNextSeek.exchange(false)) {
    if (error) *error = "Injected seek failure";
    return false;
  }
  if (!impl_->opened) {
    if (error) *error = "Audio source is not open";
    return false;
  }
  const double clamped = std::max(0.0, seconds);
  {
    std::lock_guard lock(g_decoderSeekMutex);
    g_decoderSeekSeconds.push_back(clamped);
  }
  const double sampleRate = static_cast<double>(std::max(1, impl_->outputFormat.sampleRate));
  const size_t nextFrame = static_cast<size_t>(clamped * sampleRate);
  impl_->positionFrames = std::min(nextFrame, impl_->profile.totalFrames);
  return true;
}

bool FFmpegDecoder::eof() const {
  return impl_->positionFrames >= impl_->profile.totalFrames;
}

bool FFmpegDecoder::seekOutputFrame(uint64_t frame, std::string* error) {
  return seek(static_cast<double>(frame)/std::max(1,impl_->outputFormat.sampleRate),error);
}

const AudioStreamInfo& FFmpegDecoder::streamInfo() const {
  return impl_->profile.stream;
}

const AudioFormat& FFmpegDecoder::outputFormat() const {
  return impl_->outputFormat;
}

std::string FFmpegDecoder::streamTitle() const {
  return {};
}

void FFmpegDecoder::pollStreamMetadata() {}

void testLatestCommandSlotSnapshots() {
  using Command = AudioPipeline::ControlCommand;
  using Type = AudioPipeline::ControlCommandType;
  AudioPipeline::LatestControlCommandSlot control;
  AudioPipeline::LatestRoutingCommandSlot routing;
  AudioPipeline::LatestDspGraphCommandSlot dsp;
  const auto a = std::make_unique<DspChain>();
  const auto b = std::make_unique<DspChain>();

  // Each slot can skip publications independently, but all fields within
  // one accepted snapshot must identify the same publication.
  constexpr uint64_t batches = 64;
  constexpr uint64_t batchSize = 256;
  std::barrier phase(2);
  std::thread writer([&] {
    for (uint64_t batch = 0; batch < batches; ++batch) {
      phase.arrive_and_wait();
      for (uint64_t i = 1; i <= batchSize; ++i) {
        const uint64_t n = batch * batchSize + i;
        const bool odd = n % 2 != 0;
        Command c;
        c.revision = n;
        c.type = odd ? Type::Volume : Type::PlaybackRate;
        c.volume = n;
        c.playbackRate = n + 1;
        control.publish(c);

        c.type = Type::Routing;
        c.routingMode = odd ? ChannelRoutingMode::StereoTo51 : ChannelRoutingMode::StereoTo71;
        c.upmix.centerGain = static_cast<float>(n);
        c.upmix.surroundDelayMs = static_cast<float>(n + 1);
        routing.publish(c);

        c.type = Type::DspGraph;
        c.dspEpoch = n + 1;
        c.activeDspGraph = odd ? a.get() : b.get();
        c.preloadDspGraph = odd ? b.get() : a.get();
        c.gaplessEnabled = odd;
        c.crossfadeSeconds = n;
        dsp.publish(c);
      }
    }
  });

  const auto check = [&](uint64_t expected) {
    Command c;
    if (control.read(&c)) {
      assert(!expected || c.revision == expected);
      assert(c.type == (c.revision % 2 ? Type::Volume : Type::PlaybackRate));
      assert(c.volume == c.revision && c.playbackRate == c.revision + 1);
    } else assert(!expected);
    if (routing.read(&c)) {
      const uint64_t n = c.revision / 2;  // Routing uses the even sequence as its revision.
      assert(!expected || n == expected);
      assert(c.routingMode == (n % 2 ? ChannelRoutingMode::StereoTo51 : ChannelRoutingMode::StereoTo71));
      assert(c.upmix.centerGain == n && c.upmix.surroundDelayMs == n + 1);
    } else assert(!expected);
    if (dsp.read(&c)) {
      const bool odd = c.revision % 2 != 0;
      assert(!expected || c.revision == expected);
      assert(c.dspEpoch == c.revision + 1 && c.crossfadeSeconds == c.revision);
      assert(c.activeDspGraph == (odd ? a.get() : b.get()));
      assert(c.preloadDspGraph == (odd ? b.get() : a.get()));
      assert(c.gaplessEnabled == odd);
    } else assert(!expected);
  };
  for (uint64_t batch = 0; batch < batches; ++batch) {
    phase.arrive_and_wait();
    for (uint64_t i = 0; i < batchSize; ++i) check(0);
  }
  writer.join();
  check(batches * batchSize);
}

}  // namespace twilight::audio

// CTest keeps successful output quiet; on a hang or failure the last case is visible.
#define RUN_RUNTIME_CASE(expression) \
  do { \
    std::fprintf(stderr, "[runtime case] %s\n", #expression); \
    expression; \
  } while (false)

static void runUsbPcmCases() {
  RUN_RUNTIME_CASE(testAndroidTypedCallbackPreservesBytesAndSilencesTail());
  RUN_RUNTIME_CASE(testUsbPcmTypedTransportAndPauseResume());
  RUN_RUNTIME_CASE(testUsbPcmPauseNeverAppliesTheOrdinaryPcmFade());
  RUN_RUNTIME_CASE(testUsbPcmNegotiatedMismatchReleasesWithoutFallback());
  RUN_RUNTIME_CASE(testUsbPcmBackendFailurePausesWithoutAutomaticReopen());
  RUN_RUNTIME_CASE(testUsbPcmPreferenceLossPausesWithoutFallbackAndKeepsPosition());
  RUN_RUNTIME_CASE(testUsbPcmFailedOpenAndProcessingEditsNeverFallback());
  RUN_RUNTIME_CASE(testUsbPcmInitialPausedLoadAndModeChangeRelease());
}

static void runUsbDirectCases() {
  RUN_RUNTIME_CASE(testUsbDirectPausedRestoreDefersOwnershipAndResumeReacquires());
  RUN_RUNTIME_CASE(testUsbDirectFailuresKeepPositionWithoutOpeningAnotherBackend());
  RUN_RUNTIME_CASE(testUsbDirectRejectedOpenRemainsPausedAndExplicitRetryWorks());
  RUN_RUNTIME_CASE(testLeavingUsbDirectReleasesAndWaitsForExplicitPlayback());
  RUN_RUNTIME_CASE(testUsbDirectBufferEditReopensTheSameOwnedDevice());
  RUN_RUNTIME_CASE(testUsbDirectDopReceivesTheHostAndReleasesOnPause());
  RUN_RUNTIME_CASE(testUsbDirectNativeDsdReceivesTheHostWithoutPcmConversion());
  RUN_RUNTIME_CASE(testUsbDirectAutoDoesNotInferDopSupportFromAHighRatePcmCarrier());
}

int main() {
  if (std::getenv("TAE_RUNTIME_UNIX_AUDIO_ONLY")) {
    RUN_RUNTIME_CASE(testAlsaNativeDsdAcceptsTransportFrameRate());
    RUN_RUNTIME_CASE(testUnixDoPRequiresExplicitSelection());
    RUN_RUNTIME_CASE(testExclusiveAutoReleasePreservesPauseAcrossBackends());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_DSD_ROUTE_ONLY")) {
    RUN_RUNTIME_CASE(testPcmToDsdWireContinuityAndClock());
    RUN_RUNTIME_CASE(testPcmToDsdRuntimeControlsAndFallback());
    for (const std::string mode : {"auto", "dop", "native"})
      RUN_RUNTIME_CASE(testDsdKeepsSelectedWasapiDevice(mode));
    RUN_RUNTIME_CASE(testDsdRouteOverrideCarriesNativeDsdOffMainBackend());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_USB_DIRECT_ONLY")) { runUsbDirectCases(); return 0; }
  if (std::getenv("TAE_RUNTIME_AUTOMIX_MODE_ONLY")) {
    RUN_RUNTIME_CASE(testAutoMixFailedRerouteKeepsAcceptedModeAndTransport());
    RUN_RUNTIME_CASE(testAutoMixAndUsbPcmRejectEachOtherBeforeChangingOutput());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_USB_PCM_ONLY")) {
    runUsbPcmCases();
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_RESAMPLER_ONLY")) {
    RUN_RUNTIME_CASE(testResamplerStatusUsesTheCurrentDecodeStream());
    RUN_RUNTIME_CASE(testResamplerPhaseStatusSeparatesRequestFromActiveFilter());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_PCM_RATE_ONLY")) {
    RUN_RUNTIME_CASE(testPcmSampleRateSelection());
    RUN_RUNTIME_CASE(testPcmRateCapabilityChangePreservesPauseAndNegotiatedFacts());
    RUN_RUNTIME_CASE(testPcmRatePreloadUsesRequestsRatherThanNegotiatedRate());
    RUN_RUNTIME_CASE(testPcmGraphAndAllowedSetCommitTogether());
    RUN_RUNTIME_CASE(testHighPcmRequestsPreserveNegotiatedFormatAndPause());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_SEEK_END_ONLY")) {
    for (const bool paused : {false, true})
      for (const bool cue : {false, true})
        for (const double volume : {0.5, 1.0})
          RUN_RUNTIME_CASE(testSeekEndSurvivesSlowPreloadReset(paused, cue, volume));
    for (const bool paused : {false, true}) RUN_RUNTIME_CASE(testFailedSeekRestoresRenderState(paused));
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_AB_LOOP_ONLY")) {
    RUN_RUNTIME_CASE(testLoopRangeKeepsSameOccurrenceButClearsDuplicateAndCue());
    RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(false, false));
    RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(true, false));
    RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(false, true));
    RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(true, true));
    RUN_RUNTIME_CASE(testExternalStopClearsLoopRangeAndRetainsOccurrenceJson());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_VISUALIZATION_ONLY")) {
    RUN_RUNTIME_CASE(testVisualizationDemandDisablesCaptureWithoutChangingDspPreference());
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_SLEEP_BOUNDARY_ONLY")) {
    RUN_RUNTIME_CASE(testSleepPauseAtTrackEndBlocksNativeSuccessors());
    RUN_RUNTIME_CASE(testNaturalBoundariesCountIdenticalOccurrencesAndLogicalCycles());
    RUN_RUNTIME_CASE(testNaturalSameIndexRepeatBoundaries(false));
    RUN_RUNTIME_CASE(testNaturalSameIndexRepeatBoundaries(true));
    return 0;
  }
  if (std::getenv("TAE_RUNTIME_REBIND_ONLY")) {
    RUN_RUNTIME_CASE(testQueueRebindKeepsDecoderAndTransport(false));
    RUN_RUNTIME_CASE(testQueueRebindKeepsDecoderAndTransport(true));
    RUN_RUNTIME_CASE(testQueueRebindKeepsDecoderAndTransport(true, true));
    RUN_RUNTIME_CASE(testQueueRebindRejectsMalformedReplacementAndCueMismatch());
    RUN_RUNTIME_CASE(testQueueRebindClearsObsoletePreloadWithoutRestartingCurrent());
    RUN_RUNTIME_CASE(testPipelineRebindFencesPendingIdenticalOccurrencePromotion(false));
    RUN_RUNTIME_CASE(testPipelineRebindFencesPendingIdenticalOccurrencePromotion(true));
    RUN_RUNTIME_CASE(testQueueRebindPreservesMatchingLookaheadAcrossCursorRebase());
    RUN_RUNTIME_CASE(testPipelineRebindDoesNotBlockDeviceCallback(false));
    RUN_RUNTIME_CASE(testPipelineRebindDoesNotBlockDeviceCallback(true));
    return 0;
  }
  if(std::getenv("TAE_RUNTIME_CLOCK_ONLY")) {
    RUN_RUNTIME_CASE(testClockSnapshotCannotUndoCompletedPause());
    RUN_RUNTIME_CASE(testClockSnapshotCannotUndoCompletedDopReroute());
    return 0;
  }
  RUN_RUNTIME_CASE(testFixedSpscQueuePreservesFifoAndReportsFull());
  RUN_RUNTIME_CASE(testAutoMixFailedRerouteKeepsAcceptedModeAndTransport());
  RUN_RUNTIME_CASE(testAutoMixAndUsbPcmRejectEachOtherBeforeChangingOutput());
  runUsbPcmCases();
  runUsbDirectCases();
  RUN_RUNTIME_CASE(testFloatScratchResizeForOverwritePreservesSameSizedScratch());
  RUN_RUNTIME_CASE(testVisualizationFftResolutionMatchesWebAudioReference());
  RUN_RUNTIME_CASE(testRenderCallbacksDoNotResizePipelineScratchBuffers());
  RUN_RUNTIME_CASE(testDecodeStreamReadFloatDoesNotResizeTypedScratch());
  RUN_RUNTIME_CASE(testRenderCallbacksDoNotReconfigureDspChains());
  RUN_RUNTIME_CASE(testRenderCallbackDoesNotCopyDspConfig());
  RUN_RUNTIME_CASE(testRenderCallbacksDoNotBlockOnPipelineMutex());
  RUN_RUNTIME_CASE(testRenderCallbacksDoNotWaitForDecoderBuffers());
  RUN_RUNTIME_CASE(testNativeDsdRenderPositionAccountsForBitsPerByte());
  RUN_RUNTIME_CASE(testRenderTypedGatesDopMarkerWritesOnDsdTransport());
  RUN_RUNTIME_CASE(testTypedDsdFormatMismatchEmitsTransportIdleInsteadOfPcmFallback());
  RUN_RUNTIME_CASE(testChannelRouterStateIsOwnedByRenderCallback());
  RUN_RUNTIME_CASE(testRenderCallbacksUseNonBlockingSpectrumReset());
  RUN_RUNTIME_CASE(testRenderCallbackDoesNotStopDecodeStreams());
  RUN_RUNTIME_CASE(testSetDspConfigParsesJsonOutsidePipelineMutex());
  RUN_RUNTIME_CASE(testSetVolumeAvoidsBlockingOnPipelineMutex());
  RUN_RUNTIME_CASE(testFallbackStatusPreservesStableTransportState());
  RUN_RUNTIME_CASE(testVolumeCommandApplicationIsRealtimeSafe());
  RUN_RUNTIME_CASE(testVolumeCommandCallbackWorkIsBoundedAndUsesPortableAtomics());
  RUN_RUNTIME_CASE(testLatestCommandSlotSnapshots());
  RUN_RUNTIME_CASE(testDecodeStreamReaperRetiresOutsideAudioCallback());
  RUN_RUNTIME_CASE(testCrossfadePromotionClearsStaleLocalPreloadState());
  RUN_RUNTIME_CASE(testRenderSideDecodeStreamRetirementDoesNotAllocateOrDestroy());
  RUN_RUNTIME_CASE(testSetDspConfigPreparesActiveChainForPreRoutingDecodeFormat());
  RUN_RUNTIME_CASE(testDsdProcessingPcmDecisionUsesSharedHelper());
  RUN_RUNTIME_CASE(testTwilightAudioEngineReusesParsedDspConfigSnapshot());
  RUN_RUNTIME_CASE(testVolumeCommandAppliesAtRenderBoundary());
  RUN_RUNTIME_CASE(testVolumeCommandStormCoalescesToNewestValue());
  RUN_RUNTIME_CASE(testDspGraphCommandAppliesAtRenderBoundary());
  RUN_RUNTIME_CASE(testDspGraphEpochRetirementStaysBoundedAcrossOneThousandUpdates());
  RUN_RUNTIME_CASE(testRetiredDecodeStreamsAreReclaimedWhilePlaying());
  RUN_RUNTIME_CASE(testStopAndSeekInterruptBlockedDecodeAndExposeLiveHealth());
  RUN_RUNTIME_CASE(testRemoteRecoveryKeepsQueuedFramesAndResumesAtNextSourceFrame());
  RUN_RUNTIME_CASE(testProviderReadFailureStopsAfterTwoReconnects());
  RUN_RUNTIME_CASE(testReadFailureCannotPromotePreloadOrReportNormalEnd());
  RUN_RUNTIME_CASE(testStopAndSeekCancelBlockedRemoteReconnect());
  RUN_RUNTIME_CASE(testApplyDspStateGraphPreparationFailureIsTransactional());
  RUN_RUNTIME_CASE(testApplyDspStateCapacityFailureKeepsLastAcceptedState());
  RUN_RUNTIME_CASE(testStoppedVolumeAcceptanceIsVisibleBeforePlayback());
  RUN_RUNTIME_CASE(testPauseFadeEnvelopePreservesLevelAcrossBlocksAndReachesSilence());
  RUN_RUNTIME_CASE(testPauseFadeSupportsAllPcmFormatsWithoutTouchingDsdPayloads());
  RUN_RUNTIME_CASE(testPauseFadesPcmBeforeTransportStopsAndRestoresVolumeOnResume());
  RUN_RUNTIME_CASE(testConfigAppliedEventFollowsRenderApplication());
  RUN_RUNTIME_CASE(testClockSnapshotCannotUndoCompletedPause());
  RUN_RUNTIME_CASE(testClockSnapshotCannotUndoCompletedDopReroute());
  RUN_RUNTIME_CASE(testIdleClockWakesPromptlyOnPlayAndShutdown());
  RUN_RUNTIME_CASE(testDisabledStateEventsSkipPlaybackSnapshots());
  RUN_RUNTIME_CASE(testPcmToDsdWireContinuityAndClock());
  RUN_RUNTIME_CASE(testPcmToDsdRuntimeControlsAndFallback());
  RUN_RUNTIME_CASE(testDsd64StartsOnDop());
  RUN_RUNTIME_CASE(testPcmTypedPassthroughKeepsTypedPathDuringTransientDecoderLag());
  RUN_RUNTIME_CASE(testPcmTypedPassthroughIsOutputPerfect());
  RUN_RUNTIME_CASE(testVisualizationDemandDisablesCaptureWithoutChangingDspPreference());
  RUN_RUNTIME_CASE(testLoopRangeKeepsSameOccurrenceButClearsDuplicateAndCue());
  RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(false, false));
  RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(true, false));
  RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(false, true));
  RUN_RUNTIME_CASE(testLoopRangeClearsBeforePromotedDuplicateCanSeek(true, true));
  RUN_RUNTIME_CASE(testExternalStopClearsLoopRangeAndRetainsOccurrenceJson());
  RUN_RUNTIME_CASE(testResamplerStatusUsesTheCurrentDecodeStream());
  RUN_RUNTIME_CASE(testResamplerPhaseStatusSeparatesRequestFromActiveFilter());
  RUN_RUNTIME_CASE(testPcm192kTypedPassthroughIsOutputPerfect());
  RUN_RUNTIME_CASE(testPcmTypedGaplessPreservesBytesWithoutReopen());
  RUN_RUNTIME_CASE(testPcmTypedGaplessRejectsIncompatiblePreloads());
  RUN_RUNTIME_CASE(testPcmTypedGaplessQueueAndManualNextKeepDevice());
  RUN_RUNTIME_CASE(testPcmExactFormatWithoutTypedRuntimeIsNotPassthrough());
  RUN_RUNTIME_CASE(testOutputStartWaitsForFirstDecodedFrames());
  RUN_RUNTIME_CASE(testOutputStartDoesNotWaitForPrerollTimeoutAtEof());
  RUN_RUNTIME_CASE(testBackendRenderErrorIsReportedThroughLastError());
  RUN_RUNTIME_CASE(testStoppedSetOutputDeviceKeepsOutputInfoDeviceNamesConsistent());
  RUN_RUNTIME_CASE(testOutputRouteTransactionCommitsOnceAfterBackendDeviceConfig());
  RUN_RUNTIME_CASE(testPausedRerouteNeverConsumesPcmDuringBackendStartup());
  RUN_RUNTIME_CASE(testAutoOutputDeviceRefreshCommitsRouteTransaction());
  RUN_RUNTIME_CASE(testRenderWaitsForTransientDecoderLag());
  RUN_RUNTIME_CASE(testRoutedRenderHandlesCallbacksLargerThanPreparedScratch());
  RUN_RUNTIME_CASE(testPcmVolumeFallsBackToFloatProcessing());
  RUN_RUNTIME_CASE(testDsd128StartsOnDop());
  RUN_RUNTIME_CASE(testAsioAutoPrefersNativeDsd());
  for (const std::string mode : {"auto", "dop", "native"})
    RUN_RUNTIME_CASE(testDsdKeepsSelectedWasapiDevice(mode));
  RUN_RUNTIME_CASE(testAlsaNativeDsdAcceptsTransportFrameRate());
  RUN_RUNTIME_CASE(testUnixDoPRequiresExplicitSelection());
  RUN_RUNTIME_CASE(testAsioDopModeDoesNotTryNativeDsd());
  RUN_RUNTIME_CASE(testAsioDopCandidateIsProvenAfterStart());
  RUN_RUNTIME_CASE(testAsioDopCandidateAfterStartFallsBackToPcm());
  RUN_RUNTIME_CASE(testNativeDsdMuteTimeoutStopsWithoutAdvancingPosition());
  RUN_RUNTIME_CASE(testNativeDsdLargeCallbackBeforeLockConfirmationKeepsPlaying());
  RUN_RUNTIME_CASE(testDsdToPcmTransitionsMuteFloatWithoutAdvancingPosition());
  RUN_RUNTIME_CASE(testAsioPcmModeDoesNotTryNativeDsd());
  RUN_RUNTIME_CASE(testAsioNativeDsdMismatchFallsBackToDop());
  RUN_RUNTIME_CASE(testDsdRouteOverrideCarriesNativeDsdOffMainBackend());
  RUN_RUNTIME_CASE(testDsdRouteOverrideFallsBackToMainRouteWhenProxyMissing());
  RUN_RUNTIME_CASE(testDsdRouteStrictPassthroughFailsInsteadOfDegradingToPcm());
  RUN_RUNTIME_CASE(testDsdRouteOverrideIsNotUsedForPlainPcmSources());
  RUN_RUNTIME_CASE(testAsioNativeDsdAndDopFailureFallsBackToPcm());
  RUN_RUNTIME_CASE(testAsioNativeDsdUnsupportedAndDopFailureFallsBackToPcm());
  RUN_RUNTIME_CASE(testDsd256StartsOnWasapiExclusiveDop());
  RUN_RUNTIME_CASE(testDsd512StartsOnWasapiExclusiveDop());
  RUN_RUNTIME_CASE(testDsd256StartsOnAsioNativeDsd());
  RUN_RUNTIME_CASE(testNativeDsdPositionUsesBitSampleFrames());
  RUN_RUNTIME_CASE(testDsd512StartsOnAsioNativeDsd());
  RUN_RUNTIME_CASE(testDsd512ForcedPcmUsesExplicitFallbackRate());
  RUN_RUNTIME_CASE(testSacdIsoTrackUsesAsioNativeDsd());
  RUN_RUNTIME_CASE(testSacdIsoTrackFallsBackToPcmWhenProcessingActive());
  RUN_RUNTIME_CASE(testDsdDownratePolicyNegotiatesRateFirstAndReportsActualRate());
  RUN_RUNTIME_CASE(testDsdDownratePolicyFallsBackToPcmAfterAllDsdRatesAreRejected());
  RUN_RUNTIME_CASE(testDsdExactPolicyRejectsUnavailableSourceRateWithoutPcmFallback());
  RUN_RUNTIME_CASE(testDopMismatchFallsBackWithStableCode());
  RUN_RUNTIME_CASE(testDopUnprovenFallsBackWithStableCode());
  RUN_RUNTIME_CASE(testInitialNonUnityVolumeUsesPcmFallback());
  RUN_RUNTIME_CASE(testNonUnityVolumeTicksDoNotRestartDsdPlayback());
  RUN_RUNTIME_CASE(testEqEnableRequestsPcmReroute());
  RUN_RUNTIME_CASE(testDisabledGraphKeepsDsdPassthroughDespiteLegacyEqFlag());
  RUN_RUNTIME_CASE(testEnabledGraphNodeStillForcesDsdPcmFallback());
  RUN_RUNTIME_CASE(testEnabledButFlatGraphEqKeepsDsdPassthrough());
  RUN_RUNTIME_CASE(testFlatLegacyEqKeepsDsdPassthrough());
  RUN_RUNTIME_CASE(testVolumeChangeRequestsPcmReroute());
  RUN_RUNTIME_CASE(testUnityVolumeReentersForcedDopFromPcm());
  RUN_RUNTIME_CASE(testDsdOutputModePcmRequestsPcmReroute());
  RUN_RUNTIME_CASE(testDsdOutputModeDopReentersDopPath());
  RUN_RUNTIME_CASE(testSeekReevaluatesDsdPath());
  RUN_RUNTIME_CASE(testPausedSettingsFallbackBeforeResume());
  RUN_RUNTIME_CASE(testWasapiExclusiveTopologyUpdateReopensAndResumesPlaying());
  RUN_RUNTIME_CASE(testAsioBufferAndOutputChannelChangesReopenWithoutConsumingPausedAudio());
  RUN_RUNTIME_CASE(testAsioTopologyFailureRestoresPreviousChannelsBufferAndPause());
  RUN_RUNTIME_CASE(testExclusiveAutoReleasePreservesPauseAcrossBackends());
  RUN_RUNTIME_CASE(testExclusiveAutoReleaseDefaultsOffAndIgnoresSharedOutput());
  RUN_RUNTIME_CASE(testExclusiveReleasedPauseEditsAndResumeFailureRetainContext());
  RUN_RUNTIME_CASE(testExclusiveReleasedPausePreservesCueQueueIdentity());
  RUN_RUNTIME_CASE(testQueueCursorSelectsSameFileCueWithoutReloadingContent());
  RUN_RUNTIME_CASE(testSleepPauseAtTrackEndBlocksNativeSuccessors());
  RUN_RUNTIME_CASE(testNaturalBoundariesCountIdenticalOccurrencesAndLogicalCycles());
  RUN_RUNTIME_CASE(testNaturalSameIndexRepeatBoundaries(false));
  RUN_RUNTIME_CASE(testNaturalSameIndexRepeatBoundaries(true));
  RUN_RUNTIME_CASE(testQueueRebindKeepsDecoderAndTransport(false));
  RUN_RUNTIME_CASE(testQueueRebindKeepsDecoderAndTransport(true));
  RUN_RUNTIME_CASE(testQueueRebindKeepsDecoderAndTransport(true, true));
  RUN_RUNTIME_CASE(testQueueRebindRejectsMalformedReplacementAndCueMismatch());
  RUN_RUNTIME_CASE(testQueueRebindClearsObsoletePreloadWithoutRestartingCurrent());
  RUN_RUNTIME_CASE(testPipelineRebindFencesPendingIdenticalOccurrencePromotion(false));
  RUN_RUNTIME_CASE(testPipelineRebindFencesPendingIdenticalOccurrencePromotion(true));
  RUN_RUNTIME_CASE(testQueueRebindPreservesMatchingLookaheadAcrossCursorRebase());
  RUN_RUNTIME_CASE(testPipelineRebindDoesNotBlockDeviceCallback(false));
  RUN_RUNTIME_CASE(testPipelineRebindDoesNotBlockDeviceCallback(true));
  RUN_RUNTIME_CASE(testExclusiveAutoReleasePreservesDsdTransport());
  RUN_RUNTIME_CASE(testExclusiveAutoReleaseKeepsGaplessDeviceUntilQueueEnd(0.5));
  RUN_RUNTIME_CASE(testExclusiveAutoReleaseKeepsGaplessDeviceUntilQueueEnd(1.0));
  RUN_RUNTIME_CASE(testExclusiveAutoReleaseRapidPauseResumeAndStop());
  RUN_RUNTIME_CASE(testExclusiveReleasedLiveStreamReconnectsAtCurrentStream());
  RUN_RUNTIME_CASE(testWasapiExclusiveTopologyStartFailureRollsBackAndPreservesPausedState());
  RUN_RUNTIME_CASE(testWasapiExclusiveTopologyDeviceInvalidationRollsBack());
  RUN_RUNTIME_CASE(testManualNextDoesNotInheritDsdPath());
  RUN_RUNTIME_CASE(testAutoNextDoesNotInheritDsdPath());
  RUN_RUNTIME_CASE(testNativeCrossfadeOverlapMixesPreloadAndPromotes());
  RUN_RUNTIME_CASE(testCrossfadeDiscontinuitiesRestartPreloadAtItsBeginning());
  RUN_RUNTIME_CASE(testPreloadedPromotionKeepsRuntimeReplayGainSettings());
  RUN_RUNTIME_CASE(testGaplessBlockedReasonReportsCrossfadeAndDisabled());
  RUN_RUNTIME_CASE(testDecodedTimelineOverridesRoundedQueueDurations());
  RUN_RUNTIME_CASE(testAutoNextPrefersPreloadedPromoteWithoutReopen());
  RUN_RUNTIME_CASE(testContinuityPolicyConvertsMixedFormatsAndRejectsDsdPreload());
  RUN_RUNTIME_CASE(testPcmSampleRateSelection());
  RUN_RUNTIME_CASE(testPcmRateCapabilityChangePreservesPauseAndNegotiatedFacts());
  RUN_RUNTIME_CASE(testPcmRatePreloadUsesRequestsRatherThanNegotiatedRate());
  RUN_RUNTIME_CASE(testPcmGraphAndAllowedSetCommitTogether());
  RUN_RUNTIME_CASE(testHighPcmRequestsPreserveNegotiatedFormatAndPause());
  RUN_RUNTIME_CASE(testOriginalPolicyRejectsMixedFormatAndPolicySwitchRetainsPause());
  RUN_RUNTIME_CASE(testSingleFileCueSegmentsSeekPromoteGaplesslyAndRetainReplayGain());
  for (const bool paused : {false, true}) RUN_RUNTIME_CASE(testFailedSeekRestoresRenderState(paused));
  for (const bool paused : {false, true})
    for (const bool cue : {false, true})
      for (const double volume : {0.5, 1.0})
        RUN_RUNTIME_CASE(testSeekEndSurvivesSlowPreloadReset(paused, cue, volume));
  RUN_RUNTIME_CASE(testCueVirtualPregapRendersExactPcmSilenceAndMapsSeek());
  RUN_RUNTIME_CASE(testCueSameSourcePreloadPreservesFullVirtualPregapWithCrossfadeEnabled());
  RUN_RUNTIME_CASE(testCueNativeDsdSegmentUsesBitSampleFrameRate());
  RUN_RUNTIME_CASE(testCueDopPregapOutputsCanonicalCarrierAndResetsMarkerAfterSeek());
  return 0;
}
