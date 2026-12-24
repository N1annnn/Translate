using System.Diagnostics;
using System.Threading.Channels;

namespace LiveCaption.Core;

/// <summary>跨平台串行推論管線，保持字幕順序與有界佇列。</summary>
public sealed class SessionPipeline : IAsyncDisposable
{
    private readonly AppSettings _settings;
    private readonly ISpeechProvider _speech;
    private readonly ITranslationProvider _translation;
    private readonly SqliteStore _store;
    private readonly SafeLog _log;
    private readonly Channel<AudioSegment> _queue;
    private readonly AudioSegmenter _segmenter;
    private readonly CaptionContext _context;
    private readonly CancellationTokenSource _cancel = new();
    private Task? _worker;
    private int _pending;
    private int _overloads;
    private readonly Queue<double> _latencies = new();
    public string SessionId { get; } = Guid.NewGuid().ToString("N");
    public event Action<Caption>? CaptionReady;
    public event Action<string>? Status;
    public event Action? BudgetStopped;
    public int Pending => Volatile.Read(ref _pending);
    public int Overloads => Volatile.Read(ref _overloads);
    public (double Average, double P95) Latency
    {
        get { lock (_latencies) { var sorted = _latencies.Order().ToArray(); return sorted.Length == 0 ? (0, 0) : (sorted.Average(), sorted[(int)Math.Ceiling(sorted.Length * .95) - 1]); } }
    }

    /// <summary>設定快照確保同一工作階段的模型、預算與音訊時序一致。</summary>
    public SessionPipeline(AppSettings settings, ISpeechProvider speech, ITranslationProvider translation,
        SqliteStore store, SafeLog log, string? sessionId = null)
    {
        _settings = settings.Snapshot(); _speech = speech; _translation = translation; _store = store; _log = log;
        if (sessionId is not null) SessionId = sessionId;
        _queue = Channel.CreateBounded<AudioSegment>(new BoundedChannelOptions(_settings.QueueLimit) { SingleReader = true, SingleWriter = true });
        _segmenter = new(_settings); _context = new(_settings.ContextCharacters);
    }

    /// <summary>建立單一工作執行緒；沒有使用者開始操作就不呼叫。</summary>
    public void Start()
    {
        if (_worker is not null) throw new InvalidOperationException("工作階段已啟動");
        if (_settings.SaveHistory) _store.StartSession(SessionId, _settings.DeviceName);
        _log.Write("INFO", "工作階段開始");
        _worker = Task.Run(ProcessAsync);
    }

    /// <summary>僅由擷取執行緒輸入；滿載時明確報告略過，不讓音訊緩衝無限成長。</summary>
    public void Push(float[] samples)
    {
        if (_cancel.IsCancellationRequested) return;
        foreach (var segment in _segmenter.Push(samples))
        {
            Interlocked.Increment(ref _pending);
            if (_queue.Writer.TryWrite(segment)) continue;
            Interlocked.Decrement(ref _pending);
            Interlocked.Increment(ref _overloads);
            Status?.Invoke("處理佇列已滿，已略過一段音訊；請選擇較小模型或延長分段");
            _log.Write("WARNING", "處理佇列滿載，略過音訊片段");
        }
    }

    /// <summary>辨識與翻譯逐段處理；錯誤結果不寫成正常翻譯字幕。</summary>
    private async Task ProcessAsync()
    {
        try
        {
            await foreach (var segment in _queue.Reader.ReadAllAsync(_cancel.Token))
            {
                Interlocked.Decrement(ref _pending);
                try
                {
                    Status?.Invoke("語音辨識中");
                    var transcript = await _speech.RecognizeAsync(segment, _settings.SourceLanguage, _cancel.Token);
                    string source = _context.Deduplicate(transcript.Text, segment.StartSeconds, segment.EndSeconds);
                    if (source.Length == 0) continue;
                    Status?.Invoke("翻譯中");
                    var timer = Stopwatch.StartNew();
                    var dictionary = _store.GetDictionary(_settings.DictionaryProfile);
                    string target = await _translation.TranslateAsync(source, transcript.Language, _context.Text, dictionary, _cancel.Token);
                    double elapsed = Stopwatch.GetElapsedTime(segment.CapturedAt).TotalMilliseconds;
                    // 最後一個樣本到字幕可用的延遲；不把分段等待時間隱藏成完整 E2E。
                    var caption = new Caption(SessionId, segment.Sequence, segment.StartSeconds, segment.EndSeconds, source, target,
                        transcript.Language, transcript.Model, _translation.Name, transcript.Milliseconds,
                        timer.Elapsed.TotalMilliseconds, elapsed + (segment.EndSeconds - segment.StartSeconds) * 1000, _settings.DeviceName);
                    _context.Add(source, target);
                    lock (_latencies) { _latencies.Enqueue(caption.EndToEndMs); while (_latencies.Count > 500) _latencies.Dequeue(); }
                    if (_settings.SaveHistory) _store.SaveCaption(caption);
                    CaptionReady?.Invoke(caption);
                    Status?.Invoke("等待下一段語音");
                }
                catch (BudgetExceededException error)
                {
                    Status?.Invoke(error.Message); _log.Write("WARNING", "預算上限停止工作階段");
                    BudgetStopped?.Invoke(); _cancel.Cancel(); break;
                }
                catch (OperationCanceledException) when (_cancel.IsCancellationRequested) { break; }
                catch (Exception error)
                {
                    Status?.Invoke(error is ApiFailureException or InvalidOperationException or FileNotFoundException or TimeoutException
                        ? error.Message : $"處理失敗：{error.GetType().Name}；可停止後重新開始");
                    _log.Write("ERROR", "字幕處理失敗 " + error.GetType().Name);
                }
            }
        }
        catch (OperationCanceledException) when (_cancel.IsCancellationRequested) { }
    }

    /// <summary>立即取消推論與排隊工作，完成後才允許再次開始。</summary>
    public async ValueTask DisposeAsync()
    {
        _cancel.Cancel(); _queue.Writer.TryComplete();
        if (_worker is not null) await _worker;
        await _speech.DisposeAsync(); await _translation.DisposeAsync();
        if (_settings.SaveHistory) _store.EndSession(SessionId);
        _cancel.Dispose(); _log.Write("INFO", "工作階段停止，資源已釋放");
    }
}
