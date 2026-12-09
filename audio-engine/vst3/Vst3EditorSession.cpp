#include "Vst3EditorSession.h"
#include "Vst3ModuleProbe.h"
#include "Vst3SharedProtocol.h"

#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/module.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"
#include "public.sdk/source/vst/utility/memoryibstream.h"
#include "public.sdk/source/vst/vstpresetfile.h"

#include <windows.h>
#include <objbase.h>
#include <ole2.h>

#include <algorithm>
#include <atomic>
#include <charconv>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <deque>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <memory>
#include <mutex>
#include <optional>
#include <sstream>
#include <string>
#include <string_view>
#include <thread>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace twilight::vst3 {
namespace {

constexpr UINT kMsgDrainCommands = WM_APP + 1;
constexpr UINT kMsgResizeHost = WM_APP + 3;
constexpr UINT kMsgGetState = WM_APP + 4;
constexpr UINT kMsgClose = WM_APP + 5;
constexpr UINT_PTR kFlushParamTimerId = 1001;
constexpr ULONGLONG kParamThrottleMs = 25;
constexpr uintmax_t kMaxStateBytes = 64u * 1024u * 1024u;

struct ParameterValue {
  Steinberg::Vst::ParamID id = 0;
  Steinberg::Vst::ParamValue value = 0.0;
};

struct PendingCommand {
  enum class Kind {
    SetParam,
    ApplyParameters,
  };
  Kind kind = Kind::SetParam;
  Steinberg::Vst::ParamID paramId = 0;
  double value = 0.0;
  std::string parametersJson;
};

struct PendingParamEmit {
  double value = 0.0;
  bool editing = false;
};

bool isSpace(char value) {
  return value == ' ' || value == '\t' || value == '\r' || value == '\n';
}

void skipSpace(std::string_view value, size_t* cursor) {
  while (*cursor < value.size() && isSpace(value[*cursor])) ++*cursor;
}

bool consume(std::string_view value, size_t* cursor, char expected) {
  skipSpace(value, cursor);
  if (*cursor >= value.size() || value[*cursor] != expected) return false;
  ++*cursor;
  return true;
}

bool parseParametersJson(
    const std::string& json,
    std::vector<ParameterValue>* parameters,
    std::string* error) {
  parameters->clear();
  std::string_view value(json);
  if (value.empty()) value = "{}";
  size_t cursor = 0;
  if (!consume(value, &cursor, '{')) {
    if (error) *error = "VST3 parameters must be a JSON object";
    return false;
  }
  skipSpace(value, &cursor);
  if (cursor < value.size() && value[cursor] == '}') {
    ++cursor;
    skipSpace(value, &cursor);
    return cursor == value.size();
  }

  while (cursor < value.size()) {
    if (!consume(value, &cursor, '"')) {
      if (error) *error = "VST3 parameter IDs must be JSON string keys";
      return false;
    }
    const size_t keyBegin = cursor;
    while (cursor < value.size() && value[cursor] != '"') {
      if (value[cursor] == '\\') {
        if (error) *error = "VST3 parameter IDs must not contain escapes";
        return false;
      }
      ++cursor;
    }
    if (cursor >= value.size()) {
      if (error) *error = "VST3 parameter JSON has an unterminated key";
      return false;
    }
    const std::string_view key = value.substr(keyBegin, cursor - keyBegin);
    ++cursor;
    if (!consume(value, &cursor, ':')) {
      if (error) *error = "VST3 parameter JSON is missing a value separator";
      return false;
    }

    uint32_t parameterId = 0;
    const auto idResult = std::from_chars(key.data(), key.data() + key.size(), parameterId);
    if (idResult.ec != std::errc{} || idResult.ptr != key.data() + key.size()) {
      if (error) *error = "VST3 parameter IDs must be unsigned integers";
      return false;
    }

    skipSpace(value, &cursor);
    const char* numberStart = value.data() + cursor;
    char* numberEnd = nullptr;
    const double normalized = std::strtod(numberStart, &numberEnd);
    if (numberEnd == numberStart || !std::isfinite(normalized) || normalized < 0.0 || normalized > 1.0) {
      if (error) *error = "VST3 parameter values must be finite normalized values between 0 and 1";
      return false;
    }
    cursor = static_cast<size_t>(numberEnd - value.data());

    auto existing = std::find_if(parameters->begin(), parameters->end(), [parameterId](const ParameterValue& item) {
      return item.id == parameterId;
    });
    if (existing != parameters->end()) {
      existing->value = normalized;
    } else if (parameters->size() < ipc::kMaxParameters) {
      parameters->push_back({parameterId, normalized});
    }

    skipSpace(value, &cursor);
    if (cursor < value.size() && value[cursor] == '}') {
      ++cursor;
      skipSpace(value, &cursor);
      if (cursor == value.size()) return true;
      if (error) *error = "VST3 parameter JSON has trailing data";
      return false;
    }
    if (!consume(value, &cursor, ',')) {
      if (error) *error = "VST3 parameter JSON is missing a comma";
      return false;
    }
  }

  if (error) *error = "VST3 parameter JSON has an unterminated object";
  return false;
}

bool equalCaseInsensitive(std::string_view left, std::string_view right) {
  if (left.size() != right.size()) return false;
  for (size_t index = 0; index < left.size(); ++index) {
    const char l = left[index];
    const char r = right[index];
    const char nl = l >= 'a' && l <= 'z' ? static_cast<char>(l - ('a' - 'A')) : l;
    const char nr = r >= 'a' && r <= 'z' ? static_cast<char>(r - ('a' - 'A')) : r;
    if (nl != nr) return false;
  }
  return true;
}

bool isStateResultOk(Steinberg::tresult result) {
  return result == Steinberg::kResultOk || result == Steinberg::kResultTrue ||
         result == Steinberg::kNotImplemented;
}

bool speakerArrangementForChannels(uint32_t channels, Steinberg::Vst::SpeakerArrangement* arrangement) {
  if (!arrangement) return false;
  switch (channels) {
    case 1:
      *arrangement = Steinberg::Vst::SpeakerArr::kMono;
      return true;
    case 2:
      *arrangement = Steinberg::Vst::SpeakerArr::kStereo;
      return true;
    case 6:
      *arrangement = Steinberg::Vst::SpeakerArr::k51;
      return true;
    case 8:
      *arrangement = Steinberg::Vst::SpeakerArr::k71Music;
      return true;
    default:
      return false;
  }
}

std::string base64Encode(const uint8_t* data, size_t len) {
  static constexpr char kAlphabet[] =
      "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  std::string out;
  out.reserve(((len + 2) / 3) * 4);
  for (size_t i = 0; i < len; i += 3) {
    const uint32_t b0 = data[i];
    const uint32_t b1 = (i + 1 < len) ? data[i + 1] : 0;
    const uint32_t b2 = (i + 2 < len) ? data[i + 2] : 0;
    const uint32_t triple = (b0 << 16) | (b1 << 8) | b2;
    out.push_back(kAlphabet[(triple >> 18) & 0x3F]);
    out.push_back(kAlphabet[(triple >> 12) & 0x3F]);
    out.push_back((i + 1 < len) ? kAlphabet[(triple >> 6) & 0x3F] : '=');
    out.push_back((i + 2 < len) ? kAlphabet[triple & 0x3F] : '=');
  }
  return out;
}

// Lightweight JSON helpers for flat single-line JSON-RPC commands on stdin.
std::optional<size_t> findJsonFieldValueStart(std::string_view json, std::string_view fieldName) {
  size_t pos = 0;
  while (pos < json.size()) {
    const size_t quote = json.find('"', pos);
    if (quote == std::string_view::npos) return std::nullopt;
    size_t end = quote + 1;
    while (end < json.size()) {
      if (json[end] == '\\') {
        end += 2;
        continue;
      }
      if (json[end] == '"') break;
      ++end;
    }
    if (end >= json.size()) return std::nullopt;
    const std::string_view key = json.substr(quote + 1, end - (quote + 1));
    size_t afterKey = end + 1;
    skipSpace(json, &afterKey);
    if (key == fieldName && afterKey < json.size() && json[afterKey] == ':') {
      ++afterKey;
      skipSpace(json, &afterKey);
      return afterKey;
    }
    pos = end + 1;
  }
  return std::nullopt;
}

std::optional<std::string> extractJsonStringField(std::string_view json, std::string_view fieldName) {
  const auto startOpt = findJsonFieldValueStart(json, fieldName);
  if (!startOpt || *startOpt >= json.size() || json[*startOpt] != '"') return std::nullopt;
  size_t cursor = *startOpt + 1;
  std::string out;
  while (cursor < json.size()) {
    const char ch = json[cursor++];
    if (ch == '"') return out;
    if (ch == '\\' && cursor < json.size()) {
      const char esc = json[cursor++];
      switch (esc) {
        case '"': out.push_back('"'); break;
        case '\\': out.push_back('\\'); break;
        case '/': out.push_back('/'); break;
        case 'b': out.push_back('\b'); break;
        case 'f': out.push_back('\f'); break;
        case 'n': out.push_back('\n'); break;
        case 'r': out.push_back('\r'); break;
        case 't': out.push_back('\t'); break;
        default: out.push_back(esc); break;
      }
    } else {
      out.push_back(ch);
    }
  }
  return std::nullopt;
}

std::optional<double> extractJsonDoubleField(std::string_view json, std::string_view fieldName) {
  const auto startOpt = findJsonFieldValueStart(json, fieldName);
  if (!startOpt || *startOpt >= json.size()) return std::nullopt;
  const std::string tail(json.substr(*startOpt));
  char* end = nullptr;
  const double value = std::strtod(tail.c_str(), &end);
  if (end == tail.c_str() || !std::isfinite(value)) return std::nullopt;
  return value;
}

std::optional<std::string> extractJsonObjectField(std::string_view json, std::string_view fieldName) {
  const auto startOpt = findJsonFieldValueStart(json, fieldName);
  if (!startOpt || *startOpt >= json.size() || json[*startOpt] != '{') return std::nullopt;
  size_t cursor = *startOpt;
  int depth = 0;
  bool inString = false;
  while (cursor < json.size()) {
    const char ch = json[cursor++];
    if (inString) {
      if (ch == '\\' && cursor < json.size()) {
        ++cursor;
      } else if (ch == '"') {
        inString = false;
      }
      continue;
    }
    if (ch == '"') {
      inString = true;
    } else if (ch == '{') {
      ++depth;
    } else if (ch == '}') {
      --depth;
      if (depth == 0) {
        return std::string(json.substr(*startOpt, cursor - *startOpt));
      }
    }
  }
  return std::nullopt;
}

class EditorSessionHost;

class EditorPlugFrame final : public Steinberg::IPlugFrame {
 public:
  explicit EditorPlugFrame(EditorSessionHost* owner) : owner_(owner) { FUNKNOWN_CTOR }
  virtual ~EditorPlugFrame() noexcept { FUNKNOWN_DTOR }

