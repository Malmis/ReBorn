use crate::audio::RackParams;
use crate::dsp::drums::NUM_DRUM_VOICES;
use crate::sequencer::{Pattern, Tb303Step, NUM_PATTERNS, NUM_STEPS};
use std::fs;
use std::path::Path;

const GM_DRUM_NOTES: [u8; NUM_DRUM_VOICES] = [36, 38, 41, 45, 48, 39, 42, 46];

fn push_vlq(out: &mut Vec<u8>, mut val: u32) {
    let mut buf = [0u8; 4];
    let mut len = 0;
    buf[0] = (val & 0x7F) as u8;
    len += 1;
    val >>= 7;
    while val > 0 && len < 4 {
        buf[len] = ((val & 0x7F) as u8) | 0x80;
        len += 1;
        val >>= 7;
    }
    for i in (0..len).rev() {
        out.push(buf[i]);
    }
}

fn wrap_track(track_data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(track_data.len() + 12);
    out.extend_from_slice(b"MTrk");
    let mut body = track_data.to_vec();
    // End of Track meta event
    body.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// Export ReBorn patterns or recorded Song as a multi-track Standard MIDI File (.mid, Type 1, 480 PPQ)
pub fn export_midi(path: &Path, params: &RackParams) -> Result<String, String> {
    let ppq: u16 = 480;
    let step_ticks: u32 = (ppq as u32) / 4; // 16th note = 120 ticks
    let gate_ticks: u32 = step_ticks - 20;

    let bars: Vec<[usize; 4]> = if !params.seq.song_bars.is_empty() {
        params.seq.song_bars.clone()
    } else {
        vec![params.seq.unit_patterns; 4]
    };

    // Track 0: Tempo track
    let mut trk0 = Vec::new();
    let us_per_beat = (60_000_000.0 / params.seq.bpm.clamp(40.0, 240.0)) as u32;
    trk0.extend_from_slice(&[
        0x00,
        0xFF,
        0x51,
        0x03,
        ((us_per_beat >> 16) & 0xFF) as u8,
        ((us_per_beat >> 8) & 0xFF) as u8,
        (us_per_beat & 0xFF) as u8,
    ]);

    // Helper to build a monophonic synth MIDI track
    let build_synth_track = |ch: u8, unit_idx: usize, is_first: bool| -> Vec<u8> {
        let mut events: Vec<(u32, [u8; 3])> = Vec::new();
        for (b_idx, bar) in bars.iter().enumerate() {
            let p_idx = bar[unit_idx].min(NUM_PATTERNS - 1);
            let steps = if is_first {
                &params.seq.patterns[p_idx].tb303_1
            } else {
                &params.seq.patterns[p_idx].tb303_2
            };
            for s in 0..NUM_STEPS {
                let st = steps[s];
                if st.gate {
                    let tick = ((b_idx * NUM_STEPS + s) as u32) * step_ticks;
                    let note = (st.midi_note().round() as i32).clamp(0, 127) as u8;
                    let vel = if st.accent { 120 } else { 90 };
                    events.push((tick, [0x90 | (ch & 0x0F), note, vel]));
                    events.push((tick + gate_ticks, [0x80 | (ch & 0x0F), note, 0]));
                }
            }
        }
        events.sort_by_key(|e| e.0);
        let mut trk = Vec::new();
        let mut last_tick = 0u32;
        for (tick, msg) in events {
            let delta = tick.saturating_sub(last_tick);
            push_vlq(&mut trk, delta);
            trk.extend_from_slice(&msg);
            last_tick = tick;
        }
        trk
    };

    // Track 3: Combined GM Drum track (Ch 10 = index 9)
    let mut drum_events: Vec<(u32, [u8; 3])> = Vec::new();
    for (b_idx, bar) in bars.iter().enumerate() {
        let p808 = &params.seq.patterns[bar[2].min(NUM_PATTERNS - 1)].tr808;
        let p909 = &params.seq.patterns[bar[3].min(NUM_PATTERNS - 1)].tr909;
        for s in 0..NUM_STEPS {
            let tick = ((b_idx * NUM_STEPS + s) as u32) * step_ticks;
            for v in 0..NUM_DRUM_VOICES {
                if p808.steps[v][s] || p909.steps[v][s] {
                    let note = GM_DRUM_NOTES[v];
                    let vel = if p808.accent[s] || p909.accent[s] { 124 } else { 96 };
                    drum_events.push((tick, [0x99, note, vel]));
                    drum_events.push((tick + 60, [0x89, note, 0]));
                }
            }
        }
    }
    drum_events.sort_by_key(|e| e.0);
    let mut trk3 = Vec::new();
    let mut last_tick = 0u32;
    for (tick, msg) in drum_events {
        let delta = tick.saturating_sub(last_tick);
        push_vlq(&mut trk3, delta);
        trk3.extend_from_slice(&msg);
        last_tick = tick;
    }

    let trk1 = build_synth_track(0, 0, true);
    let trk2 = build_synth_track(1, 1, false);

    // Assemble SMF Type 1 header + 4 tracks
    let mut midi = Vec::new();
    midi.extend_from_slice(b"MThd");
    midi.extend_from_slice(&6u32.to_be_bytes());
    midi.extend_from_slice(&1u16.to_be_bytes()); // Format 1
    midi.extend_from_slice(&4u16.to_be_bytes()); // 4 tracks
    midi.extend_from_slice(&ppq.to_be_bytes());

    midi.extend_from_slice(&wrap_track(&trk0));
    midi.extend_from_slice(&wrap_track(&trk1));
    midi.extend_from_slice(&wrap_track(&trk2));
    midi.extend_from_slice(&wrap_track(&trk3));

    fs::write(path, midi).map_err(|e| format!("Kunde inte skriva MIDI-fil: {e}"))?;
    Ok(format!("Exporterade MIDI (.mid) med {} takter", bars.len()))
}

/// Import a Standard MIDI File (.mid) into ReBorn patterns (Ch 1 -> 303#1, Ch 2 -> 303#2, Ch 10 -> 909)
pub fn import_midi(path: &Path) -> Result<(RackParams, String), String> {
    let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa MIDI-fil: {e}"))?;
    if bytes.len() < 14 || &bytes[0..4] != b"MThd" {
        return Err("Ogiltig Standard MIDI-fil (saknar MThd)".to_string());
    }

    let mut params = RackParams::default();
    params.seq.playing = false;
    params.seq.current_pattern = 0;
    params.seq.unit_patterns = [0, 0, 0, 0];
    for p in 0..NUM_PATTERNS {
        params.seq.patterns[p] = Pattern::default();
    }

    let mut bpm = 130.0_f32;
    let mut s1_idx = 0usize;
    let mut s2_idx = 0usize;
    let mut drum_idx = 0usize;

    let mut pos = 0usize;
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
                if i + 5 < chunk.len()
                    && chunk[i] == 0xFF
                    && chunk[i + 1] == 0x51
                    && chunk[i + 2] == 0x03
                {
                    let us = ((chunk[i + 3] as u32) << 16)
                        | ((chunk[i + 4] as u32) << 8)
                        | (chunk[i + 5] as u32);
                    if us > 0 {
                        bpm = (60_000_000.0 / us as f32).clamp(60.0, 200.0);
                    }
                    i += 6;
                    continue;
                }
                if (chunk[i] & 0xF0) == 0x90 && i + 2 < chunk.len() {
                    let ch = chunk[i] & 0x0F;
                    let note = chunk[i + 1] & 0x7F;
                    let vel = chunk[i + 2] & 0x7F;
                    if vel > 0 {
                        if ch == 9 {
                            // GM Drums -> TR-909
                            let v = match note {
                                35 | 36 => Some(0),
                                38 | 40 => Some(1),
                                41 | 43 => Some(2),
                                45 | 47 => Some(3),
                                48 | 50 => Some(4),
                                39 => Some(5),
                                42 | 44 => Some(6),
                                46 => Some(7),
                                _ => None,
                            };
                            if let Some(voice) = v {
                                let p = (drum_idx / NUM_STEPS).min(NUM_PATTERNS - 1);
                                let step = drum_idx % NUM_STEPS;
                                params.seq.patterns[p].tr909.steps[voice][step] = true;
                                drum_idx += 1;
                            }
                        } else if ch == 1 {
                            let p = (s2_idx / NUM_STEPS).min(NUM_PATTERNS - 1);
                            let step = s2_idx % NUM_STEPS;
                            params.seq.patterns[p].tb303_2[step] = Tb303Step {
                                gate: true,
                                note: note % 12,
                                octave: ((note as i32 / 12) - 3).clamp(-1, 1) as i8,
                                accent: vel >= 105,
                                slide: false,
                            };
                            s2_idx += 1;
                        } else {
                            let p = (s1_idx / NUM_STEPS).min(NUM_PATTERNS - 1);
                            let step = s1_idx % NUM_STEPS;
                            params.seq.patterns[p].tb303_1[step] = Tb303Step {
                                gate: true,
                                note: note % 12,
                                octave: ((note as i32 / 12) - 3).clamp(-1, 1) as i8,
                                accent: vel >= 105,
                                slide: false,
                            };
                            s1_idx += 1;
                        }
                    }
                }
                i += 1;
            }
        }
        pos = end;
    }

    params.seq.bpm = bpm;
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("MIDI Song");
    Ok((
        params,
        format!("Importerade MIDI \"{title}\" ({bpm:.0} BPM)"),
    ))
}
