using System.Text.RegularExpressions;

namespace LiveCaption.Core;

/// <summary>有上限的輪替日誌；只記錄事件摘要，不記錄原始字幕或音訊。</summary>
public sealed partial class SafeLog(string root)
{
    private readonly object _gate = new();
    public string FilePath { get; } = Path.Combine(root, "logs", "app.log");
    [GeneratedRegex(@"sk-[A-Za-z0-9_\-]+|(?i:Bearer\s+)\S+")] private static partial Regex Secrets();

    /// <summary>遮蔽憑證，超過 2MB 輪替，最多保留五個檔案。</summary>
    public void Write(string level, string message)
    {
        lock (_gate)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
            if (File.Exists(FilePath) && new FileInfo(FilePath).Length > 2_000_000)
            {
                for (int i = 3; i >= 1; i--)
                    if (File.Exists(FilePath + "." + i)) File.Move(FilePath + "." + i, FilePath + "." + (i + 1), true);
                File.Move(FilePath, FilePath + ".1", true);
            }
            File.AppendAllText(FilePath, $"{DateTimeOffset.Now:O} {level} {Secrets().Replace(message, "[REDACTED]").Replace('\r', ' ').Replace('\n', ' ')}{Environment.NewLine}");
        }
    }
}