  void clearOwner() noexcept { owner_ = nullptr; }

  Steinberg::tresult PLUGIN_API resizeView(Steinberg::IPlugView* view, Steinberg::ViewRect* newSize) override;

  DECLARE_FUNKNOWN_METHODS

 private:
  EditorSessionHost* owner_ = nullptr;
};

IMPLEMENT_FUNKNOWN_METHODS(EditorPlugFrame, Steinberg::IPlugFrame, Steinberg::IPlugFrame::iid)

class EditorComponentHandler final : public Steinberg::Vst::IComponentHandler {
 public:
  explicit EditorComponentHandler(EditorSessionHost* owner) : owner_(owner) { FUNKNOWN_CTOR }
  virtual ~EditorComponentHandler() noexcept { FUNKNOWN_DTOR }

  void clearOwner() noexcept { owner_ = nullptr; }

  Steinberg::tresult PLUGIN_API beginEdit(Steinberg::Vst::ParamID id) override;
  Steinberg::tresult PLUGIN_API performEdit(Steinberg::Vst::ParamID id, Steinberg::Vst::ParamValue valueNormalized) override;
  Steinberg::tresult PLUGIN_API endEdit(Steinberg::Vst::ParamID id) override;
  Steinberg::tresult PLUGIN_API restartComponent(Steinberg::int32 flags) override;

