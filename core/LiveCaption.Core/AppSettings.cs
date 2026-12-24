using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>跨平台設定格式；任何憑證都由原生安全儲存處理，不放在這裡。</summary>
public sealed class AppSettings
{
    public int SchemaVersion { get; set; } = 1;
    public string AudioDeviceId { get; set; } = "default";
    public string SourceLanguage { get; set; } = "auto";
    public string SpeechProvider { get; set; } = "local";
    public string TranslationProvider { get; set; } = "source";
    public string LocalServerPath { get; set; } = "";
    public string LocalModelPath { get; set; } = "";
    public string OfflinePythonPath { get; set; } = "";
    public string OfflineBridgePath { get; set; } = "";
    public string OfflineModelsPath { get; set; } = "";
    public string CloudSpeechModel { get; set; } = "gpt-transcribe";
    public string RealtimeModel { get; set; } = "gpt-live-transcribe";
    public string TranslationModel { get; set; } = "";
    public bool CloudConsent { get; set; }
    public bool SaveHistory { get; set; }
    public bool LightTheme { get; set; }
    public bool MinimizeToTray { get; set; } = true;
    public string PerformanceMode { get; set; } = "平衡";
    public double SegmentSeconds { get; set; } = 4;
    public double SilenceSeconds { get; set; } = .6;
    public double OverlapSeconds { get; set; } = .2;
    public double VoiceThreshold { get; set; } = .009;
    public int QueueLimit { get; set; } = 6;
    public int ContextCharacters { get; set; } = 2000;
    public double SubtitleSeconds { get; set; } = 7;
    public int FontSize { get; set; } = 32;
    public int SourceFontSize { get; set; } = 20;
    public string FontFamily { get; set; } = "Microsoft JhengHei UI";
    public string TextColor { get; set; } = "#FFFFFF";
    public string SourceColor { get; set; } = "#B8C7DF";
    public double BackgroundOpacity { get; set; } = .7;
    public bool Bilingual { get; set; } = true;
    public bool ClickThrough { get; set; }
    public bool OverlayLocked { get; set; }
    public int SubtitleLines { get; set; } = 3;
    public bool OverlayEnabled { get; set; } = true;
    public double[] OverlayBounds { get; set; } = [];
    public string SubtitleStyle { get; set; } = "電影字幕";
    public string DictionaryProfile { get; set; } = "NMIXX";
    public double DailyBudgetUsd { get; set; } = 1;
    public double MonthlyBudgetUsd { get; set; } = 10;
    public double InputPerMillion { get; set; }
    public double OutputPerMillion { get; set; }
    public double AudioPerMinute { get; set; }
    public string PricingTranslationModel { get; set; } = "";
    public string PricingSpeechModel { get; set; } = "";
    public bool PricesConfirmed { get; set; }
    public int MaxOutputTokens { get; set; } = 512;
    public string DeviceName { get; set; } = Environment.MachineName;

    /// <summary>限制緩衝區與請求上限，避免無效設定造成記憶體增加。</summary>
    public void Validate()
    {
        SegmentSeconds = Math.Clamp(Finite(SegmentSeconds, 4), 1, 20);
        SilenceSeconds = Math.Clamp(Finite(SilenceSeconds, .6), .2, 2);
        OverlapSeconds = Math.Clamp(Finite(OverlapSeconds, .2), 0, .5);
        VoiceThreshold = Math.Clamp(Finite(VoiceThreshold, .009), .001, .1);
        QueueLimit = Math.Clamp(QueueLimit, 1, 20);
        ContextCharacters = Math.Clamp(ContextCharacters, 0, 8000);
        SubtitleSeconds = Math.Clamp(Finite(SubtitleSeconds, 7), 1, 30);
        FontSize = Math.Clamp(FontSize, 14, 80);
        SourceFontSize = Math.Clamp(SourceFontSize, 10, 64);
        SubtitleLines = Math.Clamp(SubtitleLines, 1, 8);
        BackgroundOpacity = Math.Clamp(Finite(BackgroundOpacity, .7), 0, 1);
        MaxOutputTokens = Math.Clamp(MaxOutputTokens, 128, 2048);
        DailyBudgetUsd = Math.Clamp(Finite(DailyBudgetUsd, 0), 0, 1_000_000);
        MonthlyBudgetUsd = Math.Clamp(Finite(MonthlyBudgetUsd, 0), 0, 1_000_000);
        InputPerMillion = Math.Clamp(Finite(InputPerMillion, 0), 0, 1_000_000);
        OutputPerMillion = Math.Clamp(Finite(OutputPerMillion, 0), 0, 1_000_000);
        AudioPerMinute = Math.Clamp(Finite(AudioPerMinute, 0), 0, 1_000_000);
        if (SpeechProvider is not ("local" or "openai" or "realtime")) SpeechProvider = "local";
        if (TranslationProvider is not ("openai" or "local" or "source")) TranslationProvider = "source";
        if (OverlayBounds is null || OverlayBounds.Length != 4 || OverlayBounds.Any(x => !double.IsFinite(x))) OverlayBounds = [];
    }

    /// <summary>把 NaN 與無限值轉為安全預設。</summary>
    private static double Finite(double value, double fallback) => double.IsFinite(value) ? value : fallback;

    /// <summary>效能模式只調整時序、上下文及行動裝置負載策略。</summary>
    public void ApplyPreset(string mode)
    {
        PerformanceMode = mode;
        (SegmentSeconds, SilenceSeconds, ContextCharacters) = mode switch
        {
            "極速" => (2.2, .35, 800), "精準" => (8, .9, 4500),
            "省電" => (6, .9, 1000), _ => (4, .6, 2000)
        };
    }

    /// <summary>讀取設定；損壞時保留原檔，不開啟音訊或雲端。</summary>
    public static AppSettings Load(string root)
    {
        string path = Path.Combine(root, "settings.json");
        if (!File.Exists(path)) return new();
        try
        {
            var settings = JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(path), WireJson.Options) ?? new();
            settings.Validate();
            return settings;
        }
        catch (Exception error) when (error is JsonException or IOException or ArgumentException)
        {
            File.Move(path, path + $".invalid-{DateTimeOffset.UtcNow.ToUnixTimeSeconds()}", true);
            return new();
        }
    }

    /// <summary>同磁碟原子替換，防止關機時留下半份 JSON。</summary>
    public void Save(string root)
    {
        Validate();
        Directory.CreateDirectory(root);
        var target = Path.Combine(root, "settings.json");
        File.WriteAllText(target + ".tmp", WireJson.Serialize(this));
        File.Move(target + ".tmp", target, true);
    }

    /// <summary>工作階段使用快照，避免 UI 在推論途中修改設定。</summary>
    public AppSettings Snapshot() => JsonSerializer.Deserialize<AppSettings>(WireJson.Serialize(this), WireJson.Options)!;
}
