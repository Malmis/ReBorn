use crate::audio::RackParams;
use crate::dsp::drums::NUM_DRUM_VOICES;
use crate::sequencer::{Pattern, Tb303Step, NUM_PATTERNS, NUM_STEPS};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct RebornFile {
    format: String,
    title: String,
    params: RackParams,
}

pub struct LoadResult {
    pub params: RackParams,
    pub status_message: String,
}

/// Save current rack state and patterns to a `.reborn` (JSON) file.
pub fn save_song(path: &Path, params: &RackParams) -> Result<String, String> {
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .to_string();

    let mut clean_params = params.clone();
    clean_params.seq.playing = false;
    clean_params.seq.recording = false;

    let file_data = RebornFile {
        format: "reborn-rb338-v1".to_string(),
        title: title.clone(),
        params: clean_params,
    };

    let json = serde_json::to_string_pretty(&file_data)
        .map_err(|e| format!("Kunde inte serialisera låten: {e}"))?;

    fs::write(path, json).map_err(|e| format!("Kunde inte skriva filen: {e}"))?;
    Ok(format!("Sparade \"{title}\""))
}

/// Open either a native `.reborn`/`.json` file or a classic Propellerhead ReBirth `.rbs` file.
pub fn load_song(path: &Path) -> Result<LoadResult, String> {
    let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa filen: {e}"))?;
    if bytes.is_empty() {
        return Err("Filen är tom.".to_string());
    }

    // 1. Check for ReBirth 2.x IFF container ("CAT " ... "RB40" / "RB41" / "RB42")
    if bytes.len() >= 12 && &bytes[0..4] == b"CAT " {
        return import_rbs_v2(&bytes, path);
    }

    // 2. Check for ReBirth 1.x Standard MIDI File ("MThd")
    if bytes.len() >= 14 && &bytes[0..4] == b"MThd" {
        return import_rbs_v1_midi(&bytes, path);
    }

    // 3. Otherwise try native Reborn JSON format
    let text = String::from_utf8(bytes)
        .map_err(|_| "Okänt binärformat (inte .reborn eller giltig .rbs-fil).".to_string())?;

    let parsed: RebornFile = serde_json::from_str(&text)
        .map_err(|e| format!("Ogiltig .reborn/.json-fil: {e}"))?;

    Ok(LoadResult {
        params: parsed.params,
        status_message: format!("Öppnade \"{}\"", parsed.title),
    })
}

#[derive(Debug)]
struct IffChunk<'a> {
    id: [u8; 4],
    data: &'a [u8],
}

fn parse_iff_chunks(mut slice: &[u8]) -> Vec<IffChunk<'_>> {
    let mut chunks = Vec::new();
    while slice.len() >= 8 {
        let id = [slice[0], slice[1], slice[2], slice[3]];
        let size = u32::from_be_bytes([slice[4], slice[5], slice[6], slice[7]]) as usize;
        slice = &slice[8..];
        let actual_len = size.min(slice.len());
        let data = &slice[..actual_len];
        chunks.push(IffChunk { id, data });

        // IFF chunks are 2-byte aligned
        let advance = (actual_len + (actual_len & 1)).min(slice.len());
        slice = &slice[advance..];
    }
    chunks
}

fn collect_all_chunks<'a>(bytes: &'a [u8], out: &mut Vec<IffChunk<'a>>) {
    for chunk in parse_iff_chunks(bytes) {
        if &chunk.id == b"CAT " || &chunk.id == b"FORM" || &chunk.id == b"LIST" {
            if chunk.data.len() >= 4 {
                // Skip 4-byte form/cat type (e.g. "RB40") and recurse
                out.push(IffChunk {
                    id: [chunk.data[0], chunk.data[1], chunk.data[2], chunk.data[3]],
                    data: &chunk.data[4..],
                });
                collect_all_chunks(&chunk.data[4..], out);
            }
        } else {
            out.push(chunk);
        }
    }
}

fn extract_printable_string(data: &[u8]) -> Option<String> {
    let s: String = data
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|&&b| b >= 0x20 && b <= 0x7E)
        .map(|&b| b as char)
        .collect();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Import ReBirth 2.x `.rbs` (CAT / RB40 IFF container)