  DECLARE_FUNKNOWN_METHODS

 private:
  EditorSessionHost* owner_ = nullptr;
};

IMPLEMENT_FUNKNOWN_METHODS(
    EditorComponentHandler,
    Steinberg::Vst::IComponentHandler,
    Steinberg::Vst::IComponentHandler::iid)

class EditorSessionHost {
 public:
  int run(const EditorSessionConfig& config) {
    config_ = config;
    const HRESULT oleResult = OleInitialize(nullptr);
    const bool oleInit = (oleResult == S_OK || oleResult == S_FALSE);
    struct OleCleanup {
      bool active = false;
      ~OleCleanup() {
        if (active) OleUninitialize();
      }
    } oleCleanup{oleInit};

    if (config_.modulePath.empty() || config_.classId.empty()) {
      emitError("VST3 editor requires --module and --class-id");
      return 64;
    }
    if (config_.statePath.empty() != config_.stateFormat.empty() ||
        (!config_.stateFormat.empty() && config_.stateFormat != "preset" &&
         config_.stateFormat != "componentState")) {
      emitError("VST3 editor state options require preset or componentState format");
      return 64;
    }

    std::vector<ParameterValue> initialParams;
    std::string paramError;
    if (!parseParametersJson(config_.parametersJson, &initialParams, &paramError)) {
      emitError(paramError);
      return 64;
    }

    std::string moduleError;
    module_ = VST3::Hosting::Module::create(config_.modulePath, moduleError);
    if (!module_) {
      emitError(moduleError.empty() ? "VST3 module could not be loaded" : moduleError);
      return 2;
    }

    const auto classInfos = module_->getFactory().classInfos();
    const auto classIt = std::find_if(classInfos.begin(), classInfos.end(), [&](const auto& info) {
      return info.category() == kVstAudioEffectClass &&
             equalCaseInsensitive(info.ID().toString(), config_.classId);
    });
    if (classIt == classInfos.end()) {
      emitError("Requested VST3 audio-effect class was not found in module");
      return 2;
    }

    hostApplication_ = std::make_unique<Steinberg::Vst::HostApplication>();
    module_->getFactory().setHostContext(hostApplication_.get());
    Steinberg::Vst::PluginContextFactory::instance().setPluginContext(hostApplication_.get());
    Steinberg::Vst::PlugProvider::setErrorStream(nullptr);

    provider_ = std::make_unique<Steinberg::Vst::PlugProvider>(module_->getFactory(), *classIt, true);
    if (!provider_->initialize()) {
      emitError("The VST3 component could not be initialized");
      shutdownVst3();
      return 2;
    }

    component_ = provider_->getComponentPtr();
    controller_ = provider_->getControllerPtr();
    if (!component_ || !controller_) {
      emitError("The VST3 component does not expose an IEditController");
      shutdownVst3();
      return 2;
    }

    plugFrame_ = Steinberg::owned(new EditorPlugFrame(this));
    componentHandler_ = Steinberg::owned(new EditorComponentHandler(this));
    controller_->setComponentHandler(componentHandler_.get());

    // Activate component minimally so plugins displaying sample rate / processing status work cleanly.
    if (Steinberg::Vst::IAudioProcessor* rawProc = nullptr;
        component_->queryInterface(
            Steinberg::Vst::IAudioProcessor::iid,
            reinterpret_cast<void**>(&rawProc)) == Steinberg::kResultTrue &&
        rawProc) {
      processor_ = Steinberg::owned(rawProc);
      Steinberg::Vst::SpeakerArrangement arrangement = Steinberg::Vst::SpeakerArr::kStereo;
      if (speakerArrangementForChannels(config_.channels, &arrangement)) {
        Steinberg::Vst::SpeakerArrangement inArr = arrangement;
        Steinberg::Vst::SpeakerArrangement outArr = arrangement;
        processor_->setBusArrangements(&inArr, 1, &outArr, 1);
      }
      Steinberg::Vst::ProcessSetup setup{};
      setup.processMode = Steinberg::Vst::kRealtime;
      setup.symbolicSampleSize = Steinberg::Vst::kSample32;
      setup.maxSamplesPerBlock = 512;
      setup.sampleRate = static_cast<double>(config_.sampleRate > 0 ? config_.sampleRate : 48000);
      if (processor_->setupProcessing(setup) == Steinberg::kResultTrue) {
        component_->setActive(true);
        componentActive_ = true;
      }
    }

    const Steinberg::FUID componentClassId = Steinberg::FUID::fromTUID(classIt->ID().data());
    std::string stateError;
    if (!restoreManagedState(componentClassId, &stateError)) {
      emitError(stateError);
      shutdownVst3();
      return 2;
    }

    applyingInitialParams_ = true;
    for (const auto& param : initialParams) {
      controller_->setParamNormalized(param.id, std::clamp(param.value, 0.0, 1.0));
    }
    applyingInitialParams_ = false;

    auto* rawView = controller_->createView(Steinberg::Vst::ViewType::kEditor);
    if (!rawView) {
      emitError("The VST3 plugin did not return an editor IPlugView");
      shutdownVst3();
      return 2;
    }
    plugView_ = Steinberg::owned(rawView);
    if (plugView_->isPlatformTypeSupported(Steinberg::kPlatformTypeHWND) != Steinberg::kResultTrue) {
      emitError("The VST3 plugin editor does not support HWND hosting");
      shutdownVst3();
      return 2;
    }

    if (!createContainerWindow()) {
      emitError("Failed to create Win32 container HWND for VST3 editor");
      shutdownVst3();
      return 2;
    }

    plugView_->setFrame(plugFrame_.get());
    frameSet_ = true;

    Steinberg::ViewRect initialRect(0, 0, 640, 480);
    if (plugView_->getSize(&initialRect) != Steinberg::kResultTrue ||
        initialRect.getWidth() <= 0 || initialRect.getHeight() <= 0) {
      initialRect = Steinberg::ViewRect(0, 0, 640, 480);
    }
    currentWidth_ = std::max<int32_t>(1, initialRect.getWidth());
    currentHeight_ = std::max<int32_t>(1, initialRect.getHeight());
    SetWindowPos(
        containerHwnd_,
        nullptr,
        0,
        0,
        currentWidth_,
        currentHeight_,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);

    if (plugView_->attached(reinterpret_cast<void*>(containerHwnd_), Steinberg::kPlatformTypeHWND) !=
        Steinberg::kResultTrue) {
      emitError("IPlugView::attached failed");
      shutdownVst3();
      return 2;
    }
    viewAttached_ = true;

    Steinberg::ViewRect postAttachRect{};
    if (plugView_->getSize(&postAttachRect) == Steinberg::kResultTrue &&
        postAttachRect.getWidth() > 0 && postAttachRect.getHeight() > 0) {
      currentWidth_ = postAttachRect.getWidth();
      currentHeight_ = postAttachRect.getHeight();
      handlingPluginResize_ = true;
      SetWindowPos(
          containerHwnd_,
          nullptr,
          0,
          0,
          currentWidth_,
          currentHeight_,
          SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
      handlingPluginResize_ = false;
    }

    const bool canResize = (plugView_->canResize() == Steinberg::kResultTrue);
    attachedCompleted_ = true;

    // Start stdin JSON-RPC reader thread before emitting editorReady so commands sent immediately
    // after editorReady are never missed.
    startStdinThread();

    {
      std::ostringstream out;
      out << "{\"event\":\"editorReady\",\"childHwnd\":"
          << reinterpret_cast<intptr_t>(containerHwnd_) << ",\"width\":" << currentWidth_
          << ",\"height\":" << currentHeight_
          << ",\"canResize\":" << (canResize ? "true" : "false") << "}";
      emitLine(out.str());
    }

    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
      TranslateMessage(&msg);
      DispatchMessageW(&msg);
    }

    stopStdinThread();
    shutdownVst3();
    emitLine("{\"event\":\"editorClosed\"}");
    return 0;
  }

