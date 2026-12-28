# 測試狀態（0.1.1）

以下區分功能、真正本機翻譯、原生 UI 與尚未驗證的硬體，不用測試替身冒充模型品質或音訊測量。

## 本輪通過

- Rust 20 個整合測試，加上有界回應讀取、真正 Python 子行程故障／取消、真正隱藏 Win32 繪圖／GDI 資源釋放，共 23 項。
- Flutter analyze 無問題，4 個測試驗證原文／譯文更新、重送保護、快速連按、真正 isolate 載入失敗與安全關閉。
- Python 橋接 4 項測試涵蓋有界 Unicode 分句、已安裝模型最短路徑、模擬 CUDA 失敗回退及明確 CUDA 失敗回報。模擬 GPU 不等於 GPU 實機驗證。
- 已下載的官方英／日／韓模型實際執行 6 句文字翻譯，檢查協定、非空中文回覆、退出碼與時間；不是語意品質驗收。
- Windows Release 0.1.1 建置成功。
- 單 Flutter engine＋Rust 原生字幕，連續 3 輪實際 GUI 測試通過。每輪渲染 11 個頁面、載入真實核心，確認不同 HWND、原生字幕隱藏後主程式狀態維持至少 12 秒，最後正常退出（0）。無擷取或推論。

原始記錄：artifacts/tests、artifacts/build、artifacts/latency-fix/translation-smoke.json、artifacts/ui-native-repeat-20261228-104749/summary.json。SDK、模型及這些本機產物不納入 Git。

## 重現與觀察到的退出

本機使用雙 Flutter engine 懸浮視窗時，可重現 flutter_windows.dll 的 0xC0000005。0.1.1 最終版本將 Windows 懸浮字幕改為 Rust 原生視窗，移除 desktop_multi_window；三輪相同 UI 啟閉路徑已通過。主介面仍為 Flutter，辨識與翻譯仍為共用 Rust 核心。

這不表示已找到另一台原報退出的相同原因：另一台當時執行版本未知，尚未取得故障紀錄。需要以 0.1.1 在該機重測。

啟動 GUI 測試使用 Hidden，主視窗可見性可能一開始就是 false；測試比對隱藏字幕前後狀態一致與獨立 HWND，不把這個起始狀態誤判為閃退。此測試不驗收肉眼顯示品質、滑鼠操作、全螢幕或語音端到端。

## 文字翻譯時間與品質

目前連線環境為 Core 7 150U／約 16 GB／Intel 內顯。使用 2 個 CPU 執行緒，初始化觀察到約 0.56–0.91 秒；第二句短句約 32–172 ms，首次使用該語言模型另有數百毫秒載入。舊流程初始化曾約 16.7 秒。這是小樣本與不同系統負載的觀察，不是嚴格基準，也不是聲音到字幕完整延遲。

韓文測試句仍出現明顯錯譯；英／日／韓流程能回覆不代表翻譯品質通過。韓／日經英文轉譯有語意損失。

## 尚未驗證

- 使用者另一台 Ryzen 5 5600X／32 GB／RTX 3070／Win11 的實際 GPU 相容性、效能與原報約 10 秒退出。
- 真實 WASAPI、whisper.cpp、文字翻譯與字幕呈現的完整音訊端到端測試。未自動擷取使用者音訊或下載額外辨識模型。
- 多螢幕不同 DPI、全螢幕、藍牙裝置切換、長時間持續運作與完整異常矩陣。
- iOS 編譯、簽署、ReplayKit、PiP、實機、跨裝置同步與發布安裝程式。

主要版本不啟用雲端 Provider，沒有送出付費推論。

## 指令

```powershell
. .\scripts\env.ps1
.\scripts\test.ps1 -NativeWindows
python tests/local_translation_smoke.py
.\scripts\build.ps1
.\scripts\diagnose.ps1
```

另一台操作與 GPU 選擇見 [FIXES-0.1.1.md](FIXES-0.1.1.md)。
