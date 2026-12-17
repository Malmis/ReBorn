use crate::audio::{AudioEngine, RackParams};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const EXPORT_SAMPLE_RATE: u32 = 44_100;

fn render_rack_stereo_i16(params: &RackParams) -> (Vec<i16>, Vec<i16>, bool, usize) {
    let mut render_params = params.clone();
    render_params.seq.playing = true;
    render_params.seq.recording = false;

    let use_song = !render_params.seq.song_bars.is_empty();
    let total_bars = if use_song {
        render_params.seq.song_bars.len()
    } else {
        4
    };
    render_params.seq.song_mode = use_song;

    if use_song {
        if let Some(init) = render_params.seq.song_initial_controls.clone() {
            render_params.apply_controls(&init);
        }
    }

    let mut engine = AudioEngine::new(EXPORT_SAMPLE_RATE as f32);
    let mut left: Vec<i16> = Vec::new();
    let mut right: Vec<i16> = Vec::new();
    let max_safety_samples = EXPORT_SAMPLE_RATE as usize * 600; // 10 min cap

    let mut current_bar = 0usize;
    while current_bar < total_bars && left.len() < max_safety_samples {
        let s = engine.process_offline_sample(&render_params, &mut current_bar);
        let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        left.push(pcm);
        right.push(pcm);
    }

    // Add a short 0.75s fade-out tail so delay trails finish cleanly
    let tail_frames = (EXPORT_SAMPLE_RATE as f32 * 0.75) as usize;
    let mut dummy_bar = current_bar;
    for i in 0..tail_frames {
        let fade = 1.0 - (i as f32 / tail_frames as f32);
        let s = engine.process_offline_sample(&render_params, &mut dummy_bar) * fade * fade;
        let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        left.push(pcm);
        right.push(pcm);
    }

    (left, right, use_song, total_bars)
}

/// Offline-renders the current recorded Song (if in Song mode or song exists)
/// or 4 bars of the current Pattern(s) into a standard 16-bit 44.1 kHz stereo WAV file.
pub fn export_wav(path: &Path, params: &RackParams) -> Result<String, String> {
    let (left, right, use_song, total_bars) = render_rack_stereo_i16(params);
    let mut interleaved = Vec::with_capacity(left.len() * 2);
    for (l, r) in left.iter().zip(right.iter()) {
        interleaved.push(*l);
        interleaved.push(*r);
    }

    write_wav_file(path, EXPORT_SAMPLE_RATE, 2, &interleaved)?;

    let secs = left.len() as f32 / EXPORT_SAMPLE_RATE as f32;
    let mode_label = if use_song { "låt" } else { "pattern" };
    Ok(format!(
        "Exporterade WAV ({mode_label}, {total_bars} takter, {secs:.1}s)"
    ))
}

/// Offline-renders the current recorded Song or 4 bars of the current Pattern(s)
/// into a high-quality 320 kbps 44.1 kHz stereo MP3 file via LAME.
pub fn export_mp3(path: &Path, params: &RackParams) -> Result<String, String> {
    let (left, right, use_song, total_bars) = render_rack_stereo_i16(params);
    if left.is_empty() {
        return Err("Inget ljud att exportera".to_string());
    }
    let title_str = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBorn-338 Track");
    encode_stereo_mp3(path, &left, &right, EXPORT_SAMPLE_RATE, title_str)?;

    let secs = left.len() as f32 / EXPORT_SAMPLE_RATE as f32;
    let mode_label = if use_song { "låt" } else { "pattern" };
    Ok(format!(
        "Exporterade MP3 320 kbps ({mode_label}, {total_bars} takter, {secs:.1}s)"
    ))
}

