using System.Diagnostics;
using System.Text;
using System.Text.Json;
using LiveCaption.Core;

namespace LiveCaption.Windows;

/// <summary>不呼叫付費服務的本機安裝、辨識與翻譯診斷，結果寫入指定資料夾。</summary>
internal static class DiagnosticModes
{
    /// <summary>所有診斷由明確參數啟動，不擷取背景音訊或讀取 API Key。</summary>
    public static async Task<int> RunAsync(string[] arguments, string root, SafeLog log)
    {
        var report = new Dictionary<string, object?> { ["at"] = DateTimeOffset.Now, ["paidRequests"] = false };
        string mode = arguments.Contains("--setup-local") ? "setup-local" : arguments.Contains("--speech-smoke") ? "speech-smoke" : "translation-smoke";
        var elapsed = Stopwatch.StartNew();
        try
        {
            var settings = AppSettings.Load(root);
            using var cancel = new CancellationTokenSource(TimeSpan.FromMinutes(mode == "setup-local" ? 20 : 3));
            if (mode == "setup-local")
            {
                using var manager = new ModelManager(Path.Combine(root, "models"));
                var progress = new InlineProgress(message => log.Write("INFO", message));
                settings.LocalServerPath = await manager.InstallRuntimeAsync(progress, cancel.Token);
                settings.LocalModelPath = await manager.DownloadModelAsync(Value(arguments, "--model") ?? "tiny", progress, cancel.Token);
                settings.SpeechProvider = "local";
                settings.Save(root);
                report["runtimeVersion"] = ModelManager.RuntimeVersion;
                report["server"] = settings.LocalServerPath;
                report["model"] = settings.LocalModelPath;
            }
            else if (mode == "speech-smoke")
            {
                string path = Value(arguments, "--wav") ?? throw new ArgumentException("請使用 --wav 指定既有的 16kHz 單聲道 PCM16 WAV");
                float[] samples = ReadWave(File.ReadAllBytes(Path.GetFullPath(path)));
                await using var speech = new LocalSpeechProvider(settings);
                var transcript = await speech.RecognizeAsync(new AudioSegment(1, 0, samples.Length / 16000d, samples, Stopwatch.GetTimestamp()),
                    Value(arguments, "--language") ?? "auto", cancel.Token);
                report["transcript"] = transcript;
                report["audioSeconds"] = samples.Length / 16000d;
                if (string.IsNullOrWhiteSpace(transcript.Text)) throw new IOException("本機模型沒有回傳辨識文字");
                if (settings.TranslationProvider == "local")
                {
                    await using var translator = new OfflineTranslationProvider(settings);
                    report["translation"] = await translator.TranslateAsync(transcript.Text, transcript.Language, "", SqliteStore.DefaultDictionary, cancel.Token);
                }
            }
            else
            {
                await using var translator = new OfflineTranslationProvider(settings);
                var results = new List<object>();
                foreach (var (language, source) in new[] { ("en", "Hello, thank you for watching."), ("ko", "안녕하세요. 만나서 반갑습니다."), ("ja", "こんにちは。今日はいい天気ですね。") })
                {
                    var clock = Stopwatch.StartNew();
                    string target = await translator.TranslateAsync(source, language, "", [], cancel.Token);
                    bool passed = target.Any(c => c is >= '\u3400' and <= '\u9fff') && target != source;
                    results.Add(new { language, source, translation = target, milliseconds = clock.Elapsed.TotalMilliseconds, passed });
                    if (!passed) throw new IOException("離線翻譯未產生中文結果");
                }
                report["cases"] = results;
            }
            report["passed"] = true;
        }
        catch (Exception error)
        {
            report["passed"] = false; report["errorType"] = error.GetType().Name; report["error"] = error.Message;
            log.Write("ERROR", mode + " " + error.GetType().Name);
        }
        report["elapsedMs"] = elapsed.Elapsed.TotalMilliseconds;
        report["privateBytes"] = Process.GetCurrentProcess().PrivateMemorySize64;
        File.WriteAllText(Path.Combine(root, mode + ".json"), JsonSerializer.Serialize(report, new JsonSerializerOptions(WireJson.Options) { WriteIndented = true }));
        return report["passed"] is true ? 0 : 1;
    }

    /// <summary>依 RIFF 區塊讀取 WAV，忽略非音訊中繼資料並拒絕未支援的格式。</summary>
    public static float[] ReadWave(byte[] bytes)
    {
        if (bytes.Length < 44 || Encoding.ASCII.GetString(bytes, 0, 4) != "RIFF" || Encoding.ASCII.GetString(bytes, 8, 4) != "WAVE") throw new IOException("不是有效 WAV");
        bool format = false;
        for (int offset = 12; offset + 8 <= bytes.Length;)
        {
            string id = Encoding.ASCII.GetString(bytes, offset, 4);
            int count = BitConverter.ToInt32(bytes, offset + 4); int start = offset + 8;
            if (count < 0 || count > bytes.Length - start) throw new IOException("WAV 區塊長度無效");
            if (id == "fmt ")
            {
                format = count >= 16 && BitConverter.ToUInt16(bytes, start) == 1 && BitConverter.ToUInt16(bytes, start + 2) == 1 &&
                    BitConverter.ToInt32(bytes, start + 4) == 16000 && BitConverter.ToUInt16(bytes, start + 14) == 16;
            }
            if (id == "data")
            {
                if (!format || count % 2 != 0 || count > 16000 * 2 * 180) throw new IOException("診斷需 16kHz、單聲道、PCM16，最長三分鐘");
                var samples = new float[count / 2];
                for (int i = 0; i < samples.Length; i++) samples[i] = BitConverter.ToInt16(bytes, start + i * 2) / 32768f;
                return samples;
            }
            offset = checked(start + count + (count & 1));
        }
        throw new IOException("WAV 沒有音訊區塊");
    }

    /// <summary>讀取一般字串參數，不把模型名稱誤當成檔案路徑。</summary>
    private static string? Value(string[] arguments, string name) { int index = Array.IndexOf(arguments, name); return index >= 0 && index + 1 < arguments.Length ? arguments[index + 1] : null; }

    /// <summary>診斷沒有 UI 同步內容，使用同步進度回呼避免背景例外。</summary>
    private sealed class InlineProgress(Action<string> report) : IProgress<string>
    {
        /// <summary>以安全日誌同步接收下載進度。</summary>
        public void Report(string value) => report(value);
    }
}
