using System.Diagnostics;
using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using LiveCaption.Core;
using LiveCaption.Sync;
using LiveCaption.Windows.Native;
using WpfButton = System.Windows.Controls.Button;

namespace LiveCaption.Windows;

/// <summary>Windows 原生主介面；所有設定都連接真實後端或明確標示不可用。</summary>
public sealed partial class MainWindow : Window
{
    private readonly string _root;
    private readonly SafeLog _log;
    private readonly AppSettings _settings;
    private readonly SqliteStore _store;
    private readonly CredentialStore _keys;
    private readonly OverlayWindow _overlay;
    private readonly bool _smoke;
    private readonly StackPanel _page = new();
    private readonly ListBox _navigation = new();
    private readonly TextBlock _state = new() { Text = "已停止 · 尚未擷取音訊", TextWrapping = TextWrapping.Wrap };
    private readonly TextBlock _metrics = new();
    private readonly StackPanel _liveCaptions = new();
    private readonly Waveform _wave = new();
    private WpfButton? _startButton;
    private SessionPipeline? _pipeline;
    private CancellationTokenSource? _captureToken;
    private Task? _captureTask;
    private OpenAiApi? _api;
    private DeviceSyncServer? _sync;
    private readonly SemaphoreSlim _transition = new(1, 1);
    private readonly Queue<Caption> _recent = new();
    private readonly DispatcherTimer _settingsTimer = new() { Interval = TimeSpan.FromMilliseconds(500) };
    private readonly DispatcherTimer _metricsTimer = new() { Interval = TimeSpan.FromSeconds(1) };
    private System.Windows.Forms.NotifyIcon? _tray;
    private bool _quitting, _closed, _closing;
    private double _lastCpu;
    private DateTime _lastMetricAt = DateTime.UtcNow;
    private string _perfText = "尚無實測資料";
    private readonly string[] _pages = ["即時翻譯", "音訊來源", "AI 模型", "字幕外觀", "專有名詞", "歷史紀錄", "效能監控", "使用量統計", "裝置連線", "系統設定", "關於程式"];

