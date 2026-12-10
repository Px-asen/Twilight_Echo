#include "pluginterfaces/base/ibstream.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include "public.sdk/source/main/pluginfactory_constexpr.h"
#include "public.sdk/source/vst/vstaudioeffect.h"
#include "public.sdk/source/vst/vsteditcontroller.h"
#include "base/source/fstreamer.h"

#include <windows.h>

#include <algorithm>
#include <cstring>
#include <vector>

extern HINSTANCE ghInst;

bool InitModule() {
  return true;
}

bool DeinitModule() {
  return true;
}

namespace twilight::vst3::fixture {

enum FixtureParamIds : Steinberg::Vst::ParamID {
  kParamGain = 1,
  kParamResizeTrigger = 2,
  kParamEditTrigger = 3,
};

static DECLARE_UID(kFixtureProcessorUID, 0xA1B2C3D4, 0xE5F64789, 0x9ABCDEF0, 0x12345678);
static DECLARE_UID(kFixtureControllerUID, 0xB1C2D3E4, 0xF5A64789, 0x9ABCDEF0, 0x12345679);

class FixtureController;

class FixturePlugView final : public Steinberg::IPlugView {
 public:
  explicit FixturePlugView(FixtureController* controller);
  ~FixturePlugView() noexcept;

  Steinberg::tresult PLUGIN_API isPlatformTypeSupported(Steinberg::FIDString type) override {
    if (type && std::strcmp(type, Steinberg::kPlatformTypeHWND) == 0) {
      return Steinberg::kResultTrue;
    }
    return Steinberg::kResultFalse;
  }

  Steinberg::tresult PLUGIN_API attached(void* parent, Steinberg::FIDString type) override {
    if (!parent || isPlatformTypeSupported(type) != Steinberg::kResultTrue) {
      return Steinberg::kInvalidArgument;
    }
    HWND parentHwnd = reinterpret_cast<HWND>(parent);
    if (!IsWindow(parentHwnd)) {
      return Steinberg::kResultFalse;
    }
    destroyChildWindow();
    hwnd_ = CreateWindowExW(
        0,
        L"STATIC",
        L"TwilightVst3EditorFixture",
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
        0,
        0,
        rect_.getWidth(),
        rect_.getHeight(),
        parentHwnd,
        nullptr,
        ghInst,
        nullptr);
    attached_ = (hwnd_ != nullptr);
    return attached_ ? Steinberg::kResultTrue : Steinberg::kResultFalse;
  }

  Steinberg::tresult PLUGIN_API removed() override;

  Steinberg::tresult PLUGIN_API onWheel(float /*distance*/) override {
    return Steinberg::kResultFalse;
  }

  Steinberg::tresult PLUGIN_API onKeyDown(
      Steinberg::char16 /*key*/,
      Steinberg::int16 /*keyCode*/,
      Steinberg::int16 /*modifiers*/) override {
    return Steinberg::kResultFalse;
  }

  Steinberg::tresult PLUGIN_API onKeyUp(
      Steinberg::char16 /*key*/,
      Steinberg::int16 /*keyCode*/,
      Steinberg::int16 /*modifiers*/) override {
    return Steinberg::kResultFalse;
  }

