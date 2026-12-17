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

fn read_vlq(data: &[u8], pos: &mut usize) -> u32 {
    let mut val = 0u32;
    for _ in 0..4 {
        if *pos >= data.len() {
            break;
        }
        let b = data[*pos];
        *pos += 1;
        val = (val << 7) | ((b & 0x7F) as u32);
        if (b & 0x80) == 0 {
            break;
        }
    }
    val
}

/// Import a Standard MIDI File (.mid) with full multi-channel tick timing into the editable Tracker (`XrnsSong`).
pub fn import_midi_to_xrns(
    path: &Path,
) -> Result<(crate::xrns::XrnsSong, crate::tracker::TrackerInfo), String> {
    let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa MIDI-fil: {e}"))?;
    if bytes.len() < 14 || &bytes[0..4] != b"MThd" {
        return Err("Ogiltig Standard MIDI-fil (saknar MThd)".to_string());
    }

    let ppq = u16::from_be_bytes([bytes[12], bytes[13]]).max(24) as u32;
    let step_ticks = (ppq / 4).max(1); // 16th-note resolution (LPB = 4)

    let mut bpm = 125.0_f32;
    let mut raw_events: Vec<(usize, usize, i32, f32)> = Vec::new(); // (row, ch, note_or_off, vol)
    let mut used_channels = [false; 16];

    let mut pos = 14usize;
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
            let mut i = 0usize;
            let mut abs_tick = 0u64;
            let mut running_status = 0u8;

            while i < chunk.len() {
                let delta = read_vlq(chunk, &mut i) as u64;
                abs_tick += delta;
                if i >= chunk.len() {
                    break;
                }

                let mut status = chunk[i];
                if status < 0x80 {
                    status = running_status;
                } else {
                    i += 1;
                    if status < 0xF0 {
                        running_status = status;
                    }
                }

                if status == 0xFF {
                    if i >= chunk.len() {
                        break;
                    }
                    let meta_type = chunk[i];
                    i += 1;
                    let mlen = read_vlq(chunk, &mut i) as usize;
                    if meta_type == 0x51 && mlen == 3 && i + 3 <= chunk.len() {
                        let us = ((chunk[i] as u32) << 16)
                            | ((chunk[i + 1] as u32) << 8)
                            | (chunk[i + 2] as u32);
                        if us > 0 {
                            bpm = (60_000_000.0 / us as f32).clamp(40.0, 260.0);
                        }
                    }
                    i = (i + mlen).min(chunk.len());
                } else if status == 0xF0 || status == 0xF7 {
                    let slen = read_vlq(chunk, &mut i) as usize;
                    i = (i + slen).min(chunk.len());
                } else {
                    let kind = status & 0xF0;
                    let ch = (status & 0x0F) as usize;
                    match kind {
                        0x80 | 0x90 => {
                            if i + 2 > chunk.len() {
                                break;
                            }
                            let note = (chunk[i] & 0x7F) as i32;
                            let vel = chunk[i + 1] & 0x7F;
                            i += 2;
                            let row = (abs_tick / step_ticks as u64) as usize;
                            if row < 16_384 {
                                used_channels[ch] = true;
                                if kind == 0x90 && vel > 0 {
                                    raw_events.push((row, ch, note, (vel as f32 / 127.0).clamp(0.1, 1.0)));
                                } else {
                                    raw_events.push((row, ch, -1, 0.0));
                                }
                            }
                        }
                        0xA0 | 0xB0 | 0xE0 => {
                            i = (i + 2).min(chunk.len());
                        }
                        0xC0 | 0xD0 => {
                            i = (i + 1).min(chunk.len());
                        }
                        _ => break,
                    }
                }
            }
        }
        pos = end;
    }

    // Compact active MIDI channels into tracker columns 0..num_ch
    let active_chs: Vec<usize> = (0..16).filter(|&c| used_channels[c]).collect();
    let num_ch = active_chs.len().clamp(1, 16);
    let max_row = raw_events.iter().map(|e| e.0).max().unwrap_or(63);
    // Round up to multiple of 64 rows
    let total_rows = ((max_row / 64) + 1) * 64;

    // Build 3 starter samples (00: Saw Lead C-4, 01: Warm Sub Bass C-4, 02: Drum Hit)
    let sr = 44_100.0_f32;
    let mut lead_pcm = Vec::with_capacity(22_000);
    for idx in 0..22_000 {
        let t = idx as f32 / sr;
        let ph = (t * 261.63) % 1.0;
        let env = (-t * 5.0).exp();
        lead_pcm.push((2.0 * ph - 1.0) * env * 0.65);
    }
    let mut bass_pcm = Vec::with_capacity(22_000);
    for idx in 0..22_000 {
        let t = idx as f32 / sr;
        let ph = (t * 261.63) % 1.0;
        let sq = if ph < 0.5 { 0.7 } else { -0.7 };
        let env = (-t * 4.5).exp();
        bass_pcm.push(sq * env * 0.65);
    }
    let mut drum_pcm = Vec::with_capacity(12_000);
    let mut ph = 0.0_f32;
    for idx in 0..12_000 {
        let t = idx as f32 / sr;
        ph += (52.0 + 165.0 * (-t * 36.0).exp()) / sr;
        drum_pcm.push(((ph * std::f32::consts::TAU).sin() * 1.6).tanh() * (-t * 8.0).exp());
    }

    let samples = vec![
        Some(crate::xrns::XrnsSample {
            data: lead_pcm,
            channels: 1,
            sample_rate: sr,
            base_note: 60.0, // MIDI middle C = 60
            volume: 0.9,
            loop_start: None,
            loop_end: None,
        }),
        Some(crate::xrns::XrnsSample {
            data: bass_pcm,
            channels: 1,
            sample_rate: sr,
            base_note: 60.0,
            volume: 0.9,
            loop_start: None,
            loop_end: None,
        }),
        Some(crate::xrns::XrnsSample {
            data: drum_pcm,
            channels: 1,
            sample_rate: sr,
            base_note: 36.0,
            volume: 1.0,
            loop_start: None,
            loop_end: None,
        }),
    ];

    let mut timeline = Vec::with_capacity(total_rows);
    let mut view_rows = Vec::with_capacity(total_rows);
    for r in 0..total_rows {
        timeline.push(crate::xrns::XrnsLine {
            order_idx: r / 64,
            pattern_idx: r / 64,
            row_idx: r % 64,
            cells: vec![crate::xrns::XrnsCell::default(); num_ch],
        });
        view_rows.push(crate::tracker::TrackerRowView {
            order_idx: r / 64,
            pattern_idx: r / 64,
            row_idx: r % 64,
            cells: vec!["--- .. ..".to_string(); num_ch],
        });
    }

    for (row, midi_ch, note, vol) in raw_events {
        let Some(col) = active_chs.iter().position(|&c| c == midi_ch) else {
            continue;
        };
        if row >= total_rows || col >= num_ch {
            continue;
        }
        if note < 0 {
            if timeline[row].cells[col].note.is_none() {
                timeline[row].cells[col] = crate::xrns::XrnsCell {
                    note: Some(-1),
                    instrument: None,
                    volume: None,
                    fx: None,
                    display: "OFF .. ..".to_string(),
                };
                view_rows[row].cells[col] = "OFF .. ..".to_string();
            }
        } else {
            let inst = if midi_ch == 9 {
                2
            } else if note < 48 {
                1
            } else {
                0
            };
            let disp = format!(
                "{} {:02X} {:02X}",
                crate::xrns::format_xrns_note_str(note),
                inst,
                (vol * 127.0).round() as u8
            );
            timeline[row].cells[col] = crate::xrns::XrnsCell {
                note: Some(note),
                instrument: Some(inst),
                volume: Some(vol),
                fx: None,
                display: disp.clone(),
            };
            view_rows[row].cells[col] = disp;
        }
    }

    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("MIDI Song")
        .to_string();
    let lpb = 4usize;
    let duration_secs = (total_rows as f64) * (60.0 / (bpm as f64 * lpb as f64));

    let song = crate::xrns::XrnsSong {
        bpm,
        lpb,
        num_tracks: num_ch,
        samples,
        timeline,
        channel_muted: vec![false; num_ch],
        channel_solo: vec![false; num_ch],
        channel_volume: vec![1.0; num_ch],
        channel_pan: vec![0.0; num_ch],
        channel_override_instr: vec![None; num_ch],
        channel_targets: vec![crate::xrns::ChannelTarget::Sample; num_ch],
    };
    let info = crate::tracker::TrackerInfo {
        title,
        format: "MIDI -> XRNS (Redigerbar)".to_string(),
        num_channels: num_ch,
        num_instruments: 3,
        duration_secs,
        rows: view_rows,
    };

    Ok((song, info))
}
