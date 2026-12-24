using System.Globalization;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace LiveCaption.Core;

/// <summary>以系統 SQLite 實作資料保存；所有 SQL 使用參數，單一連線由鎖保護。</summary>
public sealed class SqliteStore : IDisposable
{
    private readonly object _gate = new();
    private IntPtr _db;
    static SqliteStore()
    {
        // Windows 使用作業系統內建 SQLite，不依賴 NuGet 原生套件。
        NativeLibrary.SetDllImportResolver(typeof(SqliteStore).Assembly, (name, _, _) =>
            name == "livecaption_sqlite" ? NativeLibrary.Load(OperatingSystem.IsWindows() ? "winsqlite3.dll" : "libsqlite3.dylib") : IntPtr.Zero);
    }

    /// <summary>啟用 WAL 與逾時，建立資料結構；不保存原始音訊。</summary>
    public SqliteStore(string path)
    {
        if (Native.sqlite3_open_v2(path, out _db, 2 | 4 | 0x10000, IntPtr.Zero) != 0)
            throw new IOException("無法開啟 SQLite 資料庫");
        Native.sqlite3_busy_timeout(_db, 3000);
        Execute("PRAGMA journal_mode=WAL");
        Execute("CREATE TABLE IF NOT EXISTS captions(id INTEGER PRIMARY KEY,session TEXT,at TEXT,source TEXT,translation TEXT,payload TEXT)");
        Execute("CREATE INDEX IF NOT EXISTS captions_session ON captions(session,id)");
        Execute("CREATE TABLE IF NOT EXISTS usage(id TEXT PRIMARY KEY,session TEXT,at TEXT,estimate REAL,payload TEXT)");
        Execute("CREATE TABLE IF NOT EXISTS dictionary(id INTEGER PRIMARY KEY,source TEXT,target TEXT,language TEXT,topic TEXT,profile TEXT,UNIQUE(source,language,profile))");
        Execute("CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY,started TEXT,ended TEXT,device TEXT)");
        Execute("UPDATE sessions SET ended='interrupted' WHERE ended IS NULL");
        if (GetDictionary().Count == 0)
            foreach (var entry in DefaultDictionary) UpsertDictionary(entry);
    }

    public static readonly DictionaryEntry[] DefaultDictionary = [
        new("엔믹스", "NMIXX"), new("NMIXX", "NMIXX", "en"), new("릴리", "Lily"),
        new("해원", "Haewon"), new("설윤", "Sullyoon"), new("배이", "Bae"),
        new("지우", "Jiwoo"), new("규진", "Kyujin")];

    /// <summary>開始可選的文字歷史工作階段。</summary>
    public void StartSession(string id, string device) => Execute("INSERT INTO sessions(id,started,device) VALUES(?,?,?)", id, DateTimeOffset.Now.ToString("O"), device);

    /// <summary>結束工作階段，保留中斷與正常結束的差異。</summary>
    public void EndSession(string id) => Execute("UPDATE sessions SET ended=? WHERE id=?", DateTimeOffset.Now.ToString("O"), id);

    /// <summary>由使用者啟用歷史後才呼叫；時間與語言一併保存。</summary>
    public void SaveCaption(Caption caption) => Execute("INSERT INTO captions(session,at,source,translation,payload) VALUES(?,?,?,?,?)",
        caption.SessionId, DateTimeOffset.Now.ToString("O"), caption.Source, caption.Translation, WireJson.Serialize(caption));

    /// <summary>限制查詢筆數，避免大量歷史一次塞入 UI。</summary>
    public IReadOnlyList<Caption> SearchCaptions(string query = "", string day = "", string session = "") =>
        Query("SELECT payload FROM captions WHERE (source LIKE ? OR translation LIKE ?) AND at LIKE ? AND session LIKE ? ORDER BY id DESC LIMIT 2000",
            "%" + query + "%", "%" + query + "%", day + "%", session.Length == 0 ? "%" : session)
        .Select(r => JsonSerializer.Deserialize<Caption>(r[0], WireJson.Options)!).Reverse().ToArray();

    /// <summary>刪除選定工作階段的文字與其時間資訊；使用量帳務獨立保留。</summary>
    public void DeleteSession(string session)
    {
        Execute("DELETE FROM captions WHERE session=?", session);
        Execute("DELETE FROM sessions WHERE id=?", session);
    }

    /// <summary>指定序號更新重新翻譯結果，不改動原始時間戳。</summary>
    public void ReplaceCaption(Caption caption) => Execute("UPDATE captions SET translation=?,payload=? WHERE session=? AND json_extract(payload,'$.sequence')=?",
        caption.Translation, WireJson.Serialize(caption), caption.SessionId, caption.Sequence.ToString(CultureInfo.InvariantCulture));

    /// <summary>取得全部或指定設定檔，提供離線匯入匯出與翻譯提示。</summary>
    public IReadOnlyList<DictionaryEntry> GetDictionary(string profile = "") => Query(
        "SELECT source,target,language,topic,profile FROM dictionary WHERE profile LIKE ? ORDER BY profile,source",
        profile.Length == 0 ? "%" : profile).Select(r => new DictionaryEntry(r[0], r[1], r[2], r[3], r[4])).ToArray();

