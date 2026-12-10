#pragma once

#include <cstdint>
#include <string>

namespace twilight::vst3 {

struct EditorSessionConfig {
  std::string modulePath;
  std::string classId;
  std::string nodeId;
  uint32_t sampleRate = 48000;
  uint32_t channels = 2;
  std::string parametersJson;
  std::string statePath;
  std::string stateFormat;
  intptr_t parentHwnd = 0;
};

int runEditorSession(const EditorSessionConfig& config);

}  // namespace twilight::vst3
