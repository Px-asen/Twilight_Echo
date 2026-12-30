#include "AudioPipeline.h"
#include "AudioPipelineDsdUtils.h"
#include "AudioPipelineRenderUtils.h"
#include "PcmSampleRatePolicy.h"
#include "CrossfadePolicy.h"
#include "StreamBufferGate.h"
#include "DiagnosticLog.h"
#include "../dsp/ChannelRouter.h"
#include "../dsp/DsdDownrateProcessor.h"
#include "../decoder/DopPackerUtils.h"
#include "../decoder/SacdIsoProbe.h"
#include "../output/OutputBackendFactory.h"
#include "../output/bridge/BridgeCaptureBackend.h"
#include "../utils/JsonUtils.h"
#include "../automix-native/AutoMixAdapter.h"
#include "../automix-native/AutoMixJsonValidation.h"
#include "../automix-native/BridgeAutoMixPlan.h"
#include "../automix-native/am_hash.h"

#include <algorithm>
#include <bit>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdint>
#include <cstring>
#include <deque>
#include <sstream>
#include <iomanip>
#include <fstream>
#include <stdexcept>
#include <thread>
#include <utility>
#include <vector>

#if defined(__x86_64__) || defined(_M_X64)
#include <pmmintrin.h>
#include <xmmintrin.h>
#endif

namespace twilight::audio {

namespace {

// A writer is deliberately try-only: it never waits for a device callback.
// Readers that arrive during the short control commit render current-only.
// Seq-cst pairs the reader registration with the exclusive flag, preventing
// both sides from overlooking one another at the handoff boundary.
struct QueueTransitionRead {
  std::atomic<uint32_t>& readers;
  bool allowed;
  QueueTransitionRead(std::atomic<bool>& exclusive, std::atomic<uint32_t>& count)
      : readers(count), allowed(false) {
    readers.fetch_add(1);
    allowed = !exclusive.load();
    if (!allowed) readers.fetch_sub(1);
  }
  ~QueueTransitionRead() { if (allowed) readers.fetch_sub(1); }
};

struct QueueTransitionWrite {
  std::atomic<bool>& exclusive;
  bool acquired;
  QueueTransitionWrite(std::atomic<bool>& flag, std::atomic<uint32_t>& readers)
      : exclusive(flag), acquired(!exclusive.exchange(true)) {
    if (acquired && readers.load() != 0) {
      exclusive.store(false);
      acquired = false;
    }
  }
  ~QueueTransitionWrite() { if (acquired) exclusive.store(false); }
};

constexpr size_t kDecodeChunkFrames = 2048;
constexpr size_t kVisualizationFftResolution = 8192;
constexpr double kUnityVolumeEpsilon = 0.0001;
// Below this a gain stage is bit-transparent, so it is not "processing".
constexpr double kTransparentGainEpsilonDb = 0.0001;

uint64_t doubleBits(double value) noexcept {
  return std::bit_cast<uint64_t>(value);
}

double doubleFromBits(uint64_t bits) noexcept {
  return std::bit_cast<double>(bits);
}

uint32_t floatBits(float value) noexcept {
  return std::bit_cast<uint32_t>(value);
}

float floatFromBits(uint32_t bits) noexcept {
  return std::bit_cast<float>(bits);
}

uint64_t pointerBits(const void* value) noexcept {
  return static_cast<uint64_t>(reinterpret_cast<uintptr_t>(value));
}

template <typename T>
T* pointerFromBits(uint64_t bits) noexcept {
  return reinterpret_cast<T*>(static_cast<uintptr_t>(bits));
}

double loadAtomicDouble(
    const std::atomic<uint64_t>& bits,
    std::memory_order order = std::memory_order_seq_cst) noexcept {
  return doubleFromBits(bits.load(order));
}

void storeAtomicDouble(
    std::atomic<uint64_t>& bits,
    double value,
    std::memory_order order = std::memory_order_seq_cst) noexcept {
  bits.store(doubleBits(value), order);
}

UpmixConfig upmixConfigFromOutputConfig(const OutputConfig& config) noexcept {
  UpmixConfig upmix;
  upmix.centerGain = config.upmixCenterGain;
  upmix.lfeGain = config.upmixLfeGain;
  upmix.lfeLowpassHz = config.upmixLfeLowpassHz;
  upmix.surroundGain = config.upmixSurroundGain;
  upmix.sideGain = config.upmixSideGain;
  upmix.surroundDelayMs = config.upmixSurroundDelayMs;
  return upmix;
}

bool outputTopologyChanged(
    const std::string& backendId,
    const OutputConfig& previous,
    const OutputConfig& next) noexcept {
  if (backendId == "asio") return previous.preferredBufferSize != next.preferredBufferSize ||
      previous.asioOutputChannelStart != next.asioOutputChannelStart;
  if (backendId == "usb-direct") return previous.preferredBufferSize != next.preferredBufferSize;
  return backendId == "wasapi-exclusive" &&
         (previous.preferredBufferSize != next.preferredBufferSize ||
          previous.wasapiExclusivePushMode != next.wasapiExclusivePushMode);
}

AudioPipeline::BackendFactory& backendFactoryOverride() {
  static AudioPipeline::BackendFactory factory;
  return factory;
}

QueueItem makeManualItem(const std::string& source) {
  QueueItem item;
  item.id = source;
  item.source = source;
  item.title = source;
  return item;
}

AudioSampleFormat sampleFormatFromOutputLabel(const std::string& label, AudioSampleFormat fallback) {
  if (label == "int16" || label == "s16" || label == "S16_LE") return AudioSampleFormat::Int16Interleaved;
  if (label == "int24" || label == "s24_3le" || label == "S24_3LE") return AudioSampleFormat::Int24Interleaved;
  if (label == "int24-in32" || label == "s24_le" || label == "S24_LE") {
    return AudioSampleFormat::Int24In32Interleaved;
  }
  if (label == "int32" || label == "s32" || label == "S32_LE") return AudioSampleFormat::Int32Interleaved;
  if (label == "float32" || label == "FLOAT_LE") return AudioSampleFormat::Float32Interleaved;
  return fallback;
}

AudioFormat actualOutputPcmFormat(const AudioFormat& fallback, const OutputInfo& info) {
  AudioFormat format = fallback;
  if (info.actualSampleRate > 0) format.sampleRate = info.actualSampleRate;
  if (info.actualChannels > 0 && info.actualChannels != format.channelCount) {
    format.channelCount = info.actualChannels;
    format.channelMask = 0;
  }
  if (info.actualBitDepth > 0) {
    format.bitDepth = info.actualBitDepth;
  } else if (info.outputBitDepth > 0) {
    format.bitDepth = info.outputBitDepth;
  }
  format.sampleFormat = sampleFormatFromOutputLabel(info.actualOutputFormat, fallback.sampleFormat);
  return format;
}

AudioFormat actualOutputFormat(const AudioFormat& fallback, const OutputInfo& info) {
  AudioFormat format = actualOutputPcmFormat(fallback, info);
  if (isDsdSampleFormat(fallback.sampleFormat)) {
    format.bitDepth = 1;
    if (info.actualOutputFormat == "dsd-int8-msb1") {
      format.sampleFormat = AudioSampleFormat::DsdInt8Msb1;
    } else if (info.actualOutputFormat == "dsd-int8-ner8") {
      format.sampleFormat = AudioSampleFormat::DsdInt8Ner8;
    } else {
      format.sampleFormat = AudioSampleFormat::DsdInt8Lsb1;
    }
  }
  return format;
}

bool backendCanAttemptDop(const std::string& backendId) {
  return backendId == "asio" || backendId == "wasapi-exclusive" || backendId == "coreaudio-exclusive" ||
         backendId == "alsa" || backendId == "usb-direct" || backendId == "bridge-stream";
}

bool backendCanAttemptNativeDsd(const std::string& backendId) {
  return backendId == "asio" || backendId == "alsa" || backendId == "usb-direct" || backendId == "bridge-stream";
}

// The PCM router runs before the modulator. A backend must see the resulting
// channels as a typed stream, never try to mix the DSD bytes a second time.
OutputConfig dsdWireConfig(OutputConfig config) {
  config.routingMode = ChannelRoutingMode::Auto;
  return config;
}

bool backendCanTypedPassthrough(const std::string& backendId) {
  return backendId == "asio" || backendId == "wasapi-exclusive" || backendId == "coreaudio-exclusive" || backendId == "usb-direct";
}

bool formatCanTypedPassthrough(const AudioFormat& format) {
  return format.sampleRate > 0 && format.channelCount > 0 && audioFormatBytesPerFrame(format) > 0;
}

struct DspOutputStageRequest {
  int targetSampleRate = 0;
  DspResamplerQuality resamplerQuality = DspResamplerQuality::Native;
  DspResamplerPhase resamplerPhase = DspResamplerPhase::Linear;
  bool dsdPcmFallbackApplied = false;
};

DspOutputStageRequest outputStageRequestFromGraphJson(const std::string& json) {
  const std::string graph = json_utils::fieldObject(json, "graph");
  const std::string root = graph.empty() ? json : graph;
  const std::string outputStage = json_utils::fieldObject(root, "outputStage");
  DspOutputStageRequest request;
  if (!outputStage.empty()) {
    request.targetSampleRate = static_cast<int>(std::clamp(
        json_utils::fieldNumber(outputStage, "targetSampleRate").value_or(0.0), 0.0, static_cast<double>(kMaxPcmSampleRate)));
    const std::string quality = json_utils::fieldString(outputStage, "resamplerQuality").value_or("native");
    if (quality == "high") {
      request.resamplerQuality = DspResamplerQuality::High;
    } else if (quality == "ultra") {
      request.resamplerQuality = DspResamplerQuality::Ultra;
    } else if (quality == "soxrHq") {
      request.resamplerQuality = DspResamplerQuality::SoxrHq;
    } else if (quality == "soxrVhq") {
      request.resamplerQuality = DspResamplerQuality::SoxrVhq;
    } else if (quality.rfind("soxr", 0) == 0) {
      // Unknown soxr-family value: honor the quality intent with Ultra swr.
      request.resamplerQuality = DspResamplerQuality::Ultra;
    }
    const std::string phase = json_utils::fieldString(outputStage, "resamplerPhase").value_or("linear");
    if (phase == "minimum") {
      request.resamplerPhase = DspResamplerPhase::Minimum;
    } else if (phase == "linear-smooth" || phase == "linearSmooth") {
      request.resamplerPhase = DspResamplerPhase::LinearSmooth;
    } else if (phase == "minimum-smooth" || phase == "minimumSmooth") {
      request.resamplerPhase = DspResamplerPhase::MinimumSmooth;
    } else {
      request.resamplerPhase = DspResamplerPhase::Linear;
    }
  }
  request.dsdPcmFallbackApplied = json_utils::fieldBool(json, "dsdPcmFallbackApplied").value_or(false);
  return request;
}

bool outputUsesIntegerPcm(const AudioFormat& format) {
  return format.sampleFormat == AudioSampleFormat::Int16Interleaved ||
         format.sampleFormat == AudioSampleFormat::Int24Interleaved ||
         format.sampleFormat == AudioSampleFormat::Int24In32Interleaved ||
         format.sampleFormat == AudioSampleFormat::Int32Interleaved;
}

uint32_t nextDitherRandom(uint32_t& state) {
  state ^= state << 13U;
  state ^= state >> 17U;
  state ^= state << 5U;
  return state;
}

double ditherUniform(uint32_t& state) {
  return static_cast<double>(nextDitherRandom(state)) / static_cast<double>(UINT32_MAX);
}

void resetDitherState(
    std::array<uint32_t, 8>& random,
    std::array<float, 8>& previousNoise,
    std::array<float, 8>& error) {
  random = {{0x12345678U, 0x23456789U, 0x3456789aU, 0x456789abU,
             0x56789abcU, 0x6789abcdU, 0x789abcdeU, 0x89abcdefU}};
  previousNoise.fill(0.0f);
  error.fill(0.0f);
}

size_t applyOutputDither(
    float* samples,
    size_t frameCount,
    int channels,
    const AudioFormat& outputFormat,
    DspDitherMode mode,
    std::array<uint32_t, 8>& random,
    std::array<float, 8>& previousNoise,
    std::array<float, 8>& error) {
  if (!samples || frameCount == 0 || mode == DspDitherMode::Off || !outputUsesIntegerPcm(outputFormat)) return 0;
  size_t clips = 0;
  const int bitDepth = std::clamp(effectivePcmBitDepth(outputFormat), 2, 32);
  const double scale = std::ldexp(1.0, bitDepth - 1);
  const double lsb = 1.0 / scale;
  const int sampleStride = std::max(1, outputFormat.channelCount);
  const int activeChannels = std::clamp(channels, 1, 8);
  for (size_t frame = 0; frame < frameCount; ++frame) {
    for (int channel = 0; channel < activeChannels; ++channel) {
      const size_t channelIndex = static_cast<size_t>(channel);
      const size_t index = frame * static_cast<size_t>(sampleStride) + channelIndex;
      const double tpdf = (ditherUniform(random[channelIndex]) - ditherUniform(random[channelIndex])) * lsb;
      double noise = tpdf;
      if (mode == DspDitherMode::HighpassTpdf) {
        noise -= previousNoise[channelIndex];
        previousNoise[channelIndex] = static_cast<float>(tpdf);
      }
      double value = std::isfinite(samples[index]) ? static_cast<double>(samples[index]) : 0.0;
      if (mode == DspDitherMode::NoiseShaped) value += static_cast<double>(error[channelIndex]) * 0.85;
      value += noise;
      clips += std::abs(value) > 1.;
      value = std::clamp(value, -1.0, 1.0 - lsb);
      if (mode == DspDitherMode::NoiseShaped) {
        const double quantized = std::round(value * scale) / scale;
        error[channelIndex] = static_cast<float>(std::clamp(value - quantized, -2.0 * lsb, 2.0 * lsb));
      }
      samples[index] = static_cast<float>(value);
    }
  }
  return clips;
}

bool sampleFormatCanCarryDop(AudioSampleFormat format) {
  return format == AudioSampleFormat::Int24Interleaved || format == AudioSampleFormat::Int24In32Interleaved;
}

AudioSampleFormat nativeDsdSampleFormatForBitOrder(DsdBitOrder bitOrder) {
  return bitOrder == DsdBitOrder::MsbFirst ? AudioSampleFormat::DsdInt8Msb1 : AudioSampleFormat::DsdInt8Lsb1;
}

AudioFormat nativeDsdFormatForStream(const DsdStreamInfo& dsd) {
  AudioFormat format;
  format.sampleRate = dsd.dsdSampleRate;
  format.channelCount = dsd.channelCount;
  format.bitDepth = 1;
  format.sampleFormat = nativeDsdSampleFormatForBitOrder(dsd.bitOrder);
  return format;
}

bool formatCanCarryDop(const AudioFormat& format, int dsdRate, int sourceSampleRate, int channels) {
  const auto expected = dopCarrierFormatForDsd(dsdRate, sourceSampleRate, channels);
  return expected.has_value() && format.sampleRate == expected->sampleRate &&
         format.channelCount == expected->channelCount && effectivePcmBitDepth(format) == 24 &&
         sampleFormatCanCarryDop(format.sampleFormat);
}

bool nativeDsdRuntimeFactsMatchRequested(const NativeDsdRuntimeFacts& facts, const AudioFormat& requested) {
  return facts.explicitlyCapable &&
         (facts.state == NativeDsdRuntimeFactState::Candidate || facts.state == NativeDsdRuntimeFactState::Proven) &&
         facts.requestedDsdRate == requested.sampleRate && facts.actualDsdRate == requested.sampleRate &&
         facts.channelCount == requested.channelCount;
}

bool nativeDsdOutputMatchesRequested(
    const AudioFormat& outputFormat,
    const AudioFormat& requested,
    const NativeDsdRuntimeFacts& facts) {
  if (!isDsdSampleFormat(outputFormat.sampleFormat) || outputFormat.channelCount != requested.channelCount) {
    return false;
  }
  if (outputFormat.sampleRate == requested.sampleRate) return true;
  return nativeDsdRuntimeFactsMatchRequested(facts, requested);
}

/**
 * Whether an equalizer band changes the signal.
 *
 * A gain-shaped band at 0 dB is bit-transparent, so an enabled but flat
 * equalizer is not processing. Filter bands reshape the signal at any gain, so
 * for those the enable flag alone counts.
 */
bool eqBandAltersSignal(const DspEqBand& band) {
  if (!band.enabled) return false;
  switch (band.type) {
    case DspFilterType::Peak:
    case DspFilterType::LowShelf:
    case DspFilterType::HighShelf:
      return std::abs(band.gainDb) > kTransparentGainEpsilonDb;
    default:
      return true;
  }
}

/**
 * Whether one enabled graph node would actually change the samples.
 *
 * The identity settings mirror the legacy-flag rules below: a flat equalizer, a
 * ReplayGain stage switched off, a crossfeed at zero strength and a convolver
 * with no impulse response are all bit-transparent. A scene generated from the
 * renderer's module toggles enables the node as soon as the toggle is on, so
 * without this an untouched 10-band EQ still cost a DSD source its passthrough.
 * Unknown node types count as processing: silence is not the safe default when
 * the alternative is claiming bit-perfect output that isn't.
 */
bool graphNodeAltersSignal(const std::string& type, const std::string& params) {
  if (type == "meter") return false;
  if (type == "replayGain" || type == "replaygain") {
    return json_utils::fieldString(params, "mode").value_or("off") != "off";
  }
  if (type == "crossfeed") {
    return json_utils::fieldNumber(params, "strength").value_or(0.0) > 0.0;
  }
  if (type == "convolver") {
    return !json_utils::fieldString(params, "impulseResponsePath").value_or("").empty();
  }
  if (type == "equalizer") {
    if (std::abs(json_utils::fieldNumber(params, "preampDb").value_or(0.0)) > kTransparentGainEpsilonDb) {
      return true;
    }
    for (const std::string& band : json_utils::splitTopLevelObjects(json_utils::fieldArray(params, "bands"))) {
      if (!json_utils::fieldBool(band, "enabled").value_or(true)) continue;
      const std::string filter = json_utils::fieldString(band, "filterType").value_or("peak");
      if (filter == "peak" || filter == "lowShelf" || filter == "highShelf") {
        if (std::abs(json_utils::fieldNumber(band, "gain").value_or(0.0)) > kTransparentGainEpsilonDb) return true;
        continue;
      }
      return true;
    }
    return false;
  }
  return true;
}

/**
 * Whether an applied DSP graph state actually processes audio.
 *
 * An ApplyDspState payload carries two descriptions of the DSP: the graph that
 * runs, and the renderer's legacy module toggles. Only the graph runs. A scene
 * whose equalizer node is disabled still ships `eqEnabled: true`, so reading the
 * toggle sent every DSD source through a PCM conversion on behalf of a graph
 * that processes nothing - which is why DSD passthrough looked permanently
 * broken to anyone who had ever switched the EQ on. `meter` is a read-only
 * observation tap, and an enabled node left at its identity settings does not
 * count either - see graphNodeAltersSignal.
 *
 * Returns nullopt when the payload carries no graph at all, so config-only
 * callers keep deciding from the legacy flags.
 */
std::optional<bool> graphStateProcessingActive(const std::string& stateJson) {
  if (stateJson.empty()) return std::nullopt;
  const std::string graph = json_utils::fieldObject(stateJson, "graph");
  const std::string root = graph.empty() ? stateJson : graph;
  const std::string nodes = json_utils::fieldArray(root, "nodes");
  if (nodes.empty()) return std::nullopt;

  const std::string processing = json_utils::fieldObject(stateJson, "processing");
  if (!processing.empty() && !json_utils::fieldBool(processing, "dspEnabled").value_or(true)) {
    return false;
  }

  for (const std::string& node : json_utils::splitTopLevelObjects(nodes)) {
    if (!json_utils::fieldBool(node, "enabled").value_or(true)) continue;
    const std::string type = json_utils::fieldString(node, "type").value_or("");
    if (graphNodeAltersSignal(type, json_utils::fieldObject(node, "params"))) return true;
  }

  const std::string outputStage = json_utils::fieldObject(root, "outputStage");
  if (outputStage.empty()) return false;
  const std::string rateMode = json_utils::fieldString(outputStage, "targetSampleRateMode").value_or("device");
  return json_utils::fieldNumber(outputStage, "targetSampleRate").value_or(0.0) > 0.0 ||
         (rateMode != "device" && rateMode != "fixed") ||
         json_utils::fieldString(outputStage, "resamplerQuality").value_or("native") != "native" ||
         json_utils::fieldString(outputStage, "resamplerPhase").value_or("linear") != "linear" ||
         json_utils::fieldString(outputStage, "dither").value_or("off") != "off" ||
         (json_utils::fieldBool(outputStage, "headroomEnabled").value_or(false) &&
          std::abs(json_utils::fieldNumber(outputStage, "headroomGainDb").value_or(-3.0)) > kTransparentGainEpsilonDb);
}

bool dspConfigProcessingRequiresPcm(
    const DspConfig& dspConfig,
    const OutputConfig& outputConfig,
    double volume,
    double playbackRate = 1.0,
    std::optional<bool> graphProcessingActive = std::nullopt) {
  const bool eqAltersSignal =
      dspConfig.eqEnabled &&
      (std::abs(dspConfig.eqPreampDb) > kTransparentGainEpsilonDb ||
       std::any_of(dspConfig.eqBands.begin(), dspConfig.eqBands.end(), eqBandAltersSignal));
  // Each module is judged by what it would do, not by its enable flag: a flat
  // equalizer, a convolver with no impulse response and a crossfeed at zero
  // strength all leave the samples untouched, and treating them as processing
  // costs a DSD source its passthrough for nothing.
  const bool graphOrLegacyProcessing =
      dspConfig.replayGainMode != ReplayGainMode::Off || eqAltersSignal ||
      (dspConfig.convolverEnabled && !dspConfig.impulseResponsePath.empty()) ||
      (dspConfig.crossfeedEnabled && dspConfig.crossfeedStrength > 0.0) ||
      dspConfig.channelMatrixEnabled || dspConfig.channelStripEnabled ||
      dspConfig.bassManagementEnabled || dspConfig.gateEnabled || dspConfig.compressorEnabled ||
      dspConfig.dynamicEqEnabled || dspConfig.multibandCompressorEnabled || dspConfig.stereoFieldEnabled ||
      dspConfig.loudnessContourEnabled || dspConfig.truePeakLimiterEnabled ||
      (dspConfig.headroomEnabled && std::abs(dspConfig.headroomGainDb) > kTransparentGainEpsilonDb) ||
      dspConfig.outputTargetSampleRate > 0 || dspConfig.resamplerQuality != DspResamplerQuality::Native ||
      dspConfig.ditherMode != DspDitherMode::Off;
  // An applied graph outranks the legacy flags; see graphStateProcessingActive.
  const bool moduleProcessing = graphProcessingActive.value_or(dspConfig.enabled && graphOrLegacyProcessing);
  return moduleProcessing ||
         dspConfig.crossfadeSeconds > 0.0001 || outputConfig.routingMode != ChannelRoutingMode::Auto ||
         std::abs(volume - 1.0) > kUnityVolumeEpsilon ||
         std::abs(playbackRate - 1.0) > kUnityVolumeEpsilon;
}

bool dopRuntimeFactsRequirePcmFallback(const DopRuntimeFacts& facts) {
  return facts.state == DopRuntimeFactState::Candidate || facts.state == DopRuntimeFactState::Mismatch ||
         facts.state == DopRuntimeFactState::Unproven || facts.state == DopRuntimeFactState::Unsupported;
}

bool dopRuntimeFactsRejectBeforeStart(const DopRuntimeFacts& facts) {
  return facts.state == DopRuntimeFactState::Mismatch || facts.state == DopRuntimeFactState::Unproven ||
         facts.state == DopRuntimeFactState::Unsupported;
}

std::string dopPcmFallbackReason(const DopRuntimeFacts& facts) {
  const std::string base =
      facts.state == DopRuntimeFactState::Mismatch ? "DoP carrier mismatch" : "DoP backend could not prove passthrough";
  // The base prefix must stay first: dsdPcmFallbackReasonCode matches on it.
  // Appending the backend's own reason keeps shared-mixer or format-negotiation
  // detail visible instead of a generic unproven message.
  return facts.reason.empty() || facts.reason == base ? base : base + " (" + facts.reason + ")";
}

bool nativeDsdRuntimeFactsRequirePcmFallback(const NativeDsdRuntimeFacts& facts) {
  return facts.state == NativeDsdRuntimeFactState::Mismatch || facts.state == NativeDsdRuntimeFactState::Unproven ||
         facts.state == NativeDsdRuntimeFactState::Unsupported;
}

std::string nativeDsdPcmFallbackReason(const NativeDsdRuntimeFacts& facts) {
  return facts.reason.empty() ? "ASIO Native DSD could not prove raw DSD output" : facts.reason;
}

NativeDsdRuntimeFacts buildNativeDsdAttemptFacts(
    const AudioFormat& requestedFormat,
    NativeDsdRuntimeFacts facts,
    const std::string& error) {
  if (facts.requestedDsdRate <= 0) facts.requestedDsdRate = requestedFormat.sampleRate;
  if (facts.channelCount <= 0) facts.channelCount = requestedFormat.channelCount;
  if (!error.empty() &&
      (facts.reason.empty() || facts.reason == "No Native DSD stream was requested")) {
    facts.reason = error;
  }
  return facts;
}

int positionSampleRateForStream(const AudioStreamInfo& stream, const AudioFormat& outputFormat) {
  if (stream.isDsd && stream.dsdMode == DsdMode::Native && stream.decodedFormat.sampleRate > 0) {
    return stream.generatedDsdSampleRate > 0 ? stream.generatedDsdSampleRate : stream.decodedFormat.sampleRate;
  }
  return outputFormat.sampleRate;
}

std::string nativeDsdRuntimeStateToString(NativeDsdRuntimeFactState state) {
  switch (state) {
    case NativeDsdRuntimeFactState::Candidate:
      return "candidate";
    case NativeDsdRuntimeFactState::Unproven:
      return "unproven";
    case NativeDsdRuntimeFactState::Mismatch:
      return "mismatch";
    case NativeDsdRuntimeFactState::Proven:
      return "proven";
    case NativeDsdRuntimeFactState::Unsupported:
    default:
      return "unsupported";
  }
}

void applyNativeDsdRuntimeFacts(OutputInfo* info, const NativeDsdRuntimeFacts& facts) {
  if (!info) return;
  info->nativeDsdRuntimeState = nativeDsdRuntimeStateToString(facts.state);
  info->nativeDsdRequestedRate = facts.requestedDsdRate;
  info->nativeDsdActualRate = facts.actualDsdRate;
  info->nativeDsdChannels = facts.channelCount;
  info->nativeDsdExplicitlyCapable = facts.explicitlyCapable;
  info->nativeDsdAdvertisedSampleRates = facts.advertisedSampleRates;
  info->nativeDsdRuntimeReason = facts.reason;
}

void typedPcmToFloat(const PcmBlock& block, float* output, size_t frames) {
  render::typedPcmToFloatWithTailSilence(block, output, frames);
}

uint8_t nativeDsdIdleByte(AudioSampleFormat format) {
  return render::convertDsdByte(0x69, DsdBitOrder::LsbFirst, format);
}

void fillNativeDsdIdle(PcmBlock& block, size_t startFrame) {
  if (!block.data || startFrame >= block.frames || !isDsdSampleFormat(block.format.sampleFormat)) return;
  const size_t bytesPerFrame = audioFormatBytesPerFrame(block.format);
  if (bytesPerFrame == 0) return;
  const size_t offset = startFrame * bytesPerFrame;
  if (offset >= block.byteSize) return;
  std::memset(block.data + offset, nativeDsdIdleByte(block.format.sampleFormat), block.byteSize - offset);
}

void finalizeDopCarrier(PcmBlock& block, size_t renderedFrames, uint64_t* markerIndex) {
  if (!block.data || !markerIndex || !isDopCarrierFormat(block.format)) return;
  const size_t channels = static_cast<size_t>(std::max(1, block.format.channelCount));
  const size_t bytesPerSample = audioSampleFormatBytes(block.format.sampleFormat);
  const size_t bytesPerFrame = audioFormatBytesPerFrame(block.format);
  if (bytesPerSample == 0 || bytesPerFrame == 0) return;

  // DSD idle is the 0x69 alternating pattern; a DoP payload carries it MSB-first,
  // which is 0x96. Both payload bytes are identical so byte order is moot here,
  // but the value has to match the packer's MSB-first convention or a strict DAC
  // sees a payload it did not expect where it expects silence.
  constexpr uint8_t kDopIdlePayloadByte = 0x96;
  const size_t boundedRendered = std::min(renderedFrames, block.frames);
  for (size_t frame = 0; frame < block.frames; ++frame) {
    const uint8_t marker = dop::dopMarkerForFrame(static_cast<size_t>(*markerIndex + frame));
    for (size_t channel = 0; channel < channels; ++channel) {
      uint8_t* sample = block.data + frame * bytesPerFrame + channel * bytesPerSample;
      if (frame >= boundedRendered) {
        if (block.format.sampleFormat == AudioSampleFormat::Int24In32Interleaved) {
          sample[0] = 0x00;
          sample[1] = kDopIdlePayloadByte;
          sample[2] = kDopIdlePayloadByte;
        } else {
          sample[0] = kDopIdlePayloadByte;
          sample[1] = kDopIdlePayloadByte;
        }
      }
      sample[bytesPerSample - 1] = marker;
    }
  }
  *markerIndex += block.frames;
}

void fillDsdTransportIdle(PcmBlock& block, uint64_t* dopMarkerIndex) {
  if (isDopCarrierFormat(block.format)) {
    finalizeDopCarrier(block, 0, dopMarkerIndex);
  } else if (isDsdSampleFormat(block.format.sampleFormat)) {
    fillNativeDsdIdle(block, 0);
  } else if (block.data && block.byteSize > 0) {
    std::memset(block.data, 0, block.byteSize);
  }
}

size_t dsdBytesToInterleaved(
    const uint8_t* dsdBytes,
    size_t byteCount,
    const DsdStreamInfo& info,
    AudioSampleFormat targetFormat,
    std::vector<uint8_t>* output) {
  return render::dsdBytesToInterleavedResizeOnly(dsdBytes, byteCount, info, targetFormat, output);
}

uint64_t dsdRenderedFrameUnits(size_t byteFrames, const AudioFormat& format) {
  return static_cast<uint64_t>(byteFrames) * (isDsdSampleFormat(format.sampleFormat) ? 8U : 1U);
}

#if defined(__x86_64__) || defined(_M_X64)
void enableDenormalFlushToZero() noexcept {
  // IIR tails (EQ/crossfeed/bass management) and convolution tails decay into
  // denormals after silence; on many x86 CPUs those ops run 1-2 orders of
  // magnitude slower and blow the render budget exactly when playback resumes
  // from quiet. MXCSR is per-thread and both setters are register writes.
  _MM_SET_FLUSH_ZERO_MODE(_MM_FLUSH_ZERO_ON);
  _MM_SET_DENORMALS_ZERO_MODE(_MM_DENORMALS_ZERO_ON);
}
#else
void enableDenormalFlushToZero() noexcept {}
#endif

DsdBitOrder dsdBitOrderFromInfo(const DsdStreamInfo& info) {
  return info.bitOrder;
}

DsdPacking dsdPackingFromInfo(const DsdStreamInfo& info) {
  return info.packing;
}

void applyQueueReplayGainTags(const QueueItem& item, ReplayGainInfo& replayGain) {
  // Host-injected tags overlay decode-time metadata (library cold start).
  // Loudnorm still only uses measuredIntegratedLufs / measuredTruePeakDb.
  if (item.replayGainTrackGainDb) replayGain.trackGainDb = item.replayGainTrackGainDb;
  if (item.replayGainAlbumGainDb) replayGain.albumGainDb = item.replayGainAlbumGainDb;
  if (item.r128TrackGainDb) replayGain.r128TrackGainDb = item.r128TrackGainDb;
  if (item.r128AlbumGainDb) replayGain.r128AlbumGainDb = item.r128AlbumGainDb;
  if (item.measuredIntegratedLufs) {
    replayGain.measuredIntegratedLufs = item.measuredIntegratedLufs;
  }
  if (item.measuredTruePeakDb) {
    replayGain.measuredTruePeakDb = item.measuredTruePeakDb;
  }
}

AudioStreamInfo streamInfoFromDsd(const QueueItem& item, const DsdStreamInfo& dsd, DsdMode mode) {
  AudioStreamInfo stream;
  stream.source = item.source;
  stream.codec = "dsd";
  stream.durationSeconds = item.durationSeconds > 0.0 ? item.durationSeconds : dsd.durationSeconds;
  stream.sourceFormat.sampleRate = dsd.dsdSampleRate;
  stream.sourceFormat.channelCount = dsd.channelCount;
  stream.sourceFormat.bitDepth = 1;
  stream.sourceFormat.sampleFormat = AudioSampleFormat::Float32Interleaved;
  stream.decodedFormat = stream.sourceFormat;
  stream.sourceLossless = true;
  stream.isDsd = true;
  stream.dsdMode = mode;
  stream.dsdRate = dsd.dsdRate;
  applyQueueReplayGainTags(item, stream.replayGain);
  return stream;
}

bool dsdOutputModePrefersPcm(DsdOutputMode mode) {
  return mode == DsdOutputMode::Pcm;
}

bool dsdOutputModeRequestsNative(DsdOutputMode mode) {
  return mode == DsdOutputMode::Auto || mode == DsdOutputMode::Native;
}

bool dsdOutputModeRequestsDop(DsdOutputMode mode) {
  return mode == DsdOutputMode::Auto || mode == DsdOutputMode::Dop || mode == DsdOutputMode::Native;
}

const char* dsdRatePolicyName(DsdRatePolicy policy) {
  switch (policy) {
    case DsdRatePolicy::Exact:
      return "exact";
    case DsdRatePolicy::Downrate:
      return "downrate";
    case DsdRatePolicy::PcmFallback:
    default:
      return "pcm-fallback";
  }
}

std::vector<int> dsdRateCandidates(int sourceRate, DsdRatePolicy policy) {
  std::vector<int> rates;
  if (sourceRate > 0) rates.push_back(sourceRate);
  if (policy != DsdRatePolicy::Downrate) return rates;
  for (int rate = sourceRate / 2; rate >= 64; rate /= 2) {
    rates.push_back(rate);
    if (rate == 64) break;
  }
  return rates;
}

AudioFormat pcmFallbackRequestFormat(
    const AudioStreamInfo& stream,
    const std::optional<DsdStreamInfo>& dsdProbe) {
  AudioFormat requested = stream.decodedFormat;
  requested.channelCount =
      stream.sourceFormat.channelCount > 0 ? stream.sourceFormat.channelCount : std::max(1, requested.channelCount);
  requested.bitDepth = 32;
  requested.sampleFormat = AudioSampleFormat::Float32Interleaved;

  const auto assignRate = [&](int sampleRate) {
    if (sampleRate > 0) requested.sampleRate = sampleRate;
  };

  if (dsdProbe.has_value()) {
    assignRate(dsdProbe->dsdSampleRate / 16);
  } else if (stream.dsdRate > 0 && stream.sourceFormat.sampleRate > 0) {
    assignRate(stream.sourceFormat.sampleRate / 16);
  }

  if (requested.sampleRate <= 0) requested.sampleRate = stream.sourceFormat.sampleRate;
  if (requested.sampleRate <= 0) requested.sampleRate = 176400;
  return requested;
}

}  // namespace

size_t visualizationFftResolutionForConfig(size_t configuredFftResolution) {
  if (configuredFftResolution == 0) return kVisualizationFftResolution;
  return std::max(configuredFftResolution, kVisualizationFftResolution);
}

namespace {
uint64_t nextRoutingSourceToken() {
  static std::atomic<uint64_t> sequence{0};
  return sequence.fetch_add(1, std::memory_order_relaxed) + 1;
}
}

struct AudioPipeline::DecodeStream {
  enum class Mode {
    Pcm,
    Dop,
    NativeDsd
  };

  QueueItem item;
  std::atomic<uint64_t> routingSourceToken{0};
  AudioStreamInfo stream;
  AudioFormat decodeFormat;
  DspResamplerQuality actualResamplerQuality = DspResamplerQuality::Native;
  DspResamplerPhase actualResamplerPhase = DspResamplerPhase::Linear;
  // Decode-thread reconnects publish one coherent observation for status readers.
  std::atomic<uint32_t> resamplerObservation{0};
  std::unique_ptr<FFmpegDecoder> decoder;
  std::shared_ptr<const SeekableInputFactory> inputFactory;
  std::unique_ptr<DsdReader> dsdReader;
  // DSD-preserving DST decoder provider, injected into dsdReader so SACD ISO
  // DST-compressed tracks are playable through the DoP / native-DSD pipeline.
  std::unique_ptr<SacdDstDecoderProvider> dstProvider = createDefaultSacdDstDecoderProvider();
  DopPacker dopPacker;
  DsdDownrateProcessor dsdDownrateProcessor;
  bool dsdDownrateActive = false;
  bool precisePcmSeek = false;
  std::atomic<bool> sourceTimelineExact{false};
  std::optional<uint64_t> exactLogicalStart;
  ta_am_source_stamp sourceStamp{};
  bool sourceStampKnown = false;
  AutoMixSource sourceIdentity;
  bool sourceUnchanged() const {
    ta_am_source_stamp observed{};
    return sourceStampKnown && sourceIdentity.snapshot(&observed) &&
        ta_am_source_stamp_equal(&sourceStamp, &observed);
  }
  int targetDsdRate = 0;
  int actualDsdSampleRate = 0;
  AudioBuffer buffer;
  StreamBufferGate bufferGate;
  std::vector<uint8_t> floatReadScratch;
  std::atomic<bool> running{false};
  // Independent from running: open/probe happens before the worker starts.
  // The context remains alive until stop() has joined all decoder IO.
  std::atomic<bool> stopRequested{false};
  const ta_am_cancel* externalCancel = nullptr;
  // 0 idle, 1 reading, 2 writing PCM, 3 exited, 4 reconnecting.
  std::atomic<uint32_t> decodeStage{0};
  std::atomic<uint64_t> producedFrames{0};
  std::atomic<uint64_t> lastProgressMs{0};
  std::atomic<bool> eof{false};
  std::atomic<uint64_t> crossfadeConsumedFrames{0};
  std::thread decodeThread;
  Mode mode = Mode::Pcm;
  bool typedPassthrough = false;
  // Only touched by the control thread before start and by the decode thread while running.
  std::optional<uint64_t> remainingSegmentFrames;
  uint64_t remainingVirtualPregapFrames = 0;
  // Decode-worker cursor, including queued PCM. Never restart at the render
  // cursor: that would duplicate the samples already held in the ring.
  uint64_t nextSourceFrame = 0;
  uint32_t recoveryAttempts = 0;
  uint64_t healthyFramesSinceReconnect = 0;
  bool decoderNeedsReopen = false;
  std::atomic<bool> readFailed{false};
  // The callback counts zero input already sent after true EOF. It does not
  // advance the source cursor; seek resets it after retiring the decoder work.
  std::atomic<uint64_t> dspTailFramesRendered{0};
  std::atomic<bool> failureReported{false};
  std::mutex readErrorMutex;
  std::string readError;

  ~DecodeStream() {
    stop();
  }

  bool openSource(const QueueItem& queueItem, std::string* error, const ta_am_cancel* cancel = nullptr) {
    stop();
    stopRequested.store(false, std::memory_order_release);
    dspTailFramesRendered.store(0, std::memory_order_relaxed);
    externalCancel = cancel;
    dsdReader.reset();
    item = queueItem;
    routingSourceToken.store(nextRoutingSourceToken(), std::memory_order_release);
    mode = Mode::Pcm;
    decoder = std::make_unique<FFmpegDecoder>();
    struct IdentityObservation { AutoMixSource source; ta_am_source_stamp before{}; bool known = false; };
    auto identity = std::make_shared<IdentityObservation>();
    identity->source = AutoMixSource(item.source);
    identity->known = identity->source.snapshot(&identity->before);
    if (inputFactory) decoder->setInputFactory(std::make_shared<const SeekableInputFactory>(
        [factory = inputFactory, identity](const std::string& source) {
          auto input = (*factory)(source);
          if (input) {
            identity->source = AutoMixSource(source, input);
            identity->known = identity->source.snapshot(&identity->before);
          }
          return input;
        }));
    decoder->setInterrupt([](void* p) -> int {
      const auto* stream = static_cast<const DecodeStream*>(p);
      return stream->stopRequested.load(std::memory_order_acquire) ||
          ta_am_cancelled(stream->externalCancel);
    }, this);
    if (!decoder->open(item.source, error)) {
      decoder.reset();
      return false;
    }
    stream = decoder->streamInfo();
    sourceIdentity = identity->source;
    ta_am_source_stamp after{};
    sourceStampKnown = identity->known && sourceIdentity.snapshot(&after) &&
        ta_am_source_stamp_equal(&identity->before, &after);
    decoder->setInputFactory(inputFactory);
    sourceStamp = after;
    // Local CUE segments share an absolute output-frame grid with prepared
    // lanes. A packet-boundary seek can start early and shift every later
    // logical position, even when its timestamp is labelled as the cue start.
    precisePcmSeek = sourceStampKnown && hasCueRange();
    stream.source = item.source;
    if (hasCueRange()) {
      stream.durationSeconds = cueLogicalDurationSeconds();
    } else if ((!std::isfinite(stream.durationSeconds) || stream.durationSeconds <= 0.0) &&
               item.durationSeconds > 0.0) {
      stream.durationSeconds = item.durationSeconds;
    }
    // Host-injected library RG/R128 and loudnorm measurement overlay decode-time tags.
    applyQueueReplayGainTags(item, stream.replayGain);
    return true;
  }

  void setResamplerQuality(DspResamplerQuality quality) {
    actualResamplerQuality = quality;
    if (!decoder) return;
    switch (quality) {
      case DspResamplerQuality::SoxrVhq:
        decoder->setResamplerQuality(FFmpegDecoder::ResamplerQuality::SoxrVhq);
        break;
      case DspResamplerQuality::SoxrHq:
        decoder->setResamplerQuality(FFmpegDecoder::ResamplerQuality::SoxrHq);
        break;
      case DspResamplerQuality::Ultra:
        decoder->setResamplerQuality(FFmpegDecoder::ResamplerQuality::Ultra);
        break;
      case DspResamplerQuality::High:
        decoder->setResamplerQuality(FFmpegDecoder::ResamplerQuality::High);
        break;
      case DspResamplerQuality::Native:
      default:
        decoder->setResamplerQuality(FFmpegDecoder::ResamplerQuality::Native);
        break;
    }
  }

  void setResamplerPhase(DspResamplerPhase phase) {
    actualResamplerPhase = phase;
    if (!decoder) return;
    switch (phase) {
      case DspResamplerPhase::Minimum:
        decoder->setResamplerPhase(FFmpegDecoder::ResamplerPhase::Minimum);
        break;
      case DspResamplerPhase::LinearSmooth:
        decoder->setResamplerPhase(FFmpegDecoder::ResamplerPhase::LinearSmooth);
        break;
      case DspResamplerPhase::MinimumSmooth:
        decoder->setResamplerPhase(FFmpegDecoder::ResamplerPhase::MinimumSmooth);
        break;
      case DspResamplerPhase::Linear:
      default:
        decoder->setResamplerPhase(FFmpegDecoder::ResamplerPhase::Linear);
        break;
    }
  }

  void publishResamplerObservation() {
    resamplerObservation.store(
        static_cast<uint32_t>(decoder->resamplerEngine()) |
        (static_cast<uint32_t>(decoder->effectiveResamplerQuality()) << 4) |
        (static_cast<uint32_t>(decoder->effectiveResamplerPhase()) << 12) |
        (decoder->effectiveResamplerPhase() != decoder->resamplerPhase() ? 0x200u : 0u) |
        (((actualResamplerQuality == DspResamplerQuality::SoxrHq ||
           actualResamplerQuality == DspResamplerQuality::SoxrVhq) &&
          decoder->effectiveResamplerQuality() == FFmpegDecoder::ResamplerQuality::Ultra) ? 0x100u : 0u),
        std::memory_order_release);
  }

  bool openDsdSource(const QueueItem& queueItem, std::string* error) {
    stop();
    decoder.reset();
    item = queueItem;
    mode = Mode::Dop;
    dsdReader = std::make_unique<DsdReader>();
    dsdReader->setInputFactory(inputFactory);
    dsdReader->setDstDecoderProvider(dstProvider.get());
    if (!dsdReader->open(item.source, error)) {
      dsdReader.reset();
      return false;
    }
    stream = streamInfoFromDsd(item, dsdReader->streamInfo(), DsdMode::Dop);
    decoderNeedsReopen = false;
    if (hasCueRange()) stream.durationSeconds = cueLogicalDurationSeconds();
    return true;
  }

  bool openNativeDsdSource(const QueueItem& queueItem, std::string* error) {
    stop();
    decoder.reset();
    item = queueItem;
    mode = Mode::NativeDsd;
    dsdReader = std::make_unique<DsdReader>();
    dsdReader->setInputFactory(inputFactory);
    dsdReader->setDstDecoderProvider(dstProvider.get());
    if (!dsdReader->open(item.source, error)) {
      dsdReader.reset();
      return false;
    }
    stream = streamInfoFromDsd(item, dsdReader->streamInfo(), DsdMode::Native);
    decoderNeedsReopen = false;
    if (hasCueRange()) stream.durationSeconds = cueLogicalDurationSeconds();
    return true;
  }

  void setTargetDsdRate(int rate) {
    targetDsdRate = rate;
  }

  int actualDsdRate() const {
    return targetDsdRate > 0 ? targetDsdRate : stream.dsdRate;
  }

  bool configure(
      const AudioFormat& outputFormat,
      double startTimeSeconds,
      std::string* error,
      bool useTypedPassthrough = false) {
    if (mode == Mode::Dop) return configureDop(outputFormat, startTimeSeconds, error);
    if (mode == Mode::NativeDsd) return configureNativeDsd(outputFormat, startTimeSeconds, error);
    return configurePcm(outputFormat, startTimeSeconds, error, useTypedPassthrough);
  }

  bool configurePcm(
      const AudioFormat& outputFormat,
      double startTimeSeconds,
      std::string* error,
      bool useTypedPassthrough) {
    if (!decoder) {
      if (error) *error = "解码器尚未打开";
      return false;
    }

    decodeFormat = outputFormat;
    typedPassthrough = useTypedPassthrough;
    if (!typedPassthrough) {
      decodeFormat.bitDepth = 32;
      decodeFormat.sampleFormat = AudioSampleFormat::Float32Interleaved;
    }
    if (!decoder->setOutputFormat(decodeFormat, error)) return false;
    publishResamplerObservation();
    decodeFormat = decoder->outputFormat();
    stream.decodedFormat = decodeFormat;
    const double logicalStart = clampLogicalSegmentPosition(startTimeSeconds);
    const double sourceStart = sourcePositionForLogicalPosition(logicalStart);
    nextSourceFrame = static_cast<uint64_t>(std::llround(sourceStart * decodeFormat.sampleRate));
    recoveryAttempts = 0;
    healthyFramesSinceReconnect = 0;
    decoderNeedsReopen = false;
    readFailed = false;
    failureReported = false;
    if (exactLogicalStart) {
      const uint64_t sourceFrame = *exactLogicalStart + static_cast<uint64_t>(
          std::llround(item.cueStartSeconds.value_or(0) * decodeFormat.sampleRate));
      nextSourceFrame = sourceFrame;
      if (!decoder->seekOutputFrame(sourceFrame, error)) return false;
    } else if (sourceStart > 0.0 && !(precisePcmSeek
        ? decoder->seekOutputFrame(preciseSourceFrame(sourceStart), error)
        : decoder->seek(sourceStart, error))) return false;
    sourceTimelineExact = exactLogicalStart.has_value() || sourceStart == 0 || precisePcmSeek;

    if (hasCueRange()) {
      remainingSegmentFrames = remainingFramesForSourcePosition(sourceStart);
      if (exactLogicalStart) {
        const uint64_t end = static_cast<uint64_t>(std::llround(cueLogicalDurationSeconds() * decodeFormat.sampleRate));
        remainingSegmentFrames = end > *exactLogicalStart ? end - *exactLogicalStart : 0;
      }
      remainingVirtualPregapFrames = virtualPregapFramesForLogicalPosition(logicalStart);
    } else {
      remainingSegmentFrames.reset();
      remainingVirtualPregapFrames = 0;
    }

    eof = remainingVirtualPregapFrames == 0 && remainingSegmentFrames && *remainingSegmentFrames == 0;
    const bool network = isRemoteRecording() || item.source.rfind("provider://", 0) == 0 ||
        item.source.rfind("desktop-stream:", 0) == 0;
    constexpr size_t networkPcmBudgetBytes = 16 * 1024 * 1024;
    const size_t memoryBound = std::max<size_t>(8192,
        networkPcmBudgetBytes / std::max<size_t>(1, audioFormatBytesPerFrame(decodeFormat)));
    const size_t capacity = network
        ? std::min(memoryBound, static_cast<size_t>(std::max(1, decodeFormat.sampleRate)) *
            (decodeFormat.sampleRate <= 96000 ? 8 : 4))
        : adaptiveDecodeBufferFrames(decodeFormat.sampleRate);
    bufferGate.configure(decodeFormat.sampleRate, network, capacity);
    buffer.reset(decodeFormat, capacity);
    return true;
  }

  static size_t adaptiveDecodeBufferFrames(int sampleRate) {
    if (sampleRate <= 96000) return static_cast<size_t>(std::max(sampleRate * 2, 8192));
    if (sampleRate <= 384000) return static_cast<size_t>(std::max(sampleRate, 8192));
    return static_cast<size_t>(std::max(sampleRate / 2, 8192));
  }

  bool configureDop(const AudioFormat& outputFormat, double startTimeSeconds, std::string* error) {
    if (!dsdReader) {
      if (error) *error = "DSD reader is not open";
      return false;
    }
    const DsdStreamInfo& dsd = dsdReader->streamInfo();
    const int wireDsdRate = targetDsdRate > 0 ? targetDsdRate : dsd.dsdRate;
    const int baseRate = dsd.dsdRate > 0 ? dsd.dsdSampleRate / dsd.dsdRate : 0;
    const int wireSampleRate = baseRate * wireDsdRate;
    if (!formatCanCarryDop(outputFormat, wireDsdRate, wireSampleRate, dsd.channelCount)) {
      if (error) *error = "DoP carrier format mismatch";
      return false;
    }

    dsdDownrateActive = wireDsdRate < dsd.dsdRate;
    if (dsdDownrateActive) {
      DsdDownrateConfig downrateConfig;
      downrateConfig.sourceSampleRate = dsd.dsdSampleRate;
      downrateConfig.targetSampleRate = wireSampleRate;
      downrateConfig.channelCount = dsd.channelCount;
      downrateConfig.inputBitOrder = DsdBitOrder::MsbFirst;
      downrateConfig.outputBitOrder = DsdBitOrder::MsbFirst;
      if (!dsdDownrateProcessor.configure(downrateConfig, error)) return false;
    }
    actualDsdSampleRate = wireSampleRate;

    DopPackerConfig config;
    config.channelCount = dsd.channelCount;
    config.dsdRate = wireDsdRate;
    config.sourceSampleRate = wireSampleRate;
    config.bitOrder = dsdDownrateActive ? DsdBitOrder::MsbFirst : dsdBitOrderFromInfo(dsd);
    config.packing = dsdDownrateActive ? DsdPacking::DffInterleaved : dsdPackingFromInfo(dsd);
    config.outputFormat = outputFormat.sampleFormat;
    if (!dopPacker.configure(config, error)) return false;
    const double logicalStart = clampLogicalSegmentPosition(startTimeSeconds);
    const double sourceStart = sourcePositionForLogicalPosition(logicalStart);
    if (sourceStart > 0.0 && !dsdReader->seek(sourceStart, error)) return false;

    decodeFormat = dopPacker.carrierFormat();
    stream.decodedFormat = decodeFormat;
    stream.dsdMode = DsdMode::Dop;
    typedPassthrough = true;
    if (hasCueRange()) {
      remainingSegmentFrames = remainingFramesForSourcePosition(sourceStart);
      remainingVirtualPregapFrames = virtualPregapFramesForLogicalPosition(logicalStart);
    } else {
      remainingSegmentFrames.reset();
      remainingVirtualPregapFrames = 0;
    }
    eof = remainingVirtualPregapFrames == 0 && remainingSegmentFrames && *remainingSegmentFrames == 0;
    // DoP is a raw 24-bit carrier. Preserve marker and payload bytes end-to-end;
    // any Float32 conversion, volume, DSP, dither, or requantization can make the DAC lose lock.
    bufferGate.configure(decodeFormat.sampleRate, false);
    buffer.reset(decodeFormat, adaptiveDecodeBufferFrames(decodeFormat.sampleRate));
    return true;
  }

  bool configureNativeDsd(const AudioFormat& outputFormat, double startTimeSeconds, std::string* error) {
    if (!dsdReader) {
      if (error) *error = "DSD reader is not open";
      return false;
    }
    const DsdStreamInfo& dsd = dsdReader->streamInfo();
    const int wireDsdRate = targetDsdRate > 0 ? targetDsdRate : dsd.dsdRate;
    const int baseRate = dsd.dsdRate > 0 ? dsd.dsdSampleRate / dsd.dsdRate : 0;
    const int wireSampleRate = baseRate * wireDsdRate;
    if (!isDsdSampleFormat(outputFormat.sampleFormat) || outputFormat.channelCount != dsd.channelCount ||
        (outputFormat.sampleRate != wireSampleRate && outputFormat.sampleRate * 8 != wireSampleRate)) {
      if (error) *error = "Native DSD output format mismatch";
      return false;
    }
    dsdDownrateActive = wireDsdRate < dsd.dsdRate;
    if (dsdDownrateActive) {
      DsdDownrateConfig downrateConfig;
      downrateConfig.sourceSampleRate = dsd.dsdSampleRate;
      downrateConfig.targetSampleRate = wireSampleRate;
      downrateConfig.channelCount = dsd.channelCount;
      downrateConfig.inputBitOrder = DsdBitOrder::MsbFirst;
      downrateConfig.outputBitOrder = outputFormat.sampleFormat == AudioSampleFormat::DsdInt8Lsb1 ||
                                              outputFormat.sampleFormat == AudioSampleFormat::DsdInt8Ner8
                                          ? DsdBitOrder::LsbFirst
                                          : DsdBitOrder::MsbFirst;
      if (!dsdDownrateProcessor.configure(downrateConfig, error)) return false;
    }
    actualDsdSampleRate = wireSampleRate;
    const double logicalStart = clampLogicalSegmentPosition(startTimeSeconds);
    const double sourceStart = sourcePositionForLogicalPosition(logicalStart);
    if (sourceStart > 0.0 && !dsdReader->seek(sourceStart, error)) return false;
    decodeFormat = outputFormat;
    stream.decodedFormat = outputFormat;
    stream.decodedFormat.sampleRate = wireSampleRate;
    stream.dsdMode = DsdMode::Native;
    typedPassthrough = true;
    if (hasCueRange()) {
      remainingSegmentFrames = remainingFramesForSourcePosition(sourceStart);
      remainingVirtualPregapFrames = virtualPregapFramesForLogicalPosition(logicalStart);
    } else {
      remainingSegmentFrames.reset();
      remainingVirtualPregapFrames = 0;
    }
    eof = remainingVirtualPregapFrames == 0 && remainingSegmentFrames && *remainingSegmentFrames == 0;
    bufferGate.configure(decodeFormat.sampleRate, false);
    buffer.reset(decodeFormat, static_cast<size_t>(std::max(dsd.dsdSampleRate / 8, 8192)));
    return true;
  }

  void start() {
    if ((!decoder && !dsdReader) || running.load() || eof.load()) return;
    stopRequested.store(false, std::memory_order_release);
    running = true;
    decodeThread = std::thread([this] {
      decodeStage.store(1, std::memory_order_release);
      decodeLoop();
      decodeStage.store(3, std::memory_order_release);
    });
  }

  void requestStop(const char* reason = "transport_stop") {
    const bool alreadyStopped = stopRequested.exchange(true, std::memory_order_acq_rel);
    running = false;
    buffer.notifyAll();
    const auto token = routingSourceToken.load(std::memory_order_acquire);
    if (!alreadyStopped && token != 0) {
      DiagnosticLog::instance().append(DiagLevel::Info, "decode_stop_requested", reason,
          "{\"streamToken\":" + std::to_string(token) +
          ",\"reason\":\"" + std::string(reason) + "\",\"stage\":" + std::to_string(decodeStage.load()) +
          ",\"eof\":" + (eof.load() ? "true" : "false") + "}");
    }
  }

  void stop() {
    requestStop();
    // This path is control/reaper-only. No host/JNI call runs on the render thread.
    const bool cancelledInput = decoder ? decoder->cancelInput() : dsdReader && dsdReader->cancelInput();
    if (decodeThread.joinable()) decodeThread.join();
    if (cancelledInput) decoderNeedsReopen = true;
  }

  bool seek(double seconds, std::string* error) {
    if (!decoder && !dsdReader) return false;
    const bool priorTimelineExact = sourceTimelineExact.exchange(false, std::memory_order_acq_rel);
    stop();
    dspTailFramesRendered.store(0, std::memory_order_relaxed);
    // A transport seek resumes the same decoder, unlike retirement.
    stopRequested.store(false, std::memory_order_release);
    const double logicalSeconds = clampLogicalSegmentPosition(seconds);
    const double sourceSeconds = sourcePositionForLogicalPosition(logicalSeconds);
    if (mode == Mode::Pcm && decoderNeedsReopen) {
      const bool opened = decoder->open(item.source, error);
      if (opened) {
        setResamplerQuality(actualResamplerQuality);
        setResamplerPhase(actualResamplerPhase);
      }
      if (!opened || !decoder->setOutputFormat(decodeFormat, error)) {
        markReadFailure(error ? *error : "Unable to reopen audio source for seek");
        return false;
      }
      decoderNeedsReopen = false;
    }
    if (mode != Mode::Pcm && decoderNeedsReopen) {
      if (!dsdReader->open(item.source, error)) {
        markReadFailure(error ? *error : "Unable to reopen DSD source for seek");
        return false;
      }
      decoderNeedsReopen = false;
    }
    const bool ok = (mode == Mode::Dop || mode == Mode::NativeDsd)
                        ? dsdReader->seek(sourceSeconds, error)
                        : precisePcmSeek
                            ? decoder->seekOutputFrame(preciseSourceFrame(sourceSeconds), error)
                            : decoder->seek(sourceSeconds, error);
    if (!ok) {
      sourceTimelineExact.store(priorTimelineExact, std::memory_order_release);
      start();
      return false;
    }
    sourceTimelineExact = precisePcmSeek || sourceSeconds == 0;
    // A DoP stream has an alternating 0x05/0xfa marker phase.  The decoder may
    // have filled far ahead of the render cursor before a seek, so retaining
    // that internal phase would make the first carrier frame after the seek
    // depend on how much happened to be prefetched.  Restart every seek at the
    // canonical marker boundary, just as a freshly configured stream does.
    if (mode == Mode::Dop) dopPacker.reset();
    if (dsdDownrateActive) dsdDownrateProcessor.reset();
    buffer.clear();
    bufferGate.reset();
    nextSourceFrame = static_cast<uint64_t>(std::llround(sourceSeconds * decodeFormat.sampleRate));
    recoveryAttempts = 0;
    healthyFramesSinceReconnect = 0;
    readFailed = false;
    failureReported = false;
    if (hasCueRange()) {
      remainingSegmentFrames = remainingFramesForSourcePosition(sourceSeconds);
      remainingVirtualPregapFrames = virtualPregapFramesForLogicalPosition(logicalSeconds);
    }
    eof = remainingVirtualPregapFrames == 0 && remainingSegmentFrames && *remainingSegmentFrames == 0;
    routingSourceToken.store(nextRoutingSourceToken(), std::memory_order_release);
    start();
    return true;
  }

  double clampRelativePosition(double seconds) const {
    return clampLogicalSegmentPosition(seconds);
  }

  uint64_t preciseSourceFrame(double sourceSeconds) const {
    const double base = item.cueStartSeconds.value_or(0);
    return static_cast<uint64_t>(std::llround(base * decodeFormat.sampleRate)) +
        static_cast<uint64_t>(std::llround(std::max(0.0, sourceSeconds - base) * decodeFormat.sampleRate));
  }

  size_t read(float* output, size_t frameCount) {
    if (!bufferGate.allow(buffer.availableFrames(), frameCount, eof.load() || readFailed.load())) {
      std::fill(output, output + frameCount * static_cast<size_t>(std::max(1, decodeFormat.channelCount)), 0.0f);
      return 0;
    }
    return buffer.read(output, frameCount);
  }

  void prepareFloatReadScratch(size_t maxFrames) {
    const AudioFormat bufferFormat = buffer.format();
    if (bufferFormat.sampleFormat == AudioSampleFormat::Float32Interleaved) {
      floatReadScratch.clear();
      return;
    }
    const size_t bytesPerFrame = audioFormatBytesPerFrame(bufferFormat);
    if (bytesPerFrame == 0) {
      floatReadScratch.clear();
      return;
    }
    floatReadScratch.resize(std::max<size_t>(1, maxFrames) * bytesPerFrame);
  }

  size_t readFloat(float* output, size_t frameCount) {
    if (!output || frameCount == 0) return 0;
    const AudioFormat bufferFormat = buffer.format();
    if (bufferFormat.sampleFormat == AudioSampleFormat::Float32Interleaved) {
      return read(output, frameCount);
    }

    const size_t bytesPerFrame = audioFormatBytesPerFrame(bufferFormat);
    if (bytesPerFrame == 0) return 0;
    size_t readableFrames = frameCount;
    const size_t scratchFrames = floatReadScratch.size() / bytesPerFrame;
    if (scratchFrames == 0) {
      const size_t samples = frameCount * static_cast<size_t>(std::max(1, bufferFormat.channelCount));
      std::fill(output, output + samples, 0.0f);
      return 0;
    }
    readableFrames = std::min(readableFrames, scratchFrames);
    const size_t requiredBytes = readableFrames * bytesPerFrame;
    PcmBlock block;
    block.format = bufferFormat;
    block.data = floatReadScratch.data();
    block.frames = readableFrames;
    block.byteSize = requiredBytes;
    const size_t framesRead = read(block);
    block.frames = framesRead;
    typedPcmToFloat(block, output, frameCount);
    return framesRead;
  }

  size_t read(PcmBlock& output) {
    if (!bufferGate.allow(buffer.availableFrames(), output.frames, eof.load() || readFailed.load())) {
      if (output.data && output.byteSize) std::memset(output.data, 0, output.byteSize);
      return 0;
    }
    return buffer.read(output);
  }

  AudioFormat bufferFormat() const {
    return buffer.format();
  }

  bool drained() const {
    return eof.load() && buffer.availableFrames() == 0;
  }

  bool readyForRender() const {
    return bufferGate.ready(buffer.availableFrames(), eof.load() || readFailed.load());
  }

  bool waitForPreroll(size_t targetFrames, std::chrono::milliseconds timeout) const {
    return buffer.waitForAvailableFrames(bufferGate.prerollFrames(targetFrames), timeout, running, eof) > 0 || eof.load();
  }

  bool hasVirtualPregap() const {
    return cueVirtualPregapSeconds() > 0.0;
  }

  size_t virtualPregapFramesFromLogicalFrame(
      uint64_t logicalFrame,
      int frameRate,
      size_t maximumFrames) const {
    if (!hasVirtualPregap() || frameRate <= 0 || maximumFrames == 0) return 0;
    const uint64_t total = static_cast<uint64_t>(
        std::ceil(cueVirtualPregapSeconds() * static_cast<double>(frameRate)));
    if (logicalFrame >= total) return 0;
    return static_cast<size_t>(
        std::min<uint64_t>(total - logicalFrame, static_cast<uint64_t>(maximumFrames)));
  }

 private:
  bool hasCueRange() const {
    return item.cueStartSeconds && item.cueEndSeconds &&
           *item.cueStartSeconds >= 0.0 && *item.cueEndSeconds > *item.cueStartSeconds;
  }

  double cueSourceStartSeconds() const {
    return hasCueRange() ? *item.cueStartSeconds : 0.0;
  }

  double cueVirtualPregapSeconds() const {
    return hasCueRange() ? std::max(0.0, item.cueVirtualPregapSeconds) : 0.0;
  }

  double cueLogicalDurationSeconds() const {
    if (!hasCueRange()) return std::max(0.0, item.durationSeconds);
    return cueVirtualPregapSeconds() + *item.cueEndSeconds - *item.cueStartSeconds;
  }

  double clampLogicalSegmentPosition(double seconds) const {
    const double requested = std::max(0.0, seconds);
    if (!hasCueRange()) return requested;
    return std::min(requested, cueLogicalDurationSeconds());
  }

  double sourcePositionForLogicalPosition(double logicalSeconds) const {
    if (!hasCueRange()) return logicalSeconds;
    const double sourceRelative = std::max(0.0, logicalSeconds - cueVirtualPregapSeconds());
    return cueSourceStartSeconds() + sourceRelative;
  }

  double segmentFrameRate() const {
    if (mode == Mode::NativeDsd && isDsdSampleFormat(decodeFormat.sampleFormat)) {
      return static_cast<double>(decodeFormat.sampleRate) / 8.0;
    }
    return static_cast<double>(decodeFormat.sampleRate);
  }

  uint64_t remainingFramesForSourcePosition(double sourceSeconds) const {
    if (!hasCueRange()) return 0;
    const double remainingSeconds = std::max(0.0, *item.cueEndSeconds - sourceSeconds);
    return static_cast<uint64_t>(std::ceil(remainingSeconds * segmentFrameRate()));
  }

  uint64_t virtualPregapFramesForLogicalPosition(double logicalSeconds) const {
    const double remainingSeconds =
        std::max(0.0, cueVirtualPregapSeconds() - std::max(0.0, logicalSeconds));
    return static_cast<uint64_t>(std::ceil(remainingSeconds * segmentFrameRate()));
  }

  void markEof() {
    eof = true;
    buffer.notifyAll();
  }

  bool cancelled() const {
    return stopRequested.load(std::memory_order_acquire) || ta_am_cancelled(externalCancel);
  }

  bool usesDirectHttp() const {
    return item.source.starts_with("http://") || item.source.starts_with("https://");
  }

  bool isRemoteRecording() const {
    // Provider tickets hide CDN URLs. A ticket backed by a complete, stamped
    // local cache file still uses the normal file buffer and failure policy.
    return usesDirectHttp() || (!sourceStampKnown && item.source.starts_with("twilight-provider://audio/"));
  }

  bool canReconnect() const {
    return isRemoteRecording() && !stream.isDsd && std::isfinite(stream.durationSeconds) && stream.durationSeconds > 0;
  }

  bool recoverRemoteRead(std::string* error) {
    // Live sources have no stable seek position. Bound each failure episode;
    // reset the allowance only after five seconds of successful PCM production.
    if (!canReconnect() || recoveryAttempts >= 2 || cancelled()) return false;
    while (recoveryAttempts < 2 && !cancelled() && (usesDirectHttp() || !decoder->inputRecoveryExhausted())) {
      ++recoveryAttempts;
      healthyFramesSinceReconnect = 0;
      decodeStage.store(4, std::memory_order_release);
      const auto started = std::chrono::steady_clock::now();
      const std::string context = "{\"streamToken\":" + std::to_string(routingSourceToken.load()) +
          ",\"attempt\":" + std::to_string(recoveryAttempts) + ",\"resumeFrame\":" + std::to_string(nextSourceFrame);
      DiagnosticLog::instance().append(DiagLevel::Warning, "decode.reconnect.start", "reconnect current source", context + "}");
      std::string attemptError;
      decoderNeedsReopen = true;
      bool restored = decoder->open(item.source, &attemptError);
      if (restored) {
        const auto& reopened = decoder->streamInfo();
        restored = reopened.codec == stream.codec &&
            pcmFormatsSemanticallyMatch(reopened.sourceFormat, stream.sourceFormat) &&
            (hasCueRange() || !reopened.durationSeconds || std::abs(reopened.durationSeconds - stream.durationSeconds) < 1.0);
        if (!restored) attemptError = "Reconnected audio source changed its format or duration";
      }
      if (restored) {
        setResamplerQuality(actualResamplerQuality);
        setResamplerPhase(actualResamplerPhase);
        restored = decoder->setOutputFormat(decodeFormat, &attemptError) &&
            pcmFormatsExactMatch(decoder->outputFormat(), decodeFormat) &&
            decoder->seekOutputFrame(nextSourceFrame, &attemptError);
      }
      if (cancelled()) return false;
      const auto duration = std::chrono::duration_cast<std::chrono::milliseconds>(
          std::chrono::steady_clock::now() - started).count();
      DiagnosticLog::instance().append(restored ? DiagLevel::Info : DiagLevel::Error,
          restored ? "decode.reconnect.complete" : "decode.reconnect.failed",
          restored ? "source position restored" : attemptError,
          context + ",\"durationMs\":" + std::to_string(duration) + "}");
      if (restored) {
        publishResamplerObservation();
        decoderNeedsReopen = false;
        return true;
      }
      if (error && !attemptError.empty()) *error = attemptError;
    }
    return false;
  }

  void markReadFailure(const std::string& error) {
    {
      std::lock_guard lock(readErrorMutex);
      readError = error.empty() ? "Audio source read failed" : error;
    }
    readFailed.store(true, std::memory_order_release);
    running.store(false, std::memory_order_release);
    buffer.notifyAll();
    DiagnosticLog::instance().append(DiagLevel::Error, "decode.failed", error,
        "{\"streamToken\":" + std::to_string(routingSourceToken.load()) +
        ",\"reconnectAttempts\":" + std::to_string(recoveryAttempts) + "}");
  }

  void decodeLoop() {
    if (mode == Mode::Dop) {
      decodeDopLoop();
      return;
    }
    if (mode == Mode::NativeDsd) {
      decodeNativeDsdLoop();
      return;
    }

    const int channels = std::max(1, decodeFormat.channelCount);
    const size_t bytesPerFrame = audioFormatBytesPerFrame(decodeFormat);
    std::vector<float> frames;
    std::vector<uint8_t> typedFrames;
    if (decodeFormat.sampleFormat == AudioSampleFormat::Float32Interleaved) {
      frames.assign(kDecodeChunkFrames * static_cast<size_t>(channels), 0.0f);
    } else {
      typedFrames.assign(kDecodeChunkFrames * bytesPerFrame, 0);
    }

    while (running.load()) {
      if (remainingVirtualPregapFrames > 0) {
        if (decodeFormat.sampleFormat == AudioSampleFormat::Float32Interleaved) {
          remainingVirtualPregapFrames = 0;
        } else {
          const size_t silenceFrames = static_cast<size_t>(std::min<uint64_t>(
              remainingVirtualPregapFrames, static_cast<uint64_t>(kDecodeChunkFrames)));
          std::fill(typedFrames.begin(), typedFrames.end(), 0);
          PcmBlock silence;
          silence.format = decodeFormat;
          silence.data = typedFrames.data();
          silence.frames = silenceFrames;
          silence.byteSize = silenceFrames * bytesPerFrame;
          buffer.writeBlocking(silence, running);
          remainingVirtualPregapFrames -= silenceFrames;
          continue;
        }
      }
      if (!decoder) break;
      std::string error;
      size_t decoded = 0;
      decodeStage.store(1, std::memory_order_release);
      if (decodeFormat.sampleFormat == AudioSampleFormat::Float32Interleaved) {
        decoded = decoder->readFrames(frames.data(), kDecodeChunkFrames, &error);
      } else {
        PcmBlock block;
        block.format = decodeFormat;
        block.data = typedFrames.data();
        block.frames = kDecodeChunkFrames;
        block.byteSize = typedFrames.size();
        decoded = decoder->readFrames(block, &error);
      }
      // Keep decoder StreamTitle snapshot fresh for status() readers.
      decoder->pollStreamMetadata();
      if (remainingSegmentFrames) {
        decoded = std::min(decoded, static_cast<size_t>(*remainingSegmentFrames));
      }
      // A read may return its buffered tail together with an IO error. Preserve
      // that failure before the next read reports ordinary EOF.
      if (!error.empty() && !cancelled()) {
        DiagnosticLog::instance().append(DiagLevel::Error, "decode_read_failed", error,
            "{\"streamToken\":" + std::to_string(routingSourceToken.load()) + "}");
      }
      if (decoded == 0) {
        if (cancelled()) break;
        if (!error.empty()) {
          if (recoverRemoteRead(&error)) continue;
          if (!cancelled()) markReadFailure(error);
        } else {
          markEof();
        }
        break;
      }
      decodeStage.store(2, std::memory_order_release);
      const auto writeStarted = std::chrono::steady_clock::now();
      size_t written = 0;
      if (decodeFormat.sampleFormat == AudioSampleFormat::Float32Interleaved) {
        written = buffer.writeBlocking(frames.data(), decoded, running);
      } else {
        PcmBlock block;
        block.format = decodeFormat;
        block.data = typedFrames.data();
        block.frames = decoded;
        block.byteSize = decoded * bytesPerFrame;
        written = buffer.writeBlocking(block, running);
      }
      if (written > 0) {
        nextSourceFrame += written;
        healthyFramesSinceReconnect += written;
        if (healthyFramesSinceReconnect >= static_cast<uint64_t>(std::max(1, decodeFormat.sampleRate)) * 5) {
          recoveryAttempts = 0;
        }
        producedFrames.fetch_add(written, std::memory_order_relaxed);
        const auto now = std::chrono::steady_clock::now().time_since_epoch();
        lastProgressMs.store(static_cast<uint64_t>(
            std::chrono::duration_cast<std::chrono::milliseconds>(now).count()), std::memory_order_release);
      }
      if (remainingSegmentFrames) {
        *remainingSegmentFrames -= decoded;
        if (*remainingSegmentFrames == 0) {
          markEof();
          break;
        }
      }
      if (!error.empty() && !cancelled()) {
        if (recoverRemoteRead(&error)) continue;
        if (!cancelled()) markReadFailure(error);
        break;
      }
      // A full ring parks this worker during preload or a long pause. Refresh
      // the idle HTTP connection on this worker as consumption resumes, while
      // the queued PCM supplies preroll. Never reopen on the realtime callback.
      // Only direct HTTP owns a persistent connection here. The host opens
      // provider ranges on demand, so a pause need not renew a healthy grant.
      if (usesDirectHttp() && canReconnect() && !decoder->eof() && !cancelled() &&
          std::chrono::steady_clock::now() - writeStarted >= std::chrono::seconds(5)) {
        DiagnosticLog::instance().append(DiagLevel::Info, "decode.connection-idle", "refresh idle source connection",
            "{\"streamToken\":" + std::to_string(routingSourceToken.load()) + "}");
        if (!recoverRemoteRead(&error)) {
          if (!cancelled()) markReadFailure(error);
          break;
        }
      }
    }
  }

  void decodeDopLoop() {
    const int channels = std::max(1, decodeFormat.channelCount);
    const size_t dsdBytesPerChunk = kDecodeChunkFrames * static_cast<size_t>(channels) * 2;
    std::vector<uint8_t> dsdBytes(dsdBytesPerChunk);
    std::vector<uint8_t> canonicalBytes;
    std::vector<uint8_t> downratedBytes;
    std::vector<uint8_t> pcmBytes;

    while (running.load()) {
      if (remainingVirtualPregapFrames > 0) {
        const size_t silenceFrames = static_cast<size_t>(std::min<uint64_t>(
            remainingVirtualPregapFrames, static_cast<uint64_t>(kDecodeChunkFrames)));
        const size_t silenceBytes = silenceFrames * static_cast<size_t>(channels) * 2;
        // These are *source* DSD bytes: the packer normalizes them to the DoP
        // payload's MSB-first order using the stream's own bit order, so the
        // idle pattern has to be written the way this source would encode it.
        // 0x69 is the LSB-first spelling; MSB-first sources need it reversed so
        // both land on the same 0x96 payload byte after normalization.
        const uint8_t silenceSourceByte =
            dsdDownrateActive
                ? 0x96
                : (dsdReader && dsdReader->streamInfo().bitOrder == DsdBitOrder::MsbFirst
                       ? dop::kBitReverseTable[0x69]
                       : 0x69);
        std::fill(dsdBytes.begin(), dsdBytes.begin() + silenceBytes, silenceSourceByte);
        const size_t packedFrames = dopPacker.pack(dsdBytes.data(), silenceBytes, &pcmBytes);
        if (packedFrames == 0) {
          markEof();
          break;
        }
        PcmBlock block;
        block.format = decodeFormat;
        block.data = pcmBytes.data();
        block.frames = packedFrames;
        block.byteSize = packedFrames * audioFormatBytesPerFrame(decodeFormat);
        buffer.writeBlocking(block, running);
        remainingVirtualPregapFrames -= packedFrames;
        continue;
      }
      if (!dsdReader) break;
      std::string error;
      const size_t read = dsdReader->readBytes(dsdBytes.data(), dsdBytes.size(), &error);
      if (read == 0) {
        if (!error.empty()) { if (running.load()) markReadFailure(error); }
        else markEof();
        break;
      }
      const uint8_t* packInput = dsdBytes.data();
      size_t packBytes = read;
      if (dsdDownrateActive) {
        const DsdStreamInfo& sourceInfo = dsdReader->streamInfo();
        const size_t canonicalFrames = render::dsdBytesToInterleavedResizeOnly(
            dsdBytes.data(), read, sourceInfo, AudioSampleFormat::DsdInt8Msb1, &canonicalBytes);
        downratedBytes.resize(
            dsdDownrateProcessor.maximumOutputByteFrames(canonicalFrames) * static_cast<size_t>(channels));
        const size_t downratedFrames = dsdDownrateProcessor.process(
            canonicalBytes.data(), canonicalFrames, downratedBytes.data(),
            downratedBytes.size() / static_cast<size_t>(channels));
        packInput = downratedBytes.data();
        packBytes = downratedFrames * static_cast<size_t>(channels);
      }
      const size_t packedFrames = dopPacker.pack(packInput, packBytes, &pcmBytes);
      if (packedFrames == 0) continue;
      const size_t boundedFrames = remainingSegmentFrames
                                       ? std::min(packedFrames, static_cast<size_t>(*remainingSegmentFrames))
                                       : packedFrames;
      if (boundedFrames == 0) {
        markEof();
        break;
      }
      PcmBlock block;
      block.format = decodeFormat;
      block.data = pcmBytes.data();
      block.frames = boundedFrames;
      block.byteSize = boundedFrames * audioFormatBytesPerFrame(decodeFormat);
      buffer.writeBlocking(block, running);
      if (remainingSegmentFrames) {
        *remainingSegmentFrames -= boundedFrames;
        if (*remainingSegmentFrames == 0) {
          markEof();
          break;
        }
      }
    }
  }

  void decodeNativeDsdLoop() {
    const DsdStreamInfo info = dsdReader ? dsdReader->streamInfo() : DsdStreamInfo{};
    const int channels = std::max(1, decodeFormat.channelCount);
    const size_t dsdBytesPerChunk =
        info.packing == DsdPacking::DsfPlanarBlocks && info.blockSizePerChannel > 0
            ? static_cast<size_t>(info.blockSizePerChannel) * static_cast<size_t>(channels)
            : kDecodeChunkFrames * static_cast<size_t>(channels);
    std::vector<uint8_t> dsdBytes(dsdBytesPerChunk);
    std::vector<uint8_t> canonicalBytes;
    std::vector<uint8_t> interleaved;

    while (running.load()) {
      if (remainingVirtualPregapFrames > 0) {
        const size_t silenceFrames = static_cast<size_t>(std::min<uint64_t>(
            remainingVirtualPregapFrames, static_cast<uint64_t>(kDecodeChunkFrames)));
        const uint8_t silenceByte =
            render::convertDsdByte(0x69, DsdBitOrder::LsbFirst, decodeFormat.sampleFormat);
        interleaved.assign(silenceFrames * audioFormatBytesPerFrame(decodeFormat), silenceByte);
        PcmBlock silence;
        silence.format = decodeFormat;
        silence.data = interleaved.data();
        silence.frames = silenceFrames;
        silence.byteSize = silenceFrames * audioFormatBytesPerFrame(decodeFormat);
        buffer.writeBlocking(silence, running);
        remainingVirtualPregapFrames -= silenceFrames;
        continue;
      }
      if (!dsdReader) break;
      std::string error;
      const size_t read = dsdReader->readBytes(dsdBytes.data(), dsdBytes.size(), &error);
      if (read == 0) {
        if (!error.empty()) { if (running.load()) markReadFailure(error); }
        else markEof();
        break;
      }
      size_t decodedFrames = 0;
      if (dsdDownrateActive) {
        const size_t canonicalFrames = render::dsdBytesToInterleavedResizeOnly(
            dsdBytes.data(), read, info, AudioSampleFormat::DsdInt8Msb1, &canonicalBytes);
        interleaved.resize(
            dsdDownrateProcessor.maximumOutputByteFrames(canonicalFrames) * static_cast<size_t>(channels));
        decodedFrames = dsdDownrateProcessor.process(
            canonicalBytes.data(), canonicalFrames, interleaved.data(),
            interleaved.size() / static_cast<size_t>(channels));
      } else {
        decodedFrames = dsdBytesToInterleaved(
            dsdBytes.data(), read, info, decodeFormat.sampleFormat, &interleaved);
      }
      const size_t frames = remainingSegmentFrames
                                ? std::min(decodedFrames, static_cast<size_t>(*remainingSegmentFrames))
                                : decodedFrames;
      if (frames == 0) {
        if (remainingSegmentFrames && *remainingSegmentFrames == 0) markEof();
        if (eof.load()) break;
        continue;
      }
      PcmBlock block;
      block.format = decodeFormat;
      block.data = interleaved.data();
      block.frames = frames;
      block.byteSize = frames * audioFormatBytesPerFrame(decodeFormat);
      buffer.writeBlocking(block, running);
      if (remainingSegmentFrames) {
        *remainingSegmentFrames -= frames;
        if (*remainingSegmentFrames == 0) {
          markEof();
          break;
        }
      }
    }
  }
};

namespace {
bool sameQueueSegment(const QueueItem& left, const QueueItem& right) {
  if (left.source != right.source) return false;
  return left.cueStartSeconds == right.cueStartSeconds &&
         left.cueEndSeconds == right.cueEndSeconds &&
         left.cueVirtualPregapSeconds == right.cueVirtualPregapSeconds;
}
}  // namespace

struct AudioPipeline::DecodeStreamReaper {
  DecodeStreamReaper() : worker([this] { run(); }) {}

  // Only safe while every thread in the process is still alive. decodeStreamReaper()
  // intentionally leaks its instance so this never runs during DLL unload, where
  // joining an already-killed worker deadlocks in pthread_cond_destroy. Do not turn
  // that singleton back into a plain static.
  ~DecodeStreamReaper() {
    {
      std::lock_guard lock(mutex);
      stopping = true;
    }
    cv.notify_one();
    if (worker.joinable()) worker.join();
    drain();
  }

  void retire(std::unique_ptr<DecodeStream> stream) {
    if (!stream) return;
    stream->requestStop();
    {
      std::lock_guard lock(mutex);
      queue.push_back(std::move(stream));
    }
    cv.notify_one();
  }

 private:
  void run() {
    while (true) {
      std::unique_ptr<DecodeStream> stream;
      {
        std::unique_lock lock(mutex);
        cv.wait(lock, [this] { return stopping || !queue.empty(); });
        if (queue.empty()) {
          if (stopping) break;
          continue;
        }
        stream = std::move(queue.front());
        queue.pop_front();
      }
      stream->stop();
      stream.reset();
    }
  }

  void drain() {
    std::deque<std::unique_ptr<DecodeStream>> remaining;
    {
      std::lock_guard lock(mutex);
      remaining.swap(queue);
    }
    for (auto& stream : remaining) {
      if (stream) stream->stop();
    }
  }

  std::mutex mutex;
  std::condition_variable cv;
  std::deque<std::unique_ptr<DecodeStream>> queue;
  std::thread worker;
  bool stopping = false;
};

struct AudioPipeline::AutoMixGeneration {
  enum State { Preparing, Ready, Armed, Mixing, Completed, Cancelled };
  ta_am_binding binding{};
  std::atomic<int> state{Preparing};
  ta_am_job* job = nullptr;
  ta_am_prepared* prepared = nullptr;
  std::shared_ptr<DecodeStream> outgoing, fallback, continuation;
  AudioFormat format;
  DspResamplerQuality quality[2]{DspResamplerQuality::Native, DspResamplerQuality::Native};
  DspResamplerPhase phase[2]{DspResamplerPhase::Linear, DspResamplerPhase::Linear};
  size_t renderFrames = 0;
  uint64_t groupDspDelayFrames = 0, groupTailFrames = 0, groupSourceTailFrames = 0;
  std::vector<float> pcm[2];
  bool materialUsed[2]{};
  std::string materialPath[2], materialHash[2], materialFallback;
  uint64_t materialOrigin[2]{}, materialFrames[2]{};
  std::vector<float> materialPcm[2];
  static bool readMaterial(AutoMixGeneration& g, unsigned deck, uint64_t first, size_t wanted) {
    if (g.materialPath[deck].empty()) return true;
    if (first != g.materialOrigin[deck] || wanted != g.materialFrames[deck]) return false;
    if (deck == 0) {
      // Snapshot and validate BOTH decks before modifying either decoded source.
      // A damaged second file must not leave a half-enhanced transition.
      for (unsigned d = 0; d < 2; d++) {
        std::ifstream in(std::filesystem::u8path(g.materialPath[d]), std::ios::binary | std::ios::ate);
        const auto bytes = g.materialFrames[d] * g.format.channelCount * sizeof(float);
        if (!in || in.tellg() != static_cast<std::streamoff>(bytes)) return false;
        g.materialPcm[d].resize(g.materialFrames[d] * g.format.channelCount);
        in.seekg(0);
        if (!in.read(reinterpret_cast<char*>(g.materialPcm[d].data()), bytes)) return false;
        char sha[65]{}; ta_am_sha256(g.materialPcm[d].data(), bytes, sha);
        if (g.materialHash[d] != sha) return false;
        for (float x : g.materialPcm[d]) if (!std::isfinite(x) || std::abs(x) > 16) return false;
      }
    }
    const auto sr = g.format.sampleRate;
    for (size_t i = 0; i < wanted; i++) {
      double edge = std::min(i, wanted - 1 - i) / static_cast<double>(sr);
      float wet = static_cast<float>(std::clamp((edge - 2.) / .05, 0., 1.));
      for (int ch = 0; ch < g.format.channelCount; ch++) {
        size_t n = i * g.format.channelCount + ch;
        g.pcm[deck][n] += (g.materialPcm[deck][n] - g.pcm[deck][n]) * wet;
      }
    }
    std::vector<float>().swap(g.materialPcm[deck]);
    g.materialUsed[deck] = true;
    return true;
  }
  ta_am_source_lease* lease[2]{};
  uint64_t retireEpoch = 0;
  ~AutoMixGeneration() {
    ta_am_job_destroy(job);
    ta_am_prepared_free(prepared);
    ta_am_source_release(lease[0]);
    ta_am_source_release(lease[1]);
  }
  static int decode(void* context, const ta_am_plan_spec* spec, unsigned deck,
      uint64_t first, size_t wanted, const ta_am_cancel* cancel,
      const float** data, size_t* frames, char* reason, size_t n) {
    auto& g = *static_cast<AutoMixGeneration*>(context);
    try {
      if (deck == 0) {
        g.lease[0] = g.outgoing->sourceIdentity.acquire(
            &g.outgoing->sourceStamp, spec->binding.current_identity, cancel);
        g.lease[1] = g.fallback->sourceIdentity.acquire(
            &g.fallback->sourceStamp, spec->binding.next_identity, cancel);
        if (!g.lease[0] || !g.lease[1]) {
          std::snprintf(reason, n, "source_changed_or_identity_unavailable"); return 0;
        }
      }
      std::string error;
      const auto& source = deck ? g.fallback : g.outgoing;
      auto boundedItem = source->item;
      boundedItem.source = source->sourceIdentity.decodeSource(source->item.source);
      if (!decodeAutoMixFrames(boundedItem,
          g.format, first, wanted, &g.pcm[deck], &error, cancel, g.quality[deck],
          source->sourceIdentity.decodeFactory(), g.phase[deck])) {
        std::snprintf(reason, n, "bounded_decode_failed"); return 0;
      }
      if (!ta_am_source_valid(g.lease[deck]) || !source->sourceUnchanged()) {
        std::snprintf(reason, n, "source_changed_or_identity_unavailable"); return 0;
      }
      if (spec->stem_enhanced && !readMaterial(g, deck, first, wanted)) {
        g.materialFallback = "stems_material_invalid_fallback";
        g.materialPath[0].clear(); g.materialPath[1].clear();
        for (auto& pcm : g.materialPcm) std::vector<float>().swap(pcm);
      } else if (!spec->stem_enhanced && !g.materialPath[deck].empty()) g.materialFallback = "stems_memory_fallback";
      *data = g.pcm[deck].data();
      *frames = g.pcm[deck].size() / static_cast<size_t>(g.format.channelCount);
      return 1;
    } catch (...) { std::snprintf(reason, n, "bounded_decode_failed"); return 0; }
  }
  static int continueAt(void* context, const ta_am_plan_spec* spec,
      const ta_am_cancel* cancel, char* reason, size_t n) {
    auto& g = *static_cast<AutoMixGeneration*>(context);
    try {
      auto stream = makeDecodeStream(g.fallback->inputFactory);
      std::string error;
      if (!stream->openSource(g.fallback->item, &error, cancel)) {
        std::snprintf(reason, n, "continuation_open_failed"); return 0;
      }
      if (!stream->sourceStampKnown || !ta_am_source_stamp_equal(&stream->sourceStamp, &g.fallback->sourceStamp)) {
        std::snprintf(reason, n, "source_changed_or_identity_unavailable"); return 0;
      }
      stream->setResamplerQuality(g.quality[1]);
      stream->setResamplerPhase(g.phase[1]);
      stream->exactLogicalStart = spec->next_end;
      if (!stream->configure(g.format, static_cast<double>(spec->next_end) /
          spec->binding.sample_rate, &error)) {
        std::snprintf(reason, n, "continuation_seek_failed"); return 0;
      }
      // Only opening/seeking borrows the preparation token. Detach it before
      // the worker starts: the job frees it while this stream is still live,
      // and decodeLoop checks cancellation again when it reaches EOF.
      // Keep the decoder's stream-owned stopRequested interrupt installed.
      stream->externalCancel = nullptr;
      stream->prepareFloatReadScratch(g.renderFrames);
      stream->crossfadeConsumedFrames.store(spec->next_end, std::memory_order_release);
      // The prepared incoming lane and its decoder continuation are one deck.
      // Preserve routing history at promotion rather than starting its delay again.
      stream->routingSourceToken.store(g.fallback->routingSourceToken.load(std::memory_order_acquire),
          std::memory_order_release);
      stream->start();
      if (!stream->waitForPreroll(std::max<size_t>(g.renderFrames * 4, 2048),
          std::chrono::milliseconds(250)) || ta_am_cancelled(cancel) || stream->drained()) {
        std::snprintf(reason, n, "continuation_preroll_failed"); return 0;
      }
      g.continuation = std::move(stream);
      return 1;
    } catch (...) { std::snprintf(reason, n, "continuation_failed"); return 0; }
  }
  static int materialReady(void* p) {
    auto& g = *static_cast<AutoMixGeneration*>(p); return g.materialUsed[0] && g.materialUsed[1];
  }
  static void releaseDecoded(void* p) {
    auto& g = *static_cast<AutoMixGeneration*>(p);
    for (auto& pcm : g.pcm) std::vector<float>().swap(pcm);
    for (auto& pcm : g.materialPcm) std::vector<float>().swap(pcm);
  }
};


struct AudioPipeline::AutoMixSelection {
  std::unique_ptr<ta_am_job_request> request;
  std::shared_ptr<DecodeStream> outgoing, incoming;
  std::string materialDirectory;
  uint64_t origin[2]{}, frames[2]{};
};

void AudioPipeline::reapAutoMixLocked() {
  const auto ack = renderAckedStreamEpoch_.load(std::memory_order_acquire);
  retiredAutoMix_.erase(std::remove_if(retiredAutoMix_.begin(), retiredAutoMix_.end(),
      [ack](const auto& g) {
        return g->retireEpoch <= ack && ta_am_job_status(g->job) != TA_AM_JOB_PREPARING;
      }), retiredAutoMix_.end());
}
void AudioPipeline::cancelAutoMixLocked(const std::string& reason) {
  ++autoMixRevision_;
  autoMixSelection_.reset();
  autoMixReason_ = reason;
  renderAutoMix_.store(nullptr, std::memory_order_release);
  if (autoMix_) {
    int value = autoMix_->state.load(std::memory_order_acquire);
    while (value != AutoMixGeneration::Completed && value != AutoMixGeneration::Cancelled &&
        !autoMix_->state.compare_exchange_weak(value, AutoMixGeneration::Cancelled,
            std::memory_order_acq_rel, std::memory_order_acquire)) {}
    ta_am_job_cancel(autoMix_->job);
    autoMix_->retireEpoch = retiredStreamEpoch_.fetch_add(1, std::memory_order_acq_rel) + 1;
    retiredAutoMix_.push_back(std::move(autoMix_));
  }
  reapAutoMixLocked();
}
void AudioPipeline::cancelAutoMix(const std::string& reason) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  cancelAutoMixLocked(reason);
}
bool AudioPipeline::setAutoMixMode(const std::string& mode, std::string* error) {
  if (mode != "off" && mode != "natural" && mode != "dj") {
    if (error) *error = "invalid_auto_mix_mode"; return false;
  }
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  const auto next = mode == "natural" ? TA_AM_NATURAL : mode == "dj" ? TA_AM_DJ : TA_AM_OFF;
  if (next != TA_AM_OFF && outputConfig_.usbPcmPassthrough) {
    if (error) *error = "USB 原样 PCM 与 AutoMix 冲突；请先关闭原样模式";
    return false;
  }
  localAutoMixMode_ = next;
  if (!bridgeGroupOwned_.load(std::memory_order_acquire)) applyAutoMixModeLocked(next);
  return true;
}

void AudioPipeline::applyAutoMixModeLocked(ta_am_mode next) {
  if (next != autoMixMode_) cancelAutoMixLocked("mode_changed");
  autoMixMode_ = next;
  requestedAutoMixMode_.store(next, std::memory_order_release);
  if (next != TA_AM_OFF) {
    // Enabling on an existing PCM stream also affects later user seeks.
    // An already approximate cursor remains inexact until the engine realigns it.
    for (const auto& stream : {activeStream_, preloadStream_}) {
      if (stream && stream->sourceStampKnown && stream->mode == DecodeStream::Mode::Pcm)
        stream->precisePcmSeek = true;
    }
  }
}

std::string AudioPipeline::selectAutoMix(const std::string& json, bool bindGroupPlan) {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  auto holder = std::make_unique<ta_am_job_request>();
  auto& request = *holder;
  std::string error;
  const auto currentJson = json_utils::fieldObject(json, "currentFeatures");
  const auto nextJson = json_utils::fieldObject(json, "nextFeatures");
  if (json.size() > 3 * 1024 * 1024 || !AutoMixJsonValidation(json).valid() ||
      json_utils::fieldString(json, "ruleVersion").value_or("") != "twilight-rules-5" ||
      !parseAutoMixWindows(json, "currentWindows", "currentFeatures", &request.current, &error) ||
      !parseAutoMixWindows(json, "nextWindows", "nextFeatures", &request.next, &error))
    return "{\"ok\":false,\"reason\":\"invalid_analysis_windows\"}";
  auto ticket = std::make_unique<AutoMixSelection>();
  BridgeAutoMixSources sources;
  bool shared = false;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
  const auto fail = [&](const char* why) { return std::string("{\"ok\":false,\"reason\":\"") + why + "\"}"; };
  shared = bridgeGroupOwned_.load(std::memory_order_acquire);
  // Bridge capture renders synchronously under transportMutex_, without a
  // device callback. Commit its queued DSP controls before binding the format
  // ticket so preparation observes the same graph as the next capture pull.
  if (shared && backendId_ == "bridge-pcm") applyPendingControlCommands();
  if (bindGroupPlan && !shared) return fail("group_ownership_required");
  if (autoMixMode_ == TA_AM_OFF) return fail("mode_off");
  if (!activeStream_ || !preloadStream_ || state_ == PipelineState::Stopped) return fail("next_source_not_ready");
  if (retiredAutoMix_.size() >= 8) return fail("retired_preparation_budget");
  if (dopPathActive_ || nativeDsdPathActive_ || pcmToDsdPathActive_ || stream_.isDsd ||
      preloadStream_->stream.isDsd || typedPassthroughActive_) return fail("pcm_path_required");
  if (loopEnabled_.load() || std::abs(loadAtomicDouble(requestedPlaybackRateBits_) - 1) > kUnityVolumeEpsilon)
    return fail("manual_transport_processing");
  if (renderCrossfadeMixActive_.load() || preloadStream_->crossfadeConsumedFrames.load()) return fail("overlap_already_started");
  if (activeStream_->hasVirtualPregap() || preloadStream_->hasVirtualPregap()) return fail("cue_pregap_preserved");
  if (!activeStream_->sourceStampKnown || !preloadStream_->sourceStampKnown) return fail("actual_source_identity_unavailable");
  if (!activeStream_->sourceTimelineExact || !preloadStream_->sourceTimelineExact)
    return fail("source_timeline_not_exact");
  if (json_utils::fieldString(json, "currentSource").value_or("") != currentItem_.source ||
      json_utils::fieldString(json, "nextSource").value_or("") != preloadStream_->item.source)
    return fail("stale_source_binding");
  const auto rangeMatches = [&](const char* prefix, const DecodeStream& s, const ta_am_features& f) {
    const auto start = json_utils::fieldNumber(json, std::string(prefix) + "SourceStartSeconds");
    const auto end = json_utils::fieldNumber(json, std::string(prefix) + "SourceEndSeconds");
    const double actualStart = s.item.cueStartSeconds.value_or(0);
    const double actualEnd = s.item.cueEndSeconds.value_or(s.stream.durationSeconds);
    return start && end && std::abs(*start - actualStart) < 1e-7 && std::abs(*end - actualEnd) < 1e-7 &&
        std::abs(f.duration_seconds - s.stream.durationSeconds) < 0.021;
  };
  if (!rangeMatches("current", *activeStream_, request.current) ||
      !rangeMatches("next", *preloadStream_, request.next)) return fail("stale_source_range");
  if (autoMixMode_ == TA_AM_NATURAL && currentItem_.cueEndSeconds && preloadStream_->item.cueStartSeconds &&
      currentItem_.source == preloadStream_->item.source &&
      std::abs(*currentItem_.cueEndSeconds - *preloadStream_->item.cueStartSeconds) < 1e-7)
    return fail("continuous_album_gapless");

  request.mode = autoMixMode_; request.kernels = ta_am_get_kernels(TA_AM_AUTO); request.timeout_ms = 20000;
  request.binding.plan_id = ++autoMixNextPlanId_;
  request.binding.queue_revision = request.binding.playback_generation = autoMixRevision_;
  request.binding.format_revision = requestedRenderDspEpoch_.load();
  request.binding.sample_rate = decodeFormat_.sampleRate;
  request.binding.channels = decodeFormat_.channelCount;
  const auto a = json_utils::fieldString(currentJson, "sourceIdentity").value_or("");
  const auto b = json_utils::fieldString(nextJson, "sourceIdentity").value_or("");
  std::memcpy(request.binding.current_identity, a.c_str(), 65);
  std::memcpy(request.binding.next_identity, b.c_str(), 65);

    ticket->outgoing = activeStream_; ticket->incoming = preloadStream_;
    const std::shared_ptr<DecodeStream> streams[] = {activeStream_, preloadStream_};
    for (unsigned d = 0; d < 2; ++d) {
      sources.entry[d] = streams[d]->item.queueEntryId;
      sources.start[d] = streams[d]->item.cueStartSeconds.value_or(0);
      sources.end[d] = streams[d]->item.cueEndSeconds.value_or(streams[d]->stream.durationSeconds);
    }
    const auto minimum = json_utils::fieldNumber(json, "minimumCurrentStartSeconds").value_or(0);
    if (!std::isfinite(minimum) || minimum < 0 || minimum > request.current.duration_seconds)
      return fail("preparation_missed_boundary");
    request.minimum_current_start = std::max<uint64_t>(renderedFrames_.load() + request.binding.sample_rate * 2,
        static_cast<uint64_t>(std::ceil(minimum * request.binding.sample_rate)));
  }
  char reason[128]{};
  if (bindGroupPlan) {
    std::string why;
    if (!bindBridgeAutoMixPlan(json_utils::fieldObject(json, "sharedPlan"), request.binding, sources,
        request.mode, request.minimum_current_start, request.current.duration_seconds, request.next.duration_seconds,
        request.kernels, &request.selection, &why))
      return std::string("{\"ok\":false,\"reason\":\"") + json_utils::escape(why) + "\"}";
  } else if (ta_am_select_after(&request.current, &request.next, request.mode, &request.binding,
      request.kernels, request.minimum_current_start, &request.selection, reason, sizeof(reason)) != 1)
    return std::string("{\"ok\":false,\"reason\":\"") + json_utils::escape(reason) + "\"}";
  request.has_selection = 1;
  const auto spec = request.selection;
  std::string inputJson;
  const auto directory = json_utils::fieldString(json, "materialDirectory").value_or("");
  if (!directory.empty() && spec.binding.channels <= 2) {
    const auto dir = std::filesystem::u8path(directory);
    std::error_code ec;
    if (!dir.is_absolute() || dir.filename().u8string().find(u8"twilight-automix-material-") != 0 ||
        !std::filesystem::is_directory(dir, ec) || std::filesystem::is_symlink(dir, ec))
      return "{\"ok\":false,\"reason\":\"invalid_material_directory\"}";
    ticket->materialDirectory = directory;
    std::ostringstream inputs;
    inputs << "[";
    auto cancel = std::unique_ptr<ta_am_cancel, decltype(&ta_am_cancel_free)>(ta_am_cancel_create(), ta_am_cancel_free);
    if (!cancel) return "{\"ok\":false,\"reason\":\"material_export_unavailable\"}";
    ta_am_cancel_set_timeout(cancel.get(), 10000);
    const std::shared_ptr<DecodeStream> streams[] = {ticket->outgoing, ticket->incoming};
    for (unsigned d = 0; d < 2; d++) {
      auto lease = std::unique_ptr<ta_am_source_lease, decltype(&ta_am_source_release)>(
          streams[d]->sourceIdentity.acquire(&streams[d]->sourceStamp,
              d ? spec.binding.next_identity : spec.binding.current_identity, cancel.get()), ta_am_source_release);
      if (!lease) return "{\"ok\":false,\"reason\":\"source_changed_or_identity_unavailable\"}";
      uint64_t start = d ? spec.next_start : spec.current_start, end = d ? spec.next_end : spec.current_end;
      const uint64_t context = spec.binding.sample_rate * 2;
      ticket->origin[d] = start > context ? start - context : 0;
      uint64_t boundary = static_cast<uint64_t>(std::llround((d ? request.next.duration_seconds : request.current.duration_seconds) * spec.binding.sample_rate));
      ticket->frames[d] = std::min(boundary, end + context) - ticket->origin[d];
      AudioFormat format;
      format.sampleRate = spec.binding.sample_rate; format.channelCount = spec.binding.channels;
      std::vector<float> pcm;
      auto boundedItem = streams[d]->item;
      boundedItem.source = streams[d]->sourceIdentity.decodeSource(boundedItem.source);
      if (!decodeAutoMixFrames(boundedItem, format, ticket->origin[d], ticket->frames[d], &pcm, &error,
          cancel.get(), streams[d]->actualResamplerQuality, streams[d]->sourceIdentity.decodeFactory(),
          streams[d]->actualResamplerPhase) || pcm.size() != ticket->frames[d] * spec.binding.channels)
        return "{\"ok\":false,\"reason\":\"material_export_decode_failed\"}";
      auto file = dir / (d ? "next.f32" : "current.f32");
      std::ofstream out(file, std::ios::binary | std::ios::trunc);
      if (!out.write(reinterpret_cast<const char*>(pcm.data()), pcm.size() * sizeof(float)))
        return "{\"ok\":false,\"reason\":\"material_export_write_failed\"}";
      char sha[65]{}; ta_am_sha256(pcm.data(), pcm.size() * sizeof(float), sha);
      auto utf = file.u8string(); std::string path(reinterpret_cast<const char*>(utf.data()), utf.size());
      if (d) inputs << ',';
      inputs << "{\"path\":\"" << json_utils::escape(path) << "\",\"sha256\":\"" << sha
          << "\",\"sourceIdentity\":\"" << (d ? spec.binding.next_identity : spec.binding.current_identity)
          << "\",\"origin\":" << ticket->origin[d] << ",\"frames\":" << ticket->frames[d] << "}";
    }
    inputs << "]";
    inputJson = ",\"stemDirectory\":\"" + json_utils::escape(directory) + "\",\"inputs\":" + inputs.str();
  }
  ticket->request = std::move(holder);
  std::ostringstream response;
  response << std::setprecision(12) << "{\"ok\":true,\"selectionId\":" << spec.binding.plan_id
      << ",\"currentStartSeconds\":" << static_cast<double>(spec.current_start) / spec.binding.sample_rate
      << ",\"currentEndSeconds\":" << static_cast<double>(spec.current_end) / spec.binding.sample_rate
      << ",\"nextStartSeconds\":" << static_cast<double>(spec.next_start) / spec.binding.sample_rate
      << ",\"nextEndSeconds\":" << static_cast<double>(spec.next_end) / spec.binding.sample_rate
      << ",\"outputFrames\":" << spec.output_frames << ",\"currentRate\":" << spec.current_rate
      << ",\"mode\":\"" << (spec.mode == TA_AM_DJ ? "dj" : "natural") << "\",\"nextGain\":" << spec.next_gain
      << ",\"nextRate\":" << spec.next_rate << ",\"sampleRate\":" << spec.binding.sample_rate
      << ",\"channels\":" << spec.binding.channels << ",\"strategy\":\""
      << ta_am_transition_name(spec.kind) << "\"" << inputJson;
  if (shared) response << ",\"sharedPlan\":" << bridgeAutoMixPlanJson(spec, sources);
  response << "}";
  {
    std::lock_guard lock(mutex_);
    if ((shared && !bridgeGroupOwned_.load(std::memory_order_acquire)) ||
        autoMixRevision_ != spec.binding.queue_revision || activeStream_ != ticket->outgoing ||
        preloadStream_ != ticket->incoming || requestedRenderDspEpoch_.load() != spec.binding.format_revision)
      return "{\"ok\":false,\"reason\":\"stale_selection_ticket\"}";
    autoMixSelection_ = std::move(ticket);
  }
  return response.str();
}
bool AudioPipeline::prepareAutoMix(const std::string& json, std::string* error) {
  auto holder = std::make_unique<ta_am_job_request>();
  auto& request = *holder;
  const auto currentJson = json_utils::fieldObject(json, "currentFeatures");
  const auto nextJson = json_utils::fieldObject(json, "nextFeatures");
  if (json.size() > 3 * 1024 * 1024 || !AutoMixJsonValidation(json).valid() ||
      !parseAutoMixWindows(json, "currentWindows", "currentFeatures", &request.current, error) ||
      !parseAutoMixWindows(json, "nextWindows", "nextFeatures", &request.next, error)) return false;
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();

  auto ticket = std::move(autoMixSelection_);
  const auto selectedId = json_utils::fieldNumber(json, "selectionId").value_or(0);
  if (selectedId) {
    if (!ticket || selectedId != ticket->request->binding.plan_id ||
        autoMixRevision_ != ticket->request->binding.queue_revision ||
        activeStream_ != ticket->outgoing || preloadStream_ != ticket->incoming ||
        requestedRenderDspEpoch_.load() != ticket->request->binding.format_revision) {
      autoMixReason_ = "stale_selection_ticket"; if (error) *error = autoMixReason_; return false;
    }
    request = *ticket->request;
  }
  cancelAutoMixLocked("new_preparation");
  const auto fail = [&](const char* why) { autoMixReason_ = why; if (error) *error = why; return false; };
  if (autoMixMode_ == TA_AM_OFF) return fail("mode_off");
  if (!activeStream_ || !preloadStream_ || state_ == PipelineState::Stopped) return fail("next_source_not_ready");
  if (retiredAutoMix_.size() >= 8) return fail("retired_preparation_budget");
  if (dopPathActive_ || nativeDsdPathActive_ || pcmToDsdPathActive_ || stream_.isDsd ||
      preloadStream_->stream.isDsd || typedPassthroughActive_) return fail("pcm_path_required");
  if (loopEnabled_.load() || std::abs(loadAtomicDouble(requestedPlaybackRateBits_) - 1) > kUnityVolumeEpsilon)
    return fail("manual_transport_processing");
  if (renderCrossfadeMixActive_.load() || preloadStream_->crossfadeConsumedFrames.load()) return fail("overlap_already_started");
  if (activeStream_->hasVirtualPregap() || preloadStream_->hasVirtualPregap()) return fail("cue_pregap_preserved");
  if (!activeStream_->sourceStampKnown || !preloadStream_->sourceStampKnown) return fail("actual_source_identity_unavailable");
  if (!activeStream_->sourceTimelineExact || !preloadStream_->sourceTimelineExact)
    return fail("source_timeline_not_exact");
  if (json_utils::fieldString(json, "currentSource").value_or("") != currentItem_.source ||
      json_utils::fieldString(json, "nextSource").value_or("") != preloadStream_->item.source)
    return fail("stale_source_binding");
  const auto rangeMatches = [&](const char* prefix, const DecodeStream& s, const ta_am_features& f) {
    const auto start = json_utils::fieldNumber(json, std::string(prefix) + "SourceStartSeconds");
    const auto end = json_utils::fieldNumber(json, std::string(prefix) + "SourceEndSeconds");
    const double actualStart = s.item.cueStartSeconds.value_or(0);
    const double actualEnd = s.item.cueEndSeconds.value_or(s.stream.durationSeconds);
    return start && end && std::abs(*start - actualStart) < 1e-7 && std::abs(*end - actualEnd) < 1e-7 &&
        std::abs(f.duration_seconds - s.stream.durationSeconds) < 0.021;
  };
  if (!rangeMatches("current", *activeStream_, request.current) ||
      !rangeMatches("next", *preloadStream_, request.next)) return fail("stale_source_range");
  if (autoMixMode_ == TA_AM_NATURAL && currentItem_.cueEndSeconds && preloadStream_->item.cueStartSeconds &&
      currentItem_.source == preloadStream_->item.source &&
      std::abs(*currentItem_.cueEndSeconds - *preloadStream_->item.cueStartSeconds) < 1e-7)
    return fail("continuous_album_gapless");
  auto generation = std::make_unique<AutoMixGeneration>();
  generation->outgoing = activeStream_; generation->fallback = preloadStream_;
  generation->format = decodeFormat_;
  generation->quality[0] = activeStream_->actualResamplerQuality;
  generation->quality[1] = preloadStream_->actualResamplerQuality;
  generation->phase[0] = activeStream_->actualResamplerPhase;
  generation->phase[1] = preloadStream_->actualResamplerPhase;
  generation->renderFrames = std::max<size_t>(outputInfo_.bufferSizeFrames, 1);
  if (bridgeGroupOwned_.load(std::memory_order_acquire)) {
    if (!selectedId) return fail("shared_selection_required");
    if (requestedRenderDspEpoch_.load(std::memory_order_acquire) != appliedRenderDspEpoch_.load(std::memory_order_acquire))
      return fail("dsp_not_applied");
    const auto graph = appliedDspGraphStatusJsonLocked();
    const double latency = json_utils::fieldNumber(graph, "totalLatencyFrames").value_or(0);
    const double rate = json_utils::fieldNumber(graph, "latencySampleRate").value_or(decodeFormat_.sampleRate);
    if (!std::isfinite(latency) || latency < 0 || (latency > 0 && (!std::isfinite(rate) || rate <= 0)))
      return fail("dsp_latency_unavailable");
    generation->groupDspDelayFrames = latency > 0 ? static_cast<uint64_t>(std::llround(latency * decodeFormat_.sampleRate / rate)) : 0;
  }
  request.mode = autoMixMode_; request.kernels = ta_am_get_kernels(TA_AM_AUTO); request.timeout_ms = 20000;
  request.binding.plan_id = ++autoMixNextPlanId_;
  request.binding.queue_revision = request.binding.playback_generation = autoMixRevision_;
  request.binding.format_revision = requestedRenderDspEpoch_.load();
  request.binding.sample_rate = decodeFormat_.sampleRate;
  request.binding.channels = decodeFormat_.channelCount;
  const auto a = json_utils::fieldString(currentJson, "sourceIdentity").value_or("");
  const auto b = json_utils::fieldString(nextJson, "sourceIdentity").value_or("");
  std::memcpy(request.binding.current_identity, a.c_str(), 65);
  std::memcpy(request.binding.next_identity, b.c_str(), 65);

  request.minimum_current_start = renderedFrames_.load() + request.binding.sample_rate * 2;
  if (request.has_selection) {
    request.selection.binding = request.binding;
    if (request.selection.current_start < request.minimum_current_start) return fail("preparation_missed_boundary");
  }
  generation->binding = request.binding;
  const auto materials = json_utils::fieldObject(json, "stemMaterials");
  if (!materials.empty() && ticket && !ticket->materialDirectory.empty() && request.binding.channels <= 2 &&
      json_utils::fieldNumber(materials, "version").value_or(0) == 2 &&
      json_utils::fieldString(materials, "modelVersion").value_or("") == "demucs-4.0.1:955717e8" &&
      json_utils::fieldString(materials, "arrangementVersion").value_or("") == "twilight-stem-arrangement-1" &&
      json_utils::fieldNumber(materials, "selectionId").value_or(0) == selectedId) {
    for (unsigned d = 0; d < 2; d++) {
      const auto entry = json_utils::fieldObject(materials, d ? "next" : "current");
      const auto hash = json_utils::fieldString(entry, "sha256").value_or("");
      if (hash.size() == 64 && hash.find_first_not_of("0123456789abcdef") == std::string::npos &&
          json_utils::fieldNumber(entry, "origin").value_or(-1) == ticket->origin[d] &&
          json_utils::fieldNumber(entry, "frames").value_or(-1) == ticket->frames[d] &&
          json_utils::fieldString(entry, "sourceIdentity").value_or("") ==
            (d ? request.binding.next_identity : request.binding.current_identity)) {
        auto path = std::filesystem::u8path(ticket->materialDirectory) / (d ? "next-mixed.f32" : "current-mixed.f32");
        auto utf = path.u8string();
        generation->materialPath[d] = std::string(reinterpret_cast<const char*>(utf.data()), utf.size());
        generation->materialHash[d] = hash;
        generation->materialOrigin[d] = ticket->origin[d]; generation->materialFrames[d] = ticket->frames[d];
      }
    }
    if (generation->materialPath[0].empty() || generation->materialPath[1].empty()) {
      generation->materialPath[0].clear(); generation->materialPath[1].clear();
      generation->materialFallback = "stems_material_invalid_fallback";
    }
  } else if (!materials.empty()) {
    generation->materialFallback = "stems_policy_invalid_fallback";
  }
  if (request.has_selection) request.selection.stem_enhanced = !generation->materialPath[0].empty() && !generation->materialPath[1].empty();
  const ta_am_job_io io{AutoMixGeneration::decode, AutoMixGeneration::continueAt, AutoMixGeneration::releaseDecoded, AutoMixGeneration::materialReady};
  char why[128]{};
  generation->job = ta_am_job_start(&request, &io, generation.get(), why, sizeof(why));
  if (!generation->job) return fail(why);
  autoMixDecodeMs_ = autoMixPrepareMs_ = 0;
  autoMix_ = std::move(generation); autoMixReason_.clear();
  return true;
}
void AudioPipeline::pollAutoMix() {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked(); reapAutoMixLocked();
  if (!autoMix_) return;
  if (autoMix_->state.load() == AutoMixGeneration::Cancelled) {
    cancelAutoMixLocked("render_plan_invalidated"); return;
  }
  const auto phase = autoMix_->state.load(std::memory_order_acquire);
  // POSIX readers cannot deny external writers. Recheck on the non-RT clock
  // while a plan waits for its boundary; no filesystem calls enter render().
  if ((phase == AutoMixGeneration::Ready || phase == AutoMixGeneration::Armed) &&
      (!ta_am_source_valid(autoMix_->lease[0]) || !ta_am_source_valid(autoMix_->lease[1]) ||
       !autoMix_->outgoing->sourceUnchanged() || !autoMix_->fallback->sourceUnchanged())) {
    cancelAutoMixLocked("source_changed_or_identity_unavailable"); return;
  }
  if (autoMix_->state.load() != AutoMixGeneration::Preparing) return;
  const auto state = ta_am_job_status(autoMix_->job);
  autoMixDecodeMs_ = ta_am_job_elapsed_ms(autoMix_->job, 1) + ta_am_job_elapsed_ms(autoMix_->job, 2);
  autoMixPrepareMs_ = ta_am_job_elapsed_ms(autoMix_->job, 3);
  if (state == TA_AM_JOB_PREPARING) return;
  if (state != TA_AM_JOB_READY || !(autoMix_->prepared = ta_am_job_take(autoMix_->job))) {
    const std::string why = ta_am_job_reason(autoMix_->job);
    cancelAutoMixLocked(why.empty() ? "preparation_cancelled" : why); return;
  }
  ta_am_job_destroy(autoMix_->job); autoMix_->job = nullptr;
  const auto* spec = ta_am_prepared_spec(autoMix_->prepared);
  if (renderedFrames_.load() >= spec->current_start || activeStream_ != autoMix_->outgoing ||
      preloadStream_ != autoMix_->fallback || autoMixRevision_ != spec->binding.queue_revision) {
    cancelAutoMixLocked("preparation_missed_boundary"); return;
  }
  if (!autoMix_->materialFallback.empty()) autoMixReason_ = autoMix_->materialFallback;
  autoMix_->state.store(AutoMixGeneration::Ready, std::memory_order_release);
}
bool AudioPipeline::submitAutoMix(uint64_t id, std::string* error) {
  pollAutoMix();
  std::lock_guard lock(mutex_);
  if (!autoMix_ || autoMix_->binding.plan_id != id || autoMix_->state.load() != AutoMixGeneration::Ready ||
      renderedFrames_.load() >= ta_am_prepared_spec(autoMix_->prepared)->current_start ||
      requestedRenderDspEpoch_.load() != autoMix_->binding.format_revision ||
      appliedRenderDspEpoch_.load() != autoMix_->binding.format_revision) {
    if (error) *error = "stale_or_unready_plan"; return false;
  }
  if (!ta_am_source_valid(autoMix_->lease[0]) || !ta_am_source_valid(autoMix_->lease[1]) ||
      !autoMix_->outgoing->sourceUnchanged() || !autoMix_->fallback->sourceUnchanged()) {
    cancelAutoMixLocked("source_changed_or_identity_unavailable");
    if (error) *error = "source_changed_or_identity_unavailable";
    return false;
  }
  autoMix_->state.store(AutoMixGeneration::Armed, std::memory_order_release);
  autoMixOutputFrame_.store(0); autoMixNextSourceFrame_.store(0);
  renderAutoMix_.store(autoMix_.get(), std::memory_order_release);
  return true;
}

AudioPipeline::AudioPipeline()
    : dspChain_(std::make_unique<DspChain>()),
      preloadDspChain_(std::make_unique<DspChain>()) {
  // The transaction commit below must not allocate after graph preparation
  // succeeds. Keeping this fixed-capacity retirement window reserved makes
  // the ownership hand-off deterministic.
  renderDspGraphs_.reserve(kMaxRenderDspGraphGenerations);
  // activeDspChainLocked() can return either chain, so both have to observe the same
  // realtime convolver telemetry.
  if (dspChain_ && preloadDspChain_) {
    preloadDspChain_->setConvolverRealtimeState(dspChain_->convolverRealtimeState());
  }
}

// In all three slots, reading any new relaxed payload store pairs the writer's
// release fence with the reader's acquire fence. The closing sequence check
// must then see at least the odd increment that started that publication.
void AudioPipeline::LatestControlCommandSlot::publish(const ControlCommand& command) noexcept {
  // Volume and PlaybackRate share this coalescing slot. Callers must snapshot both
  // fields on the command so a later Volume publish cannot reset rate to 1.0.
  sequence.fetch_add(1, std::memory_order_acq_rel);
  std::atomic_thread_fence(std::memory_order_release);
  volumeBits.store(doubleBits(command.volume), std::memory_order_relaxed);
  playbackRateBits.store(doubleBits(command.playbackRate), std::memory_order_relaxed);
  type.store(static_cast<uint8_t>(command.type), std::memory_order_relaxed);
  revision.store(command.revision, std::memory_order_relaxed);
  sequence.fetch_add(1, std::memory_order_release);
}

bool AudioPipeline::LatestControlCommandSlot::read(ControlCommand* command) const noexcept {
  if (!command) return false;
  const uint64_t before = sequence.load(std::memory_order_acquire);
  if ((before & 1U) != 0U) return false;
  ControlCommand snapshot;
  snapshot.type = static_cast<ControlCommandType>(type.load(std::memory_order_relaxed));
  snapshot.volume = doubleFromBits(volumeBits.load(std::memory_order_relaxed));
  snapshot.playbackRate = doubleFromBits(playbackRateBits.load(std::memory_order_relaxed));
  snapshot.revision = revision.load(std::memory_order_relaxed);
  std::atomic_thread_fence(std::memory_order_acquire);
  const uint64_t after = sequence.load(std::memory_order_acquire);
  if (before != after || (after & 1U) != 0U) return false;
  *command = snapshot;
  return snapshot.revision != 0;
}

void AudioPipeline::LatestRoutingCommandSlot::publish(const ControlCommand& command) noexcept {
  sequence.fetch_add(1, std::memory_order_acq_rel);
  std::atomic_thread_fence(std::memory_order_release);
  routingMode.store(static_cast<uint32_t>(command.routingMode), std::memory_order_relaxed);
  centerGainBits.store(floatBits(command.upmix.centerGain), std::memory_order_relaxed);
  lfeGainBits.store(floatBits(command.upmix.lfeGain), std::memory_order_relaxed);
  lfeLowpassHzBits.store(floatBits(command.upmix.lfeLowpassHz), std::memory_order_relaxed);
  surroundGainBits.store(floatBits(command.upmix.surroundGain), std::memory_order_relaxed);
  sideGainBits.store(floatBits(command.upmix.sideGain), std::memory_order_relaxed);
  surroundDelayMsBits.store(floatBits(command.upmix.surroundDelayMs), std::memory_order_relaxed);
  sequence.fetch_add(1, std::memory_order_release);
}

bool AudioPipeline::LatestRoutingCommandSlot::read(ControlCommand* command) const noexcept {
  if (!command) return false;
  const uint64_t before = sequence.load(std::memory_order_acquire);
  if ((before & 1U) != 0U) return false;

  ControlCommand snapshot;
  snapshot.type = ControlCommandType::Routing;
  snapshot.routingMode = static_cast<ChannelRoutingMode>(routingMode.load(std::memory_order_relaxed));
  snapshot.upmix.centerGain = floatFromBits(centerGainBits.load(std::memory_order_relaxed));
  snapshot.upmix.lfeGain = floatFromBits(lfeGainBits.load(std::memory_order_relaxed));
  snapshot.upmix.lfeLowpassHz = floatFromBits(lfeLowpassHzBits.load(std::memory_order_relaxed));
  snapshot.upmix.surroundGain = floatFromBits(surroundGainBits.load(std::memory_order_relaxed));
  snapshot.upmix.sideGain = floatFromBits(sideGainBits.load(std::memory_order_relaxed));
  snapshot.upmix.surroundDelayMs = floatFromBits(surroundDelayMsBits.load(std::memory_order_relaxed));

  std::atomic_thread_fence(std::memory_order_acquire);
  const uint64_t after = sequence.load(std::memory_order_acquire);
  if (before != after || (after & 1U) != 0U) return false;
  snapshot.revision = after;
  *command = snapshot;
  return after != 0;
}

void AudioPipeline::LatestDspGraphCommandSlot::publish(const ControlCommand& command) noexcept {
  sequence.fetch_add(1, std::memory_order_acq_rel);
  std::atomic_thread_fence(std::memory_order_release);
  revision.store(command.revision, std::memory_order_relaxed);
  dspEpoch.store(command.dspEpoch, std::memory_order_relaxed);
  activeGraphBits.store(pointerBits(command.activeDspGraph), std::memory_order_relaxed);
  preloadGraphBits.store(pointerBits(command.preloadDspGraph), std::memory_order_relaxed);
  gaplessEnabled.store(command.gaplessEnabled, std::memory_order_relaxed);
  crossfadeSecondsBits.store(doubleBits(command.crossfadeSeconds), std::memory_order_relaxed);
  sequence.fetch_add(1, std::memory_order_release);
}

bool AudioPipeline::LatestDspGraphCommandSlot::read(ControlCommand* command) const noexcept {
  if (!command) return false;
  const uint64_t before = sequence.load(std::memory_order_acquire);
  if ((before & 1U) != 0U) return false;

  ControlCommand snapshot;
  snapshot.type = ControlCommandType::DspGraph;
  snapshot.revision = revision.load(std::memory_order_relaxed);
  snapshot.dspEpoch = dspEpoch.load(std::memory_order_relaxed);
  snapshot.activeDspGraph = pointerFromBits<DspChain>(activeGraphBits.load(std::memory_order_relaxed));
  snapshot.preloadDspGraph = pointerFromBits<DspChain>(preloadGraphBits.load(std::memory_order_relaxed));
  snapshot.gaplessEnabled = gaplessEnabled.load(std::memory_order_relaxed);
  snapshot.crossfadeSeconds = doubleFromBits(crossfadeSecondsBits.load(std::memory_order_relaxed));

  std::atomic_thread_fence(std::memory_order_acquire);
  const uint64_t after = sequence.load(std::memory_order_acquire);
  if (before != after || (after & 1U) != 0U || snapshot.dspEpoch == 0) return false;
  *command = snapshot;
  return true;
}

AudioPipeline::~AudioPipeline() {
  stop();
}

std::shared_ptr<AudioPipeline::DecodeStream> AudioPipeline::makeDecodeStream(std::shared_ptr<const SeekableInputFactory> factory) {
  auto stream = std::shared_ptr<DecodeStream>(
      new DecodeStream(),
      [](DecodeStream* stream) {
        decodeStreamReaper().retire(std::unique_ptr<DecodeStream>(stream));
      });
  stream->inputFactory = std::move(factory);
  return stream;
}

AudioPipeline::DecodeStreamReaper& AudioPipeline::decodeStreamReaper() {
  // Deliberately never destroyed. On Windows the loader kills every thread except
  // the one calling ExitProcess before it runs DLL_PROCESS_DETACH, so a static
  // destructor here would try to reap a thread that is already gone: worker.join()
  // returns immediately, but the worker died inside cv.wait() without releasing its
  // waiter slot, and pthread_cond_destroy then blocks on that semaphore forever.
  // Reaping decode streams at process exit buys nothing -- the OS reclaims the file
  // handles and decoder contexts either way -- so leaking the reaper is the fix.
  static DecodeStreamReaper* const reaper = new DecodeStreamReaper();
  return *reaper;
}

bool AudioPipeline::retireDecodeStreamLocked(std::shared_ptr<DecodeStream> stream) {
  if (!stream) return true;
  stream->requestStop("stream_retired");
  // Every caller has already withdrawn this stream's raw pointer from
  // renderActiveStream_ / renderPreloadStream_ on this thread, so that store is
  // sequenced before this release increment. A render callback that later
  // acquires an epoch >= this value therefore loads the replacement pointers,
  // and once it publishes that epoch as its ACK the stream is unreachable from
  // the audio thread. Before this epoch gate, reclamation waited for the whole
  // pipeline to reach Stopped, so every EOF auto-next / manual skip during a
  // long listening session parked a live decoder plus a 2 s ring buffer here.
  const uint64_t epoch = retiredStreamEpoch_.fetch_add(1, std::memory_order_acq_rel) + 1;
  if (retiredStreamCount_ >= retiredStreams_.size()) {
    deferredRetiredStreams_.push_back(RetiredDecodeStream{std::move(stream), epoch});
    return true;
  }
  retiredStreams_[retiredStreamCount_++] = RetiredDecodeStream{std::move(stream), epoch};
  return true;
}

size_t AudioPipeline::takeReclaimableRetiredStreamsLocked(
    std::array<std::shared_ptr<DecodeStream>, kRetiredStreamSlots>& retired,
    std::vector<std::shared_ptr<DecodeStream>>& deferred) const {
  // Stopped means stopUnlocked() nulled the render pointers and the callback
  // no longer dereferences streams, so everything is reclaimable regardless of
  // ACK progress (the backend may already have ceased calling us).
  const bool stopped = renderState_.load(std::memory_order_acquire) == PipelineState::Stopped;
  const uint64_t acked = renderAckedStreamEpoch_.load(std::memory_order_acquire);
  const auto reclaimable = [stopped, acked](const RetiredDecodeStream& entry) {
    return stopped || entry.epoch <= acked;
  };

  size_t retiredCount = 0;
  size_t kept = 0;
  for (size_t i = 0; i < retiredStreamCount_; ++i) {
    if (reclaimable(retiredStreams_[i])) {
      retired[retiredCount++] = std::move(retiredStreams_[i].stream);
      retiredStreams_[i] = {};
    } else {
      if (kept != i) {
        retiredStreams_[kept] = std::move(retiredStreams_[i]);
        retiredStreams_[i] = {};
      }
      ++kept;
    }
  }
  retiredStreamCount_ = kept;

  if (!deferredRetiredStreams_.empty()) {
    size_t keptDeferred = 0;
    for (size_t i = 0; i < deferredRetiredStreams_.size(); ++i) {
      if (reclaimable(deferredRetiredStreams_[i])) {
        deferred.push_back(std::move(deferredRetiredStreams_[i].stream));
      } else {
        if (keptDeferred != i) deferredRetiredStreams_[keptDeferred] = std::move(deferredRetiredStreams_[i]);
        ++keptDeferred;
      }
    }
    deferredRetiredStreams_.resize(keptDeferred);
    if (keptDeferred == 0) deferredRetiredStreams_.shrink_to_fit();
  }
  return retiredCount;
}

void AudioPipeline::cleanupRetiredDecodeStreams() const {
  std::array<std::shared_ptr<DecodeStream>, kRetiredStreamSlots> retired;
  std::vector<std::shared_ptr<DecodeStream>> deferred;
  size_t retiredCount = 0;
  {
    std::lock_guard lock(mutex_);
    retiredCount = takeReclaimableRetiredStreamsLocked(retired, deferred);
  }
  // stop() joins the decode thread and frees the decoder; it runs on this
  // control/clock thread with mutex_ released, never inside the audio callback.
  for (size_t i = 0; i < retiredCount; ++i) {
    if (retired[i]) retired[i]->stop();
  }
  for (const auto& stream : deferred) {
    if (stream) stream->stop();
  }
}

void AudioPipeline::tryCleanupRetiredDecodeStreams() const {
  std::array<std::shared_ptr<DecodeStream>, kRetiredStreamSlots> retired;
  std::vector<std::shared_ptr<DecodeStream>> deferred;
  size_t retiredCount = 0;
  {
    std::unique_lock lock(mutex_, std::try_to_lock);
    if (!lock.owns_lock()) return;
    retiredCount = takeReclaimableRetiredStreamsLocked(retired, deferred);
  }
  for (size_t i = 0; i < retiredCount; ++i) {
    if (retired[i]) retired[i]->stop();
  }
  for (const auto& stream : deferred) {
    if (stream) stream->stop();
  }
}

size_t AudioPipeline::retiredDecodeStreamCountForTests() const {
  std::lock_guard lock(mutex_);
  return retiredStreamCount_ + deferredRetiredStreams_.size();
}

void AudioPipeline::setBackendFactoryForTests(BackendFactory factory) {
  backendFactoryOverride() = std::move(factory);
}

TAE_Result AudioPipeline::play(
    const std::string& source,
    double startTimeSeconds,
    const std::string& backendId,
    const std::string& deviceId,
    double volume,
    const std::string& dspConfigJson,
    std::string* error) {
  return playInternal(
      makeManualItem(source),
      std::nullopt,
      startTimeSeconds,
      backendId,
      deviceId,
      volume,
      dspConfigJson,
      false,
      true,
      true,
      {},
      {},
      error);
}

TAE_Result AudioPipeline::play(
    const QueueItem& item,
    const std::optional<QueueItem>& upcomingItem,
    double startTimeSeconds,
    const std::string& backendId,
    const std::string& deviceId,
    double volume,
    const std::string& dspConfigJson,
    bool gaplessEnabled,
    std::string* error, bool initiallyPaused) {
  return playInternal(
      item,
      upcomingItem,
      startTimeSeconds,
      backendId,
      deviceId,
      volume,
      dspConfigJson,
      gaplessEnabled,
      true,
      true,
      {},
      {},
      error, initiallyPaused);
}

TAE_Result AudioPipeline::playInternal(
    const QueueItem& item,
    const std::optional<QueueItem>& upcomingItem,
    double startTimeSeconds,
    const std::string& backendId,
    const std::string& deviceId,
    double volume,
    const std::string& dspConfigJson,
    bool gaplessEnabled,
    bool allowNativeDsd,
    bool allowDop,
    const std::string& forcedDsdFallbackReason,
    const std::optional<NativeDsdRuntimeFacts>& forcedNativeDsdFallbackFacts,
    std::string* error, bool initiallyPaused) {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    if (currentItem_.queueEntryId != item.queueEntryId || !sameQueueSegment(currentItem_, item))
      clearLoopRange();
  }
  stop();
  if (item.source.empty()) return TAE_RESULT_INVALID_ARGUMENT;
  const double requestedPlaybackVolume = std::clamp(volume, 0.0, 1.0);
  if (std::abs(loadAtomicDouble(requestedVolumeBits_, std::memory_order_acquire) - requestedPlaybackVolume) >
      kUnityVolumeEpsilon) {
    setVolume(requestedPlaybackVolume);
  }
  const double requestedPlaybackRate =
      loadAtomicDouble(requestedPlaybackRateBits_, std::memory_order_acquire);

  OutputConfig outputConfig;
  std::string dspGraphJson;
  {
    std::lock_guard lock(mutex_);
    outputConfig = outputConfig_;
    dspGraphJson = dspGraphJson_;
  }

  const DspConfig requestedDspConfig = DspChain::parseConfigJson(dspConfigJson);
  const bool networkPcm = backendId == "bridge-pcm";
  const bool networkOutput = networkPcm || backendId == "bridge-stream";
  // Network output must never discover/reroute to a local DSD device. Its
  // negotiated wire format is PCM even when the saved local profile is DSD.
  if (networkOutput) outputConfig.pcmToDsdMode = PcmToDsdMode::Off;
  const DspOutputStageRequest outputStageRequest = outputStageRequestFromGraphJson(dspGraphJson);
  // The DSD routes are decided against the graph that will run, not the legacy
  // module toggles that ride along with it.
  const std::optional<bool> graphProcessingActive = graphStateProcessingActive(dspGraphJson);
  const bool processingRequiresPcm =
      dspConfigProcessingRequiresPcm(
          requestedDspConfig, outputConfig, requestedPlaybackVolume, requestedPlaybackRate,
          graphProcessingActive);

  if (outputConfig.usbPcmPassthrough && (backendId != "oboe" || processingRequiresPcm ||
      outputConfig.continuityFirst || outputConfig.sampleRateFamilySync ||
      outputConfig.pcmToDsdMode != PcmToDsdMode::Off ||
      requestedAutoMixMode_.load(std::memory_order_acquire) != TA_AM_OFF)) {
    if (error) *error = "USB 原样 PCM 需要原速、单位增益、无处理的 Android PCM 输出";
    return TAE_RESULT_INVALID_ARGUMENT;
  }
  crossfadeMixActive_ = false;
  crossfadeFramesProcessed_ = 0;
  crossfadeTotalFrames_ = 0;

  std::optional<DsdStreamInfo> dsdProbe;
  std::string dsdProbeError;
  const bool namedDsdSource = sourceLooksDsfOrDff(item.source) ||
      sacdIsoExtensionOf(parseSacdSource(item.source).path) == "iso";
  if (namedDsdSource || item.source.rfind("content://", 0) == 0) {
    // DST-compressed sources (SACD ISO areas, DSDIFF 'DST ' form) only open
    // through the DSD-preserving provider; the probe needs the same decoder
    // the playback paths get, or those tracks never reach the DSD routes.
    auto probeDstProvider = createDefaultSacdDstDecoderProvider();
    DsdReader probe;
    probe.setInputFactory(std::atomic_load(&inputFactory_));
    probe.setDstDecoderProvider(probeDstProvider.get());
    if (probe.open(item.source, &dsdProbeError)) {
      dsdProbe = probe.streamInfo();
    }
  }
  if (!dsdProbe.has_value() && !dsdProbeError.empty() && namedDsdSource) {
    // Without the probe neither DSD route is attempted; this event is the only
    // durable record of why (e.g. an unreadable source path).
    DiagnosticLog::instance().append(DiagLevel::Error, "dsd_probe_failed", dsdProbeError,
                                     "{\"source\":\"" + json_utils::escape(item.source) + "\"}");
  }

  // DSD compatibility route. When enabled, DSD (and optionally PCM->DSD
  // upconversion) leaves over a different backend/device than the regular PCM
  // output, so a DAC whose own ASIO driver refuses DSD sample types can still
  // reach a registered DSD-capable proxy driver. Empty fields inherit the main
  // route; the engine never inspects which proxy this is.
  const DsdRouteOverride& dsdRoute = requestedDspConfig.dsdRoute;
  const bool dsdRouteActive = !networkOutput && dsdRouteOverrideTargetsDistinctRoute(dsdRoute);
  const std::string dsdBackendId =
      dsdRouteActive && !dsdRoute.backendId.empty() ? dsdRoute.backendId : backendId;
  const std::string dsdDeviceId =
      dsdRouteActive && !dsdRoute.deviceId.empty() ? dsdRoute.deviceId : deviceId;

  // ASIO capability alone does not associate a driver (or its proxy's target)
  // with the selected endpoint. Only an explicit DSD route may change devices.
  const bool dsdRouteRetriesMainRoute =
      dsdRouteActive && !dsdRoute.strictPassthrough &&
      (dsdBackendId != backendId || dsdDeviceId != deviceId);

  const bool canTryDop = allowDop &&
                         shouldAttemptDopForCurrentConfig(
                             requestedDspConfig,
                             outputConfig,
                             dsdProbe,
                             requestedPlaybackVolume,
                             dsdBackendId,
                             graphProcessingActive);
  const bool canTryNativeDsd =
      allowNativeDsd && shouldAttemptNativeDsdForCurrentConfig(
                            requestedDspConfig,
                            outputConfig,
                            dsdProbe,
                            requestedPlaybackVolume,
                            dsdBackendId,
                            graphProcessingActive);
  if (const char* tracePath = std::getenv("TAE_ASIO_TRACE_PATH");
      tracePath != nullptr && tracePath[0] != '\0') {
    if (std::ofstream trace(tracePath, std::ios::app); trace) {
      const double tracePlaybackRate = loadAtomicDouble(requestedPlaybackRateBits_);
      trace << "DSD route decision"
            << " backend=" << backendId << " dsdBackend=" << dsdBackendId
            << " mode=" << static_cast<int>(requestedDspConfig.dsdOutputMode)
            << " volume=" << requestedPlaybackVolume << " rate=" << tracePlaybackRate
            << " routingMode=" << static_cast<int>(outputConfig.routingMode)
            << " processingRequiresPcm="
            << dspConfigProcessingRequiresPcm(
                   requestedDspConfig, outputConfig, requestedPlaybackVolume, tracePlaybackRate,
                   graphProcessingActive)
            << " graphProcessingActive="
            << (graphProcessingActive.has_value() ? (*graphProcessingActive ? "1" : "0") : "unset")
            << " allowNativeDsd=" << allowNativeDsd << " canTryNativeDsd=" << canTryNativeDsd
            << " allowDop=" << allowDop << " canTryDop=" << canTryDop
            << " dsdRate=" << (dsdProbe.has_value() ? dsdProbe->dsdRate : 0)
            << " probeError=" << dsdProbeError << '\n';
    }
  }
  if (namedDsdSource || dsdProbe.has_value()) {
    const bool routeAllowed = canTryNativeDsd || canTryDop;
    const int dsdRate = dsdProbe.has_value() ? dsdProbe->dsdRate : 0;
    const double decisionRate = loadAtomicDouble(requestedPlaybackRateBits_);
    const std::string summary =
        "backend=" + backendId + " dsdBackend=" + dsdBackendId +
        " mode=" + std::to_string(static_cast<int>(requestedDspConfig.dsdOutputMode)) +
        " rate=" + std::to_string(decisionRate) + " canTryNativeDsd=" +
        (canTryNativeDsd ? "1" : "0") + " canTryDop=" + (canTryDop ? "1" : "0") +
        " dsdRate=" + std::to_string(dsdRate) + " graphProcessingActive=" +
        (graphProcessingActive.has_value() ? (*graphProcessingActive ? "1" : "0") : "unset");
    DiagnosticLog::instance().append(
        routeAllowed ? DiagLevel::Info : DiagLevel::Warning, "dsd_route_decision",
        dsdProbeError.empty() ? summary : summary + " probeError=" + dsdProbeError,
        "{\"backend\":\"" + json_utils::escape(backendId) + "\",\"dsdBackend\":\"" +
            json_utils::escape(dsdBackendId) + "\",\"mode\":" +
            std::to_string(static_cast<int>(requestedDspConfig.dsdOutputMode)) +
            ",\"volume\":" + std::to_string(requestedPlaybackVolume) +
            ",\"playbackRate\":" + std::to_string(decisionRate) +
            ",\"allowNativeDsd\":" + (allowNativeDsd ? "true" : "false") +
            ",\"canTryNativeDsd\":" + (canTryNativeDsd ? "true" : "false") +
            ",\"allowDop\":" + (allowDop ? "true" : "false") +
            ",\"canTryDop\":" + (canTryDop ? "true" : "false") +
            ",\"dsdRate\":" + std::to_string(dsdRate) + ",\"graphProcessingActive\":" +
            (graphProcessingActive.has_value() ? (*graphProcessingActive ? "true" : "false") : "null") +
            ",\"probeError\":\"" + json_utils::escape(dsdProbeError) + "\"}");
  }

  std::shared_ptr<DecodeStream> active;
  std::unique_ptr<IOutputBackend> output;
  AudioFormat outputFormat;
  bool dopPath = false;
  bool nativeDsdPath = false;
  std::string nativeAttemptError;
  std::string dopAttemptError;
  std::optional<NativeDsdRuntimeFacts> attemptedNativeDsdFacts = forcedNativeDsdFallbackFacts;

  const auto tryNativeDsdRoute = [&](const std::string& routeBackendId, const std::string& routeDeviceId,
                                     int targetRate) {
    auto nativeActive = makeDecodeStream(std::atomic_load(&inputFactory_));
    nativeActive->setTargetDsdRate(targetRate);
    if (nativeActive->openNativeDsdSource(item, &nativeAttemptError)) {
      output = backendFactoryOverride() ? backendFactoryOverride()(routeBackendId)
                                        : createOutputBackend(routeBackendId, &nativeAttemptError);
      if (output) output->setUsbDirectHost(usbDirectHost_);
      if (!output) {
        if (nativeAttemptError.empty()) {
          nativeAttemptError = "请求的音频输出后端不可用：" + routeBackendId;
        }
      } else if (!output->setOutputConfig(outputConfig, &nativeAttemptError)) {
        output.reset();
      } else {
        DsdStreamInfo targetInfo = dsdProbe.value();
        const int baseRate = targetInfo.dsdRate > 0 ? targetInfo.dsdSampleRate / targetInfo.dsdRate : 0;
        targetInfo.dsdRate = targetRate;
        targetInfo.dsdSampleRate = baseRate * targetRate;
        AudioFormat requested = nativeDsdFormatForStream(targetInfo);
        if (output->open(routeDeviceId, requested, &nativeAttemptError)) {
          outputFormat = output->outputFormat();
          const NativeDsdRuntimeFacts nativeFacts = output->nativeDsdRuntimeFacts();
          if (nativeDsdOutputMatchesRequested(outputFormat, requested, nativeFacts) &&
              nativeActive->configure(outputFormat, startTimeSeconds, &nativeAttemptError)) {
            active = nativeActive;
            nativeDsdPath = true;
          } else {
            if (nativeAttemptError.empty()) {
              nativeAttemptError = nativeFacts.reason.empty()
                                       ? "ASIO runtime format did not match the requested Native DSD stream"
                                       : nativeFacts.reason;
            }
            attemptedNativeDsdFacts = buildNativeDsdAttemptFacts(requested, nativeFacts, nativeAttemptError);
            output->close();
            output.reset();
          }
        } else {
          attemptedNativeDsdFacts =
              buildNativeDsdAttemptFacts(requested, output->nativeDsdRuntimeFacts(), nativeAttemptError);
          output.reset();
        }
      }
    }
  };

  // True once the compatibility route actually carried the stream, so status can
  // report the real wire path instead of the configured intent.
  bool dsdRouteOverrideUsed = false;
  std::string dsdRouteOverrideError;

  const auto tryDopRoute = [&](const std::string& routeBackendId, const std::string& routeDeviceId,
                               int targetRate) {
    auto dopActive = makeDecodeStream(std::atomic_load(&inputFactory_));
    dopActive->setTargetDsdRate(targetRate);
    if (dopActive->openDsdSource(item, &dopAttemptError)) {
      output = backendFactoryOverride() ? backendFactoryOverride()(routeBackendId)
                                        : createOutputBackend(routeBackendId, &dopAttemptError);
      if (output) output->setUsbDirectHost(usbDirectHost_);
      if (!output) {
        if (dopAttemptError.empty()) {
          dopAttemptError = "请求的音频输出后端不可用：" + routeBackendId;
        }
      } else if (!output->setOutputConfig(outputConfig, &dopAttemptError)) {
        output.reset();
      } else {
        const int baseRate = dsdProbe->dsdRate > 0 ? dsdProbe->dsdSampleRate / dsdProbe->dsdRate : 0;
        const int targetSampleRate = baseRate * targetRate;
        AudioFormat requested =
            dopCarrierFormatForDsd(targetRate, targetSampleRate, dsdProbe->channelCount).value();
        requested.sampleFormat = AudioSampleFormat::Int24Interleaved;
        if (output->open(routeDeviceId, requested, &dopAttemptError)) {
          outputFormat = output->outputFormat();
          if (formatCanCarryDop(outputFormat, targetRate, targetSampleRate, dsdProbe->channelCount) &&
              dopActive->configure(outputFormat, startTimeSeconds, &dopAttemptError)) {
            active = dopActive;
            dopPath = true;
          } else {
            if (!formatCanCarryDop(outputFormat, targetRate, targetSampleRate, dsdProbe->channelCount)) {
              // The driver answered, but not with a DoP carrier. Record the
              // negotiated format so the fallback report names the concrete
              // blocker instead of a bare "could not prove passthrough".
              // Keep the "DoP carrier mismatch" prefix for the reason-code map.
              dopAttemptError = "DoP carrier mismatch: backend negotiated " +
                                sampleFormatToString(outputFormat.sampleFormat) + " " +
                                std::to_string(outputFormat.sampleRate) + " Hz x" +
                                std::to_string(outputFormat.channelCount) + " instead of int24 " +
                                std::to_string(requested.sampleRate) + " Hz x" +
                                std::to_string(requested.channelCount);
            } else if (dopAttemptError.empty()) {
              dopAttemptError = "DoP carrier negotiated but decoder configure failed";
            }
            output->close();
            output.reset();
          }
        } else {
          output.reset();
        }
      }
    }
  };

  const std::vector<int> rateCandidates = dsdProbe.has_value()
                                              ? dsdRateCandidates(
                                                    dsdProbe->dsdRate, requestedDspConfig.dsdRatePolicy)
                                              : std::vector<int>{};
  for (const int targetRate : rateCandidates) {
    if (canTryNativeDsd && !active) {
      nativeAttemptError.clear();
      tryNativeDsdRoute(dsdBackendId, dsdDeviceId, targetRate);
      if (active && dsdRouteActive) dsdRouteOverrideUsed = true;
      if (!active && dsdRouteRetriesMainRoute) {
        dsdRouteOverrideError = nativeAttemptError;
        nativeAttemptError.clear();
        if (shouldAttemptNativeDsdForCurrentConfig(
                requestedDspConfig, outputConfig, dsdProbe, requestedPlaybackVolume, backendId,
                graphProcessingActive)) {
          tryNativeDsdRoute(backendId, deviceId, targetRate);
        }
        if (!active && nativeAttemptError.empty()) nativeAttemptError = dsdRouteOverrideError;
      }
    }
    if (canTryDop && !active) {
      dopAttemptError.clear();
      tryDopRoute(dsdBackendId, dsdDeviceId, targetRate);
      if (active && dsdRouteActive) dsdRouteOverrideUsed = true;
      if (!active && dsdRouteRetriesMainRoute) {
        const std::string overrideDopError = dopAttemptError;
        dopAttemptError.clear();
        if (shouldAttemptDopForCurrentConfig(
                requestedDspConfig, outputConfig, dsdProbe, requestedPlaybackVolume, backendId,
                graphProcessingActive)) {
          tryDopRoute(backendId, deviceId, targetRate);
        }
        if (!active && dopAttemptError.empty()) dopAttemptError = overrideDopError;
      }
    }
    if (active) break;
  }

  // Strict passthrough and exact policy never degrade silently to PCM.
  // Report the real reason instead of opening a PCM stream behind their back.
  const bool strictDsdRatePolicy = requestedDspConfig.dsdRatePolicy == DsdRatePolicy::Exact;
  if (!active && dsdProbe.has_value() &&
      ((dsdRoute.enabled && dsdRoute.strictPassthrough) || strictDsdRatePolicy) &&
      !dsdOutputModePrefersPcm(requestedDspConfig.dsdOutputMode)) {
    if (error) {
      const std::string detail = !nativeAttemptError.empty()
                                     ? nativeAttemptError
                                     : (!dopAttemptError.empty() ? dopAttemptError : "设备未确认 DSD 直通能力");
      *error = "DSD 严格倍率策略：无法建立请求的 DSD 输出（" + detail + "）";
    }
    return TAE_RESULT_BACKEND_UNAVAILABLE;
  }

  bool pcmToDsdPath = false;
  std::string pcmToDsdFallbackReason;
  if (!active) {
    active = makeDecodeStream(std::atomic_load(&inputFactory_));
    if (!active->openSource(item, error)) {
      return TAE_RESULT_BACKEND_UNAVAILABLE;
    }

    AudioFormat requestedPcmFormat =
        active->stream.isDsd ? pcmFallbackRequestFormat(active->stream, dsdProbe) : active->stream.sourceFormat;

    // The graph's output stage is materialized by FFmpeg/libswresample before the
    // output backend opens. Native DSD and DoP stay untouched unless the manager
    // has already performed the explicit PCM-fallback transition.
    if (outputStageRequest.targetSampleRate > 0 &&
        (!active->stream.isDsd || outputStageRequest.dsdPcmFallbackApplied)) {
      requestedPcmFormat.sampleRate = outputStageRequest.targetSampleRate;
    }
    if (outputConfig.continuityFirst && !active->stream.isDsd) {
      if (outputConfig.pcmToDsdMode != PcmToDsdMode::Off || outputConfig.routingMode != ChannelRoutingMode::Auto) {
        if (error) *error = "连续优先需要自动声道路由且关闭 PCM 转 DSD";
        return TAE_RESULT_INVALID_ARGUMENT;
      }
      requestedPcmFormat.sampleRate = outputConfig.continuitySampleRate;
      requestedPcmFormat.channelCount = 2;
      requestedPcmFormat.channelMask = 0x3;
      requestedPcmFormat.bitDepth = 32;
      requestedPcmFormat.sampleFormat = AudioSampleFormat::Float32Interleaved;
    }

    if (!active->stream.isDsd) {
      if (outputConfig.sampleRateFamilySync && outputStageRequest.targetSampleRate > 0) {
        if (error) *error = "家族同步不能与固定采样率同时启用";
        return TAE_RESULT_INVALID_ARGUMENT;
      }
      const auto rate = selectPcmSampleRate(active->stream.sourceFormat.sampleRate, requestedPcmFormat.sampleRate,
          outputConfig, outputStageRequest.targetSampleRate > 0 && !outputConfig.continuityFirst);
      if (!rate) {
        if (error) *error = "PCM 采样率与设备能力或允许集合不兼容";
        return TAE_RESULT_INVALID_ARGUMENT;
      }
      requestedPcmFormat.sampleRate = *rate;
    }

    switch (outputConfig.routingMode) {
      case ChannelRoutingMode::MonoToStereo:
      case ChannelRoutingMode::Stereo:
        requestedPcmFormat.channelCount = 2;
        requestedPcmFormat.channelMask = 0x3;
        break;
      case ChannelRoutingMode::StereoTo51:
        requestedPcmFormat.channelCount = 6;
        requestedPcmFormat.channelMask = 0x3f;
        break;
      case ChannelRoutingMode::StereoTo71:
        requestedPcmFormat.channelCount = 8;
        requestedPcmFormat.channelMask = 0x63f;
        break;
      default:
        break;
    }

    const int pcmToDsdMultiplier =
        !active->stream.isDsd ? pcmToDsdModeRateMultiplier(outputConfig.pcmToDsdMode) : 0;
    bool wantPcmToDsd = pcmToDsdMultiplier > 0;
    if (wantPcmToDsd) {
      PcmToDsdModulatorConfig config;
      config.inputSampleRate = requestedPcmFormat.sampleRate;
      config.channelCount = requestedPcmFormat.channelCount;
      config.targetDsdRate = pcmToDsdMultiplier;
      if (!allowNativeDsd && !allowDop) {
        // A rejected carrier has already been tried. Do not reopen it recursively.
        pcmToDsdFallbackReason = forcedDsdFallbackReason;
        wantPcmToDsd = false;
      } else if (std::abs(requestedPlaybackRate - 1.0) > kUnityVolumeEpsilon) {
        pcmToDsdFallbackReason = "playback_rate_not_unity";
        wantPcmToDsd = false;
      } else if (!pcmToDsdModulator_.configure(config, &pcmToDsdFallbackReason)) {
        wantPcmToDsd = false;
      }
    }

    // PCM->DSD upconversion is a DSD wire path, so it honors the compatibility
    // route when the user opted in. Plain PCM always stays on the main route.
    const bool pcmToDsdUsesOverride =
        wantPcmToDsd && dsdRouteActive && dsdRoute.applyToPcmToDsd;
    const std::string pcmStageBackendId = pcmToDsdUsesOverride ? dsdBackendId : backendId;
    const std::string pcmStageDeviceId = pcmToDsdUsesOverride ? dsdDeviceId : deviceId;

    const auto createPcmStageBackend = [&](const std::string& routeBackendId) -> bool {
      output = backendFactoryOverride() ? backendFactoryOverride()(routeBackendId)
                                        : createOutputBackend(routeBackendId, error);
      if (!output) {
        if (error && error->empty()) *error = "请求的音频输出后端不可用：" + routeBackendId;
        return false;
      }
      output->setUsbPcmPolicy(usbPcmPolicy_);
      output->setUsbDirectHost(usbDirectHost_);
      return output->setOutputConfig(wantPcmToDsd ? dsdWireConfig(outputConfig) : outputConfig, error);
    };

    if (!createPcmStageBackend(pcmStageBackendId)) {
      return output ? TAE_RESULT_INVALID_ARGUMENT : TAE_RESULT_BACKEND_UNAVAILABLE;
    }

    if (wantPcmToDsd) {
      const int dsdSampleRate = pcmToDsdModulator_.dsdSampleRate();
      AudioFormat requestedNativeDsd;
      requestedNativeDsd.sampleRate = dsdSampleRate;
      requestedNativeDsd.channelCount = requestedPcmFormat.channelCount;
      requestedNativeDsd.bitDepth = 1;
      requestedNativeDsd.sampleFormat = AudioSampleFormat::DsdInt8Msb1;

      std::string pcmToDsdError;
      bool opened = false;
      if (allowNativeDsd && backendCanAttemptNativeDsd(pcmStageBackendId) &&
          output->open(pcmStageDeviceId, requestedNativeDsd, &pcmToDsdError)) {
        outputFormat = output->outputFormat();
        const NativeDsdRuntimeFacts nativeFacts = output->nativeDsdRuntimeFacts();
        if (nativeDsdOutputMatchesRequested(outputFormat, requestedNativeDsd, nativeFacts) &&
            !nativeDsdRuntimeFactsRequirePcmFallback(nativeFacts)) {
          opened = true;
          nativeDsdPath = true;
          pcmToDsdPath = true;
        } else {
          output->close();
        }
      }
      if (!opened) {
        const auto dopCarrier =
            dopCarrierFormatForDsd(pcmToDsdMultiplier, dsdSampleRate, requestedPcmFormat.channelCount);
        const bool dopAllowed = (pcmStageBackendId != "alsa" && pcmStageBackendId != "coreaudio-exclusive") ||
                                requestedDspConfig.dsdOutputMode == DsdOutputMode::Dop;
        if (allowDop && dopAllowed && dopCarrier.has_value() && backendCanAttemptDop(pcmStageBackendId)) {
          AudioFormat requestedDop = *dopCarrier;
          requestedDop.sampleFormat = AudioSampleFormat::Int24Interleaved;
          if (output->open(pcmStageDeviceId, requestedDop, &pcmToDsdError)) {
            outputFormat = output->outputFormat();
            if (formatCanCarryDop(
                    outputFormat, pcmToDsdMultiplier, dsdSampleRate, requestedPcmFormat.channelCount)) {
              opened = true;
              dopPath = true;
              pcmToDsdPath = true;
            } else {
              output->close();
            }
          }
        }
      }
      if (!opened) {
        // Fall through to ordinary PCM open when the device cannot take DSD/DoP.
        wantPcmToDsd = false;
        pcmToDsdFallbackReason = !pcmToDsdError.empty() ? pcmToDsdError :
            (!forcedDsdFallbackReason.empty() ? forcedDsdFallbackReason : "pcm_to_dsd_transport_unavailable");
        pcmToDsdPath = false;
        nativeDsdPath = false;
        dopPath = false;
        // Plain PCM must never be pushed through the compatibility route; the
        // proxy device exists only to carry DSD. Rebuild on the main backend.
        if ((pcmToDsdUsesOverride && pcmStageBackendId != backendId) || outputConfig.routingMode != ChannelRoutingMode::Auto) {
          output.reset();
          if (!createPcmStageBackend(backendId)) {
            return output ? TAE_RESULT_INVALID_ARGUMENT : TAE_RESULT_BACKEND_UNAVAILABLE;
          }
        }
      } else if (pcmToDsdUsesOverride) {
        dsdRouteOverrideUsed = true;
      }
    }

    if (outputConfig.usbPcmPassthrough && (active->stream.isDsd ||
        !pcmFormatsSemanticallyMatch(active->stream.sourceFormat, requestedPcmFormat))) {
      if (error) *error = "USB 原样 PCM 不允许 DSD 或采样率／声道／位深转换";
      return TAE_RESULT_INVALID_ARGUMENT;
    }
    if (!pcmToDsdPath) {
      if (!output->open(deviceId, requestedPcmFormat, error)) {
        return TAE_RESULT_BACKEND_UNAVAILABLE;
      }
      outputFormat = output->outputFormat();
    }

    // A 24-bit source and a 24-in-32 wire format hold the same significant bits,
    // so the decoder can fill the device buffer directly. Requiring an identical
    // sample-format enum here sent every 24-bit track through Float32 on devices
    // that only accept the 32-bit container.
    const bool alsaDirect = backendId == "alsa" && output->outputInfo().exclusive;
    const bool canUseTypedPassthrough =
        requestedAutoMixMode_.load(std::memory_order_acquire) == TA_AM_OFF &&
        !outputConfig.continuityFirst && !pcmToDsdPath && !active->stream.isDsd && !processingRequiresPcm &&
        (alsaDirect || backendCanTypedPassthrough(backendId) || (backendId == "oboe" && outputConfig.usbPcmPassthrough)) && formatCanTypedPassthrough(active->stream.sourceFormat) &&
        (pcmFormatsSemanticallyMatch(active->stream.sourceFormat, outputFormat) ||
          ((backendId == "asio" || backendId == "usb-direct") &&
            pcmFormatsPreserveSource(active->stream.sourceFormat, outputFormat)));
    const auto openedFacts = outputConfig.usbPcmPassthrough ? output->outputInfo() : OutputInfo{};
    if (outputConfig.usbPcmPassthrough && (!canUseTypedPassthrough ||
        !openedFacts.usbPcmPreferenceAccepted || !openedFacts.usbPcmFormatMatched)) {
      if (error) *error = "USB 原样 PCM 无法建立无转换样本通路";
      output->close();
      return TAE_RESULT_BACKEND_UNAVAILABLE;
    }
    AudioFormat decodeFormat = pcmToDsdPath ? requestedPcmFormat : outputFormat;
    if (pcmToDsdPath) {
      decodeFormat.sampleFormat = AudioSampleFormat::Float32Interleaved;
      decodeFormat.bitDepth = 32;
    }
    if (outputConfig.routingMode != ChannelRoutingMode::Auto) {
      decodeFormat.channelCount = std::max(1, active->stream.sourceFormat.channelCount);
      decodeFormat.channelMask = active->stream.sourceFormat.channelMask;
    }

    const bool hasGraphOutputStage = !dspGraphJson.empty();
    active->setResamplerQuality(
        hasGraphOutputStage || outputStageRequest.targetSampleRate > 0
            ? outputStageRequest.resamplerQuality
            : requestedDspConfig.resamplerQuality);
    active->setResamplerPhase(
        hasGraphOutputStage ? outputStageRequest.resamplerPhase : requestedDspConfig.resamplerPhase);
    if (active->sourceStampKnown && (bridgeGroupOwned_.load(std::memory_order_acquire) || requestedAutoMixMode_.load(std::memory_order_acquire) != TA_AM_OFF))
      active->precisePcmSeek = true;
    if (!active->configure(decodeFormat, startTimeSeconds, error, canUseTypedPassthrough)) {
      output->close();
      return TAE_RESULT_INTERNAL_ERROR;
    }

    if (outputConfig.usbPcmPassthrough &&
        !pcmFormatsExactMatch(active->bufferFormat(), outputFormat)) {
      if (error) *error = "USB 原样 PCM 解码器未保留请求的样本容器";
      output->close();
      return TAE_RESULT_BACKEND_UNAVAILABLE;
    }
    if (pcmToDsdPath) {
      active->stream.generatedDsdSampleRate = pcmToDsdModulator_.dsdSampleRate();
      active->stream.dsdMode = nativeDsdPath ? DsdMode::Native : DsdMode::Dop;
      active->stream.isDsd = true;
      active->stream.dsdRate = pcmToDsdMultiplier;
      active->stream.decodedFormat = decodeFormat;
    }

    if (active->stream.isDsd && !pcmToDsdPath) {
      active->stream.dsdMode = DsdMode::Pcm;
      dopAttemptError = determineDsdPcmFallbackReason(
          requestedDspConfig,
          outputConfig,
          active->stream,
          requestedPlaybackVolume,
          backendId,
          forcedDsdFallbackReason.empty()
              // DoP is the last route tried; its error names the actionable
              // blocker, while a stale native-DSD error would mislead the
              // report when DoP failed too.
              ? (!dopAttemptError.empty() ? dopAttemptError : nativeAttemptError)
              : forcedDsdFallbackReason,
          dsdOutputModeRequestsDop(requestedDspConfig.dsdOutputMode),
          graphProcessingActive);
      if (!dsdProbe.has_value() && !dsdProbeError.empty()) {
        // Without the probe both DSD routes were skipped before any backend was
        // asked, so this is the only record of why passthrough never happened.
        dopAttemptError += " (DSD probe failed: " + dsdProbeError + ")";
      }
      DiagnosticLog::instance().append(DiagLevel::Warning, "dsd_pcm_fallback", dopAttemptError,
                                       "{\"backend\":\"" + json_utils::escape(backendId) +
                                           "\",\"dsdRate\":" +
                                           std::to_string(active->stream.dsdRate) + "}");
    }
  }

  if (dopPath) {
    const DopRuntimeFacts dopFacts = output->dopRuntimeFacts();
    if (dopRuntimeFactsRejectBeforeStart(dopFacts)) {
      const std::string fallbackReason = dopPcmFallbackReason(dopFacts);
      output->close();
      return playInternal(
          item,
          upcomingItem,
          startTimeSeconds,
          backendId,
          deviceId,
          requestedPlaybackVolume,
          dspConfigJson,
          gaplessEnabled,
          false,
          false,
          fallbackReason,
          attemptedNativeDsdFacts,
          error, initiallyPaused);
    }
  }

  if (nativeDsdPath) {
    const NativeDsdRuntimeFacts nativeFacts = output->nativeDsdRuntimeFacts();
    if (nativeDsdRuntimeFactsRequirePcmFallback(nativeFacts)) {
      const std::string fallbackReason = nativeDsdPcmFallbackReason(nativeFacts);
      attemptedNativeDsdFacts = nativeFacts;
      output->close();
      return playInternal(
          item,
          upcomingItem,
          startTimeSeconds,
          backendId,
          deviceId,
          volume,
          dspConfigJson,
          gaplessEnabled,
          false,
          true,
          fallbackReason,
          attemptedNativeDsdFacts,
          error, initiallyPaused);
    }
  }

  {
    std::lock_guard lock(mutex_);
    output_ = std::move(output);
    activeStream_ = active;
    preloadStream_.reset();
    stream_ = activeStream_->stream;
    outputFormat_ = outputFormat;
    decodeFormat_ = activeStream_->bufferFormat().sampleRate > 0 ? activeStream_->bufferFormat() : outputFormat;
    if (pcmToDsdPath) {
      // Modulator consumes float decode frames; keep DSP/decode on PCM rate/layout.
      decodeFormat_ = activeStream_->stream.decodedFormat.sampleRate > 0
                          ? activeStream_->stream.decodedFormat
                          : activeStream_->bufferFormat();
    }
    if (outputConfig.routingMode != ChannelRoutingMode::Auto && !pcmToDsdPath) {
      decodeFormat_.channelCount = std::max(1, stream_.sourceFormat.channelCount);
      decodeFormat_.channelMask = activeStream_->bufferFormat().channelMask;
    }
    // Allocate routing state before the callback starts. Runtime route changes
    // are delivered through the SPSC queue and do not resize these buffers.
    channelRouter_.setUpmixConfig(upmixConfigFromOutputConfig(outputConfig));
    channelRouter_.prepareForRealtime(std::max(1, decodeFormat_.sampleRate), 1000.0f);
    channelRouter_.reset();
    preloadChannelRouter_.setUpmixConfig(upmixConfigFromOutputConfig(outputConfig));
    preloadChannelRouter_.prepareForRealtime(std::max(1, decodeFormat_.sampleRate), 1000.0f);
    preloadChannelRouter_.reset();
    currentItem_ = item;
    backendId_ = backendId == "wasapi-shared" ? "wasapi" : backendId;
    deviceId_ = deviceId;
    deviceName_ = output_->deviceName();
    outputInfo_ = output_->outputInfo();
    outputInfo_.backend = backendId_;
    outputInfo_.deviceName = deviceName_;
    outputInfo_.dsdRatePolicy = dsdRatePolicyName(requestedDspConfig.dsdRatePolicy);
    outputInfo_.actualDsdRate =
        activeStream_->stream.isDsd && activeStream_->stream.dsdMode != DsdMode::Pcm
            ? activeStream_->actualDsdRate()
            : 0;
    const bool dsdDownrated = outputInfo_.actualDsdRate > 0 && activeStream_->stream.dsdRate > 0 &&
                               outputInfo_.actualDsdRate < activeStream_->stream.dsdRate;
    outputInfo_.dsdConversion = dsdDownrated
                                        ? "downrate"
                                        : (activeStream_->stream.isDsd && activeStream_->stream.dsdMode == DsdMode::Pcm
                                               ? "pcm-fallback"
                                               : "exact");
    outputInfo_.dsdConversionReason = dsdDownrated ? "dsd_downrated" : "";
    if (dsdDownrated) {
      outputInfo_.sourceExact = false;
      outputInfo_.resampled = true;
      outputInfo_.outputPerfect = false;
      outputInfo_.perfectReasonCode = "dsd_downrated";
      outputInfo_.perfectReason = "DSD source was downrated in the one-bit domain";
    }
    const DsdMuteTransport targetMuteTransport =
        dsdMuteTransportForMode(activeStream_->stream.dsdMode, activeStream_->stream.isDsd);
    const int previousMuteRate = lastDsdMuteRate_;
    const int targetMuteRate = activeStream_->stream.isDsd
                                   ? (outputInfo_.actualDsdRate > 0 ? outputInfo_.actualDsdRate
                                                                   : activeStream_->stream.dsdRate)
                                   : outputFormat_.sampleRate;
    dsdMuteGuard_.configure({outputConfig.dsdMutePreRollFrames, outputConfig.dsdMutePostRollFrames,
                             outputConfig.dsdMuteTimeoutFrames});
    DsdMuteGuardPlan mutePlan = dsdMuteGuard_.plan();
    const bool freshDsdSession =
        targetMuteTransport != DsdMuteTransport::Pcm && dsdMuteGuard_.state() == DsdMuteState::Stopped;
    const bool muteTransition = DsdMuteGuard::transitionFor(
        lastDsdMuteTransport_, targetMuteTransport,
        previousMuteRate > 0 && targetMuteRate > 0 && previousMuteRate != targetMuteRate) != DsdMuteTransition::None;
    if (freshDsdSession || muteTransition) {
      mutePlan = dsdMuteGuard_.arm(lastDsdMuteTransport_, targetMuteTransport, previousMuteRate, targetMuteRate);
    } else {
      dsdMuteGuard_.stop();
      mutePlan.transition = DsdMuteTransition::None;
      mutePlan.from = targetMuteTransport;
      mutePlan.to = targetMuteTransport;
      mutePlan.preRollFrames = 0;
      mutePlan.postRollFrames = 0;
      mutePlan.timeoutFrames = outputConfig.dsdMuteTimeoutFrames;
    }
    lastDsdMuteTransport_ = targetMuteTransport;
    lastDsdMuteRate_ = targetMuteRate;
    outputInfo_.diagnostics.dsdMuteState = DsdMuteGuard::stateName(dsdMuteGuard_.state());
    outputInfo_.diagnostics.dsdMuteTransition = DsdMuteGuard::transitionName(mutePlan.transition);
    outputInfo_.diagnostics.dsdMutePreRollFrames = mutePlan.preRollFrames;
    outputInfo_.diagnostics.dsdMutePostRollFrames = mutePlan.postRollFrames;
    outputInfo_.diagnostics.dsdMuteTimeoutFrames = mutePlan.timeoutFrames;
    outputInfo_.diagnostics.dsdMuteFallback.clear();
    if (activeStream_->stream.isDsd) {
      const DsdStreamInfo sourceDsd = activeStream_->dsdReader
                                          ? activeStream_->dsdReader->streamInfo()
                                          : DsdStreamInfo{};
      outputInfo_.diagnostics.dsdTransport = dopPath ? "dop" : (nativeDsdPath ? "native" : "pcm");
      outputInfo_.diagnostics.dsdRouteOverrideActive = dsdRouteOverrideUsed;
      if (dsdRouteOverrideUsed) {
        outputInfo_.diagnostics.dsdRouteBackend = dsdBackendId;
        outputInfo_.diagnostics.dsdRouteDevice = dsdDeviceId;
      }
      if (dsdRouteActive && !dsdRouteOverrideUsed && !dsdRouteOverrideError.empty()) {
        outputInfo_.diagnostics.dsdRouteFallbackReason = dsdRouteOverrideError;
      }
      outputInfo_.diagnostics.dsdSourceBitOrder =
          sourceDsd.bitOrder == DsdBitOrder::MsbFirst ? "msb-first" : "lsb-first";
      outputInfo_.diagnostics.dsdSourcePacking =
          sourceDsd.packing == DsdPacking::DsfPlanarBlocks ? "dsf-planar-blocks" : "dff-interleaved";
      outputInfo_.diagnostics.requestedWireFormat = sampleFormatToString(outputFormat_.sampleFormat);
      outputInfo_.diagnostics.actualWireFormat = outputInfo_.actualOutputFormat;
      outputInfo_.diagnostics.containerBits = static_cast<int>(audioSampleFormatBytes(outputFormat_.sampleFormat) * 8);
      outputInfo_.diagnostics.validBits = effectivePcmBitDepth(outputFormat_);
      outputInfo_.diagnostics.blockAlign = static_cast<int>(audioFormatBytesPerFrame(outputFormat_));
      outputInfo_.diagnostics.semanticSampleRate = sourceDsd.dsdSampleRate;
      // Preserve the backend's transport rate. Native DSD uses one ASIO
      // element per 8 DSD bits, so its callback rate is DSD bit-clock / 8;
      // the backend has already recorded that distinction. Only derive a
      // value when an older/non-ASIO backend did not provide one.
      if (outputInfo_.diagnostics.transportSampleRate <= 0) {
        outputInfo_.diagnostics.transportSampleRate =
            nativeDsdPath && outputFormat_.sampleRate % 8 == 0 ? outputFormat_.sampleRate / 8
                                                               : outputFormat_.sampleRate;
      }
      outputInfo_.diagnostics.typedRawPath = dopPath || nativeDsdPath;
      outputInfo_.diagnostics.processingBypassed = dopPath || nativeDsdPath;
    } else {
      // Plain PCM: only the pipeline knows whether the decoder's integer samples
      // reach the device untouched, so the backend cannot report this on its own.
      outputInfo_.diagnostics.typedRawPath = activeStream_->typedPassthrough;
      outputInfo_.diagnostics.processingBypassed = activeStream_->typedPassthrough;
      // A hi-rate 24-bit request is wire-identical to a DoP carrier, so a
      // backend that sniffs the carrier shape labels plain PCM as a DSD
      // transport. The pipeline owns the truth: this stream has no DSD source.
      outputInfo_.diagnostics.dsdTransport = "pcm";
      outputInfo_.diagnostics.semanticSampleRate = outputFormat_.sampleRate;
      outputInfo_.diagnostics.transportSampleRate = outputFormat_.sampleRate;
      if (pcmFormatsSemanticallyMatch(activeStream_->stream.sourceFormat, outputFormat_)) {
        outputInfo_.resampled = false;
        if (outputInfo_.perfectReasonCode == "dsd_dop") {
          outputInfo_.perfectReasonCode.clear();
          outputInfo_.perfectReason.clear();
        }
      }
    }
    nativeDsdFallbackFacts_ =
        activeStream_->stream.isDsd && activeStream_->stream.dsdMode != DsdMode::Native &&
                attemptedNativeDsdFacts.has_value()
            ? attemptedNativeDsdFacts
            : std::nullopt;
    dsdFallbackReason_ =
        (!dopAttemptError.empty() && activeStream_->stream.isDsd && activeStream_->stream.dsdMode == DsdMode::Pcm &&
         !pcmToDsdPath)
            ? dopAttemptError
            : "";
    if (!dsdFallbackReason_.empty()) {
      outputInfo_.perfectReason = dopAttemptError;
    }
    dspConfig_ = requestedDspConfig;
    dspChain_->configure(dspConfig_);
    dspConfig_ = dspChain_->config();
    dspChain_->prepare(decodeFormat_);
    dspChain_->setTrackContext(DspTrackContext{stream_, currentItem_});
    preloadDspChain_->configure(dspConfig_);
    preloadDspChain_->prepare(decodeFormat_);
    preloadDspChain_->setTrackContext(DspTrackContext{stream_, currentItem_});
    if (!dspGraphJson_.empty()) {
      std::string graphError;
      if (!dspChain_->configureGraphJson(dspGraphJson_, &graphError) && error && error->empty()) {
        *error = graphError.empty() ? "Failed to compile DSP graph" : graphError;
      }
      std::string preloadGraphError;
      if (!preloadDspChain_->configureGraphJson(dspGraphJson_, &preloadGraphError) && error && error->empty()) {
        *error = preloadGraphError.empty() ? "Failed to compile preload DSP graph" : preloadGraphError;
      }
      dspConfig_ = dspChain_->config();
    }
    dspStatus_ = dspChain_->status();
    recomputeDspActiveLocked(requestedPlaybackVolume);
    spectrum_.prepare(decodeFormat_, visualizationFftResolutionForConfig(dspConfig_.fftResolution));
    spectrum_.prepareOscilloscope(2048);
    spectrum_.setEnabled(dspConfig_.fftEnabled && visualizationDemand_);
    AudioFormat meterFormat = pcmToDsdPath ? decodeFormat_ : outputFormat_;
    meterFormat.channelCount = outputFormat_.channelCount;
    outputMeter_.prepare(meterFormat);
    gaplessEnabled_ = gaplessEnabled && !dopPath && !nativeDsdPath && !pcmToDsdPath;
    dopPathActive_ = dopPath;
    nativeDsdPathActive_ = nativeDsdPath;
    pcmToDsdPathActive_ = pcmToDsdPath;
    pcmToDsdFallbackReason_ = std::move(pcmToDsdFallbackReason);
    typedPassthroughActive_ = pcmToDsdPath || activeStream_->typedPassthrough;
    activeUsesPreloadDspChain_ = false;
    const size_t maxRenderFrames = outputInfo_.bufferSizeFrames > 0
                                       ? static_cast<size_t>(outputInfo_.bufferSizeFrames)
                                       : static_cast<size_t>(std::max(1, std::max(1, decodeFormat_.sampleRate) / 100));
    if (pcmToDsdPathActive_) {
      const size_t channels = static_cast<size_t>(pcmToDsdModulator_.channelCount());
      pcmToDsdFloatScratch_.assign(maxRenderFrames * channels, 0.0f);
      // Leave one PCM frame of space for a partial packet from the last callback.
      const size_t bytesPerChannel = pcmToDsdModulator_.outputBytesPerChannel(maxRenderFrames + 1);
      pcmToDsdPlanarBytes_.assign(bytesPerChannel * channels, 0);
      pcmToDsdChannelPtrs_.resize(channels);
      for (size_t channel = 0; channel < channels; ++channel) {
        pcmToDsdChannelPtrs_[channel] = pcmToDsdPlanarBytes_.data() + channel * bytesPerChannel;
      }
      pcmToDsdPendingBytes_ = 0;
    }
    prepareRenderScratchLocked(maxRenderFrames);
    if (activeStream_) activeStream_->prepareFloatReadScratch(maxRenderFrames);
    if (preloadStream_) preloadStream_->prepareFloatReadScratch(maxRenderFrames);
    publishedActiveDspGraph_ = nullptr;
    publishedPreloadDspGraph_ = nullptr;
    renderDspGraphs_.clear();
    std::string renderDspError;
    if (!publishPreparedRenderDspGraphsLocked(0, &renderDspError) && error && error->empty()) {
      *error = renderDspError.empty() ? "Failed to prepare realtime DSP graph" : renderDspError;
    }
    updatePerfectLocked();
    state_ = initiallyPaused ? PipelineState::Paused : PipelineState::Playing;
    const double boundedStartTime = activeStream_->clampRelativePosition(startTimeSeconds);
    const double startFrames = boundedStartTime * static_cast<double>(positionSampleRateForStream(stream_, outputFormat_));
    renderedFrames_ = activeStream_->precisePcmSeek ? static_cast<uint64_t>(std::llround(startFrames)) :
        static_cast<uint64_t>(startFrames);
    renderDopMarkerIndex_ = 0;
    renderVolumeCurrentBits_.store(doubleBits(-1.0), std::memory_order_relaxed);
    resetRateResampler();
    ended_ = false;
    deviceInvalidated_ = false;
    trackStarted_ = false;
    outputEventMessage_.clear();
    preloadDspStatus_ = preloadDspChain_->status();
    renderChannelCount_ = std::max(1, outputFormat_.channelCount);
    renderOutputFormat_ = outputFormat_;
    renderDecodeFormat_ = decodeFormat_;
    renderActiveStream_.store(activeStream_.get(), std::memory_order_release);
    renderPreloadStream_.store(nullptr, std::memory_order_release);
    renderGaplessEnabled_.store(gaplessEnabled_, std::memory_order_release);
    renderDopPathActive_.store(dopPathActive_, std::memory_order_release);
    renderNativeDsdPathActive_.store(nativeDsdPathActive_, std::memory_order_release);
    renderPcmToDsdPathActive_.store(pcmToDsdPathActive_, std::memory_order_release);
    renderTypedPassthroughActive_.store(typedPassthroughActive_, std::memory_order_release);
    renderUsbPcmPassthroughActive_.store(outputConfig.usbPcmPassthrough, std::memory_order_release);
    renderActiveUsesPreloadDspChain_.store(false, std::memory_order_release);
    renderPromotionPending_.store(false, std::memory_order_release);
    renderCrossfadeResetRequested_.store(false, std::memory_order_release);
    renderDitherMode_.store(static_cast<uint32_t>(dspConfig_.ditherMode), std::memory_order_release);
    renderDitherResetRequested_.store(true, std::memory_order_release);
    renderRoutingMode_.store(static_cast<uint32_t>(outputConfig_.routingMode), std::memory_order_release);
    storeAtomicDouble(renderCrossfadeSecondsBits_, dspConfig_.crossfadeSeconds, std::memory_order_release);
    renderCrossfadeMixActive_ = false;
    renderCrossfadeFramesProcessed_ = 0;
    renderCrossfadeTotalFrames_ = 0;
    renderState_.store(state_, std::memory_order_release);
    publishStatusLocked();
  }

  const size_t prerollFrames = outputInfo_.bufferSizeFrames > 0
                                   ? static_cast<size_t>(outputInfo_.bufferSizeFrames)
                                   : static_cast<size_t>(std::max(1, outputFormat_.sampleRate / 100));
  active->start();
  active->waitForPreroll(prerollFrames, std::chrono::milliseconds(500));

  auto eventCallback = [this](OutputBackendEvent event, const std::string& message) {
    std::lock_guard lock(mutex_);
    outputEventMessage_ = message;
    if (event == OutputBackendEvent::DeviceInvalidated) {
      deviceInvalidated_ = true;
    } else if (event == OutputBackendEvent::RenderError) {
      renderError_ = true;
    }
    state_ = PipelineState::Stopped;
    renderState_.store(PipelineState::Stopped, std::memory_order_release);
  };

  if (!output_->startTyped(
          [this](PcmBlock& block) { return renderTyped(block); },
          [this](float* data, size_t frames) { return render(data, frames); },
          eventCallback,
          error)) {
    stop();
    return TAE_RESULT_BACKEND_UNAVAILABLE;
  }

  if (dopPath) {
    DopRuntimeFacts dopFacts = output_->dopRuntimeFacts();
    if (dopFacts.state == DopRuntimeFactState::Candidate) {
      // Drivers that do not expose their negotiated runtime format (so the
      // backend could only report a Candidate) prove the carrier through the
      // DoP marker check, which happens in the first typed buffers on the
      // render thread. Give that check a short window before condemning the
      // path to PCM, otherwise every such driver falls back instantly.
      const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(500);
      while (dopFacts.state == DopRuntimeFactState::Candidate && std::chrono::steady_clock::now() < deadline) {
        std::this_thread::sleep_for(std::chrono::milliseconds(10));
        dopFacts = output_->dopRuntimeFacts();
      }
    }
    if (dopFacts.state == DopRuntimeFactState::Proven) {
      dsdMuteGuard_.confirmLock();
    }
    if (dopRuntimeFactsRequirePcmFallback(dopFacts)) {
      const std::string fallbackReason = dopPcmFallbackReason(dopFacts);
      stop();
      return playInternal(
          item,
          upcomingItem,
          startTimeSeconds,
          backendId,
          deviceId,
          requestedPlaybackVolume,
          dspConfigJson,
          gaplessEnabled,
          false,
          false,
          fallbackReason,
          attemptedNativeDsdFacts,
          error, initiallyPaused);
    }
  }

  if (nativeDsdPath) {
    NativeDsdRuntimeFacts nativeFacts = output_->nativeDsdRuntimeFacts();
    if (nativeFacts.state == NativeDsdRuntimeFactState::Candidate) {
      const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(100);
      while (nativeFacts.state == NativeDsdRuntimeFactState::Candidate &&
             std::chrono::steady_clock::now() < deadline) {
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
        nativeFacts = output_->nativeDsdRuntimeFacts();
      }
    }
    if (nativeFacts.state == NativeDsdRuntimeFactState::Proven) {
      dsdMuteGuard_.confirmLock();
    }
    if (nativeDsdRuntimeFactsRequirePcmFallback(nativeFacts)) {
      const std::string fallbackReason = nativeDsdPcmFallbackReason(nativeFacts);
      attemptedNativeDsdFacts = nativeFacts;
      stop();
      return playInternal(
          item,
          upcomingItem,
          startTimeSeconds,
          backendId,
          deviceId,
          requestedPlaybackVolume,
          dspConfigJson,
          gaplessEnabled,
          false,
          true,
          fallbackReason,
          attemptedNativeDsdFacts,
          error, initiallyPaused);
    }
  }
  // The confirmation window above has closed. A transport that still has no
  // confirmed lock now times out and stops instead of playing unproven audio.
  dsdMuteGuard_.startLockTimeout();

  {
    std::lock_guard lock(mutex_);
    // Re-reading the backend picks up post-start runtime facts, but it also
    // resets diagnostics the backend cannot know. The compatibility route is
    // decided here in the pipeline, so carry those four fields across.
    const bool routeOverrideActive = outputInfo_.diagnostics.dsdRouteOverrideActive;
    const std::string routeBackend = outputInfo_.diagnostics.dsdRouteBackend;
    const std::string routeDevice = outputInfo_.diagnostics.dsdRouteDevice;
    const std::string routeFallbackReason = outputInfo_.diagnostics.dsdRouteFallbackReason;
    outputFormat_ = output_->outputFormat();
    outputInfo_ = output_->outputInfo();
    outputInfo_.backend = backendId_;
    outputInfo_.deviceName = deviceName_;
    outputInfo_.diagnostics.dsdRouteOverrideActive = routeOverrideActive;
    outputInfo_.diagnostics.dsdRouteBackend = routeBackend;
    outputInfo_.diagnostics.dsdRouteDevice = routeDevice;
    outputInfo_.diagnostics.dsdRouteFallbackReason = routeFallbackReason;
    const DsdMuteGuardPlan mutePlan = dsdMuteGuard_.plan();
    outputInfo_.diagnostics.dsdMuteState = DsdMuteGuard::stateName(dsdMuteGuard_.state());
    outputInfo_.diagnostics.dsdMuteTransition = DsdMuteGuard::transitionName(mutePlan.transition);
    outputInfo_.diagnostics.dsdMutePreRollFrames = mutePlan.preRollFrames;
    outputInfo_.diagnostics.dsdMutePostRollFrames = mutePlan.postRollFrames;
    outputInfo_.diagnostics.dsdMuteTimeoutFrames = mutePlan.timeoutFrames;
    updatePerfectLocked();
  }

  // Defer preloading the next source until active output has started so remote
  // opens do not delay the first audible frame of the current track. Skip an
  // initial preload when a network active stream is still buffering startup PCM.
  if ((gaplessEnabled || bridgeGroupOwned_.load(std::memory_order_acquire) ||
       requestedAutoMixMode_.load(std::memory_order_acquire) != TA_AM_OFF) &&
      !dopPath && !nativeDsdPath && !pcmToDsdPath &&
      (!upcomingItem || active->readyForRender())) {
    std::string preloadError;
    preloadNext(upcomingItem, &preloadError);
  }

  if (nativeDsdPath || dopPath || pcmToDsdPath) {
    const char* mode = nativeDsdPath ? "native" : (dopPath ? "dop" : "pcm-to-dsd");
    DiagnosticLog::instance().append(
        DiagLevel::Info, "dsd_route_engaged",
        "mode=" + std::string(mode) + " backend=" + backendId_ + " device=" + deviceName_ +
            " rate=" + std::to_string(outputFormat_.sampleRate),
        "{\"mode\":\"" + std::string(mode) + "\",\"backend\":\"" + json_utils::escape(backendId_) +
            "\",\"sampleRate\":" + std::to_string(outputFormat_.sampleRate) +
            ",\"channels\":" + std::to_string(outputFormat_.channelCount) + "}");
  }

  return TAE_RESULT_OK;
}

bool AudioPipeline::shouldAttemptDopForCurrentConfig(
    const DspConfig& dspConfig,
    const OutputConfig& outputConfig,
    const std::optional<DsdStreamInfo>& dsdProbe,
    double volume,
    const std::string& backendId,
    std::optional<bool> graphProcessingActive) const {
  if (!dsdProbe.has_value()) return false;
  if (!dsdOutputModeRequestsDop(dspConfig.dsdOutputMode)) return false;
  // An integer PCM format does not prove the DAC has a DoP decoder.
  if ((backendId == "usb-direct" || backendId == "alsa" || backendId == "coreaudio-exclusive") &&
      dspConfig.dsdOutputMode != DsdOutputMode::Dop) return false;
  const double playbackRate = loadAtomicDouble(requestedPlaybackRateBits_);
  if (dspConfigProcessingRequiresPcm(dspConfig, outputConfig, volume, playbackRate, graphProcessingActive)) {
    return false;
  }
  if (!backendCanAttemptDop(backendId)) return false;
  return dopCarrierFormatForDsd(dsdProbe->dsdRate, dsdProbe->dsdSampleRate, dsdProbe->channelCount).has_value();
}

bool AudioPipeline::shouldAttemptNativeDsdForCurrentConfig(
    const DspConfig& dspConfig,
    const OutputConfig& outputConfig,
    const std::optional<DsdStreamInfo>& dsdProbe,
    double volume,
    const std::string& backendId,
    std::optional<bool> graphProcessingActive) const {
  if (!dsdProbe.has_value()) return false;
  if (!dsdOutputModeRequestsNative(dspConfig.dsdOutputMode)) return false;
  const double playbackRate = loadAtomicDouble(requestedPlaybackRateBits_);
  if (dspConfigProcessingRequiresPcm(dspConfig, outputConfig, volume, playbackRate, graphProcessingActive)) {
    return false;
  }
  if (!backendCanAttemptNativeDsd(backendId)) return false;
  return dsdProbe->dsdRate == 64 || dsdProbe->dsdRate == 128 || dsdProbe->dsdRate == 256 ||
         dsdProbe->dsdRate == 512;
}

std::string AudioPipeline::determineDsdPcmFallbackReason(
    const DspConfig& dspConfig,
    const OutputConfig& outputConfig,
    const AudioStreamInfo& stream,
    double volume,
    const std::string& backendId,
    const std::string& attemptedDopReason,
    bool dopModeRequested,
    std::optional<bool> graphProcessingActive) const {
  const double playbackRate = loadAtomicDouble(requestedPlaybackRateBits_);
  if (dspConfigProcessingRequiresPcm(dspConfig, outputConfig, volume, playbackRate, graphProcessingActive)) {
    return "DSD processing active; falling back to PCM";
  }
  if (dspConfig.dsdOutputMode == DsdOutputMode::Pcm) return "DSD output mode forced PCM";
  if (!attemptedDopReason.empty()) return attemptedDopReason;
  if (dsdRouteOverrideTargetsDistinctRoute(dspConfig.dsdRoute)) {
    return "DSD 兼容层路由未能建立直通输出，已回退 PCM";
  }
  // Neither route was attempted because the backend itself cannot carry DSD
  // (e.g. WASAPI shared mode); an "unproven DoP" message would point at the
  // transport instead of the output mode.
  if (dopModeRequested && !backendCanAttemptDop(backendId) && !backendCanAttemptNativeDsd(backendId)) {
    return "Current output backend cannot carry DSD or DoP";
  }
  if (dspConfig.dsdOutputMode == DsdOutputMode::Native) return "ASIO Native DSD could not prove raw DSD output";
  if (stream.dsdRate >= 256) {
    return "DSD" + std::to_string(stream.dsdRate) + " currently falls back to PCM";
  }
  if (dopModeRequested) return "DoP backend could not prove passthrough";
  return "DSD converted to PCM";
}

TAE_Result AudioPipeline::pullBridgePcm(float* data, size_t frames, TAE_BridgePcmInfo* info) {
  if (!data || !info || frames == 0 || frames > 2048) return TAE_RESULT_INVALID_ARGUMENT;
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  *info = {};
  info->generation = bridgeGeneration_;
  BridgeCaptureBackend* capture = nullptr;
  {
    std::lock_guard lock(mutex_);
    capture = dynamic_cast<BridgeCaptureBackend*>(output_.get());
    if (!capture) return TAE_RESULT_OK;
    const auto format = capture->outputFormat();
      if (format.channelCount != 2 || capture->wireFormat() != BridgeWireFormat::Float32) return TAE_RESULT_INVALID_ARGUMENT;
    info->sample_rate = format.sampleRate;
    info->channels = format.channelCount;
    info->playing = state_ == PipelineState::Playing;
  }
  if (info->playing) {
    if (bridgeCounterGeneration_ != bridgeGeneration_) {
      bridgeCounterGeneration_ = bridgeGeneration_; bridgePulledFrames_ = 0;
      bridgeTransitionFrame_ = bridgeTransitionSerial_ = 0;
    }
    bridgeCapturing_ = true;
    info->frames = static_cast<uint32_t>(capture->pull(data, frames));
    bridgeCapturing_ = false;
    bridgePulledFrames_ += info->frames;
  }
  return TAE_RESULT_OK;
}

void AudioPipeline::recordBridgePromotion(size_t frameOffset, uint64_t postDspDelay) {
  // A capture callback runs on its caller under transportMutex_. A hardware
  // callback never owns this flag and never accesses these control counters.
  if (bridgeCapturing_) {
    const auto physicalFrame = bridgePulledFrames_ + frameOffset;
    bridgeTransitionFrame_ = physicalFrame > postDspDelay ? physicalFrame - postDspDelay : 0;
    ++bridgeTransitionSerial_;
  }
}

TAE_Result AudioPipeline::setBridgeQueueControl(bool owned, const std::string& current, const std::string& next) {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  bridgeGroupAdvance_.store(false, std::memory_order_release);
  const bool previous = bridgeGroupOwned_.exchange(owned, std::memory_order_acq_rel);
  if (owned != previous) {
    bridgeAutoMixMode_ = TA_AM_OFF;
    applyAutoMixModeLocked(owned ? TA_AM_OFF : localAutoMixMode_);
  }
  if (!owned || next.empty()) return TAE_RESULT_OK;
  // Commit only the exact prepared pair, with lead before the capture reaches
  // EOF. The coordinator must obtain this acknowledgement from every member.
  if (!bridgeAdvanceReadyLocked() || current.empty() || currentItem_.queueEntryId != current || preloadStream_->item.queueEntryId != next)
    return TAE_RESULT_INVALID_ARGUMENT;
  bridgeGroupAdvance_.store(true, std::memory_order_release);
  return TAE_RESULT_OK;
}

TAE_Result AudioPipeline::setBridgeAutoMixMode(const std::string& mode) {
  if (mode != "off" && mode != "natural" && mode != "dj") return TAE_RESULT_INVALID_ARGUMENT;
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  if (!bridgeGroupOwned_.load(std::memory_order_acquire)) return TAE_RESULT_INVALID_ARGUMENT;
  bridgeAutoMixMode_ = mode == "natural" ? TA_AM_NATURAL : mode == "dj" ? TA_AM_DJ : TA_AM_OFF;
  bridgeGroupAdvance_.store(false, std::memory_order_release);
  applyAutoMixModeLocked(bridgeAutoMixMode_);
  return TAE_RESULT_OK;
}

bool AudioPipeline::bridgeAdvanceReadyLocked() const {
  if (backendId_ != "bridge-pcm" || state_ != PipelineState::Playing ||
      !activeStream_ || !preloadStream_ || !preloadStream_->readyForRender() ||
      !activeStream_->sourceTimelineExact || !preloadStream_->sourceTimelineExact ||
      activeStream_->stream.durationSeconds <= 0 || outputFormat_.sampleRate <= 0 ||
      activeStream_->stream.durationSeconds - static_cast<double>(renderedFrames_.load()) / outputFormat_.sampleRate < 0.5)
    return false;
  const auto* graph = renderActiveDspGraph_.load(std::memory_order_acquire);
  const auto* nextGraph = renderPreloadDspGraph_.load(std::memory_order_acquire);
  return graph && nextGraph && graph->canContinueTrackFrom(*nextGraph);
}

TAE_Result AudioPipeline::commitBridgeSourceControls() {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  std::lock_guard lock(mutex_);
  if (!bridgeGroupOwned_.load(std::memory_order_acquire) || backendId_ != "bridge-pcm" ||
      state_ != PipelineState::Playing || (bridgeCounterGeneration_ == bridgeGeneration_ && bridgePulledFrames_ != 0))
    return TAE_RESULT_INVALID_ARGUMENT;
  // Capture render has no device callback. Holding the transport lock makes
  // this the single consumer while the network owner withholds initial PCM.
  applyPendingControlCommands();
  return TAE_RESULT_OK;
}

TAE_Result AudioPipeline::pullBridgePcmTimeline(float* data, size_t frames, TAE_BridgePcmInfo* info, char* timeline, size_t capacity) {
  if (!timeline || !capacity) return TAE_RESULT_INVALID_ARGUMENT;
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  const auto result = pullBridgePcm(data, frames, info);
  if (result != TAE_RESULT_OK) return result;
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  std::string json = "null";
  if (bridgeCounterGeneration_ == bridgeGeneration_ && info->playing &&
      std::abs(loadAtomicDouble(requestedPlaybackRateBits_) - 1.0) < kUnityVolumeEpsilon &&
      !currentItem_.queueEntryId.empty()) {
    std::ostringstream out;
    out << "{\"generation\":" << bridgeGeneration_ << ",\"frames\":" << bridgePulledFrames_
        << ",\"sampleRate\":" << info->sample_rate << ",\"positionFrames\":" << renderedFrames_.load()
        << ",\"transitionFrame\":" << bridgeTransitionFrame_ << ",\"transitionSerial\":" << bridgeTransitionSerial_
        << ",\"advanceReady\":" << (bridgeAdvanceReadyLocked() ? "true" : "false")
        << ",\"entryId\":\"" << json_utils::escape(currentItem_.queueEntryId) << "\"}";
    json = out.str();
  }
  if (json.size()+1 > capacity) return TAE_RESULT_INVALID_ARGUMENT;
  std::memcpy(timeline, json.c_str(), json.size()+1);
  return TAE_RESULT_OK;
}

TAE_Result AudioPipeline::pullBridgeAudio(void* data, size_t capacity, size_t frames, TAE_BridgeAudioInfo* info) {
  if (!data || !info || !frames || frames > 2048) return TAE_RESULT_INVALID_ARGUMENT;
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  *info = {};
  info->pcm.generation = bridgeGeneration_;
  BridgeCaptureBackend* capture = nullptr;
  {
    std::lock_guard lock(mutex_);
    capture = dynamic_cast<BridgeCaptureBackend*>(output_.get());
    if (!capture) return TAE_RESULT_OK;
    const auto format = capture->outputFormat();
    const size_t bytes = frames * format.channelCount * bridgeSampleBytes(capture->wireFormat());
    if (bytes > capacity) return TAE_RESULT_INVALID_ARGUMENT;
    info->pcm.sample_rate = format.sampleRate; info->pcm.channels = format.channelCount;
    info->pcm.playing = state_ == PipelineState::Playing;
    info->wire_format = static_cast<uint32_t>(capture->wireFormat()); info->channel_mask = format.channelMask;
  }
  if (info->pcm.playing) {
    info->pcm.frames = static_cast<uint32_t>(capture->pullAudio(static_cast<uint8_t*>(data), frames));
    info->bytes = info->pcm.frames * info->pcm.channels * bridgeSampleBytes(capture->wireFormat());
  }
  return TAE_RESULT_OK;
}

TAE_Result AudioPipeline::togglePause() {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  ++bridgeGeneration_;
  bridgeGroupAdvance_.store(false, std::memory_order_release);
  std::unique_lock lock(mutex_);
  if (state_ == PipelineState::Playing) {
    // Fade PCM on the callback, including integer passthrough and PCM-to-DSD
    // before modulation. Raw USB PCM and DSD/DoP payloads must never be multiplied.
    if (!renderUsbPcmPassthroughActive_.load(std::memory_order_acquire) &&
        !autoMixProcessing_.load(std::memory_order_acquire) &&
        ((!dopPathActive_ && !nativeDsdPathActive_) || pcmToDsdPathActive_) && output_ &&
        backendId_ != "bridge-pcm" && backendId_ != "bridge-stream" && loadAtomicDouble(requestedVolumeBits_) > 0.0) {
      pauseFade_.begin(pcmToDsdPathActive_ ? renderDecodeFormat_.sampleRate : outputFormat_.sampleRate);
      lock.unlock();
      const auto deadline = std::chrono::steady_clock::now() +
          std::chrono::milliseconds(PauseFade::kDurationMs + 100);
      while (!pauseFade_.complete() && std::chrono::steady_clock::now() < deadline &&
             renderState_.load(std::memory_order_acquire) == PipelineState::Playing) {
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
      }
      lock.lock();
    }
    state_ = PipelineState::Paused;
    renderState_.store(PipelineState::Paused, std::memory_order_release);
    spectrum_.resetCapture();
  } else if (state_ == PipelineState::Paused) {
    pauseFade_.clear();
    state_ = PipelineState::Playing;
    renderState_.store(PipelineState::Playing, std::memory_order_release);
  }
  publishStatusLocked();
  return TAE_RESULT_OK;
}

TAE_Result AudioPipeline::stop() {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  return stopUnlocked();
}

TAE_Result AudioPipeline::stopUnlocked() {
  ++bridgeGeneration_;
  bridgeGroupAdvance_.store(false, std::memory_order_release);
  std::unique_ptr<IOutputBackend> output;
  std::shared_ptr<DecodeStream> active;
  std::shared_ptr<DecodeStream> preload;
  std::array<std::shared_ptr<DecodeStream>, kRetiredStreamSlots> retired;
  std::vector<std::shared_ptr<DecodeStream>> deferred;
  size_t retiredCount = 0;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    cancelAutoMixLocked("stopped");
    dsdMuteGuard_.stop();
    state_ = PipelineState::Stopped;
    renderState_.store(PipelineState::Stopped, std::memory_order_release);
    pauseFade_.clear();
    output = std::move(output_);
    active = std::move(activeStream_);
    preload = std::move(preloadStream_);
    retiredCount = retiredStreamCount_;
    for (size_t i = 0; i < retiredCount; ++i) {
      retired[i] = std::move(retiredStreams_[i].stream);
      retiredStreams_[i] = {};
    }
    retiredStreamCount_ = 0;
    deferred.reserve(deferredRetiredStreams_.size());
    for (auto& entry : deferredRetiredStreams_) deferred.push_back(std::move(entry.stream));
    deferredRetiredStreams_.clear();
    deferredRetiredStreams_.shrink_to_fit();
  }

  if (output) {
    output->stop();
    output->close();
  }
  if (active) active->stop();
  if (preload) preload->stop();
  for (size_t i = 0; i < retiredCount; ++i) {
    if (retired[i]) retired[i]->stop();
  }
  for (const auto& stream : deferred) {
    if (stream) stream->stop();
  }

  {
    std::lock_guard lock(mutex_);
    stream_ = {};
    outputFormat_ = {};
    currentItem_ = {};
    backendId_.clear();
    deviceId_.clear();
    deviceName_.clear();
    perfectReason_.clear();
    dsdFallbackReason_.clear();
    nativeDsdFallbackFacts_.reset();
    outputInfo_ = {};
    renderChannelCount_ = 2;
    renderOutputFormat_ = {};
    renderDecodeFormat_ = {};
    renderActiveStream_.store(nullptr, std::memory_order_release);
    renderPreloadStream_.store(nullptr, std::memory_order_release);
    renderGaplessEnabled_.store(true, std::memory_order_release);
    renderDopPathActive_.store(false, std::memory_order_release);
    renderNativeDsdPathActive_.store(false, std::memory_order_release);
    renderPcmToDsdPathActive_.store(false, std::memory_order_release);
    renderTypedPassthroughActive_.store(false, std::memory_order_release);
    renderUsbPcmPassthroughActive_.store(false, std::memory_order_release);
    renderActiveUsesPreloadDspChain_.store(false, std::memory_order_release);
    renderPromotionPending_.store(false, std::memory_order_release);
    renderCrossfadeResetRequested_.store(false, std::memory_order_release);
    renderDitherMode_.store(static_cast<uint32_t>(DspDitherMode::Off), std::memory_order_release);
    renderDitherResetRequested_.store(true, std::memory_order_release);
    renderRoutingMode_.store(static_cast<uint32_t>(ChannelRoutingMode::Auto), std::memory_order_release);
    storeAtomicDouble(renderCrossfadeSecondsBits_, 0.0, std::memory_order_release);
    renderCrossfadeMixActive_ = false;
    renderCrossfadeFramesProcessed_ = 0;
    renderCrossfadeTotalFrames_ = 0;
    renderedFrames_ = 0;
    renderVolumeCurrentBits_.store(doubleBits(-1.0), std::memory_order_relaxed);
    resetRateResampler();
    ended_ = false;
    deviceInvalidated_ = false;
    trackStarted_ = false;
    outputEventMessage_.clear();
    dspStatus_ = {};
    dspConfig_ = {};
    dspActive_ = false;
    outputPerfect_ = false;
    gaplessEnabled_ = true;
    dopPathActive_ = false;
    nativeDsdPathActive_ = false;
    pcmToDsdPathActive_ = false;
    pcmToDsdFallbackReason_.clear();
    typedPassthroughActive_ = false;
    pcmToDsdFloatScratch_.clear();
    pcmToDsdPlanarBytes_.clear();
    pcmToDsdChannelPtrs_.clear();
    activeUsesPreloadDspChain_ = false;
    crossfadeMixActive_ = false;
    crossfadeFramesProcessed_ = 0;
    crossfadeTotalFrames_ = 0;
    preloadDspStatus_ = {};
    renderActiveDspGraph_.store(nullptr, std::memory_order_release);
    renderPreloadDspGraph_.store(nullptr, std::memory_order_release);
    publishedActiveDspGraph_ = nullptr;
    publishedPreloadDspGraph_ = nullptr;
    renderDspGraphs_.clear();
    autoMix_.reset();
    retiredAutoMix_.clear();
    renderAutoMixObserved_ = nullptr;
    ta_am_handoff_cancel(&renderAutoMixHandoff_);
    autoMixProcessing_.store(false);
    spectrum_.resetCapture();
    outputMeter_.discontinuity();
    publishStatusLocked();
  }
  return TAE_RESULT_OK;
}

TAE_Result AudioPipeline::seek(double seconds, std::string* error) {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  ++bridgeGeneration_;
  bridgeGroupAdvance_.store(false, std::memory_order_release);
  cancelAutoMix("seek");
  std::shared_ptr<DecodeStream> active;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    if (!activeStream_ || outputFormat_.sampleRate <= 0) return TAE_RESULT_NOT_INITIALIZED;
    // Mute callbacks while the decoder and lookahead are repositioned. In
    // particular, a slow successor reopen must not let a callback consume EOF
    // and stop rendering before this seek has committed its new clock.
    // Seq-cst pairs with callback registration and its render-state sample.
    renderState_.store(PipelineState::Paused);
  }
  // Callbacks never wait for the control path. Drain any callback that sampled
  // Playing before the pause; later callbacks render transport-safe silence.
  while (queueTransitionReaders_.load() != 0) {
    std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    active = activeStream_;
  }

  const double boundedSeconds = active->clampRelativePosition(seconds);
  if (!active->seek(boundedSeconds, error)) {
    std::lock_guard lock(mutex_);
    renderState_.store(state_, std::memory_order_release);
    publishStatusLocked();
    return TAE_RESULT_INTERNAL_ERROR;
  }
  resetPreloadOverlap();

  {
    std::lock_guard lock(mutex_);
    // A preparation started while the decoder was seeking must not outlive
    // the completed transport change, even through a direct C ABI caller.
    cancelAutoMixLocked("seek");
    outputMeter_.discontinuity();
    const double seekFrames = boundedSeconds * static_cast<double>(positionSampleRateForStream(stream_, outputFormat_));
    renderedFrames_ = active->precisePcmSeek ? static_cast<uint64_t>(std::llround(seekFrames)) :
        static_cast<uint64_t>(seekFrames);
    // DecodeStream::seek() resets the decoder-side packer. Publish the matching
    // render-side reset only after the seek succeeds so the next carrier frame
    // starts at canonical marker 0x05 without a control/render data race.
    renderDopMarkerResetRequested_.store(true, std::memory_order_release);
    resetRateResampler();
    ended_ = false;
    DspChain& activeDspChain = activeDspChainLocked();
    activeDspChain.setTrackContext(DspTrackContext{stream_, currentItem_});
    dspStatus_ = activeDspChain.status();
    recomputeDspActiveLocked();
    updatePerfectLocked();
    renderState_.store(state_, std::memory_order_release);
    publishStatusLocked();
  }
  return TAE_RESULT_OK;
}

void AudioPipeline::setVolume(double volume) {
  const double requested = std::clamp(volume, 0.0, 1.0);
  storeAtomicDouble(requestedVolumeBits_, requested, std::memory_order_release);
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  ControlCommand command;
  command.type = ControlCommandType::Volume;
  command.volume = requested;
  // Snapshot companion field so shared overflow slot never reverts the other control.
  command.playbackRate = loadAtomicDouble(requestedPlaybackRateBits_, std::memory_order_acquire);
  command.revision = revision;
  enqueueControlCommand(command);
}

void AudioPipeline::setPlaybackRate(double rate) {
  resetPreloadOverlap();
  const double requested = std::clamp(rate, 0.5, 2.0);
  storeAtomicDouble(requestedPlaybackRateBits_, requested, std::memory_order_release);
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  ControlCommand command;
  command.type = ControlCommandType::PlaybackRate;
  command.playbackRate = requested;
  // Snapshot companion field so shared overflow slot never reverts the other control.
  command.volume = loadAtomicDouble(requestedVolumeBits_, std::memory_order_acquire);
  command.revision = revision;
  enqueueControlCommand(command);
}

void AudioPipeline::setLoopRange(double startSeconds, double endSeconds) {
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  cancelAutoMix("loop_changed");
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  if (!std::isfinite(startSeconds) || !std::isfinite(endSeconds) || endSeconds <= startSeconds ||
      startSeconds < 0.0) {
    clearLoopRange();
    return;
  }
  storeAtomicDouble(loopStartBits_, startSeconds, std::memory_order_release);
  storeAtomicDouble(loopEndBits_, endSeconds, std::memory_order_release);
  loopEnabled_.store(true, std::memory_order_release);
}

void AudioPipeline::clearLoopRange() {
  loopEnabled_.store(false, std::memory_order_release);
  storeAtomicDouble(loopStartBits_, 0.0, std::memory_order_release);
  storeAtomicDouble(loopEndBits_, 0.0, std::memory_order_release);
}

bool AudioPipeline::enforceLoopRange(std::string* error) {
  if (!loopEnabled_.load(std::memory_order_acquire)) return false;
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  QueueTransitionWrite transition(queueRebindExclusive_, queueTransitionReaders_);
  if (!transition.acquired) return false;
  double position = 0.0;
  {
    std::lock_guard lock(mutex_);
    // A callback can promote another occurrence before the clock observes it.
    // Retire its predecessor's range before considering a seek.
    synchronizeRenderPromotionLocked();
    const auto state = renderState_.load(std::memory_order_acquire);
    if (state != PipelineState::Playing) return false;
    const int sampleRate = positionSampleRateForStream(stream_, outputFormat_);
    if (sampleRate <= 0) return false;
    position = static_cast<double>(renderedFrames_.load(std::memory_order_relaxed)) / sampleRate;
  }
  if (!loopEnabled_.load(std::memory_order_acquire)) return false;
  // Re-entrancy guard: seek itself must not re-enter enforcement.
  bool expected = false;
  if (!loopEnforceBusy_.compare_exchange_strong(expected, true, std::memory_order_acq_rel)) {
    return false;
  }
  struct BusyGuard {
    std::atomic<bool>& flag;
    ~BusyGuard() { flag.store(false, std::memory_order_release); }
  } guard{loopEnforceBusy_};

  const double start = loadAtomicDouble(loopStartBits_, std::memory_order_acquire);
  const double end = loadAtomicDouble(loopEndBits_, std::memory_order_acquire);
  if (!(end > start) || start < 0.0) {
    clearLoopRange();
    return false;
  }

  // Small epsilon so we jump just as the playhead reaches end.
  if (position + 0.005 < end) return false;
  return seek(start, error) == TAE_RESULT_OK;
}

void AudioPipeline::resetRateResampler() noexcept {
  rateWsola_.reset();
  rateWsolaDirty_ = false;
}

void AudioPipeline::enqueueControlCommand(const ControlCommand& command) noexcept {
  if (controlCommands_.push(command)) return;
  if (command.type == ControlCommandType::Volume || command.type == ControlCommandType::PlaybackRate) {
    latestOverflowCommand_.publish(command);
  } else if (command.type == ControlCommandType::Routing) {
    latestRoutingCommand_.publish(command);
  } else if (command.type == ControlCommandType::DspGraph) {
    latestDspGraphCommand_.publish(command);
  }
}

void AudioPipeline::applyControlCommand(const ControlCommand& command) noexcept {
  if (command.type == ControlCommandType::Volume) {
    if (command.revision <= appliedConfigRevision_.load(std::memory_order_relaxed)) return;
    storeAtomicDouble(appliedVolumeBits_, command.volume, std::memory_order_relaxed);
    // Companion snapshot keeps overflow/coalesced rate coherent with volume updates.
    storeAtomicDouble(appliedPlaybackRateBits_, command.playbackRate, std::memory_order_relaxed);
    appliedConfigRevision_.store(command.revision, std::memory_order_release);
    return;
  }
  if (command.type == ControlCommandType::PlaybackRate) {
    if (command.revision <= appliedConfigRevision_.load(std::memory_order_relaxed)) return;
    storeAtomicDouble(appliedPlaybackRateBits_, command.playbackRate, std::memory_order_relaxed);
    storeAtomicDouble(appliedVolumeBits_, command.volume, std::memory_order_relaxed);
    appliedConfigRevision_.store(command.revision, std::memory_order_release);
    return;
  }
  if (command.type == ControlCommandType::Routing) {
    renderRoutingMode_.store(static_cast<uint32_t>(command.routingMode), std::memory_order_release);
    channelRouter_.setUpmixConfig(command.upmix);
    preloadChannelRouter_.setUpmixConfig(command.upmix);
    return;
  }
  if (command.type == ControlCommandType::DspGraph) {
    if (command.dspEpoch <= appliedRenderDspEpoch_.load(std::memory_order_relaxed)) return;
    renderActiveDspGraph_.store(command.activeDspGraph, std::memory_order_release);
    renderPreloadDspGraph_.store(command.preloadDspGraph, std::memory_order_release);
    renderGaplessEnabled_.store(command.gaplessEnabled, std::memory_order_release);
    storeAtomicDouble(renderCrossfadeSecondsBits_, command.crossfadeSeconds, std::memory_order_release);
    renderCrossfadeResetRequested_.store(true, std::memory_order_release);
    appliedRenderDspEpoch_.store(command.dspEpoch, std::memory_order_release);
    uint64_t appliedRevision = appliedConfigRevision_.load(std::memory_order_relaxed);
    while (command.revision > appliedRevision &&
           !appliedConfigRevision_.compare_exchange_weak(
               appliedRevision,
               command.revision,
               std::memory_order_release,
               std::memory_order_relaxed)) {
    }
  }
}

void AudioPipeline::applyPendingControlCommands() noexcept {
  ControlCommand command;
  for (size_t processed = 0; processed < kControlCommandCapacity; ++processed) {
    if (!controlCommands_.pop(command)) break;
    applyControlCommand(command);
  }
  // Overflow slot coalesces Volume + PlaybackRate field-wise. Apply both so a
  // later Volume publish does not drop a previously coalesced rate (and vice versa).
  if (latestOverflowCommand_.read(&command)) {
    const uint64_t applied = appliedConfigRevision_.load(std::memory_order_relaxed);
    if (command.revision > applied) {
      storeAtomicDouble(appliedVolumeBits_, command.volume, std::memory_order_relaxed);
      storeAtomicDouble(appliedPlaybackRateBits_, command.playbackRate, std::memory_order_relaxed);
      appliedConfigRevision_.store(command.revision, std::memory_order_release);
    }
  }
  if (latestRoutingCommand_.read(&command) && command.revision != appliedLatestRoutingSequence_) {
    applyControlCommand(command);
    appliedLatestRoutingSequence_ = command.revision;
  }
  if (latestDspGraphCommand_.read(&command)) applyControlCommand(command);
}

void AudioPipeline::setDspConfig(const std::string& dspConfigJson) {
  cancelAutoMix("dsp_changed");
  std::shared_ptr<DecodeStream> disabledPreload;
  const DspConfig nextConfig = DspChain::parseConfigJson(dspConfigJson);
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    dspConfig_ = nextConfig;
    renderDitherMode_.store(static_cast<uint32_t>(dspConfig_.ditherMode), std::memory_order_release);
    renderDitherResetRequested_.store(true, std::memory_order_release);
    gaplessEnabled_ = !dopPathActive_ && !nativeDsdPathActive_ && !pcmToDsdPathActive_ && dspConfig_.gapless;
    if (!gaplessEnabled_) {
      disabledPreload = std::move(preloadStream_);
      renderPreloadStream_.store(nullptr, std::memory_order_release);
      crossfadeMixActive_ = false;
      crossfadeFramesProcessed_ = 0;
      crossfadeTotalFrames_ = 0;
      renderCrossfadeResetRequested_.store(true, std::memory_order_release);
    }
    DspChain& activeDspChain = activeDspChainLocked();
    DspChain& spareDspChain = spareDspChainLocked();
    activeDspChain.configure(dspConfig_);
    dspConfig_ = activeDspChain.config();
    spareDspChain.configure(dspConfig_);
    if (decodeFormat_.sampleRate > 0 && decodeFormat_.channelCount > 0) {
      activeDspChain.prepare(decodeFormat_);
      activeDspChain.setTrackContext(DspTrackContext{stream_, currentItem_});
      spareDspChain.prepare(decodeFormat_);
      const DspTrackContext preloadContext =
          preloadStream_ ? DspTrackContext{preloadStream_->stream, preloadStream_->item}
                         : DspTrackContext{stream_, currentItem_};
      spareDspChain.setTrackContext(preloadContext);
    }
    if (outputFormat_.sampleRate > 0 && outputFormat_.channelCount > 0) {
      spectrum_.prepare(outputFormat_, visualizationFftResolutionForConfig(dspConfig_.fftResolution));
      spectrum_.prepareOscilloscope(2048);
    }
    spectrum_.setEnabled(dspConfig_.fftEnabled && visualizationDemand_);
    dspStatus_ = activeDspChain.status();
    preloadDspStatus_ = spareDspChain.status();
    recomputeDspActiveLocked();
    std::string renderDspError;
    publishPreparedRenderDspGraphsLocked(revision, &renderDspError);
    updatePerfectLocked();
    publishStatusLocked();
  }
  if (disabledPreload) {
    std::lock_guard lock(mutex_);
    retireDecodeStreamLocked(std::move(disabledPreload));
  }
}

bool AudioPipeline::setDspGraph(const std::string& graphJson, std::string* error) {
  cancelAutoMix("dsp_changed");
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  dspGraphJson_ = graphJson.empty() ? "{\"graph\":{\"nodes\":[]}}" : graphJson;
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  std::string activeError;
  const bool activeOk = activeDspChain.configureGraphJson(dspGraphJson_, &activeError);
  std::string spareError;
  const bool spareOk = spareDspChain.configureGraphJson(dspGraphJson_, &spareError);
  if (!activeOk || !spareOk) {
    if (error) *error = !activeError.empty() ? activeError : spareError;
    return false;
  }
  dspConfig_ = activeDspChain.config();
  renderDitherMode_.store(static_cast<uint32_t>(dspConfig_.ditherMode), std::memory_order_release);
  renderDitherResetRequested_.store(true, std::memory_order_release);
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  std::string renderDspError;
  if (!publishPreparedRenderDspGraphsLocked(revision, &renderDspError)) {
    if (error) *error = renderDspError;
    return false;
  }
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
  return true;
}

bool AudioPipeline::applyDspState(
    uint64_t revision,
    const std::string& stateJson,
    std::string* error) {
  if (error) error->clear();
  if (revision == 0) {
    if (error) *error = "DSP state revision must be positive";
    return false;
  }
  const auto payloadRevision = json_utils::fieldNumber(stateJson, "revision");
  if (!payloadRevision.has_value() || !std::isfinite(*payloadRevision) ||
      *payloadRevision != std::floor(*payloadRevision) ||
      *payloadRevision != static_cast<double>(revision)) {
    if (error) *error = "DSP state payload revision does not match the requested revision";
    return false;
  }
  const std::string processingJson = json_utils::fieldObject(stateJson, "processing");
  if (processingJson.empty() || json_utils::fieldObject(stateJson, "graph").empty()) {
    if (error) *error = "DSP state payload requires processing and graph objects";
    return false;
  }

  std::shared_ptr<DecodeStream> disabledPreload;
  const DspConfig nextConfig = DspChain::parseConfigJson(processingJson);
  bool pausedCapture = false;
  std::string committedGraphJson = stateJson;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    cancelAutoMixLocked("dsp_changed");
    reclaimRetiredRenderDspGraphsLocked();
    if (activeStream_ && renderDspGraphs_.size() >= kMaxRenderDspGraphGenerations) {
      if (error) *error = "Realtime DSP graph generations are waiting for render-thread ACK";
      return false;
    }

    const bool nextGaplessEnabled =
        !dopPathActive_ && !nativeDsdPathActive_ && !pcmToDsdPathActive_ && nextConfig.gapless;
    const DspTrackContext activeContext{stream_, currentItem_};
    const DspTrackContext preloadContext =
        nextGaplessEnabled && preloadStream_
            ? DspTrackContext{preloadStream_->stream, preloadStream_->item}
            : activeContext;

    // Compile isolated control and render candidates first. DspChain graph
    // compilation mutates its receiver even when IR preparation fails, so no
    // live chain may be reused as a validation scratch object.
    auto activeControlCandidate =
        makeDspGraphCandidateLocked(nextConfig, stateJson, activeContext, error);
    if (!activeControlCandidate) return false;
    auto spareControlCandidate =
        makeDspGraphCandidateLocked(nextConfig, stateJson, preloadContext, error);
    if (!spareControlCandidate) return false;

    std::unique_ptr<DspChain> activeRenderCandidate;
    std::unique_ptr<DspChain> preloadRenderCandidate;
    std::string graphStatusJson = activeControlCandidate->graphStatusJson();
    if (activeStream_ && decodeFormat_.sampleRate > 0 && decodeFormat_.channelCount > 0) {
      activeRenderCandidate =
          makeDspGraphCandidateLocked(nextConfig, stateJson, activeContext, error);
      if (!activeRenderCandidate) return false;
      preloadRenderCandidate =
          makeDspGraphCandidateLocked(nextConfig, stateJson, preloadContext, error);
      if (!preloadRenderCandidate) return false;
      graphStatusJson = activeRenderCandidate->graphStatusJson();
    }

    // Materialize every allocating snapshot before replacing live state. From
    // here through the render ownership hand-off, all operations are moves,
    // atomic stores, or writes into the vector capacity reserved at startup.
    DspConfig committedConfig = activeControlCandidate->config();
    DspStatus committedActiveStatus = activeControlCandidate->status();
    DspStatus committedPreloadStatus = spareControlCandidate->status();

    if (!nextGaplessEnabled && !bridgeGroupOwned_.load(std::memory_order_acquire)) {
      disabledPreload = std::move(preloadStream_);
      renderPreloadStream_.store(nullptr, std::memory_order_release);
      crossfadeMixActive_ = false;
      crossfadeFramesProcessed_ = 0;
      crossfadeTotalFrames_ = 0;
      renderCrossfadeResetRequested_.store(true, std::memory_order_release);
    }
    if (activeUsesPreloadDspChain_) {
      preloadDspChain_ = std::move(activeControlCandidate);
      dspChain_ = std::move(spareControlCandidate);
    } else {
      dspChain_ = std::move(activeControlCandidate);
      preloadDspChain_ = std::move(spareControlCandidate);
    }
    dspConfig_ = std::move(committedConfig);
    dspGraphJson_ = std::move(committedGraphJson);
    gaplessEnabled_ = nextGaplessEnabled;
    dspStatus_ = std::move(committedActiveStatus);
    preloadDspStatus_ = std::move(committedPreloadStatus);
    recomputeDspActiveLocked();
    renderDitherMode_.store(
        static_cast<uint32_t>(dspConfig_.ditherMode),
        std::memory_order_release);
    renderDitherResetRequested_.store(true, std::memory_order_release);
    if (outputFormat_.sampleRate > 0 && outputFormat_.channelCount > 0) {
      spectrum_.prepare(
          outputFormat_,
          visualizationFftResolutionForConfig(dspConfig_.fftResolution));
      spectrum_.prepareOscilloscope(2048);
    }
    spectrum_.setEnabled(dspConfig_.fftEnabled && visualizationDemand_);

    // GetDspGraphStatus is the authoritative external DSP ACK channel. Its
    // revision comes directly from this request; the generic playback config
    // counter remains monotonic when other controls have advanced it first.
    uint64_t requestedRevision = requestedConfigRevision_.load(std::memory_order_relaxed);
    while (revision > requestedRevision &&
           !requestedConfigRevision_.compare_exchange_weak(
               requestedRevision,
               revision,
               std::memory_order_release,
               std::memory_order_relaxed)) {
    }
    commitPreparedRenderDspGraphsLocked(
        revision,
        std::move(activeRenderCandidate),
        std::move(preloadRenderCandidate),
        std::move(graphStatusJson));
    pausedCapture = backendId_ == "bridge-pcm" && state_ == PipelineState::Paused;
    updatePerfectLocked();
    publishStatusLocked();
  }
  if (pausedCapture) {
    // Bridge has no device callback and a paused pull consumes no PCM. Drain in
    // render order under the same transport lock as pullBridgeAudio; never run
    // a second render consumer if the user has since changed outputs.
    std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
    std::lock_guard lock(mutex_);
    if (backendId_ == "bridge-pcm" && state_ == PipelineState::Paused)
      applyPendingControlCommands();
  }
  if (disabledPreload) {
    std::lock_guard lock(mutex_);
    retireDecodeStreamLocked(std::move(disabledPreload));
  }
  return true;
}

std::string AudioPipeline::dspGraphStatusJson() const {
  std::lock_guard lock(mutex_);
  auto json = appliedDspGraphStatusJsonLocked();
  // Keep the acknowledged configuration intact. Only sample render telemetry
  // here, never during graph publication or internal latency queries.
  if (const auto start = json_utils::topLevelFieldValueStart(json, "meter")) {
    if (const auto end = json_utils::matchingContainerEnd(json, *start)) {
      const bool stopped = renderState_.load(std::memory_order_acquire) == PipelineState::Stopped;
      json.replace(*start, *end - *start, stopped ? "null" : outputMeter_.readJson());
    }
  }
  if (const auto* graph = renderActiveDspGraph_.load(std::memory_order_acquire)) {
    graph->updateTimingsJson(json);
  }
  return json;
}

size_t AudioPipeline::renderDspGraphGenerationCountForTests() const {
  std::lock_guard lock(mutex_);
  reclaimRetiredRenderDspGraphsLocked();
  return renderDspGraphs_.size();
}

size_t AudioPipeline::maxRenderDspGraphGenerationCountForTests() const {
  return kMaxRenderDspGraphGenerations;
}

uint64_t AudioPipeline::appliedRenderDspEpochForTests() const noexcept {
  return appliedRenderDspEpoch_.load(std::memory_order_acquire);
}

OutputInfo::RenderPerformanceSnapshot AudioPipeline::renderPerformanceSnapshot() const noexcept {
  OutputInfo::RenderPerformanceSnapshot snapshot;
  snapshot.callbackCount = renderCallbackCount_.load(std::memory_order_relaxed);
  snapshot.totalCallbackNanoseconds = renderTotalCallbackNanoseconds_.load(std::memory_order_relaxed);
  snapshot.peakCallbackNanoseconds = renderPeakCallbackNanoseconds_.load(std::memory_order_relaxed);
  snapshot.totalDeadlineNanoseconds = renderTotalDeadlineNanoseconds_.load(std::memory_order_relaxed);
  snapshot.deadlineMissCount = renderDeadlineMissCount_.load(std::memory_order_relaxed);
  const auto percentile=[](const auto& histogram,uint64_t* count=nullptr) {
    std::array<uint64_t,1002> values{};uint64_t total=0;
    for(size_t i=0;i<values.size();++i)total+=(values[i]=histogram[i].load(std::memory_order_relaxed));
    if(count)*count=total;
    const uint64_t target=total-total/1000;uint64_t sum=0;
    for(size_t i=0;total&&i<values.size();++i)if((sum+=values[i])>=target)return i/1000.;
    return 0.;
  };
  snapshot.p999DeadlineRatioUpper=percentile(renderDeadlineHistogram_);
  return snapshot;
}

void AudioPipeline::recordRenderPerformance(
    size_t frameCount,
    int sampleRate,
    uint64_t elapsedNanoseconds) noexcept {
  // Every render/renderTyped exit path calls this last, after the final use of
  // the stream pointers loaded in that callback. Publishing the epoch sampled
  // at the callback's start tells the control thread which retired streams
  // this (and, because callbacks are serialized, every earlier) callback can
  // no longer touch.
  renderAckedStreamEpoch_.store(renderObservedStreamEpoch_, std::memory_order_release);
  renderCallbackCount_.fetch_add(1, std::memory_order_relaxed);
  renderTotalCallbackNanoseconds_.fetch_add(elapsedNanoseconds, std::memory_order_relaxed);

  uint64_t observedPeak = renderPeakCallbackNanoseconds_.load(std::memory_order_relaxed);
  while (observedPeak < elapsedNanoseconds &&
         !renderPeakCallbackNanoseconds_.compare_exchange_weak(
             observedPeak,
             elapsedNanoseconds,
             std::memory_order_relaxed,
             std::memory_order_relaxed)) {
  }

  if (frameCount == 0 || sampleRate <= 0) return;
  const uint64_t deadlineNanoseconds =
      (static_cast<uint64_t>(frameCount) * 1000000000ULL) / static_cast<uint64_t>(sampleRate);
  if (deadlineNanoseconds == 0) return;
  const auto bucket=elapsedNanoseconds>deadlineNanoseconds?1001:static_cast<size_t>((elapsedNanoseconds*1000+deadlineNanoseconds-1)/deadlineNanoseconds);
  renderDeadlineHistogram_[bucket].fetch_add(1,std::memory_order_relaxed);
  renderTotalDeadlineNanoseconds_.fetch_add(deadlineNanoseconds, std::memory_order_relaxed);
  if (elapsedNanoseconds > deadlineNanoseconds) {
    renderDeadlineMissCount_.fetch_add(1, std::memory_order_relaxed);
  }
}

bool AudioPipeline::setOutputConfig(const OutputConfig& config, std::string* error) {
  if (!pcmSampleRateConstraintsCompatible(config)) {
    if (error) *error = "PCM 采样率与设备能力或允许集合不兼容";
    return false;
  }
  if (config.usbPcmPassthrough && requestedAutoMixMode_.load(std::memory_order_acquire) != TA_AM_OFF) {
    if (error) *error = "USB 原样 PCM 与 AutoMix 冲突；请先关闭 AutoMix";
    return false;
  }
  cancelAutoMix("output_changed");
  std::unique_lock lock(mutex_);
  synchronizeRenderPromotionLocked();
  const OutputConfig previousConfig = outputConfig_;
  const auto applyRoutingLocked = [this](const OutputConfig& nextConfig) {
    ControlCommand routingCommand;
    routingCommand.type = ControlCommandType::Routing;
    routingCommand.routingMode = nextConfig.routingMode;
    routingCommand.upmix = upmixConfigFromOutputConfig(nextConfig);
    if (renderState_.load(std::memory_order_acquire) == PipelineState::Stopped) {
      renderRoutingMode_.store(static_cast<uint32_t>(routingCommand.routingMode), std::memory_order_release);
      channelRouter_.setUpmixConfig(routingCommand.upmix);
      preloadChannelRouter_.setUpmixConfig(routingCommand.upmix);
    } else {
      enqueueControlCommand(routingCommand);
    }
  };
  const auto refreshOpenedOutputLocked = [this](IOutputBackend* output) {
    outputFormat_ = output->outputFormat();
    outputInfo_ = output->outputInfo();
    deviceName_ = output->deviceName();
    outputInfo_.backend = backendId_;
    outputInfo_.deviceName = deviceName_;
    const size_t maxRenderFrames = outputInfo_.bufferSizeFrames > 0
                                       ? static_cast<size_t>(outputInfo_.bufferSizeFrames)
                                       : static_cast<size_t>(std::max(1, outputFormat_.sampleRate / 100));
    prepareRenderScratchLocked(maxRenderFrames);
    if (activeStream_) activeStream_->prepareFloatReadScratch(maxRenderFrames);
    renderChannelCount_.store(std::max(1, outputFormat_.channelCount), std::memory_order_release);
    renderOutputFormat_ = outputFormat_;
  };

  if (!output_ || !outputTopologyChanged(backendId_, previousConfig, config)) {
    outputConfig_ = config;
    applyRoutingLocked(config);
    if (output_ && !output_->setOutputConfig(pcmToDsdPathActive_ ? dsdWireConfig(config) : config, error)) {
      outputConfig_ = previousConfig;
      applyRoutingLocked(previousConfig);
      return false;
    }
    if (output_) refreshOpenedOutputLocked(output_.get());
    updatePerfectLocked();
    publishStatusLocked();
    return true;
  }

  // WASAPI fixes its mode/buffer duration during Initialize; ASIO fixes its
  // buffer geometry and output channel numbers during createBuffers.
  // Keep render callbacks silent while the current backend is fully stopped,
  // then only publish the requested config after the candidate has reopened
  // and started. The previous topology is reopened on every candidate failure.
  const std::string backendLabel = backendId_ == "asio" ? "ASIO" : backendId_ == "usb-direct" ? "USB Direct" : "WASAPI Exclusive";
  renderState_.store(PipelineState::Paused, std::memory_order_release);
  lock.unlock();
  // The reopen below runs with mutex_ released; serialize it against
  // play/stop/skipToPreloaded (transportMutex_) and re-validate the backend
  // under the lock — a concurrent transport operation may have replaced or
  // closed output_ while we waited.
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  IOutputBackend* output = nullptr;
  AudioFormat requestedFormat;
  std::string deviceId;
  PipelineState previousState = PipelineState::Stopped;
  {
    std::lock_guard revalidate(mutex_);
    output = output_.get();
    requestedFormat = outputFormat_;
    deviceId = deviceId_;
    previousState = state_;
  }
  if (!output) {
    // The backend went away while we waited for the transport lock; nothing
    // to reopen, so fall through to the stopped-path bookkeeping.
    std::lock_guard revalidate(mutex_);
    outputConfig_ = config;
    applyRoutingLocked(config);
    updatePerfectLocked();
    publishStatusLocked();
    return true;
  }

  const auto startOutput = [this, output](std::string* startError) {
    return output->startTyped(
        [this](PcmBlock& block) { return renderTyped(block); },
        [this](float* data, size_t frames) { return render(data, frames); },
        [this](OutputBackendEvent event, const std::string& message) {
          std::lock_guard eventLock(mutex_);
          outputEventMessage_ = message;
          if (event == OutputBackendEvent::DeviceInvalidated) {
            deviceInvalidated_ = true;
          } else if (event == OutputBackendEvent::RenderError) {
            renderError_ = true;
          }
          state_ = PipelineState::Stopped;
          renderState_.store(PipelineState::Stopped, std::memory_order_release);
        },
        startError);
  };
  const auto reopen = [&](const OutputConfig& nextConfig, std::string* reopenError) {
    output->stop();
    output->close();
    if (!output->setOutputConfig(pcmToDsdPathActive_ ? dsdWireConfig(nextConfig) : nextConfig, reopenError)) return false;
    if (!output->open(deviceId, requestedFormat, reopenError)) return false;
    lock.lock();
    refreshOpenedOutputLocked(output);
    lock.unlock();
    return startOutput(reopenError);
  };

  std::string candidateError;
  bool candidateStarted = reopen(config, &candidateError);
  if (candidateStarted) {
    lock.lock();
    const bool candidateRaisedOutputFailure =
        deviceInvalidated_.load(std::memory_order_acquire) || renderError_.load(std::memory_order_acquire);
    if (candidateRaisedOutputFailure) {
      candidateError = outputEventMessage_.empty() ? backendLabel + " candidate reported an output failure" :
                                                     outputEventMessage_;
      candidateStarted = false;
    }
    lock.unlock();
  }
  if (!candidateStarted) {
    std::string rollbackError;
    const bool rollbackStarted = reopen(previousConfig, &rollbackError);
    lock.lock();
    outputConfig_ = previousConfig;
    if (rollbackStarted) {
      refreshOpenedOutputLocked(output);
      deviceInvalidated_ = false;
      renderError_ = false;
      state_ = previousState;
      renderState_.store(previousState, std::memory_order_release);
      updatePerfectLocked();
      publishStatusLocked();
      if (error) {
        *error = backendLabel + " topology update failed and the previous topology was restored: " +
                 candidateError;
      }
    } else {
      state_ = PipelineState::Stopped;
      renderState_.store(PipelineState::Stopped, std::memory_order_release);
      outputInfo_.perfectReasonCode = "topology_rollback_failed";
      outputInfo_.perfectReason = rollbackError.empty() ? backendLabel + " rollback failed" : rollbackError;
      publishStatusLocked();
      if (error) {
        *error = backendLabel + " topology update failed: " + candidateError +
                 "; rollback failed: " + rollbackError;
      }
    }
    return false;
  }

  lock.lock();
  outputConfig_ = config;
  refreshOpenedOutputLocked(output);
  applyRoutingLocked(config);
  state_ = previousState;
  renderState_.store(previousState, std::memory_order_release);
  updatePerfectLocked();
  publishStatusLocked();
  return true;
}

bool AudioPipeline::loadImpulseResponse(const std::string& path, std::string* error) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  const bool ok = activeDspChain.loadImpulseResponse(path, error);
  if (ok) {
    std::string spareError;
    spareDspChain.loadImpulseResponse(path, &spareError);
    dspConfig_ = activeDspChain.config();
    const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
    std::string renderDspError;
    if (!publishPreparedRenderDspGraphsLocked(revision, &renderDspError) && error && error->empty()) {
      *error = renderDspError;
    }
  }
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
  return ok;
}

void AudioPipeline::unloadImpulseResponse() {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  activeDspChain.unloadImpulseResponse();
  spareDspChain.unloadImpulseResponse();
  dspConfig_ = activeDspChain.config();
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  std::string renderDspError;
  publishPreparedRenderDspGraphsLocked(revision, &renderDspError);
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
}

ConvolverInfo AudioPipeline::convolverInfo() const {
  std::lock_guard lock(mutex_);
  return activeDspChainLocked().convolverInfo();
}

bool AudioPipeline::setEqBands(const std::string& json, std::string* error) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  const bool ok = activeDspChain.setEqBandsFromJson(json, error);
  if (ok) spareDspChain.setEqBandsFromJson(json, error);
  if (ok) {
    dspConfig_ = activeDspChain.config();
    const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
    std::string renderDspError;
    if (!publishPreparedRenderDspGraphsLocked(revision, &renderDspError) && error && error->empty()) {
      *error = renderDspError;
    }
  }
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
  return ok;
}

bool AudioPipeline::setEqPreset(const std::string& json, std::string* error) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  const bool ok = activeDspChain.setEqPresetFromJson(json, error);
  if (ok) spareDspChain.setEqPresetFromJson(json, error);
  if (ok) {
    dspConfig_ = activeDspChain.config();
    const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
    std::string renderDspError;
    if (!publishPreparedRenderDspGraphsLocked(revision, &renderDspError) && error && error->empty()) {
      *error = renderDspError;
    }
  }
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
  return ok;
}

void AudioPipeline::setCrossfeedStrength(double strength) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  activeDspChain.setCrossfeedStrength(strength);
  spareDspChain.setCrossfeedStrength(strength);
  dspConfig_ = activeDspChain.config();
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  std::string renderDspError;
  publishPreparedRenderDspGraphsLocked(revision, &renderDspError);
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
}

void AudioPipeline::setReplayGainMode(ReplayGainMode mode, double preampDb, double fallbackDb, bool clip) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  activeDspChain.setReplayGainMode(mode, preampDb, fallbackDb, clip);
  spareDspChain.setReplayGainMode(mode, preampDb, fallbackDb, clip);
  dspConfig_ = activeDspChain.config();
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  std::string renderDspError;
  publishPreparedRenderDspGraphsLocked(revision, &renderDspError);
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
}

void AudioPipeline::refreshQueueReplayGainTags(const QueueItem& item) {
  if (item.source.empty()) return;
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  refreshQueueReplayGainTagsLocked(item);
}

void AudioPipeline::refreshQueueReplayGainTagsLocked(const QueueItem& item) {
  bool changed = false;

  auto overlayItemFields = [](QueueItem& target, const QueueItem& source) {
    if (source.replayGainTrackGainDb) target.replayGainTrackGainDb = source.replayGainTrackGainDb;
    if (source.replayGainAlbumGainDb) target.replayGainAlbumGainDb = source.replayGainAlbumGainDb;
    if (source.replayGainTrackPeak) target.replayGainTrackPeak = source.replayGainTrackPeak;
    if (source.replayGainAlbumPeak) target.replayGainAlbumPeak = source.replayGainAlbumPeak;
    if (source.r128TrackGainDb) target.r128TrackGainDb = source.r128TrackGainDb;
    if (source.r128AlbumGainDb) target.r128AlbumGainDb = source.r128AlbumGainDb;
    if (source.measuredIntegratedLufs) target.measuredIntegratedLufs = source.measuredIntegratedLufs;
    if (source.measuredTruePeakDb) target.measuredTruePeakDb = source.measuredTruePeakDb;
  };

  if (sameQueueSegment(currentItem_, item)) {
    overlayItemFields(currentItem_, item);
    applyQueueReplayGainTags(currentItem_, stream_.replayGain);
    if (activeStream_) {
      overlayItemFields(activeStream_->item, currentItem_);
      activeStream_->stream.replayGain = stream_.replayGain;
    }
    changed = true;
  }

  if (preloadStream_ && sameQueueSegment(preloadStream_->item, item)) {
    overlayItemFields(preloadStream_->item, item);
    applyQueueReplayGainTags(preloadStream_->item, preloadStream_->stream.replayGain);
    changed = true;
  }

  if (!changed) return;

  DspChain& activeDspChain = activeDspChainLocked();
  DspChain& spareDspChain = spareDspChainLocked();
  activeDspChain.setTrackContext(DspTrackContext{stream_, currentItem_});
  if (preloadStream_) {
    spareDspChain.setTrackContext(DspTrackContext{preloadStream_->stream, preloadStream_->item});
  } else {
    spareDspChain.setTrackContext(DspTrackContext{stream_, currentItem_});
  }
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  std::string renderDspError;
  publishPreparedRenderDspGraphsLocked(revision, &renderDspError);
  dspStatus_ = activeDspChain.status();
  preloadDspStatus_ = spareDspChain.status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
}

void AudioPipeline::setNativeDspPluginChain(const std::string& json) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  nativeDspPluginChainJson_ = json.empty() ? "{\"plugins\":[]}" : json;
  dspChain_->setNativeDspPluginChain(nativeDspPluginChainJson_);
  preloadDspChain_->setNativeDspPluginChain(nativeDspPluginChainJson_);
  const uint64_t revision = requestedConfigRevision_.fetch_add(1, std::memory_order_acq_rel) + 1;
  std::string renderDspError;
  publishPreparedRenderDspGraphsLocked(revision, &renderDspError);
  dspStatus_ = activeDspChainLocked().status();
  preloadDspStatus_ = spareDspChainLocked().status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  publishStatusLocked();
}

std::string AudioPipeline::nativeDspPluginStatusJson() const {
  std::lock_guard lock(mutex_);
  return activeDspChainLocked().nativeDspPluginStatusJson();
}

void AudioPipeline::resetPreloadOverlap() {
  cancelAutoMix("transport_changed");
  std::optional<QueueItem> upcoming;
  {
    std::lock_guard lock(mutex_);
    if (preloadStream_) upcoming = preloadStream_->item;
  }
  if (!upcoming) return;
  preloadNext(std::nullopt, nullptr);
  renderCrossfadeResetRequested_.store(true, std::memory_order_release);
  preloadNext(upcoming, nullptr);
}

bool AudioPipeline::rebindQueue(const QueueItem& expected,
                                const std::optional<QueueItem>& upcoming,
                                const std::function<void()>& commit, bool* preloadNeeded, const QueueItem* selected) {
  std::lock_guard lock(mutex_);
  QueueTransitionWrite transition(queueRebindExclusive_, queueTransitionReaders_);
  if (!transition.acquired) return false;
  synchronizeRenderPromotionLocked();
  // A pending same-file/repeated-track promotion is significant even when its
  // media identity is identical. The engine clock must consume it first.
  if (trackStarted_.load() || ended_.load()) return false;
  if (activeStream_ && (currentItem_.id != expected.id ||
      !sameQueueSegment(currentItem_, expected))) return false;

  commit();
  bridgeGroupAdvance_.store(false, std::memory_order_release);
  cancelAutoMixLocked("queue_changed");
  if (selected && activeStream_) {
    currentItem_.queueEntryId = activeStream_->item.queueEntryId = selected->queueEntryId;
    currentItem_.logicalQueueEnd = activeStream_->item.logicalQueueEnd = selected->logicalQueueEnd;
    // Apply offline measurements only after the occurrence/stream CAS. Do not
    // reload transport or rebuild the render graph on ordinary lookahead changes.
    if (selected->measuredIntegratedLufs &&
        (selected->measuredIntegratedLufs != currentItem_.measuredIntegratedLufs ||
         selected->measuredTruePeakDb != currentItem_.measuredTruePeakDb)) {
      refreshQueueReplayGainTagsLocked(*selected);
    }
  }
  if (preloadStream_ && (!upcoming || preloadStream_->item.id != upcoming->id ||
      !sameQueueSegment(preloadStream_->item, *upcoming))) {
    renderPreloadStream_.store(nullptr, std::memory_order_release);
    retireDecodeStreamLocked(std::move(preloadStream_));
    publishRenderDspPointerTransitionLocked(publishedActiveDspGraph_, nullptr);
    preloadDspStatus_ = {};
    renderCrossfadeResetRequested_.store(true, std::memory_order_release);
  }
  if (preloadStream_ && upcoming) {
    preloadStream_->item.queueEntryId = upcoming->queueEntryId;
    preloadStream_->item.logicalQueueEnd = upcoming->logicalQueueEnd;
  }
  if (preloadNeeded) *preloadNeeded = upcoming.has_value() && !preloadStream_;
  return true;
}

bool AudioPipeline::preloadNext(const std::optional<QueueItem>& item, std::string* error) {
  cleanupRetiredDecodeStreams();

  if (!item || item->source.empty()) {
    std::shared_ptr<DecodeStream> previous;
    {
      std::lock_guard lock(mutex_);
      synchronizeRenderPromotionLocked();
      cancelAutoMixLocked("next_source_changed");
      previous = std::move(preloadStream_);
      renderPreloadStream_.store(nullptr, std::memory_order_release);
      publishRenderDspPointerTransitionLocked(
          publishedActiveDspGraph_,
          nullptr);
      preloadDspStatus_ = {};
      lastPreloadFormatMismatch_ = false;
      publishStatusLocked();
    }
    if (previous) {
      std::lock_guard lock(mutex_);
      retireDecodeStreamLocked(std::move(previous));
    }
    return true;
  }

  AudioFormat outputFormat;
  bool gapless = false;
  uint32_t bufferSizeFrames = 0;
  DspResamplerQuality resamplerQuality = DspResamplerQuality::Native;
  DspResamplerPhase resamplerPhase = DspResamplerPhase::Linear;
  bool continuityFirst = false;
  OutputConfig rateConfig;
  int fixedSampleRate = 0;
  bool activeIsDsd = false;
  bool typedPassthrough = false;
  AudioFormat activeSourceFormat;
  bool autoMixEnabled = false;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    if (preloadStream_ && sameQueueSegment(preloadStream_->item, *item)) {
      return true;
    }
    outputFormat = activeStream_ && !activeStream_->typedPassthrough ? decodeFormat_ : outputFormat_;
    autoMixEnabled = autoMixMode_ != TA_AM_OFF;
    gapless = gaplessEnabled_ || autoMixEnabled || bridgeGroupOwned_.load(std::memory_order_acquire);
    bufferSizeFrames = outputInfo_.bufferSizeFrames;
    resamplerQuality = activeStream_ ? activeStream_->actualResamplerQuality : dspConfig_.resamplerQuality;
    resamplerPhase = activeStream_ ? activeStream_->actualResamplerPhase : dspConfig_.resamplerPhase;
    continuityFirst = outputConfig_.continuityFirst;
    rateConfig = outputConfig_;
    fixedSampleRate = outputStageRequestFromGraphJson(dspGraphJson_).targetSampleRate;
    activeIsDsd = stream_.isDsd;
    typedPassthrough = activeStream_ && activeStream_->typedPassthrough;
    if (activeStream_) activeSourceFormat = activeStream_->stream.sourceFormat;
  }
  if (!gapless || outputFormat.sampleRate <= 0 || outputFormat.channelCount <= 0) return false;

  preloadNext(std::nullopt, nullptr);

  auto stream = makeDecodeStream(std::atomic_load(&inputFactory_));
  if (!stream->openSource(*item, error)) {
    std::lock_guard lock(mutex_);
    lastPreloadFormatMismatch_ = true;
    publishStatusLocked();
    return false;
  }
  stream->setResamplerQuality(resamplerQuality);
  stream->setResamplerPhase(resamplerPhase);
  if (stream->sourceStampKnown && bridgeGroupOwned_.load(std::memory_order_acquire)) stream->precisePcmSeek = true;
  const auto& sourceFormat = stream->stream.sourceFormat;
  const bool sourceCompatible = typedPassthrough
      ? pcmFormatsSemanticallyMatch(sourceFormat, activeSourceFormat) &&
              pcmFormatsPreserveSource(sourceFormat, outputFormat)
      : pcmFormatsExactMatch(sourceFormat, activeSourceFormat);
  // A constrained request can put different source rates on the same PCM stream.
  // A family boundary that selects another rate must still reopen normally.
  const bool ratePolicyActive = rateConfig.sampleRateFamilySync || !rateConfig.allowedSampleRates.empty();
  const auto selectedRate = [&](int sourceRate) {
    const int preferred = continuityFirst ? rateConfig.continuitySampleRate : fixedSampleRate > 0 ? fixedSampleRate : sourceRate;
    return selectPcmSampleRate(sourceRate, preferred, rateConfig, fixedSampleRate > 0 && !continuityFirst);
  };
  const auto activeRate = selectedRate(activeSourceFormat.sampleRate);
  const auto nextRate = selectedRate(sourceFormat.sampleRate);
  const bool policyCompatible = ratePolicyActive && !typedPassthrough && activeRate && nextRate &&
      *activeRate == *nextRate && pcmChannelLayoutsCompatible(sourceFormat, activeSourceFormat);
  if (stream->stream.isDsd || activeIsDsd ||
      (!continuityFirst && !autoMixEnabled && !sourceCompatible && !policyCompatible) ||
      (ratePolicyActive && activeRate != nextRate)) {
    if (error) *error = stream->stream.isDsd || activeIsDsd ? "DSD 不参与 PCM 连续预加载" : "原样优先：相邻来源格式不同";
    std::lock_guard lock(mutex_);
    lastPreloadFormatMismatch_ = true;
    publishStatusLocked();
    return false;
  }
  // Preserve the device's actual PCM representation for a raw preload, including
  // packed Int24 / Int24-in-32 containers. Float32 conversion would lose Int32 bits.
  if (!stream->configure(outputFormat, 0.0, error, typedPassthrough) ||
      (typedPassthrough && !pcmFormatsExactMatch(stream->bufferFormat(), outputFormat))) {
    std::lock_guard lock(mutex_);
    lastPreloadFormatMismatch_ = true;
    publishStatusLocked();
    return false;
  }
  const size_t maxRenderFrames = bufferSizeFrames > 0
                                     ? static_cast<size_t>(bufferSizeFrames)
                                     : static_cast<size_t>(std::max(1, outputFormat.sampleRate / 100));
  stream->prepareFloatReadScratch(maxRenderFrames);
  stream->start();

  std::shared_ptr<DecodeStream> previous;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    previous = std::move(preloadStream_);
    preloadStream_ = std::move(stream);
    lastPreloadFormatMismatch_ = false;
    DspChain& spareDspChain = spareDspChainLocked();
    spareDspChain.configure(dspConfig_);
    spareDspChain.prepare(decodeFormat_);
    spareDspChain.setTrackContext(DspTrackContext{preloadStream_->stream, preloadStream_->item});
    preloadDspStatus_ = spareDspChain.status();
    std::string renderDspError;
    if (!publishPreparedRenderPreloadDspGraphLocked(&renderDspError)) {
      if (error && error->empty()) {
        *error = renderDspError.empty() ? "Failed to prepare preloaded DSP graph" : renderDspError;
      }
      renderPreloadStream_.store(nullptr, std::memory_order_release);
      preloadStream_.reset();
      lastPreloadFormatMismatch_ = true;
    } else {
      renderPreloadStream_.store(preloadStream_.get(), std::memory_order_release);
    }
    publishStatusLocked();
  }
  if (previous) {
    std::lock_guard lock(mutex_);
    retireDecodeStreamLocked(std::move(previous));
  }
  return true;
}

bool AudioPipeline::skipToPreloaded(const QueueItem& item, std::string* error) {
  cancelAutoMix("manual_skip");
  std::lock_guard<std::recursive_mutex> transportLock(transportMutex_);
  std::shared_ptr<DecodeStream> oldActive;
  {
    std::lock_guard lock(mutex_);
    synchronizeRenderPromotionLocked();
    // The live overlap state lives on the render thread. crossfadeMixActive_ is
    // the control-side mirror and is never set, so reading it here let a
    // mid-overlap promotion skip already-consumed preload frames.
    if (renderCrossfadeMixActive_.load(std::memory_order_acquire) ||
        (preloadStream_ && preloadStream_->crossfadeConsumedFrames.load(std::memory_order_acquire) > 0)) {
      if (error) *error = "crossfade overlap 已经消耗了预加载流起始数据";
      return false;
    }
    if (!preloadStream_ || !sameQueueSegment(preloadStream_->item, item)) {
      if (error) *error = "下一首尚未完成预加载";
      return false;
    }
    clearLoopRange();
    oldActive = std::move(activeStream_);
    activeStream_ = std::move(preloadStream_);
    preloadStream_.reset();
    renderActiveStream_.store(activeStream_.get(), std::memory_order_release);
    renderPreloadStream_.store(nullptr, std::memory_order_release);
    stream_ = activeStream_->stream;
    currentItem_ = activeStream_->item;
    renderedFrames_ = 0;
    renderVolumeCurrentBits_.store(doubleBits(-1.0), std::memory_order_relaxed);
    resetRateResampler();
    ended_ = false;
    trackStarted_ = true;
    activeUsesPreloadDspChain_ = !activeUsesPreloadDspChain_;
    renderActiveUsesPreloadDspChain_.store(activeUsesPreloadDspChain_, std::memory_order_release);
    DspChain* const nextRenderDspGraph = publishedPreloadDspGraph_;
    publishRenderDspPointerTransitionLocked(nextRenderDspGraph, nullptr);
    dspStatus_ = preloadDspStatus_;
    preloadDspStatus_ = {};
    recomputeDspActiveLocked();
    crossfadeMixActive_ = false;
    crossfadeFramesProcessed_ = 0;
    crossfadeTotalFrames_ = 0;
    renderCrossfadeResetRequested_.store(true, std::memory_order_release);
    updatePerfectLocked();
    publishStatusLocked();
  }
  if (oldActive) {
    std::lock_guard lock(mutex_);
    retireDecodeStreamLocked(std::move(oldActive));
  }
  return true;
}

void AudioPipeline::applyPauseFadeStatus(PipelineStatus& status) const {
  if (!pauseFade_.active()) return;
  status.sourceExact = false;
  status.outputPerfect = false;
  status.outputInfo.sourceExact = false;
  status.outputInfo.outputPerfect = false;
  status.outputInfo.pcmPassthrough = false;
  status.outputInfo.perfectReasonCode = "pause_fade_active";
  status.outputInfo.perfectReason = "Pause fade changes sample levels temporarily";
  status.perfectReason = status.outputInfo.perfectReason;
}

PipelineStatus AudioPipeline::buildStatusLocked() {
  PipelineStatus status;
  status.state = state_;
  const DecodeStream* rendering = renderActiveStream_.load(std::memory_order_acquire);
  const DecodeStream* owner = rendering == activeStream_.get() ? activeStream_.get()
      : rendering == preloadStream_.get() ? preloadStream_.get() : nullptr;
  status.buffering = state_ == PipelineState::Playing && owner && owner->bufferGate.waiting();
  const int positionSampleRate = positionSampleRateForStream(stream_, outputFormat_);
  status.positionSeconds =
      positionSampleRate > 0
          ? static_cast<double>(renderedFrames_.load()) / static_cast<double>(positionSampleRate)
          : 0.0;
  status.stream = stream_;
  // Live ICY title: read from decoder under its internal mutex (decode-thread safe).
  if (activeStream_ && activeStream_->decoder) {
    const std::string title = activeStream_->decoder->streamTitle();
    if (!title.empty()) status.stream.streamTitle = title;
  }
  status.outputFormat = outputFormat_;
  OutputInfo backendInfo = output_ ? output_->outputInfo() : outputInfo_;
  // backend is the selected main route; actualBackend identifies the wire
  // backend, including an explicitly configured DSD compatibility route.
  backendInfo.backend = backendId_;
  backendInfo.sourceExact = outputInfo_.sourceExact;
  backendInfo.outputPerfect = outputInfo_.outputPerfect;
  backendInfo.pcmPassthrough = outputInfo_.pcmPassthrough;
  backendInfo.resampled = outputInfo_.resampled;
  backendInfo.isDsd = outputInfo_.isDsd;
  backendInfo.dsdMode = outputInfo_.dsdMode;
  backendInfo.dsdRate = outputInfo_.dsdRate;
  backendInfo.actualDsdRate = outputInfo_.actualDsdRate;
  backendInfo.dsdRatePolicy = outputInfo_.dsdRatePolicy;
  backendInfo.dsdConversion = outputInfo_.dsdConversion;
  backendInfo.dsdConversionReason = outputInfo_.dsdConversionReason;
  if (pcmToDsdPathActive_) {
    auto& d = backendInfo.diagnostics;
    d.dsdTransport = dopPathActive_ ? "dop" : "native";
    d.dsdSourcePacking.clear();
    d.dsdSourceBitOrder.clear();
    d.semanticSampleRate = stream_.generatedDsdSampleRate;
    if (d.transportSampleRate <= 0)
      d.transportSampleRate = dopPathActive_ ? outputFormat_.sampleRate : stream_.generatedDsdSampleRate / 8;
    d.typedRawPath = true;
    d.processingBypassed = false;
  } else if (stream_.isDsd) {
    backendInfo.diagnostics.dsdSourceBitOrder = outputInfo_.diagnostics.dsdSourceBitOrder;
    backendInfo.diagnostics.dsdSourcePacking = outputInfo_.diagnostics.dsdSourcePacking;
    if (backendInfo.diagnostics.dsdTransport.empty()) {
      backendInfo.diagnostics.dsdTransport = outputInfo_.diagnostics.dsdTransport;
    }
    backendInfo.diagnostics.typedRawPath = outputInfo_.diagnostics.typedRawPath;
    backendInfo.diagnostics.processingBypassed = outputInfo_.diagnostics.processingBypassed;
  }
  if (!stream_.isDsd) {
    backendInfo.diagnostics.typedRawPath = typedPassthroughActive_;
    backendInfo.diagnostics.processingBypassed = typedPassthroughActive_;
  }
  // The pipeline, not the backend, selects the DSD compatibility route.
  backendInfo.diagnostics.dsdRouteOverrideActive = outputInfo_.diagnostics.dsdRouteOverrideActive;
  backendInfo.diagnostics.dsdRouteBackend = outputInfo_.diagnostics.dsdRouteBackend;
  backendInfo.diagnostics.dsdRouteDevice = outputInfo_.diagnostics.dsdRouteDevice;
  backendInfo.diagnostics.dsdRouteFallbackReason = outputInfo_.diagnostics.dsdRouteFallbackReason;
  if (stream_.isDsd && stream_.dsdMode != DsdMode::Native && nativeDsdFallbackFacts_.has_value()) {
    applyNativeDsdRuntimeFacts(&backendInfo, *nativeDsdFallbackFacts_);
  } else if (output_) {
    applyNativeDsdRuntimeFacts(&backendInfo, output_->nativeDsdRuntimeFacts());
  }
  const DsdMuteGuardPlan mutePlan = dsdMuteGuard_.plan();
  const DsdMuteState muteState = dsdMuteGuard_.state();
  backendInfo.diagnostics.dsdMuteState = DsdMuteGuard::stateName(muteState);
  backendInfo.diagnostics.dsdMuteTransition = DsdMuteGuard::transitionName(mutePlan.transition);
  backendInfo.diagnostics.dsdMutePreRollFrames = mutePlan.preRollFrames;
  backendInfo.diagnostics.dsdMutePostRollFrames = mutePlan.postRollFrames;
  backendInfo.diagnostics.dsdMuteTimeoutFrames = mutePlan.timeoutFrames;
  backendInfo.diagnostics.dsdMuteFallback =
      muteState == DsdMuteState::Fallback ? "DSD mute guard lock timeout; output stopped" : "";
  backendInfo.channelRoutingMode = outputInfo_.channelRoutingMode;
  backendInfo.perfectReasonCode =
      muteState == DsdMuteState::Fallback ? "dsd_mute_lock_timeout" : outputInfo_.perfectReasonCode;
  backendInfo.perfectReason = muteState == DsdMuteState::Fallback
                                  ? "DSD transport lock timed out; output stopped"
                                  : outputInfo_.perfectReason;
  if (muteState == DsdMuteState::Fallback) {
    backendInfo.sourceExact = false;
    backendInfo.outputPerfect = false;
  }
  backendInfo.renderPerformance = renderPerformanceSnapshot();
  status.outputInfo = backendInfo;
  status.backendId = backendId_;
  status.deviceName = deviceName_;
  status.currentItem = currentItem_;
  status.sourceTimelineExact = activeStream_ && activeStream_->sourceTimelineExact.load();
  status.dspActive = dspActive_;
  status.replayGainActive = dspStatus_.replayGainActive;
  status.loudnormActive = dspStatus_.loudnormActive;
  status.eqActive = dspStatus_.eqActive;
  status.convolverActive = dspStatus_.convolverActive;
  status.crossfeedActive = dspStatus_.crossfeedActive;
  status.nativeDspActive = dspStatus_.nativeDspActive;
  status.crossfadeActive = (dspStatus_.crossfadeActive || dspConfig_.crossfadeSeconds > 0.0001);
  status.fftActive = spectrum_.isActive();
  status.irResampled = dspStatus_.irResampled;
  status.replayGainDb = dspStatus_.replayGainDb;
  status.crossfeedStrength = dspStatus_.crossfeedStrength;
  status.crossfadeSeconds = status.crossfadeActive ? dspConfig_.crossfadeSeconds : 0.0;
  const auto crossfadeDecision = decideCrossfade(
      dspConfig_.crossfadeSeconds, dspConfig_.crossfadeContent, currentItem_,
      preloadStream_ ? &preloadStream_->item : nullptr, stream_.durationSeconds,
      preloadStream_ ? preloadStream_->stream.durationSeconds : 0, stream_.isDsd,
      loadAtomicDouble(requestedPlaybackRateBits_));
  status.crossfadeMixActive = renderCrossfadeMixActive_.load(std::memory_order_acquire);
  status.crossfadeEffectiveSeconds = crossfadeDecision.seconds;
  if (status.crossfadeMixActive && outputFormat_.sampleRate > 0) {
    status.crossfadeEffectiveSeconds = static_cast<double>(renderCrossfadeTotalFrames_.load(std::memory_order_acquire)) /
                                      outputFormat_.sampleRate;
  }
  status.crossfadeCurve = dspConfig_.crossfadeEqualPower ? "equal-power" : "linear";
  status.crossfadeBlockedReason = crossfadeDecision.reason;
  if (crossfadeDecision.seconds > 0 && !preloadStream_->readyForRender()) {
    status.crossfadeEffectiveSeconds = 0;
    status.crossfadeBlockedReason = "buffering";
  }
  status.convolverLatencyFrames = dspStatus_.convolverLatencyFrames;
  status.partitionSize = dspStatus_.partitionSize;
  status.channelMappingMode = dspStatus_.channelMappingMode;
  status.nativeDspJson = dspStatus_.nativeDspJson;
  status.dspGraphJson = appliedDspGraphStatusJsonLocked();
  status.sourceExact = muteState != DsdMuteState::Fallback && outputInfo_.sourceExact;
  status.outputPerfect = muteState != DsdMuteState::Fallback && outputPerfect_;
  status.gaplessActive =
      gaplessEnabled_ && crossfadeDecision.seconds <= 0.0001 && preloadStream_ != nullptr &&
      preloadStream_->readyForRender() && !status.crossfadeMixActive;
  status.preloadReady = preloadStream_ && preloadStream_->readyForRender();
  if (preloadStream_) {
    status.preloadedItem = preloadStream_->item;
    status.preloadedItem->durationSeconds = preloadStream_->stream.durationSeconds;
  }
  // Canonical blocked-reason priority: user intent first, then path gates, then format.
  if (!dspConfig_.gapless) {
    status.gaplessBlockedReason = "disabled";
  } else if (crossfadeDecision.seconds > 0.0001 || status.crossfadeMixActive) {
    status.gaplessBlockedReason = "crossfade";
  } else if (dopPathActive_ || nativeDsdPathActive_) {
    status.gaplessBlockedReason = "dsd_path";
  } else if (lastPreloadFormatMismatch_ && !preloadStream_) {
    status.gaplessBlockedReason = "format_mismatch";
  } else if (!gaplessEnabled_) {
    // Intent on but internal path still cannot preload.
    status.gaplessBlockedReason = "disabled";
  } else {
    status.gaplessBlockedReason.clear();
  }
  status.perfectReason = perfectReason_;
  status.requestedConfigRevision = requestedConfigRevision_.load(std::memory_order_acquire);
  status.appliedConfigRevision = appliedConfigRevision_.load(std::memory_order_acquire);
  status.autoMixMode = autoMixMode_ == TA_AM_NATURAL ? "natural" : autoMixMode_ == TA_AM_DJ ? "dj" : "off";
  status.autoMixState = autoMixMode_ == TA_AM_OFF ? "off" : "degraded";
  status.autoMixReason = autoMixReason_;
  status.autoMixDecodeMs = autoMixDecodeMs_; status.autoMixPrepareMs = autoMixPrepareMs_;
  if (autoMix_) {
    const auto s = autoMix_->state.load(std::memory_order_acquire);
    status.autoMixState = s == AutoMixGeneration::Preparing ? "preparing" :
        s == AutoMixGeneration::Ready || s == AutoMixGeneration::Armed ? "ready" :
        s == AutoMixGeneration::Mixing ? "mixing" :
        s == AutoMixGeneration::Completed ? "completed" : "degraded";
    status.autoMixPlanId = autoMix_->binding.plan_id;
    if (autoMix_->prepared && (s == AutoMixGeneration::Ready ||
        s == AutoMixGeneration::Armed || s == AutoMixGeneration::Mixing ||
        s == AutoMixGeneration::Completed)) {
      status.autoMixDurationSeconds = static_cast<double>(ta_am_prepared_spec(autoMix_->prepared)->output_frames) / autoMix_->binding.sample_rate;
      status.autoMixStemEnhanced = autoMix_->materialUsed[0] && autoMix_->materialUsed[1];
      status.autoMixStrategy = ta_am_transition_name(ta_am_prepared_spec(autoMix_->prepared)->kind);
    }
  }
  if (outputFormat_.sampleRate > 0) {
    status.autoMixOutputSeconds = static_cast<double>(autoMixOutputFrame_.load()) / outputFormat_.sampleRate;
    status.autoMixNextSourceSeconds = static_cast<double>(autoMixNextSourceFrame_.load()) / outputFormat_.sampleRate;
  }
  applyPauseFadeStatus(status);
  return status;
}

PipelineStatus AudioPipeline::fallbackStatus() const {
  std::lock_guard lock(statusMutex_);
  // `state` is the user-visible transport state. `renderState_` is a
  // callback-side implementation detail and may be temporarily Paused while
  // WASAPI Exclusive reopens its topology. Do not expose that transient state
  // when the pipeline mutex is contended; status() will take the mutex for
  // end-of-file, device-invalidated, and render-error snapshots.
  PipelineStatus status = lastStatus_;
  const int positionSampleRate = positionSampleRateForStream(status.stream, status.outputFormat);
  status.positionSeconds =
      positionSampleRate > 0
          ? static_cast<double>(renderedFrames_.load()) / static_cast<double>(positionSampleRate)
          : 0.0;
  status.outputInfo.renderPerformance = renderPerformanceSnapshot();
  if (status.outputFormat.sampleRate > 0) {
    status.autoMixOutputSeconds = static_cast<double>(autoMixOutputFrame_.load()) / status.outputFormat.sampleRate;
    status.autoMixNextSourceSeconds = static_cast<double>(autoMixNextSourceFrame_.load()) / status.outputFormat.sampleRate;
  }
  status.requestedConfigRevision = requestedConfigRevision_.load(std::memory_order_acquire);
  status.appliedConfigRevision = appliedConfigRevision_.load(std::memory_order_acquire);
  applyPauseFadeStatus(status);
  return status;
}

void AudioPipeline::publishStatusLocked() {
  PipelineStatus status = buildStatusLocked();
  std::lock_guard lock(statusMutex_);
  lastStatus_ = std::move(status);
}

void AudioPipeline::sampleDecodeHealth(OutputInfo::Diagnostics& diagnostics) const {
  diagnostics.decodeHealthAvailable = false;
  diagnostics.decodeUnavailableReason = "pipeline-lock-busy";
  diagnostics.liveRenderState = static_cast<int>(renderState_.load(std::memory_order_acquire));
  diagnostics.liveRenderedFrames = renderedFrames_.load(std::memory_order_acquire);
  diagnostics.liveRenderCallbackCount = renderCallbackCount_.load(std::memory_order_acquire);
  diagnostics.sourceConsumedFrames = sourceConsumedFrames_.load(std::memory_order_relaxed);
  diagnostics.outputProducedFrames = outputProducedFrames_.load(std::memory_order_relaxed);
  diagnostics.zeroFilledFrames = zeroFilledFrames_.load(std::memory_order_relaxed);
  diagnostics.emptyOutputCount = emptyOutputCount_.load(std::memory_order_relaxed);
  diagnostics.inactiveOutputCount = inactiveOutputCount_.load(std::memory_order_relaxed);
  diagnostics.eofOutputCount = eofOutputCount_.load(std::memory_order_relaxed);
  // Do not make diagnostic reads wait behind a native control operation.
  std::unique_lock lock(mutex_, std::try_to_lock);
  if (!lock.owns_lock()) return;
  const DecodeStream* active = renderActiveStream_.load(std::memory_order_acquire);
  if (preloadStream_) diagnostics.preloadStreamToken = preloadStream_->routingSourceToken.load();
  const DecodeStream* owner = nullptr;
  if (activeStream_.get() == active) owner = activeStream_.get();
  else if (preloadStream_.get() == active) owner = preloadStream_.get();
  if (!owner || owner->mode != DecodeStream::Mode::Pcm) { diagnostics.decodeUnavailableReason = owner ? "dsd" : "no-active-stream"; return; }
  diagnostics.decodeUnavailableReason.clear();
  diagnostics.decodeHealthAvailable = true;
  diagnostics.decodeStreamToken = owner->routingSourceToken.load(std::memory_order_acquire);
  diagnostics.decodeRunning = owner->running.load(std::memory_order_acquire);
  diagnostics.decodeEof = owner->eof.load(std::memory_order_acquire);
  diagnostics.decodeStopRequested = owner->stopRequested.load(std::memory_order_acquire);
  diagnostics.decodeBufferedFrames = owner->buffer.availableFrames();
  diagnostics.decodeProducedFrames = owner->producedFrames.load(std::memory_order_acquire);
  const char* stages[] = {"idle", "reading", "writing", "exited", "reconnecting"};
  diagnostics.decodeStage = stages[std::min<uint32_t>(4, owner->decodeStage.load(std::memory_order_acquire))];
  const uint64_t lastProgress = owner->lastProgressMs.load(std::memory_order_acquire);
  const auto now = std::chrono::steady_clock::now().time_since_epoch();
  const auto nowMs = static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::milliseconds>(now).count());
  diagnostics.decodeLastProgressAgeMs = lastProgress && nowMs >= lastProgress ? nowMs - lastProgress : 0;
}

PipelineStatus AudioPipeline::status() {
  const bool requiresFreshStatus =
      ended_.load() || deviceInvalidated_.load() || renderError_.load() || trackStarted_.load();
  if (requiresFreshStatus) {
    cleanupRetiredDecodeStreams();
  } else {
    tryCleanupRetiredDecodeStreams();
  }

  std::unique_lock lock(mutex_, std::try_to_lock);
  if (!lock.owns_lock()) {
    if (!requiresFreshStatus) return fallbackStatus();
    lock.lock();
  }
  synchronizeRenderPromotionLocked();
  if (ended_.load(std::memory_order_acquire) && state_ == PipelineState::Playing &&
      renderState_.load(std::memory_order_acquire) == PipelineState::Stopped) {
    state_ = PipelineState::Stopped;
  }
  dspStatus_ = activeDspChainLocked().status();
  recomputeDspActiveLocked();
  updatePerfectLocked();
  PipelineStatus status = buildStatusLocked();
  {
    std::lock_guard statusLock(statusMutex_);
    lastStatus_ = status;
  }
  return status;
}

bool AudioPipeline::isDopPathActive() const {
  std::lock_guard lock(mutex_);
  return dopPathActive_;
}

bool AudioPipeline::isNativeDsdPathActive() const {
  std::lock_guard lock(mutex_);
  return nativeDsdPathActive_;
}

/**
 * Whether the current processing state would force a DSD source onto PCM.
 *
 * This is the same predicate the open path uses to decide whether Native DSD or
 * DoP may even be attempted, exposed so the reroute decision can tell a
 * re-negotiation that might succeed from one that provably cannot. Without it,
 * a DSD track sitting in PCM fallback because software volume is below unity was
 * restarted on every single volume change: the reroute reopened the device, the
 * open path re-applied this very check, and playback landed back in PCM.
 */
bool AudioPipeline::processingForcesDsdPcmFallback() const {
  std::lock_guard lock(mutex_);
  return dspConfigProcessingRequiresPcm(
      dspConfig_,
      outputConfig_,
      loadAtomicDouble(requestedVolumeBits_),
      loadAtomicDouble(requestedPlaybackRateBits_),
      graphStateProcessingActive(dspGraphJson_));
}

bool AudioPipeline::needsPcmFallback(std::string* reason) const {
  std::lock_guard lock(mutex_);
  // Volume and DSP are applied before modulation, so they do not invalidate
  // generated DSD. Time stretching is available only on the PCM render path.
  if (pcmToDsdPathActive_) {
    if (std::abs(loadAtomicDouble(requestedPlaybackRateBits_) - 1.0) > kUnityVolumeEpsilon) {
      if (reason) *reason = "playback_rate_not_unity";
      return true;
    }
    if (dopPathActive_ && output_) {
      const auto facts = output_->dopRuntimeFacts();
      if (dopRuntimeFactsRequirePcmFallback(facts)) {
        if (reason) *reason = dopPcmFallbackReason(facts);
        return true;
      }
    }
    if (nativeDsdPathActive_ && output_) {
      const auto facts = output_->nativeDsdRuntimeFacts();
      if (nativeDsdRuntimeFactsRequirePcmFallback(facts)) {
        if (reason) *reason = nativeDsdPcmFallbackReason(facts);
        return true;
      }
    }
    return false;
  }
  const bool processingActive =
      dspStatus_.dspActive || dspStatus_.replayGainActive || dspStatus_.eqActive || dspStatus_.convolverActive ||
      dspStatus_.crossfeedActive || dspStatus_.nativeDspActive || dspStatus_.crossfadeActive ||
      dspConfig_.crossfadeSeconds > 0.0001 ||
      (dspConfig_.headroomEnabled && std::abs(dspConfig_.headroomGainDb) > kTransparentGainEpsilonDb) ||
      dspConfig_.ditherMode != DspDitherMode::Off ||
      std::abs(loadAtomicDouble(requestedVolumeBits_) - 1.0) > kUnityVolumeEpsilon ||
      std::abs(loadAtomicDouble(requestedPlaybackRateBits_) - 1.0) > kUnityVolumeEpsilon ||
      outputConfig_.routingMode != ChannelRoutingMode::Auto;

  if (nativeDsdPathActive_ && stream_.isDsd && stream_.dsdMode == DsdMode::Native) {
    if (output_) {
      const NativeDsdRuntimeFacts facts = output_->nativeDsdRuntimeFacts();
      if (facts.state != NativeDsdRuntimeFactState::Proven) {
        if (reason) {
          *reason = facts.reason.empty() ? "ASIO Native DSD could not prove raw DSD output" : facts.reason;
        }
        return true;
      }
    }
    if (!processingActive) return false;
    if (reason) *reason = "DSD processing active; falling back to PCM";
    return true;
  }

  if (typedPassthroughActive_) {
    if (!processingActive) return false;
    if (reason) *reason = "PCM processing active; falling back to Float32";
    return true;
  }

  if (!dopPathActive_ || !stream_.isDsd || stream_.dsdMode != DsdMode::Dop) return false;
  if (output_) {
    const DopRuntimeFacts dopFacts = output_->dopRuntimeFacts();
    if (dopFacts.state == DopRuntimeFactState::Mismatch) {
      if (reason) *reason = "DoP carrier mismatch";
      return true;
    }
    if (dopFacts.state == DopRuntimeFactState::Candidate || dopFacts.state == DopRuntimeFactState::Unproven ||
        dopFacts.state == DopRuntimeFactState::Unsupported) {
      if (reason) *reason = dopPcmFallbackReason(dopFacts);
      return true;
    }
  }
  if (!processingActive) return false;
  if (reason) *reason = "DSD processing active; falling back to PCM";
  return true;
}

void AudioPipeline::setRerouteInProgress(bool active, const std::string& reason) {
  std::lock_guard lock(mutex_);
  rerouteInProgress_ = active;
  if (active && !reason.empty()) {
    dsdFallbackReason_ = reason;
    outputInfo_.perfectReason = reason;
    perfectReason_ = reason;
  }
}

bool AudioPipeline::consumeEnded() {
  return ended_.exchange(false);
}

bool AudioPipeline::consumeDeviceInvalidated(std::string* message) {
  if (!deviceInvalidated_.exchange(false)) return false;
  std::lock_guard lock(mutex_);
  if (message) *message = outputEventMessage_.empty() ? "输出设备已失效" : outputEventMessage_;
  outputEventMessage_.clear();
  return true;
}

bool AudioPipeline::consumeRenderError(std::string* message) {
  if (!renderError_.exchange(false)) return false;
  std::lock_guard lock(mutex_);
  if (message) *message = outputEventMessage_.empty() ? "音频渲染失败" : outputEventMessage_;
  outputEventMessage_.clear();
  return true;
}

bool AudioPipeline::consumeDecodeError(std::string* message) {
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  // A failed preload must not stop the current healthy track. After promotion,
  // drain its valid buffered tail before reporting the failure exactly once.
  if (!activeStream_ || !activeStream_->readFailed.load(std::memory_order_acquire) ||
      activeStream_->buffer.availableFrames() != 0 ||
      activeStream_->failureReported.exchange(true, std::memory_order_acq_rel)) return false;
  std::lock_guard errorLock(activeStream_->readErrorMutex);
  if (message) *message = activeStream_->readError;
  return true;
}

bool AudioPipeline::consumeTrackStarted(QueueItem* item) {
  if (!trackStarted_.exchange(false)) return false;
  std::lock_guard lock(mutex_);
  synchronizeRenderPromotionLocked();
  if (item) *item = currentItem_;
  return true;
}

size_t AudioPipeline::getSpectrumData(float* buffer, size_t pointCount) const {
  double sampleRate = 0.0;
  {
    std::lock_guard lock(mutex_);
    sampleRate = positionSampleRateForStream(stream_, outputFormat_);
  }
  const double phase =
      sampleRate > 0.0 ? static_cast<double>(renderedFrames_.load()) / sampleRate : 0.0;
  return spectrum_.read(buffer, pointCount, phase);
}

void AudioPipeline::setVisualizationDemand(bool enabled) {
  std::lock_guard lock(mutex_);
  visualizationDemand_ = enabled;
  outputMeter_.setEnabled(enabled);
  spectrum_.setEnabled(dspConfig_.fftEnabled && visualizationDemand_);
}

std::string AudioPipeline::getVisualizationDataJson(
    size_t spectrumPoints,
    size_t waveformPoints,
    size_t spectrogramFrames,
    size_t oscilloscopePoints,
    size_t visualizerBarCount,
    bool visualizerBandPeaks) const {
  return spectrum_.readVisualizationJson(spectrumPoints, waveformPoints, spectrogramFrames, oscilloscopePoints,
                                       visualizerBarCount, visualizerBandPeaks);
}

bool AudioPipeline::configureActiveStreamLocked(
    const std::shared_ptr<DecodeStream>& stream,
    const QueueItem& item,
    double startTimeSeconds,
    std::string* error) {
  if (!stream) return false;
  if (!stream->openSource(item, error)) return false;
  if (stream->sourceStampKnown && (bridgeGroupOwned_.load(std::memory_order_acquire) || requestedAutoMixMode_.load(std::memory_order_acquire) != TA_AM_OFF))
    stream->precisePcmSeek = true;
  if (!stream->configure(decodeFormat_, startTimeSeconds, error)) return false;
  return true;
}

void AudioPipeline::recomputeDspActiveLocked() {
  recomputeDspActiveLocked(loadAtomicDouble(requestedVolumeBits_));
}

void AudioPipeline::recomputeDspActiveLocked(double requestedVolume) {
  dspActive_ = dspStatus_.dspActive || std::abs(requestedVolume - 1.0) > 0.0001 ||
               std::abs(loadAtomicDouble(requestedPlaybackRateBits_) - 1.0) > 0.0001;
}

bool AudioPipeline::updatePerfectLocked() {
  const OutputInfo backendInfo = output_ ? output_->outputInfo() : outputInfo_;
  const DopRuntimeFacts dopFacts = output_ ? output_->dopRuntimeFacts() : DopRuntimeFacts{};
  const NativeDsdRuntimeFacts backendNativeDsdFacts =
      output_ ? output_->nativeDsdRuntimeFacts() : unsupportedNativeDsdRuntimeFacts("No output backend is active");
  const NativeDsdRuntimeFacts nativeDsdFacts =
      stream_.isDsd && stream_.dsdMode != DsdMode::Native && nativeDsdFallbackFacts_.has_value()
          ? *nativeDsdFallbackFacts_
          : backendNativeDsdFacts;
  AudioFormat semanticOutputFormat = actualOutputFormat(outputFormat_, backendInfo);
  const bool backendResampled = backendInfo.resampled;
  const std::string backendPerfectReason =
      stream_.isDsd && stream_.dsdMode == DsdMode::Pcm && !dsdFallbackReason_.empty()
          ? dsdFallbackReason_
          : backendInfo.perfectReason;
  PerfectEvaluation evaluation;
  evaluation.sourceFormat = stream_.sourceFormat;
  evaluation.decodedFormat = stream_.decodedFormat;
  evaluation.outputFormat = semanticOutputFormat;
  evaluation.sourceLossless = stream_.sourceLossless;
  evaluation.sourceDsd = stream_.isDsd && !pcmToDsdPathActive_;
  if (evaluation.sourceDsd) {
    evaluation.dsdMode = stream_.dsdMode;
    evaluation.dsdRate = stream_.dsdRate;
    if (stream_.dsdMode == DsdMode::Dop) {
      evaluation.dopCarrierFormat = stream_.decodedFormat;
      evaluation.dopCarrierMatched = pcmFormatsSemanticallyMatch(stream_.decodedFormat, semanticOutputFormat);
      if (dopFacts.state == DopRuntimeFactState::Mismatch && hasConcreteAudioFormat(dopFacts.actualFormat)) {
        evaluation.dopCarrierFormat = dopFacts.actualFormat;
        evaluation.dopCarrierMatched = pcmFormatsSemanticallyMatch(dopFacts.actualFormat, semanticOutputFormat);
      }
      evaluation.dopPassthroughProven =
          dopFacts.state == DopRuntimeFactState::Proven && evaluation.dopCarrierMatched && !backendResampled;
    } else if (stream_.dsdMode == DsdMode::Native) {
      evaluation.nativeDsdRequested = true;
      evaluation.nativeDsdPassthroughProven = nativeDsdFacts.state == NativeDsdRuntimeFactState::Proven;
      if (nativeDsdFacts.state == NativeDsdRuntimeFactState::Proven && nativeDsdFacts.actualDsdRate > 0) {
        semanticOutputFormat.sampleRate = nativeDsdFacts.actualDsdRate;
        evaluation.outputFormat = semanticOutputFormat;
      }
    }
  }
  evaluation.supportsOutputPerfect = backendInfo.supportsOutputPerfect;
  evaluation.backendResampled = backendResampled;
  evaluation.backendPerfectReasonCode = backendInfo.perfectReasonCode;
  evaluation.backendPerfectReason = backendPerfectReason;
  evaluation.volume = loadAtomicDouble(requestedVolumeBits_);
  evaluation.playbackRate = loadAtomicDouble(requestedPlaybackRateBits_);
  evaluation.replayGainActive = dspStatus_.replayGainActive;
  evaluation.loudnormActive = dspStatus_.loudnormActive;
  evaluation.eqActive = dspStatus_.eqActive;
  evaluation.convolverActive = dspStatus_.convolverActive;
  evaluation.crossfeedActive = dspStatus_.crossfeedActive;
  evaluation.nativeDspActive = dspStatus_.nativeDspActive;
  evaluation.crossfadeActive = (dspStatus_.crossfadeActive || dspConfig_.crossfadeSeconds > 0.0001);
  evaluation.routingMode = outputConfig_.routingMode;
  evaluation.pcmPassthrough =
      !stream_.isDsd && typedPassthroughActive_ &&
      pcmFormatsExactMatch(evaluation.decodedFormat, evaluation.outputFormat) && !backendResampled;
  const PerfectResult result = evaluatePerfect(evaluation);
  dspActive_ = result.processingActive;
  outputPerfect_ = result.outputPerfect;
  outputInfo_.sourceExact = result.sourceExact;
  outputInfo_.resampled = result.resampled;
  outputInfo_.outputPerfect = outputPerfect_;
  outputInfo_.pcmPassthrough = result.pcmPassthrough;
  outputInfo_.isDsd = stream_.isDsd;
  outputInfo_.dsdMode = stream_.isDsd ? dsdModeToString(stream_.dsdMode) : dsdModeToString(DsdMode::Pcm);
  outputInfo_.dsdRate = stream_.isDsd ? stream_.dsdRate : 0;
  outputInfo_.dsdRatePolicy = dsdRatePolicyName(dspConfig_.dsdRatePolicy);
  outputInfo_.actualDsdRate =
      stream_.isDsd && stream_.dsdMode != DsdMode::Pcm && activeStream_
          ? activeStream_->actualDsdRate()
          : 0;
  const bool dsdDownrated = outputInfo_.actualDsdRate > 0 && outputInfo_.dsdRate > 0 &&
                            outputInfo_.actualDsdRate < outputInfo_.dsdRate;
  const bool dsdPcmFallback = stream_.isDsd && stream_.dsdMode == DsdMode::Pcm;
  outputInfo_.dsdConversion = dsdDownrated ? "downrate" : (dsdPcmFallback ? "pcm-fallback" : "exact");
  outputInfo_.dsdConversionReason =
      dsdDownrated ? "dsd_downrated" : (dsdPcmFallback ? result.perfectReasonCode : "");
  applyNativeDsdRuntimeFacts(&outputInfo_, nativeDsdFacts);
  outputInfo_.channelRoutingMode = channelRoutingModeToString(outputConfig_.routingMode);
  outputInfo_.perfectReasonCode = result.perfectReasonCode;
  outputInfo_.perfectReason = result.perfectReason;
  if (pcmToDsdPathActive_) {
    outputInfo_.sourceExact = false;
    outputInfo_.resampled = true;
    outputPerfect_ = outputInfo_.outputPerfect = false;
    outputInfo_.dsdConversion = "pcm-to-dsd";
    outputInfo_.perfectReasonCode = "pcm_to_dsd";
    outputInfo_.perfectReason = "PCM → DSD" + std::to_string(stream_.dsdRate) + " (SDM)";
  } else if (!pcmToDsdFallbackReason_.empty()) {
    outputInfo_.dsdConversion = "pcm-fallback";
    outputInfo_.dsdConversionReason = pcmToDsdFallbackReason_;
  } else if (dsdDownrated) {
    outputInfo_.sourceExact = false;
    outputInfo_.resampled = true;
    outputInfo_.outputPerfect = false;
    outputInfo_.dsdConversion = "downrate";
    outputInfo_.dsdConversionReason = "dsd_downrated";
    outputInfo_.perfectReasonCode = "dsd_downrated";
    outputInfo_.perfectReason = "DSD source was downrated in the one-bit domain";
    outputPerfect_ = false;
  }
  perfectReason_ = outputInfo_.perfectReason;
  if (autoMixProcessing_.load(std::memory_order_acquire)) {
    outputPerfect_ = outputInfo_.outputPerfect = false;
    outputInfo_.sourceExact = false;
    outputInfo_.perfectReasonCode = "automix_processing";
    perfectReason_ = outputInfo_.perfectReason = "Twilight AutoMix PCM processing";
  }
  return outputPerfect_;
}

DspChain& AudioPipeline::activeDspChainLocked() {
  return activeUsesPreloadDspChain_ ? *preloadDspChain_ : *dspChain_;
}

const DspChain& AudioPipeline::activeDspChainLocked() const {
  return activeUsesPreloadDspChain_ ? *preloadDspChain_ : *dspChain_;
}

DspChain& AudioPipeline::spareDspChainLocked() {
  return activeUsesPreloadDspChain_ ? *dspChain_ : *preloadDspChain_;
}

void AudioPipeline::reclaimRetiredRenderDspGraphsLocked() const {
  const uint64_t appliedEpoch = appliedRenderDspEpoch_.load(std::memory_order_acquire);
  DspChain* const active = renderActiveDspGraph_.load(std::memory_order_acquire);
  DspChain* const preload = renderPreloadDspGraph_.load(std::memory_order_acquire);

  for (const RenderDspGraphGeneration& generation : renderDspGraphs_) {
    if (generation.epoch > appliedEpoch || !generation.updatesGraphStatus ||
        generation.epoch < appliedDspGraphStatusEpoch_) {
      continue;
    }
    appliedDspGraphStatusEpoch_ = generation.epoch;
    appliedDspGraphStatusJson_ = generation.graphStatusJson;
  }

  renderDspGraphs_.erase(
      std::remove_if(
          renderDspGraphs_.begin(),
          renderDspGraphs_.end(),
          [appliedEpoch, active, preload](const RenderDspGraphGeneration& generation) {
            if (generation.epoch > appliedEpoch) return false;
            return generation.active.get() != active && generation.active.get() != preload &&
                   generation.preload.get() != active && generation.preload.get() != preload;
          }),
      renderDspGraphs_.end());
}

std::string AudioPipeline::appliedDspGraphStatusJsonLocked() const {
  reclaimRetiredRenderDspGraphsLocked();
  std::string json = appliedDspGraphStatusJson_;
  const auto start = json_utils::topLevelFieldValueStart(json, "outputStage");
  if (!start || *start >= json.size() || json[*start] != '{') return json;
  const uint32_t observation = activeStream_
      ? activeStream_->resamplerObservation.load(std::memory_order_acquire) : 0;
  const auto engine = static_cast<FFmpegDecoder::ResamplerEngine>(observation & 0xf);
  const auto quality = static_cast<FFmpegDecoder::ResamplerQuality>((observation >> 4) & 0xf);
  const char* engineName = engine == FFmpegDecoder::ResamplerEngine::None ? "none" :
      engine == FFmpegDecoder::ResamplerEngine::Swr ? "swr" :
      engine == FFmpegDecoder::ResamplerEngine::Soxr ? "soxr" : "unknown";
  const char* qualityName = quality == FFmpegDecoder::ResamplerQuality::SoxrVhq ? "soxrVhq" :
      quality == FFmpegDecoder::ResamplerQuality::SoxrHq ? "soxrHq" :
      quality == FFmpegDecoder::ResamplerQuality::Ultra ? "ultra" :
      quality == FFmpegDecoder::ResamplerQuality::High ? "high" : "native";
  const bool known = engine != FFmpegDecoder::ResamplerEngine::Unknown;
  const bool resampled = engine == FFmpegDecoder::ResamplerEngine::Swr || engine == FFmpegDecoder::ResamplerEngine::Soxr;
  const auto phase = static_cast<FFmpegDecoder::ResamplerPhase>((observation >> 12) & 0xf);
  const char* phaseName = phase == FFmpegDecoder::ResamplerPhase::Minimum ? "minimum" :
      phase == FFmpegDecoder::ResamplerPhase::MinimumSmooth ? "minimum-smooth" :
      phase == FFmpegDecoder::ResamplerPhase::LinearSmooth ? "linear-smooth" : "linear";
  json.insert(*start + 1, std::string("\"effectiveResampler\":\"") + engineName +
      "\",\"effectiveResamplerQuality\":" + (known ? std::string("\"") + qualityName + "\"" : "null") +
      ",\"effectiveResamplerPhase\":" + (resampled ? std::string("\"") + phaseName + "\"" : "null") +
      ",\"effectiveResamplerPhaseFallback\":" + ((resampled && (observation & 0x200u)) ? "true" : "false") +
      ",\"effectiveResamplerFallback\":" + ((observation & 0x100u) ? "true" : "false") +
      ",\"resampled\":" + (!known ? "null" : engine == FFmpegDecoder::ResamplerEngine::None ? "false" : "true") + ",");
  return json;
}

std::unique_ptr<DspChain> AudioPipeline::makeDspGraphCandidateLocked(
    const DspConfig& config,
    const std::string& graphJson,
    const DspTrackContext& context,
    std::string* error) {
  auto graph = std::make_unique<DspChain>();
  // Render graphs are built from the config rather than copied, so the convolver they get
  // is a different object from the one convolverInfo() reads. Hand it the control chain's
  // realtime telemetry, otherwise a bypass raised on the audio thread is invisible.
  if (dspChain_) graph->setConvolverRealtimeState(dspChain_->convolverRealtimeState());
  graph->configure(config);
  if (decodeFormat_.sampleRate > 0 && decodeFormat_.channelCount > 0) {
    graph->prepare(decodeFormat_);
  }
  graph->setTrackContext(context);
  if (!graphJson.empty() && !graph->configureGraphJson(graphJson, error)) return nullptr;
  graph->setNativeDspPluginChain(nativeDspPluginChainJson_);
  const DspConfig preparedConfig = graph->config();
  // Graph compilation already loads its convolver node. The explicit load is
  // needed only for legacy config-only callers.
  if (graphJson.empty() && !preparedConfig.impulseResponsePath.empty()) {
    if (!graph->loadImpulseResponse(preparedConfig.impulseResponsePath, error)) return nullptr;
  }
  return graph;
}

std::unique_ptr<DspChain> AudioPipeline::makeRenderDspGraphLocked(
    const DspTrackContext& context,
    std::string* error) {
  return makeDspGraphCandidateLocked(dspConfig_, dspGraphJson_, context, error);
}

void AudioPipeline::commitPreparedRenderDspGraphsLocked(
    uint64_t revision,
    std::unique_ptr<DspChain> activeGraph,
    std::unique_ptr<DspChain> preloadGraph,
    std::string graphStatusJson) noexcept {
  if (!activeGraph || !preloadGraph) {
    appliedDspGraphStatusJson_ = std::move(graphStatusJson);
    appliedDspGraphStatusEpoch_ = appliedRenderDspEpoch_.load(std::memory_order_acquire);
    if (revision > 0) {
      uint64_t appliedRevision = appliedConfigRevision_.load(std::memory_order_relaxed);
      while (revision > appliedRevision &&
             !appliedConfigRevision_.compare_exchange_weak(
                 appliedRevision,
                 revision,
                 std::memory_order_release,
                 std::memory_order_relaxed)) {
      }
    }
    return;
  }

  DspChain* const activeGraphPtr = activeGraph.get();
  DspChain* const preloadGraphPtr = preloadGraph.get();
  const uint64_t dspEpoch = requestedRenderDspEpoch_.fetch_add(1, std::memory_order_acq_rel) + 1;
  renderDspGraphs_.push_back(RenderDspGraphGeneration{
      dspEpoch,
      revision,
      true,
      std::move(activeGraph),
      std::move(preloadGraph),
      std::move(graphStatusJson)});

  ControlCommand command;
  command.type = ControlCommandType::DspGraph;
  command.revision = revision;
  command.dspEpoch = dspEpoch;
  command.activeDspGraph = activeGraphPtr;
  command.preloadDspGraph = preloadGraphPtr;
  command.gaplessEnabled = gaplessEnabled_;
  command.crossfadeSeconds = dspConfig_.crossfadeSeconds;
  publishedActiveDspGraph_ = activeGraphPtr;
  publishedPreloadDspGraph_ = preloadGraphPtr;
  if (renderState_.load(std::memory_order_acquire) == PipelineState::Stopped) {
    renderActiveDspGraph_.store(activeGraphPtr, std::memory_order_release);
    renderPreloadDspGraph_.store(preloadGraphPtr, std::memory_order_release);
    renderGaplessEnabled_.store(gaplessEnabled_, std::memory_order_release);
    storeAtomicDouble(renderCrossfadeSecondsBits_, dspConfig_.crossfadeSeconds, std::memory_order_release);
    appliedRenderDspEpoch_.store(dspEpoch, std::memory_order_release);
    if (revision > 0) {
      uint64_t appliedRevision = appliedConfigRevision_.load(std::memory_order_relaxed);
      while (revision > appliedRevision &&
             !appliedConfigRevision_.compare_exchange_weak(
                 appliedRevision,
                 revision,
                 std::memory_order_release,
                 std::memory_order_relaxed)) {
      }
    }
    reclaimRetiredRenderDspGraphsLocked();
  } else {
    enqueueControlCommand(command);
  }
}

bool AudioPipeline::publishPreparedRenderDspGraphsLocked(uint64_t revision, std::string* error) {
  if (!activeStream_ || decodeFormat_.sampleRate <= 0 || decodeFormat_.channelCount <= 0) {
    commitPreparedRenderDspGraphsLocked(
        revision,
        nullptr,
        nullptr,
        activeDspChainLocked().graphStatusJson());
    return true;
  }

  reclaimRetiredRenderDspGraphsLocked();
  if (renderDspGraphs_.size() >= kMaxRenderDspGraphGenerations) {
    if (error) *error = "Realtime DSP graph generations are waiting for render-thread ACK";
    return false;
  }

  auto activeGraph = makeRenderDspGraphLocked(DspTrackContext{stream_, currentItem_}, error);
  if (!activeGraph) return false;
  const DspTrackContext preloadContext =
      preloadStream_ ? DspTrackContext{preloadStream_->stream, preloadStream_->item}
                     : DspTrackContext{stream_, currentItem_};
  auto preloadGraph = makeRenderDspGraphLocked(preloadContext, error);
  if (!preloadGraph) return false;
  std::string graphStatusJson = activeGraph->graphStatusJson();
  commitPreparedRenderDspGraphsLocked(
      revision,
      std::move(activeGraph),
      std::move(preloadGraph),
      std::move(graphStatusJson));
  return true;
}

bool AudioPipeline::publishPreparedRenderPreloadDspGraphLocked(std::string* error) {
  if (!activeStream_ || !preloadStream_ || decodeFormat_.sampleRate <= 0 ||
      decodeFormat_.channelCount <= 0) {
    return true;
  }
  reclaimRetiredRenderDspGraphsLocked();
  if (renderDspGraphs_.size() >= kMaxRenderDspGraphGenerations) {
    if (error) *error = "Realtime DSP graph generations are waiting for render-thread ACK";
    return false;
  }

  auto preloadGraph = makeRenderDspGraphLocked(
      DspTrackContext{preloadStream_->stream, preloadStream_->item},
      error);
  if (!preloadGraph) return false;

  DspChain* const activeGraphPtr = publishedActiveDspGraph_;
  DspChain* const preloadGraphPtr = preloadGraph.get();
  const uint64_t dspEpoch = requestedRenderDspEpoch_.fetch_add(1, std::memory_order_acq_rel) + 1;
  renderDspGraphs_.push_back(RenderDspGraphGeneration{
      dspEpoch,
      0,
      false,
      nullptr,
      std::move(preloadGraph),
      appliedDspGraphStatusJson_});
  publishedPreloadDspGraph_ = preloadGraphPtr;

  ControlCommand command;
  command.type = ControlCommandType::DspGraph;
  command.dspEpoch = dspEpoch;
  command.activeDspGraph = activeGraphPtr;
  command.preloadDspGraph = preloadGraphPtr;
  command.gaplessEnabled = gaplessEnabled_;
  command.crossfadeSeconds = dspConfig_.crossfadeSeconds;
  if (renderState_.load(std::memory_order_acquire) == PipelineState::Stopped) {
    renderPreloadDspGraph_.store(preloadGraphPtr, std::memory_order_release);
    appliedRenderDspEpoch_.store(dspEpoch, std::memory_order_release);
    reclaimRetiredRenderDspGraphsLocked();
  } else {
    enqueueControlCommand(command);
  }
  return true;
}

void AudioPipeline::publishRenderDspPointerTransitionLocked(
    DspChain* active,
    DspChain* preload) {
  const uint64_t dspEpoch = requestedRenderDspEpoch_.fetch_add(1, std::memory_order_acq_rel) + 1;
  ControlCommand command;
  command.type = ControlCommandType::DspGraph;
  command.dspEpoch = dspEpoch;
  command.activeDspGraph = active;
  command.preloadDspGraph = preload;
  command.gaplessEnabled = gaplessEnabled_;
  command.crossfadeSeconds = dspConfig_.crossfadeSeconds;
  publishedActiveDspGraph_ = active;
  publishedPreloadDspGraph_ = preload;
  if (renderState_.load(std::memory_order_acquire) == PipelineState::Stopped) {
    renderActiveDspGraph_.store(active, std::memory_order_release);
    renderPreloadDspGraph_.store(preload, std::memory_order_release);
    appliedRenderDspEpoch_.store(dspEpoch, std::memory_order_release);
    reclaimRetiredRenderDspGraphsLocked();
  } else {
    enqueueControlCommand(command);
  }
}

void AudioPipeline::synchronizeRenderPromotionLocked() {
  if (!renderPromotionPending_.exchange(false, std::memory_order_acq_rel)) return;

  DecodeStream* const promoted = renderActiveStream_.load(std::memory_order_acquire);
  if (!promoted) return;
  AutoMixGeneration* mixOwner = autoMix_ && autoMix_->continuation.get() == promoted ? autoMix_.get() : nullptr;
  for (auto& g : retiredAutoMix_)
    if (g->continuation.get() == promoted) mixOwner = g.get();
  if (!mixOwner && (!preloadStream_ || preloadStream_.get() != promoted)) return;

  clearLoopRange();

  std::shared_ptr<DecodeStream> previous = std::move(activeStream_);
  if (mixOwner) {
    activeStream_ = mixOwner->continuation;
    auto fallback = std::move(preloadStream_);
    retireDecodeStreamLocked(std::move(fallback));
  } else activeStream_ = std::move(preloadStream_);
  stream_ = activeStream_->stream;
  currentItem_ = activeStream_->item;
  DiagnosticLog::instance().append(DiagLevel::Info, "stream.promoted", "render promotion",
      "{\"streamToken\":" + std::to_string(activeStream_->routingSourceToken.load()) +
      ",\"previousStreamToken\":" + std::to_string(previous ? previous->routingSourceToken.load() : 0) + "}");
  activeUsesPreloadDspChain_ = renderActiveUsesPreloadDspChain_.load(std::memory_order_acquire);
  publishedActiveDspGraph_ = renderActiveDspGraph_.load(std::memory_order_acquire);
  publishedPreloadDspGraph_ = renderPreloadDspGraph_.load(std::memory_order_acquire);
  dspStatus_ = activeDspChainLocked().status();
  preloadDspStatus_ = {};
  recomputeDspActiveLocked();
  crossfadeMixActive_ = false;
  crossfadeFramesProcessed_ = 0;
  crossfadeTotalFrames_ = 0;
  updatePerfectLocked();
  // The callback has already published the new raw pointer before raising the
  // promotion flag, so releasing the former owner on this control path cannot
  // destroy a stream that is still being rendered.
  retireDecodeStreamLocked(std::move(previous));
  if (mixOwner && autoMix_.get() == mixOwner) cancelAutoMixLocked("transition_completed");
}

void AudioPipeline::prepareRenderScratchLocked(size_t maxFrames) {
  const size_t frames = std::max<size_t>(1, maxFrames);
  const size_t outputChannels = static_cast<size_t>(std::max(1, outputFormat_.channelCount));
  const size_t decodeChannels = static_cast<size_t>(std::max(1, decodeFormat_.channelCount));
  const size_t outputSamples = frames * outputChannels;
  const size_t decodeSamples = frames * decodeChannels;

  routingScratch_.resize(decodeSamples);
  preloadRoutingScratch_.resize(decodeSamples);
  preloadMixScratch_.resize(outputSamples);
  typedVisualizationScratch_.resize(outputSamples);

  // WSOLA grain buffers (prepared for current output format on the control path).
  const int sampleRate = std::max(1, pcmToDsdPathActive_ ? decodeFormat_.sampleRate : outputFormat_.sampleRate);
  rateWsola_.prepare(static_cast<int>(outputChannels), sampleRate, frames);
  rateWsolaReady_ = true;
  resetRateResampler();
}

void AudioPipeline::renderPcmToDsd(PcmBlock& output, DecodeStream& active) {
  const bool native = isDsdSampleFormat(output.format.sampleFormat);
  const size_t frameBytes = audioFormatBytesPerFrame(output.format);
  const int channels = pcmToDsdModulator_.channelCount();
  if (!frameBytes || output.frames > output.byteSize / frameBytes) {
    std::memset(output.data, 0, output.byteSize);
    renderError_.store(true, std::memory_order_release);
    return;
  }
  if (output.format.channelCount != channels || output.format.sampleFormat != renderOutputFormat_.sampleFormat ||
      output.format.sampleRate != renderOutputFormat_.sampleRate) {
    fillDsdTransportIdle(output, &renderDopMarkerIndex_);
    renderError_.store(true, std::memory_order_release);
    return;
  }

  const size_t bytesPerWireFrame = native ? 1 : 2;
  const size_t bytesPerPcmFrame = pcmToDsdModulator_.outputBytesPerChannel(1);
  const int inputChannels = renderDecodeFormat_.channelCount;
  const size_t capacity = std::min(pcmToDsdFloatScratch_.size() / channels, routingScratch_.size() / inputChannels);
  const auto routing = static_cast<ChannelRoutingMode>(renderRoutingMode_.load(std::memory_order_acquire));
  const bool route = inputChannels != channels || routing != ChannelRoutingMode::Auto;
  float* pcm = pcmToDsdFloatScratch_.data();
  float* decoded = route ? routingScratch_.data() : pcm;
  DspChain* dsp = renderActiveDspGraph_.load(std::memory_order_acquire);
  const double volume = loadAtomicDouble(appliedVolumeBits_, std::memory_order_acquire);

  // A callback need not end on a PCM sample boundary. Generate just enough
  // whole PCM frames, retaining the unused bytes at the head of each plane.
  size_t sent = 0;
  while (sent < output.frames) {
    const size_t remaining = (output.frames - sent) * bytesPerWireFrame;
    const size_t needed = remaining - std::min(remaining, pcmToDsdPendingBytes_);
    const size_t want = std::min(capacity, (needed + bytesPerPcmFrame - 1) / bytesPerPcmFrame);
    const size_t read = want ? active.readFloat(decoded, want) : 0;
    if (read) {
      const size_t clips = dsp ? dsp->processAndCountClips(decoded, read) : 0;
      auditionTransition_.process(decoded, read, inputChannels, renderDecodeFormat_.sampleRate,
          dsp, dsp && dsp->auditionTransition());
      if (route) {
        channelRouter_.beginSource(active.routingSourceToken.load(std::memory_order_acquire));
        channelRouter_.route(decoded, pcm, read, inputChannels, channels, routing);
      }
      if (std::abs(volume - 1.0) > kUnityVolumeEpsilon) {
        for (size_t i = 0; i < read * channels; ++i) pcm[i] = static_cast<float>(pcm[i] * volume);
      }
      pauseFade_.process(pcm, read, channels);
      outputMeter_.capture(pcm, read, channels, clips);
      spectrum_.capture(pcm, read, channels);

      std::array<uint8_t*, PcmToDsdModulator::kMaxChannels> dest;
      for (int ch = 0; ch < channels; ++ch) dest[ch] = pcmToDsdChannelPtrs_[ch] + pcmToDsdPendingBytes_;
      const size_t written = pcmToDsdModulator_.process(
          pcm, read, dest.data(), pcmToDsdModulator_.outputBytesPerChannel(read));
      if (!written) break;
      pcmToDsdPendingBytes_ += written;
    } else if (want && !native && pcmToDsdPendingBytes_ == 1 && active.drained()) {
      // At 8x oversampling an odd final PCM frame supplies half a DoP word.
      for (auto* plane : pcmToDsdChannelPtrs_) plane[1] = 0x96;
      ++pcmToDsdPendingBytes_;
    }

    const size_t copied = render::packGeneratedDsd(
        pcmToDsdChannelPtrs_.data(), pcmToDsdPendingBytes_, channels, pcmToDsdModulator_.bitOrder(),
        output.format.sampleFormat, output.data + sent * frameBytes, output.byteSize - sent * frameBytes,
        output.frames - sent, renderDopMarkerIndex_ + sent);
    if (!copied && !read) break;
    sent += copied;
    const size_t consumed = copied * bytesPerWireFrame;
    pcmToDsdPendingBytes_ -= consumed;
    if (pcmToDsdPendingBytes_ && consumed) {
      for (auto* plane : pcmToDsdChannelPtrs_) std::memmove(plane, plane + consumed, pcmToDsdPendingBytes_);
    }
  }
  // Position counts emitted bits for Native, carrier frames for DoP. Neither
  // the look-ahead above nor transport idle advances the playback clock.
  renderedFrames_ += dsdRenderedFrameUnits(sent, output.format);
  if (native) fillNativeDsdIdle(output, sent);
  else finalizeDopCarrier(output, sent, &renderDopMarkerIndex_);
  if (!sent) {
    if (active.drained() && !pcmToDsdPendingBytes_) {
      ended_ = true;
      renderState_.store(pauseAtTrackEnd_.load(std::memory_order_acquire) ? PipelineState::Paused : PipelineState::Stopped,
                         std::memory_order_release);
    }
    spectrum_.tryResetCapture();
  }
}

size_t AudioPipeline::renderTyped(PcmBlock& output) {
  if (!output.data || output.frames == 0) return 0;
  QueueTransitionRead queueTransition(queueRebindExclusive_, queueTransitionReaders_);
  enableDenormalFlushToZero();
  const auto renderStarted = std::chrono::steady_clock::now();
  const auto recordPerformance = [this, &output, renderStarted]() noexcept {
    const auto elapsed = std::chrono::steady_clock::now() - renderStarted;
    recordRenderPerformance(
        output.frames,
        output.format.sampleRate,
        static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::nanoseconds>(elapsed).count()));
  };
  applyPendingControlCommands();
  if (renderDopMarkerResetRequested_.exchange(false, std::memory_order_acq_rel)) {
    renderDopMarkerIndex_ = 0;
    if (renderPcmToDsdPathActive_.load(std::memory_order_acquire)) {
      pcmToDsdPendingBytes_ = 0;
      pcmToDsdModulator_.reset();
    }
  }

  // Sampled before the stream pointers below; published back as the ACK by
  // recordRenderPerformance on every exit path. Any stream retired under a
  // higher epoch may still be referenced by this callback and must outlive it.
  renderObservedStreamEpoch_ = retiredStreamEpoch_.load(std::memory_order_acquire);
  const PipelineState state = renderState_.load();
  DecodeStream* active = renderActiveStream_.load(std::memory_order_acquire);
  const AudioFormat outputFormat = renderOutputFormat_;
  const bool typedPassthroughActive = renderTypedPassthroughActive_.load(std::memory_order_acquire);
  const bool nativeDsdPathActive = renderNativeDsdPathActive_.load(std::memory_order_acquire);
  const bool pcmToDsdPathActive = renderPcmToDsdPathActive_.load(std::memory_order_acquire);
  const bool dopPathActive = renderDopPathActive_.load(std::memory_order_acquire);
  // The only authoritative signal that this stream is a DSD transport. Plain
  // hi-rate 24-bit PCM is wire-identical to a DoP carrier, so the format alone
  // cannot decide: marker/idle writes into plain PCM destroy its top byte.
  const bool dsdTransportActive = dopPathActive || nativeDsdPathActive || pcmToDsdPathActive;

  if (dsdMuteGuard_.muteNext(output.frames)) {
    if (dsdTransportActive) {
      fillDsdTransportIdle(output, &renderDopMarkerIndex_);
    } else if (output.byteSize > 0) {
      std::memset(output.data, 0, output.byteSize);
    }
    if (dsdMuteGuard_.state() == DsdMuteState::Fallback) {
      renderError_.store(true, std::memory_order_release);
      renderState_.store(PipelineState::Stopped, std::memory_order_release);
    }
    spectrum_.tryResetCapture();
    recordPerformance();
    return output.frames;
  }

  if (state != PipelineState::Playing || !active) {
    if (typedPassthroughActive && output.byteSize > 0) {
      if (isDopCarrierFormat(output.format)) {
        if (dsdTransportActive) {
          finalizeDopCarrier(output, 0, &renderDopMarkerIndex_);
        } else {
          std::memset(output.data, 0, output.byteSize);
        }
      } else if (isDsdSampleFormat(output.format.sampleFormat)) {
        fillNativeDsdIdle(output, 0);
      } else {
        std::memset(output.data, 0, output.byteSize);
      }
    }
    spectrum_.tryResetCapture();
    recordPerformance();
    return typedPassthroughActive ? output.frames : 0;
  }

  if (pcmToDsdPathActive) {
    renderPcmToDsd(output, *active);
    recordPerformance();
    return output.frames;
  }

  const bool outputMatches =
      isDsdSampleFormat(output.format.sampleFormat) || isDsdSampleFormat(outputFormat.sampleFormat)
          ? dsdFormatsExactMatch(output.format, outputFormat)
          : pcmFormatsExactMatch(output.format, outputFormat);
  const bool bufferMatches =
      isDsdSampleFormat(active->bufferFormat().sampleFormat) || isDsdSampleFormat(output.format.sampleFormat)
          ? dsdFormatsExactMatch(active->bufferFormat(), output.format)
          : pcmFormatsExactMatch(active->bufferFormat(), output.format);
  if (!typedPassthroughActive || !outputMatches || !bufferMatches) {
    if (typedPassthroughActive && dsdTransportActive &&
        (isDopCarrierFormat(output.format) || isDsdSampleFormat(output.format.sampleFormat))) {
      // Never expose all-zero or PCM fallback bytes at a DSD transport boundary.
      // Even on an unexpected typed-format mismatch, keep the DAC locked to a
      // canonical DoP carrier or the actual Native DSD wire-format idle byte.
      fillDsdTransportIdle(output, &renderDopMarkerIndex_);
      recordPerformance();
      return output.frames;
    }
    if (output.byteSize > 0) std::memset(output.data, 0, output.byteSize);
    recordPerformance();
    return 0;
  }

  size_t read = 0;
  size_t meterOffset = 0;
  if (dsdTransportActive) {
    read = active->read(output);
    renderedFrames_ += dsdRenderedFrameUnits(read, output.format);
  } else {
    DecodeStream* preload = queueTransition.allowed && !pauseAtTrackEnd_.load(std::memory_order_acquire)
        ? renderPreloadStream_.load(std::memory_order_acquire) : nullptr;
    const size_t bytesPerFrame = audioFormatBytesPerFrame(output.format);
    const size_t requestedFrames = bytesPerFrame > 0
        ? std::min(output.frames, output.byteSize / bytesPerFrame) : 0;
    // At most the current stream and one published preload are consumed here.
    // Fill the remainder of the very same device callback with unmodified bytes.
    while (read < requestedFrames) {
      PcmBlock remaining = output;
      remaining.data += read * bytesPerFrame;
      remaining.frames = requestedFrames - read;
      remaining.byteSize = remaining.frames * bytesPerFrame;
      const size_t segmentRead = active->read(remaining);
      read += segmentRead;
      renderedFrames_ += dsdRenderedFrameUnits(segmentRead, output.format);
      if (read == requestedFrames || !active->drained()) break;
      if (!renderGaplessEnabled_.load(std::memory_order_acquire) || !preload ||
          !preload->typedPassthrough || !preload->readyForRender() ||
          !pcmFormatsExactMatch(preload->bufferFormat(), output.format)) break;

      active = preload;
      preload = nullptr;
      renderActiveStream_.store(active, std::memory_order_release);
      renderPreloadStream_.store(nullptr, std::memory_order_release);
      renderedFrames_ = 0;
      ended_ = false;
      const bool usesPreloadDspChain = !renderActiveUsesPreloadDspChain_.load(std::memory_order_relaxed);
      renderActiveUsesPreloadDspChain_.store(usesPreloadDspChain, std::memory_order_release);
      renderActiveDspGraph_.store(renderPreloadDspGraph_.load(std::memory_order_acquire), std::memory_order_release);
      renderPreloadDspGraph_.store(nullptr, std::memory_order_release);
      // Publish ownership/context before the clock can observe the track change.
      outputMeter_.discontinuity();
      meterOffset = read;
      renderPromotionPending_.store(true, std::memory_order_release);
      trackStarted_.store(true, std::memory_order_release);
    }
  }
  if (!dsdTransportActive && !renderUsbPcmPassthroughActive_.load(std::memory_order_acquire))
    pauseFade_.process(output);
  if (isDopCarrierFormat(output.format)) {
    if (dsdTransportActive) {
      finalizeDopCarrier(output, read, &renderDopMarkerIndex_);
    }
  } else if (isDsdSampleFormat(output.format.sampleFormat) && read < output.frames) {
    fillNativeDsdIdle(output, read);
  }
  if (read > 0) {
    if (nativeDsdPathActive || isDsdSampleFormat(output.format.sampleFormat)) {
      spectrum_.tryResetCapture();
    } else {
      const int channels = std::max(1, output.format.channelCount);
      const size_t visualizationSamples = read * static_cast<size_t>(channels);
      if (typedVisualizationScratch_.size() >= visualizationSamples) {
        PcmBlock captured = output;
        captured.frames = read;
        captured.byteSize = read * audioFormatBytesPerFrame(output.format);
        typedPcmToFloat(captured, typedVisualizationScratch_.data(), read);
        if (!dsdTransportActive) {
          outputMeter_.capture(typedVisualizationScratch_.data() + meterOffset * channels, read - meterOffset, channels);
        }
        spectrum_.capture(typedVisualizationScratch_.data(), read, channels);
      } else {
        spectrum_.tryResetCapture();
      }
    }
  } else if (active->drained()) {
    ended_ = true;
    renderState_.store(pauseAtTrackEnd_.load(std::memory_order_acquire) ? PipelineState::Paused : PipelineState::Stopped, std::memory_order_release);
    spectrum_.tryResetCapture();
  } else {
    spectrum_.tryResetCapture();
  }

  const size_t result = (read > 0 || active->drained() || isDopCarrierFormat(output.format))
                            ? output.frames
                            : (nativeDsdPathActive || isDsdSampleFormat(output.format.sampleFormat) ? 0 : output.frames);
  recordPerformance();
  return result;
}

size_t AudioPipeline::render(float* output, size_t frameCount) {
  QueueTransitionRead queueTransition(queueRebindExclusive_, queueTransitionReaders_);
  if (!output || frameCount == 0) return 0;
  enableDenormalFlushToZero();
  const auto renderStarted = std::chrono::steady_clock::now();
  const auto recordPerformance = [this, frameCount, renderStarted]() noexcept {
    const auto elapsed = std::chrono::steady_clock::now() - renderStarted;
    recordRenderPerformance(
        frameCount,
        renderOutputFormat_.sampleRate,
        static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::nanoseconds>(elapsed).count()));
  };
  applyPendingControlCommands();
  if (renderCrossfadeResetRequested_.exchange(false, std::memory_order_acq_rel)) {
    renderCrossfadeMixActive_ = false;
    renderCrossfadeFramesProcessed_ = 0;
    renderCrossfadeTotalFrames_ = 0;
  }
  if (renderDitherResetRequested_.exchange(false, std::memory_order_acq_rel)) {
    resetDitherState(renderDitherRandom_, renderDitherPreviousNoise_, renderDitherError_);
  }

  // See renderTyped: sample the retirement epoch before the pointer loads.
  renderObservedStreamEpoch_ = retiredStreamEpoch_.load(std::memory_order_acquire);
  const PipelineState state = renderState_.load();
  const AudioFormat outputFormat = renderOutputFormat_;
  const AudioFormat decodeFormat = renderDecodeFormat_;
  const int channels = std::max(1, outputFormat.channelCount);
  DecodeStream* active = renderActiveStream_.load(std::memory_order_acquire);
  DecodeStream* preload = queueTransition.allowed && !pauseAtTrackEnd_.load(std::memory_order_acquire)
      ? renderPreloadStream_.load(std::memory_order_acquire) : nullptr;
  AutoMixGeneration* mix = queueTransition.allowed && !pauseAtTrackEnd_.load(std::memory_order_acquire)
      ? renderAutoMix_.load(std::memory_order_acquire) : nullptr;
  if (mix != renderAutoMixObserved_) {
    ta_am_handoff_cancel(&renderAutoMixHandoff_);
    renderAutoMixObserved_ = mix;
    autoMixProcessing_.store(false, std::memory_order_release);
  }
  const bool groupOwned = bridgeGroupOwned_.load(std::memory_order_acquire);
  const double crossfadeSeconds = groupOwned ? 0.0 : loadAtomicDouble(renderCrossfadeSecondsBits_, std::memory_order_acquire);
  const bool dopPathActive = renderDopPathActive_.load(std::memory_order_acquire);
  const bool nativeDsdPathActive = renderNativeDsdPathActive_.load(std::memory_order_acquire);
  bool activeUsesPreloadDspChain = renderActiveUsesPreloadDspChain_.load(std::memory_order_acquire);
  const ChannelRoutingMode routingMode =
      static_cast<ChannelRoutingMode>(renderRoutingMode_.load(std::memory_order_acquire));
  const double volume = loadAtomicDouble(appliedVolumeBits_, std::memory_order_acquire);
  const double playbackRate = loadAtomicDouble(appliedPlaybackRateBits_, std::memory_order_acquire);
  const bool rateActive =
      !dopPathActive && !nativeDsdPathActive && std::abs(playbackRate - 1.0) > kUnityVolumeEpsilon;
  bool crossfadeMixActive = renderCrossfadeMixActive_;
  uint64_t crossfadeFramesProcessed = renderCrossfadeFramesProcessed_;
  uint64_t crossfadeTotalFrames = renderCrossfadeTotalFrames_;

  if (dsdMuteGuard_.muteNext(frameCount)) {
    std::fill(output, output + frameCount * static_cast<size_t>(channels), 0.0f);
    if (dsdMuteGuard_.state() == DsdMuteState::Fallback) {
      renderError_.store(true, std::memory_order_release);
      renderState_.store(PipelineState::Stopped, std::memory_order_release);
    }
    spectrum_.tryResetCapture();
    recordPerformance();
    return frameCount;
  }

  if (state != PipelineState::Playing || !active) {
    std::fill(output, output + frameCount * static_cast<size_t>(channels), 0.0f);
    inactiveOutputCount_.fetch_add(1, std::memory_order_relaxed);
    zeroFilledFrames_.fetch_add(frameCount, std::memory_order_relaxed);
    spectrum_.tryResetCapture();
    recordPerformance();
    return frameCount;
  }

  // Reset residual WSOLA state once when returning to unity rate.
  if (!rateActive && rateWsolaDirty_) {
    resetRateResampler();
  }

  // A declared CUE PREGAP is an exact-duration silence prefix. Consuming it as a crossfade
  // preload would hide part of that prefix underneath the previous track.
  DspChain* activeDspChain = renderActiveDspGraph_.load(std::memory_order_acquire);
  DspChain* preloadDspChain = renderPreloadDspGraph_.load(std::memory_order_acquire);
  const auto crossfadeDecision = decideCrossfade(
      crossfadeSeconds, activeDspChain ? activeDspChain->crossfadeContent() : 0,
      active->item, preload ? &preload->item : nullptr, active->stream.durationSeconds,
      preload ? preload->stream.durationSeconds : 0, active->stream.isDsd, playbackRate);
  const bool mixBound = mix && mix->prepared && mix->outgoing.get() == active && mix->fallback.get() == preload &&
      !rateActive && !loopEnabled_.load(std::memory_order_acquire) &&
      mix->state.load(std::memory_order_acquire) != AutoMixGeneration::Cancelled;
  const bool wantsCrossfade = !mixBound && crossfadeDecision.seconds > 0 && (!preload || !preload->hasVirtualPregap());
  size_t totalRead = 0;
  size_t positionRead = 0;
  std::array<size_t, 2> virtualSilenceSpanOffsets{};
  std::array<size_t, 2> virtualSilenceSpanFrames{};
  size_t virtualSilenceSpanCount = 0;

  size_t meterOffset = 0;
  size_t clips = 0;
  // Shared pull of decoded/DSP/routed PCM frames into dest (output-channel interleaved).
  // Advances positionRead by source frames consumed. Handles gapless preload promote.
  const auto pullProcessedFrames = [&](float* dest, size_t requestedFrames) -> size_t {
    if (!active || !dest || requestedFrames == 0) return 0;
    size_t filled = 0;
    while (filled < requestedFrames) {
      const int decodeChannels = std::max(1, decodeFormat.channelCount);
      const bool routingRequired = !dopPathActive && !nativeDsdPathActive &&
                                   (decodeChannels != channels || routingMode != ChannelRoutingMode::Auto);

      size_t want = requestedFrames - filled;
      const uint64_t logicalPosition = renderedFrames_.load() + positionRead;
      if (mixBound && mix->state.load(std::memory_order_acquire) == AutoMixGeneration::Armed) {
        const auto* spec = ta_am_prepared_spec(mix->prepared);
        if (logicalPosition < spec->current_start) {
          want = std::min<uint64_t>(want, spec->current_start - logicalPosition);
        } else if (logicalPosition == spec->current_start && mix->continuation &&
            mix->continuation->readyForRender() &&
            ta_am_handoff_begin(&renderAutoMixHandoff_, mix->prepared, &mix->binding, logicalPosition)) {
          int expected = AutoMixGeneration::Armed;
          mix->state.compare_exchange_strong(expected, AutoMixGeneration::Mixing,
              std::memory_order_acq_rel, std::memory_order_acquire);
        } else {
          int expected = AutoMixGeneration::Armed;
          mix->state.compare_exchange_strong(expected, AutoMixGeneration::Cancelled,
              std::memory_order_acq_rel, std::memory_order_acquire);
        }
      }
      if (mixBound && mix->state.load(std::memory_order_acquire) == AutoMixGeneration::Mixing &&
          renderAutoMix_.load(std::memory_order_acquire) == mix) {
        const size_t capacity = std::min(routingScratch_.size(), preloadRoutingScratch_.size()) /
            static_cast<size_t>(decodeChannels);
        want = std::min(want, capacity);
        want = std::min(want, preloadMixScratch_.size() / static_cast<size_t>(channels));
        const auto* spec = ta_am_prepared_spec(mix->prepared);
        const bool draining = renderAutoMixHandoff_.output_frame >= spec->output_frames;
        ta_am_handoff_span span{};
        size_t consumed = 0;
        if (draining) {
          // Gains live AFTER each deck's DSP. Continue both processor histories
          // for their latency so the same envelope reaches every DAC at the
          // common audible time, rather than up to a graph latency too early.
          const uint64_t remaining = mix->groupDspDelayFrames - mix->groupTailFrames;
          want = std::min<uint64_t>(want, remaining);
          if (!want) break;
          const size_t read = mix->continuation->readFloat(preloadRoutingScratch_.data(), want);
          if (read < want) {
            if (mix->continuation->readFailed) {
              mix->state.store(AutoMixGeneration::Cancelled, std::memory_order_release);
              renderError_.store(true, std::memory_order_release);
              renderState_.store(PipelineState::Stopped, std::memory_order_release);
              break;
            }
            if (!mix->continuation->drained()) {
              if (!read) break; // Decoder starvation is not EOF and must not consume the envelope.
              want = read;
            } else {
              std::fill(preloadRoutingScratch_.data() + read * decodeChannels,
                  preloadRoutingScratch_.data() + want * decodeChannels, 0.0f);
              mix->continuation->dspTailFramesRendered.fetch_add(want-read, std::memory_order_relaxed);
            }
          }
          mix->groupSourceTailFrames += read;
          span.frames = want;
          span.output_frame = spec->output_frames + mix->groupTailFrames;
          std::fill_n(routingScratch_.data(), want * static_cast<size_t>(decodeChannels), 0.0f);
        } else {
          if (!ta_am_handoff_peek(&renderAutoMixHandoff_, &mix->binding, want, 0, &span)) break;
          consumed = static_cast<size_t>(span.source_end[0] - span.source_begin[0]);
          // Discard the equivalent original source frames. Cancelling an
          // overlap then resumes at the same source clock, not stale PCM.
          if (active->buffer.availableFrames() < consumed || !capacity) break;
          size_t discarded = 0;
          while (discarded < consumed) {
            const auto read = active->readFloat(routingScratch_.data(), std::min(capacity, consumed - discarded));
            if (!read) break;
            discarded += read;
          }
          if (discarded != consumed) break;
          const size_t samples = span.frames * static_cast<size_t>(decodeChannels);
          std::memcpy(routingScratch_.data(), span.lane[0], samples * sizeof(float));
          std::memcpy(preloadRoutingScratch_.data(), span.lane[1], samples * sizeof(float));
        }
        const size_t samples = span.frames * static_cast<size_t>(decodeChannels);
        if (activeDspChain) clips += activeDspChain->processAndCountClips(routingScratch_.data(), span.frames);
        auditionTransition_.process(routingScratch_.data(), span.frames, decodeChannels,
            decodeFormat.sampleRate, activeDspChain, activeDspChain && activeDspChain->auditionTransition());
        if (preloadDspChain) clips += preloadDspChain->processAndCountClips(preloadRoutingScratch_.data(), span.frames);
        float* segment = dest + filled * static_cast<size_t>(channels);
        if (routingRequired) {
          auto* currentRouter = activeUsesPreloadDspChain ? &preloadChannelRouter_ : &channelRouter_;
          auto* nextRouter = activeUsesPreloadDspChain ? &channelRouter_ : &preloadChannelRouter_;
          currentRouter->beginSource(active->routingSourceToken.load(std::memory_order_acquire));
          nextRouter->beginSource(mix->continuation->routingSourceToken.load(std::memory_order_acquire));
          currentRouter->route(routingScratch_.data(), segment, span.frames, decodeChannels, channels, routingMode);
          nextRouter->route(preloadRoutingScratch_.data(), preloadMixScratch_.data(), span.frames,
              decodeChannels, channels, routingMode);
        } else {
          std::memcpy(segment, routingScratch_.data(), samples * sizeof(float));
          std::memcpy(preloadMixScratch_.data(), preloadRoutingScratch_.data(), samples * sizeof(float));
        }
        const auto delay = mix->groupDspDelayFrames;
        const size_t held = span.output_frame < delay ? static_cast<size_t>(
            std::min<uint64_t>(span.frames, delay - span.output_frame)) : 0;
        if (span.frames > held) {
          ta_am_prepared_mix_routed(mix->prepared, span.output_frame + held - delay,
              segment + held * static_cast<size_t>(channels),
              preloadMixScratch_.data() + held * static_cast<size_t>(channels),
              segment + held * static_cast<size_t>(channels), span.frames - held, channels);
        }
        bool finished;
        if (draining) { mix->groupTailFrames += span.frames; finished = mix->groupTailFrames == delay; }
        else finished = ta_am_handoff_commit(&renderAutoMixHandoff_, &span) != 0 && !delay;
        filled += span.frames;
        positionRead += consumed;
        const uint64_t physicalMixFrame = renderAutoMixHandoff_.output_frame + mix->groupTailFrames;
        autoMixOutputFrame_.store(physicalMixFrame > delay ? physicalMixFrame - delay : 0, std::memory_order_release);
        autoMixNextSourceFrame_.store(renderAutoMixHandoff_.source_frame[1] + mix->groupSourceTailFrames, std::memory_order_release);
        autoMixProcessing_.store(true, std::memory_order_release);
        if (finished) {
          int expected = AutoMixGeneration::Mixing;
          if (mix->state.compare_exchange_strong(expected, AutoMixGeneration::Completed,
              std::memory_order_acq_rel, std::memory_order_acquire)) {
            // The coordinator observes the source/audible boundary, normalized
            // for the post-DSP drain. Physical capture still counts every frame.
            recordBridgePromotion(totalRead + filled, delay);
            outputMeter_.discontinuity();
            meterOffset = rateActive ? frameCount : totalRead + filled;
            clips = 0;
            active = mix->continuation.get(); preload = nullptr;
            renderActiveStream_.store(active, std::memory_order_release);
            renderPreloadStream_.store(nullptr, std::memory_order_release);
            renderedFrames_.store(renderAutoMixHandoff_.source_frame[1] + mix->groupSourceTailFrames, std::memory_order_release);
            positionRead = 0;
            activeUsesPreloadDspChain = !activeUsesPreloadDspChain;
            renderActiveUsesPreloadDspChain_.store(activeUsesPreloadDspChain, std::memory_order_release);
            activeDspChain = preloadDspChain; preloadDspChain = nullptr;
            renderActiveDspGraph_.store(activeDspChain, std::memory_order_release);
            renderPreloadDspGraph_.store(nullptr, std::memory_order_release);
            renderVolumeCurrentBits_.store(doubleBits(-1.0), std::memory_order_relaxed);
            ended_.store(false, std::memory_order_release);
            renderPromotionPending_.store(true, std::memory_order_release);
            trackStarted_.store(true, std::memory_order_release);
          }
        }
        continue;
      }
      if (wantsCrossfade && !crossfadeMixActive && outputFormat.sampleRate > 0) {
        const uint64_t startFrame = static_cast<uint64_t>(std::max(0.0,
            (active->stream.durationSeconds - crossfadeDecision.seconds) * outputFormat.sampleRate));
        if (logicalPosition < startFrame) want = std::min<uint64_t>(want, startFrame - logicalPosition);
      }
      if (crossfadeMixActive && crossfadeFramesProcessed < crossfadeTotalFrames) {
        want = std::min<uint64_t>(want, crossfadeTotalFrames - crossfadeFramesProcessed);
      }
      if (routingRequired) {
        want = std::min(want, routingScratch_.size() / static_cast<size_t>(decodeChannels));
      }
      if (want == 0) break;

      float* segment = dest + filled * static_cast<size_t>(channels);
      float* readBuffer = routingRequired ? routingScratch_.data() : segment;
      const size_t logicalFramePosition = renderedFrames_.load() + positionRead;
      const size_t virtualSilenceFrames = active->virtualPregapFramesFromLogicalFrame(
          logicalFramePosition,
          outputFormat.sampleRate,
          want);

      if (virtualSilenceFrames > 0 && !dopPathActive && !nativeDsdPathActive) {
        std::fill(
            segment,
            segment + virtualSilenceFrames * static_cast<size_t>(channels),
            0.0f);
        // Virtual silence spans only map 1:1 onto output when rate is unity.
        if (!rateActive && virtualSilenceSpanCount < virtualSilenceSpanOffsets.size()) {
          virtualSilenceSpanOffsets[virtualSilenceSpanCount] = totalRead + filled;
          virtualSilenceSpanFrames[virtualSilenceSpanCount] = virtualSilenceFrames;
          ++virtualSilenceSpanCount;
        }
        filled += virtualSilenceFrames;
        positionRead += virtualSilenceFrames;
        continue;
      }

      const size_t read = active->readFloat(readBuffer, want);
      if (read > 0 && !dopPathActive && !nativeDsdPathActive) {
        if (activeDspChain) clips += activeDspChain->processAndCountClips(readBuffer, read);
        auditionTransition_.process(readBuffer, read, decodeFormat.channelCount,
            decodeFormat.sampleRate, activeDspChain, activeDspChain && activeDspChain->auditionTransition());
        if (routingRequired) {
          auto& router = activeUsesPreloadDspChain ? preloadChannelRouter_ : channelRouter_;
          router.beginSource(active->routingSourceToken.load(std::memory_order_acquire));
          router.route(
              readBuffer,
              segment,
              read,
              decodeChannels,
              channels,
              routingMode);
        } else if (readBuffer != segment) {
          std::memcpy(segment, readBuffer, read * static_cast<size_t>(channels) * sizeof(float));
        }
      } else if (read > 0 && readBuffer != segment) {
        std::memcpy(segment, readBuffer, read * static_cast<size_t>(channels) * sizeof(float));
      }

      // Crossfade only for the unity-rate path; rate-path timeline math would be incorrect.
      if (!rateActive && wantsCrossfade && preload && preload->readyForRender() && outputFormat.sampleRate > 0) {
        const uint64_t crossfadeRequestedFrames =
            static_cast<uint64_t>(std::max(1.0, crossfadeDecision.seconds * static_cast<double>(outputFormat.sampleRate)));
        if (!crossfadeMixActive) {
          // Unknown duration (radio / live streams report 0): never engage the
          // overlap, or the preload being ready alone would fade the current
          // (endless) stream out mid-track.
          const bool hasKnownDuration = active->stream.durationSeconds > 0.0;
          const double secondsRemaining =
              hasKnownDuration
                  ? std::max(0.0, active->stream.durationSeconds -
                                       (static_cast<double>(renderedFrames_.load() + positionRead + read) /
                                        static_cast<double>(outputFormat.sampleRate)))
                  : 0.0;
          if (hasKnownDuration && static_cast<double>(logicalPosition) / outputFormat.sampleRate +
              1.0 / outputFormat.sampleRate >= active->stream.durationSeconds - crossfadeDecision.seconds) {
            crossfadeMixActive = true;
            crossfadeFramesProcessed = 0;
            crossfadeTotalFrames = std::min(crossfadeRequestedFrames,
                static_cast<uint64_t>(std::max(1.0, secondsRemaining * outputFormat.sampleRate + read)));
            renderCrossfadeMixActive_ = true;
            renderCrossfadeFramesProcessed_ = 0;
            renderCrossfadeTotalFrames_ = crossfadeTotalFrames;
          }
        }

        if (crossfadeMixActive) {
          const size_t preloadSampleCount = read * static_cast<size_t>(channels);
          const bool crossfadeScratchReady =
              preloadMixScratch_.size() >= preloadSampleCount &&
              (!routingRequired || preloadRoutingScratch_.size() >= read * static_cast<size_t>(decodeChannels));
          if (crossfadeScratchReady) {
            float* preloadReadBuffer = routingRequired ? preloadRoutingScratch_.data() : preloadMixScratch_.data();
            const size_t overlapFrames = static_cast<size_t>(std::min<uint64_t>(read,
                crossfadeTotalFrames > crossfadeFramesProcessed ? crossfadeTotalFrames - crossfadeFramesProcessed : 0));
            const size_t mixedFrames = preload->readFloat(preloadReadBuffer, overlapFrames);
            if (mixedFrames > 0 && !dopPathActive) {
              if (preloadDspChain) clips += preloadDspChain->processAndCountClips(preloadReadBuffer, mixedFrames);
              if (routingRequired) {
                auto& router = activeUsesPreloadDspChain ? channelRouter_ : preloadChannelRouter_;
                router.beginSource(preload->routingSourceToken.load(std::memory_order_acquire));
                router.route(
                    preloadReadBuffer,
                    preloadMixScratch_.data(),
                    mixedFrames,
                    decodeChannels,
                    channels,
                    routingMode);
              }
              render::mixCrossfadeSegment(
                  segment,
                  preloadMixScratch_.data(),
                  mixedFrames,
                  channels,
                  crossfadeFramesProcessed,
                  crossfadeTotalFrames > 1 ? crossfadeTotalFrames - 1 : 1,
                  activeDspChain && activeDspChain->crossfadeEqualPower());
              crossfadeFramesProcessed += mixedFrames;
              preload->crossfadeConsumedFrames.fetch_add(mixedFrames, std::memory_order_release);
              renderCrossfadeFramesProcessed_ = crossfadeFramesProcessed;
            }
          }
        }
      }

      filled += read;
      positionRead += read;

      const bool overlapComplete = crossfadeMixActive && crossfadeFramesProcessed >= crossfadeTotalFrames;
      if (filled >= requestedFrames && !overlapComplete) break;
      if (!active->drained() && !overlapComplete) {
        if (read == 0) break;
        continue;
      }

      const bool canPromotePreload = preload && renderPreloadStream_.load(std::memory_order_acquire)==preload && preload->readyForRender();
      if ((groupOwned ? !bridgeGroupAdvance_.load(std::memory_order_acquire) :
          (!renderGaplessEnabled_.load(std::memory_order_acquire) && !renderCrossfadeMixActive_)) ||
          !canPromotePreload) {
        // No seamless successor: finish the current processor history before
        // publishing EOF. Never insert this drain between confirmed gapless items.
        if (active->drained() && !active->readFailed && activeDspChain && !dopPathActive && !nativeDsdPathActive) {
          const auto budget = activeDspChain->tailFramesForRender();
          const auto drained = active->dspTailFramesRendered.load(std::memory_order_relaxed);
          const size_t tail = drained < budget ? static_cast<size_t>(std::min<uint64_t>(
              requestedFrames-filled, budget-drained)) : 0;
          if (tail) {
            float* tailSegment = dest + filled * static_cast<size_t>(channels);
            float* tailInput = routingRequired ? routingScratch_.data() : tailSegment;
            const size_t span = routingRequired ? std::min(tail, routingScratch_.size()/decodeChannels) : tail;
            std::fill_n(tailInput, span * static_cast<size_t>(decodeChannels), 0.0f);
            clips += activeDspChain->processAndCountClips(tailInput, span);
            auditionTransition_.process(tailInput, span, decodeChannels, decodeFormat.sampleRate,
                activeDspChain, activeDspChain->auditionTransition());
            if (routingRequired) {
              auto& router = activeUsesPreloadDspChain ? preloadChannelRouter_ : channelRouter_;
              router.route(tailInput, tailSegment, span, decodeChannels, channels, routingMode);
            }
            active->dspTailFramesRendered.fetch_add(span, std::memory_order_relaxed);
            filled += span;
            if (filled < requestedFrames) continue;
          }
        }
        break;
      }
      if (groupOwned && (!activeDspChain || !preloadDspChain || !activeDspChain->continueTrackFrom(*preloadDspChain))) {
        renderError_.store(true, std::memory_order_release);
        renderState_.store(PipelineState::Stopped, std::memory_order_release);
        break;
      }
      recordBridgePromotion(totalRead + filled);
      outputMeter_.discontinuity();
      meterOffset = rateActive ? frameCount : totalRead + filled;
      clips = 0;
      if (groupOwned) bridgeGroupAdvance_.store(false, std::memory_order_release);
      active = preload;
      preload = nullptr;
      renderActiveStream_.store(active, std::memory_order_release);
      renderPreloadStream_.store(nullptr, std::memory_order_release);
      renderedFrames_ = active->crossfadeConsumedFrames.load(std::memory_order_acquire);
      renderVolumeCurrentBits_.store(doubleBits(-1.0), std::memory_order_relaxed);
      positionRead = 0;
      resetRateResampler();
      ended_ = false;
      trackStarted_ = true;
      activeUsesPreloadDspChain = !activeUsesPreloadDspChain;
      renderActiveUsesPreloadDspChain_.store(activeUsesPreloadDspChain, std::memory_order_release);
      renderPromotionPending_.store(true, std::memory_order_release);
      // Group gapless is one continuous DSP stream, not a cold second graph.
      // The incoming graph carries prepared per-track gains, not new history.
      if (!groupOwned) activeDspChain = preloadDspChain;
      preloadDspChain = nullptr;
      renderActiveDspGraph_.store(activeDspChain, std::memory_order_release);
      renderPreloadDspGraph_.store(nullptr, std::memory_order_release);
      crossfadeMixActive = false;
      crossfadeFramesProcessed = 0;
      crossfadeTotalFrames = 0;
      renderCrossfadeMixActive_ = false;
      renderCrossfadeFramesProcessed_ = 0;
      renderCrossfadeTotalFrames_ = 0;
    }
    return filled;
  };

  if (rateActive && rateWsolaReady_) {
    // Rate path: WSOLA pitch-preserving time stretch. Pull post-DSP frames on demand.
    // prepare()/resize must only run on the control path (prepareRenderScratchLocked).
    const size_t ch = static_cast<size_t>(channels);
    rateWsola_.setRate(playbackRate);
    rateWsolaDirty_ = true;
    totalRead = rateWsola_.process(output, frameCount, [&](float* dst, size_t maxFrames) -> size_t {
      return pullProcessedFrames(dst, maxFrames);
    });
    if (totalRead < frameCount) {
      std::fill(
          output + totalRead * ch,
          output + frameCount * ch,
          0.0f);
    }
  } else {
    // Unity-rate path: pull exact frameCount frames straight into the output buffer.
    totalRead = pullProcessedFrames(output, frameCount);
    if (totalRead < frameCount) {
      std::fill(
          output + totalRead * static_cast<size_t>(channels),
          output + frameCount * static_cast<size_t>(channels),
          0.0f);
    }
  }

  if (!dopPathActive) {
    const double previousGain = doubleFromBits(renderVolumeCurrentBits_.load(std::memory_order_relaxed));
    const double from = previousGain >= 0.0 ? previousGain : volume;
    renderVolumeCurrentBits_.store(doubleBits(volume), std::memory_order_relaxed);
    if (std::abs(volume - 1.0) > 0.0001 || std::abs(from - 1.0) > 0.0001) {
      // On the rate path totalRead is filled output frames (may be < frameCount
      // on underrun); gain only applies to real samples.
      const size_t volumeFrames = std::min(totalRead > 0 ? totalRead : frameCount, frameCount);
      if (std::abs(volume - from) <= 0.0005) {
        clips += render::applyVolumeToRenderedFrames(output, volumeFrames, frameCount, channels, volume);
      } else if (volumeFrames > 0) {
        // Block-step gain changes zipper on every slider move; ramp linearly
        // from the last applied gain to the new target across this block.
        const double step = (volume - from) / static_cast<double>(volumeFrames);
        double gain = from;
        for (size_t frame = 0; frame < volumeFrames; ++frame) {
          for (int channel = 0; channel < channels; ++channel) {
            const size_t index = frame * static_cast<size_t>(channels) + static_cast<size_t>(channel);
            const double value = static_cast<double>(output[index]) * gain;
            clips += std::abs(value) > 1.;
            output[index] = static_cast<float>(std::clamp(value, -1.0, 1.0));
          }
          gain += step;
        }
      }
    }
  }
  if (!dopPathActive && !nativeDsdPathActive) {
    const auto mode = static_cast<DspDitherMode>(renderDitherMode_.load(std::memory_order_acquire));
    clips += applyOutputDither(
        output,
        totalRead > 0 ? totalRead : frameCount,
        channels,
        outputFormat,
        mode,
        renderDitherRandom_,
        renderDitherPreviousNoise_,
        renderDitherError_);
    // Give back the DSP chain's +12 dB internal headroom. The volume clamp above
    // only runs when volume != 1.0, and dither returns early for float32 output,
    // so without this a unity-volume EQ boost reached the driver unclamped.
    // Mirrors the dither guard: DSD transports are never touched here.
    clips += render::clampRenderedFramesToFullScale(output, totalRead > 0 ? totalRead : frameCount, channels);
  }
  // ReplayGain, routing, and integer-output dither must never turn a virtual pregap into noise.
  for (size_t span = 0; span < virtualSilenceSpanCount; ++span) {
    const size_t offset = virtualSilenceSpanOffsets[span] * static_cast<size_t>(channels);
    const size_t samples = virtualSilenceSpanFrames[span] * static_cast<size_t>(channels);
    std::fill(output + offset, output + offset + samples, 0.0f);
  }

  if (!dopPathActive && !nativeDsdPathActive) pauseFade_.process(output, frameCount, channels);

  if (positionRead > 0) {
    // renderedFrames_ counts source frames consumed — correct position when rate != 1.
    renderedFrames_ += positionRead;
    sourceConsumedFrames_.fetch_add(positionRead, std::memory_order_relaxed);
  }
  outputProducedFrames_.fetch_add(totalRead, std::memory_order_relaxed);
  zeroFilledFrames_.fetch_add(frameCount - std::min(frameCount, totalRead), std::memory_order_relaxed);
  if (totalRead > 0) {
    if (!dopPathActive && !nativeDsdPathActive && totalRead > meterOffset) {
      outputMeter_.capture(output + meterOffset * channels, totalRead - meterOffset, channels, clips);
    }
    spectrum_.capture(output, totalRead, channels);
  } else if (active->drained() && (!rateActive || totalRead == 0)) {
    eofOutputCount_.fetch_add(1, std::memory_order_relaxed);
    // Rate path ends when the source is drained and WSOLA could not emit more frames
    // (OLA tail already flushed / no full grain left).
    ended_ = true;
    renderState_.store(pauseAtTrackEnd_.load(std::memory_order_acquire) ? PipelineState::Paused : PipelineState::Stopped, std::memory_order_release);
    spectrum_.tryResetCapture();
  } else {
    emptyOutputCount_.fetch_add(1, std::memory_order_relaxed);
    spectrum_.tryResetCapture();
  }

  recordPerformance();
  return frameCount;
}

}  // namespace twilight::audio
