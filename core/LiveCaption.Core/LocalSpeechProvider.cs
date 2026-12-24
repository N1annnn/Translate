using System.Diagnostics;
using System.Net.Http.Headers;
using System.Net.Sockets;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>管理單一 whisper.cpp server 行程，模型只在工作階段啟動時載入。</summary>
public sealed class LocalSpeechProvider(AppSettings settings, Action<string>? status = null) : ISpeechProvider
{
    private readonly HttpClient _http = new() { Timeout = TimeSpan.FromSeconds(120) };
    private readonly SemaphoreSlim _startup = new(1, 1);
    private Process? _process;
    private Uri? _endpoint;
    public string Name => "whisper.cpp / " + Path.GetFileNameWithoutExtension(settings.LocalModelPath);

    /// <summary>確認兩個本機檔案後啟動 server，不自動從網路下載或執行任意來源。</summary>
    public async Task EnsureStartedAsync(CancellationToken token)
    {
        await _startup.WaitAsync(token);
        try
        {
            if (_process is { HasExited: false } && _endpoint is not null) return;
            if (!File.Exists(settings.LocalServerPath)) throw new FileNotFoundException("尚未安裝 whisper-server；請到 AI 模型頁設定");
            if (!File.Exists(settings.LocalModelPath)) throw new FileNotFoundException("尚未下載本機辨識模型");
            using var portProbe = new TcpListener(System.Net.IPAddress.Loopback, 0);
            portProbe.Start();
            int port = ((System.Net.IPEndPoint)portProbe.LocalEndpoint).Port;
            portProbe.Stop();
            var start = new ProcessStartInfo(settings.LocalServerPath) { UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardOutput = true, RedirectStandardError = true, WorkingDirectory = Path.GetDirectoryName(settings.LocalServerPath)! };
            foreach (string argument in new[] { "--host", "127.0.0.1", "--port", port.ToString(), "--model", settings.LocalModelPath, "--language", "auto" })
                start.ArgumentList.Add(argument);
            _process?.Dispose();
            _process = Process.Start(start) ?? throw new IOException("無法啟動 whisper-server");
            // 持續排空輸出，避免子行程管線塞滿；不把可能包含原文的內容寫入 Log。
            _process.OutputDataReceived += (_, _) => { };
            _process.ErrorDataReceived += (_, _) => { };
            _process.BeginOutputReadLine(); _process.BeginErrorReadLine();
            _endpoint = new Uri($"http://127.0.0.1:{port}/inference");
            status?.Invoke("正在載入本機模型，首次啟動需要較長時間");
            for (int i = 0; i < 240; i++)
            {
                token.ThrowIfCancellationRequested();
                if (_process.HasExited) throw new IOException("whisper-server 已結束；請確認模型、VC++ Runtime 及 GPU 依賴");
                try
                {
                    using var connection = new TcpClient();
                    await connection.ConnectAsync(System.Net.IPAddress.Loopback, port, token);
                    status?.Invoke("本機辨識引擎已就緒");
                    return;
                }
                catch (SocketException) { await Task.Delay(250, token); }
            }
            throw new TimeoutException("本機模型載入逾時");
        }
        finally { _startup.Release(); }
    }

    /// <summary>在記憶體產生 WAV，送到只綁定 loopback 的模型行程。</summary>
    public async Task<Transcript> RecognizeAsync(AudioSegment segment, string language, CancellationToken cancellationToken)
    {
        await EnsureStartedAsync(cancellationToken);
        var clock = Stopwatch.StartNew();
        using var multipart = new MultipartFormDataContent();
        var audio = new ByteArrayContent(WavAudio.Encode(segment.Samples));
        audio.Headers.ContentType = new MediaTypeHeaderValue("audio/wav");
        multipart.Add(audio, "file", "segment.wav");
        multipart.Add(new StringContent("verbose_json"), "response_format");
        multipart.Add(new StringContent(language), "language");
        multipart.Add(new StringContent("0.0"), "temperature");
        using var response = await _http.PostAsync(_endpoint, multipart, cancellationToken);
        if (!response.IsSuccessStatusCode) throw new IOException($"本機辨識引擎錯誤（HTTP {(int)response.StatusCode}）");
        using var json = JsonDocument.Parse(await response.Content.ReadAsStringAsync(cancellationToken));
        string text = json.RootElement.TryGetProperty("text", out var content) ? content.GetString() ?? "" : "";
        if (text.Length > 20_000) throw new IOException("辨識結果長度異常");
        string detected = json.RootElement.TryGetProperty("language", out var identified) ? identified.GetString() ?? language : language;
        detected = detected.ToLowerInvariant() switch
        { "english" => "en", "korean" => "ko", "japanese" => "ja", "chinese" => "zh", "french" => "fr", "german" => "de", "spanish" => "es", _ => detected };
        return new(text.Trim(), detected, Name, clock.Elapsed.TotalMilliseconds);
    }

    /// <summary>只停止本程式建立的行程，沒有全系統 process name 終止操作。</summary>
    public async ValueTask DisposeAsync()
    {
        if (_process is { HasExited: false })
        {
            _process.Kill(entireProcessTree: true);
            await _process.WaitForExitAsync();
        }
        _process?.Dispose();
        _http.Dispose();
        _startup.Dispose();
    }
}
