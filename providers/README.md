# Provider 位置

主要 Flutter / Rust 版本的本機辨識與翻譯 Provider 位於 `core/livecaption_core/src/providers.rs`。

`local/argos_bridge.py` 以 JSON Lines 提供免費離線繁體中文翻譯；`local/install_models.py` 從 Argos 官方索引安裝語言模型。

原有 .NET Provider 保留於 `core/LiveCaption.Core` 作參考。雲端 Provider 尚未移植至主要 Rust 版本，不能以舊版實作代表新版功能已完成。
