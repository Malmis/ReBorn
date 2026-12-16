use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use xmrs::prelude::*;
use xmrsplayer::prelude::*;

const NOTE_STR: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];

#[derive(Clone, Debug)]
pub struct TrackerRowView {
    pub order_idx: usize,
    pub pattern_idx: usize,
    pub row_idx: usize,
    pub cells: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct TrackerInfo {
    pub title: String,
    pub format: String,
    pub num_channels: usize,
    pub num_instruments: usize,
    pub duration_secs: f64,
    pub rows: Vec<TrackerRowView>,
}

pub struct SharedTracker {
    pub buffer: Mutex<VecDeque<(f32, f32)>>,
    pub playing: AtomicBool,
    pub volume_bits: AtomicU32,
    pub current_timeline_idx: AtomicUsize,
    pub current_order: AtomicUsize,
    pub current_pattern: AtomicUsize,
    pub current_row: AtomicUsize,
    pub current_bpm: AtomicUsize,
    pub pos_ms: AtomicUsize,
    pub seek_entry: Mutex<Option<usize>>,
    pub xrns_commands: Mutex<Vec<crate::xrns::XrnsCommand>>,
}

impl SharedTracker {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            buffer: Mutex::new(VecDeque::with_capacity(4096)),
            playing: AtomicBool::new(false),
            volume_bits: AtomicU32::new(0.85_f32.to_bits()),
            current_timeline_idx: AtomicUsize::new(0),
            current_order: AtomicUsize::new(0),
            current_pattern: AtomicUsize::new(0),
            current_row: AtomicUsize::new(0),
            current_bpm: AtomicUsize::new(125),
            pos_ms: AtomicUsize::new(0),
            seek_entry: Mutex::new(None),
            xrns_commands: Mutex::new(Vec::new()),
        })
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, v: f32) {
        self.volume_bits.store(v.to_bits(), Ordering::Relaxed);
    }

    pub fn pop_sample(&self) -> (f32, f32) {
        if !self.playing.load(Ordering::Relaxed) {
            return (0.0, 0.0);
        }
        if let Ok(mut buf) = self.buffer.try_lock() {
            if let Some((l, r)) = buf.pop_front() {
                let vol = self.volume();
                return (l * vol, r * vol);
            }
        }
        (0.0, 0.0)
    }
}

pub struct TrackerController {
    pub shared: Arc<SharedTracker>,
    pub info: Option<TrackerInfo>,
    pub xrns_channel_muted: Vec<bool>,
    pub xrns_channel_custom: Vec<Option<String>>,
    stop_signal: Option<Arc<AtomicBool>>,
    worker: Option<JoinHandle<()>>,
}

impl TrackerController {
    pub fn new(shared: Arc<SharedTracker>) -> Self {
        Self {
            shared,
            info: None,
            xrns_channel_muted: Vec::new(),
            xrns_channel_custom: Vec::new(),
            stop_signal: None,
            worker: None,
        }
    }

    pub fn is_xrns(&self) -> bool {
        self.info
            .as_ref()
            .map(|i| i.format.contains("XRNS"))
            .unwrap_or(false)
    }

