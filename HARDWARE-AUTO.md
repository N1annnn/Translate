# 0.1.2 硬體自動設定

0.1.3 若遇到已安裝模型但直接開 EXE 找不到的情況，請看 [離線環境連結](OFFLINE-LINK.md)。以下硬體選擇規則維持不變。

「AI 模型」與「效能監控」新增「依硬體自動選擇引擎與低延遲設定」。預設開啟，舊設定未提供此欄位時也會啟用；關閉後保留手動設定。啟動程式、開始翻譯前及按「重新偵測硬體」時查詢，輪詢畫面不反覆載入驅動。

| 環境 | 辨識建議 | 翻譯 | 最大分段／靜音 | CPU 執行緒 |
| --- | --- | --- | --- | --- |
| Core 7 150U／Intel 內顯，或沒有可用 CUDA | CPU／tiny | CPU INT8 | 1.5／0.35 秒 | 邏輯執行緒的一半，1–4；低記憶體上限 2 |
| 5600X／32 GB／RTX 3070，驅動符合條件 | CUDA／base | 自動，翻譯 GPU 失敗可回 CPU | 1.0／0.25 秒 | 2 |

兩者等待佇列上限 2，過載時取最新片段，可能略過內容。重疊為 CPU 0.2 秒／CUDA 0.15 秒。這些是起始設定，未以特定硬體的完整音訊基準最佳化，不保證固定延遲；分段等待本身也算總延遲。CPU 通常比 RTX 3070 CUDA 辨識慢，tiny 較省運算，但準確度可能低於 base。

## 使用

1. 更新並啟動 0.1.2 Flutter／Rust 版。
2. 到「AI 模型」確認自動設定開啟，查看 CPU、記憶體、CUDA 裝置、硬體建議與目前啟動設定。
3. 按「安裝自動建議與 CPU 備援」。CPU 機下載 CPU／tiny；CUDA 機會先準備 CPU／tiny 備援，再下載 CUDA／base。CUDA 官方引擎約 640 MiB，另計模型與 CPU 備援；只在按下安裝後連網，沿用官方 SHA-256 檢查。
4. 免費離線翻譯仍須先執行 `scripts/setup-offline.ps1 -SkipSpeech`，或沿用該電腦已安裝的 Python／翻譯模型。
5. 由使用者按「開始翻譯」。此時才載入推論引擎，準備好後擷取音訊。偵測與開啟畫面本身不下載、不錄音、不送付費請求。

已安裝的建議模型優先使用；尚未下載時，可暫用既有 tiny／base，不會在自動模式沿用 medium／large。資料目錄內的辨識路徑保存為相對路徑，換電腦後重新選擇；Python 路徑仍須於各電腦準備。

缺少 CUDA 引擎時先選 CPU，並清楚提示安裝。自動模式下 CUDA 引擎啟動失敗，若 CPU 備援齊全，當次工作階段改用 CPU，畫面顯示回退原因；沒有備援則回報缺少檔案。明確選擇手動 CUDA 時保留錯誤，不偷偷更換。推論已開始後的引擎故障仍會停止並回報，沒有假裝可無縫恢復。

手動模式可選模型、引擎、翻譯裝置與效能參數；重新偵測不覆寫這些值。變更硬體設定須先停止並等待下載結束。

## 偵測依據與限制

- Windows 以 `GlobalMemoryStatusEx` 取得實體記憶體、唯讀登錄值取得 CPU 名稱。只從 System32 載入 NVIDIA `nvcuda.dll`，不依賴 nvidia-smi 或額外安裝 CUDA Toolkit，不改全域 PATH。[Microsoft 載入規則](https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-loadlibraryexw)
- 以 CUDA Driver API 初始化及列舉裝置名稱、顯存、compute capability、驅動支援的 CUDA 版本。驅動 API 版本不表示 Toolkit 已安裝，也不表示 whisper.cpp 或 CTranslate2 推論已成功。[NVIDIA 版本 API](https://docs.nvidia.com/cuda/archive/12.4.0/cuda-driver-api/group__CUDA__VERSION.html)
- 自動模式對固定 CUDA 12.4 引擎採保守條件：Windows、驅動回報至少 12040、compute capability 至少 5、顯存至少 2 GiB。不是官方最低需求的完整判定，也不是性能保證；舊驅動、初始化失敗或查詢不足時先用 CPU，不自動安裝或更新驅動。
- 本次載入引擎與翻譯裝置顯示在畫面。CUDA 引擎能啟動仍不等於量到 GPU 使用率；不虛報 GPU 性能。
- Intel／AMD GPU 加速及 iOS 硬體加速沒有接入這項 Windows 引擎功能。

## 檢查

```powershell
. .\scripts\env.ps1
.\scripts\test.ps1 -NativeWindows
.\scripts\build.ps1
# 只查能力並寫報告，沒有推論、音訊或下載：
cargo run -p livecaption_core --bin livecaption_cli -- --hardware-report --data-dir artifacts/hardware-auto/local
```

真實本機結果放 `artifacts/hardware-auto`。能力決策測試中的 RTX 3070 與假模型檔案都是測試替身，不是另一台 GPU 的實測。實際測試結果與尚未驗證範圍見 [TESTING.md](TESTING.md)。
