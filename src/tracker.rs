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
    #[allow(dead_code)]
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

pub type TrackerFrame = (f32, f32, [Option<crate::xrns::ModuleTrigger>; 4]);

pub struct SharedTracker {
    pub buffer: Mutex<VecDeque<TrackerFrame>>,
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
    pub sid_subsong_req: Mutex<Option<usize>>,
    pub sid_current_subsong: AtomicUsize,
    pub sid_voices: Mutex<[crate::sid_player::SidVoiceView; 3]>,
    pub xrns_channel_waves: Mutex<[[f32; 64]; 16]>,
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
            sid_subsong_req: Mutex::new(None),
            sid_current_subsong: AtomicUsize::new(1),
            sid_voices: Mutex::new([
                crate::sid_player::SidVoiceView::default(),
                crate::sid_player::SidVoiceView::default(),
                crate::sid_player::SidVoiceView::default(),
            ]),
            xrns_channel_waves: Mutex::new([[0.0; 64]; 16]),
        })
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_volume(&self, v: f32) {
        self.volume_bits.store(v.to_bits(), Ordering::Relaxed);
    }

    pub fn pop_sample(&self) -> TrackerFrame {
        if !self.playing.load(Ordering::Relaxed) {
            return (0.0, 0.0, [None; 4]);
        }
        if let Ok(mut buf) = self.buffer.try_lock() {
            if let Some((l, r, trigs)) = buf.pop_front() {
                let vol = self.volume();
                return (l * vol, r * vol, trigs);
            }
        }
        (0.0, 0.0, [None; 4])
    }
}

pub struct TrackerController {
    pub shared: Arc<SharedTracker>,
    pub info: Option<TrackerInfo>,
    pub xrns_song: Option<crate::xrns::XrnsSong>,
    pub sid_meta: Option<crate::sid_player::SidMetadata>,
    pub loaded_sid_tune: Option<crate::sid_player::SidTune>,
    pub loaded_xmrs_bytes: Option<Vec<u8>>,
    pub xrns_channel_muted: Vec<bool>,
    pub xrns_channel_solo: Vec<bool>,
    pub xrns_channel_vol: Vec<f32>,
    pub xrns_channel_pan: Vec<f32>,
    pub xrns_channel_custom: Vec<Option<String>>,
    pub xrns_channel_targets: Vec<crate::xrns::ChannelTarget>,
    stop_signal: Option<Arc<AtomicBool>>,
    worker: Option<JoinHandle<()>>,
}

impl TrackerController {
    pub fn new(shared: Arc<SharedTracker>) -> Self {
        Self {
            shared,
            info: None,
            xrns_song: None,
            sid_meta: None,
            loaded_sid_tune: None,
            loaded_xmrs_bytes: None,
            xrns_channel_muted: Vec::new(),
            xrns_channel_solo: Vec::new(),
            xrns_channel_vol: Vec::new(),
            xrns_channel_pan: Vec::new(),
            xrns_channel_custom: Vec::new(),
            xrns_channel_targets: Vec::new(),
            stop_signal: None,
            worker: None,
        }
    }

    pub fn is_xrns(&self) -> bool {
        self.xrns_song.is_some()
    }

    #[allow(dead_code)]
    pub fn is_sid(&self) -> bool {
        self.sid_meta.is_some()
    }