    pub fn stop_worker(&mut self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        if let Some(sig) = self.stop_signal.take() {
            sig.store(true, Ordering::Relaxed);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        if let Ok(mut buf) = self.shared.buffer.lock() {
            buf.clear();
        }
    }

    pub fn load_file(&mut self, path: &Path, sample_rate: u32) -> Result<String, String> {
        let is_xrns = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("xrns"))
            .unwrap_or(false);

        if is_xrns {
            return self.load_xrns_file(path, sample_rate);
        }

        let bytes = fs::read(path).map_err(|e| format!("Kunde inte läsa modulfilen: {e}"))?;
        let module = Module::load(&bytes)
            .map_err(|e| format!("Kunde inte tolka tracker-fil (.xm/.mod/.s3m/.it/.xrns): {e:?}"))?;

        self.stop_worker();

        let title = if module.name.trim().is_empty() {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Tracker Module")
                .to_string()
        } else {
            module.name.trim().to_string()
        };

        let format = module
            .origin
            .map(|f| format!("{f:?}"))
            .unwrap_or_else(|| "MOD/XM".to_string());
        let num_channels = module.get_num_channels().max(1);
        let num_instruments = module.instrument.len();

        // Extract rows for the live scrolling Tracker UI
        let rows = extract_tracker_rows(&module, num_channels);

        // Estimate duration via a temporary player instance
        let duration_secs = {
            let tmp = XmrsPlayer::new(&module, sample_rate, 0);
            tmp.duration_seconds()
        };

        self.info = Some(TrackerInfo {
            title: title.clone(),
            format: format.clone(),
            num_channels,
            num_instruments,
            duration_secs,
            rows,
        });

        self.shared.current_timeline_idx.store(0, Ordering::Relaxed);
        self.shared.current_order.store(0, Ordering::Relaxed);
        self.shared.current_pattern.store(0, Ordering::Relaxed);
        self.shared.current_row.store(0, Ordering::Relaxed);
        self.shared
            .current_bpm
            .store(module.default_bpm, Ordering::Relaxed);
        self.shared.pos_ms.store(0, Ordering::Relaxed);

        let stop_sig = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_sig.clone();
        let shared_clone = self.shared.clone();

        let handle = thread::spawn(move || {
            let mut player = XmrsPlayer::new(&module, sample_rate, 0);
            let target_buf_frames = 2048usize;

            while !stop_clone.load(Ordering::Relaxed) {
                // Handle seek requests
                if let Ok(mut seek) = shared_clone.seek_entry.try_lock() {
                    if let Some(entry_idx) = seek.take() {
                        player.goto_entry(entry_idx);
                        if let Ok(mut buf) = shared_clone.buffer.lock() {
                            buf.clear();
                        }
                    }
                }

                if !shared_clone.playing.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(12));
                    continue;
                }

                let need = {
                    let buf = shared_clone.buffer.lock().unwrap();
                    target_buf_frames.saturating_sub(buf.len())
                };

                if need >= 128 {
                    let mut chunk = Vec::with_capacity(need);
                    for _ in 0..need {
                        match player.sample(true) {
                            Some((l, r)) => {
                                chunk.push((l as f32 / 32768.0, r as f32 / 32768.0));
                            }
                            None => {
                                // Loop back to start seamlessly
                                player.goto_entry(0);
                                chunk.push((0.0, 0.0));
                            }
                        }
                    }

                    shared_clone
                        .current_timeline_idx
                        .store(player.timeline_index(), Ordering::Relaxed);
                    shared_clone
                        .current_order
                        .store(player.get_current_table_index(), Ordering::Relaxed);
                    shared_clone
                        .current_pattern
                        .store(player.playing_pattern(), Ordering::Relaxed);
                    shared_clone
                        .current_row
                        .store(player.playing_row(), Ordering::Relaxed);
                    shared_clone
                        .current_bpm
                        .store(player.get_bpm(), Ordering::Relaxed);
                    shared_clone.pos_ms.store(
                        (player.position_seconds() * 1000.0) as usize,
                        Ordering::Relaxed,
                    );

                    if let Ok(mut buf) = shared_clone.buffer.lock() {
                        buf.extend(chunk);
                    }
                } else {
                    thread::sleep(Duration::from_millis(4));
                }
            }
        });

        self.stop_signal = Some(stop_sig);
        self.worker = Some(handle);
        self.shared.playing.store(true, Ordering::Relaxed);

        Ok(format!(
            "Öppnade {format} \"{title}\" ({num_channels} kanaler, {num_instruments} instrument)"
        ))
    }

    fn load_xrns_file(&mut self, path: &Path, sample_rate: u32) -> Result<String, String> {
        let (song, info) = crate::xrns::load_xrns(path)?;
        self.stop_worker();

        let title = info.title.clone();
        let num_ch = info.num_channels;
        let num_inst = info.num_instruments;
        let bpm = song.bpm.round() as usize;

        self.info = Some(info);
        self.xrns_channel_muted = vec![false; num_ch];
        self.xrns_channel_custom = vec![None; num_ch];
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.clear();
        }
        self.shared.current_timeline_idx.store(0, Ordering::Relaxed);
        self.shared.current_order.store(0, Ordering::Relaxed);
        self.shared.current_pattern.store(0, Ordering::Relaxed);
        self.shared.current_row.store(0, Ordering::Relaxed);
        self.shared.current_bpm.store(bpm, Ordering::Relaxed);
        self.shared.pos_ms.store(0, Ordering::Relaxed);

        let stop_sig = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_sig.clone();
        let shared_clone = self.shared.clone();

        let handle = thread::spawn(move || {
            let mut player = crate::xrns::XrnsPlayer::new(song, sample_rate as f32);
            let target_buf_frames = 2048usize;

            while !stop_clone.load(Ordering::Relaxed) {
                if let Ok(mut cmds) = shared_clone.xrns_commands.try_lock() {
                    for cmd in cmds.drain(..) {
                        player.apply_command(cmd);
                    }
                }
                if let Ok(mut seek) = shared_clone.seek_entry.try_lock() {
                    if let Some(entry_idx) = seek.take() {
                        player.goto_entry(entry_idx);
                        if let Ok(mut buf) = shared_clone.buffer.lock() {
                            buf.clear();
                        }
                    }
                }

                if !shared_clone.playing.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(12));
                    continue;
                }

                let need = {
                    let buf = shared_clone.buffer.lock().unwrap();
                    target_buf_frames.saturating_sub(buf.len())
                };

                if need >= 128 {
                    let mut chunk = Vec::with_capacity(need);
                    for _ in 0..need {
                        chunk.push(player.next_stereo());
                    }

                    shared_clone
                        .current_timeline_idx
                        .store(player.timeline_index(), Ordering::Relaxed);
                    shared_clone
                        .current_order
                        .store(player.current_order(), Ordering::Relaxed);
                    shared_clone
                        .current_pattern
                        .store(player.current_pattern(), Ordering::Relaxed);
                    shared_clone
                        .current_row
                        .store(player.current_row(), Ordering::Relaxed);
                    shared_clone
                        .current_bpm
                        .store(player.bpm(), Ordering::Relaxed);
                    shared_clone.pos_ms.store(
                        (player.position_seconds() * 1000.0) as usize,
                        Ordering::Relaxed,
                    );

                    if let Ok(mut buf) = shared_clone.buffer.lock() {
                        buf.extend(chunk);
                    }
                } else {
                    thread::sleep(Duration::from_millis(4));
                }
            }
        });

        self.stop_signal = Some(stop_sig);
        self.worker = Some(handle);
        self.shared.playing.store(true, Ordering::Relaxed);

        Ok(format!(
            "Öppnade Renoise XRNS \"{title}\" ({num_ch} spår, {num_inst} instrument)"
        ))
    }

    pub fn set_playing(&mut self, play: bool) {
        self.shared.playing.store(play, Ordering::Relaxed);
        if !play {
            if let Ok(mut buf) = self.shared.buffer.lock() {
                buf.clear();
            }
        }
    }

    pub fn restart(&mut self) {
        if let Ok(mut seek) = self.shared.seek_entry.lock() {
            *seek = Some(0);
        }
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    pub fn seek_to_timeline_row(&mut self, entry_idx: usize) {
        if let Ok(mut seek) = self.shared.seek_entry.lock() {
            *seek = Some(entry_idx);
        }
    }

    /// Left-click on an XRNS cell: adds C-4 (with `instr`) if empty, or steps pitch +1 semitone
    pub fn xrns_add_or_step_cell(&mut self, timeline_idx: usize, ch: usize, instr: usize) {
        let Some(info) = self.info.as_mut() else {
            return;
        };
        let Some(row) = info.rows.get_mut(timeline_idx) else {
            return;
        };
        let Some(cell_str) = row.cells.get_mut(ch) else {
            return;
        };

        let existing_note = cell_str
            .split_whitespace()
            .next()
            .and_then(crate::xrns::parse_xrns_note_public)
            .filter(|&n| n >= 0);

        let new_note = match existing_note {
            Some(n) => (n + 1) % 96,
            None => 48, // C-4
        };
        *cell_str = format!(
            "{} {:02X} 7F",
            crate::xrns::format_xrns_note_str(new_note),
            instr
        );

        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetCell {
                timeline_idx,
                ch,
                note: Some(new_note),
                instrument: Some(instr),
            });
        }
    }

    /// Right-click on an XRNS cell: removes note from that cell
    pub fn xrns_delete_cell(&mut self, timeline_idx: usize, ch: usize) {
        let Some(info) = self.info.as_mut() else {
            return;
        };
        if let Some(row) = info.rows.get_mut(timeline_idx) {
            if let Some(cell_str) = row.cells.get_mut(ch) {
                *cell_str = "--- .. ..".to_string();
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetCell {
                timeline_idx,
                ch,
                note: None,
                instrument: None,
            });
        }
    }

    pub fn xrns_clear_channel(&mut self, ch: usize) {
        if let Some(info) = self.info.as_mut() {
            for row in &mut info.rows {
                if let Some(cell_str) = row.cells.get_mut(ch) {
                    *cell_str = "--- .. ..".to_string();
                }
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::ClearChannel { ch });
        }
    }

    pub fn xrns_toggle_mute(&mut self, ch: usize) {
        if let Some(m) = self.xrns_channel_muted.get_mut(ch) {
            *m = !*m;
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::ToggleMute { ch });
        }
    }

    pub fn xrns_set_channel_sample(&mut self, ch: usize, path: &Path) -> Result<String, String> {
        let (name, sample) = crate::xrns::load_custom_xrns_sample(path)?;
        if ch < self.xrns_channel_custom.len() {
            self.xrns_channel_custom[ch] = Some(name.clone());
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetChannelSample { ch, sample });
        }
        Ok(format!("Bytte ljud på CH{:02} till \"{name}\"", ch + 1))
    }

    pub fn xrns_remove_channel_sample(&mut self, ch: usize) {
        if ch < self.xrns_channel_custom.len() {
            self.xrns_channel_custom[ch] = None;
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::RemoveChannelSample { ch });
        }
    }
}

