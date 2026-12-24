# 測試狀態

這份文件描述目前進度，沒有以模擬資料冒充實際音訊、翻譯或硬體測試。

## 已驗證

- 本次上傳前重新執行 Rust 核心 13 個功能測試，全部通過：設定保存與限制、損壞設定保留、靜音與分段、Unicode 去重、PCM16 WAV 讀寫、SQLite 字典及歷史、五種字幕匯出、跨工作階段匯出限制、CSV 公式保護，以及實際 C ABI 的配置 / UTF-8 / 釋放契約。
- 測試資料為單元測試專用內容，不代表語音辨識品質或真實效能。
- Flutter / Dart 套件已解析與下載，鎖定檔已保存。
- 免費離線翻譯的套件與英、韓、日所需模型已安裝至本機，不納入 Git。

## 未通過或尚未執行

- Flutter 分析尚未通過，`window_manager` 0.7 API 銜接待修正。
- Flutter Windows 版尚未完成建置與打包。
- 新 Rust 管線的真實 WASAPI、語音辨識、繁體中文翻譯與字幕呈現尚未完成端到端驗證。
- 尚未驗證多螢幕、全螢幕、藍牙裝置切換、長時間運行、異常退出與完整資源釋放。
- iOS 編譯、簽署、ReplayKit、PiP、實機與 App Store 發布均未驗證。
- 主要版本未啟用雲端 Provider，沒有送出真實付費推論。

## 重現核心測試

```powershell
. .\scripts\env.ps1
cargo test -p livecaption_core -- --test-threads=1
```

本機測試產物位於 `artifacts`，原始音訊與使用者憑證不應上傳。
