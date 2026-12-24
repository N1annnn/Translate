# LiveCaption AI 開發規範

- 使用者已明確選擇 Flutter / Dart 共用 UI 與 Rust 共用核心，以 Windows / iOS 共用為優先。新的主要程式位於 apps/livecaption 及 core/livecaption_core。
- 原有 apps/windows、core/LiveCaption.Core、services/LiveCaption.Sync 與 Python 雛形保留作參考，不再擴充 .NET 為主要產品架構，不刪除使用者檔案。
- 預設優先免費本機辨識與離線繁體中文翻譯。雲端需明確同意、API Key、模型價格與預算；測試不得送出真實付費推論。
- 主要類別與方法加入簡短繁體中文註解，說明用途及平台限制。
- 保留 WASAPI、Provider、字幕、SQLite、裝置同步與 UI 的模組邊界。
- 不把未實作功能或測試替身標示成已完成的實際辨識、翻譯或硬體測量。
- 預設不錄製原始音訊；開始、停止、下載與區網監聽必須由使用者明確操作。
- 不修改 DNS、防火牆、SSL 驗證、系統信任憑證或其他全域安全設定。
- API Key 不得硬編碼、明文保存或寫入日誌；測試不讀取使用者憑證。
- 新增套件、模型與引擎只使用官方來源；保存可得的來源、版本、雜湊與授權資訊。
- 先載入 scripts/env.ps1。Flutter / Rust SDK、Cargo、Pub 快取留在 .tools，不修改全域 PATH；Windows C++ 編譯工具與 SDK 如需系統安裝，先取得使用者明確同意。
- 使用 scripts/test.ps1 執行 Rust 及 Flutter 測試，使用 scripts/build.ps1 建置主要產品。舊 .NET 建置只能作歷史參考，不作新架構的通過證據。
- 修改管線、匯出、字典、預算或同步協定時執行對應的功能測試；單純文字或外觀小修不必新增鏡像測試。
- 真實本機模型、WASAPI、UI 及打包測試的原始結果放 artifacts，文件記錄完成、失敗與未驗證範圍。
- Windows 可運作版本優先；iOS 編譯、簽署、ReplayKit 與實機限制不得阻礙 Windows，也不得假裝在 Windows 驗證了 iOS。
