use crate::config::Settings;
use std::{collections::VecDeque, time::Instant};

/// 標準音訊片段：16kHz、單聲道 float PCM，序號在工作階段內遞增。
pub struct Segment {
    pub sequence: u64,
    pub partial: bool,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub samples: Vec<f32>,
    pub captured_at: Instant,
}

/// 能量式前置篩選與有界分段；不是神經 VAD，不宣稱能排除所有音樂。
pub struct Segmenter {
    settings: Settings, buffer: Vec<f32>, preroll: VecDeque<f32>,
    offset: u64, start: u64, sequence: u64, silence: usize, active: bool, last_preview: u64,
}

impl Segmenter {
    /// 建立工作階段專用分段器，預配置固定上限附近的緩衝。
    pub fn new(settings: Settings) -> Self {
        Self { settings, buffer: Vec::with_capacity(320_320), preroll: VecDeque::new(), offset: 0, start: 0, sequence: 0, silence: 0, active: false, last_preview:0 }
    }

    /// 每次最多保留一段音訊及 200ms 前導，靜音不送模型。
    pub fn push(&mut self, samples: &[f32]) -> Vec<Segment> {
        let mut output = Vec::new();
        for block in samples.chunks(320) {
            let rms = (block.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / block.len().max(1) as f64).sqrt();
            let voiced = rms >= self.settings.voice_threshold;
            if !self.active && voiced {
                self.active = true;
                self.last_preview=self.offset;
                self.start = self.offset.saturating_sub(self.preroll.len() as u64);
                self.buffer.extend(self.preroll.drain(..));
            }
            if self.active {
                self.buffer.extend_from_slice(block);
                self.silence = if voiced { 0 } else { self.silence + block.len() };
            } else {
                self.preroll.extend(block.iter().copied());
                while self.preroll.len() > 3200 { self.preroll.pop_front(); }
            }
            self.offset += block.len() as u64;
            if !self.active { continue; }
            let maximum = self.buffer.len() >= (16000.0 * self.settings.segment_seconds) as usize;
            let pause = self.silence >= (16000.0 * self.settings.silence_seconds) as usize;
            if !maximum && !pause {
                if self.settings.speech_realtime && self.settings.translation_provider=="local" && self.settings.local_translation_engine=="hy" && self.offset-self.last_preview>=5120 && self.buffer.len()>=4800{
                    self.last_preview=self.offset;
                    output.push(Segment{sequence:self.sequence+1,partial:true,start_seconds:self.start as f64/16000.0,end_seconds:self.offset as f64/16000.0,samples:self.buffer.clone(),captured_at:Instant::now()});
                }
                continue;
            }
            if self.buffer.len() >= 4000 {
                self.sequence += 1;
                output.push(Segment { sequence: self.sequence, partial:false, start_seconds: self.start as f64 / 16000.0,
                    end_seconds: self.offset as f64 / 16000.0, samples: self.buffer.clone(), captured_at: Instant::now() });
            }
            if maximum && !pause {
                let keep = ((16000.0 * self.settings.overlap_seconds) as usize).min(self.buffer.len());
                self.buffer.drain(..self.buffer.len() - keep);
                self.start = self.offset - keep as u64;
            } else { self.buffer.clear(); self.active = false; self.silence = 0; }
            self.last_preview=self.offset;
        }
        output
    }
}

/// 將既有 PCM 編碼為 WAV，只在記憶體提供給本機模型。
pub fn encode_wav(samples: &[f32]) -> Vec<u8> {
    let size = (samples.len() * 2) as u32;
    let mut data = Vec::with_capacity(size as usize + 44);
    data.extend_from_slice(b"RIFF"); data.extend_from_slice(&(size + 36).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt "); data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes()); data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&16000u32.to_le_bytes()); data.extend_from_slice(&32000u32.to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes()); data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data"); data.extend_from_slice(&size.to_le_bytes());
    for sample in samples { let value = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 }; data.extend_from_slice(&((value * 32767.0) as i16).to_le_bytes()); }
    data
}

/// 讀取診斷用既有 WAV，明確限制格式與長度，不產生測試語音。
pub fn decode_wav(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() < 44 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" { return Err("WAV 標頭無效".into()); }
    let mut offset = 12usize; let mut format = false;
    while offset + 8 <= data.len() {
        let size = u32::from_le_bytes(data[offset+4..offset+8].try_into().unwrap()) as usize;
        let start = offset + 8;
        let end = start.checked_add(size).filter(|n| *n <= data.len()).ok_or("WAV 區塊大小無效")?;
        match &data[offset..offset+4] {
            b"fmt " if size >= 16 => format = data[start..start+4] == [1,0,1,0] && u32::from_le_bytes(data[start+4..start+8].try_into().unwrap()) == 16000 && data[start+14..start+16] == [16,0],
            b"data" => {
                if !format || size % 2 != 0 || size > 16000 * 2 * 180 { return Err("需使用最長三分鐘的 16kHz 單聲道 PCM16 WAV".into()); }
                return Ok(data[start..end].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect());
            }, _ => {}
        }
        offset = end + size % 2;
    }
    Err("WAV 沒有音訊區塊".into())
}
