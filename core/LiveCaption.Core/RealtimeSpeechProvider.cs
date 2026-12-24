using System.Diagnostics;
using System.Net.WebSockets;
using System.Text;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>官方 Realtime transcription；客戶端完成 VAD 分段後提交，連線跨片段重用。</summary>
public sealed class RealtimeSpeechProvider(Func<string> getKey, AppSettings settings, BudgetManager budget) : ISpeechProvider
{
    private ClientWebSocket? _socket;
    public string Name => settings.RealtimeModel;
    public event Action<string>? Partial;

    /// <summary>設定 24kHz PCM、transcription session，停用不支援的 server VAD。</summary>
    private async Task ConnectAsync(CancellationToken token)
    {
        if (_socket?.State == WebSocketState.Open) return;
        _socket?.Dispose();
        _socket = new ClientWebSocket();
        _socket.Options.SetRequestHeader("Authorization", "Bearer " + getKey());
        await _socket.ConnectAsync(new Uri("wss://api.openai.com/v1/realtime?intent=transcription"), token);
        await SendAsync(new { type = "session.update", session = new { type = "transcription", audio = new {
            input = new { format = new { type = "audio/pcm", rate = 24000 }, transcription = new { model = Name }, turn_detection = (object?)null }
        } } }, token);
        for (int i = 0; i < 20; i++)
        {
            using var json = await ReceiveAsync(token);
            string type = json.RootElement.GetProperty("type").GetString() ?? "";
            if (type == "session.updated") return;
            if (type == "error") throw new ApiFailureException("Realtime 設定被拒絕，請確認模型及權限", 400);
        }
        throw new IOException("Realtime 未確認設定");
    }

    /// <summary>序列提交音訊，僅 completed 事件成為最終字幕，delta 不寫入歷史。</summary>
    public async Task<Transcript> RecognizeAsync(AudioSegment segment, string language, CancellationToken cancellationToken)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(TimeSpan.FromSeconds(40));
        var token = timeout.Token;
        var clock = Stopwatch.StartNew();
        var reservation = budget.Reserve(Name, "", segment.Samples.Length / 16000d);
        try
        {
            await ConnectAsync(token);
            var converter = new StreamingResampler(16000, 24000);
            byte[] wav = WavAudio.Encode(converter.Convert(segment.Samples), 24000);
            for (int offset = 44; offset < wav.Length; offset += 4800)
            {
                string pcm = Convert.ToBase64String(wav, offset, Math.Min(4800, wav.Length - offset));
                await SendAsync(new { type = "input_audio_buffer.append", audio = pcm }, token);
            }
            await SendAsync(new { type = "input_audio_buffer.commit" }, token);
            var partial = new StringBuilder();
            while (true)
            {
                using var json = await ReceiveAsync(token);
                var root = json.RootElement;
                string type = root.GetProperty("type").GetString() ?? "";
                if (type == "conversation.item.input_audio_transcription.delta")
                {
                    partial.Append(root.GetProperty("delta").GetString());
                    if (partial.Length > 20_000) throw new IOException("Realtime 結果超過上限");
                    Partial?.Invoke(partial.ToString());
                }
                if (type == "conversation.item.input_audio_transcription.completed")
                {
                    var (input, output) = OpenAiApi.ReadUsage(root);
                    budget.Complete(reservation, input, output);
                    return new(root.GetProperty("transcript").GetString() ?? "", language, Name, clock.Elapsed.TotalMilliseconds);
                }
                if (type is "error" or "conversation.item.input_audio_transcription.failed")
                    throw new ApiFailureException("Realtime 辨識失敗，請確認額度與模型權限", 400);
            }
        }
        catch
        {
            budget.Complete(reservation, 0, 0, "realtime-interrupted-unknown");
            _socket?.Abort();
            // 下一片段重新連線；不重送可能已計費的片段。
            throw;
        }
    }

    /// <summary>只傳送文字協定事件。</summary>
    private async Task SendAsync<T>(T value, CancellationToken token) =>
        await _socket!.SendAsync(Encoding.UTF8.GetBytes(WireJson.Serialize(value)), WebSocketMessageType.Text, true, token);

    /// <summary>接收完整事件並限制大小，處理關閉連線。</summary>
    private async Task<JsonDocument> ReceiveAsync(CancellationToken token)
    {
        byte[] block = new byte[8192];
        using var data = new MemoryStream();
        WebSocketReceiveResult result;
        do
        {
            result = await _socket!.ReceiveAsync(block, token);
            if (result.MessageType == WebSocketMessageType.Close) throw new IOException("Realtime 連線已關閉");
            if (data.Length + result.Count > 1_000_000) throw new IOException("Realtime 事件超過大小上限");
            data.Write(block, 0, result.Count);
        } while (!result.EndOfMessage);
        return JsonDocument.Parse(data.ToArray());
    }

    /// <summary>取消工作後釋放持續連線。</summary>
    public ValueTask DisposeAsync() { _socket?.Abort(); _socket?.Dispose(); return ValueTask.CompletedTask; }
}
