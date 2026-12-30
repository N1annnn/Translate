# 韓文即時字幕：研究依據與實作界線

目標是免費本機辨識及白話繁中翻譯，先顯示暫譯，再隨後續內容修正。1 秒是待驗證的整體目標，不能用模型首字時間替代。

| 實際查閱的資料 | 適合借鏡的部分 | 目前採用／保留的限制 |
| --- | --- | --- |
| [Whisper-Streaming 論文（2023）](https://aclanthology.org/2023.ijcnlp-demo.3/)與[程式](https://github.com/ufal/whisper_streaming) | LocalAgreement 比較前後假設的一致部分，兼顧等待與穩定 | 採用持續累積音訊、重辨識與暫稿修訂；**尚未實作論文完整 LocalAgreement 定稿策略**。論文的 3.3 秒結果不是 Intel 韓文的 1 秒證據。 |
| [SimulStreaming 論文（2025）](https://aclanthology.org/2025.iwslt-1.41/)與[程式](https://github.com/ufal/SimulStreaming) | 語音辨識與 LLM 翻譯串接、前文與術語提示、延遲定義 | 保留分階段處理、定稿上下文及術語提示。AlignAtt 需要解碼注意力資料，目前 whisper.cpp HTTP 介面沒有提供，**未宣稱已實作 AlignAtt**。 |
| [OBS LocalVocal 插件](https://github.com/royshil/obs-localvocal) | whisper.cpp 本機辨識、CTranslate2 翻譯、串流音訊管線 | 參考模組分工；未安裝 OBS／插件，未複製 GPL 程式碼，也沒有改掉 Flutter＋Rust 架構。它的存在不能證明目前程式已達同樣品質。 |
| [whisper.cpp v1.9.2 HTTP 原始碼](https://github.com/ggml-org/whisper.cpp/blob/v1.9.2/examples/server/server.cpp) | 真正支援的 audio_ctx、beam_size、best_of 與溫度回退參數 | 用同版官方介面縮短短音訊計算；128／256 視窗在韓文測試出現大量重複，因此撤回，最低採 512；較長音訊增加視窗，超過限制恢復完整視窗。 |
| [HY-MT1.5 官方提示與模型說明](https://huggingface.co/tencent/HY-MT1.5-1.8B) | 韓文直接翻譯繁中、術語介入與上下文翻譯 | 使用已同意下載的官方 Q4_K_M；依官方提示結構調整人名及前文。白話提示不保證語意正確，不用詞語替換掩蓋錯譯。 |
| [SenseVoice 官方專案](https://github.com/QwenAudio/SenseVoice) | 另一種支援韓文的辨識引擎選項 | 僅列為後續比較候選；尚未下載、整合或驗證 Windows／iOS、韓文速度與準確度。 |

## 0.1.4 的具體變更

- HY 直譯常駐於本機回環連線，逐字更新「暫譯」，定稿才進入歷史及完成事件。相同原文的暫譯轉定稿可重用，前文只提交一次。
- 音訊持續累積；約每 320ms 可產生新暫稿，這是**送出機會**，不是每 320ms 都有正確字幕。CPU 忙碌時合併過時暫稿，定稿優先，兩階段均有界。
- 自動 HY 模式以 2.4 秒最大累積視窗、240ms 靜音作分段起點；暫稿先行，手動模式保留設定。尚未接入神經 VAD，音樂仍會干擾。
- 「定稿」指該音訊片段處理完成。連續長句達到視窗上限仍會切段，不保證已等到完整句意，也尚未跨片段回改先前定稿。
- 人名當提示資料，保留韓文原句；助詞邊界避免將「지우지」（不要刪除）誤當成 Jiwoo。邊界規則不是完整韓文形態分析。
- 顯示來源／翻譯模型、分段長度、辨識與翻譯處理時間、排隊時間與首字時間；暫稿合併和定稿過載略過分開計數。
- 明示文字歷史開關，維持預設關閉；不保存音訊。舊紀錄未保存時無法事後復原。

## 測試方法與重現

`tests/fixtures/korean_quality.json` 有 64 筆自行編寫的韓文與參考譯文，包括日常、否定、數字、人名、句尾、短句與長句。參考譯文不是人工認證答案，不能據此宣布真實內容的翻譯正確率。

`scripts/synthesize-korean-tests.ps1` 僅使用已安裝的韓文 SAPI 語音寫入 artifacts；沒有錄音、播放、抓取影片或下載語音。音檔是合成語音，不能替代直播、歌曲背景或多人說話。

先載入 `scripts/env.ps1`，明確執行下列命令可重現已安裝模型測試；不會自動下載或擷取音訊：

```powershell
. scripts/synthesize-korean-tests.ps1
cargo test --release -p livecaption_core --test quality_bench korean_local_models_benchmark -- --ignored --test-threads=1
```

原始逐筆結果位於 `artifacts/quality-latency/`。測量分別記錄模型載入、翻譯首字、首四個漢字、完成時間、整段辨識及 640ms 音訊的早期辨識。短暫稿可能誤辨識或缺語意，不能視為定稿。

## 模型授權與安裝

本機 CPU 與模型已經使用官方來源、固定版本及 SHA-256。HY 模型 revision 為 `265b2e615a7dc9b06c435dc878829ad99a512ba2`，引擎為 llama.cpp `b13810`。完整來源、授權及雜湊保留於模型資料夾的 `source.json`、`License.txt`／`LICENSE`。

Built with Tencent HY。HY 採[官方自訂授權](https://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF/blob/265b2e615a7dc9b06c435dc878829ad99a512ba2/License.txt)，不涵蓋歐盟、英國及韓國。新使用者必須確認授權與地區後按下載。CPU 安裝約 1.13GB 模型＋28MB 引擎；CUDA 額外約 0.8GB，這次沒有下載或在 RTX 3070 實測。

Windows 包不包含 Python、模型或個人設定。iOS 尚未實作這個外部 EXE Provider；不能以 Windows 通過結果宣稱 iOS 已可用。
