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
    use mp3lame_encoder::{Bitrate, Builder, DualPcm, FlushNoGap, Id3Tag, Quality};

    let (left, right, use_song, total_bars) = render_rack_stereo_i16(params);
    if left.is_empty() {
        return Err("Inget ljud att exportera".to_string());
    }

    let title_str = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBorn-338 Track");
    let id3tag = Id3Tag {
        title: title_str.as_bytes(),
        artist: b"ReBorn-338",
        album: b"ReBorn-338",
        album_art: &[],
        year: b"2026",
        comment: b"Exported from ReBorn-338",
    };

    let mut builder = Builder::new().ok_or_else(|| "Kunde inte initiera LAME MP3-kodare".to_string())?;
    builder
        .set_num_channels(2)
        .map_err(|e| format!("MP3-kanalfel: {e:?}"))?;
    builder
        .set_sample_rate(EXPORT_SAMPLE_RATE)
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

    let input = DualPcm {
        left: &left,
        right: &right,
    };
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

    let secs = left.len() as f32 / EXPORT_SAMPLE_RATE as f32;
    let mode_label = if use_song { "låt" } else { "pattern" };
    Ok(format!(
        "Exporterade MP3 320 kbps ({mode_label}, {total_bars} takter, {secs:.1}s)"
    ))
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
