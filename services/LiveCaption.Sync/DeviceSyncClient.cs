using System.Net.Security;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using LiveCaption.Core;

namespace LiveCaption.Sync;

/// <summary>Windows/iOS 共用的區網字幕接收器，使用人工確認的憑證指紋與配對授權。</summary>
public sealed class DeviceSyncClient
{
    public event Action<Caption>? CaptionReceived;
    public event Action<IReadOnlyList<DictionaryEntry>>? DictionaryReceived;
    public event Action<string>? Status;
    public event Action<string>? TokenReceived;
    private readonly Dictionary<string, long> _lastSequences = new();

    /// <summary>只接受 wss 私有 IP；自簽憑證必須與配對時的 SHA-256 指紋完全相符。</summary>
    public async Task RunAsync(string address, string fingerprint, string credential, bool pairing, string deviceName, CancellationToken token)
    {
        var uri = new Uri(address);
        if (uri.Scheme != "wss" || uri.AbsolutePath != "/ws" || !System.Net.IPAddress.TryParse(uri.Host, out var ip) || !DeviceSyncServer.IsPrivate(ip))
            throw new ArgumentException("請使用 Windows 顯示的 wss://區網IPv4:51060/ws");
        string expected = fingerprint.Replace(":", "").Replace(" ", "").ToUpperInvariant();
        if (expected.Length != 64 || expected.Any(c => !Uri.IsHexDigit(c))) throw new ArgumentException("憑證指紋需為 64 位十六進位字元");
        int attempt = 0;
        while (!token.IsCancellationRequested)
        {
            try
            {
                using var socket = new ClientWebSocket();
                socket.Options.RemoteCertificateValidationCallback = (_, certificate, _, _) => certificate is not null &&
                    CryptographicOperations.FixedTimeEquals(SHA256.HashData(certificate.GetRawCertData()), Convert.FromHexString(expected));
                socket.Options.SetRequestHeader("Authorization", (pairing ? "Pair " : "Bearer ") + credential);
                socket.Options.SetRequestHeader("X-Device-Name", Uri.EscapeDataString(deviceName));
                Status?.Invoke(pairing ? "等待 Windows 核准配對" : "正在連接 Windows");
                using var connect = CancellationTokenSource.CreateLinkedTokenSource(token); connect.CancelAfter(TimeSpan.FromSeconds(40));
                await socket.ConnectAsync(uri, connect.Token);
                attempt = 0;
                Status?.Invoke("已安全連線，等待字幕");
                while (socket.State == WebSocketState.Open)
                {
                    using var json = await ReceiveAsync(socket, token);
                    var root = json.RootElement;
                    switch (root.GetProperty("type").GetString())
                    {
                        case "hello":
                            if (root.TryGetProperty("token", out var auth) && auth.ValueKind == JsonValueKind.String)
                            { credential = auth.GetString()!; pairing = false; TokenReceived?.Invoke(credential); }
                            break;
                        case "caption":
                            var caption = root.GetProperty("caption").Deserialize<Caption>(WireJson.Options)!;
                            if (caption.Sequence <= _lastSequences.GetValueOrDefault(caption.SessionId)) break;
                            if (_lastSequences.Count > 50) _lastSequences.Clear();
                            _lastSequences[caption.SessionId] = caption.Sequence;
                            CaptionReceived?.Invoke(caption);
                            break;
                        case "dictionary": DictionaryReceived?.Invoke(root.GetProperty("entries").Deserialize<DictionaryEntry[]>(WireJson.Options) ?? []); break;
                    }
                }
            }
            catch (OperationCanceledException) when (token.IsCancellationRequested) { break; }
            catch (Exception error) when (error is WebSocketException or IOException or OperationCanceledException)
            {
                if (pairing) throw new IOException("配對未完成；請確認 Windows 授權、區網、防火牆及配對碼是否過期");
                Status?.Invoke("區網中斷，正在重新連線");
                await Task.Delay(TimeSpan.FromSeconds(Math.Min(15, Math.Pow(2, Math.Min(attempt++, 4)))), token);
            }
        }
        Status?.Invoke("字幕接收已停止");
    }

    /// <summary>字幕與字典事件最多 2MB，防止異常來源持續增加記憶體。</summary>
    private static async Task<JsonDocument> ReceiveAsync(ClientWebSocket socket, CancellationToken token)
    {
        using var data = new MemoryStream(); byte[] buffer = new byte[8192]; WebSocketReceiveResult result;
        do
        {
            result = await socket.ReceiveAsync(buffer, token);
            if (result.MessageType == WebSocketMessageType.Close) throw new IOException("Windows 已關閉連線");
            if (data.Length + result.Count > 2_000_000) throw new IOException("同步訊息過大");
            data.Write(buffer, 0, result.Count);
        } while (!result.EndOfMessage);
        return JsonDocument.Parse(data.ToArray());
    }
}
