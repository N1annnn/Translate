using System.Collections.Concurrent;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Authentication;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Threading.Channels;
using LiveCaption.Core;

namespace LiveCaption.Sync;

/// <summary>已配對裝置只保存 token 雜湊；token 本身交由手機 Keychain 保存。</summary>
public sealed record PairedDevice(string Id, string Name, string TokenHash, DateTimeOffset PairedAt);

/// <summary>區網 TLS WebSocket 服務；只能綁定明確的私有 IPv4 或 loopback。</summary>
public sealed class DeviceSyncServer : IAsyncDisposable
{
    private readonly string _root;
    private readonly X509Certificate2 _certificate;
    private readonly ConcurrentDictionary<string, PairedDevice> _devices = new();
    private readonly ConcurrentDictionary<Guid, Peer> _peers = new();
    private readonly SemaphoreSlim _slots = new(8);
    private readonly CancellationTokenSource _stop = new();
    private TcpListener? _listener;
    private Task? _accept;
    private readonly ConcurrentBag<Task> _handlers = new();
    private string _pairCode = "";
    private DateTimeOffset _pairExpires;
    public event Action? DevicesChanged;
    public Func<string, Task<bool>>? ApprovePairing { get; set; }
    public string Fingerprint => Convert.ToHexString(SHA256.HashData(_certificate.RawData));
    public IReadOnlyList<PairedDevice> Devices => _devices.Values.OrderBy(x => x.Name).ToArray();
    public int ConnectedCount => _peers.Count;
    public bool IsRunning => _listener is not null;
    public int ListeningPort => _listener is null ? 0 : ((IPEndPoint)_listener.LocalEndpoint).Port;

