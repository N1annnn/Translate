using System.Diagnostics;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>Windows 選用的 Argos 離線翻譯 sidecar，模型在行程內重用。</summary>
public sealed class OfflineTranslationProvider(AppSettings settings) : ITranslationProvider
{
    private Process? _process;
    public string Name => "Argos + OpenCC（離線）";

    /// <summary>開始錄音前檢查必要檔案；不會自動使用雲端付費替代。</summary>
    public void EnsureConfigured()
    {
        if (!File.Exists(settings.OfflinePythonPath) || !File.Exists(settings.OfflineBridgePath) || !Directory.Exists(settings.OfflineModelsPath))
            throw new InvalidOperationException("尚未安裝免費離線翻譯，請執行 scripts/setup-offline.ps1，或先選擇僅辨識原文");
    }

    /// <summary>輸入 JSON 使用 stdin，避免把原文與憑證放進命令列。</summary>
    public async Task<string> TranslateAsync(string source, string language, string context, IReadOnlyList<DictionaryEntry> glossary, CancellationToken cancellationToken)
    {
        if (!OperatingSystem.IsWindows()) throw new PlatformNotSupportedException("Argos sidecar 目前僅提供 Windows；iOS 使用雲端翻譯或接收字幕");
        EnsureConfigured();
        if (_process is null || _process.HasExited)
        {
            var start = new ProcessStartInfo(settings.OfflinePythonPath) { UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = System.Text.Encoding.UTF8, StandardInputEncoding = System.Text.Encoding.UTF8 };
            start.ArgumentList.Add("-u"); start.ArgumentList.Add(settings.OfflineBridgePath);
            start.Environment["ARGOS_PACKAGES_DIR"] = settings.OfflineModelsPath;
            start.Environment["XDG_DATA_HOME"] = Path.Combine(settings.OfflineModelsPath, ".data");
            start.Environment["XDG_CACHE_HOME"] = Path.Combine(settings.OfflineModelsPath, ".cache");
            start.Environment["XDG_CONFIG_HOME"] = Path.Combine(settings.OfflineModelsPath, ".config");
            start.Environment["ARGOS_DEVICE_TYPE"] = "cpu";
            start.Environment["ARGOS_MODEL_PROVIDER"] = "OPENNMT";
            start.Environment["ARGOS_CHUNK_TYPE"] = "NONE";
            _process = Process.Start(start) ?? throw new IOException("離線翻譯引擎無法啟動");
            _process.ErrorDataReceived += (_, _) => { }; _process.BeginErrorReadLine();
        }
        await _process.StandardInput.WriteLineAsync(WireJson.Serialize(new { source, language, glossary }).AsMemory(), cancellationToken);
        await _process.StandardInput.FlushAsync(cancellationToken);
        string? line = await _process.StandardOutput.ReadLineAsync(cancellationToken);
        if (line is null || line.Length > 100_000) throw new IOException("離線翻譯引擎回應異常");
        using var json = JsonDocument.Parse(line);
        if (json.RootElement.TryGetProperty("error", out _)) throw new InvalidOperationException("Argos 尚未安裝所需語言模型，或來源語言未指定");
        return json.RootElement.GetProperty("translation").GetString()!;
    }

    /// <summary>停止時釋放 sidecar 及模型記憶體。</summary>
    public async ValueTask DisposeAsync()
    {
        if (_process is { HasExited: false }) { _process.Kill(true); await _process.WaitForExitAsync(); }
        _process?.Dispose();
    }
}
