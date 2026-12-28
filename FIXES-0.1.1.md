# 0.1.1 低延遲與穩定性修正

此版仍為開發版本；原報另一台開始翻譯約 10 秒退出的原因，尚無該機故障紀錄，不能宣稱已根除。

## 具體變更

- 辨識與翻譯分開執行，主畫面先顯示原文，再補上譯文；懸浮視窗保留最新完成譯文，避免持續的新原文遮住譯文。
- 等待佇列有上限，恢復處理時取最新片段並統計略過數，避免延遲一路累積。過載時可能略過內容。
- 新設定預設 1.5 秒分段、0.35 秒靜音；既有設定保留，停止後可按「效能監控 → 套用低延遲設定」。
- 保留 Argos 官方翻譯模型與 tokenizer，直接以 CTranslate2 執行 CPU INT8，省去不參與翻譯的 Torch／Stanza 載入。
- 固定 beam=2；更激進的 beam=1 實測出現日文重複輸出且變慢，未採用。短句分句與解碼有長度上限。
- 翻譯等待可取消且有逾時；子行程退出、異常回應及背景錯誤會回報並停止當次工作階段。
- 主視窗使用原生通道綁定 HWND；Windows 懸浮字幕由 Rust／Win32／GDI 專用執行緒提供，避免第二個 Flutter engine 的原生退出路徑。透明、置頂、滑鼠穿透、字型與位置設定由共用設定管理。
- 「關於程式」顯示 Flutter／Rust、0.1.1 與建置識別；舊 .NET 原型仍保留。

## Windows 使用方式

```powershell
. .\scripts\env.ps1
.\scripts\restore.ps1
.\scripts\setup-offline.ps1 -SkipSpeech
.\scripts\test.ps1
.\scripts\build.ps1
.\scripts\start.ps1 -NoBuild
```

restore 使用指向本專案 .tools/pub-cache 的 NTFS junction，處理一般使用者的外掛連結需求，不更動 Developer Mode 或系統權限。受限沙箱若也阻擋 junction，透過正常權限機制重跑。系統 C++ 工具安裝仍需另外明確同意。完整檢查可用 test.ps1 -NativeWindows，包含真正的隱藏原生視窗繪圖／資源測試。

start.ps1 已切換為 Flutter／Rust，舊 .NET 請用 start-legacy.ps1。啟動本身不擷取音訊；使用者設定模型後，才按「開始翻譯」。

## Ryzen 5 5600X／32 GB／RTX 3070 重測

1. 確認使用 0.1.1 Flutter／Rust 版。
2. 在「AI 模型」選 NVIDIA CUDA 12.4 引擎與 base 模型，再按安裝。CUDA 官方 ZIP 約 640 MiB，另計辨識模型；核對官方 SHA-256 後解壓，不安裝驅動。
3. 翻譯裝置可先選「自動」。既有 CUDA 依賴可用時選 GPU，載入或推論出錯時回 CPU；「本次翻譯裝置」顯示選用結果。明確選 CUDA 時，依賴不足會回報錯誤。
4. 已知語言可直接選英文／日文／韓文，再套用低延遲設定。
5. 由使用者開始翻譯，確認超過原先約 10 秒的時間點，並持續觀察原文、譯文更新與略過數。停止後再開始，確認來源與子行程均可釋放。

官方 CUDA 引擎目錄可加入本 Python 子行程的 DLL 搜尋位置，不修改全域 PATH。GPU 偵測與回退邏輯不代表已完成 RTX 3070 實機測試；CTranslate2 的相容 CUDA 執行依賴仍需該機確認。

## 實測範圍與限制

目前連線電腦為 Core 7 150U、約 16 GB、Intel 內顯；不是使用者提供的 RTX 3070 電腦。

同一批測試短句、2 個 CPU 執行緒，舊翻譯初始化曾約 16.7 秒，新流程約 0.56–0.91 秒；新流程第二句約 32–172 ms，首次使用各語言模型另含約數百毫秒載入。這些是不同當下系統負載的小樣本觀察，並非控制負載的嚴格基準，也不含聲音分段、辨識與畫面呈現。

英／日／韓轉繁中的程式流程可回覆；韓文測試句仍出現明顯錯譯，不能把非空中文回覆當成品質驗收。韓／日經英文轉譯仍有品質損失。

## 故障診斷

```powershell
.\scripts\diagnose.ps1
# 若資料不在預設 runtime-data：
.\scripts\diagnose.ps1 -DataDirectory 'D:\LiveCaptionData'
```

結果位於 artifacts/diagnostics。包含 CPU／記憶體／顯示卡、NVIDIA 驅動資訊（可取得時）、效能設定、Windows 故障碼及近期 session 診斷。原生退出另盡力記錄 exception、模組名稱及偏移，不保存記憶體傾印。沒有讀取字幕歷史、音訊或憑證，也不自動擷取。

單獨重測已下載的翻譯模型：`python tests/local_translation_smoke.py`。結果位於 artifacts/latency-fix/translation-smoke.json；測試自備短句，不讀使用者字幕。

## 官方依據

- [CTranslate2 量化](https://opennmt.net/CTranslate2/quantization.html)
- [CTranslate2 效能設定](https://opennmt.net/CTranslate2/performance.html)
- [CTranslate2 執行依賴](https://opennmt.net/CTranslate2/installation.html)
- [whisper.cpp v1.9.2 官方引擎](https://github.com/ggml-org/whisper.cpp/releases/tag/v1.9.2)
- [whisper.cpp 引擎授權（MIT）](https://github.com/ggml-org/whisper.cpp/blob/v1.9.2/LICENSE)
- [window_manager 原生 API](https://pub.dev/packages/window_manager)
