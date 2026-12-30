use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// 跨平台字典項目；相同原文可依語言及設定檔保存不同名稱。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Term { pub source: String, pub target: String, pub language: String, pub topic: String, pub profile: String }

/// 顯示、保存及跨裝置共用的字幕契約。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Caption {
    pub session_id: String, pub sequence: u64, pub start_seconds: f64, pub end_seconds: f64,
    pub source: String, pub translation: String, pub language: String, pub speech_model: String,
    pub translation_model: String, pub speech_ms: f64, pub translation_ms: f64, pub end_to_end_ms: f64,
    pub source_device: String,
}

/// 有界上下文與重疊去重；真實、未重疊的重複發言仍保留。
#[derive(Clone)]
pub struct Context { previous: String, previous_end: f64, turns: VecDeque<(String, String)>, maximum: usize }
impl Context {
    /// 上下文以 Unicode 字元計算，不在 UTF-8 字元中間截斷。
    pub fn new(maximum: usize) -> Self { Self { previous: String::new(), previous_end: -1.0, turns: VecDeque::new(), maximum } }
    /// 僅在時間邊界重疊時移除共同文字。
    pub fn deduplicate(&mut self, text: &str, start: f64, end: f64) -> String {
        let clean = text.trim(); let chars: Vec<char> = clean.chars().collect();
        let previous: Vec<char> = self.previous.chars().collect(); let mut skip = 0;
        if start < self.previous_end {
            for size in (2..=previous.len().min(chars.len()).min(300)).rev() {
                if previous[previous.len()-size..] == chars[..size] { skip = size; break; }
            }
        }
        self.previous = clean.to_string(); self.previous_end = end;
        chars[skip..].iter().collect::<String>().trim_start_matches([' ', ',', '，', '。', '.']).to_string()
    }
    /// 保存最近 20 回合且不超過設定範圍。
    pub fn add(&mut self, source: &str, translation: &str) {
        if self.maximum == 0 { return; }
        let tail = |value: &str| value.chars().rev().take(self.maximum / 2).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        self.turns.push_back((tail(source), tail(translation)));
        while self.turns.len() > 20 || self.turns.iter().map(|(a,b)| a.chars().count()+b.chars().count()).sum::<usize>() > self.maximum { self.turns.pop_front(); }
    }
}

/// CSV 完整引用並防止試算表公式執行。
pub fn csv(value: &str) -> String {
    let prefix = if value.trim_start().starts_with(['=', '+', '-', '@']) { "'" } else { "" };
    format!("\"{}{}\"", prefix, value.replace('"', "\"\""))
}
/// 字幕匯出時間，超過 24 小時仍保留完整小時。
fn stamp(seconds: f64, separator: char) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, separator, ms % 1000)
}
/// 真正輸出 TXT、SRT、VTT、JSON 與 CSV，不修改字幕原始時間。
pub fn export(captions: &[Caption], format: &str) -> Result<String, String> {
    if matches!(format, "srt" | "vtt") && captions.windows(2).any(|p| p[0].session_id != p[1].session_id) { return Err("SRT / VTT 請先篩選單一工作階段".into()); }
    match format {
        "json" => serde_json::to_string_pretty(captions).map_err(|e| e.to_string()),
        "txt" => Ok(captions.iter().map(|c| format!("[{}]\n{}\n{}", stamp(c.start_seconds, '.'), c.source, c.translation)).collect::<Vec<_>>().join("\n\n")),
        "csv" => Ok("sessionId,sequence,startSeconds,endSeconds,source,translation,language\r\n".to_string() + &captions.iter().map(|c| [c.session_id.clone(), c.sequence.to_string(), c.start_seconds.to_string(), c.end_seconds.to_string(), c.source.clone(), c.translation.clone(), c.language.clone()].iter().map(|s| csv(s)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("\r\n")),
        "srt" | "vtt" => {
            let sep = if format == "srt" { ',' } else { '.' };
            let mut result = if format == "vtt" { "WEBVTT\n\n".into() } else { String::new() };
            for (i,c) in captions.iter().enumerate() { result += &format!("{}\n{} --> {}\n{}\n{}\n\n", i+1, stamp(c.start_seconds, sep), stamp(c.end_seconds.max(c.start_seconds+0.1), sep), c.source.replace("\n\n", "\n"), c.translation.replace("\n\n", "\n")); }
            Ok(result)
        }, _ => Err("不支援的匯出格式".into())
    }
}
