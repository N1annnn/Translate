# 開發環境與進度保存

主架構為 Flutter / Dart + Rust。舊 .NET 程式碼保留作參考，不再作為主要產品的建置依據。

## 已使用的環境

本次開發使用 Flutter 3.50.4、Dart 3.14.4、Rust / Cargo 1.100.1，以及 Microsoft Visual Studio Build Tools 2022 的 C++、CMake 與 Windows 11 SDK。Flutter / Rust 及套件快取位於專案 `.tools`，不包含在 Git 儲存庫內。

`Cargo.lock` 與 `apps/livecaption/pubspec.lock` 保存本次解析的套件版本。離線翻譯使用 Python 3.11 環境、Argos Translate 1.11.0 與 OpenCC 0.1.7。

## 準備工具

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

Rust CLI 原始碼位於 `core/livecaption_core/src/bin/livecaption_cli.rs`，提供 `--setup-local`、`--speech-smoke`、`--capture-smoke` 與 JSON stdin 介面。這些診斷需明確操作，不會在程式啟動時自動擷取音訊。

## 免費離線翻譯

```powershell
.\scripts\setup-offline.ps1 -SkipSpeech
```

此腳本使用現有 Python 建立專案內的環境，下載英→中、韓→英、日→英模型；不使用 API Key，也不呼叫付費服務。韓、日文經英文轉譯，可能損失語意；Argos 目前採逐段翻譯，不能宣稱等同大型語言模型的上下文品質。

本次模型安裝已完成，但新 Rust 管線的實際辨識與翻譯端到端測試尚待執行。不要把「套件已安裝」寫成「翻譯品質已驗證」。

## 暫停時的下一步

1. 適配 `window_manager` 0.7 新版原生視窗 API，修正 Flutter 分析問題。
2. 驗證 Rust 下載、whisper.cpp 與 Argos 實際推論，並測試停止及資源釋放。
3. 完成 Flutter Windows 建置、獨立字幕視窗與 UI 冒煙測試。
4. 補齊跨裝置配對、iOS 接收與原生整合，於 macOS / Xcode 驗證。
5. 補齊一鍵啟動、建置、測試、安裝程式及完整平台支援文件。

目前 `AGENTS.md` 提及的 `scripts/build.ps1`、`scripts/test.ps1` 尚未建立；不要假設它們存在。舊 `scripts/start.ps1` 仍啟動 .NET 原型。
