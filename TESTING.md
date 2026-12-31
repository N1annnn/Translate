# 測試狀態（0.1.6）

以下區分功能、真正本機翻譯、原生 UI 與尚未驗證的硬體，不用測試替身冒充模型品質或音訊測量。

## 0.1.6 永久配對與字典同步

- 最後完整執行 `scripts/test.ps1 -NativeWindows` 通過：58 個不同 Rust 測試（含原生繪圖及子行程故障／取消）、Flutter analyze 無問題、18 個 Flutter 測試、4 個 Python 橋接測試。原始日誌與去重計數：`artifacts/permanent-sync/verification/final/`。早期介面格式檢查未通過，修正多行條件式與格式後才重跑通過，初輪記錄保留在 `verification/first-pass/`。
- 新增 7 項真正 Windows／localhost 整合測試：DPAPI 保存後重建服務、雙方同意才能保存、撤銷在重建後仍有效、不同來源憑證不取代已保存端點、安全儲存損壞保留、雙向字典與一萬筆傳輸。字典另驗證收到不套用、第二批回報忙碌、保留本機／使用收到內容、重複主鍵及欄位限制、舊預覽拒絕與 SQLite 中途寫入失敗整批回復。
- `scripts/smoke-sync.py` 以兩個獨立核心程式執行產品命令，真實 TLS/WSS、DPAPI 與 SQLite。第一次核准後雙向傳字典，驗證預覽、捨棄與確認合併；兩個程式退出後以相同測試資料目錄重開，再驗證手動重連、來源程式再次重開後仍拒絕已撤銷授權、移除來源。通過記錄：`artifacts/permanent-sync/process-20261231-104738-e0e9bc5c/summary.json`；沒有擷取音訊、載入模型、寫字幕歷史或付費請求。
- 新介面測試使用替身，驗證已記住裝置不自動重連、明確按鈕操作、字典預覽不套用、確認後才合併、取消／捨棄、舊預覽錯誤及 420px 窄畫面。這些不冒充真正雙機或模型效能測試。
- `scripts/build.ps1` Windows Release 建置通過。Release 核心再以兩個獨立程式重跑相同命令流程，配對、雙向字典、退出重開、端點更新、撤銷與移除均通過，核心版本 0.1.6；記錄：`artifacts/permanent-sync/process-20261231-110259-ab8d3d95/summary.json`。這是命令功能驗證，未量測音訊或模型速度。
- 封裝後以 `scripts/smoke-ui.ps1` 在獨立資料目錄啟動：11 頁、核心 0.1.6、退出碼 0，錯誤陣列為空，音訊擷取／監聽／接收均為 false。原始結果：`artifacts/device-sync/ui-20261231-110939-dce84a78/summary.json`。另以獨立視窗實際檢視主畫面、永久配對、接收欄位、字典同步與關於頁面，確認新版本文字與排版後正常關閉（0）；記錄：`artifacts/permanent-sync/visual-20261231-144314/visual-review.json`。未在視窗中啟動錄音、配對或傳送資料。

操作見 [PERMANENT-SYNC.md](PERMANENT-SYNC.md)。兩台 Windows 真實區網、長時間斷線、iOS Keychain／編譯／簽署／實機仍待驗收；真人韓文語意品質與 1 秒端到端目標不由本輪測試推定通過。

## 0.1.5 裝置連線