    /// <summary>先還原安全設定與文字資料；啟動時不自動開始錄音。</summary>
    public MainWindow(string root, SafeLog log, bool smoke = false)
    {
        _root = root; _log = log; _smoke = smoke;
        _settings = AppSettings.Load(root); _store = new(Path.Combine(root, "livecaption.db")); _keys = new(root);
        _overlay = new(_settings); _overlay.BoundsChanged += SaveSoon;
        Title = "LiveCaption AI"; Width = 1240; Height = 820; MinWidth = 980; MinHeight = 640;
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        FontFamily = new FontFamily("Segoe UI, Microsoft JhengHei UI"); FontSize = 14;
        ApplyTheme();
        var rootGrid = new Grid(); rootGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(218) }); rootGrid.ColumnDefinitions.Add(new ColumnDefinition());
        var sidebar = new DockPanel { Margin = new Thickness(14) }; Grid.SetColumn(sidebar, 0);
        var logo = new TextBlock { Text = "▰  LiveCaption", FontWeight = FontWeights.Bold, FontSize = 23, Margin = new Thickness(12, 22, 0, 6) };
        DockPanel.SetDock(logo, Dock.Top); sidebar.Children.Add(logo);
        var tagline = Label("AI 即時翻譯字幕", 12); tagline.Margin = new Thickness(12, 0, 0, 28); DockPanel.SetDock(tagline, Dock.Top); sidebar.Children.Add(tagline);
        var version = Label("0.1.0 開發版\nWindows · iOS 共用核心", 11); version.Margin = new Thickness(12); DockPanel.SetDock(version, Dock.Bottom); sidebar.Children.Add(version);
        _navigation.ItemsSource = _pages; _navigation.BorderThickness = new Thickness(0); _navigation.Background = Brushes.Transparent;
        _navigation.SelectionChanged += (_, _) => ShowPage(_navigation.SelectedIndex);
        sidebar.Children.Add(_navigation); rootGrid.Children.Add(sidebar);
        var content = new DockPanel { Margin = new Thickness(32, 26, 32, 20) }; Grid.SetColumn(content, 1);
        var footer = new StackPanel { Margin = new Thickness(0, 15, 0, 0) }; footer.Children.Add(_state); footer.Children.Add(_metrics); DockPanel.SetDock(footer, Dock.Bottom); content.Children.Add(footer);
        var scroll = new ScrollViewer { Content = _page, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
        content.Children.Add(scroll); rootGrid.Children.Add(content); Content = rootGrid;
        _settingsTimer.Tick += (_, _) => { _settingsTimer.Stop(); _settings.Save(_root); };
        _metricsTimer.Tick += (_, _) => RefreshMetrics(); _metricsTimer.Start();
        if (!smoke) { SetupTray(); SourceInitialized += (_, _) => SetupHotkeys(); }
        Closing += async (_, e) =>
        {
            if (_closed) return;
            e.Cancel = true;
            if (_closing) return;
            if (!_quitting && _settings.MinimizeToTray && _tray is not null) { Hide(); return; }
            _closing = true;
            _downloadToken?.Cancel();
            _quitting = true; await StopAsync();
            if (_sync is not null) await _sync.DisposeAsync();
            _settingsTimer.Stop(); _metricsTimer.Stop(); _settings.Save(_root);
            _tray?.Dispose(); _overlay.Close(); _store.Dispose(); _closed = true;
            // 原 Closing 事件返回後才再次關閉，避免同步完成的 await 造成重入例外。
            _ = Dispatcher.BeginInvoke(new Action(Close));
        };
        _navigation.SelectedIndex = 0;
    }

    /// <summary>產生目前主題的共用控制項樣式，支援深淺色切換。</summary>
    private void ApplyTheme()
    {
        var background = Brush(_settings.LightTheme ? "#F4F6FA" : "#10151F");
        var foreground = Brush(_settings.LightTheme ? "#172033" : "#EEF2FA");
        var surface = Brush(_settings.LightTheme ? "#FFFFFF" : "#1A2333");
        Background = background; Foreground = foreground;
        Resources[SystemColors.ControlBrushKey] = surface; Resources[SystemColors.WindowBrushKey] = surface; Resources[SystemColors.WindowTextBrushKey] = foreground;
        var control = new Style(typeof(Control)); control.Setters.Add(new Setter(Control.ForegroundProperty, foreground)); control.Setters.Add(new Setter(Control.FontSizeProperty, 14d)); Resources[typeof(Control)] = control;
        foreach (Type type in new[] { typeof(TextBox), typeof(PasswordBox), typeof(ComboBox), typeof(WpfButton), typeof(ListBox), typeof(DataGrid) })
        {
            var style = new Style(type, control); style.Setters.Add(new Setter(Control.BackgroundProperty, surface)); style.Setters.Add(new Setter(Control.BorderBrushProperty, Brush(_settings.LightTheme ? "#D4DCE9" : "#33415B"))); style.Setters.Add(new Setter(Control.PaddingProperty, new Thickness(10, 8, 10, 8))); Resources[type] = style;
        }
        var item = new Style(typeof(ListBoxItem)); item.Setters.Add(new Setter(Control.PaddingProperty, new Thickness(12, 10, 12, 10))); item.Setters.Add(new Setter(FrameworkElement.MarginProperty, new Thickness(0, 2, 0, 2))); Resources[typeof(ListBoxItem)] = item;
        var text = new Style(typeof(TextBlock)); text.Setters.Add(new Setter(TextBlock.ForegroundProperty, foreground)); Resources[typeof(TextBlock)] = text;
    }

    /// <summary>依導覽切換真實頁面，不重新建立擷取工作階段。</summary>
    private void ShowPage(int index)
    {
        if (index < 0) return;
        _page.Children.Clear(); Heading(_pages[index]);
        switch (index)
        {
            case 0: LivePage(); break; case 1: AudioPage(); break; case 2: ModelsPage(); break;
            case 3: AppearancePage(); break; case 4: DictionaryPage(); break; case 5: HistoryPage(); break;
            case 6: PerformancePage(); break; case 7: UsagePage(); break; case 8: DevicesPage(); break;
            case 9: SettingsPage(); break; case 10: AboutPage(); break;
        }
    }

    /// <summary>開始及停止共用轉換鎖，避免重複按下建立多個音訊來源。</summary>
    private async Task ToggleAsync()
    {
        if (_captureToken is not null) { _captureToken.Cancel(); await StopAsync(); return; }
        await _transition.WaitAsync();
        try
        {
            if (_captureToken is not null) return;
            _settings.Validate(); _settings.Save(_root);
            if ((_settings.SpeechProvider != "local" || _settings.TranslationProvider == "openai") &&
                (!_settings.CloudConsent || !_keys.Exists || !_settings.PricesConfirmed))
                throw new InvalidOperationException("請到 AI 模型及使用量統計頁完成 API Key、雲端同意、模型及價格設定。也可選擇本機辨識＋僅辨識原文。");
            var token = _captureToken = new CancellationTokenSource();
            if (_startButton is not null) _startButton.Content = "■  停止翻譯";
            string sessionId = Guid.NewGuid().ToString("N");
            var budget = new BudgetManager(_store, _settings.Snapshot(), sessionId);
            _api = new(_keys.Get, budget);
            ISpeechProvider speech = _settings.SpeechProvider switch
            { "openai" => new OpenAiSpeechProvider(_api, _settings.Snapshot()), "realtime" => new RealtimeSpeechProvider(_keys.Get, _settings.Snapshot(), budget), _ => new LocalSpeechProvider(_settings.Snapshot(), UpdateStatus) };
            ITranslationProvider translation = _settings.TranslationProvider switch
            { "source" => new SourceOnlyProvider(), "local" => new OfflineTranslationProvider(_settings.Snapshot()), _ => new OpenAiTranslationProvider(_api, _settings.Snapshot()) };
            if (translation is OfflineTranslationProvider offline) offline.EnsureConfigured();
            _pipeline = new(_settings, speech, translation, _store, _log, sessionId);
            if (speech is LocalSpeechProvider local) await local.EnsureStartedAsync(token.Token);
            _pipeline.CaptionReady += CaptionArrived; _pipeline.Status += UpdateStatus;
            _pipeline.BudgetStopped += () => Dispatcher.BeginInvoke(async () => await StopAsync());
            _pipeline.Start();
            var capture = new WasapiCapture(); capture.Samples += _pipeline.Push;
            capture.Status += UpdateStatus;
            capture.Meter += (level, points) => Dispatcher.BeginInvoke(() => { _wave.Values = points; _wave.Peak = level; _wave.InvalidateVisual(); });
            _captureTask = capture.RunAsync(_settings.AudioDeviceId, token.Token);
            UpdateStatus("音訊擷取已啟動 · " + (_settings.SpeechProvider == "local" ? "本機辨識" : "雲端音訊辨識"));
        }
        catch (Exception e)
        {
            UpdateStatus(e is OperationCanceledException ? "啟動已取消" : e.Message);
            if (_captureToken is not null) { _captureToken.Cancel(); _captureToken.Dispose(); _captureToken = null; }
            if (_pipeline is not null) { await _pipeline.DisposeAsync(); _pipeline = null; }
            _api?.Dispose(); _api = null;
            if (_startButton is not null) _startButton.Content = "▶  開始翻譯";
        }
        finally { _transition.Release(); }
    }

    /// <summary>先停止來源再釋放推論、連線與模型，工作完成前不重新開始。</summary>
    private async Task StopAsync()
    {
        _captureToken?.Cancel();
        await _transition.WaitAsync();
        try
        {
            if (_captureTask is not null) { try { await _captureTask; } catch (Exception e) { _log.Write("ERROR", "擷取停止 " + e.GetType().Name); } _captureTask = null; }
            if (_pipeline is not null) { await _pipeline.DisposeAsync(); _pipeline = null; }
            _api?.Dispose(); _api = null; _captureToken?.Dispose(); _captureToken = null;
            _overlay.Clear(); UpdateStatus("已停止 · 沒有擷取音訊");
            if (_startButton is not null) _startButton.Content = "▶  開始翻譯";
        }
        finally { _transition.Release(); }
    }

    /// <summary>字幕在 UI 執行緒呈現；只保留最近 100 段供即時頁面查看。</summary>
    private void CaptionArrived(Caption caption)
    {
        _sync?.Broadcast(caption);
        Dispatcher.BeginInvoke(() =>
        {
            _recent.Enqueue(caption); while (_recent.Count > 100) _recent.Dequeue();
            if (_navigation.SelectedIndex == 0) RenderLiveCaptions();
            _overlay.Present(caption.Source, caption.Translation);
        });
    }

    /// <summary>將非同步狀態安全送回 UI，不記錄辨識內容。</summary>
    private void UpdateStatus(string text) => Dispatcher.BeginInvoke(() => _state.Text = text);

    /// <summary>合併短時間內的設定變更，避免每個滑鼠動作都寫入磁碟。</summary>
    private void SaveSoon() { _settingsTimer.Stop(); _settingsTimer.Start(); }

    /// <summary>提供實際程序 CPU、記憶體、工作階段延遲與本機預估成本。</summary>
    private void RefreshMetrics()
    {
        using var process = Process.GetCurrentProcess();
        DateTime now = DateTime.UtcNow;
        double cpu = Math.Clamp((process.TotalProcessorTime.TotalSeconds - _lastCpu) / Math.Max(.1, (now - _lastMetricAt).TotalSeconds) / Environment.ProcessorCount * 100, 0, 100);
        _lastCpu = process.TotalProcessorTime.TotalSeconds; _lastMetricAt = now;
        var latency = _pipeline?.Latency ?? (0d, 0d);
        _perfText = $"程式 CPU  {cpu:F1}%     記憶體  {process.WorkingSet64 / 1048576d:F0} MB\n" +
                    $"佇列  {_pipeline?.Pending ?? 0} 段     過載略過  {_pipeline?.Overloads ?? 0} 段\n" +
                    $"字幕處理平均  {latency.Item1:F0} ms     P95  {latency.Item2:F0} ms\nGPU 使用率：未提供平台監測，沒有模擬數值";
        _metrics.Text = $"CPU {cpu:F1}%  ·  RAM {process.WorkingSet64 / 1048576d:F0} MB  ·  待處理 {_pipeline?.Pending ?? 0}  ·  今日預估 ${_store.EstimatedCost(DateTimeOffset.Now.ToString("yyyy-MM-dd")):F4}  ·  裝置 {_sync?.ConnectedCount ?? 0}";
        _metrics.FontSize = 11; _metrics.Opacity = .65; _metrics.Margin = new Thickness(0, 8, 0, 0);
        if (_navigation.SelectedIndex == 6 && _page.Children.OfType<TextBlock>().FirstOrDefault(x => x.Tag as string == "metrics") is { } display) display.Text = _perfText;
    }

    /// <summary>啟動測試結果只包含真實視窗與資料庫資訊。</summary>
    public void WriteSmokeResult()
    {
        var visited = new List<string>();
        for (int index = 0; index < _pages.Length; index++) { ShowPage(index); visited.Add(_pages[index]); }
        ShowPage(0);
        _overlay.Present("UI appearance test", "字幕外觀測試");
        bool overlayOpened = _overlay.IsVisible;
        _overlay.Clear();
        File.WriteAllText(Path.Combine(_root, "ui-smoke.json"), WireJson.Serialize(new { loaded = IsLoaded, pages = visited, overlayOpened,
            database = File.Exists(Path.Combine(_root, "livecaption.db")), recording = _captureToken is not null, width = ActualWidth, height = ActualHeight }));
    }

    /// <summary>由系統匣與明確離開操作觸發完整停止。</summary>
    public void Quit() { _quitting = true; Close(); }

    /// <summary>頁面標題保留清楚層級與留白。</summary>
    private void Heading(string text) => _page.Children.Add(new TextBlock { Text = text, FontSize = 28, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 0, 0, 20) });
    /// <summary>短說明預設自動換行。</summary>
    private static TextBlock Label(string text, double size = 14) => new() { Text = text, TextWrapping = TextWrapping.Wrap, FontSize = size, Margin = new Thickness(0, 6, 0, 8) };
    /// <summary>將色碼轉成可凍結的刷子。</summary>
    private static Brush Brush(string color) => (Brush)new BrushConverter().ConvertFromString(color)!;
    /// <summary>統一實際動作的錯誤處理，不將未處理例外交給 UI。</summary>
    private WpfButton Button(string text, Func<Task> action, bool primary = false)
    {
        var button = new WpfButton { Content = text, Margin = new Thickness(0, 6, 10, 6), HorizontalAlignment = HorizontalAlignment.Left, MinWidth = 110 };
        if (primary) { button.Background = Brush("#546BEB"); button.Foreground = Brushes.White; }
        button.Click += async (_, _) => { try { await action(); } catch (Exception e) { UpdateStatus(e is HttpRequestException ? "網路請求失敗，請檢查 DNS 及網路連線" : e.Message); _log.Write("ERROR", "操作失敗 " + e.GetType().Name); } };
        return button;
    }
    /// <summary>同步動作也使用共用按鈕錯誤處理。</summary>
    private WpfButton Button(string text, Action action, bool primary = false) => Button(text, () => { action(); return Task.CompletedTask; }, primary);
    /// <summary>建立單行設定欄位，立即將值寫回設定快照。</summary>
    private TextBox Field(string title, string value, Action<string> changed)
    {
        _page.Children.Add(Label(title, 12)); var box = new TextBox { Text = value, Margin = new Thickness(0, 0, 0, 8), MaxWidth = 720, HorizontalAlignment = HorizontalAlignment.Stretch };
        box.TextChanged += (_, _) => { changed(box.Text); SaveSoon(); }; _page.Children.Add(box); return box;
    }
    /// <summary>數字離開欄位才套用，允許使用者完整輸入小數。</summary>
    private void Number(string title, double value, Action<double> changed)
    {
        var field = Field(title, value.ToString(CultureInfo.InvariantCulture), _ => { });
        field.LostFocus += (_, _) => { if (double.TryParse(field.Text, NumberStyles.Float, CultureInfo.InvariantCulture, out double parsed) && double.IsFinite(parsed)) { changed(parsed); SaveSoon(); } else UpdateStatus("請輸入有效數字，小數使用 ."); };
    }
    /// <summary>勾選設定即時生效並延後保存。</summary>
    private void Check(string text, bool value, Action<bool> changed)
    {
        var check = new CheckBox { Content = text, IsChecked = value, Margin = new Thickness(0, 9, 0, 9), Foreground = Foreground };
        check.Click += (_, _) => { changed(check.IsChecked == true); SaveSoon(); }; _page.Children.Add(check);
    }
    /// <summary>有語意的選項名稱對應穩定設定值。</summary>
    private ComboBox Choice(string title, IReadOnlyList<(string Id, string Name)> options, string selected, Action<string> changed)
    {
        _page.Children.Add(Label(title, 12));
        var combo = new ComboBox { ItemsSource = options, DisplayMemberPath = "Item2", SelectedValuePath = "Item1", SelectedValue = selected, MaxWidth = 720, Margin = new Thickness(0, 0, 0, 10), HorizontalAlignment = HorizontalAlignment.Stretch };
        // ValueTuple 欄位不是 WPF binding property，因此改用具名 KeyValuePair。
        combo.ItemsSource = options.Select(x => new KeyValuePair<string, string>(x.Id, x.Name)).ToArray(); combo.DisplayMemberPath = "Value"; combo.SelectedValuePath = "Key"; combo.SelectedValue = selected;
        combo.SelectionChanged += (_, _) => { if (combo.SelectedValue is string id) { changed(id); SaveSoon(); } };
        _page.Children.Add(combo); return combo;
    }
}

/// <summary>只繪製真正擷取到的音訊樣本；沒有音訊就顯示平線。</summary>
public sealed class Waveform : FrameworkElement
{
    public double[] Values { get; set; } = new double[64];
    public double Peak { get; set; }
    /// <summary>小型即時波形避免建立大量 UI 元件。</summary>
    protected override void OnRender(DrawingContext context)
    {
        context.DrawRoundedRectangle(new SolidColorBrush(System.Windows.Media.Color.FromRgb(22, 32, 48)), null, new Rect(0, 0, ActualWidth, ActualHeight), 10, 10);
        var pen = new Pen(new SolidColorBrush(System.Windows.Media.Color.FromRgb(109, 152, 255)), 2);
        for (int i = 1; i < Values.Length; i++) context.DrawLine(pen, new Point((i - 1) * ActualWidth / (Values.Length - 1), ActualHeight / 2 - Values[i - 1] * ActualHeight * .45), new Point(i * ActualWidth / (Values.Length - 1), ActualHeight / 2 - Values[i] * ActualHeight * .45));
    }
}
