using System.Text.Json;
using System.Text.Json.Serialization;

namespace LiveCaption.Core;

/// <summary>跨平台音訊契約：單聲道、16 kHz 浮點 PCM，時間以工作階段起點計算。</summary>
public sealed record AudioSegment(long Sequence, double StartSeconds, double EndSeconds, float[] Samples, long CapturedAt);

/// <summary>辨識結果，語言碼採用 ISO 639；未知語言不自行猜測。</summary>
public sealed record Transcript(string Text, string Language, string Model, double Milliseconds);

/// <summary>字幕傳輸與保存契約；序號只在同一個工作階段內比較。</summary>
public sealed record Caption(string SessionId, long Sequence, double StartSeconds, double EndSeconds,
    string Source, string Translation, string Language, string SpeechModel, string TranslationModel,
    double SpeechMs, double TranslationMs, double EndToEndMs, string SourceDevice);

/// <summary>各平台提供真實能力；未偵測到的硬體加速不得宣稱可用。</summary>
public sealed record PlatformCapabilities(string Platform, string OsVersion, string Architecture,
    long MemoryBytes, bool SystemAudio, bool Microphone, bool Overlay, bool ReplayKit, bool PictureInPicture,
    string[] Acceleration, string[] Limitations);

/// <summary>可編輯字典資料，不同設定檔可保存不同的人名翻譯。</summary>
public sealed record DictionaryEntry(string Source, string Target, string Language = "ko", string Topic = "偶像", string Profile = "NMIXX");

/// <summary>API 實際回傳的使用量與客戶端預估費用分別保存。</summary>
public sealed record UsageRecord(string Id, string SessionId, DateTimeOffset At, string Model,
    double AudioSeconds, long InputTokens, long OutputTokens, double EstimatedUsd, string Status);

/// <summary>共用序列化設定；通訊格式採 camelCase 並拒絕不合理深度。</summary>
public static class WireJson
{
    public static readonly JsonSerializerOptions Options = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = false, MaxDepth = 24,
        Converters = { new JsonStringEnumConverter() }
    };

    /// <summary>產生 UTF-8 JSON，不把內部物件參考暴露到跨執行緒 UI。</summary>
    public static string Serialize<T>(T value) => JsonSerializer.Serialize(value, Options);
}

/// <summary>辨識服務可替換為本機、HTTP 或 Realtime 實作。</summary>
public interface ISpeechProvider : IAsyncDisposable
{
    string Name { get; }
    Task<Transcript> RecognizeAsync(AudioSegment segment, string language, CancellationToken cancellationToken);
}

/// <summary>翻譯服務必須明確回傳譯文；失敗時由管線顯示錯誤。</summary>
public interface ITranslationProvider : IAsyncDisposable
{
    string Name { get; }
    Task<string> TranslateAsync(string source, string language, string context,
        IReadOnlyList<DictionaryEntry> glossary, CancellationToken cancellationToken);
}