    /// <summary>憑證私鑰由平台保護器加密；沒有安裝系統根憑證或關閉 TLS 驗證。</summary>
    public DeviceSyncServer(string root, Func<byte[], byte[]> protect, Func<byte[], byte[]> unprotect)
    {
        _root = root;
        string path = Path.Combine(root, "sync-identity.dpapi");
        if (File.Exists(path)) _certificate = X509CertificateLoader.LoadPkcs12(unprotect(File.ReadAllBytes(path)), null);
        else
        {
            using var key = ECDsa.Create(ECCurve.NamedCurves.nistP256);
            var request = new CertificateRequest("CN=LiveCaptionAI", key, HashAlgorithmName.SHA256);
            request.CertificateExtensions.Add(new X509BasicConstraintsExtension(false, false, 0, true));
            request.CertificateExtensions.Add(new X509KeyUsageExtension(X509KeyUsageFlags.DigitalSignature, true));
            _certificate = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5), DateTimeOffset.UtcNow.AddYears(1));
            File.WriteAllBytes(path, protect(_certificate.Export(X509ContentType.Pfx)));
        }
        string devices = Path.Combine(root, "paired-devices.json");
        if (File.Exists(devices))
            foreach (var device in JsonSerializer.Deserialize<PairedDevice[]>(File.ReadAllText(devices), WireJson.Options) ?? []) _devices[device.Id] = device;
    }

    /// <summary>只在使用者啟用後開啟區網服務，不自動修改 Windows 防火牆。</summary>
    public void Start(string address, int port = 51060)
    {
        IPAddress ip = IPAddress.Parse(address);
        if (!IsPrivate(ip)) throw new InvalidOperationException("只能使用區域網路或本機 IPv4，不能公開到網際網路");
        if (_listener is not null) throw new InvalidOperationException("同步服務已啟動");
        _listener = new TcpListener(ip, port); _listener.Start(8); _accept = AcceptAsync();
    }

    /// <summary>配對碼五分鐘後失效，成功一次立即失效；裝置仍需 Windows 使用者核准。</summary>
    public string NewPairingCode()
    {
        _pairCode = Convert.ToHexString(RandomNumberGenerator.GetBytes(12));
        _pairExpires = DateTimeOffset.UtcNow.AddMinutes(5);
        return _pairCode;
    }

    /// <summary>所有裝置各自持有有界佇列；過慢接收者斷線後需重新連線。</summary>
    public void Broadcast(Caption caption)
    {
        string message = WireJson.Serialize(new { type = "caption", caption });
        foreach (var peer in _peers.Values)
            if (!peer.Queue.Writer.TryWrite(message)) peer.Socket.Abort();
    }

    /// <summary>同步字典需使用者主動操作，不預設傳送字幕歷史。</summary>
    public void BroadcastDictionary(IReadOnlyList<DictionaryEntry> dictionary)
    {
        string message = WireJson.Serialize(new { type = "dictionary", entries = dictionary });
        foreach (var peer in _peers.Values) if (!peer.Queue.Writer.TryWrite(message)) peer.Socket.Abort();
    }

    /// <summary>撤銷 token 並斷開此裝置所有連線。</summary>
    public void Revoke(string deviceId)
    {
        _devices.TryRemove(deviceId, out _);
        foreach (var peer in _peers.Values.Where(p => p.Device.Id == deviceId)) peer.Socket.Abort();
        SaveDevices(); DevicesChanged?.Invoke();
    }

    /// <summary>限制同時進行的 TLS 握手及客戶端數量。</summary>
    private async Task AcceptAsync()
    {
        try
        {
            while (!_stop.IsCancellationRequested)
            {
                var client = await _listener!.AcceptTcpClientAsync(_stop.Token);
                if (!_slots.Wait(0)) { client.Dispose(); continue; }
                _handlers.Add(HandleAsync(client));
            }
        }
        catch (Exception e) when (e is OperationCanceledException or SocketException or ObjectDisposedException) { }
    }

    /// <summary>完成 TLS、授權與 RFC6455 握手；未授權者不取得任何字幕。</summary>
    private async Task HandleAsync(TcpClient client)
    {
        Guid connectionId = Guid.NewGuid();
        try
        {
            using (client)
            using (var tls = new SslStream(client.GetStream(), false))
            using (var handshake = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token))
            {
                handshake.CancelAfter(TimeSpan.FromSeconds(35));
                await tls.AuthenticateAsServerAsync(new SslServerAuthenticationOptions { ServerCertificate = _certificate,
                    EnabledSslProtocols = SslProtocols.Tls12 | SslProtocols.Tls13, ClientCertificateRequired = false }, handshake.Token);
                string header = await ReadHeaderAsync(tls, handshake.Token);
                string[] lines = header.Split("\r\n", StringSplitOptions.RemoveEmptyEntries);
                if (lines.Length < 3 || lines[0] != "GET /ws HTTP/1.1") return;
                var headers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                foreach (string line in lines.Skip(1))
                { int colon = line.IndexOf(':'); if (colon <= 0 || !headers.TryAdd(line[..colon].Trim(), line[(colon + 1)..].Trim())) return; }
                if (!headers.TryGetValue("Sec-WebSocket-Key", out string? wsKey) || Convert.FromBase64String(wsKey).Length != 16 ||
                    !headers.TryGetValue("Upgrade", out string? upgrade) || !upgrade.Equals("websocket", StringComparison.OrdinalIgnoreCase) ||
                    !headers.TryGetValue("Authorization", out string? authorization)) return;
                PairedDevice? device = null; string? newToken = null;
                if (authorization.StartsWith("Bearer "))
                {
                    string hash = HashToken(authorization[7..]);
                    device = _devices.Values.FirstOrDefault(d => FixedHash(d.TokenHash, hash));
                }
                else if (authorization.StartsWith("Pair ") && _pairExpires > DateTimeOffset.UtcNow && _pairCode.Length > 0 &&
                         FixedHash(HashToken(authorization[5..]), HashToken(_pairCode)))
                {
                    string name = headers.GetValueOrDefault("X-Device-Name", "iPhone/iPad");
                    name = name.Length > 80 ? name[..80] : name;
                    _pairCode = "";
                    if (ApprovePairing is null || !await ApprovePairing(name).WaitAsync(handshake.Token)) return;
                    newToken = Convert.ToHexString(RandomNumberGenerator.GetBytes(32));
                    device = new(Guid.NewGuid().ToString("N"), name, HashToken(newToken), DateTimeOffset.Now);
                    _devices[device.Id] = device; SaveDevices();
                }
                if (device is null) return;
                // WebSocket 協定規定的 SHA-1 握手；不作為授權或密碼儲存用途。
                string accept = Convert.ToBase64String(SHA1.HashData(Encoding.ASCII.GetBytes(wsKey + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")));
                await tls.WriteAsync(Encoding.ASCII.GetBytes($"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"), handshake.Token);
                using var socket = WebSocket.CreateFromStream(tls, true, null, TimeSpan.FromSeconds(20));
                var peer = new Peer(device, socket);
                _peers[connectionId] = peer; DevicesChanged?.Invoke();
                peer.Queue.Writer.TryWrite(WireJson.Serialize(new { type = "hello", protocolVersion = 1, deviceId = device.Id, token = newToken }));
                using var linked = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token);
                Task send = SendLoopAsync(peer, linked.Token);
                Task receive = ReceiveLoopAsync(socket, linked.Token);
                await Task.WhenAny(send, receive);
                linked.Cancel(); socket.Abort();
                try { await Task.WhenAll(send, receive); } catch (Exception e) when (e is OperationCanceledException or WebSocketException or IOException) { }
            }
        }
        catch (Exception e) when (e is IOException or AuthenticationException or OperationCanceledException or SocketException or WebSocketException or FormatException) { }
        finally { _peers.TryRemove(connectionId, out _); _slots.Release(); DevicesChanged?.Invoke(); }
    }

    /// <summary>慢速連線由握手逾時限制，HTTP 標頭最多 8KB。</summary>
    private static async Task<string> ReadHeaderAsync(Stream stream, CancellationToken token)
    {
        using var data = new MemoryStream(); byte[] one = new byte[1]; int matched = 0;
        while (data.Length < 8192)
        {
            if (await stream.ReadAsync(one, token) == 0) throw new IOException("連線結束");
            data.WriteByte(one[0]);
            matched = one[0] == "\r\n\r\n"[matched] ? matched + 1 : one[0] == '\r' ? 1 : 0;
            if (matched == 4) return Encoding.ASCII.GetString(data.ToArray());
        }
        throw new IOException("標頭超過大小限制");
    }

    /// <summary>每個連線只有一個寫入者，確保事件不交錯。</summary>
    private static async Task SendLoopAsync(Peer peer, CancellationToken token)
    {
        await foreach (string message in peer.Queue.Reader.ReadAllAsync(token))
            await peer.Socket.SendAsync(Encoding.UTF8.GetBytes(message), WebSocketMessageType.Text, true, token);
    }

    /// <summary>不接受手機控制電腦或上傳音訊；限制未使用輸入的大小。</summary>
    private static async Task ReceiveLoopAsync(WebSocket socket, CancellationToken token)
    {
        byte[] buffer = new byte[1024];
        while (socket.State == WebSocketState.Open)
        { var result = await socket.ReceiveAsync(buffer, token); if (result.MessageType == WebSocketMessageType.Close || !result.EndOfMessage) return; }
    }

    /// <summary>原子保存已配對裝置的名稱與 token 雜湊。</summary>
    private void SaveDevices()
    {
        lock (_devices)
        {
            string path = Path.Combine(_root, "paired-devices.json");
            File.WriteAllText(path + ".tmp", WireJson.Serialize(_devices.Values.ToArray())); File.Move(path + ".tmp", path, true);
        }
    }

    /// <summary>只接受 RFC1918 及本機位址。</summary>
    public static bool IsPrivate(IPAddress address)
    {
        byte[] bytes = address.GetAddressBytes();
        return bytes.Length == 4 && (bytes[0] == 127 || bytes[0] == 10 || bytes[0] == 172 && bytes[1] is >= 16 and <= 31 || bytes[0] == 192 && bytes[1] == 168);
    }
    /// <summary>使用標準雜湊保護高熵裝置 token 的靜態儲存。</summary>
    private static string HashToken(string token) => Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(token)));
    /// <summary>以標準固定時間比較驗證配對碼及高熵 token。</summary>
    private static bool FixedHash(string left, string right) => left.Length == right.Length && CryptographicOperations.FixedTimeEquals(Encoding.ASCII.GetBytes(left), Encoding.ASCII.GetBytes(right));

    /// <summary>停止監聽、取消客戶端並等待資源釋放。</summary>
    public async ValueTask DisposeAsync()
    {
        _stop.Cancel(); _listener?.Stop();
        foreach (var peer in _peers.Values) peer.Socket.Abort();
        if (_accept is not null) await _accept;
        try { await Task.WhenAll(_handlers.ToArray()); } catch (OperationCanceledException) { }
        _certificate.Dispose(); _stop.Dispose(); _slots.Dispose(); _listener = null;
    }

    /// <summary>每裝置限制 32 個待送事件，過載時不無限排隊。</summary>
    private sealed class Peer(PairedDevice device, WebSocket socket)
    {
        public PairedDevice Device { get; } = device;
        public WebSocket Socket { get; } = socket;
        public Channel<string> Queue { get; } = Channel.CreateBounded<string>(32);
    }
}
