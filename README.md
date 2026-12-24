# LiveCaption AI

Windows / iOS 共用的即時語音辨識與繁體中文字幕專案。

**這是目前開發進度的保存版本，尚未完成 Flutter Windows 建置、打包與完整驗收。** 主架構已選定為 Flutter / Dart 共用介面與 Rust 共用核心；原有 .NET 與 Python 雛形保留作參考。

## 目前進度

- 已建立 Flutter Windows / iOS 專案與共用功能頁面。
- 已建立 Dart FFI 與 Rust 核心的 UTF-8 JSON 命令介面。
- Rust 已實作設定、WASAPI 擷取介面、音訊分段、字幕去重、SQLite 字典與歷史、字幕匯出、本機模型下載與推論管線。
- 優先採用免費本機模式：whisper.cpp 語音辨識，以及 Argos + OpenCC 繁體中文翻譯。
- 本次上傳前重新執行 Rust 的 13 個核心功能測試，全部通過；測試範圍及目前限制見 [TESTING.md](TESTING.md)。
- Flutter `window_manager` 0.7 原生 API 適配尚未完成，目前 Flutter 分析未通過。
- Flutter / Rust 版本的跨裝置同步、雲端 Provider、iOS 原生擷取、PiP 及 iOS 實機測試尚未完成。

以上為程式碼目前包含的實作，不代表所有功能均已完成端到端驗證，也不是商品發布版。

## 目錄

| 位置 | 用途 |
| --- | --- |
| `apps/livecaption` | 主要 Flutter / Dart 共用應用程式 |
| `core/livecaption_core` | 主要 Rust 核心、診斷 CLI 與測試 |
| `providers/local` | 免費離線翻譯橋接及語言模型安裝 |
| `scripts` | 專案內 SDK、模型與開發工具準備腳本 |
| `apps/windows`、`core/LiveCaption.Core`、`services/LiveCaption.Sync` | 保留的 .NET / WPF 原型 |
| `src/livecaption`、`pyproject.toml` | 保留的早期 Python 雛形 |

## 開發方式

詳細架構見 [ARCHITECTURE.md](ARCHITECTURE.md)，環境與現有指令見 [DEVELOPMENT.md](DEVELOPMENT.md)，後續開發規範見 [AGENTS.md](AGENTS.md)。

```powershell
. .\scripts\env.ps1
cargo test -p livecaption_core -- --test-threads=1

Set-Location apps\livecaption
flutter pub get
flutter analyze --no-pub
```

目前 `flutter analyze` 仍有待修項目，不應將此指令當成已通過的檢查。`scripts/start.ps1` 仍是舊 .NET 啟動腳本，不是 Flutter 啟動入口；新的建置、測試與打包腳本尚待補齊。

## 模型、費用與隱私

目前主要版本沒有啟用付費 API。免費本機模式仍需要下載模型、磁碟空間及電腦運算資源。模型與 SDK 不包含在 Git 儲存庫內，使用者須依腳本另行取得。

預設不自動開始音訊擷取，也不保存原始音訊。API Key、模型、SDK、套件快取、資料庫、日誌與個人設定均排除版本控制。

iOS 編譯、簽署及實機驗證需要 macOS / Xcode，目前 Windows 環境沒有驗證這些項目。