/// Offline-render any loaded tracker song in the `MODULES` tab (`.sid`, `.xm`, `.mod`,
/// `.s3m`, `.it`, `.mid`, or editable `.xrns` — including linked ReBorn modules & FX!)
/// to either 320 kbps stereo `.mp3` or 16-bit 44.1 kHz stereo `.wav`.
pub fn export_tracker_audio(
    path: &Path,
    is_mp3: bool,
    tracker: &crate::tracker::TrackerController,
    rack_params: &RackParams,
) -> Result<String, String> {
    let sr = EXPORT_SAMPLE_RATE;
    let max_samples = sr as usize * 600; // 10 min safety cap
    let mut left: Vec<i16> = Vec::new();
    let mut right: Vec<i16> = Vec::new();
    let source_label: String;

    if let Some(song) = &tracker.xrns_song {
        // Editable XRNS / MIDI / transcribed SID / converted XM-MOD (including linked ReBorn modules!)
        let mut player = crate::xrns::XrnsPlayer::new(song.clone(), sr as f32);
        let mut engine = AudioEngine::new(sr as f32);
        let vol = tracker.shared.volume();
        let master = rack_params.seq.master_volume;
        let samples_per_line =
            ((60.0 / (song.bpm.max(30.0) as f64 * song.lpb.max(1) as f64)) * sr as f64).max(64.0);
        let total_frames = ((song.timeline.len() as f64 * samples_per_line) as usize).min(max_samples);

        left.reserve(total_frames + sr as usize);
        right.reserve(total_frames + sr as usize);

        for _ in 0..total_frames {
            let (tl, tr, trigs) = player.next_stereo();
            engine.handle_tracker_triggers(trigs);
            let s = engine.process_linked_offline_sample(rack_params);
            let ol = (s + tl * vol * master).tanh();
            let or = (s + tr * vol * master).tanh();
            left.push((ol.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
            right.push((or.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        // Short 0.75s release tail
        engine.release_linked_synths();
        let tail = (sr as f32 * 0.75) as usize;
        for i in 0..tail {
            let fade = 1.0 - (i as f32 / tail as f32);
            let s = engine.process_linked_offline_sample(rack_params) * fade * fade;
            let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            left.push(pcm);
            right.push(pcm);
        }
        source_label = "Tracker/XRNS".to_string();
    } else if let Some(tune) = &tracker.loaded_sid_tune {
        // Commodore 64 .SID (PSID/RSID) offline render (120 s or stops on 4 s silence, with 2 s fade-out)
        let subsong = tracker
            .shared
            .sid_current_subsong
            .load(std::sync::atomic::Ordering::Relaxed);
        let mut player = crate::sid_player::SidPlayer::new(tune.clone(), sr);
        player.select_subsong(subsong);
        let target_secs = 120usize;
        let target_frames = sr as usize * target_secs;
        let mut mono_frame = Vec::with_capacity(2048);
        let mut heard_audio = false;
        let mut silent_samples = 0usize;

        left.reserve(target_frames);
        right.reserve(target_frames);

        while left.len() < target_frames {
            player.render_frame(&mut mono_frame);
            let mut frame_peak = 0.0_f32;
            for &s in &mono_frame {
                let v = (s * 0.92).tanh();
                frame_peak = frame_peak.max(v.abs());
                let pcm = (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                left.push(pcm);
                right.push(pcm);
            }
            if frame_peak > 0.005 {
                heard_audio = true;
                silent_samples = 0;
            } else if heard_audio {
                silent_samples += mono_frame.len();
                if silent_samples >= sr as usize * 4 {
                    break;
                }
            }
        }
        // Apply smooth 2.0s fade-out at the end
        let fade_len = (sr as usize * 2).min(left.len());
        let start = left.len().saturating_sub(fade_len);
        for i in 0..fade_len {
            let f = 1.0 - (i as f32 / fade_len as f32);
            let idx = start + i;
            left[idx] = (left[idx] as f32 * f) as i16;
            right[idx] = (right[idx] as f32 * f) as i16;
        }
        source_label = format!("C64 SID #{subsong}");
    } else if let Some(bytes) = &tracker.loaded_xmrs_bytes {
        // Classic tracker module (.xm / .mod / .s3m / .it / .dw) via xmrsplayer
        let module = xmrs::prelude::Module::load(bytes)
            .map_err(|e| format!("Kunde inte ladda modul för export: {e:?}"))?;
        let mut player = xmrsplayer::prelude::XmrsPlayer::new(&module, sr, 0);
        let vol = tracker.shared.volume();
        while left.len() < max_samples {
            match player.sample(false) {
                Some((l, r)) => {
                    let fl = ((l as f32 / 32768.0) * vol).tanh();
                    let fr = ((r as f32 / 32768.0) * vol).tanh();
                    left.push((fl.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
                    right.push((fr.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
                }
                None => break,
            }
        }
        source_label = tracker
            .info
            .as_ref()
            .map(|i| i.format.clone())
            .unwrap_or_else(|| "Tracker".to_string());
    } else {
        return Err("Ingen tracker-låt laddad i MODULES".to_string());
    }

    if left.is_empty() {
        return Err("Inget ljud genererades för export".to_string());
    }

    let title_str = tracker
        .info
        .as_ref()
        .map(|i| i.title.as_str())
        .unwrap_or("ReBorn-338 Tracker Export");

    let fmt_str = if is_mp3 {
        encode_stereo_mp3(path, &left, &right, sr, title_str)?;
        "MP3 320 kbps"
    } else {
        let mut interleaved = Vec::with_capacity(left.len() * 2);
        for (l, r) in left.iter().zip(right.iter()) {
            interleaved.push(*l);
            interleaved.push(*r);
        }
        write_wav_file(path, sr, 2, &interleaved)?;
        "WAV 16-bit"
    };

    let secs = left.len() as f32 / sr as f32;
    Ok(format!(
        "Exporterade {source_label} -> {fmt_str} ({secs:.1}s)"
    ))
}

fn encode_stereo_mp3(
    path: &Path,
    left: &[i16],
    right: &[i16],
    sample_rate: u32,
    title_str: &str,
) -> Result<(), String> {
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, Id3Tag, Quality};

    let id3tag = Id3Tag {
        title: title_str.as_bytes(),
        artist: b"ReBorn-338",
        album: b"ReBorn-338",
        album_art: &[],
        year: b"2026",
        comment: b"Exported from ReBorn-338",
    };

    let mut builder =
        Builder::new().ok_or_else(|| "Kunde inte initiera LAME MP3-kodare".to_string())?;
    builder
        .set_num_channels(2)
        .map_err(|e| format!("MP3-kanalfel: {e:?}"))?;
    builder
        .set_sample_rate(sample_rate)
        .map_err(|e| format!("MP3-samplingsfel: {e:?}"))?;
    builder
        .set_brate(Bitrate::Kbps320)
        .map_err(|e| format!("MP3-bitratefel: {e:?}"))?;
    builder
        .set_quality(Quality::Best)
        .map_err(|e| format!("MP3-kvalitetsfel: {e:?}"))?;
    builder
        .set_id3_tag(id3tag)
        .map_err(|e| format!("MP3 ID3-fel: {e:?}"))?;

    let mut encoder = builder
        .build()
        .map_err(|e| format!("Kunde inte starta MP3-kodare: {e:?}"))?;

    let input = DualPcm { left, right };
    let mut mp3_buf: Vec<u8> = Vec::with_capacity(
        mp3lame_encoder::max_required_buffer_size(left.len()) + 8192,
    );
    let encoded = encoder
        .encode(input, mp3_buf.spare_capacity_mut())
        .map_err(|e| format!("MP3-kodningsfel: {e:?}"))?;
    unsafe {
        mp3_buf.set_len(mp3_buf.len() + encoded);
    }
    mp3_buf.reserve(8192);
    let flushed = encoder
        .flush::<FlushNoGap>(mp3_buf.spare_capacity_mut())
        .map_err(|e| format!("MP3-flushfel: {e:?}"))?;
    unsafe {
        mp3_buf.set_len(mp3_buf.len() + flushed);
    }

    let mut file = File::create(path).map_err(|e| format!("Kunde inte skapa MP3-fil: {e}"))?;
    file.write_all(&mp3_buf)
        .map_err(|e| format!("Kunde inte skriva MP3-fil: {e}"))?;
    Ok(())
}

fn write_wav_file(
    path: &Path,
    sample_rate: u32,
    channels: u16,
    samples: &[i16],
) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("Kunde inte skapa WAV-fil: {e}"))?;
    let mut w = BufWriter::new(file);

    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * channels as u32 * (bits_per_sample / 8) as u32;
    let block_align = channels * (bits_per_sample / 8);
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;

    let write_err = |e: std::io::Error| format!("Fel vid skrivning av WAV: {e}");

    w.write_all(b"RIFF").map_err(write_err)?;
    w.write_all(&riff_size.to_le_bytes()).map_err(write_err)?;
    w.write_all(b"WAVE").map_err(write_err)?;

    // fmt chunk
    w.write_all(b"fmt ").map_err(write_err)?;
    w.write_all(&16u32.to_le_bytes()).map_err(write_err)?;
    w.write_all(&1u16.to_le_bytes()).map_err(write_err)?; // PCM
    w.write_all(&channels.to_le_bytes()).map_err(write_err)?;
    w.write_all(&sample_rate.to_le_bytes()).map_err(write_err)?;
    w.write_all(&byte_rate.to_le_bytes()).map_err(write_err)?;
    w.write_all(&block_align.to_le_bytes()).map_err(write_err)?;
    w.write_all(&bits_per_sample.to_le_bytes()).map_err(write_err)?;

    // data chunk
    w.write_all(b"data").map_err(write_err)?;
    w.write_all(&data_bytes.to_le_bytes()).map_err(write_err)?;
    for &s in samples {
        w.write_all(&s.to_le_bytes()).map_err(write_err)?;
    }

    w.flush().map_err(write_err)?;
    Ok(())
}
