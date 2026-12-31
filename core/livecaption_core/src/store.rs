use crate::sync::dictionary::{term_key, validate_entries, validate_term};
use crate::text::{Caption, Term};
use rusqlite::{params, Connection};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryPreview {
    pub revision: String,
    pub added: usize,
    pub conflicts: usize,
    pub identical: usize,
    pub rows: Vec<DictionaryChange>,
    pub total: usize,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryChange {
    pub incoming: Term,
    pub local: Option<Term>,
    pub kind: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryMerge {
    pub added: usize,
    pub updated: usize,
    pub kept: usize,
}

/// 每個執行緒建立短生命週期連線，SQLite WAL 管理共同資料檔。
#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}
impl Store {
    /// 建立真實資料庫與可編輯的人名字典，不保存音訊。
    pub fn new(root: &Path) -> Result<Self, String> {
        let store = Self {
            path: root.join("livecaption-rust.db"),
        };
        let db = store.open()?;
        db.execute_batch("PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS captions(id INTEGER PRIMARY KEY,session TEXT,at TEXT,source TEXT,translation TEXT,payload TEXT);
            CREATE INDEX IF NOT EXISTS captions_session ON captions(session,id);
            CREATE TABLE IF NOT EXISTS dictionary(source TEXT,language TEXT,profile TEXT,payload TEXT,PRIMARY KEY(source,language,profile));") .map_err(|e| e.to_string())?;
        let count: i64 = db
            .query_row("SELECT count(*) FROM dictionary", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if count == 0 {
            for (source, target) in [
                ("엔믹스", "NMIXX"),
                ("릴리", "Lily"),
                ("해원", "Haewon"),
                ("설윤", "Sullyoon"),
                ("배이", "Bae"),
                ("지우", "Jiwoo"),
                ("규진", "Kyujin"),
            ] {
                store.put_term(&Term {
                    source: source.into(),
                    target: target.into(),
                    language: "ko".into(),
                    topic: "偶像".into(),
                    profile: "NMIXX".into(),
                })?;
            }
        }
        Ok(store)
    }
    /// 連線設置等待時間，不把原生 statement 帶到其他執行緒。
    fn open(&self) -> Result<Connection, String> {
        let db = Connection::open(&self.path).map_err(|e| e.to_string())?;
        db.busy_timeout(std::time::Duration::from_secs(3))
            .map_err(|e| e.to_string())?;
        Ok(db)
    }
    /// 只有使用者啟用歷史才由工作階段呼叫。
    pub fn save_caption(&self, caption: &Caption) -> Result<(), String> {
        self.open()?
            .execute(
                "INSERT INTO captions(session,at,source,translation,payload) VALUES(?,?,?,?,?)",
                params![
                    caption.session_id,
                    chrono::Local::now().to_rfc3339(),
                    caption.source,
                    caption.translation,
                    serde_json::to_string(caption).map_err(|e| e.to_string())?
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    /// 搜尋最多 2000 筆，日期與工作階段均使用 SQL 參數。
    pub fn history(&self, query: &str, day: &str, session: &str) -> Result<Vec<Caption>, String> {
        let db = self.open()?;
        let mut stmt = db.prepare("SELECT payload FROM captions WHERE (source LIKE ?1 OR translation LIKE ?1) AND at LIKE ?2 AND (?3='' OR session=?3) ORDER BY id DESC LIMIT 2000").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(
                params![format!("%{query}%"), format!("{day}%"), session],
                |r| r.get::<_, String>(0),
            )
            .map_err(|e| e.to_string())?;
        let mut captions = Vec::new();
        for row in rows {
            captions.push(
                serde_json::from_str(&row.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            );
        }
        captions.reverse();
        Ok(captions)
    }
    /// 刪除指定工作階段，使用者介面需先確認。
    pub fn delete_session(&self, session: &str) -> Result<(), String> {
        self.open()?
            .execute("DELETE FROM captions WHERE session=?", [session])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    /// 新增或更新同一語言、設定檔中的詞彙。
    pub fn put_term(&self, term: &Term) -> Result<(), String> {
        validate_term(term)?;
        self.open()?.execute("INSERT INTO dictionary(source,language,profile,payload) VALUES(?,?,?,?) ON CONFLICT(source,language,profile) DO UPDATE SET payload=excluded.payload", params![term.source,term.language,term.profile,serde_json::to_string(term).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// 移除單一詞彙，不影響其他設定檔。
    pub fn delete_term(&self, term: &Term) -> Result<(), String> {
        self.open()?
            .execute(
                "DELETE FROM dictionary WHERE source=? AND language=? AND profile=?",
                params![term.source, term.language, term.profile],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    /// 取得全部或目前設定檔的真實字典。
    pub fn terms(&self, profile: &str) -> Result<Vec<Term>, String> {
        let db = self.open()?;
        let mut stmt = db
            .prepare("SELECT payload FROM dictionary WHERE ?='' OR profile=? ORDER BY source")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![profile, profile], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|r| {
            serde_json::from_str(&r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
        })
        .collect()
    }

    /// 預覽只讀資料庫，最多回傳前 100 筆明細；計數與版本涵蓋整批。
    pub fn preview_dictionary(&self, entries: &[Term]) -> Result<DictionaryPreview, String> {
        validate_entries(entries)?;
        Self::preview_in(&self.open()?, entries)
    }
    fn preview_in(db: &Connection, entries: &[Term]) -> Result<DictionaryPreview, String> {
        let mut statement = db
            .prepare("SELECT payload FROM dictionary ORDER BY source,language,profile")
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut locals = HashMap::new();
        let mut revision = Sha256::new();
        for row in rows {
            let row = row.map_err(|e| e.to_string())?;
            revision.update((row.len() as u64).to_le_bytes());
            revision.update(row.as_bytes());
            let term: Term = serde_json::from_str(&row).map_err(|_| "本機字典格式無效")?;
            locals.insert(term_key(&term), term);
        }
        let revision = revision
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut result = DictionaryPreview {
            revision,
            added: 0,
            conflicts: 0,
            identical: 0,
            rows: vec![],
            total: entries.len(),
        };
        for term in entries {
            let local = locals.get(&term_key(term));
            let kind = match local {
                None => {
                    result.added += 1;
                    "added"
                }
                Some(existing) if existing == term => {
                    result.identical += 1;
                    "identical"
                }
                Some(_) => {
                    result.conflicts += 1;
                    "conflict"
                }
            };
            if result.rows.len() < 100 {
                result.rows.push(DictionaryChange {
                    incoming: term.clone(),
                    local: local.cloned(),
                    kind: kind.into(),
                });
            }
        }
        Ok(result)
    }
    /// 一次交易完成驗證與合併；預覽後若本機字典改變，要求重新預覽，不覆寫新修改。
    pub fn merge_dictionary(
        &self,
        entries: &[Term],
        policy: &str,
        revision: &str,
    ) -> Result<DictionaryMerge, String> {
        validate_entries(entries)?;
        if !["keepLocal", "useIncoming"].contains(&policy) {
            return Err("請明確選擇字典衝突處理方式".into());
        }
        let mut db = self.open()?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let preview = Self::preview_in(&tx, entries)?;
        if preview.revision != revision {
            return Err("預覽後本機字典已變更，請重新預覽再合併".into());
        }
        for term in entries {
            let sql = if policy == "keepLocal" {
                "INSERT INTO dictionary(source,language,profile,payload) VALUES(?,?,?,?) ON CONFLICT(source,language,profile) DO NOTHING"
            } else {
                "INSERT INTO dictionary(source,language,profile,payload) VALUES(?,?,?,?) ON CONFLICT(source,language,profile) DO UPDATE SET payload=excluded.payload"
            };
            tx.execute(
                sql,
                params![
                    term.source,
                    term.language,
                    term.profile,
                    serde_json::to_string(term).map_err(|e| e.to_string())?
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(DictionaryMerge {
            added: preview.added,
            updated: if policy == "useIncoming" {
                preview.conflicts
            } else {
                0
            },
            kept: preview.identical
                + if policy == "keepLocal" {
                    preview.conflicts
                } else {
                    0
                },
        })
    }
}
