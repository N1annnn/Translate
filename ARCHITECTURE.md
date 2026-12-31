# 架構決策

使用者已明確決定以原 TXT 建議的 **Flutter / Dart + Rust** 作為主架構，優先 Windows / iOS 共用。免費本機辨識與本機繁體中文翻譯為優先模式，雲端服務保留為可替換的選用 Provider。

## 模組與邊界

- `apps/livecaption`：單一 Flutter 應用程式，共用資料模型、設定、字典、歷史與字幕呈現。Windows 使用側邊導覽；iPhone 使用底部導覽；iPad 使用依寬度調整的版面。
- `core/livecaption_core`：Rust 音訊分段、字幕上下文與去重、工作階段、Provider、SQLite、模型管理及桌面音訊介面。
- `hardware` 只負責能力查詢、低延遲建議及已安裝檔案選擇；`models` 只在明確安裝命令下載；`engine` 負責自動模式的 CUDA 啟動失敗／CPU 備援。能力快照與實際載入裝置分開顯示，不以偵測代替推論測試。
- `offline` 負責現有翻譯環境的檔案檢查、有限範圍尋找、三欄連結與設定備份。Dart 初始化後才提出連結查詢，Provider 載入模型前共用檢查結果，不將資料夾存在當成模型已準備好。
- Dart / Rust 採穩定 C ABI 與 UTF-8 JSON 請求 / 結果介面；Dart FFI 是 TXT 允許的替代 FFI 方式。介面版本明確、錯誤為結構化回傳，Rust 配置的字串由同一組件釋放。
- Windows WASAPI 保留原生實作；iOS 麥克風、ReplayKit、Keychain 與生命週期須透過公開平台介面接入。Flutter 不會讓 iOS 自動取得 Windows 的系統音訊或跨 App 懸浮能力。
- 字幕傳輸協定與字典 / 歷史格式共用；iOS 優先提供接收 Windows 字幕的模式，其他能力依實際支援狀態明確標示。
- `sync` 提供 TLS 1.3／WSS 傳送與接收，使用 rustls、rcgen 與 tungstenite。配對邀請、來源端核准、逐字暫譯／定稿、撤銷、排隊上限及關閉均有後端；所有監聽與連線須明確命令啟用，初始化不開 socket。0.1.6 的 `sync::vault` 以 Windows CurrentUser DPAPI 保護整筆配對資料，SQLite 交易處理個別授權的保存與撤銷；公開快照只讀快取，不在 160ms 輪詢反覆解密。iOS Keychain 尚未接入。
- 穩定的應用程式 CA 簽發短期來源憑證，接收端只信任配對內的 CA，正常驗證效期、名稱及簽章，不改系統信任清單。已核准裝置需雙方同意才能永久保存，重開後手動開服務及重連。
- 接收字幕使用獨立的 LiveState，主畫面與原生字幕依來源切換；本機音訊 Session、傳送及接收模式有互斥檢查，避免遠端字幕回灌模型或循環轉送。接收不寫 SQLite 歷史，不接受遠端電腦控制指令。
- `sync::dictionary` 提供雙向手動字典批次、單批待確認佇列與送達回覆。傳輸不直接寫字典；`Store` 負責欄位驗證、完整預覽計數、字典版本檢查及單交易合併。以原文／語言／設定檔為主鍵，預設保留本機衝突內容，不刪其他詞彙；單批最多 10000 筆／2 MiB。

## 為何調整既有程式

工作區原有 .NET / WPF 原型。最初延續它可保留已寫好的 Windows 功能，但 WPF 介面無法供 iOS 共用。使用者確認後改採 Flutter / Rust，以符合長期跨平台方向。舊檔案留在原目錄作參考；其建置結果不代表新架構已通過測試。

這是依使用者目標作出的架構選擇，沒有以未執行的效能比較宣稱 Flutter、Rust 或 C# 較快。

## 開發環境限制

已將 Flutter / Rust SDK 安裝於專案 `.tools`，並在取得使用者明確同意後安裝 Microsoft C++ 工具與 Windows SDK。工具鏈、模型與快取不納入 Git。iOS 建置、簽署及實機驗證仍需 macOS / Xcode，不能在目前 Windows 環境宣稱已完成。

Flutter 已接入新版主視窗 API。Windows 懸浮字幕由 Rust 原生 Win32／GDI 專用執行緒繪製，不建立第二個 Flutter engine，與主視窗分別管理生命週期。辨識與翻譯分開執行，過載時取最新工作，原文可先更新；可選 Argos／OpenCC 或 HY 本機直譯與串流暫譯。同步服務在共用字幕狀態之後獨立發送，不改 WASAPI 與 Provider 邊界。Windows 建置、打包與完整實機狀態見 TESTING.md。

## 依據

- [Flutter Windows 建置需求](https://docs.flutter.dev/platform-integration/windows/setup)
- [Flutter iOS 建置需求](https://docs.flutter.dev/platform-integration/ios/setup)
- [Dart C interop](https://dart.dev/interop/c-interop)
- [flutter_rust_bridge](https://cjycode.com/flutter_rust_bridge/)
