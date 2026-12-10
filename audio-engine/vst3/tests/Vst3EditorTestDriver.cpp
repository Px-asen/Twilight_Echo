#include <windows.h>

#include <cstdlib>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

namespace {

bool readLineFromPipe(HANDLE pipe, std::string* line, DWORD timeoutMs = 10000) {
  line->clear();
  const ULONGLONG deadline = GetTickCount64() + timeoutMs;
  while (GetTickCount64() < deadline) {
    DWORD available = 0;
    if (!PeekNamedPipe(pipe, nullptr, 0, nullptr, &available, nullptr)) {
      return false;
    }
    if (available == 0) {
      Sleep(10);
      continue;
    }
    char ch = 0;
    DWORD read = 0;
    if (!ReadFile(pipe, &ch, 1, &read, nullptr) || read == 0) {
      return !line->empty();
    }
    if (ch == '\n') {
      if (!line->empty() && line->back() == '\r') line->pop_back();
      return true;
    }
    line->push_back(ch);
  }
  return false;
}

bool writeAllToPipe(HANDLE pipe, const std::string& text) {
  DWORD written = 0;
  return WriteFile(pipe, text.data(), static_cast<DWORD>(text.size()), &written, nullptr) &&
         written == text.size();
}

std::wstring widen(const std::string& utf8) {
  if (utf8.empty()) return {};
  const int len = MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(), -1, nullptr, 0);
  if (len <= 1) return {};
  std::wstring out(static_cast<size_t>(len - 1), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(), -1, out.data(), len);
  return out;
}

int runScannerAndCheck(const std::wstring& scannerPath, const std::wstring& modulePath, const char* expectedSubstr) {
  SECURITY_ATTRIBUTES sa{};
  sa.nLength = sizeof(sa);
  sa.bInheritHandle = TRUE;
  HANDLE outRead = nullptr;
  HANDLE outWrite = nullptr;
  if (!CreatePipe(&outRead, &outWrite, &sa, 0)) return 10;
  SetHandleInformation(outRead, HANDLE_FLAG_INHERIT, 0);

  std::wstring cmd = L"\"" + scannerPath + L"\" --module \"" + modulePath + L"\"";
  std::vector<wchar_t> cmdBuf(cmd.begin(), cmd.end());
  cmdBuf.push_back(L'\0');

  STARTUPINFOW si{};
  si.cb = sizeof(si);
  si.dwFlags = STARTF_USESTDHANDLES;
  si.hStdOutput = outWrite;
  si.hStdError = outWrite;
  si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);

  PROCESS_INFORMATION pi{};
  const BOOL ok = CreateProcessW(
      nullptr,
      cmdBuf.data(),
      nullptr,
      nullptr,
      TRUE,
      CREATE_NO_WINDOW,
      nullptr,
      nullptr,
      &si,
      &pi);
  CloseHandle(outWrite);
  if (!ok) {
    CloseHandle(outRead);
    return 11;
  }

  std::string output;
  char buf[4096];
  DWORD bytesRead = 0;
  while (ReadFile(outRead, buf, sizeof(buf), &bytesRead, nullptr) && bytesRead > 0) {
    output.append(buf, bytesRead);
  }
  CloseHandle(outRead);

  WaitForSingleObject(pi.hProcess, 15000);
  DWORD exitCode = 1;
  GetExitCodeProcess(pi.hProcess, &exitCode);
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);

  if (exitCode != 0) {
    std::cerr << "Scanner exited " << exitCode << ": " << output << "\n";
    return 12;
  }
  if (output.find(expectedSubstr) == std::string::npos) {
    std::cerr << "Scanner output missing `" << expectedSubstr << "`: " << output << "\n";
    return 13;
  }
  return 0;
}

long long parseIntField(const std::string& json, const std::string& key) {
  const std::string pattern = "\"" + key + "\":";
  const size_t pos = json.find(pattern);
  if (pos == std::string::npos) return -1;
  return std::strtoll(json.c_str() + pos + pattern.size(), nullptr, 10);
}

}  // namespace

