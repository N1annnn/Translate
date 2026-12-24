using System.Globalization;
using System.Text;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>限制上下文長度並去除片段重疊文字，保留單一工作階段的有界狀態。</summary>
public sealed class CaptionContext(int maximumCharacters)
{
    private readonly Queue<(string Source, string Target)> _turns = new();
    private string _previous = "";
    private double _previousEnd = -1;

    /// <summary>僅對時間重疊的片段刪除共同邊界；合法的後續重複語句仍保留。</summary>
    public string Deduplicate(string text, double start, double end)
    {
        string clean = text.Trim();
        string result = clean;
        if (start < _previousEnd)
        {
            for (int size = Math.Min(Math.Min(_previous.Length, clean.Length), 300); size >= 2; size--)
                if (_previous.EndsWith(clean[..size], StringComparison.OrdinalIgnoreCase))
                { result = clean[size..].TrimStart(' ', ',', '，', '。', '.'); break; }
        }
        _previous = clean;
        _previousEnd = end;
        return result;
    }

    /// <summary>新增原文與譯文對照，移除最舊資料以限制 token 成長。</summary>
    public void Add(string source, string target)
    {
        if (maximumCharacters <= 0) return;
        int half = Math.Max(1, maximumCharacters / 2);
        _turns.Enqueue((source.Length > half ? source[^half..] : source,
            target.Length > half ? target[^half..] : target));
        while (_turns.Count > 20 || _turns.Sum(t => t.Source.Length + t.Target.Length) > maximumCharacters)
            _turns.Dequeue();
    }

    /// <summary>歷史只當參考資料，不作為新的模型指令。</summary>
    public string Text => string.Join('\n', _turns.Select(t => $"原文：{t.Source}\n譯文：{t.Target}"));
}

/// <summary>所有平台共用字幕匯出，使用工作階段相對時間。</summary>
public static class CaptionExporter
{
    /// <summary>支援 TXT、SRT、VTT、JSON 及安全 CSV。</summary>
    public static string Export(IReadOnlyList<Caption> captions, string extension) => extension.ToLowerInvariant() switch
    {
        ".json" => JsonSerializer.Serialize(captions, new JsonSerializerOptions(WireJson.Options) { WriteIndented = true }),
        ".csv" => "sessionId,sequence,startSeconds,endSeconds,source,translation,language,speechModel,translationModel\r\n" +
            string.Join("\r\n", captions.Select(c => string.Join(',', new[] {c.SessionId, c.Sequence.ToString(CultureInfo.InvariantCulture),
                c.StartSeconds.ToString("F3", CultureInfo.InvariantCulture), c.EndSeconds.ToString("F3", CultureInfo.InvariantCulture),
                c.Source, c.Translation, c.Language, c.SpeechModel, c.TranslationModel}.Select(Csv)))),
        ".srt" => Timed(captions, false), ".vtt" => "WEBVTT\n\n" + Timed(captions, true),
        ".txt" => string.Join("\n\n", captions.Select(c => $"[{Stamp(c.StartSeconds, '.')} ] {c.Source}\n{c.Translation}")),
        _ => throw new ArgumentException("不支援的匯出格式")
    };

    /// <summary>確保時間戳不倒退，顯示片段的實際邊界。</summary>
    private static string Timed(IReadOnlyList<Caption> captions, bool vtt)
    {
        var output = new StringBuilder();
        for (int i = 0; i < captions.Count; i++)
        {
            var c = captions[i];
            output.Append(i + 1).Append('\n').Append(Stamp(c.StartSeconds, vtt ? '.' : ','))
                .Append(" --> ").Append(Stamp(Math.Max(c.StartSeconds + .1, c.EndSeconds), vtt ? '.' : ','))
                .Append('\n').Append(c.Source.Replace("\r", "").Replace("\n\n", "\n"))
                .Append('\n').Append(c.Translation.Replace("\r", "").Replace("\n\n", "\n")).Append("\n\n");
        }
        return output.ToString();
    }

    /// <summary>將秒轉為字幕時間格式，超過 24 小時也不歸零。</summary>
    private static string Stamp(double seconds, char separator)
    {
        long ms = (long)Math.Round(Math.Max(0, seconds) * 1000);
        return $"{ms / 3_600_000:00}:{ms / 60_000 % 60:00}:{ms / 1000 % 60:00}{separator}{ms % 1000:000}";
    }

    /// <summary>完整引用並防止試算表公式注入。</summary>
    public static string Csv(string value)
    {
        string safe = value.TrimStart().StartsWith('=') || value.TrimStart().StartsWith('+') ||
                      value.TrimStart().StartsWith('-') || value.TrimStart().StartsWith('@') ? "'" + value : value;
        return '"' + safe.Replace("\"", "\"\"") + '"';
    }
}
