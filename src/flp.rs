use crate::audio::RackParams;
use crate::dsp::drums::NUM_DRUM_VOICES;
use crate::sequencer::{Pattern, Tb303Step, NUM_PATTERNS, NUM_STEPS};
use std::fs;
use std::path::Path;

fn read_varint(data: &[u8], pos: &mut usize) -> usize {
    let mut val = 0usize;
    let mut shift = 0u32;
    while *pos < data.len() {
        let b = data[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as usize) << shift;
        if (b & 0x80) == 0 {
            break;
        }
        shift += 7;
        if shift >= 28 {
            break;
        }
    }
    val
}

fn decode_flp_text(bytes: &[u8]) -> String {
    // FL Studio 12+ uses UTF-16LE null-terminated strings; older versions use ASCII/UTF-8
    if bytes.len() >= 2 && bytes.len() % 2 == 0 && bytes[1] == 0 {
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        String::from_utf16_lossy(&u16s).trim().to_string()
    } else {
        let slice = bytes
            .split(|&b| b == 0)
            .next()
            .unwrap_or(bytes);
        String::from_utf8_lossy(slice).trim().to_string()
    }
}

/// Import a Fruity Loops / FL Studio `.flp` project file (`FLhd` + `FLdt` TLV event stream).
/// Extracts title, BPM, PPQ, and Piano Roll pattern notes (`event 224`) into ReBorn patterns.
pub fn import_flp(path: &Path) -> Result<(RackParams, String), String> {
    let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa .flp-fil: {e}"))?;
    if bytes.len() < 22 || &bytes[0..4] != b"FLhd" {
        return Err("Ogiltig FL Studio .flp-fil (saknar FLhd-header)".to_string());
    }

    let hdr_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let ppq = if hdr_len >= 6 && bytes.len() >= 14 {
        u16::from_le_bytes([bytes[12], bytes[13]]).max(24) as u32
    } else {
        96
    };

    let dt_pos = 8 + hdr_len;
    if dt_pos + 8 > bytes.len() || &bytes[dt_pos..dt_pos + 4] != b"FLdt" {
        return Err("Ogiltig FL Studio .flp-fil (saknar FLdt-chunk)".to_string());
    }

    let dt_len = u32::from_le_bytes([
        bytes[dt_pos + 4],
        bytes[dt_pos + 5],
        bytes[dt_pos + 6],
        bytes[dt_pos + 7],
    ]) as usize;
    let payload_start = dt_pos + 8;
    let payload_end = (payload_start + dt_len).min(bytes.len());
    let data = &bytes[payload_start..payload_end];

    let mut params = RackParams::default();
    params.seq.playing = false;
    params.seq.current_pattern = 0;
    params.seq.unit_patterns = [0, 0, 0, 0];
    for p in 0..NUM_PATTERNS {
        params.seq.patterns[p] = Pattern::default();
    }

    let mut title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("FL Studio Song")
        .to_string();
    let mut bpm = 130.0_f32;
    let mut cur_pat: usize = 0;
    let mut note_count = 0usize;
    let mut pat_seen = [false; NUM_PATTERNS];

    let step_ticks = (ppq / 4).max(1);
    let mut pos = 0usize;

    while pos < data.len() {
        let ev_id = data[pos];
        pos += 1;

        match ev_id {
            // 1-byte events (0..=63)
            0..=63 => {
                if pos >= data.len() {
                    break;
                }
                let _v = data[pos];
                pos += 1;
            }
            // 2-byte events (64..=127)
            64..=127 => {
                if pos + 2 > data.len() {
                    break;
                }
                let v = u16::from_le_bytes([data[pos], data[pos + 1]]);
                pos += 2;
                match ev_id {
                    // FLP_NewPat (65): 1-based pattern index
                    65 => {
                        cur_pat = (v as usize).saturating_sub(1);
                    }
                    // FLP_Tempo (66): legacy integer BPM
                    66 if (40..=260).contains(&v) => {
                        bpm = v as f32;
                    }
                    _ => {}
                }
            }
            // 4-byte events (128..=191)
            128..=191 => {
                if pos + 4 > data.len() {
                    break;
                }
                let v = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
                pos += 4;
                // FLP_FineTempo (156): BPM * 1000
                if ev_id == 156 {
                    let b = v as f32 / 1000.0;
                    if (40.0..=260.0).contains(&b) {
                        bpm = b;
                    }
                }
            }
            // Variable-length events (192..=255)
            192..=255 => {
                let len = read_varint(data, &mut pos);
                let end = (pos + len).min(data.len());
                let slice = &data[pos..end];
                pos = end;

                match ev_id {
                    // FLP_Text_Title (194)
                    194 => {
                        let t = decode_flp_text(slice);
                        if !t.is_empty() {
                            title = t;
                        }
                    }
                    // FLP_PatternNotes (224): array of 24-byte Piano Roll Note structs
                    224 => {
                        let p_slot = cur_pat % NUM_PATTERNS;
                        for note_chunk in slice.chunks_exact(24) {
                            let tick = u32::from_le_bytes([
                                note_chunk[0],
                                note_chunk[1],
                                note_chunk[2],
                                note_chunk[3],
                            ]);
                            let rack_ch = u16::from_le_bytes([note_chunk[6], note_chunk[7]]) as usize;
                            let key = u16::from_le_bytes([note_chunk[12], note_chunk[13]]) as i32;
                            let vel = note_chunk[20];

                            let step = ((tick / step_ticks) as usize) % NUM_STEPS;
                            let semi = (key.rem_euclid(12)) as u8;
                            // FL Studio C5 = 60 -> shift into acid bass/lead range
                            let oct = ((key / 12) - 4).clamp(-1, 1) as i8;
                            let accent = vel >= 105;

                            match rack_ch {
                                0 => {
                                    params.seq.patterns[p_slot].tb303_1[step] = Tb303Step {
                                        gate: true,
                                        note: semi,
                                        octave: oct,
                                        accent,
                                        slide: false,
                                    };
                                }
                                1 => {
                                    params.seq.patterns[p_slot].tb303_2[step] = Tb303Step {
                                        gate: true,
                                        note: semi,
                                        octave: oct,
                                        accent,
                                        slide: false,
                                    };
                                }
                                ch => {
                                    let drum_v = (ch - 2) % NUM_DRUM_VOICES;
                                    if ch % 2 == 0 {
                                        params.seq.patterns[p_slot].tr909.steps[drum_v][step] = true;
                                        if accent {
                                            params.seq.patterns[p_slot].tr909.accent[step] = true;
                                        }
                                    } else {
                                        params.seq.patterns[p_slot].tr808.steps[drum_v][step] = true;
                                        if accent {
                                            params.seq.patterns[p_slot].tr808.accent[step] = true;
                                        }
                                    }
                                }
                            }
                            pat_seen[p_slot] = true;
                            note_count += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    params.seq.bpm = bpm.clamp(60.0, 200.0);

    // Build song_bars from discovered patterns if multiple patterns had notes
    let active_pats: Vec<usize> = (0..NUM_PATTERNS).filter(|&i| pat_seen[i]).collect();
    if active_pats.len() > 1 {
        params.seq.song_bars = active_pats.iter().map(|&p| [p; 4]).collect();
    }

    Ok((
        params,
        format!(
            "Importerade FL Studio .flp \"{title}\" ({bpm:.0} BPM, {note_count} noter i {} patterns)",
            active_pats.len().max(1)
        ),
    ))
}