int wmain(int argc, wchar_t* argv[]) {
  if (argc < 4) {
    std::cerr << "Usage: Vst3EditorTestDriver <scanner> <host> <fixture-vst3> [adelay-vst3]\n";
    return 64;
  }
  const std::wstring scannerPath = argv[1];
  const std::wstring hostPath = argv[2];
  const std::wstring fixturePath = argv[3];

  if (const int rc = runScannerAndCheck(scannerPath, fixturePath, "\"hasEditor\":true"); rc != 0) {
    return rc;
  }
  if (argc >= 5 && GetFileAttributesW(argv[4]) != INVALID_FILE_ATTRIBUTES) {
    if (const int rc = runScannerAndCheck(scannerPath, argv[4], "\"hasEditor\":false"); rc != 0) {
      return rc;
    }
  }

  SECURITY_ATTRIBUTES sa{};
  sa.nLength = sizeof(sa);
  sa.bInheritHandle = TRUE;

  HANDLE inRead = nullptr;
  HANDLE inWrite = nullptr;
  HANDLE outRead = nullptr;
  HANDLE outWrite = nullptr;
  if (!CreatePipe(&inRead, &inWrite, &sa, 0) || !CreatePipe(&outRead, &outWrite, &sa, 0)) {
    return 20;
  }
  SetHandleInformation(inWrite, HANDLE_FLAG_INHERIT, 0);
  SetHandleInformation(outRead, HANDLE_FLAG_INHERIT, 0);

  std::wstring cmd = L"\"" + hostPath +
                     L"\" --editor --module \"" + fixturePath +
                     L"\" --class-id A1B2C3D4E5F647899ABCDEF012345678 --parameters \"{\\\"1\\\":0.25}\"";
  std::vector<wchar_t> cmdBuf(cmd.begin(), cmd.end());
  cmdBuf.push_back(L'\0');

  STARTUPINFOW si{};
  si.cb = sizeof(si);
  si.dwFlags = STARTF_USESTDHANDLES;
  si.hStdInput = inRead;
  si.hStdOutput = outWrite;
  si.hStdError = outWrite;

  PROCESS_INFORMATION pi{};
  const BOOL ok = CreateProcessW(
      nullptr,
      cmdBuf.data(),
      nullptr,
      nullptr,
      TRUE,
      CREATE_NO_WINDOW,
      nullptr,
      nullptr,
      &si,
      &pi);
  CloseHandle(inRead);
  CloseHandle(outWrite);
  if (!ok) {
    CloseHandle(inWrite);
    CloseHandle(outRead);
    return 21;
  }

  auto cleanup = [&] {
    CloseHandle(inWrite);
    CloseHandle(outRead);
    TerminateProcess(pi.hProcess, 1);
    WaitForSingleObject(pi.hProcess, 2000);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
  };

  std::string line;
  if (!readLineFromPipe(outRead, &line) || line.find("\"event\":\"editorReady\"") == std::string::npos) {
    std::cerr << "Expected editorReady, got: " << line << "\n";
    cleanup();
    return 22;
  }

  const long long hwndRaw = parseIntField(line, "childHwnd");
  const long long width = parseIntField(line, "width");
  const long long height = parseIntField(line, "height");
  HWND childHwnd = reinterpret_cast<HWND>(static_cast<intptr_t>(hwndRaw));
  if (hwndRaw <= 0 || !IsWindow(childHwnd) || width != 420 || height != 260 ||
      line.find("\"canResize\":true") == std::string::npos) {
    std::cerr << "Invalid editorReady payload: " << line << "\n";
    cleanup();
    return 23;
  }

  // Test resizeHost -> child container HWND size updates.
  if (!writeAllToPipe(inWrite, "{\"cmd\":\"resizeHost\",\"width\":500,\"height\":320}\n")) {
    cleanup();
    return 24;
  }
  bool resizedByHost = false;
  for (int i = 0; i < 60; ++i) {
    RECT rc{};
    if (GetWindowRect(childHwnd, &rc) && (rc.right - rc.left) == 500 && (rc.bottom - rc.top) == 320) {
      resizedByHost = true;
      break;
    }
    Sleep(25);
  }
  if (!resizedByHost) {
    std::cerr << "resizeHost did not resize container HWND to 500x320\n";
    cleanup();
    return 25;
  }

  // Test plugin IPlugFrame::resizeView -> resizeRequested event.
  if (!writeAllToPipe(inWrite, "{\"cmd\":\"setParam\",\"paramId\":2,\"value\":1.0}\n")) {
    cleanup();
    return 26;
  }
  if (!readLineFromPipe(outRead, &line) ||
      line.find("\"event\":\"resizeRequested\"") == std::string::npos ||
      line.find("\"width\":540") == std::string::npos ||
      line.find("\"height\":360") == std::string::npos) {
    std::cerr << "Expected resizeRequested 540x360, got: " << line << "\n";
    cleanup();
    return 27;
  }

  // Test sub-threshold resize request (120x80) clamped by checkSizeConstraint to 200x150.
  if (!writeAllToPipe(inWrite, "{\"cmd\":\"setParam\",\"paramId\":2,\"value\":0.25}\n")) {
    cleanup();
    return 28;
  }
  if (!readLineFromPipe(outRead, &line) ||
      line.find("\"event\":\"resizeRequested\"") == std::string::npos ||
      line.find("\"width\":200") == std::string::npos ||
      line.find("\"height\":150") == std::string::npos) {
    std::cerr << "Expected clamped resizeRequested 200x150, got: " << line << "\n";
    cleanup();
    return 29;
  }
  bool clampedRectApplied = false;
  for (int i = 0; i < 60; ++i) {
    RECT rc{};
    if (GetWindowRect(childHwnd, &rc) && (rc.right - rc.left) == 200 && (rc.bottom - rc.top) == 150) {
      clampedRectApplied = true;
      break;
    }
    Sleep(25);
  }
  if (!clampedRectApplied) {
    std::cerr << "checkSizeConstraint did not clamp container HWND to 200x150\n";
    cleanup();
    return 30;
  }

  // Test plugin IComponentHandler::beginEdit/performEdit/endEdit -> paramChanged event.
  if (!writeAllToPipe(inWrite, "{\"cmd\":\"setParam\",\"paramId\":3,\"value\":1.0}\n")) {
    cleanup();
    return 28;
  }
  bool sawParamChanged = false;
  for (int i = 0; i < 4; ++i) {
    if (!readLineFromPipe(outRead, &line)) break;
    if (line.find("\"event\":\"paramChanged\"") != std::string::npos &&
        line.find("\"paramId\":1") != std::string::npos &&
        line.find("\"editing\":false") != std::string::npos) {
      sawParamChanged = true;
      break;
    }
  }
  if (!sawParamChanged) {
    std::cerr << "Expected paramChanged for paramId 1, last line: " << line << "\n";
    cleanup();
    return 29;
  }

  // Test getState -> stateChanged event.
  if (!writeAllToPipe(inWrite, "{\"cmd\":\"getState\"}\n")) {
    cleanup();
    return 30;
  }
  if (!readLineFromPipe(outRead, &line) ||
      line.find("\"event\":\"stateChanged\"") == std::string::npos ||
      line.find("\"stateBase64\":\"") == std::string::npos) {
    std::cerr << "Expected stateChanged, got: " << line << "\n";
    cleanup();
    return 31;
  }

  // Test close -> editorClosed + clean exit 0 + HWND destroyed.
  if (!writeAllToPipe(inWrite, "{\"cmd\":\"close\"}\n")) {
    cleanup();
    return 32;
  }
  if (!readLineFromPipe(outRead, &line) ||
      line.find("\"event\":\"editorClosed\"") == std::string::npos) {
    std::cerr << "Expected editorClosed, got: " << line << "\n";
    cleanup();
    return 33;
  }

  CloseHandle(inWrite);
  CloseHandle(outRead);
  if (WaitForSingleObject(pi.hProcess, 5000) != WAIT_OBJECT_0) {
    TerminateProcess(pi.hProcess, 1);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    std::cerr << "Host did not exit promptly after close\n";
    return 34;
  }
  DWORD exitCode = 1;
  GetExitCodeProcess(pi.hProcess, &exitCode);
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);
  if (exitCode != 0) {
    std::cerr << "Host exited with non-zero code: " << exitCode << "\n";
    return 35;
  }
  if (IsWindow(childHwnd)) {
    std::cerr << "Child HWND still exists after editor exit\n";
    return 36;
  }
  std::cout << "Vst3EditorTestDriver passed\n";
  return 0;
}
