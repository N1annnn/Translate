using System.Diagnostics;
using System.Text.Json;
using System.Windows;
using System.Windows.Threading;
using LiveCaption.Core;
using LiveCaption.Windows.Native;

namespace LiveCaption.Windows;

/// <summary>Windows 入口；所有音訊擷取都由明確開始操作或診斷參數啟動。</summary>
internal static class Program
{
    /// <summary>初始化單一實例、資料路徑及原生介面，診斷模式不送出 AI 請求。</summary>
    [STAThread]
    public static void Main(string[] arguments)
    {
        string root = Argument(arguments, "--data-dir") ?? (File.Exists(Path.Combine(AppContext.BaseDirectory, "portable.flag"))
            ? Path.Combine(AppContext.BaseDirectory, "data")
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "LiveCaptionAI"));
        Directory.CreateDirectory(root);
        var log = new SafeLog(root);
        if (arguments.Contains("--capture-smoke")) { CaptureSmoke(root, log).GetAwaiter().GetResult(); return; }
        if (arguments.Contains("--setup-local") || arguments.Contains("--speech-smoke") || arguments.Contains("--translation-smoke"))
        { Environment.ExitCode = DiagnosticModes.RunAsync(arguments, root, log).GetAwaiter().GetResult(); return; }
        bool smoke = arguments.Contains("--smoke");
        using var mutex = new Mutex(true, "Local\\LiveCaptionAI-" + (smoke ? Guid.NewGuid().ToString("N") : Environment.UserName), out bool created);
        if (!created) { MessageBox.Show("LiveCaption AI 已在執行，請從系統匣開啟。", "LiveCaption AI"); return; }
        try
        {
            log.Write("INFO", "程式啟動 0.1.0");
            var app = new System.Windows.Application { ShutdownMode = ShutdownMode.OnMainWindowClose };
            app.DispatcherUnhandledException += (_, e) => { log.Write("ERROR", "UI " + e.Exception.GetType().Name); e.Handled = true;
                if (smoke) { File.WriteAllText(Path.Combine(root, "ui-error.txt"), e.Exception.ToString()); app.Shutdown(1); }
                else MessageBox.Show("發生介面錯誤，已記錄安全的錯誤摘要。", "LiveCaption AI"); };
            var window = new MainWindow(root, log, smoke);
            if (smoke)
            {
                var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
                timer.Tick += (_, _) => { timer.Stop(); window.WriteSmokeResult(); window.Quit(); };
                timer.Start();
            }
            app.Run(window);
            log.Write("INFO", "程式停止");
        }
        catch (Exception error)
        {
            log.Write("ERROR", "啟動失敗 " + error.GetType().Name);
            File.WriteAllText(Path.Combine(root, "startup-error.txt"), error.GetType().Name + ": " + error.Message);
            Environment.ExitCode = 1;
        }
    }

    /// <summary>讀取獨立命令列參數，避免固定開發者路徑。</summary>
    private static string? Argument(string[] args, string name) { int index = Array.IndexOf(args, name); return index >= 0 && index + 1 < args.Length ? Path.GetFullPath(args[index + 1]) : null; }

    /// <summary>實際讀取 WASAPI 三秒，只輸出統計、不保存或播放錄音。</summary>
    private static async Task CaptureSmoke(string root, SafeLog log)
    {
        var report = new Dictionary<string, object?> { ["at"] = DateTimeOffset.Now, ["type"] = "real-wasapi-capture" };
        try
        {
            report["devices"] = WasapiCapture.GetDevices();
            var capture = new WasapiCapture(); long samples = 0; double peak = 0;
            var states = new List<string>();
            capture.Samples += values => Interlocked.Add(ref samples, values.Length);
            capture.Meter += (value, _) => peak = Math.Max(peak, value);
            capture.Status += value => { lock (states) if (states.Count < 20) states.Add(value); };
            using var token = new CancellationTokenSource(TimeSpan.FromSeconds(3));
            await capture.RunAsync("default", token.Token);
            report["samples"] = samples; report["peak"] = peak; report["states"] = states;
            report["captureOpened"] = states.Any(x => x.StartsWith("音訊擷取中"));
            report["passed"] = samples > 0 && (bool)report["captureOpened"]!;
            report["privateBytes"] = Process.GetCurrentProcess().PrivateMemorySize64;
        }
        catch (Exception error) { report["passed"] = false; report["errorType"] = error.GetType().Name; report["error"] = error.Message; log.Write("WARNING", "WASAPI 診斷失敗 " + error.GetType().Name); }
        File.WriteAllText(Path.Combine(root, "capture-smoke.json"), JsonSerializer.Serialize(report, new JsonSerializerOptions(WireJson.Options) { WriteIndented = true }));
        if (report.GetValueOrDefault("passed") is not true) Environment.ExitCode = 1;
    }
}