  Steinberg::tresult PLUGIN_API getSize(Steinberg::ViewRect* size) override {
    if (!size) return Steinberg::kInvalidArgument;
    *size = rect_;
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API onSize(Steinberg::ViewRect* newSize) override {
    if (!newSize) return Steinberg::kInvalidArgument;
    rect_ = Steinberg::ViewRect(
        0,
        0,
        std::max<Steinberg::int32>(200, newSize->getWidth()),
        std::max<Steinberg::int32>(150, newSize->getHeight()));
    if (hwnd_ && IsWindow(hwnd_)) {
      MoveWindow(hwnd_, 0, 0, rect_.getWidth(), rect_.getHeight(), TRUE);
    }
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API onFocus(Steinberg::TBool /*state*/) override {
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API setFrame(Steinberg::IPlugFrame* frame) override {
    frame_ = frame;
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API canResize() override {
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API checkSizeConstraint(Steinberg::ViewRect* rect) override {
    if (!rect) return Steinberg::kInvalidArgument;
    rect->right = rect->left + std::max<Steinberg::int32>(200, rect->getWidth());
    rect->bottom = rect->top + std::max<Steinberg::int32>(150, rect->getHeight());
    return Steinberg::kResultTrue;
  }

  void requestResize(Steinberg::int32 width, Steinberg::int32 height) {
    if (!frame_) return;
    Steinberg::ViewRect wanted(0, 0, width, height);
    frame_->resizeView(this, &wanted);
  }

  void detachController() { controller_ = nullptr; }
  bool isAttached() const noexcept { return attached_; }

  DECLARE_FUNKNOWN_METHODS

 private:
  void destroyChildWindow() {
    if (hwnd_ && IsWindow(hwnd_)) {
      DestroyWindow(hwnd_);
    }
    hwnd_ = nullptr;
    attached_ = false;
  }

  FixtureController* controller_ = nullptr;
  Steinberg::IPlugFrame* frame_ = nullptr;
  HWND hwnd_ = nullptr;
  bool attached_ = false;
  Steinberg::ViewRect rect_{0, 0, 420, 260};
};

IMPLEMENT_FUNKNOWN_METHODS(FixturePlugView, Steinberg::IPlugView, Steinberg::IPlugView::iid)

class FixtureController final : public Steinberg::Vst::EditController {
 public:
  ~FixtureController() noexcept override { detachAllViews(); }

  Steinberg::tresult PLUGIN_API initialize(Steinberg::FUnknown* context) override {
    const Steinberg::tresult res = EditController::initialize(context);
    if (res != Steinberg::kResultTrue) return res;
    parameters.addParameter(
        STR16("Gain"),
        STR16("dB"),
        0,
        0.5,
        Steinberg::Vst::ParameterInfo::kCanAutomate,
        kParamGain);
    parameters.addParameter(
        STR16("ResizeTrigger"),
        nullptr,
        0,
        0.0,
        Steinberg::Vst::ParameterInfo::kCanAutomate,
        kParamResizeTrigger);
    parameters.addParameter(
        STR16("EditTrigger"),
        nullptr,
        1,
        0.0,
        Steinberg::Vst::ParameterInfo::kCanAutomate,
        kParamEditTrigger);
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API terminate() override {
    detachAllViews();
    return EditController::terminate();
  }

  Steinberg::IPlugView* PLUGIN_API createView(Steinberg::FIDString name) override {
    if (Steinberg::FIDStringsEqual(name, Steinberg::Vst::ViewType::kEditor)) {
      return new FixturePlugView(this);
    }
    return nullptr;
  }

  Steinberg::tresult PLUGIN_API setParamNormalized(
      Steinberg::Vst::ParamID tag,
      Steinberg::Vst::ParamValue value) override {
    const Steinberg::tresult res = EditController::setParamNormalized(tag, value);
    if (tag == kParamResizeTrigger) {
      FixturePlugView* targetView = nullptr;
      for (auto it = views_.rbegin(); it != views_.rend(); ++it) {
        if (*it && (*it)->isAttached()) {
          targetView = *it;
          break;
        }
      }
      if (targetView) {
        if (value >= 0.5) {
          targetView->requestResize(540, 360);
        } else if (value >= 0.2) {
          targetView->requestResize(120, 80);
        }
      }
    } else if (tag == kParamEditTrigger && value >= 0.5) {
      beginEdit(kParamGain);
      EditController::setParamNormalized(kParamGain, 0.77);
      performEdit(kParamGain, 0.77);
      endEdit(kParamGain);
    }
    return res;
  }

  Steinberg::tresult PLUGIN_API setComponentState(Steinberg::IBStream* state) override {
    if (!state) return Steinberg::kResultFalse;
    Steinberg::IBStreamer streamer(state, kLittleEndian);
    double gain = 0.5;
    if (streamer.readDouble(gain)) {
      EditController::setParamNormalized(kParamGain, std::clamp(gain, 0.0, 1.0));
    }
    return Steinberg::kResultOk;
  }

  void registerView(FixturePlugView* view) {
    if (view && std::find(views_.begin(), views_.end(), view) == views_.end()) {
      views_.push_back(view);
    }
  }

  void unregisterView(FixturePlugView* view) {
    views_.erase(std::remove(views_.begin(), views_.end(), view), views_.end());
  }

  void detachAllViews() {
    for (FixturePlugView* view : views_) {
      if (view) {
        view->detachController();
      }
    }
    views_.clear();
  }

  static Steinberg::FUnknown* createInstance(void*) {
    return static_cast<Steinberg::Vst::IEditController*>(new FixtureController());
  }

 private:
  std::vector<FixturePlugView*> views_;
};

FixturePlugView::FixturePlugView(FixtureController* controller) : controller_(controller) {
  FUNKNOWN_CTOR
  if (controller_) {
    controller_->registerView(this);
  }
}

FixturePlugView::~FixturePlugView() noexcept {
  destroyChildWindow();
  if (controller_) {
    controller_->unregisterView(this);
    controller_ = nullptr;
  }
  FUNKNOWN_DTOR
}

Steinberg::tresult PLUGIN_API FixturePlugView::removed() {
  destroyChildWindow();
  return Steinberg::kResultTrue;
}

class FixtureProcessor final : public Steinberg::Vst::AudioEffect {
 public:
  FixtureProcessor() {
    setControllerClass(Steinberg::FUID::fromTUID(kFixtureControllerUID));
  }

  Steinberg::tresult PLUGIN_API initialize(Steinberg::FUnknown* context) override {
    const Steinberg::tresult res = AudioEffect::initialize(context);
    if (res != Steinberg::kResultTrue) return res;
    addAudioInput(STR16("Stereo In"), Steinberg::Vst::SpeakerArr::kStereo);
    addAudioOutput(STR16("Stereo Out"), Steinberg::Vst::SpeakerArr::kStereo);
    return Steinberg::kResultTrue;
  }

  Steinberg::tresult PLUGIN_API setBusArrangements(
      Steinberg::Vst::SpeakerArrangement* inputs,
      Steinberg::int32 numIns,
      Steinberg::Vst::SpeakerArrangement* outputs,
      Steinberg::int32 numOuts) override {
    if (numIns == 1 && numOuts == 1 &&
        inputs[0] == Steinberg::Vst::SpeakerArr::kStereo &&
        outputs[0] == Steinberg::Vst::SpeakerArr::kStereo) {
      return AudioEffect::setBusArrangements(inputs, numIns, outputs, numOuts);
    }
    return Steinberg::kResultFalse;
  }

  Steinberg::tresult PLUGIN_API process(Steinberg::Vst::ProcessData& data) override {
    if (data.numInputs > 0 && data.numOutputs > 0) {
      const Steinberg::int32 channels =
          std::min(data.inputs[0].numChannels, data.outputs[0].numChannels);
      for (Steinberg::int32 ch = 0; ch < channels; ++ch) {
        if (data.inputs[0].channelBuffers32[ch] && data.outputs[0].channelBuffers32[ch] &&
            data.numSamples > 0) {
          std::memcpy(
              data.outputs[0].channelBuffers32[ch],
              data.inputs[0].channelBuffers32[ch],
              static_cast<size_t>(data.numSamples) * sizeof(float));
        }
      }
    }
    return Steinberg::kResultOk;
  }

  Steinberg::tresult PLUGIN_API setState(Steinberg::IBStream* state) override {
    if (!state) return Steinberg::kResultFalse;
    Steinberg::IBStreamer streamer(state, kLittleEndian);
    double gain = 0.5;
    if (streamer.readDouble(gain)) {
      gain_ = std::clamp(gain, 0.0, 1.0);
    }
    return Steinberg::kResultOk;
  }

  Steinberg::tresult PLUGIN_API getState(Steinberg::IBStream* state) override {
    if (!state) return Steinberg::kResultFalse;
    Steinberg::IBStreamer streamer(state, kLittleEndian);
    streamer.writeDouble(gain_);
    return Steinberg::kResultOk;
  }

  static Steinberg::FUnknown* createInstance(void*) {
    return static_cast<Steinberg::Vst::IAudioProcessor*>(new FixtureProcessor());
  }

 private:
  double gain_ = 0.5;
};

}  // namespace twilight::vst3::fixture

BEGIN_FACTORY_DEF("TwilightEchoTests", "https://twilightecho.local", "mailto:test@twilightecho.local", 2)

DEF_CLASS(
    twilight::vst3::fixture::kFixtureProcessorUID,
    Steinberg::PClassInfo::kManyInstances,
    kVstAudioEffectClass,
    "Vst3EditorFixture",
    Steinberg::Vst::kDistributable,
    "Fx",
    "1.0.0",
    kVstVersionString,
    twilight::vst3::fixture::FixtureProcessor::createInstance,
    nullptr)

DEF_CLASS(
    twilight::vst3::fixture::kFixtureControllerUID,
    Steinberg::PClassInfo::kManyInstances,
    kVstComponentControllerClass,
    "Vst3EditorFixtureController",
    0,
    "",
    "1.0.0",
    kVstVersionString,
    twilight::vst3::fixture::FixtureController::createInstance,
    nullptr)

END_FACTORY
