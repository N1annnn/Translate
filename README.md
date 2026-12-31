# LiveCaption AI

目前接續原規劃的 **[0.1.6 Windows 永久配對與雙向字典同步](PERMANENT-SYNC.md)**；整體待辦見 [PLAN.md](PLAN.md)。韓文白話翻譯、暫譯逐步修訂與 64 筆本機測試見 [0.1.4 實測限制](QUALITY-0.1.4.md)，相關研究見 [研究紀錄](REALTIME-RESEARCH.md)。已安裝卻找不到模型見 [離線環境連結](OFFLINE-LINK.md)。

Windows / iOS 共用的即時語音辨識與繁體中文字幕專案。

**0.1.6 為開發版本，配對與字典同步先在 Windows localhost、DPAPI 與兩個獨立核心程式驗證；另一台電腦、iOS 與真人韓文 1 秒內端到端尚未完成驗收。** 主架構為 Flutter / Dart 共用介面與 Rust 共用核心；原有 .NET 與 Python 雛形保留作參考。

## 目前進度

- 已建立 Flutter Windows / iOS 專案與共用功能頁面。
- 已建立 Dart FFI 與 Rust 核心的 UTF-8 JSON 命令介面。
- Rust 已實作設定、WASAPI 擷取介面、音訊分段、字幕去重、SQLite 字典與歷史、字幕匯出、本機模型下載與推論管線。
- 優先採用免費本機模式：whisper.cpp 語音辨識；可選 HY-MT 白話直譯與串流暫譯，亦保留 Argos + OpenCC。HY 模型須先確認官方自訂授權與適用地區。
- 預設偵測 CPU／記憶體與 CUDA 驅動，套用 CPU／tiny 或 CUDA／base 低延遲起始設定；下載仍須按鈕啟動，支援手動模式與啟動失敗的 CPU 備援。
- 直接開啟 EXE 時可尋找專案內既有翻譯環境，亦可選資料夾連結；保留設定備份，不必因資料位置不同重複下載模型。
- Rust 功能／子行程／原生繪圖、Flutter 分析與字幕更新、Python 橋接測試均已通過；範圍及限制見 [TESTING.md](TESTING.md)。
- Windows 懸浮字幕由 Rust／Win32 繪製，不啟動第二個 Flutter engine；本機三輪實際 UI 啟閉測試通過。
- 已接入明確啟用的 TLS/WSS 字幕傳送、一次性邀請、人工核准、暫譯／定稿接收與撤銷。接收端不需要模型，不保存接收歷史；本輪授權僅在記憶體，停止傳送後重新配對。
- 永久配對、字典同步、雲端 Provider、iOS 原生擷取、PiP 及 iOS 實機測試尚未完成。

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

`scripts/test.ps1` 執行主要 Rust／Flutter／橋接檢查；`scripts/build.ps1` 建置 Windows 主要版本。`scripts/start.ps1` 已切換為 Flutter／Rust，舊原型由 `scripts/start-legacy.ps1` 啟動。詳細檢查結果見 TESTING.md。

## 模型、費用與隱私

目前主要版本沒有啟用付費 API。免費本機模式仍需要下載模型、磁碟空間及電腦運算資源。模型與 SDK 不包含在 Git 儲存庫內，使用者須依腳本另行取得。

預設不自動開始音訊擷取，也不保存原始音訊。API Key、模型、SDK、套件快取、資料庫、日誌與個人設定均排除版本控制。

iOS 編譯、簽署及實機驗證需要 macOS / Xcode，目前 Windows 環境沒有驗證這些項目。
