# 0.1.3：已安裝翻譯模型，直接開 EXE 卻找不到

本次在使用者目前的 Intel 電腦確認：專案 `runtime-data/settings.json` 已有有效 Python、橋接程式、模型路徑，英／日／韓三組模型也存在；直接雙擊 EXE 卻讀取 Windows 應用程式支援目錄的另一份設定，三個翻譯欄位都是空白。因此先前的提示不代表模型沒有下載。

| 啟動方式 | 資料位置 |
| --- | --- |
| setup-offline.ps1 與 start.ps1 的預設 | 專案的 runtime-data |
| 直接雙擊 EXE，未提供 --data-dir | Windows Roaming 下 dev.livecaption/livecaption 的應用程式支援目錄 |

## 新版操作

1. 完全關閉舊版視窗，再開啟 **0.1.3 離線環境連結修正版**。
2. EXE 位於專案內的建置或測試包資料夾時，啟動會自動尋找既有安裝。到「AI 模型 → 免費離線翻譯」，應顯示「已連結離線翻譯檔案」。
3. 若將測試包搬到桌面或其他獨立位置，自動尋找可能無法知道原專案在哪裡。按「連結既有離線翻譯環境」，選擇原專案資料夾，或它的 runtime-data；不需要重新下載模型。
4. 連結完成後，由使用者按「開始翻譯」。連結操作本身不擷取音訊、不執行推論，也不下載檔案。

畫面會列出「目前程式資料位置」，可直接判斷是否正在使用另一份設定。「自動尋找已安裝環境」可在已安裝後重試，不必重啟程式。

## 保留資料與限制

- 連結只更新 offlinePythonPath、offlineBridgePath、offlineModelsPath，不匯入來源的其他偏好、字幕或憑證。
- 目標已有 settings.json 時，先複製為 settings.before-offline-link-時間.json，再保存連結；不刪除原資料。
- 已連結且檔案完整的自訂環境不會被自動覆寫。資料夾存在但沒有 metadata.json／model.bin 的語言套件時，不當成已安裝。
- 自動尋找只查有限的 EXE 上層與資料目錄上層，且要求 LiveCaption 專案的固定結構；不掃描磁碟或任意使用者文件。
- 「已連結」表示本機檔案齊全，套件版本、模型相容性及翻譯品質仍在實際載入／測試時驗證。
- 不變更 Windows DNS、防火牆、SSL、全域 PATH 或安全設定。
- Python 與翻譯模型仍須由各電腦準備。測試包沒有夾帶 Python、模型、設定或字幕資料。

也可以保留原本的一致資料目錄方式：

```powershell
.\scripts\start.ps1 -NoBuild
# 或在測試包資料夾中指定原本的資料目錄：
.\livecaption.exe --data-dir 'D:\你的專案\runtime-data'
```

Windows 本機模型測試與未驗證範圍見 [TESTING.md](TESTING.md)。本版修正資料位置與連結流程，沒有宣稱完成聲音到字幕端到端驗收，也沒有改變既有模型的翻譯品質。
