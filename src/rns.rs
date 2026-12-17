use crate::tracker::{TrackerInfo, TrackerRowView};
use crate::xrns::{
    format_xrns_cell_display, ChannelTarget, XrnsCell, XrnsLine, XrnsSample, XrnsSong,
};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::path::Path;

const CHUNK_START: &[u8] = b">>> Chunk Start <<<\0";
const CHUNK_END: &[u8] = b">>>  Chunk End  <<<\0";

fn find_bytes(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || start + needle.len() > haystack.len() {
        return None;
    }
    haystack[start..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| start + p)
}

fn read_cstr(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    slice[..end]
        .iter()
        .map(|&b| if b >= 0x20 && b < 0x7F { b as char } else { ' ' })
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_chunks(bytes: &[u8]) -> HashMap<String, &[u8]> {
    let mut map = HashMap::new();
    let mut pos = 0usize;
    while let Some(s) = find_bytes(bytes, CHUNK_START, pos) {
        let name_start = s + CHUNK_START.len();
        if name_start + 20 > bytes.len() {
            break;
        }
        let name = read_cstr(&bytes[name_start..name_start + 20]);
        let data_start = name_start + 20;
        let data_end = find_bytes(bytes, CHUNK_END, data_start).unwrap_or(bytes.len());
        map.insert(name, &bytes[data_start..data_end]);
        pos = (data_end + CHUNK_END.len()).min(bytes.len());
    }
    map
}

fn build_vsti_fallback_sample(variant: usize) -> XrnsSample {
    let sr = 44_100.0_f32;
    let c4 = 261.6256_f32;
    // Punchy 0.45s decaying FM7-style bass/synth tone (instead of an endless flat drone)
    let len = (sr * 0.45) as usize;
    let mut data = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr;
        let env = (-t * if variant % 2 == 0 { 6.5 } else { 3.2 }).exp();
        let mod_env = (-t * 14.0).exp();
        let s = if variant % 2 == 0 {
            // Punchy FM7 bass pluck
            let mod_sig = (TAU * c4 * 2.0 * t).sin() * (0.4 + 2.6 * mod_env);
            (TAU * c4 * t + mod_sig).sin() * 0.85 * env
        } else {
            // Bright FM7 synth lead/pad
            let mod_sig = (TAU * c4 * 3.0 * t).sin() * (0.3 + 1.8 * mod_env);
            (TAU * c4 * t + mod_sig).sin() * 0.78 * env
        };
        data.push(s);
    }
    XrnsSample {
        data,
        channels: 1,
        sample_rate: sr,
        base_note: 48.0, // C-4
        volume: 0.24,
        loop_start: None,
        loop_end: None,
    }
}

