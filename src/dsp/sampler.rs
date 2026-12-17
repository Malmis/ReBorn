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
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
}

pub struct XiDecoded {
    pub name: String,
    pub data: Vec<f32>,
    pub sample_rate: f32,
    pub volume: f32,
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
}

impl ChannelSample {
    /// Load a `.wav`, `.flac`, or `.xi` file into a `ChannelSample` (also used for live preview).
    pub fn load_file(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa ljudfil: {e}"))?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let (mono, sr, xi_name, loop_start, loop_end) = if ext == "flac" {
            let (d, s) = decode_flac_mono(&bytes)?;
            (d, s, None, None, None)
        } else if ext == "wav" {
            let (d, s) = decode_wav_mono(&bytes)?;
            (d, s, None, None, None)
        } else if ext == "xi" {
            let xi = decode_xi(&bytes)?;
            (xi.data, xi.sample_rate, Some(xi.name), xi.loop_start, xi.loop_end)
        } else {
            return Err("Stöder .wav, .flac och .xi (FastTracker II) instrument".to_string());
        };

        if mono.is_empty() {
            return Err("Ljudfilen innehåller ingen ljuddata".to_string());
        }

        let name = xi_name
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Sample")
                    .to_string()
            });

        Ok(Self {
            name,
            data: Arc::new(mono),
            sample_rate: sr,
            loop_start,
            loop_end,
        })
    }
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
        let sample = ChannelSample::load_file(path)?;
        let name = sample.name.clone();

        if let Ok(mut guard) = self.slots.lock() {
            guard[ch] = Some(sample);
        }

        Ok(format!("Laddade ljud \"{name}\" på CH0{}", ch + 1))
    }

    pub fn get_channel_sample(&self, ch: usize) -> Option<ChannelSample> {
        if ch >= 4 {
            return None;
        }
        self.slots.lock().ok()?.get(ch)?.clone()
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
        if let (Some(ls), Some(le)) = (sample.loop_start, sample.loop_end) {
            let le_c = le.min(sample.data.len());
            if le_c > ls + 1 && self.pos >= (le_c - 1) as f64 {
                let loop_len = (le_c - ls) as f64;
                self.pos = ls as f64 + ((self.pos - ls as f64) % loop_len);
            }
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

/// Decode a FastTracker II Extended Instrument (`.xi`) file (8-bit or 16-bit delta-encoded PCM,
/// forward & ping-pong loops, relative note & finetune).
pub fn decode_xi(bytes: &[u8]) -> Result<XiDecoded, String> {
    if bytes.len() < 298 || &bytes[0..21] != b"Extended Instrument: " {
        return Err("Ogiltig .xi-fil (saknar FastTracker II 'Extended Instrument: '-header)".to_string());
    }

    let inst_name = bytes[21..43]
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| if b >= 0x20 && b < 0x7F { b as char } else { ' ' })
        .collect::<String>()
        .trim()
        .to_string();

    let note_map = &bytes[66..162];
    let num_samples = u16::from_le_bytes([bytes[296], bytes[297]]) as usize;
    if num_samples == 0 {
        return Err("XI-instrumentet innehåller inga samplingar".to_string());
    }

    let headers_end = 298 + num_samples * 40;
    if headers_end > bytes.len() {
        return Err("Skadad .xi-fil (ofullständiga sample-headers)".to_string());
    }

    struct XiSmpHdr {
        len_bytes: usize,
        loop_start_bytes: usize,
        loop_len_bytes: usize,
        volume: u8,
        finetune: i8,
        flags: u8,
        rel_note: i8,
    }

    let mut hdrs = Vec::with_capacity(num_samples);
    for i in 0..num_samples {
        let o = 298 + i * 40;
        let len_bytes = u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as usize;
        let loop_start_bytes =
            u32::from_le_bytes([bytes[o + 4], bytes[o + 5], bytes[o + 6], bytes[o + 7]]) as usize;
        let loop_len_bytes =
            u32::from_le_bytes([bytes[o + 8], bytes[o + 9], bytes[o + 10], bytes[o + 11]]) as usize;
        let volume = bytes[o + 12];
        let finetune = bytes[o + 13] as i8;
        let flags = bytes[o + 14];
        let rel_note = bytes[o + 16] as i8;
        hdrs.push(XiSmpHdr {
            len_bytes,
            loop_start_bytes,
            loop_len_bytes,
            volume,
            finetune,
            flags,
            rel_note,
        });
    }

    // Choose sample mapped to C-4 (index 48), or fallback to first non-empty sample
    let c4_idx = note_map[48] as usize;
    let chosen_idx = if c4_idx < num_samples && hdrs[c4_idx].len_bytes > 0 {
        c4_idx
    } else {
        hdrs.iter()
            .position(|h| h.len_bytes > 0)
            .ok_or_else(|| "XI-instrumentet har bara tomma samplingar".to_string())?
    };

    let mut data_off = headers_end;
    for h in &hdrs[..chosen_idx] {
        data_off = data_off.saturating_add(h.len_bytes);
    }
    let h = &hdrs[chosen_idx];
    if data_off >= bytes.len() {
        return Err("Skadad .xi-fil (saknar sampledata)".to_string());
    }
    let avail = (bytes.len() - data_off).min(h.len_bytes);
    let raw = &bytes[data_off..data_off + avail];

    let is_16bit = (h.flags & 0x10) != 0;
    let mut pcm = if is_16bit {
        let mut out = Vec::with_capacity(raw.len() / 2);
        let mut acc: i16 = 0;
        for c in raw.chunks_exact(2) {
            let d = i16::from_le_bytes([c[0], c[1]]);
            acc = acc.wrapping_add(d);
            out.push(acc as f32 / 32768.0);
        }
        out
    } else {
        let mut out = Vec::with_capacity(raw.len());
        let mut acc: i8 = 0;
        for &b in raw {
            acc = acc.wrapping_add(b as i8);
            out.push(acc as f32 / 128.0);
        }
        out
    };

    if pcm.is_empty() {
        return Err("XI-samplingen innehöll ingen ljuddata".to_string());
    }

    let loop_type = h.flags & 0x03;
    let (mut loop_start, mut loop_end) = if loop_type != 0 && h.loop_len_bytes > 0 {
        let ls = if is_16bit {
            h.loop_start_bytes / 2
        } else {
            h.loop_start_bytes
        };
        let ll = if is_16bit {
            h.loop_len_bytes / 2
        } else {
            h.loop_len_bytes
        };
        let le = (ls + ll).min(pcm.len());
        if le > ls + 1 {
            (Some(ls), Some(le))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    // Unroll ping-pong loop (type 2) into a seamless forward loop
    if loop_type == 2 {
        if let (Some(ls), Some(le)) = (loop_start, loop_end) {
            let mut mirrored: Vec<f32> = pcm[ls..le].iter().rev().copied().collect();
            pcm.truncate(le);
            pcm.append(&mut mirrored);
            loop_end = Some(pcm.len());
            loop_start = Some(ls);
        }
    }

    // FastTracker II reference rate at C-4 is 8363 Hz adjusted by relative_note + finetune
    let effective_sr =
        (8363.0_f64 * 2.0_f64.powf((h.rel_note as f64 + h.finetune as f64 / 128.0) / 12.0))
            .clamp(2000.0, 192_000.0) as f32;
    let volume = (h.volume as f32 / 64.0).clamp(0.15, 1.0);

    Ok(XiDecoded {
        name: inst_name,
        data: pcm,
        sample_rate: effective_sr,
        volume,
        loop_start,
        loop_end,
    })
}
