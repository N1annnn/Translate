#include "flutter_window.h"

#include <optional>
#include <cstdio>
#include <filesystem>
#include <flutter/method_channel.h>
#include <flutter/standard_method_codec.h>

#include "flutter/generated_plugin_registrant.h"

namespace {
std::wstring native_crash_file;

// 僅記錄故障碼、模組名稱與偏移，不寫入記憶體、音訊、字幕或完整模組路徑。
LONG WINAPI RecordNativeCrash(EXCEPTION_POINTERS* exception) {
  if (native_crash_file.empty() || exception == nullptr) return EXCEPTION_CONTINUE_SEARCH;
  HMODULE module = nullptr;
  wchar_t module_path[1024] = L"unknown";
  const auto address = exception->ExceptionRecord->ExceptionAddress;
  GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                    reinterpret_cast<LPCWSTR>(address), &module);
  if (module != nullptr) GetModuleFileNameW(module, module_path, 1024);
  const wchar_t* module_name = wcsrchr(module_path, L'\\');
  module_name = module_name == nullptr ? module_path : module_name + 1;
  char module_utf8[1024] = {};
  WideCharToMultiByte(CP_UTF8, 0, module_name, -1, module_utf8, 1024, nullptr, nullptr);
  char record[1400] = {};
  const auto offset = reinterpret_cast<uintptr_t>(address) - reinterpret_cast<uintptr_t>(module);
  const int length = snprintf(record, sizeof(record), "exception=0x%08lX\nmodule=%s\noffset=0x%llX\n",
      exception->ExceptionRecord->ExceptionCode, module_utf8, static_cast<unsigned long long>(offset));
  const HANDLE file = CreateFileW(native_crash_file.c_str(), GENERIC_WRITE, FILE_SHARE_READ,
                                 nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (file != INVALID_HANDLE_VALUE) {
    DWORD written = 0;
    if (length > 0 && length < static_cast<int>(sizeof(record))) WriteFile(file, record, static_cast<DWORD>(length), &written, nullptr);
    CloseHandle(file);
  }
  return EXCEPTION_CONTINUE_SEARCH;
}

// 每個 engine 回傳自己的根 HWND，不以前景視窗推測字幕視窗。
void RegisterWindowChannel(flutter::FlutterViewController* controller) {
  auto channel = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      controller->engine()->messenger(), "livecaption/window",
      &flutter::StandardMethodCodec::GetInstance());
  channel->SetMethodCallHandler([controller](const auto& call, auto result) {
    if (call.method_name() == "handle") {
      const HWND window = GetAncestor(controller->view()->GetNativeWindow(), GA_ROOT);
      result->Success(flutter::EncodableValue(reinterpret_cast<int64_t>(window)));
    } else if (call.method_name() == "diagnostics") {
      const auto* root = std::get_if<std::string>(call.arguments());
      if (root == nullptr) { result->Error("invalid_root", "需要資料目錄"); return; }
      try {
        const auto directory = std::filesystem::u8path(*root) / "diagnostics";
        std::error_code directory_error;
        std::filesystem::create_directories(directory, directory_error);
        if (directory_error) { result->Error("diagnostics_unavailable", "資料目錄不可寫入"); return; }
        native_crash_file = (directory / (L"native-" + std::to_wstring(GetCurrentProcessId()) + L"-" + std::to_wstring(GetTickCount64()) + L".log")).wstring();
        SetUnhandledExceptionFilter(RecordNativeCrash);
        result->Success();
      } catch (...) { result->Error("diagnostics_unavailable", "無法準備原生診斷"); }
    } else {
      result->NotImplemented();
    }
  });
}
}  // namespace

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

FlutterWindow::~FlutterWindow() {}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  // Ensure that basic setup of the controller was successful.
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());
  RegisterWindowChannel(flutter_controller_.get());
  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    this->Show();
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  return true;
}

void FlutterWindow::OnDestroy() {
  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_FONTCHANGE:
      flutter_controller_->engine()->ReloadSystemFonts();
      break;
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}