    /// <summary>以原文、語言、設定檔作唯一鍵，匯入時可重複執行。</summary>
    public void UpsertDictionary(DictionaryEntry entry)
    {
        if (string.IsNullOrWhiteSpace(entry.Source) || string.IsNullOrWhiteSpace(entry.Target) ||
            entry.Source.Length > 200 || entry.Target.Length > 200) throw new ArgumentException("字典原文及譯名需為 1～200 字");
        Execute("INSERT INTO dictionary(source,target,language,topic,profile) VALUES(?,?,?,?,?) ON CONFLICT(source,language,profile) DO UPDATE SET target=excluded.target,topic=excluded.topic",
            entry.Source.Trim(), entry.Target.Trim(), entry.Language, entry.Topic, entry.Profile);
    }

    /// <summary>移除指定設定檔內的一個名稱。</summary>
    public void DeleteDictionary(DictionaryEntry entry) => Execute("DELETE FROM dictionary WHERE source=? AND language=? AND profile=?", entry.Source, entry.Language, entry.Profile);

    /// <summary>請求送出前保留估算額度，網路狀態不確定時仍保留保守估算。</summary>
    public void SaveUsage(UsageRecord record) => Execute("INSERT INTO usage(id,session,at,estimate,payload) VALUES(?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET estimate=excluded.estimate,payload=excluded.payload",
        record.Id, record.SessionId, record.At.ToString("O"), record.EstimatedUsd.ToString("R", CultureInfo.InvariantCulture), WireJson.Serialize(record));

    /// <summary>預算檢查與預留在同一交易完成，避免重翻與即時翻譯同時超額。</summary>
    public void ReserveUsage(UsageRecord record, double dailyLimit, double monthlyLimit)
    {
        lock (_gate)
        {
            Execute("BEGIN IMMEDIATE");
            try
            {
                string day = record.At.ToString("yyyy-MM-dd");
                if (EstimatedCost(day) + record.EstimatedUsd > dailyLimit || EstimatedCost(day[..7]) + record.EstimatedUsd > monthlyLimit)
                    throw new BudgetExceededException("已達預估費用上限，已停止付費請求");
                SaveUsage(record);
                Execute("COMMIT");
            }
            catch { Execute("ROLLBACK"); throw; }
        }
    }

    /// <summary>彙整使用量時依資料的本機日期，而不是 API 服務器時區。</summary>
    public double EstimatedCost(string datePrefix = "", string session = "") => double.Parse(
        Query("SELECT COALESCE(SUM(estimate),0) FROM usage WHERE at LIKE ? AND session LIKE ?", datePrefix + "%", session.Length == 0 ? "%" : session)[0][0], CultureInfo.InvariantCulture);

    /// <summary>回傳有上限的最近使用量明細，費用為本機預估並非帳單。</summary>
    public IReadOnlyList<UsageRecord> GetUsage() => Query("SELECT payload FROM usage ORDER BY at DESC LIMIT 5000")
        .Select(r => JsonSerializer.Deserialize<UsageRecord>(r[0], WireJson.Options)!).ToArray();

    /// <summary>以 UTF-8 參數執行 SQL，任何例外不帶入資料內容。</summary>
    private void Execute(string sql, params string[] parameters) => Run(sql, parameters, false);

    /// <summary>將查詢轉成單純字串陣列，避免讓原生 statement 離開鎖範圍。</summary>
    private List<string[]> Query(string sql, params string[] parameters) => Run(sql, parameters, true);

    /// <summary>prepare/bind/step/finalize 的生命週期必須成對釋放。</summary>
    private List<string[]> Run(string sql, string[] parameters, bool read)
    {
        lock (_gate)
        {
            if (_db == IntPtr.Zero) throw new ObjectDisposedException(nameof(SqliteStore));
            if (Native.sqlite3_prepare_v2(_db, sql, -1, out IntPtr statement, IntPtr.Zero) != 0)
                throw new IOException("SQLite prepare 失敗");
            try
            {
                for (int i = 0; i < parameters.Length; i++)
                    if (Native.sqlite3_bind_text(statement, i + 1, parameters[i], -1, new IntPtr(-1)) != 0)
                        throw new IOException("SQLite bind 失敗");
                var rows = new List<string[]>();
                int status;
                while ((status = Native.sqlite3_step(statement)) == 100)
                {
                    if (!read) continue;
                    var row = new string[Native.sqlite3_column_count(statement)];
                    for (int i = 0; i < row.Length; i++) row[i] = Marshal.PtrToStringUTF8(Native.sqlite3_column_text(statement, i)) ?? "";
                    rows.Add(row);
                }
                if (status != 101) throw new IOException("SQLite step 失敗");
                return rows;
            }
            finally { Native.sqlite3_finalize(statement); }
        }
    }

    /// <summary>在所有工作停止後關閉資料庫。</summary>
    public void Dispose()
    {
        lock (_gate) { if (_db != IntPtr.Zero) Native.sqlite3_close_v2(_db); _db = IntPtr.Zero; }
    }

    /// <summary>僅宣告使用到的 SQLite 穩定 C API。</summary>
    private static class Native
    {
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_open_v2([MarshalAs(UnmanagedType.LPUTF8Str)] string path, out IntPtr db, int flags, IntPtr vfs);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_close_v2(IntPtr db);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_busy_timeout(IntPtr db, int ms);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_prepare_v2(IntPtr db, [MarshalAs(UnmanagedType.LPUTF8Str)] string sql, int bytes, out IntPtr statement, IntPtr tail);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_bind_text(IntPtr statement, int index, [MarshalAs(UnmanagedType.LPUTF8Str)] string value, int bytes, IntPtr destructor);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_step(IntPtr statement);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_finalize(IntPtr statement);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern int sqlite3_column_count(IntPtr statement);
        [DllImport("livecaption_sqlite", CallingConvention = CallingConvention.Cdecl)] internal static extern IntPtr sqlite3_column_text(IntPtr statement, int index);
    }
}
