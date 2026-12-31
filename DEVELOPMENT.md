# 開發環境與進度保存

主架構為 Flutter / Dart + Rust。舊 .NET 程式碼保留作參考，不再作為主要產品的建置依據。

目前接續進度見 [PLAN.md](PLAN.md)，0.1.6 永久配對／字典同步操作見 [PERMANENT-SYNC.md](PERMANENT-SYNC.md)。本輪不需要下載新模型或使用付費服務；沿用官方同步套件並啟用 Windows DPAPI 介面，來源與授權記錄在 `SYNC-DEPENDENCIES.json`、`Cargo.lock`，打包時由 `scripts/collect-licenses.ps1` 收集已還原的 Rust 套件授權。

## 已使用的環境

本次開發使用 Flutter 3.50.4、Dart 3.14.4、Rust / Cargo 1.100.1，以及 Microsoft Visual Studio Build Tools 2022 的 C++、CMake 與 Windows 11 SDK。Flutter / Rust 及套件快取位於專案 `.tools`，不包含在 Git 儲存庫內。

`Cargo.lock` 與 `apps/livecaption/pubspec.lock` 保存本次解析的套件版本。離線翻譯使用 Python 3.11 環境、Argos Translate 1.11.0 與 OpenCC 0.1.7。

## 準備工具

0.1.1 的現行啟動、GPU 與診斷方式見 [FIXES-0.1.1.md](FIXES-0.1.1.md)。SDK 準備後，先執行 `scripts/restore.ps1` 恢復套件及專案內外掛接合點。

```powershell
.\scripts\bootstrap.ps1
. .\scripts\env.ps1
```

`bootstrap.ps1` 將官方 Flutter / Rust SDK 放入 `.tools`，驗證 Flutter SDK SHA-256，並停用 Flutter / Dart 工具的分析回報。受限環境可能禁止 Rustup 硬連結或 Flutter 外掛符號連結，可透過正常權限申請重跑對應指令。

Microsoft C++ 工具會安裝到 Windows 系統，需另外取得使用者同意。安裝腳本預設只顯示內容：

```powershell
.\scripts\install-windows-build-tools.ps1
# 取得明確同意後，才可使用 -Execute。
```

不要透過修改 DNS、防火牆、SSL 驗證或全域安全設定處理專案下載問題。

## 核心測試與診斷

```powershell
. .\scripts\env.ps1
cargo test -p livecaption_core -- --test-threads=1
```

Rust CLI 原始碼位於 `core/livecaption_core/src/bin/livecaption_cli.rs`，提供 `--setup-local`、`--hardware-report`、`--speech-smoke`、`--capture-smoke` 與 JSON stdin 介面。這些診斷需明確操作，不會在程式啟動時自動擷取音訊。

0.1.2 的自動辨識安裝預設為 `--runtime auto`（setup-offline.ps1 預設 `-SpeechRuntime auto`），依硬體選 CPU／tiny 或 CUDA／base，後者一併準備 CPU 備援。指定 `--runtime cpu --model base` 等選項則採手動模式。自動模式忽略手動模型選項，規則見 [HARDWARE-AUTO.md](HARDWARE-AUTO.md)。

## 免費離線翻譯

直接雙擊 EXE 與 scripts/start.ps1 可能使用不同設定目錄。0.1.3 在 App 初始化後查詢既有安裝；`discoverOffline` 自動尋找固定專案結構，`linkOffline` 由使用者選取資料夾，只保存三個翻譯路徑並備份目標設定，不搬移歷史或下載模型。詳見 [OFFLINE-LINK.md](OFFLINE-LINK.md)。

```powershell
.\scripts\setup-offline.ps1 -SkipSpeech
```

此腳本使用現有 Python 建立專案內的環境，下載英→中、韓→英、日→英模型；不使用 API Key，也不呼叫付費服務。韓、日文經英文轉譯，可能損失語意；Argos 目前採逐段翻譯，不能宣稱等同大型語言模型的上下文品質。

本次模型安裝已完成，但新 Rust 管線的實際辨識與翻譯端到端測試尚待執行。不要把「套件已安裝」寫成「翻譯品質已驗證」。

## 暫停時的下一步

1. 在另一台 RTX 3070 電腦確認 CUDA 相容性、持續更新與原報約 10 秒退出現象。
2. 驗證真實 WASAPI、whisper.cpp 與翻譯管線的完整音訊端到端行為與延遲。
3. 延長原生字幕的多螢幕、全螢幕、裝置切換與長時間操作驗證。
4. 以兩台 Windows 驗收 0.1.6 已接入的永久配對、字幕接收與雙向字典合併，再接 QR／自動尋找及 iOS 安全儲存與原生整合；iOS 需 macOS / Xcode 與實機。
5. 完成交付安裝程式與完整平台支援文件；一鍵啟動、建置及測試腳本已提供。

`scripts/build.ps1` 與 `scripts/test.ps1` 已提供主要架構的建置與測試。`scripts/start.ps1` 啟動 Flutter／Rust；舊 .NET 原型保留於 `scripts/start-legacy.ps1`。

測試與建置請依序執行；Flutter 的原生外掛 hooks 共用快取鎖，在較慢的電腦併行可能超過五分鐘等待上限。
