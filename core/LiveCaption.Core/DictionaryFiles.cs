using System.Text;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>跨平台字典 JSON/CSV 匯入匯出。</summary>
public static class DictionaryFiles
{
    /// <summary>JSON 保留所有欄位；CSV 以完整引號與 UTF-8 處理。</summary>
    public static string Export(IReadOnlyList<DictionaryEntry> entries, bool csv) => csv
        ? "source,target,language,topic,profile\r\n" + string.Join("\r\n", entries.Select(e => string.Join(',', new[] {e.Source, e.Target, e.Language, e.Topic, e.Profile}.Select(CaptionExporter.Csv))))
        : JsonSerializer.Serialize(entries, new JsonSerializerOptions(WireJson.Options) { WriteIndented = true });

    /// <summary>以 RFC4180 引號規則讀取，限制大小避免不受控匯入。</summary>
    public static IReadOnlyList<DictionaryEntry> Import(string text, bool csv)
    {
        if (text.Length > 5_000_000) throw new ArgumentException("字典檔案過大");
        var entries = csv ? ParseCsv(text).Skip(1).Where(row => row.Count >= 2 && row.Any(x => x.Length > 0))
            .Select(row => new DictionaryEntry(row[0], row[1], row.Count > 2 ? row[2] : "auto", row.Count > 3 ? row[3] : "匯入", row.Count > 4 ? row[4] : "default")).ToArray()
            : JsonSerializer.Deserialize<DictionaryEntry[]>(text, WireJson.Options) ?? [];
        if (entries.Length > 10_000 || entries.Any(e => string.IsNullOrWhiteSpace(e.Source) || string.IsNullOrWhiteSpace(e.Target) || e.Source.Length > 200 || e.Target.Length > 200)) throw new ArgumentException("字典欄位無效或超過 10,000 筆");
        return entries;
    }

    /// <summary>支援雙引號、逗號與欄位內換行，拒絕未關閉的引號。</summary>
    private static List<List<string>> ParseCsv(string text)
    {
        var rows = new List<List<string>>(); var row = new List<string>(); var field = new StringBuilder(); bool quoted = false;
        for (int i = 0; i < text.Length; i++)
        {
            char ch = text[i];
            if (ch == '"') { if (quoted && i + 1 < text.Length && text[i + 1] == '"') { field.Append('"'); i++; } else quoted = !quoted; }
            else if (ch == ',' && !quoted) { row.Add(field.ToString()); field.Clear(); }
            else if ((ch == '\r' || ch == '\n') && !quoted)
            { if (ch == '\r' && i + 1 < text.Length && text[i + 1] == '\n') i++; row.Add(field.ToString()); field.Clear(); rows.Add(row); row = new(); }
            else field.Append(ch);
        }
        if (quoted) throw new ArgumentException("CSV 引號未關閉");
        if (field.Length > 0 || row.Count > 0) { row.Add(field.ToString()); rows.Add(row); }
        return rows;
    }
}