- `scripts/test.ps1 -NativeWindows` 通過，另針對最後的接收與加入邊界補跑 `sync_tests`：共 51 個不同 Rust 測試通過，Flutter analyze 無問題與 13 項 Flutter 測試、Python 橋接 4 項通過。原始日誌與去重計數：`artifacts/device-sync/verification-20261231-094033/`。
- 7 項同步測試使用真正 localhost TLS/WSS socket 與自行建立的字幕資料。涵蓋人工核准、邀請單次使用／替換、拒絕、憑證不符、暫譯修訂、定稿去重、核准前內容不補送、撤銷後重連失敗、取消及關閉。沒有使用真實音訊、付費推論或區網位址監聽。
- 真正核心命令驗證接收端沒有模型也可接收；即使本機歷史設定為開啟，接收內容仍不寫入 SQLite。初始化不監聽、錯誤的公網／萬用位址及連接埠不開啟服務，shutdown 清理本服務 socket。
- 首次兩個 TLS 配對測試逾時；確認 Windows 接受的 socket 繼承非阻塞模式後，改用明確的限時阻塞 I/O，重測通過。記錄：`artifacts/device-sync/implementation-notes.json`，沒有把初次失敗當成通過。
- 新介面測試使用替身，驗證開啟頁面不開服務、產生邀請／核准須分別操作、接收畫面不啟動本機模型，以及窄畫面等待核准狀態。這些不當作 iOS 實機或真正網路測量。
- 初輪 Windows 實際 GUI 檢查通過 11 頁、退出 0，沒有音訊擷取、監聽或接收。原始記錄：`artifacts/device-sync/ui-20261231-095249-ea11e68a/`。最後修正版的建置及打包檢查另記錄於同資料夾下後續時間目錄。
- 最後修正版 `scripts/build.ps1` Windows Release 通過；打包程式再跑 `scripts/smoke-ui.ps1`，11 頁、核心 0.1.5、退出 0，音訊擷取／監聽／接收均為 false。記錄：`artifacts/device-sync/ui-20261231-100236-0da88b3b/`。實際主畫面及新「裝置連線」頁亦已檢視；沒有自動開啟服務。

操作與限制見 [DEVICE-SYNC.md](DEVICE-SYNC.md)。待驗證範圍：另一台 Windows、實際區網／防火牆授權、網路中斷與長時間行為、iOS 編譯／簽署／區網權限及實機。原韓文語意品質與 1 秒端到端目標仍維持 0.1.4 的未驗證範圍。

## 0.1.4 白話直譯與暫譯修訂

- `scripts/test.ps1 -NativeWindows` 全部通過：Rust 42 項一般測試＋原生繪圖及子行程故障／取消 2 項，共 44 項；Flutter analyze 無問題與 10 項測試；Python 翻譯橋接 4 項。測試涵蓋暫稿／定稿優先、串流格式與截斷、取消、助詞邊界、明確下載與授權、環境連結備份及定稿事件不重送。原始記錄：`artifacts/tests/`。
- 真正本機模型完成 64 筆韓文文字直譯、64 筆合成韓文辨識、新舊同樣 12 句辨識比較與 12 筆 640ms 不完整音訊辨識。原始逐筆內容、首字／首四漢字／完成時間保留於 `artifacts/quality-latency/korean-64.json`。
- 第一輪小聲學視窗出現嚴重重複；比較 128／256／512 視窗後撤回過小設定。第一輪失敗結果與比較仍保留在 `korean-64-first-pass.json`、`acoustic-grid.json`，沒有只保留成功案例。
- 使用 Microsoft Heami 本機合成音訊，沒有錄製使用者或系統音訊、播放聲音、抓取影片。參考翻譯自行編寫，未經人工認證；結果**沒有**通過真人直播品質或 1 秒端到端驗收，仍有已知語意錯譯與人名問題。
- 本機模型來源、雜湊與授權已保存。僅安裝 CPU 直譯引擎，沒有下載／量測另一台 RTX 3070 的 CUDA 直譯引擎；GPU 選擇的單元測試是決策替身。
- 目前電腦的 runtime-data 與雙擊 EXE 使用的設定均先備份，再套用已同意的 HY 模型及韓文即時設定；保留文字歷史開關與其他偏好。記錄：`artifacts/quality-latency/settings-applied.json`。不開始音訊。
- `scripts/build.ps1` 完成 0.1.4 Windows Release 建置。真正主畫面已檢視，顯示韓文／HY-MT、本機模式、已停止與關閉的文字歷史。工具點擊導覽遇到快取元素／截圖目標錯誤，沒有宣稱滑鼠互動已驗證。
- 真正 Release CLI 在另一資料目錄成功尋找現有 HY 檔案，備份與原設定位元組一致、保留核心支援的其他偏好，未啟動音訊或下載。記錄：`artifacts/quality-latency/core-link-20261230-165210/summary.json`。
- `scripts/package.ps1` 依 CMake 清單封裝；打包版本以獨立資料目錄執行 `--ui-smoke`，11 頁渲染、原生字幕視窗獨立性／隱藏後主視窗存活及正常退出（0）通過，HY 檔案已連結，沒有擷取音訊。記錄：`artifacts/quality-latency/packaged-ui-20261230-165338/summary.json`。不包含模型、Python、設定與字幕資料。