  Steinberg::tresult onResizeView(Steinberg::IPlugView* view, Steinberg::ViewRect* newSize) {
    if (!view || !newSize || view != plugView_.get()) return Steinberg::kInvalidArgument;

    Steinberg::ViewRect constrained = *newSize;
    if (view->checkSizeConstraint(&constrained) == Steinberg::kResultTrue) {
      *newSize = constrained;
    }
    const int32_t w = std::max<int32_t>(1, constrained.getWidth());
    const int32_t h = std::max<int32_t>(1, constrained.getHeight());
    Steinberg::ViewRect applied(0, 0, w, h);

    handlingPluginResize_ = true;
    view->onSize(&applied);
    currentWidth_ = w;
    currentHeight_ = h;
    if (containerHwnd_ && IsWindow(containerHwnd_)) {
      SetWindowPos(
          containerHwnd_,
          nullptr,
          0,
          0,
          w,
          h,
          SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    handlingPluginResize_ = false;

    if (attachedCompleted_) {
      std::ostringstream out;
      out << "{\"event\":\"resizeRequested\",\"width\":" << w << ",\"height\":" << h << "}";
      emitLine(out.str());
    }
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult onBeginEdit(Steinberg::Vst::ParamID id) {
    editingParams_.insert(id);
    return Steinberg::kResultOk;
  }

  Steinberg::tresult onPerformEdit(
      Steinberg::Vst::ParamID id,
      Steinberg::Vst::ParamValue valueNormalized) {
    if (applyingInitialParams_ || (suppressedParamId_.has_value() && *suppressedParamId_ == id)) {
      return Steinberg::kResultOk;
    }
    const double clamped = std::isfinite(valueNormalized) ? std::clamp(valueNormalized, 0.0, 1.0) : 0.0;
    const bool isEditing = editingParams_.count(id) > 0;
    const ULONGLONG now = GetTickCount64();
    const auto lastIt = lastEmitMs_.find(id);
    const bool due = (lastIt == lastEmitMs_.end()) || ((now - lastIt->second) >= kParamThrottleMs);
    if (!isEditing || due) {
      pendingEmits_.erase(id);
      lastEmitMs_[id] = now;
      emitParamChanged(id, clamped, isEditing);
    } else {
      pendingEmits_[id] = PendingParamEmit{clamped, isEditing};
      if (containerHwnd_) {
        SetTimer(containerHwnd_, kFlushParamTimerId, static_cast<UINT>(kParamThrottleMs), nullptr);
      }
    }
    return Steinberg::kResultOk;
  }

  Steinberg::tresult onEndEdit(Steinberg::Vst::ParamID id) {
    editingParams_.erase(id);
    double finalValue = 0.0;
    if (const auto pendingIt = pendingEmits_.find(id); pendingIt != pendingEmits_.end()) {
      finalValue = pendingIt->second.value;
      pendingEmits_.erase(pendingIt);
    } else if (controller_) {
      finalValue = controller_->getParamNormalized(id);
    }
    if (!std::isfinite(finalValue)) finalValue = 0.0;
    finalValue = std::clamp(finalValue, 0.0, 1.0);
    lastEmitMs_[id] = GetTickCount64();
    emitParamChanged(id, finalValue, false);
    return Steinberg::kResultOk;
  }

  Steinberg::tresult onRestartComponent(Steinberg::int32 flags) {
    std::ostringstream out;
    out << "{\"event\":\"restartComponent\",\"flags\":" << flags << "}";
    emitLine(out.str());
    return Steinberg::kResultOk;
  }

 private:
  static LRESULT CALLBACK wndProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    EditorSessionHost* self = nullptr;
    if (msg == WM_NCCREATE) {
      const auto* cs = reinterpret_cast<const CREATESTRUCTW*>(lParam);
      self = static_cast<EditorSessionHost*>(cs->lpCreateParams);
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
    } else {
      self = reinterpret_cast<EditorSessionHost*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    }
    if (self) {
      return self->handleMessage(hwnd, msg, wParam, lParam);
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
  }

  LRESULT handleMessage(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam) {
    switch (msg) {
      case WM_MOUSEACTIVATE:
        return MA_ACTIVATE;

      case WM_SIZE: {
        const int32_t w = static_cast<int32_t>(LOWORD(lParam));
        const int32_t h = static_cast<int32_t>(HIWORD(lParam));
        if (!handlingPluginResize_ && viewAttached_ && plugView_ && w > 0 && h > 0 &&
            (w != currentWidth_ || h != currentHeight_)) {
          Steinberg::ViewRect rect(0, 0, w, h);
          plugView_->onSize(&rect);
          currentWidth_ = w;
          currentHeight_ = h;
        }
        return 0;
      }

      case WM_TIMER: {
        if (wParam == kFlushParamTimerId) {
          KillTimer(hwnd, kFlushParamTimerId);
          flushPendingParams();
          return 0;
        }
        break;
      }

      case kMsgDrainCommands: {
        drainCommands();
        return 0;
      }

      case kMsgResizeHost: {
        const int32_t w = std::max<int32_t>(1, static_cast<int32_t>(wParam));
        const int32_t h = std::max<int32_t>(1, static_cast<int32_t>(lParam));
        if (w != currentWidth_ || h != currentHeight_) {
          SetWindowPos(
              hwnd,
              nullptr,
              0,
              0,
              w,
              h,
              SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        return 0;
      }

      case kMsgGetState: {
        emitComponentState();
        return 0;
      }

      case kMsgClose:
      case WM_CLOSE: {
        DestroyWindow(hwnd);
        return 0;
      }

      case WM_DESTROY: {
        KillTimer(hwnd, kFlushParamTimerId);
        // Remove plugView while containerHwnd is still valid during WM_DESTROY.
        detachPlugView();
        containerHwnd_ = nullptr;
        PostQuitMessage(0);
        return 0;
      }

      default:
        break;
    }
    return DefWindowProcW(hwnd, msg, wParam, lParam);
  }

  bool createContainerWindow() {
    const HINSTANCE instance = GetModuleHandleW(nullptr);
    className_ = L"TwilightVst3EditorContainer_" + std::to_wstring(GetCurrentProcessId());

    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = &EditorSessionHost::wndProc;
    wc.hInstance = instance;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.lpszClassName = className_.c_str();
    classAtom_ = RegisterClassExW(&wc);
    if (classAtom_ == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
      return false;
    }

    HWND parent = reinterpret_cast<HWND>(config_.parentHwnd);
    const bool hasValidParent = (parent != nullptr) && IsWindow(parent);
    const DWORD style = hasValidParent
                            ? (WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS)
                            : (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS);
    const DWORD exStyle = hasValidParent ? 0u : WS_EX_TOOLWINDOW;

    containerHwnd_ = CreateWindowExW(
        exStyle,
        className_.c_str(),
        L"Twilight VST3 Editor",
        style,
        0,
        0,
        640,
        480,
        hasValidParent ? parent : nullptr,
        nullptr,
        instance,
        this);
    return containerHwnd_ != nullptr;
  }

  bool restoreManagedState(const Steinberg::FUID& classId, std::string* error) {
    if (config_.statePath.empty()) return true;

    std::error_code fileError;
    const std::filesystem::path statePath = std::filesystem::u8path(config_.statePath);
    const uintmax_t size = std::filesystem::file_size(statePath, fileError);
    if (fileError || size == 0 || size > kMaxStateBytes) {
      if (error) *error = "The managed VST3 state file is missing, empty, or exceeds 64 MiB";
      return false;
    }

    std::ifstream input(statePath, std::ios::binary);
    if (!input) {
      if (error) *error = "Unable to open the managed VST3 state file";
      return false;
    }
    std::vector<uint8_t> bytes(static_cast<size_t>(size));
    input.read(reinterpret_cast<char*>(bytes.data()), static_cast<std::streamsize>(bytes.size()));
    if (!input || input.gcount() != static_cast<std::streamsize>(bytes.size())) {
      if (error) *error = "Unable to read the managed VST3 state file";
      return false;
    }

    const auto makeStream = [&bytes]() -> Steinberg::IPtr<Steinberg::IBStream> {
      auto stream = Steinberg::owned(new Steinberg::ResizableMemoryIBStream(bytes.size()));
      Steinberg::int32 written = 0;
      if (stream->write(bytes.data(), static_cast<Steinberg::int32>(bytes.size()), &written) !=
              Steinberg::kResultTrue ||
          written != static_cast<Steinberg::int32>(bytes.size())) {
        return {};
      }
      stream->rewind();
      return stream;
    };

    auto stream = makeStream();
    if (!stream) {
      if (error) *error = "Unable to prepare the managed VST3 state stream";
      return false;
    }
    if (config_.stateFormat == "preset") {
      if (!Steinberg::Vst::PresetFile::loadPreset(stream, classId, component_, controller_)) {
        if (error) *error = "The VST3 preset is invalid or targets a different component class";
        return false;
      }
      return true;
    }
    if (!isStateResultOk(component_->setState(stream))) {
      if (error) *error = "The VST3 component rejected its managed state";
      return false;
    }
    if (!controller_) return true;
    stream = makeStream();
    if (!stream || !isStateResultOk(controller_->setComponentState(stream))) {
      if (error) *error = "The VST3 controller rejected the managed component state";
      return false;
    }
    return true;
  }

  void flushPendingParams() {
    const ULONGLONG now = GetTickCount64();
    std::vector<Steinberg::Vst::ParamID> emitted;
    for (const auto& [id, pending] : pendingEmits_) {
      lastEmitMs_[id] = now;
      emitParamChanged(id, pending.value, pending.editing);
      emitted.push_back(id);
    }
    for (const auto id : emitted) {
      pendingEmits_.erase(id);
    }
  }

  void emitComponentState() {
    if (!component_) return;
    auto stream = Steinberg::owned(new Steinberg::ResizableMemoryIBStream(1024));
    const Steinberg::tresult res = component_->getState(stream);
    if (res != Steinberg::kResultOk && res != Steinberg::kResultTrue) {
      emitLine("{\"event\":\"stateChanged\",\"stateBase64\":\"\",\"format\":\"componentState\"}");
      return;
    }
    auto* memStream = static_cast<Steinberg::ResizableMemoryIBStream*>(stream.get());
    const std::vector<Steinberg::uint8> bytes = memStream->take();
    const std::string encoded = !bytes.empty() ? base64Encode(bytes.data(), bytes.size()) : std::string();
    std::ostringstream out;
    out << "{\"event\":\"stateChanged\",\"stateBase64\":\"" << encoded
        << "\",\"format\":\"componentState\"}";
    emitLine(out.str());
  }

  void emitParamChanged(Steinberg::Vst::ParamID id, double value, bool editing) {
    std::ostringstream out;
    out << std::setprecision(17) << "{\"event\":\"paramChanged\",\"paramId\":" << id
        << ",\"value\":" << value << ",\"editing\":" << (editing ? "true" : "false") << "}";
    emitLine(out.str());
  }

  void emitError(const std::string& message) {
    emitLine("{\"event\":\"error\",\"message\":\"" + jsonEscape(message) + "\"}");
  }

  void emitLine(const std::string& line) {
    std::lock_guard<std::mutex> lock(stdoutMutex_);
    std::cout << line << std::endl;
  }

  void enqueueCommand(HWND target, PendingCommand cmd) {
    {
      std::lock_guard<std::mutex> lock(commandMutex_);
      pendingCommands_.push_back(std::move(cmd));
    }
    if (!PostMessageW(target, kMsgDrainCommands, 0, 0)) {
      std::lock_guard<std::mutex> lock(commandMutex_);
      pendingCommands_.clear();
    }
  }

  void drainCommands() {
    std::deque<PendingCommand> batch;
    {
      std::lock_guard<std::mutex> lock(commandMutex_);
      batch.swap(pendingCommands_);
    }
    if (!controller_) return;
    for (const auto& cmd : batch) {
      if (cmd.kind == PendingCommand::Kind::SetParam) {
        const double clamped = std::isfinite(cmd.value)
                                   ? std::clamp(cmd.value, 0.0, 1.0)
                                   : 0.0;
        suppressedParamId_ = cmd.paramId;
        controller_->setParamNormalized(cmd.paramId, clamped);
        suppressedParamId_.reset();
      } else {
        std::vector<ParameterValue> params;
        std::string err;
        if (parseParametersJson(cmd.parametersJson, &params, &err)) {
          for (const auto& param : params) {
            suppressedParamId_ = param.id;
            controller_->setParamNormalized(param.id, std::clamp(param.value, 0.0, 1.0));
            suppressedParamId_.reset();
          }
        } else {
          emitError(err);
        }
      }
    }
  }

  void startStdinThread() {
    const HWND target = containerHwnd_;
    stdinThread_ = std::thread([this, target]() {
      std::string line;
      while (!stdinStop_.load(std::memory_order_acquire) && std::getline(std::cin, line)) {
        if (!line.empty() && line.back() == '\r') line.pop_back();
        if (line.empty()) continue;

        const auto cmd = extractJsonStringField(line, "cmd");
        if (!cmd.has_value()) continue;

        if (*cmd == "close") {
          stdinStop_.store(true, std::memory_order_release);
          PostMessageW(target, kMsgClose, 0, 0);
          break;
        } else if (*cmd == "setParam") {
          const auto pid = extractJsonDoubleField(line, "paramId");
          const auto val = extractJsonDoubleField(line, "value");
          if (pid.has_value() && val.has_value() && *pid >= 0.0 &&
              *pid <= static_cast<double>(UINT32_MAX)) {
            PendingCommand pending;
            pending.kind = PendingCommand::Kind::SetParam;
            pending.paramId = static_cast<Steinberg::Vst::ParamID>(*pid);
            pending.value = *val;
            enqueueCommand(target, std::move(pending));
          }
        } else if (*cmd == "applyParameters") {
          std::optional<std::string> paramsJson = extractJsonObjectField(line, "parameters");
          if (!paramsJson.has_value()) {
            paramsJson = extractJsonStringField(line, "json");
          }
          if (paramsJson.has_value()) {
            PendingCommand pending;
            pending.kind = PendingCommand::Kind::ApplyParameters;
            pending.parametersJson = std::move(*paramsJson);
            enqueueCommand(target, std::move(pending));
          }
        } else if (*cmd == "resizeHost") {
          const auto w = extractJsonDoubleField(line, "width");
          const auto h = extractJsonDoubleField(line, "height");
          if (w.has_value() && h.has_value()) {
            const int32_t iw = std::max<int32_t>(1, static_cast<int32_t>(std::lround(*w)));
            const int32_t ih = std::max<int32_t>(1, static_cast<int32_t>(std::lround(*h)));
            PostMessageW(target, kMsgResizeHost, static_cast<WPARAM>(iw), static_cast<LPARAM>(ih));
          }
        } else if (*cmd == "getState") {
          PostMessageW(target, kMsgGetState, 0, 0);
        }
      }
      if (!stdinStop_.exchange(true, std::memory_order_acq_rel)) {
        PostMessageW(target, kMsgClose, 0, 0);
      }
    });
  }

  void stopStdinThread() {
    stdinStop_.store(true, std::memory_order_release);
    if (stdinThread_.joinable()) {
      // Cancel any blocked synchronous ReadFile on stdin if teardown came from Win32 WM_CLOSE.
      const HANDLE stdinHandle = GetStdHandle(STD_INPUT_HANDLE);
      if (stdinHandle != nullptr && stdinHandle != INVALID_HANDLE_VALUE) {
        CancelSynchronousIo(stdinThread_.native_handle());
      }
      stdinThread_.join();
    }
  }

  void detachPlugView() {
    if (viewAttached_ && plugView_) {
      plugView_->removed();
      viewAttached_ = false;
    }
    if (plugView_) {
      if (frameSet_) {
        plugView_->setFrame(nullptr);
        frameSet_ = false;
      }
      plugView_.reset();
    }
  }

  void shutdownVst3() {
    {
      std::lock_guard<std::mutex> lock(commandMutex_);
      pendingCommands_.clear();
    }
    detachPlugView();
    if (containerHwnd_ && IsWindow(containerHwnd_)) {
      DestroyWindow(containerHwnd_);
      containerHwnd_ = nullptr;
    }
    if (!className_.empty()) {
      UnregisterClassW(className_.c_str(), GetModuleHandleW(nullptr));
      className_.clear();
      classAtom_ = 0;
    }
    if (controller_) {
      controller_->setComponentHandler(nullptr);
    }
    if (plugFrame_) {
      plugFrame_->clearOwner();
    }
    if (componentHandler_) {
      componentHandler_->clearOwner();
    }
    if (component_ && componentActive_) {
      component_->setActive(false);
      componentActive_ = false;
    }
    componentHandler_.reset();
    plugFrame_.reset();
    processor_.reset();
    controller_.reset();
    component_.reset();
    provider_.reset();
    if (module_) {
      module_->getFactory().setHostContext(nullptr);
    }
    Steinberg::Vst::PluginContextFactory::instance().setPluginContext(nullptr);
    module_.reset();
    hostApplication_.reset();
  }

  EditorSessionConfig config_;
  std::mutex stdoutMutex_;
  std::mutex commandMutex_;
  std::deque<PendingCommand> pendingCommands_;
  std::atomic<bool> stdinStop_{false};
  std::thread stdinThread_;

  HWND containerHwnd_ = nullptr;
  std::wstring className_;
  ATOM classAtom_ = 0;
  int32_t currentWidth_ = 640;
  int32_t currentHeight_ = 480;
  bool frameSet_ = false;
  bool viewAttached_ = false;
  bool attachedCompleted_ = false;
  bool handlingPluginResize_ = false;
  bool applyingInitialParams_ = false;
  bool componentActive_ = false;

  std::optional<Steinberg::Vst::ParamID> suppressedParamId_;
  std::unordered_set<Steinberg::Vst::ParamID> editingParams_;
  std::unordered_map<Steinberg::Vst::ParamID, ULONGLONG> lastEmitMs_;
  std::unordered_map<Steinberg::Vst::ParamID, PendingParamEmit> pendingEmits_;

  std::unique_ptr<Steinberg::Vst::HostApplication> hostApplication_;
  VST3::Hosting::Module::Ptr module_;
  std::unique_ptr<Steinberg::Vst::PlugProvider> provider_;
  Steinberg::IPtr<Steinberg::Vst::IComponent> component_;
  Steinberg::IPtr<Steinberg::Vst::IEditController> controller_;
  Steinberg::IPtr<Steinberg::Vst::IAudioProcessor> processor_;
  Steinberg::IPtr<Steinberg::IPlugView> plugView_;
  Steinberg::IPtr<EditorPlugFrame> plugFrame_;
  Steinberg::IPtr<EditorComponentHandler> componentHandler_;
};

Steinberg::tresult PLUGIN_API EditorPlugFrame::resizeView(
    Steinberg::IPlugView* view,
    Steinberg::ViewRect* newSize) {
  return owner_ ? owner_->onResizeView(view, newSize) : Steinberg::kResultFalse;
}

Steinberg::tresult PLUGIN_API EditorComponentHandler::beginEdit(Steinberg::Vst::ParamID id) {
  return owner_ ? owner_->onBeginEdit(id) : Steinberg::kResultFalse;
}

Steinberg::tresult PLUGIN_API EditorComponentHandler::performEdit(
    Steinberg::Vst::ParamID id,
    Steinberg::Vst::ParamValue valueNormalized) {
  return owner_ ? owner_->onPerformEdit(id, valueNormalized) : Steinberg::kResultFalse;
}

Steinberg::tresult PLUGIN_API EditorComponentHandler::endEdit(Steinberg::Vst::ParamID id) {
  return owner_ ? owner_->onEndEdit(id) : Steinberg::kResultFalse;
}

Steinberg::tresult PLUGIN_API EditorComponentHandler::restartComponent(Steinberg::int32 flags) {
  return owner_ ? owner_->onRestartComponent(flags) : Steinberg::kResultFalse;
}

}  // namespace

int runEditorSession(const EditorSessionConfig& config) {
  EditorSessionHost host;
  return host.run(config);
}

}  // namespace twilight::vst3
