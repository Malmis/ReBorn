use crate::audio::{AudioEngine, RackParams};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

const EXPORT_SAMPLE_RATE: u32 = 44_100;

/// Offline-renders the current recorded Song (if in Song mode or song exists)
/// or 4 bars of the current Pattern(s) into a standard 16-bit 44.1 kHz stereo WAV file.
pub fn export_wav(path: &Path, params: &RackParams) -> Result<String, String> {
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
    let mut samples_i16: Vec<i16> = Vec::new();
    let max_safety_samples = EXPORT_SAMPLE_RATE as usize * 600; // 10 min cap

    let mut current_bar = 0usize;
    while current_bar < total_bars && samples_i16.len() / 2 < max_safety_samples {
        let s = engine.process_offline_sample(&render_params, &mut current_bar);
        let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        // Stereo interleaved (L, R)
        samples_i16.push(pcm);
        samples_i16.push(pcm);
    }

    // Add a short 0.75s fade-out tail so delay trails finish cleanly
    let tail_frames = (EXPORT_SAMPLE_RATE as f32 * 0.75) as usize;
    render_params.seq.master_volume *= 1.0;
    let mut dummy_bar = current_bar;
    for i in 0..tail_frames {
        let fade = 1.0 - (i as f32 / tail_frames as f32);
        let s = engine.process_offline_sample(&render_params, &mut dummy_bar) * fade * fade;
        let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        samples_i16.push(pcm);
        samples_i16.push(pcm);
    }

    write_wav_file(path, EXPORT_SAMPLE_RATE, 2, &samples_i16)?;

    let secs = (samples_i16.len() / 2) as f32 / EXPORT_SAMPLE_RATE as f32;
    let mode_label = if use_song { "låt" } else { "pattern" };
    Ok(format!(
        "Exporterade WAV ({mode_label}, {total_bars} takter, {secs:.1}s)"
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