實測數字與已知限制見 [QUALITY-0.1.4.md](QUALITY-0.1.4.md)，論文及開源依據見 [REALTIME-RESEARCH.md](REALTIME-RESEARCH.md)。以下舊版結果保留作歷史，不當成新版未測能力的證據。

## 0.1.3 離線環境連結

- 已確認目前電腦的專案 runtime-data 三個翻譯路徑完整、三組模型存在；雙擊 EXE 使用的應用程式支援目錄設定卻是空白。先備份該設定，再只更新 offlinePythonPath、offlineBridgePath、offlineModelsPath，事後核對沒有改動其他偏好。記錄：`artifacts/offline-link/current-host-repair.json`。
- Rust 33 個整合測試與 3 個子行程／回應／原生繪圖測試通過，共 36 項。新增 6 項涵蓋不同資料目錄自動連結、備份與偏好／歷史保留、自訂環境保留、空模型目錄、搬移後舊絕對路徑及核心啟動前檢查。
- 真正英／日／韓六句文字翻譯流程通過，沒有下載模型、擷取音訊或付費請求。當時同時有 Windows 編譯，耗時受 CPU 負載影響，不用於效能比較；韓文仍有已知錯譯，未通過語意品質驗收。記錄：`artifacts/offline-link/translation-smoke.json`。
- Windows 0.1.3 Release 建置成功。首次將 test.ps1 與 build.ps1 併行，Flutter 原生外掛共用鎖超過五分鐘而使測試逾時；已改為建置完成後單獨執行測試，保留原始記錄 `artifacts/offline-link/flutter-lock-timeout.log`。
- 單獨重跑 `scripts/test.ps1 -NativeWindows` 全部通過：Rust 36 項、Flutter analyze 無問題與 8 項 Flutter 測試、Python 4 項。新增介面測試確認啟動查詢、選資料夾只連結、取消選擇不改設定，沒有啟動擷取或下載。
- 真正 0.1.3 GUI 以另一個工作區資料目錄與空白翻譯欄位啟動，成功連結現有 3 個套件；11 頁渲染、退出 0，備份雜湊與原設定相符，偏好保留，來源設定未改，也沒有擷取音訊。記錄：`artifacts/offline-link/ui-20261229-144634/summary.json`。
- 交付測試包的 15 個檔案 SHA-256 核對相符；在另一個空白設定目錄重跑相同 GUI 流程，仍自動連結 3 個套件，備份／偏好核對通過，退出 0。記錄：`artifacts/offline-link/packaged-ui-20261229-144935/summary.json`。ZIP 不含 Python、模型、設定或字幕資料。

使用方式見 [OFFLINE-LINK.md](OFFLINE-LINK.md)。能力與路徑檢查不代表完整音訊辨識／字幕端到端驗收；RTX 3070、iOS 與原報另一台約 10 秒退出仍需實機重測。

## 0.1.2 硬體自動設定