impl Drop for TrackerController {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn format_pitch(p: Pitch) -> String {
    let v = p as u8;
    let note = NOTE_STR[(v % 12) as usize];
    let oct = v / 12;
    format!("{note}{oct}")
}

fn format_cell(cell: &Cell, instr: usize) -> String {
    let instr_s = if instr > 0 {
        format!("{instr:02X}")
    } else {
        "--".to_string()
    };
    match cell.event {
        CellEvent::None => "--- --".to_string(),
        CellEvent::NoteOn { pitch, .. } => format!("{} {instr_s}", format_pitch(pitch)),
        CellEvent::NoteOnGhost { pitch, .. } => format!("{} ..", format_pitch(pitch)),
        CellEvent::InstrReset => format!("--- {instr_s}"),
        CellEvent::NoteOff { .. } => "=== --".to_string(),
        CellEvent::NoteCut => "^^^ --".to_string(),
        CellEvent::NoteFade => "~~~ --".to_string(),
    }
}

fn extract_tracker_rows(module: &Module, num_channels: usize) -> Vec<TrackerRowView> {
    let mut rows = Vec::new();
    let max_ch = num_channels.min(16); // Display up to 16 channels cleanly in grid

    for entry in module.timeline_map.entries.iter().filter(|e| e.song == 0) {
        let mut cells = vec!["--- --".to_string(); max_ch];
        for ch in 0..max_ch {
            if let Some((_, clip)) = module.clips.active_at(0, ch as u8, entry.tick) {
                if let Some(Track::Notes {
                    rows: track_rows,
                    instrument,
                    ..
                }) = module.tracks.get(clip.track as usize)
                {
                    let rel = entry.row_idx.saturating_sub(clip.source_start_row) as usize;
                    if let Some(cell) = track_rows.get(rel) {
                        cells[ch] = format_cell(cell, *instrument + 1);
                    }
                }
            }
        }
        rows.push(TrackerRowView {
            order_idx: entry.order_idx as usize,
            pattern_idx: entry.pattern_idx as usize,
            row_idx: entry.row_idx as usize,
            cells,
        });
    }
    rows
}