    pub fn sid_select_subsong(&mut self, subsong: usize) {
        if let Some(meta) = &self.sid_meta {
            let clamped = subsong.clamp(1, meta.songs);
            if let Ok(mut req) = self.shared.sid_subsong_req.lock() {
                *req = Some(clamped);
            }
            self.shared.sid_current_subsong.store(clamped, Ordering::Relaxed);
            self.shared.playing.store(true, Ordering::Relaxed);
        }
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
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if ext == "xrns" {
            return self.load_xrns_file(path, sample_rate);
        }
        if ext == "rns" {
            let (song, info) = crate::rns::load_rns(path)?;
            let title = info.title.clone();
            let num_ch = info.num_channels;
            let num_inst = info.num_instruments;
            let bpm = song.bpm;
            self.start_xrns_session(song, info, sample_rate, true);
            return Ok(format!(
                "Öppnade Renoise 1.x .rns \"{title}\" ({num_ch} spår, {num_inst} instrument, {bpm:.0} BPM)"
            ));
        }
        if ext == "sid" {
            return self.load_sid_file(path, sample_rate);
        }
        if ext == "mid" || ext == "midi" {
            let (song, info) = crate::midi_file::import_midi_to_xrns(path)?;
            let title = info.title.clone();
            let num_ch = info.num_channels;
            let bpm = song.bpm;
            self.start_xrns_session(song, info, sample_rate, true);
            return Ok(format!(
                "Öppnade MIDI \"{title}\" i Trackern ({num_ch} kanaler, {bpm:.0} BPM)"
            ));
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
        self.xrns_song = None;
        self.sid_meta = None;
        self.loaded_sid_tune = None;
        self.loaded_xmrs_bytes = Some(bytes);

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
                                chunk.push((l as f32 / 32768.0, r as f32 / 32768.0, [None; 4]));
                            }
                            None => {
                                // Loop back to start seamlessly
                                player.goto_entry(0);
                                chunk.push((0.0, 0.0, [None; 4]));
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
                    thread::sleep(Duration::from_millis(2));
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

    fn load_sid_file(&mut self, path: &Path, sample_rate: u32) -> Result<String, String> {
        let tune = crate::sid_player::SidTune::from_file(path)?;
        self.stop_worker();

        let meta = tune.meta.clone();
        let title = meta.title.clone();
        let author = meta.author.clone();
        let songs = meta.songs;
        let start_song = meta.start_song;
        let std_label = if meta.is_ntsc { "NTSC 60Hz" } else { "PAL 50Hz" };

        self.xrns_song = None;
        self.loaded_xmrs_bytes = None;
        self.loaded_sid_tune = Some(tune.clone());
        self.sid_meta = Some(meta);
        self.info = Some(TrackerInfo {
            title: title.clone(),
            format: format!("C64 SID 6581 ({std_label})"),
            num_channels: 3,
            num_instruments: songs,
            duration_secs: 0.0,
            rows: Vec::new(),
        });

        self.shared.current_timeline_idx.store(0, Ordering::Relaxed);
        self.shared.current_order.store(0, Ordering::Relaxed);
        self.shared.current_pattern.store(0, Ordering::Relaxed);
        self.shared.current_row.store(0, Ordering::Relaxed);
        self.shared
            .current_bpm
            .store(if tune.meta.is_ntsc { 60 } else { 50 }, Ordering::Relaxed);
        self.shared.pos_ms.store(0, Ordering::Relaxed);
        self.shared
            .sid_current_subsong
            .store(start_song, Ordering::Relaxed);
        if let Ok(mut req) = self.shared.sid_subsong_req.lock() {
            *req = None;
        }

        let stop_sig = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_sig.clone();
        let shared_clone = self.shared.clone();

        let handle = thread::spawn(move || {
            let mut player = crate::sid_player::SidPlayer::new(tune, sample_rate);
            let target_buf_frames = 4096usize;
            let mut mono_frame = Vec::with_capacity(2048);

            while !stop_clone.load(Ordering::Relaxed) {
                if let Ok(mut req) = shared_clone.sid_subsong_req.try_lock() {
                    if let Some(sub) = req.take() {
                        player.select_subsong(sub);
                        shared_clone
                            .sid_current_subsong
                            .store(player.current_subsong(), Ordering::Relaxed);
                        if let Ok(mut buf) = shared_clone.buffer.lock() {
                            buf.clear();
                        }
                    }
                }
                if let Ok(mut seek) = shared_clone.seek_entry.try_lock() {
                    if seek.take().is_some() {
                        let cur = player.current_subsong();
                        player.select_subsong(cur);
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

                if need >= 256 {
                    player.render_frame(&mut mono_frame);
                    let views = player.voice_views();
                    if let Ok(mut vlock) = shared_clone.sid_voices.try_lock() {
                        *vlock = views;
                    }
                    shared_clone
                        .current_row
                        .store(player.frame_index() & 0xFF, Ordering::Relaxed);
                    shared_clone.pos_ms.store(
                        (player.position_seconds() * 1000.0) as usize,
                        Ordering::Relaxed,
                    );
                    if let Ok(mut buf) = shared_clone.buffer.lock() {
                        for &s in &mono_frame {
                            let g = s * 0.9;
                            buf.push_back((g, g, [None; 4]));
                        }
                    }
                } else {
                    thread::sleep(Duration::from_millis(2));
                }
            }
        });

        self.stop_signal = Some(stop_sig);
        self.worker = Some(handle);
        self.shared.playing.store(true, Ordering::Relaxed);

        Ok(format!(
            "Spelar C64 SID \"{title}\" av {} ({songs} subtunes, {std_label})",
            if author.is_empty() { "okänd" } else { &author }
        ))
    }

    fn load_xrns_file(&mut self, path: &Path, sample_rate: u32) -> Result<String, String> {
        let (song, info) = crate::xrns::load_xrns(path)?;
        let title = info.title.clone();
        let num_ch = info.num_channels;
        let num_inst = info.num_instruments;
        self.start_xrns_session(song, info, sample_rate, true);
        Ok(format!(
            "Öppnade Renoise XRNS \"{title}\" ({num_ch} spår, {num_inst} instrument)"
        ))
    }

    pub fn new_blank_xrns_session(&mut self, sample_rate: u32) -> String {
        let (song, info) = crate::xrns::new_blank_xrns(125.0, 4);
        self.start_xrns_session(song, info, sample_rate, false);
        "Skapade ny Renoise-låt (4 spår, 64 rader, 125 BPM)".to_string()
    }

    fn start_xrns_session(
        &mut self,
        song: crate::xrns::XrnsSong,
        info: TrackerInfo,
        sample_rate: u32,
        autoplay: bool,
    ) {
        self.stop_worker();

        let num_ch = info.num_channels;
        let bpm = song.bpm.round() as usize;

        self.xrns_song = Some(song.clone());
        self.sid_meta = None;
        self.loaded_sid_tune = None;
        self.loaded_xmrs_bytes = None;
        self.info = Some(info);
        self.xrns_channel_muted = song.channel_muted.clone();
        self.xrns_channel_muted.resize(num_ch, false);
        self.xrns_channel_solo = song.channel_solo.clone();
        self.xrns_channel_solo.resize(num_ch, false);
        self.xrns_channel_vol = song.channel_volume.clone();
        self.xrns_channel_vol.resize(num_ch, 1.0);
        self.xrns_channel_pan = song.channel_pan.clone();
        self.xrns_channel_pan.resize(num_ch, 0.0);
        self.xrns_channel_custom = vec![None; num_ch];
        self.xrns_channel_targets = song.channel_targets.clone();
        if self.xrns_channel_targets.len() < num_ch {
            self.xrns_channel_targets
                .resize(num_ch, crate::xrns::ChannelTarget::Sample);
        }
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
            let target_buf_frames = 4096usize;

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
                    if let Ok(mut wlock) = shared_clone.xrns_channel_waves.try_lock() {
                        *wlock = player.channel_waves;
                    }

                    if let Ok(mut buf) = shared_clone.buffer.lock() {
                        buf.extend(chunk);
                    }
                } else {
                    thread::sleep(Duration::from_millis(2));
                }
            }
        });

        self.stop_signal = Some(stop_sig);
        self.worker = Some(handle);
        self.shared.playing.store(autoplay, Ordering::Relaxed);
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

    /// Set an exact note (or OFF = -1, or None = clear) at `(timeline_idx, ch)`
    pub fn xrns_set_cell_exact(
        &mut self,
        timeline_idx: usize,
        ch: usize,
        note: Option<i32>,
        instr: Option<usize>,
    ) {
        let existing_fx = self
            .xrns_song
            .as_ref()
            .and_then(|s| s.timeline.get(timeline_idx))
            .and_then(|l| l.cells.get(ch))
            .and_then(|c| c.fx);
        let disp = crate::xrns::format_xrns_cell_display(note, instr, existing_fx);
        if let Some(info) = self.info.as_mut() {
            if let Some(row) = info.rows.get_mut(timeline_idx) {
                if let Some(c) = row.cells.get_mut(ch) {
                    *c = disp.clone();
                }
            }
        }
        if let Some(song) = self.xrns_song.as_mut() {
            if let Some(line) = song.timeline.get_mut(timeline_idx) {
                if let Some(cell) = line.cells.get_mut(ch) {
                    cell.note = note;
                    cell.instrument = instr;
                    cell.volume = if note.is_some() { Some(1.0) } else { None };
                    cell.display = disp;
                }
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetCell {
                timeline_idx,
                ch,
                note,
                instrument: instr,
            });
        }
    }

    /// Set or clear a real-time Tracker FX command `(cmd 0x0..0xF, param 0x00..0xFF)` at `(timeline_idx, ch)`.
    pub fn xrns_set_cell_fx(
        &mut self,
        timeline_idx: usize,
        ch: usize,
        fx: Option<(u8, u8)>,
    ) {
        let mut new_disp = None;
        if let Some(song) = self.xrns_song.as_mut() {
            if let Some(line) = song.timeline.get_mut(timeline_idx) {
                if let Some(cell) = line.cells.get_mut(ch) {
                    cell.fx = fx;
                    let d = crate::xrns::format_xrns_cell_display(cell.note, cell.instrument, fx);
                    cell.display = d.clone();
                    new_disp = Some(d);
                }
            }
        }
        if let (Some(d), Some(info)) = (new_disp, self.info.as_mut()) {
            if let Some(row) = info.rows.get_mut(timeline_idx) {
                if let Some(c) = row.cells.get_mut(ch) {
                    *c = d;
                }
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetCellFx {
                timeline_idx,
                ch,
                fx,
            });
        }
    }

    /// Left-click on an XRNS cell: adds C-4 (with `instr`) if empty, or steps pitch +1 semitone
    pub fn xrns_add_or_step_cell(&mut self, timeline_idx: usize, ch: usize, instr: usize) {
        let existing_note = self
            .info
            .as_ref()
            .and_then(|i| i.rows.get(timeline_idx))
            .and_then(|r| r.cells.get(ch))
            .and_then(|s| s.split_whitespace().next())
            .and_then(crate::xrns::parse_xrns_note_public)
            .filter(|&n| n >= 0);

        let new_note = match existing_note {
            Some(n) => (n + 1) % 96,
            None => 48, // C-4
        };
        self.xrns_set_cell_exact(timeline_idx, ch, Some(new_note), Some(instr));
    }

    /// Right-click on an XRNS cell: removes note from that cell
    pub fn xrns_delete_cell(&mut self, timeline_idx: usize, ch: usize) {
        self.xrns_set_cell_exact(timeline_idx, ch, None, None);
    }

    pub fn xrns_clear_channel(&mut self, ch: usize) {
        if let Some(info) = self.info.as_mut() {
            for row in &mut info.rows {
                if let Some(cell_str) = row.cells.get_mut(ch) {
                    *cell_str = "--- .. ..".to_string();
                }
            }
        }
        if let Some(song) = self.xrns_song.as_mut() {
            for line in &mut song.timeline {
                if let Some(cell) = line.cells.get_mut(ch) {
                    *cell = crate::xrns::XrnsCell::default();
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
        if let Some(song) = self.xrns_song.as_mut() {
            if let Some(m) = song.channel_muted.get_mut(ch) {
                *m = !*m;
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::ToggleMute { ch });
        }
    }

    pub fn xrns_toggle_solo(&mut self, ch: usize) {
        if let Some(s) = self.xrns_channel_solo.get_mut(ch) {
            *s = !*s;
        }
        if let Some(song) = self.xrns_song.as_mut() {
            if let Some(s) = song.channel_solo.get_mut(ch) {
                *s = !*s;
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::ToggleSolo { ch });
        }
    }

    pub fn xrns_set_channel_volume(&mut self, ch: usize, volume: f32) {
        let v = volume.clamp(0.0, 2.0);
        if let Some(slot) = self.xrns_channel_vol.get_mut(ch) {
            *slot = v;
        }
        if let Some(song) = self.xrns_song.as_mut() {
            if let Some(slot) = song.channel_volume.get_mut(ch) {
                *slot = v;
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetChannelVolume { ch, volume: v });
        }
    }

    pub fn xrns_set_channel_pan(&mut self, ch: usize, pan: f32) {
        let p = pan.clamp(-1.0, 1.0);
        if let Some(slot) = self.xrns_channel_pan.get_mut(ch) {
            *slot = p;
        }
        if let Some(song) = self.xrns_song.as_mut() {
            if let Some(slot) = song.channel_pan.get_mut(ch) {
                *slot = p;
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetChannelPan { ch, pan: p });
        }
    }

    pub fn xrns_set_channel_sample(&mut self, ch: usize, path: &Path) -> Result<String, String> {
        let (name, sample) = crate::xrns::load_custom_xrns_sample(path)?;
        if ch < self.xrns_channel_custom.len() {
            self.xrns_channel_custom[ch] = Some(name.clone());
        }
        if let Some(song) = self.xrns_song.as_mut() {
            let new_idx = song.samples.len();
            song.samples.push(Some(sample.clone()));
            if ch < song.channel_override_instr.len() {
                song.channel_override_instr[ch] = Some(new_idx);
            }
        }
        if let Some(info) = self.info.as_mut() {
            info.num_instruments += 1;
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
        if let Some(song) = self.xrns_song.as_mut() {
            if ch < song.channel_override_instr.len() {
                song.channel_override_instr[ch] = None;
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::RemoveChannelSample { ch });
        }
    }

    /// Build a `ChannelSample` for auditioning an existing XRNS instrument without modifying the song.
    pub fn xrns_get_instrument_preview(
        &self,
        inst_idx: usize,
    ) -> Option<crate::dsp::sampler::ChannelSample> {
        let song = self.xrns_song.as_ref()?;
        let smp = song.samples.get(inst_idx)?.as_ref()?;
        let ch = smp.channels.max(1);
        let frames = smp.data.len() / ch;
        if frames < 2 {
            return None;
        }
        let mut mono = Vec::with_capacity(frames);
        if ch >= 2 {
            for i in 0..frames {
                mono.push((smp.data[i * 2] + smp.data[i * 2 + 1]) * 0.5);
            }
        } else {
            mono.extend_from_slice(&smp.data);
        }
        Some(crate::dsp::sampler::ChannelSample {
            name: format!("INST 0x{inst_idx:X}"),
            data: Arc::new(mono),
            sample_rate: smp.sample_rate,
            loop_start: smp.loop_start,
            loop_end: smp.loop_end,
        })
    }

    /// Audition the existing sound currently used by tracker channel `ch` (custom override or song instrument).
    pub fn xrns_get_channel_preview(
        &self,
        ch: usize,
    ) -> Option<crate::dsp::sampler::ChannelSample> {
        let song = self.xrns_song.as_ref()?;
        if let Some(Some(ov)) = song.channel_override_instr.get(ch) {
            if let Some(s) = self.xrns_get_instrument_preview(*ov) {
                return Some(s);
            }
        }
        // Find first instrument referenced on this channel in the song
        for line in &song.timeline {
            if let Some(cell) = line.cells.get(ch) {
                if let Some(inst) = cell.instrument {
                    if let Some(s) = self.xrns_get_instrument_preview(inst) {
                        return Some(s);
                    }
                }
            }
        }
        // Fallback: first available sample (prefer ch index)
        if let Some(s) = self.xrns_get_instrument_preview(ch) {
            return Some(s);
        }
        for i in 0..song.samples.len() {
            if let Some(s) = self.xrns_get_instrument_preview(i) {
                return Some(s);
            }
        }
        None
    }

    pub fn xrns_set_channel_target(&mut self, ch: usize, target: crate::xrns::ChannelTarget) {
        if ch < self.xrns_channel_targets.len() {
            self.xrns_channel_targets[ch] = target;
        }
        if let Some(song) = self.xrns_song.as_mut() {
            if ch < song.channel_targets.len() {
                song.channel_targets[ch] = target;
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetChannelTarget { ch, target });
        }
    }

    pub fn xrns_any_linked(&self) -> bool {
        self.xrns_channel_targets
            .iter()
            .any(|t| *t != crate::xrns::ChannelTarget::Sample)
    }

    pub fn xrns_toggle_auto_link_reborn(&mut self) -> String {
        use crate::xrns::ChannelTarget;
        let num_ch = self.xrns_channel_targets.len();
        if self.xrns_any_linked() {
            for ch in 0..num_ch {
                self.xrns_set_channel_target(ch, ChannelTarget::Sample);
            }
            "Kopplade loss alla kanaler (spelar nu egna samplingar)".to_string()
        } else {
            let defaults = [
                ChannelTarget::Synth1,
                ChannelTarget::Synth2,
                ChannelTarget::Drum808,
                ChannelTarget::Drum909,
            ];
            let linked = num_ch.min(defaults.len());
            for ch in 0..linked {
                self.xrns_set_channel_target(ch, defaults[ch]);
            }
            format!(
                "Kopplade CH01..CH{:02} till ReBorn-modulerna (303 A, 303 B, 808, 909)!",
                linked
            )
        }
    }

    pub fn xrns_set_tempo(&mut self, bpm: f32, lpb: usize) {
        let bpm = bpm.clamp(30.0, 300.0);
        let lpb = lpb.clamp(1, 32);
        if let Some(song) = self.xrns_song.as_mut() {
            song.bpm = bpm;
            song.lpb = lpb;
        }
        if let Some(info) = self.info.as_mut() {
            info.duration_secs = (info.rows.len() as f64) * (60.0 / (bpm as f64 * lpb as f64));
        }
        self.shared
            .current_bpm
            .store(bpm.round() as usize, Ordering::Relaxed);
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::SetTempo { bpm, lpb });
        }
    }

    pub fn xrns_append_pattern(&mut self, lines: usize) {
        let Some(song) = self.xrns_song.as_mut() else {
            return;
        };
        let next_ord = song.timeline.last().map(|l| l.order_idx + 1).unwrap_or(0);
        let next_pat = song.timeline.last().map(|l| l.pattern_idx + 1).unwrap_or(0);
        let num_ch = song.num_tracks;
        for r in 0..lines {
            song.timeline.push(crate::xrns::XrnsLine {
                order_idx: next_ord,
                pattern_idx: next_pat,
                row_idx: r,
                cells: vec![crate::xrns::XrnsCell::default(); num_ch],
            });
            if let Some(info) = self.info.as_mut() {
                info.rows.push(TrackerRowView {
                    order_idx: next_ord,
                    pattern_idx: next_pat,
                    row_idx: r,
                    cells: vec!["--- .. ..".to_string(); num_ch],
                });
            }
        }
        if let Some(info) = self.info.as_mut() {
            info.duration_secs =
                (info.rows.len() as f64) * (60.0 / (song.bpm as f64 * song.lpb as f64));
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::AppendPattern { lines });
        }
    }

    pub fn xrns_add_channel(&mut self) {
        let Some(song) = self.xrns_song.as_mut() else {
            return;
        };
        if song.num_tracks >= 16 {
            return;
        }
        song.num_tracks += 1;
        song.channel_muted.push(false);
        song.channel_solo.push(false);
        song.channel_volume.push(1.0);
        song.channel_pan.push(0.0);
        song.channel_override_instr.push(None);
        song.channel_targets.push(crate::xrns::ChannelTarget::Sample);
        for line in &mut song.timeline {
            line.cells.push(crate::xrns::XrnsCell::default());
        }
        self.xrns_channel_muted.push(false);
        self.xrns_channel_solo.push(false);
        self.xrns_channel_vol.push(1.0);
        self.xrns_channel_pan.push(0.0);
        self.xrns_channel_custom.push(None);
        self.xrns_channel_targets.push(crate::xrns::ChannelTarget::Sample);
        if let Some(info) = self.info.as_mut() {
            info.num_channels = song.num_tracks;
            for row in &mut info.rows {
                row.cells.push("--- .. ..".to_string());
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::AddChannel);
        }
    }

    pub fn xrns_remove_channel(&mut self) {
        let Some(song) = self.xrns_song.as_mut() else {
            return;
        };
        if song.num_tracks <= 1 {
            return;
        }
        song.num_tracks -= 1;
        song.channel_muted.pop();
        song.channel_solo.pop();
        song.channel_volume.pop();
        song.channel_pan.pop();
        song.channel_override_instr.pop();
        song.channel_targets.pop();
        for line in &mut song.timeline {
            line.cells.pop();
        }
        self.xrns_channel_muted.pop();
        self.xrns_channel_solo.pop();
        self.xrns_channel_vol.pop();
        self.xrns_channel_pan.pop();
        self.xrns_channel_custom.pop();
        self.xrns_channel_targets.pop();
        if let Some(info) = self.info.as_mut() {
            info.num_channels = song.num_tracks;
            for row in &mut info.rows {
                row.cells.pop();
            }
        }
        if let Ok(mut cmds) = self.shared.xrns_commands.lock() {
            cmds.push(crate::xrns::XrnsCommand::RemoveChannel);
        }
    }

    /// Transcribe the currently loaded C64 `.sid` subtune into a live-editable 3-channel XRNS tracker song!
    pub fn convert_loaded_sid_to_xrns_editor(&mut self, sample_rate: u32) -> Result<String, String> {
        let tune = self
            .loaded_sid_tune
            .clone()
            .ok_or_else(|| "Ingen .sid-fil laddad".to_string())?;
        let subsong = self.shared.sid_current_subsong.load(Ordering::Relaxed);
        let title = tune.meta.title.clone();
        let (song, info) = crate::sid_player::transcribe_sid_to_xrns(&tune, subsong, sample_rate);
        let rows = info.rows.len();
        self.start_xrns_session(song, info, sample_rate, true);
        Ok(format!(
            "Konverterade C64 SID \"{title}\" (Subtune {subsong}) till redigerbar 3-spårs tracker ({rows} rader)!"
        ))
    }

    /// Converts the currently loaded .xm/.mod/.s3m/.it module into a live-editable Renoise (.xrns) session!
    pub fn convert_loaded_module_to_xrns_editor(&mut self, sample_rate: u32) -> Result<String, String> {
        let bytes = self
            .loaded_xmrs_bytes
            .as_ref()
            .ok_or_else(|| "Ingen .xm/.mod/.s3m/.it-modul laddad".to_string())?;
        let module = Module::load(bytes)
            .map_err(|e| format!("Kunde inte konvertera modul: {e:?}"))?;

        let num_ch = module.get_num_channels().clamp(1, 16);
        let first_entry = module.timeline_map.entries.iter().find(|e| e.song == 0);
        let init_bpm = first_entry
            .map(|e| e.bpm_at_row as f32)
            .filter(|&b| b >= 30.0)
            .unwrap_or(module.default_bpm as f32)
            .clamp(40.0, 260.0);
        let init_speed = first_entry
            .map(|e| e.speed_at_row as usize)
            .filter(|&s| s > 0)
            .unwrap_or(module.default_tempo.max(1));
        // Classic tracker timing: 24 ticks per beat -> LPB = 24 / speed (e.g. speed 6 -> 4 LPB, speed 3 -> 8 LPB)
        let bpm = init_bpm;
        let lpb = (24 / init_speed.max(1)).clamp(1, 16);

        // Extract PCM samples + relative_pitch + loop points from each xmrs Instrument
        let mut samples: Vec<Option<crate::xrns::XrnsSample>> = Vec::with_capacity(module.instrument.len());
        for inst in &module.instrument {
            let mut extracted = None;
            if let InstrumentType::Default(def) = &inst.instr_type {
                if let Some(Some(smp)) = def.sample.iter().find(|s| s.is_some()) {
                    let (data, ch) = match &smp.data {
                        Some(SampleDataType::Mono8(v)) => (
                            v.iter().map(|&b| b as f32 / 128.0).collect::<Vec<f32>>(),
                            1usize,
                        ),
                        Some(SampleDataType::Mono16(v)) => (
                            v.iter().map(|&b| b as f32 / 32768.0).collect::<Vec<f32>>(),
                            1usize,
                        ),
                        _ => (Vec::new(), 1usize),
                    };
                    if !data.is_empty() {
                        let has_loop = !matches!(smp.loop_flag, LoopType::No) && smp.loop_length > 1;
                        let loop_start = if has_loop { Some(smp.loop_start as usize) } else { None };
                        let loop_end = if has_loop {
                            Some((smp.loop_start as usize + smp.loop_length as usize).min(data.len()))
                        } else {
                            None
                        };
                        extracted = Some(crate::xrns::XrnsSample {
                            data,
                            channels: ch,
                            sample_rate: 8363.0,
                            base_note: 48.0 - smp.relative_pitch as f32,
                            volume: 1.0,
                            loop_start,
                            loop_end,
                        });
                    }
                }
            }
            samples.push(extracted);
        }

        // Extract timeline lines & cells
        let mut timeline = Vec::new();
        let mut view_rows = Vec::new();
        for entry in module.timeline_map.entries.iter().filter(|e| e.song == 0) {
            let mut cells = vec![crate::xrns::XrnsCell::default(); num_ch];
            let mut disp_cells = vec!["--- .. ..".to_string(); num_ch];

            for ch in 0..num_ch {
                if let Some((_, clip)) = module.clips.active_at(0, ch as u8, entry.tick) {
                    if let Some(Track::Notes {
                        rows: track_rows,
                        instrument,
                        ..
                    }) = module.tracks.get(clip.track as usize)
                    {
                        let rel = entry.row_idx.saturating_sub(clip.source_start_row) as usize;
                        if let Some(cell) = track_rows.get(rel) {
                            match cell.event {
                                CellEvent::NoteOn { pitch, .. }
                                | CellEvent::NoteOnGhost { pitch, .. } => {
                                    let midi = (pitch as u8) as i32;
                                    let disp = format!(
                                        "{} {:02X} 7F",
                                        crate::xrns::format_xrns_note_str(midi),
                                        instrument
                                    );
                                    cells[ch] = crate::xrns::XrnsCell {
                                        note: Some(midi),
                                        instrument: Some(*instrument),
                                        volume: Some(1.0),
                                        fx: None,
                                        display: disp.clone(),
                                    };
                                    disp_cells[ch] = disp;
                                }
                                CellEvent::NoteOff { .. } | CellEvent::NoteCut => {
                                    cells[ch] = crate::xrns::XrnsCell {
                                        note: Some(-1),
                                        instrument: None,
                                        volume: None,
                                        fx: None,
                                        display: "OFF .. ..".to_string(),
                                    };
                                    disp_cells[ch] = "OFF .. ..".to_string();
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }

            timeline.push(crate::xrns::XrnsLine {
                order_idx: entry.order_idx as usize,
                pattern_idx: entry.pattern_idx as usize,
                row_idx: entry.row_idx as usize,
                cells,
            });
            view_rows.push(TrackerRowView {
                order_idx: entry.order_idx as usize,
                pattern_idx: entry.pattern_idx as usize,
                row_idx: entry.row_idx as usize,
                cells: disp_cells,
            });
        }

        let title = if module.name.trim().is_empty() {
            "Konverterad låt".to_string()
        } else {
            module.name.trim().to_string()
        };
        let duration_secs = (timeline.len() as f64) * (60.0 / (bpm as f64 * lpb as f64));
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
        let info = TrackerInfo {
            title: title.clone(),
            format: "XRNS (Redigerbar)".to_string(),
            num_channels: num_ch,
            num_instruments: module.instrument.len(),
            duration_secs,
            rows: view_rows,
        };

        self.start_xrns_session(song, info, sample_rate, true);
        Ok(format!(
            "Öppnade \"{title}\" i Renoise-editorn — nu kan du byta ljud, editera noter och spara som .xrns!"
        ))
    }

    pub fn xrns_save(&self, path: &Path) -> Result<String, String> {
        let song = self
            .xrns_song
            .as_ref()
            .ok_or_else(|| "Ingen Renoise-låt laddad att spara".to_string())?;
        crate::xrns::save_edited_xrns(path, song)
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