fn import_rbs_v2(bytes: &[u8], path: &Path) -> Result<LoadResult, String> {
    let mut chunks = Vec::new();
    collect_all_chunks(bytes, &mut chunks);

    let version_tag = if bytes.len() >= 12 {
        String::from_utf8_lossy(&bytes[8..12]).to_string()
    } else {
        "RB40".to_string()
    };

    let mut params = RackParams::default();
    params.seq.playing = false;
    params.seq.current_pattern = 0;

    let mut song_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBirth Song")
        .to_string();

    let mut found_bpm: Option<f32> = None;
    let mut tb303_chunks: Vec<&[u8]> = Vec::new();
    let mut drum_chunks: Vec<&[u8]> = Vec::new();
    let mut chunk_names: Vec<String> = Vec::new();

    for ch in &chunks {
        let name = String::from_utf8_lossy(&ch.id).to_string();
        if chunk_names.len() < 12 && !chunk_names.contains(&name) {
            chunk_names.push(name.clone());
        }

        match &ch.id {
            b"TITL" | b"NAME" => {
                if let Some(t) = extract_printable_string(ch.data) {
                    song_title = t;
                }
            }
            b"HEAD" | b"INFO" | b"SONG" => {
                // Scan for plausible BPM (16-bit BE or LE in 60..200) if not yet found
                if found_bpm.is_none() && ch.data.len() >= 4 {
                    for win in ch.data.windows(2) {
                        let be = u16::from_be_bytes([win[0], win[1]]);
                        if (70..=180).contains(&be) {
                            found_bpm = Some(be as f32);
                            break;
                        }
                    }
                }
            }
            id if id.windows(3).any(|w| w == b"303")
                || id == b"PAT3"
                || id == b"TB3A"
                || id == b"TB3B" =>
            {
                tb303_chunks.push(ch.data);
            }
            id if id.windows(3).any(|w| w == b"808")
                || id.windows(3).any(|w| w == b"909")
                || id == b"DRUM" =>
            {
                drum_chunks.push(ch.data);
            }
            _ => {}
        }
    }

    if let Some(bpm) = found_bpm {
        params.seq.bpm = bpm.clamp(60.0, 200.0);
    }

    // Populate patterns from extracted TB-303 / drum chunks if available
    if !tb303_chunks.is_empty() || !drum_chunks.is_empty() {
        for p in 0..NUM_PATTERNS {
            params.seq.patterns[p] = Pattern::default();
        }
        if let Some(data) = tb303_chunks.first() {
            decode_303_bytes(data, &mut params.seq.patterns[0].tb303_1);
        }
        if let Some(data) = tb303_chunks.get(1) {
            decode_303_bytes(data, &mut params.seq.patterns[0].tb303_2);
        }
        if let Some(data) = drum_chunks.first() {
            decode_drum_bytes(data, &mut params.seq.patterns[0].tr808.steps);
        }
        if let Some(data) = drum_chunks.get(1) {
            decode_drum_bytes(data, &mut params.seq.patterns[0].tr909.steps);
        }
    }

    Ok(LoadResult {
        params,
        status_message: format!(
            "Importerade ReBirth 2.x ({version_tag}) \"{song_title}\" — {} chunks ({:.0} BPM)",
            chunks.len(),
            found_bpm.unwrap_or(134.0)
        ),
    })
}

fn decode_303_bytes(data: &[u8], steps: &mut [Tb303Step; NUM_STEPS]) {
    // Best-effort decode of 16-step TB-303 pattern bytes:
    // Each step typically encodes pitch (low 4 bits), octave, gate, accent, slide.
    let stride = if data.len() >= NUM_STEPS * 2 { 2 } else { 1 };
    for i in 0..NUM_STEPS {
        let idx = i * stride;
        if idx >= data.len() {
            break;
        }
        let b0 = data[idx];
        let b1 = if stride == 2 && idx + 1 < data.len() {
            data[idx + 1]
        } else {
            b0
        };
        steps[i] = Tb303Step {
            gate: (b0 & 0x80) != 0 || (b0 & 0x0F) != 0,
            note: (b0 & 0x0F) % 12,
            octave: match (b1 >> 4) & 0x03 {
                1 => 1,
                2 => -1,
                _ => 0,
            },
            accent: (b1 & 0x40) != 0,
            slide: (b1 & 0x20) != 0,
        };
    }
}

