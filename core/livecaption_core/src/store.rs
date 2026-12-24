use crate::text::{Caption, Term};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};

/// 每個執行緒建立短生命週期連線，SQLite WAL 管理共同資料檔。
#[derive(Clone)]
pub struct Store { path: PathBuf }
impl Store {
    /// 建立真實資料庫與可編輯的人名字典，不保存音訊。
    pub fn new(root: &Path) -> Result<Self, String> {
        let store = Self { path: root.join("livecaption-rust.db") };
        let db = store.open()?;
        db.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS captions(id INTEGER PRIMARY KEY,session TEXT,at TEXT,source TEXT,translation TEXT,payload TEXT);
            CREATE INDEX IF NOT EXISTS captions_session ON captions(session,id);
            CREATE TABLE IF NOT EXISTS dictionary(source TEXT,language TEXT,profile TEXT,payload TEXT,PRIMARY KEY(source,language,profile));") .map_err(|e| e.to_string())?;
        let count: i64 = db.query_row("SELECT count(*) FROM dictionary", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        if count == 0 {
            for (source,target) in [("엔믹스","NMIXX"),("릴리","Lily"),("해원","Haewon"),("설윤","Sullyoon"),("배이","Bae"),("지우","Jiwoo"),("규진","Kyujin")] {
                store.put_term(&Term { source:source.into(), target:target.into(), language:"ko".into(), topic:"偶像".into(), profile:"NMIXX".into() })?;
            }
        }
        Ok(store)
    }
    /// 連線設置等待時間，不把原生 statement 帶到其他執行緒。
    fn open(&self) -> Result<Connection, String> { let db = Connection::open(&self.path).map_err(|e| e.to_string())?; db.busy_timeout(std::time::Duration::from_secs(3)).map_err(|e| e.to_string())?; Ok(db) }
    /// 只有使用者啟用歷史才由工作階段呼叫。
    pub fn save_caption(&self, caption: &Caption) -> Result<(), String> {
        self.open()?.execute("INSERT INTO captions(session,at,source,translation,payload) VALUES(?,?,?,?,?)", params![caption.session_id, chrono::Local::now().to_rfc3339(), caption.source, caption.translation, serde_json::to_string(caption).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?; Ok(())
    }
    /// 搜尋最多 2000 筆，日期與工作階段均使用 SQL 參數。
    pub fn history(&self, query: &str, day: &str, session: &str) -> Result<Vec<Caption>, String> {
        let db = self.open()?;
        let mut stmt = db.prepare("SELECT payload FROM captions WHERE (source LIKE ?1 OR translation LIKE ?1) AND at LIKE ?2 AND (?3='' OR session=?3) ORDER BY id DESC LIMIT 2000").map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![format!("%{query}%"),format!("{day}%"),session], |r| r.get::<_,String>(0)).map_err(|e| e.to_string())?;
        let mut captions = Vec::new();
        for row in rows { captions.push(serde_json::from_str(&row.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?); }
        captions.reverse(); Ok(captions)
    }
    /// 刪除指定工作階段，使用者介面需先確認。
    pub fn delete_session(&self, session: &str) -> Result<(), String> { self.open()?.execute("DELETE FROM captions WHERE session=?", [session]).map_err(|e| e.to_string())?; Ok(()) }
    /// 新增或更新同一語言、設定檔中的詞彙。
    pub fn put_term(&self, term: &Term) -> Result<(), String> {
        if term.source.trim().is_empty() || term.target.trim().is_empty() || term.source.chars().count()>200 || term.target.chars().count()>200 { return Err("字典原文與譯名需為 1～200 字".into()); }
        self.open()?.execute("INSERT INTO dictionary(source,language,profile,payload) VALUES(?,?,?,?) ON CONFLICT(source,language,profile) DO UPDATE SET payload=excluded.payload", params![term.source,term.language,term.profile,serde_json::to_string(term).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?; Ok(())
    }
    /// 移除單一詞彙，不影響其他設定檔。
    pub fn delete_term(&self, term: &Term) -> Result<(), String> { self.open()?.execute("DELETE FROM dictionary WHERE source=? AND language=? AND profile=?", params![term.source,term.language,term.profile]).map_err(|e| e.to_string())?; Ok(()) }
    /// 取得全部或目前設定檔的真實字典。
    pub fn terms(&self, profile: &str) -> Result<Vec<Term>, String> {
        let db=self.open()?; let mut stmt=db.prepare("SELECT payload FROM dictionary WHERE ?='' OR profile=? ORDER BY source").map_err(|e| e.to_string())?;
        let rows=stmt.query_map(params![profile,profile], |r| r.get::<_,String>(0)).map_err(|e| e.to_string())?;
        rows.map(|r| serde_json::from_str(&r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())).collect()
    }
}
