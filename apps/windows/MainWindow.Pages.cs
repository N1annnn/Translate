using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using LiveCaption.Core;
using LiveCaption.Windows.Native;
using Microsoft.Win32;

namespace LiveCaption.Windows;

/// <summary>主介面各功能頁，資料來源都來自實際設定、資料庫或平台能力。</summary>
public sealed partial class MainWindow
{
    private CancellationTokenSource? _downloadToken;

    /// <summary>即時頁以操作、波形、字幕為主，不加入無意義展示資料。</summary>
    private void LivePage()
    {
        _page.Children.Add(Label("聽懂當下，保留每一句的意思。", 16));
        var bar = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 8, 0, 12) };
        _startButton = Button(_captureToken is null ? "▶  開始翻譯" : "■  停止翻譯", ToggleAsync, true); bar.Children.Add(_startButton);
        bar.Children.Add(Button("字幕外觀", () => _navigation.SelectedIndex = 3)); _page.Children.Add(bar);
        _page.Children.Add(Label($"音訊：{(_settings.AudioDeviceId == "default" ? "跟隨系統輸出" : "指定輸出裝置")}  ·  來源：{_settings.SourceLanguage} → 繁體中文（台灣）", 13));
        _page.Children.Add(Label($"辨識：{_settings.SpeechProvider}   翻譯：{(_settings.TranslationProvider == "source" ? "僅辨識原文" : _settings.TranslationProvider)}   模式：{_settings.PerformanceMode}", 13));
        _wave.Height = 100; _wave.Margin = new Thickness(0, 18, 0, 20); _page.Children.Add(_wave);
        Check("顯示桌面字幕", _settings.OverlayEnabled, value => { _settings.OverlayEnabled = value; if (!value) _overlay.Clear(); });
        _page.Children.Add(Label(_settings.CloudConsent ? "雲端功能依所選模式傳送音訊或辨識文字；可隨時停止。" : "尚未允許雲端傳輸。可使用本機辨識及離線翻譯。", 12));
        _page.Children.Add(_liveCaptions); RenderLiveCaptions();
    }

    /// <summary>原文與譯文分開排版，只繪製最近十段。</summary>
    private void RenderLiveCaptions()
    {
        _liveCaptions.Children.Clear();
        if (_recent.Count == 0) { _liveCaptions.Children.Add(Label("字幕會在開始擷取、辨識及翻譯後顯示。\n首次使用請先到「AI 模型」設定辨識引擎。", 15)); return; }
        foreach (var caption in _recent.TakeLast(10).Reverse())
        {
            var row = new StackPanel { Margin = new Thickness(0, 8, 0, 14) };
            var source = Label($"{TimeSpan.FromSeconds(caption.StartSeconds):hh\\:mm\\:ss}   {caption.Source}", 13); source.Opacity = .65; row.Children.Add(source);
            var translated = Label(caption.Translation, 20); translated.FontWeight = FontWeights.SemiBold; row.Children.Add(translated);
            _liveCaptions.Children.Add(row);
        }
    }

    /// <summary>播放端點清單只使用 WASAPI，選項不包含麥克風。</summary>
    private void AudioPage()
    {
        _page.Children.Add(Label("擷取 Windows 正在播放的音訊，不需要讓麥克風收錄喇叭。切換來源設定於下次開始時生效。"));
        try
        {
            var devices = WasapiCapture.GetDevices();
            Choice("音訊輸出裝置", devices.Select(d => (d.Id, d.Name)).ToArray(), _settings.AudioDeviceId, x => _settings.AudioDeviceId = x);
            if (devices.Count == 1) _page.Children.Add(Label("沒有可用的音訊輸出端點；請檢查 Windows Audio 服務與裝置連線。"));
        }
        catch (Exception e) { _page.Children.Add(Label("目前無法列舉音訊裝置：" + e.GetType().Name)); }
        _page.Children.Add(Button("重新整理裝置", () => ShowPage(1)));
        _page.Children.Add(Label("跟隨系統預設：偵測輸出裝置 ID 改變後重新開啟。指定裝置：中斷後持續嘗試同一端點。", 13));
        _page.Children.Add(Label("指定應用程式擷取：尚未實作。當前版本擷取所選輸出裝置的整體播放音訊。", 13));
        _page.Children.Add(Label("背景音樂及多人同時說話仍可能降低辨識品質；目前前置篩選使用能量門檻，尚未整合專用神經 VAD。", 13));
    }

    /// <summary>引擎、API 憑證與模型下載均連接實際 Provider。</summary>
    private void ModelsPage()
    {
        _page.Children.Add(Label("本機辨識由常駐 whisper.cpp 引擎提供。模型與執行環境需先下載或選取本機檔案；不會在背景自動下載。"));
        Choice("辨識引擎", [("local", "whisper.cpp（本機）"), ("openai", "OpenAI（分段 WAV）"), ("realtime", "OpenAI Realtime（分段提交）")], _settings.SpeechProvider, x => _settings.SpeechProvider = x);
        Choice("翻譯引擎", [("openai", "OpenAI 翻譯（文字上雲）"), ("local", "Argos 離線翻譯（需另裝語言模型）"), ("source", "僅辨識原文（不翻譯）")], _settings.TranslationProvider, x => _settings.TranslationProvider = x);
        Choice("來源語言", [("auto", "自動辨識"), ("ko", "韓文"), ("ja", "日文"), ("en", "英文"), ("zh", "中文"), ("fr", "法文"), ("de", "德文"), ("es", "西班牙文")], _settings.SourceLanguage, x => _settings.SourceLanguage = x);
        var server = Field("whisper-server.exe 路徑", _settings.LocalServerPath, x => _settings.LocalServerPath = x);
        _page.Children.Add(Button("選取引擎", () => PickFile(server, "執行檔|whisper-server.exe|EXE|*.exe")));
        var model = Field("GGML 辨識模型路徑", _settings.LocalModelPath, x => _settings.LocalModelPath = x);
        _page.Children.Add(Button("選取模型", () => PickFile(model, "GGML 模型|*.bin")));
        string selected = "tiny";
        Choice("下載模型（多語言）", ModelManager.Models.Select(x => (x, x)).ToArray(), selected, x => selected = x);
        _page.Children.Add(Button("下載並驗證模型", async () =>
        {
            await DownloadOperationAsync(async (manager, progress, token) => { _settings.LocalModelPath = await manager.DownloadModelAsync(selected, progress, token); model.Text = _settings.LocalModelPath; });
        }));
        _page.Children.Add(Button("安裝官方 CPU 引擎", async () =>
        {
            await DownloadOperationAsync(async (manager, progress, token) => { _settings.LocalServerPath = await manager.InstallRuntimeAsync(progress, token); server.Text = _settings.LocalServerPath; });
        }));
        _page.Children.Add(Button("取消下載", () => _downloadToken?.Cancel()));
        _page.Children.Add(Label("CPU 建議先試 tiny／base。GPU 取決於選用的 whisper.cpp 發布及驅動，目前未自動安裝 CUDA 或 DirectML。", 12));
        Field("雲端分段辨識模型（依官方文件）", _settings.CloudSpeechModel, x => _settings.CloudSpeechModel = x.Trim());
        Field("Realtime 模型（目前 gpt-live-transcribe）", _settings.RealtimeModel, x => _settings.RealtimeModel = x.Trim());
        Field("翻譯模型（從帳戶可用模型選擇）", _settings.TranslationModel, x => _settings.TranslationModel = x.Trim());
        _page.Children.Add(Label(_keys.Exists ? "API Key 已以 Windows DPAPI 加密保存；不會顯示原值。" : "尚未設定 API Key。", 12));
        var key = new PasswordBox { MaxWidth = 720, HorizontalAlignment = HorizontalAlignment.Stretch, Margin = new Thickness(0, 4, 0, 8) }; _page.Children.Add(key);
        _page.Children.Add(Button("儲存 API Key", () => { if (key.Password.Length == 0) throw new InvalidOperationException("請先輸入 Key"); _keys.Set(key.Password); key.Clear(); UpdateStatus("API Key 已加密保存"); }));
        _page.Children.Add(Button("刪除 API Key", () => { _keys.Set(""); key.Clear(); UpdateStatus("API Key 已移除"); }));
        var available = new TextBox { IsReadOnly = true, TextWrapping = TextWrapping.Wrap, MaxHeight = 180, VerticalScrollBarVisibility = ScrollBarVisibility.Auto }; _page.Children.Add(available);
        _page.Children.Add(Button("連線測試／列出模型（不推論）", async () =>
        {
            using var api = new OpenAiApi(_keys.Get, new BudgetManager(_store, _settings, "connection-test"));
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
            available.Text = string.Join("  ·  ", await api.GetModelsAsync(timeout.Token)); UpdateStatus("API 連線成功，未送出推論請求");
        }));
        Check("我同意啟用雲端模式：雲端辨識會傳送音訊；混合模式只傳送辨識文字、上下文及相關字典。", _settings.CloudConsent, x => _settings.CloudConsent = x);
        Field("離線翻譯 Python 路徑（選用）", _settings.OfflinePythonPath, x => _settings.OfflinePythonPath = x);
        Field("Argos bridge.py 路徑（選用）", _settings.OfflineBridgePath, x => _settings.OfflineBridgePath = x);
        Field("離線翻譯語言模型資料夾", _settings.OfflineModelsPath, x => _settings.OfflineModelsPath = x);
    }

    /// <summary>同一時間只允許一個下載工作，取消後清除 .part。</summary>
    private async Task DownloadOperationAsync(Func<ModelManager, IProgress<string>, CancellationToken, Task> action)
    {
        if (_downloadToken is not null) throw new InvalidOperationException("已有下載進行中");
        _downloadToken = new();
        try { using var manager = new ModelManager(Path.Combine(_root, "models")); await action(manager, new Progress<string>(UpdateStatus), _downloadToken.Token); SaveSoon(); }
        finally { _downloadToken.Dispose(); _downloadToken = null; }
    }

    /// <summary>外觀預覽只展示指定樣式，不標示成即時辨識結果。</summary>
    private void AppearancePage()
    {
        Choice("字幕樣式", new[] { "電影字幕", "Windows 即時字幕", "雙語字幕", "極簡透明字幕", "高對比字幕" }.Select(x => (x, x)).ToArray(), _settings.SubtitleStyle, style =>
        {
            _settings.SubtitleStyle = style;
            _settings.BackgroundOpacity = style == "極簡透明字幕" ? 0 : style == "高對比字幕" ? .95 : .7;
            _settings.Bilingual = style == "雙語字幕" || style == "Windows 即時字幕";
            _overlay.ApplySettings();
        });
        Field("字型名稱", _settings.FontFamily, x => { _settings.FontFamily = x; _overlay.ApplySettings(); });
        Number("譯文字型大小（14～80）", _settings.FontSize, x => { _settings.FontSize = (int)x; _settings.Validate(); _overlay.ApplySettings(); });
        Number("原文字型大小（10～64）", _settings.SourceFontSize, x => { _settings.SourceFontSize = (int)x; _settings.Validate(); _overlay.ApplySettings(); });
        Field("譯文顏色（#RRGGBB）", _settings.TextColor, x => { if (ValidColor(x)) { _settings.TextColor = x; _overlay.ApplySettings(); } });
        Field("原文顏色（#RRGGBB）", _settings.SourceColor, x => { if (ValidColor(x)) { _settings.SourceColor = x; _overlay.ApplySettings(); } });
        Number("背景不透明度（0～1）", _settings.BackgroundOpacity, x => { _settings.BackgroundOpacity = x; _settings.Validate(); _overlay.ApplySettings(); });
        Number("字幕行數（每種語言）", _settings.SubtitleLines, x => { _settings.SubtitleLines = (int)x; _settings.Validate(); _overlay.ApplySettings(); });
        Number("字幕保留秒數", _settings.SubtitleSeconds, x => _settings.SubtitleSeconds = x);
        Check("顯示雙語字幕", _settings.Bilingual, x => { _settings.Bilingual = x; _overlay.ApplySettings(); });
        Check("滑鼠穿透（可回此頁解除，或 Ctrl+Alt+O 隱藏）", _settings.ClickThrough, x => { _settings.ClickThrough = x; _overlay.ApplySettings(); });
        Check("鎖定字幕位置及大小", _settings.OverlayLocked, x => { _settings.OverlayLocked = x; _overlay.ApplySettings(); });
        _page.Children.Add(Button("顯示外觀預覽", () => _overlay.Present("Subtitle appearance preview", "字幕外觀預覽：這段文字不代表辨識結果。")));
        _page.Children.Add(Button("隱藏預覽", _overlay.Clear));
    }

    /// <summary>模型效能設定於下一工作階段生效。</summary>
    private void PerformancePage()
    {
        var metrics = Label(_perfText, 17); metrics.Tag = "metrics"; _page.Children.Add(metrics);
        _page.Children.Add(Label("延遲以片段起點至翻譯結果可用的軟體計時呈現，包含分段等待；尚未測量硬體擷取與螢幕呈現的精確延遲。", 12));
        Choice("效能模式", new[] { "極速", "平衡", "精準", "省電" }.Select(x => (x, x)).ToArray(), _settings.PerformanceMode, x => { _settings.ApplyPreset(x); ShowPage(6); });
        Number("最大分段秒數", _settings.SegmentSeconds, x => _settings.SegmentSeconds = x);
        Number("結束語句的靜音秒數", _settings.SilenceSeconds, x => _settings.SilenceSeconds = x);
        Number("片段重疊秒數（0～0.5）", _settings.OverlapSeconds, x => _settings.OverlapSeconds = x);
        Number("前置能量門檻（0.001～0.1）", _settings.VoiceThreshold, x => _settings.VoiceThreshold = x);
        Number("上下文最大字元數", _settings.ContextCharacters, x => _settings.ContextCharacters = (int)x);
        Number("最大等待片段數", _settings.QueueLimit, x => _settings.QueueLimit = (int)x);
    }

    /// <summary>空白價格不當成免費模型；確認之前不准送出付費請求。</summary>
    private void UsagePage()
    {
        string day = DateTimeOffset.Now.ToString("yyyy-MM-dd"); var usage = _store.GetUsage();
        _page.Children.Add(Label($"今日預估 ${_store.EstimatedCost(day):F4}    本月預估 ${_store.EstimatedCost(day[..7]):F4}    累計預估 ${_store.EstimatedCost():F4}", 18));
        _page.Children.Add(Label($"API 回傳輸入 token：{usage.Sum(x => x.InputTokens):N0}   輸出 token：{usage.Sum(x => x.OutputTokens):N0}\n音訊請求秒數：{usage.Sum(x => x.AudioSeconds):F1}（最近 5,000 筆請求）", 13));
        _page.Children.Add(Label("費用是本機保守估算，包含送出前預留及結果不明的請求，並非 OpenAI 實際帳單。ChatGPT Plus 不包含 API 額度。音訊每分鐘價格需自行依最新模型價格設定；token 計費模型的每分鐘值只能作估算。", 13));
        Number("每日預估預算上限（USD）", _settings.DailyBudgetUsd, x => _settings.DailyBudgetUsd = x);
        Number("每月預估預算上限（USD）", _settings.MonthlyBudgetUsd, x => _settings.MonthlyBudgetUsd = x);
        Field("這組文字價格對應的模型 ID", _settings.PricingTranslationModel, x => _settings.PricingTranslationModel = x.Trim());
        Number("文字輸入價格（USD／100萬 token）", _settings.InputPerMillion, x => _settings.InputPerMillion = x);
        Number("文字輸出價格（USD／100萬 token）", _settings.OutputPerMillion, x => _settings.OutputPerMillion = x);
        Field("這組音訊價格對應的模型 ID", _settings.PricingSpeechModel, x => _settings.PricingSpeechModel = x.Trim());
        Number("音訊每分鐘保守預估（USD）", _settings.AudioPerMinute, x => _settings.AudioPerMinute = x);
        Number("翻譯最大輸出 token", _settings.MaxOutputTokens, x => _settings.MaxOutputTokens = (int)x);
        Check("我已依最新官方價格確認模型與費率，並了解費用是估算值。", _settings.PricesConfirmed, x => _settings.PricesConfirmed = x);
        _page.Children.Add(Button("重新整理使用量", () => ShowPage(7)));
    }

    /// <summary>主題、開機啟動與設定實際保存，未完成整合明確顯示。</summary>
    private void SettingsPage()
    {
        Check("淺色主題", _settings.LightTheme, x => { _settings.LightTheme = x; ApplyTheme(); });
        Check("關閉主視窗時最小化至系統匣", _settings.MinimizeToTray, x => _settings.MinimizeToTray = x);
        Check("保存文字歷史（不保存原始音訊）", _settings.SaveHistory, x => _settings.SaveHistory = x);
        Field("裝置顯示名稱", _settings.DeviceName, x => _settings.DeviceName = x);
        Check("Windows 登入時啟動（不自動錄音）", IsAutoStartEnabled(), SetAutoStart);
        _page.Children.Add(Label("Ctrl+Alt+L：開始／停止翻譯\nCtrl+Alt+O：顯示／隱藏字幕\nCtrl+Alt+B：切換雙語\nCtrl+Alt+S：循環字幕樣式", 13));
        _page.Children.Add(Button("立即保存設定", () => { _settings.Save(_root); UpdateStatus("設定已保存"); }));
        _page.Children.Add(Button("開啟資料資料夾", () => OpenDirectory(_root)));
        _page.Children.Add(Button("結束程式", Quit));
        LogsPanel();
    }

    /// <summary>分級日誌搜尋、匯出不含音訊、原文與 API Key。</summary>
    private void LogsPanel()
    {
        _page.Children.Add(Label("除錯日誌", 18)); var search = Field("搜尋 Log", "", _ => { });
        var output = new TextBox { IsReadOnly = true, AcceptsReturn = true, MaxHeight = 250, TextWrapping = TextWrapping.NoWrap, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto };
        void Refresh() { output.Text = File.Exists(_log.FilePath) ? string.Join(Environment.NewLine, File.ReadLines(_log.FilePath).Where(x => x.Contains(search.Text, StringComparison.OrdinalIgnoreCase)).TakeLast(300)) : "尚無日誌"; }
        search.TextChanged += (_, _) => Refresh(); _page.Children.Add(output); Refresh();
        _page.Children.Add(Button("重新讀取 Log", Refresh));
        _page.Children.Add(Button("匯出搜尋結果", () => SaveText(output.Text, ".log")));
    }

    /// <summary>顯示實際平台限制，不宣稱尚未進行的認證或實機測試。</summary>
    private void AboutPage()
    {
        _page.Children.Add(Label("LiveCaption AI  0.1.0 開發版", 23));
        _page.Children.Add(Label("Windows WPF 原生桌面 · .NET 10 共用處理核心 · iOS 原生專案\n目前不是通過全部驗收的商品發布版。", 15));
        _page.Children.Add(Label(WireJson.Serialize(WindowsCapabilities.Detect()), 12));
        _page.Children.Add(Label("iOS 專案需在 macOS 搭配 .NET iOS workload 與相容 Xcode 編譯、簽署及實機驗證。ReplayKit 不保證擷取所有第三方 App 或受保護音訊；PiP 尚未實作。", 14));
        _page.Children.Add(Label("隱私：沒有遙測。API Key 使用 DPAPI。停止會關閉音訊來源、模型與網路處理。跨裝置服務需手動啟用並逐一核准配對，使用 TLS 與憑證指紋。", 14));
    }

    /// <summary>檔案對話框選擇只更新指定欄位。</summary>
    private void PickFile(TextBox target, string filter) { var picker = new OpenFileDialog { Filter = filter }; if (picker.ShowDialog(this) == true) target.Text = picker.FileName; }
    /// <summary>只有完整色碼才改變目前可用外觀。</summary>
    private static bool ValidColor(string value) { try { return ColorConverter.ConvertFromString(value) is System.Windows.Media.Color; } catch (FormatException) { return false; } }
    /// <summary>匯出使用者選定的格式與位置。</summary>
    private void SaveText(string text, string extension)
    { var picker = new SaveFileDialog { FileName = "LiveCaption-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + extension, Filter = $"{extension}|*{extension}", DefaultExt = extension }; if (picker.ShowDialog(this) == true) File.WriteAllText(picker.FileName, text, new System.Text.UTF8Encoding(false)); }
}
