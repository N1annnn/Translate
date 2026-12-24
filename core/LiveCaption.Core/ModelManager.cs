using System.IO.Compression;
using System.Security.Cryptography;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>從上游官方來源下載，驗證 SHA-256 後才將 .part 提升為可用模型。</summary>
public sealed class ModelManager(string directory) : IDisposable
{
    private readonly HttpClient _http = CreateClient();
    public const string RuntimeVersion = "v1.9.2";
    public static readonly string[] Models = ["tiny", "base", "small", "medium", "large-v3"];

    /// <summary>GitHub API 需要明確 User-Agent，下載時沿用系統 TLS 信任。</summary>
    private static HttpClient CreateClient()
    {
        var client = new HttpClient { Timeout = TimeSpan.FromHours(1) };
        client.DefaultRequestHeaders.UserAgent.ParseAdd("LiveCaptionAI/0.1.0");
        return client;
    }

    /// <summary>讀取 Hugging Face LFS 的 SHA-256，並使用同一 commit 的不可變下載網址。</summary>
    public async Task<string> DownloadModelAsync(string name, IProgress<string> progress, CancellationToken token)
    {
        if (!Models.Contains(name)) throw new ArgumentException("不支援的模型");
        Directory.CreateDirectory(directory);
        string filename = "ggml-" + name + ".bin";
        using var metadata = JsonDocument.Parse(await _http.GetStringAsync("https://huggingface.co/api/models/ggerganov/whisper.cpp?blobs=true", token));
        var file = metadata.RootElement.GetProperty("siblings").EnumerateArray().Single(x => x.GetProperty("rfilename").GetString() == filename);
        string hash = file.GetProperty("lfs").GetProperty("sha256").GetString()!;
        string revision = metadata.RootElement.GetProperty("sha").GetString()!;
        if (hash.Length != 64 || hash.Any(c => !Uri.IsHexDigit(c)) || revision.Any(c => !Uri.IsHexDigit(c))) throw new IOException("上游未提供有效的模型完整性資訊");
        string path = Path.Combine(directory, filename);
        await DownloadCheckedAsync(new Uri($"https://huggingface.co/ggerganov/whisper.cpp/resolve/{revision}/{filename}"), path, hash, progress, token);
        return path;
    }

    /// <summary>只選官方 Windows x64 CPU 發布；缺少官方 digest 時停止自動安裝。</summary>
    public async Task<string> InstallRuntimeAsync(IProgress<string> progress, CancellationToken token)
    {
        // 最新標籤不一定附二進位檔；固定使用已驗證包含 server 的官方 CPU 發布。
        using var metadata = JsonDocument.Parse(await _http.GetStringAsync($"https://api.github.com/repos/ggml-org/whisper.cpp/releases/tags/{RuntimeVersion}", token));
        var candidates = metadata.RootElement.GetProperty("assets").EnumerateArray().Where(x => x.GetProperty("name").GetString() == "whisper-bin-x64.zip").ToArray();
        if (candidates.Length != 1) throw new IOException("官方發布未提供預期的 x64 CPU 套件；請依文件手動安裝");
        var asset = candidates[0];
        string? digest = asset.TryGetProperty("digest", out var d) ? d.GetString() : null;
        if (digest is null || !digest.StartsWith("sha256:")) throw new IOException("官方套件沒有 SHA-256 digest，請手動驗證後設定 whisper-server.exe");
        Directory.CreateDirectory(directory);
        string zip = Path.Combine(directory, "whisper-runtime.zip");
        await DownloadCheckedAsync(new Uri(asset.GetProperty("browser_download_url").GetString()!), zip, digest[7..], progress, token);
        string target = Path.Combine(directory, "runtime-" + metadata.RootElement.GetProperty("tag_name").GetString()!.Replace('/', '_').Replace('\\', '_'));
        Directory.CreateDirectory(target);
        using (var archive = ZipFile.OpenRead(zip))
            foreach (var entry in archive.Entries)
            {
                string output = Path.GetFullPath(Path.Combine(target, entry.FullName));
                if (!output.StartsWith(Path.GetFullPath(target) + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase)) throw new IOException("壓縮檔包含越界路徑");
                if (entry.FullName.EndsWith('/')) { Directory.CreateDirectory(output); continue; }
                Directory.CreateDirectory(Path.GetDirectoryName(output)!);
                entry.ExtractToFile(output, true);
            }
        string? executable = Directory.EnumerateFiles(target, "whisper-server.exe", SearchOption.AllDirectories).FirstOrDefault();
        return executable ?? throw new IOException("官方套件內沒有 whisper-server.exe；請手動選擇相容版本");
    }

    /// <summary>串流落地而不把大型模型讀入記憶體，取消時移除不完整檔案。</summary>
    private async Task DownloadCheckedAsync(Uri uri, string path, string expectedHash, IProgress<string> progress, CancellationToken token)
    {
        if (expectedHash.Length != 64 || expectedHash.Any(c => !Uri.IsHexDigit(c))) throw new IOException("上游 SHA-256 無效");
        if (File.Exists(path))
        {
            await using var existing = File.OpenRead(path);
            string cached = Convert.ToHexString(await SHA256.HashDataAsync(existing, token));
            if (cached.Equals(expectedHash, StringComparison.OrdinalIgnoreCase)) { progress.Report("已驗證既有下載，不需重複下載"); return; }
        }
        string temporary = path + ".part";
        try
        {
            using var response = await _http.GetAsync(uri, HttpCompletionOption.ResponseHeadersRead, token);
            response.EnsureSuccessStatusCode();
            long? length = response.Content.Headers.ContentLength;
            if (length is > 5_000_000_000) throw new IOException("下載超過 5GB 上限");
            await using (var source = await response.Content.ReadAsStreamAsync(token))
            await using (var target = File.Create(temporary))
            {
                byte[] buffer = new byte[131_072];
                long received = 0; int read; DateTime last = DateTime.MinValue;
                while ((read = await source.ReadAsync(buffer, token)) > 0)
                {
                    received += read;
                    if (received > 5_000_000_000) throw new IOException("下載大小異常");
                    await target.WriteAsync(buffer.AsMemory(0, read), token);
                    if ((DateTime.UtcNow - last).TotalMilliseconds > 300)
                    { progress.Report($"已下載 {received / 1_048_576d:F1} MB" + (length.HasValue ? $" / {length.Value / 1_048_576d:F1} MB" : "")); last = DateTime.UtcNow; }
                }
                if (length.HasValue && received != length.Value) throw new IOException("下載長度與伺服器宣告不符");
            }
            await using var file = File.OpenRead(temporary);
            string hash = Convert.ToHexString(await SHA256.HashDataAsync(file, token));
            if (!hash.Equals(expectedHash, StringComparison.OrdinalIgnoreCase)) throw new IOException("模型 SHA-256 驗證失敗，檔案不會啟用");
            file.Close(); File.Move(temporary, path, true);
            progress.Report("下載完成，SHA-256 已驗證");
        }
        finally { if (File.Exists(temporary)) File.Delete(temporary); }
    }

    /// <summary>下載完成或取消後釋放 HTTP 連線。</summary>
    public void Dispose() => _http.Dispose();
}