/// Load a classic Renoise 1.x binary `.rns` song file (e.g. `RNS012`) into a live-editable
/// `XrnsSong` + `TrackerInfo` for full playback, editing, ReBorn linking, and MP3/WAV export!
pub fn load_rns(path: &Path) -> Result<(XrnsSong, TrackerInfo), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Kunde inte läsa .rns-filen: {e}"))?;
    if bytes.len() < 64 || &bytes[0..3] != b"RNS" {
        return Err("Inte en giltig Renoise 1.x .rns-fil (saknar RNS-header)".to_string());
    }

    let chunks = parse_chunks(&bytes);

    // 1. Header V00: Song name & author
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Renoise Song")
        .to_string();
    let title = chunks
        .iter()
        .find(|(k, _)| k.starts_with("Header"))
        .map(|(_, d)| {
            if d.len() >= 20 {
                let t = read_cstr(&d[0..20]);
                if !t.is_empty() {
                    return t;
                }
            }
            fallback_title.clone()
        })
        .unwrap_or(fallback_title);

    // 2. Player V01: sample_rate (+4), BPM (+12), speed (+16)
    let (song_sr, bpm, lpb) = chunks
        .iter()
        .find(|(k, _)| k.starts_with("Player"))
        .map(|(_, d)| {
            let sr = if d.len() >= 8 {
                let v = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
                if (8000..=192_000).contains(&v) { v as f32 } else { 44_100.0 }
            } else {
                44_100.0
            };
            let bpm = if d.len() >= 16 {
                let v = u32::from_le_bytes([d[12], d[13], d[14], d[15]]);
                if (30..=300).contains(&v) { v as f32 } else { 125.0 }
            } else {
                125.0
            };
            let speed = if d.len() >= 20 {
                u32::from_le_bytes([d[16], d[17], d[18], d[19]])
            } else {
                6
            };
            // Classic Renoise ticks-per-line (speed 6 = 4 LPB, speed 3 = 8 LPB)
            let lpb = match speed {
                1..=2 => 12,
                3 => 8,
                4 => 6,
                5..=7 => 4,
                8..=12 => 2,
                _ => 4,
            };
            (sr, bpm, lpb)
        })
        .unwrap_or((44_100.0, 125.0, 4));

    // 3. Sequencer V00: pattern order list
    let order_list: Vec<usize> = chunks
        .iter()
        .find(|(k, _)| k.starts_with("Sequencer"))
        .map(|(_, d)| {
            if d.len() >= 3 {
                let seq_len = (d[0] as usize).min(d.len().saturating_sub(2));
                d[2..2 + seq_len].iter().map(|&p| p as usize).collect()
            } else {
                vec![0]
            }
        })
        .unwrap_or_else(|| vec![0]);

    // 4. PatternEditor V01: tracks, patterns, note & FX columns
    let pat_data = chunks
        .iter()
        .find(|(k, _)| k.starts_with("PatternEditor"))
        .map(|(_, d)| *d)
        .ok_or_else(|| "Saknar PatternEditor-chunk i .rns-filen".to_string())?;

    if pat_data.len() < 16 {
        return Err("Skadad PatternEditor-chunk i .rns-filen".to_string());
    }
    let num_tracks = u32::from_le_bytes([pat_data[0], pat_data[1], pat_data[2], pat_data[3]]) as usize;
    let num_extra = u32::from_le_bytes([pat_data[4], pat_data[5], pat_data[6], pat_data[7]]) as usize;
    let num_patterns = u32::from_le_bytes([pat_data[8], pat_data[9], pat_data[10], pat_data[11]]) as usize;

    let mut p = 12 + num_tracks * 50;
    if p + num_patterns * 2 + num_tracks + (num_tracks + num_extra) + num_tracks * 2 > pat_data.len() {
        return Err("Ofullständig PatternEditor-header i .rns-filen".to_string());
    }

    let mut lines_per_pat = Vec::with_capacity(num_patterns);
    for _ in 0..num_patterns {
        let l = u16::from_le_bytes([pat_data[p], pat_data[p + 1]]) as usize;
        lines_per_pat.push(l.max(1));
        p += 2;
    }
    let note_cols: Vec<usize> = pat_data[p..p + num_tracks]
        .iter()
        .map(|&v| (v as usize).max(1))
        .collect();
    p += num_tracks;
    let fx_cols: Vec<usize> = pat_data[p..p + num_tracks + num_extra]
        .iter()
        .map(|&v| (v as usize).max(1))
        .collect();
    p += num_tracks + num_extra;
    // Skip volume/pan/delay visibility flags (2 bytes per track)
    p += num_tracks * 2;

    let vis_tracks = num_tracks.clamp(1, 16);
    let mut parsed_patterns: Vec<Vec<Vec<XrnsCell>>> = Vec::with_capacity(num_patterns);

    for pat_idx in 0..num_patterns {
        let lines = lines_per_pat[pat_idx];
        let mut grid = vec![vec![XrnsCell::default(); vis_tracks]; lines];

        for t in 0..num_tracks {
            let n_cols = note_cols[t];
            for nc in 0..n_cols {
                for row in 0..lines {
                    if p + 4 > pat_data.len() {
                        break;
                    }
                    let note_b = pat_data[p];
                    let inst_b = pat_data[p + 1];
                    let vol_b = pat_data[p + 2];
                    p += 4;

                    if t < vis_tracks && (nc == 0 || grid[row][t].note.is_none()) {
                        let note_opt = if note_b < 120 {
                            Some(note_b as i32)
                        } else if note_b == 120 {
                            Some(-1) // OFF
                        } else {
                            None
                        };
                        let inst_opt = if inst_b < 0xFF && note_b < 120 {
                            Some(inst_b as usize)
                        } else {
                            None
                        };
                        let vol_opt = if vol_b <= 0x80 {
                            Some((vol_b as f32 / 128.0).clamp(0.0, 1.0))
                        } else {
                            None
                        };
                        if note_opt.is_some() || vol_opt.is_some() {
                            grid[row][t].note = note_opt;
                            grid[row][t].instrument = inst_opt;
                            grid[row][t].volume = vol_opt.or(if note_opt.map(|n| n >= 0).unwrap_or(false) {
                                Some(0.95)
                            } else {
                                None
                            });
                        }
                    }
                }
            }
            let f_cols = fx_cols[t];
            for fc in 0..f_cols {
                for row in 0..lines {
                    if p + 2 > pat_data.len() {
                        break;
                    }
                    let cmd = pat_data[p];
                    let param = pat_data[p + 1];
                    p += 2;
                    // Only map standard ProTracker/Renoise numeric FX commands (0x00..0x0F), avoiding accidental volume drops
                    if t < vis_tracks && fc == 0 && cmd <= 0x0F && (cmd != 0 || param != 0) && cmd != 0x0C {
                        grid[row][t].fx = Some((cmd, param));
                    }
                }
            }
        }
        // Skip master/send track FX columns
        for m in 0..num_extra {
            p += lines * 2 * fx_cols[num_tracks + m];
        }
        for row in 0..lines {
            for t in 0..vis_tracks {
                let c = &mut grid[row][t];
                c.display = format_xrns_cell_display(c.note, c.instrument, c.fx);
            }
        }
        parsed_patterns.push(grid);
    }

    // 5. Instruments V02 + SampleData V00
    let sample_blob = chunks
        .iter()
        .find(|(k, _)| k.starts_with("SampleData"))
        .map(|(_, d)| *d)
        .unwrap_or(&[]);
    let mut smp_cursor = 0usize;
    let mut samples: Vec<Option<XrnsSample>> = Vec::new();
    let mut vsti_count = 0usize;

    if let Some((_, inst_data)) = chunks.iter().find(|(k, _)| k.starts_with("Instruments")) {
        let mut ip = 0usize;
        let mut inst_idx = 0usize;
        while ip + 160 <= inst_data.len() && inst_idx < 128 {
            let num_smp = inst_data[ip + 0x90] as usize;
            let mut has_vsti = false;
            ip += 160;

            let mut first_sample: Option<XrnsSample> = None;

            if num_smp > 0 && num_smp <= 32 {
                for s_idx in 0..num_smp {
                    if ip + 305 > inst_data.len() {
                        ip = inst_data.len();
                        break;
                    }
                    let sh = &inst_data[ip..ip + 305];
                    ip += 305;

                    let vol = f32::from_le_bytes([sh[0x114], sh[0x115], sh[0x116], sh[0x117]])
                        .clamp(0.05, 1.5);
                    let frames =
                        u32::from_le_bytes([sh[0x118], sh[0x119], sh[0x11A], sh[0x11B]]) as usize;
                    let channels = (sh[0x11C] as usize).clamp(1, 2);
                    let base_note = sh[0x11E] as f32;
                    let bits = if sh[0x120] == 8 { 8usize } else { 16usize };
                    let bytes_per_val = bits / 8;
                    let byte_len = frames.saturating_mul(channels).saturating_mul(bytes_per_val);

                    if byte_len > 0 && smp_cursor + byte_len <= sample_blob.len() {
                        let raw = &sample_blob[smp_cursor..smp_cursor + byte_len];
                        smp_cursor += byte_len;

                        if s_idx == 0 {
                            let mut planar = Vec::with_capacity(frames * channels);
                            if bits == 16 {
                                for c in raw.chunks_exact(2) {
                                    let v = i16::from_le_bytes([c[0], c[1]]);
                                    planar.push(v as f32 / 32768.0);
                                }
                            } else {
                                for &b in raw {
                                    planar.push((b as i8) as f32 / 128.0);
                                }
                            }
                            // Renoise 1.x stores stereo SampleData in PLANAR layout:
                            // L[0..frames] followed by R[0..frames]. Interleave for XrnsPlayer!
                            let mut pcm = if channels == 2 && planar.len() >= frames * 2 {
                                let mut inter = Vec::with_capacity(frames * 2);
                                for i in 0..frames {
                                    inter.push(planar[i]);
                                    inter.push(planar[frames + i]);
                                }
                                inter
                            } else {
                                planar
                            };
                            // Active-RMS loudness leveling + soft limiter:
                            // Classic Renoise 1.x songs often rely on per-track Compressor/Limiter DSPs
                            // to pump quiet kicks/basses (e.g. rms 0.01-0.03) up to match 0 dB hi-hats (rms 0.19).
                            let full_peak = pcm.iter().fold(0.0_f32, |m, &x| m.max(x.abs()));
                            if full_peak > 0.001 {
                                let thresh = full_peak * 0.05;
                                let mut sum_sq = 0.0_f64;
                                let mut active_cnt = 0usize;
                                for &x in &pcm {
                                    if x.abs() >= thresh {
                                        sum_sq += (x as f64) * (x as f64);
                                        active_cnt += 1;
                                    }
                                }
                                let active_rms = if active_cnt > 0 {
                                    (sum_sq / active_cnt as f64).sqrt() as f32
                                } else {
                                    full_peak * 0.5
                                };
                                if active_rms > 0.0005 {
                                    let target_rms = 0.34_f32;
                                    let gain = (target_rms / active_rms).clamp(0.55, 16.0);
                                    for x in &mut pcm {
                                        *x = (*x * gain).tanh() * 0.95;
                                    }
                                }
                            }
                            first_sample = Some(XrnsSample {
                                data: pcm,
                                channels,
                                sample_rate: song_sr,
                                base_note: if base_note > 0.0 { base_note } else { 48.0 },
                                volume: vol.clamp(0.1, 1.0),
                                loop_start: None,
                                loop_end: None,
                            });
                        }
                    }
                }
            } else {
                // Check for embedded VSTi block (`01 "Vsti01\0" <u32 size>`)
                // Scan a tiny window (up to 8 bytes) in case of minor version padding
                for pad in 0..=8usize {
                    if ip + pad + 12 <= inst_data.len()
                        && inst_data[ip + pad] == 0x01
                        && &inst_data[ip + pad + 1..ip + pad + 5] == b"Vsti"
                    {
                        let sz_off = ip + pad + 8;
                        let vsti_len = u32::from_le_bytes([
                            inst_data[sz_off],
                            inst_data[sz_off + 1],
                            inst_data[sz_off + 2],
                            inst_data[sz_off + 3],
                        ]) as usize;
                        ip = (sz_off + 4).saturating_add(vsti_len);
                        has_vsti = true;
                        break;
                    }
                }
            }

            if let Some(smp) = first_sample {
                samples.push(Some(smp));
            } else if has_vsti {
                samples.push(Some(build_vsti_fallback_sample(vsti_count)));
                vsti_count += 1;
            } else {
                samples.push(None);
            }
            inst_idx += 1;
        }
    }

    // Ensure at least one fallback sample if none were parsed
    if samples.is_empty() {
        samples.push(Some(build_vsti_fallback_sample(0)));
    }

    // 6. Parse TrackDsp V02 (`TrackVolPan\0`) for real per-track mixer Volume, Pan & Mute
    let mut channel_muted = vec![false; vis_tracks];
    let mut channel_volume = vec![1.0_f32; vis_tracks];
    let mut channel_pan = vec![0.0_f32; vis_tracks];
    if let Some((_, dsp_data)) = chunks.iter().find(|(k, _)| k.starts_with("TrackDsp")) {
        let marker = b"TrackVolPan\0";
        let mut scan = 0usize;
        let mut t_idx = 0usize;
        while t_idx < vis_tracks {
            let Some(pos) = find_bytes(dsp_data, marker, scan) else {
                break;
            };
            let val_off = pos + marker.len() + 4; // skip u32 chunk length
            if val_off + 8 <= dsp_data.len() {
                let pan_01 = f32::from_le_bytes([
                    dsp_data[val_off],
                    dsp_data[val_off + 1],
                    dsp_data[val_off + 2],
                    dsp_data[val_off + 3],
                ]);
                let vol_f = f32::from_le_bytes([
                    dsp_data[val_off + 4],
                    dsp_data[val_off + 5],
                    dsp_data[val_off + 6],
                    dsp_data[val_off + 7],
                ]);
                if pan_01.is_finite() {
                    channel_pan[t_idx] = ((pan_01 - 0.5) * 2.0).clamp(-1.0, 1.0);
                }
                if vol_f.is_finite() {
                    channel_volume[t_idx] = vol_f.clamp(0.0, 2.0);
                }
                if val_off + 36 < dsp_data.len() {
                    channel_muted[t_idx] = dsp_data[val_off + 36] != 0;
                }
            }
            scan = pos + marker.len();
            t_idx += 1;
        }
    }

    // 7. Build timeline from sequence order
    let mut timeline = Vec::new();
    let mut view_rows = Vec::new();
    for (ord_idx, &pat_idx) in order_list.iter().enumerate() {
        if let Some(grid) = parsed_patterns.get(pat_idx) {
            for (row_idx, row_cells) in grid.iter().enumerate() {
                timeline.push(XrnsLine {
                    order_idx: ord_idx,
                    pattern_idx: pat_idx,
                    row_idx,
                    cells: row_cells.clone(),
                });
                view_rows.push(TrackerRowView {
                    order_idx: ord_idx,
                    pattern_idx: pat_idx,
                    row_idx,
                    cells: row_cells.iter().map(|c| c.display.clone()).collect(),
                });
            }
        }
    }

    if timeline.is_empty() {
        return Err("Renoise .rns-filen innehöll inga mönsterrader".to_string());
    }

    let num_instruments = samples.iter().filter(|s| s.is_some()).count().max(1);
    let duration_secs = (timeline.len() as f64) * (60.0 / (bpm as f64 * lpb as f64));
    let song = XrnsSong {
        bpm,
        lpb,
        num_tracks: vis_tracks,
        samples,
        timeline,
        channel_muted,
        channel_solo: vec![false; vis_tracks],
        channel_volume,
        channel_pan,
        channel_override_instr: vec![None; vis_tracks],
        channel_targets: vec![ChannelTarget::Sample; vis_tracks],
    };
    let info = TrackerInfo {
        title,
        format: "Renoise 1.x (.rns)".to_string(),
        num_channels: vis_tracks,
        num_instruments,
        duration_secs,
        rows: view_rows,
    };
    Ok((song, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_project_nu_rns() {
        let p = Path::new(r"d:\musik\kompisar\linus\renoise\Project NU.rns");
        if !p.exists() {
            return;
        }
        let (song, info) = load_rns(p).expect("Should parse Project NU.rns");
        assert_eq!(info.title, "Project NU");
        assert_eq!(song.bpm, 140.0);
        assert_eq!(song.num_tracks, 12);
        assert_eq!(song.timeline.len(), 9 * 64);
        assert!(info.num_instruments >= 9);
    }
}