- `scripts/test.ps1 -NativeWindows` 最後完整執行通過：Rust 27 個整合測試與 3 個回應／子行程／原生繪圖測試，共 30 項；Flutter analyze 無問題，6 項 Flutter 測試通過；Python 橋接 4 項通過。
- 新增決策測試涵蓋 CPU／模擬 RTX 3070、舊驅動、顯存不足、換電腦重新選引擎與相對路徑、缺少 CUDA 的 CPU 選擇、缺模型、手動設定保留及核心查詢不啟動下載／音訊。GPU 與假模型檔案為測試替身，不是 GPU 或辨識實測。
- 本機真正 Driver／Windows API 查詢得到 Core 7 150U、12 個邏輯執行緒、16890322944 bytes RAM、沒有 NVIDIA CUDA 驅動。選 CPU／tiny、CPU INT8 翻譯、4 執行緒、1.5 秒分段／0.35 秒靜音；沒有下載模型或推論。原始資料：`artifacts/hardware-auto/local/hardware-report.json`。
- 0.1.2 Windows Release 建置成功。真正 GUI 渲染 11 頁、載入新核心、顯示硬體方案，字幕隱藏後持續運作並退出 0；沒有擷取音訊。原始結果：`artifacts/hardware-auto/ui-20261228-112820/summary.json`。
- 交付用測試包依本次 CMake 安裝清單收集 15 個檔案，沒有納入舊版已停用的字幕外掛；逐檔 SHA-256 核對後，打包目錄的相同 GUI 測試通過，11 頁、退出 0、未擷取音訊。結果：`artifacts/hardware-auto/packaged-ui-20261229-131841/summary.json`。ZIP 不含 Python、模型或個人設定。

初次 Flutter 原生資產編譯長時間無輸出，曾中止後重跑，記錄在 `artifacts/hardware-auto/restricted-native-assets.log`；後續確認為 C++ 編譯工作。新增開關測試曾因測試替身誤用 Map<String,bool> 而失敗，修正為動態設定格式後完整通過。沒有把失敗或替身當成實際 GPU 推論證據。

本次沒有在 RTX 3070 實機驗證 CUDA 引擎啟動失敗後的 CPU 接替、GPU 使用率或效能；只驗證備援選擇與設定。音訊端到端、原報另一台約 10 秒退出仍待重測。設定與操作見 [HARDWARE-AUTO.md](HARDWARE-AUTO.md)。

## 0.1.1 基線已通過

- Rust 20 個整合測試，加上有界回應讀取、真正 Python 子行程故障／取消、真正隱藏 Win32 繪圖／GDI 資源釋放，共 23 項。
- Flutter analyze 無問題，4 個測試驗證原文／譯文更新、重送保護、快速連按、真正 isolate 載入失敗與安全關閉。
- Python 橋接 4 項測試涵蓋有界 Unicode 分句、已安裝模型最短路徑、模擬 CUDA 失敗回退及明確 CUDA 失敗回報。模擬 GPU 不等於 GPU 實機驗證。
- 已下載的官方英／日／韓模型實際執行 6 句文字翻譯，檢查協定、非空中文回覆、退出碼與時間；不是語意品質驗收。
- Windows Release 0.1.1 建置成功。
- 單 Flutter engine＋Rust 原生字幕，連續 3 輪實際 GUI 測試通過。每輪渲染 11 個頁面、載入真實核心，確認不同 HWND、原生字幕隱藏後主程式狀態維持至少 12 秒，最後正常退出（0）。無擷取或推論。

原始記錄：artifacts/tests、artifacts/build、artifacts/latency-fix/translation-smoke.json、artifacts/ui-native-repeat-20261228-104749/summary.json。SDK、模型及這些本機產物不納入 Git。

## 重現與觀察到的退出

本機使用雙 Flutter engine 懸浮視窗時，可重現 flutter_windows.dll 的 0xC0000005。0.1.1 最終版本將 Windows 懸浮字幕改為 Rust 原生視窗，移除 desktop_multi_window；三輪相同 UI 啟閉路徑已通過。主介面仍為 Flutter，辨識與翻譯仍為共用 Rust 核心。

這不表示已找到另一台原報退出的相同原因：另一台當時執行版本未知，尚未取得故障紀錄。需要以目前 0.1.2 在該機重測。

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

目前硬體自動設定見 [HARDWARE-AUTO.md](HARDWARE-AUTO.md)；前版穩定性與翻譯觀察見 [FIXES-0.1.1.md](FIXES-0.1.1.md)。
