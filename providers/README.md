# Provider 位置

主要 Flutter / Rust 版本的本機辨識與翻譯 Provider 位於 `core/livecaption_core/src/providers.rs`。

`local/argos_bridge.py` 以 JSON Lines 提供免費離線繁體中文翻譯；`local/install_models.py` 從 Argos 官方索引安裝語言模型。

0.1.1 保留官方 Argos 模型與 tokenizer，直接使用 CTranslate2 INT8／CUDA 推論，不載入不參與翻譯的 Torch／Stanza；CPU／CUDA、自動回退、逾時與實測限制見主目錄 FIXES-0.1.1.md。Windows 原生字幕另位於 core/livecaption_core/src/native_overlay.rs，不建立第二個 Flutter engine。

原有 .NET Provider 保留於 `core/LiveCaption.Core` 作參考。雲端 Provider 尚未移植至主要 Rust 版本，不能以舊版實作代表新版功能已完成。