fn decode_drum_bytes(data: &[u8], steps: &mut [[bool; NUM_STEPS]; NUM_DRUM_VOICES]) {
    // Each voice is commonly stored as a 16-bit step bitmask (2 bytes per voice)
    for v in 0..NUM_DRUM_VOICES {
        let idx = v * 2;
        if idx + 1 >= data.len() {
            break;
        }
        let mask = u16::from_be_bytes([data[idx], data[idx + 1]]);
        for s in 0..NUM_STEPS {
            steps[v][s] = ((mask >> s) & 1) != 0;
        }
    }
}

/// Import ReBirth 1.x `.rbs` (Standard MIDI File starting with `MThd`)
fn import_rbs_v1_midi(bytes: &[u8], path: &Path) -> Result<LoadResult, String> {
    let mut params = RackParams::default();
    params.seq.playing = false;
    params.seq.current_pattern = 0;

    let song_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBirth 1.x Song")
        .to_string();

    let mut bpm = 130.0_f32;
    let mut sysex_count = 0usize;
    let mut note_events: Vec<(u8, u8)> = Vec::new(); // (channel, note)

    // Scan MTrk chunks for MIDI Tempo meta-events (FF 51 03 tt tt tt), SysEx, and Note-On
    let mut pos = 0;
    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let len = u32::from_be_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = (pos + len).min(bytes.len());
        let chunk = &bytes[pos..end];

        if tag == b"MTrk" {
            let mut i = 0;
            while i < chunk.len() {
                // Tempo meta-event: FF 51 03 xx yy zz
                if i + 5 < chunk.len()
                    && chunk[i] == 0xFF
                    && chunk[i + 1] == 0x51
                    && chunk[i + 2] == 0x03
                {
                    let us_per_beat = ((chunk[i + 3] as u32) << 16)
                        | ((chunk[i + 4] as u32) << 8)
                        | (chunk[i + 5] as u32);
                    if us_per_beat > 0 {
                        bpm = (60_000_000.0 / us_per_beat as f32).clamp(60.0, 200.0);
                    }
                    i += 6;
                    continue;
                }
                // SysEx
                if chunk[i] == 0xF0 {
                    sysex_count += 1;
                }
                // MIDI Note-On (0x90..0x9F)
                if (chunk[i] & 0xF0) == 0x90 && i + 2 < chunk.len() {
                    let ch = chunk[i] & 0x0F;
                    let note = chunk[i + 1] & 0x7F;
                    let vel = chunk[i + 2] & 0x7F;
                    if vel > 0 {
                        note_events.push((ch, note));
                    }
                }
                i += 1;
            }
        }
        pos = end;
    }

    params.seq.bpm = bpm;

    // Map any captured MIDI note events onto TB-303 #1 / #2
    if !note_events.is_empty() {
        for p in 0..NUM_PATTERNS {
            params.seq.patterns[p] = Pattern::default();
        }
        for (idx, &(ch, note)) in note_events.iter().take(NUM_STEPS).enumerate() {
            let step = Tb303Step {
                gate: true,
                note: note % 12,
                octave: ((note as i32 / 12) - 3).clamp(-1, 1) as i8,
                accent: idx % 4 == 0,
                slide: false,
            };
            if ch % 2 == 0 {
                params.seq.patterns[0].tb303_1[idx] = step;
            } else {
                params.seq.patterns[0].tb303_2[idx] = step;
            }
        }
    }

    Ok(LoadResult {
        params,
        status_message: format!(
            "Importerade ReBirth 1.x MIDI \"{song_title}\" ({bpm:.0} BPM, {sysex_count} SysEx)"
        ),
    })
}
