//! 字典傳輸與待確認佇列；收到資料不會直接改寫本機字典。
use super::*;
use crate::text::Term;
use std::collections::{HashSet, VecDeque};

pub const MAX_DICTIONARY_BYTES: usize = 2_097_152;
pub const MAX_DICTIONARY_TERMS: usize = 10_000;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DictionaryBundle {
    pub version: u32,
    pub id: String,
    pub entries: Vec<Term>,
}
impl DictionaryBundle {
    /// 每次手動傳送都建立獨立識別；只傳明確選擇的詞彙，不包含歷史或設定。
    pub fn new(entries: Vec<Term>) -> Result<Self, String> {
        let bundle = Self {
            version: 1,
            id: random_id(16)?,
            entries,
        };
        bundle.validate()?;
        Ok(bundle)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.id.len() != 32
            || !self.id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("字典傳輸版本或識別無效".into());
        }
        validate_entries(&self.entries)?;
        if serde_json::to_vec(self).map_err(|_| "字典編碼失敗")?.len() > MAX_DICTIONARY_BYTES
        {
            return Err("這批字典超過 2 MiB，請分設定檔傳送".into());
        }
        Ok(())
    }
}

/// 與本機編輯採相同欄位上限；拒絕重複主鍵與隱藏控制字元。
pub fn validate_term(term: &Term) -> Result<(), String> {
    for (value, max, nonempty) in [
        (&term.source, 200, true),
        (&term.target, 200, true),
        (&term.language, 24, true),
        (&term.topic, 120, false),
        (&term.profile, 80, false),
    ] {
        if (nonempty && value.trim().is_empty())
            || value.chars().count() > max
            || value.chars().any(char::is_control)
        {
            return Err("字典欄位無效：原文／譯名 1～200 字、語言 1～24 字、主題最多 120 字、設定檔最多 80 字，不能含控制字元".into());
        }
    }
    Ok(())
}
pub fn term_key(term: &Term) -> (String, String, String) {
    (
        term.source.clone(),
        term.language.clone(),
        term.profile.clone(),
    )
}
pub fn validate_entries(entries: &[Term]) -> Result<(), String> {
    if entries.is_empty() || entries.len() > MAX_DICTIONARY_TERMS {
        return Err("每批字典需為 1～10000 筆".into());
    }
    let mut keys = HashSet::new();
    for entry in entries {
        validate_term(entry)?;
        if !keys.insert(term_key(entry)) {
            return Err("這批字典有重複的原文／語言／設定檔，未套用任何項目".into());
        }
    }
    Ok(())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxInfo {
    pub id: String,
    pub sender: String,
    pub count: usize,
}
pub(crate) struct Incoming {
    pub bundle: DictionaryBundle,
    pub sender: String,
}
/// 同一時間只保留一批待確認字典；後來的傳輸回報忙碌，不蓋掉使用者正在預覽的資料。
#[derive(Default)]
pub struct DictionaryInbox {
    pub(crate) pending: Option<Incoming>,
    recent: VecDeque<String>,
}
impl DictionaryInbox {
    pub fn snapshot(&self) -> Option<InboxInfo> {
        self.pending.as_ref().map(|p| InboxInfo {
            id: p.bundle.id.clone(),
            sender: p.sender.clone(),
            count: p.bundle.entries.len(),
        })
    }
    pub(crate) fn offer(&mut self, bundle: DictionaryBundle, sender: &str) -> &'static str {
        if bundle.validate().is_err() {
            return "invalid";
        }
        if self.recent.contains(&bundle.id) {
            return "received";
        }
        if self.pending.is_some() {
            return "busy";
        }
        self.recent.push_back(bundle.id.clone());
        while self.recent.len() > 128 {
            self.recent.pop_front();
        }
        self.pending = Some(Incoming {
            bundle,
            sender: sender.into(),
        });
        "received"
    }
    pub fn discard(&mut self, id: &str) -> Result<(), String> {
        if self.pending.as_ref().is_none_or(|p| p.bundle.id != id) {
            return Err("待確認字典已變更，請重新整理".into());
        }
        self.pending = None;
        Ok(())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferInfo {
    pub id: String,
    pub count: usize,
    pub status: String,
}
pub(crate) fn valid_ack(id: &str, status: &str) -> bool {
    id.len() == 32
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && ["received", "busy", "invalid"].contains(&status)
}
