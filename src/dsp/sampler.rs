use super::fast_tanh;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct ChannelSample {
    pub name: String,
    pub data: Arc<Vec<f32>>, // mono normalized PCM
    pub sample_rate: f32,
}

/// Shared custom samples for the 4 tracker channels:
/// 0 = CH01 (Synth 1), 1 = CH02 (Synth 2), 2 = CH03 (Drum 1), 3 = CH04 (Drum 2)
pub struct SharedSamples {
    pub slots: Mutex<[Option<ChannelSample>; 4]>,
}

impl SharedSamples {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            slots: Mutex::new([None, None, None, None]),
        })
    }

    pub fn load_for_channel(&self, ch: usize, path: &Path) -> Result<String, String> {
        if ch >= 4 {
            return Err("Ogiltig kanal".to_string());
        }
        let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa ljudfil: {e}"))?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let (mono, sr) = if ext == "flac" {
            decode_flac_mono(&bytes)?
        } else if ext == "wav" {
            decode_wav_mono(&bytes)?
        } else {
            return Err("Stöder .wav och .flac ljudfiler".to_string());
        };

        if mono.is_empty() {
            return Err("Ljudfilen innehåller ingen ljuddata".to_string());
        }

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Sample")
            .to_string();

        let sample = ChannelSample {
            name: name.clone(),
            data: Arc::new(mono),
            sample_rate: sr,
        };

        if let Ok(mut guard) = self.slots.lock() {
            guard[ch] = Some(sample);
        }

        Ok(format!("Laddade ljud \"{name}\" på CH0{}", ch + 1))
    }

    pub fn clear_channel(&self, ch: usize) {
        if ch < 4 {
            if let Ok(mut guard) = self.slots.lock() {
                guard[ch] = None;
            }
        }
    }

    pub fn channel_name(&self, ch: usize) -> Option<String> {
        if ch >= 4 {
            return None;
        }
        let guard = self.slots.try_lock().ok()?;
        guard[ch].as_ref().map(|s| s.name.clone())
    }
}

pub struct SamplerVoice {
    sample_rate: f32,
    active: bool,
    releasing: bool,
    pos: f64,
    step: f64,
    env: f32,
    gain: f32,
}

impl SamplerVoice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            active: false,
            releasing: false,
            pos: 0.0,
            step: 1.0,
            env: 1.0,
            gain: 1.0,
        }
    }

    /// Trigger sample pitched relative to `base_midi` (e.g. 36.0 = C2 for synths)
    pub fn trigger(&mut self, sample: &ChannelSample, midi_note: f32, base_midi: f32, accent: bool) {
        let ratio = 2.0_f64.powf((midi_note as f64 - base_midi as f64) / 12.0);
        self.step = ratio * (sample.sample_rate as f64 / self.sample_rate as f64);
        self.pos = 0.0;
        self.active = true;
        self.releasing = false;
        self.env = 1.0;
        self.gain = if accent { 1.3 } else { 0.95 };
    }

    pub fn release(&mut self) {
        self.releasing = true;
    }

    pub fn process(&mut self, sample: &ChannelSample, volume: f32) -> f32 {
        if !self.active || sample.data.len() < 2 {
            return 0.0;
        }
        let idx = self.pos as usize;
        if idx >= sample.data.len() - 1 {
            self.active = false;
            return 0.0;
        }

        let frac = (self.pos - idx as f64) as f32;
        let s0 = sample.data[idx];
        let s1 = sample.data[idx + 1];
        let raw = s0 + (s1 - s0) * frac;

        if self.releasing {
            let rel = (-1.0 / (0.04 * self.sample_rate)).exp();
            self.env *= rel;
            if self.env < 0.002 {
                self.active = false;
            }
        }

        self.pos += self.step;
        fast_tanh(raw * self.gain * self.env * volume * 1.1)
    }
}

fn decode_flac_mono(bytes: &[u8]) -> Result<(Vec<f32>, f32), String> {
    let mut reader = claxon::FlacReader::new(Cursor::new(bytes))
        .map_err(|e| format!("FLAC-fel: {e}"))?;
    let info = reader.streaminfo();
    let ch = (info.channels as usize).max(1);
    let sr = info.sample_rate as f32;
    let scale = (1u64 << (info.bits_per_sample.saturating_sub(1))) as f32;

    let mut interleaved = Vec::new();
    for s in reader.samples() {
        if let Ok(v) = s {
            interleaved.push((v as f32 / scale).clamp(-1.0, 1.0));
        }
    }
    let mut mono = Vec::with_capacity(interleaved.len() / ch);
    for frame in interleaved.chunks(ch) {
        let sum: f32 = frame.iter().sum();
        mono.push(sum / frame.len() as f32);
    }
    Ok((mono, sr))
}

fn decode_wav_mono(bytes: &[u8]) -> Result<(Vec<f32>, f32), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Ogiltig WAV-fil".to_string());
    }
    let mut pos = 12usize;
    let mut ch = 1usize;
    let mut sr = 44_100.0_f32;
    let mut bits = 16u16;
    let mut fmt = 1u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = (pos + size).min(bytes.len());
        if id == b"fmt " && end - pos >= 16 {
            fmt = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            ch = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            sr = u32::from_le_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as f32;
            bits = u16::from_le_bytes([bytes[pos + 14], bytes[pos + 15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[pos..end]);
        }
        pos = end + (size & 1);
    }

    let data = data_slice.ok_or_else(|| "Saknar data-chunk i WAV".to_string())?;
    let mut interleaved = Vec::new();
    match (fmt, bits) {
        (1, 16) => {
            for c in data.chunks_exact(2) {
                interleaved.push(i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0);
            }
        }
        (1, 24) => {
            for c in data.chunks_exact(3) {
                let raw = ((c[2] as i32) << 24 | (c[1] as i32) << 16 | (c[0] as i32) << 8) >> 8;
                interleaved.push(raw as f32 / 8_388_608.0);
            }
        }
        (3, 32) => {
            for c in data.chunks_exact(4) {
                interleaved.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]).clamp(-1.0, 1.0));
            }
        }
        _ => return Err(format!("WAV-format stöds ej (fmt={fmt}, bits={bits})")),
    }
    let ch = ch.max(1);
    let mut mono = Vec::with_capacity(interleaved.len() / ch);
    for frame in interleaved.chunks(ch) {
        let sum: f32 = frame.iter().sum();
        mono.push(sum / frame.len() as f32);
    }
    Ok((mono, sr))
}
