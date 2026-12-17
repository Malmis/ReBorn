use crate::audio::RackParams;
use crate::dsp::drums::{DrumMachine, DRUM_NAMES, NUM_DRUM_VOICES};
use crate::dsp::tb303::Tb303;
use crate::sequencer::{NOTE_NAMES, NUM_PATTERNS, NUM_STEPS, PATTERN_NAMES};
use crate::tracker::{TrackerInfo, TrackerRowView};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const NOTE_NAMES_XRNS: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];

#[derive(Clone)]
pub struct XrnsSample {
    pub data: Vec<f32>, // mono/interleaved normalized PCM
    pub channels: usize,
    pub sample_rate: f32,
    pub base_note: f32, // MIDI note (default 48 = C-4 in Renoise)
    pub volume: f32,
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct XrnsCell {
    pub note: Option<i32>, // Some(0..119) = note, Some(-1) = OFF, None = empty
    pub instrument: Option<usize>,
    pub volume: Option<f32>, // 0.0 .. 1.0
    pub fx: Option<(u8, u8)>, // (cmd 0x0..0xF, param 0x00..0xFF)
    pub display: String,
}

impl Default for XrnsCell {
    fn default() -> Self {
        Self {
            note: None,
            instrument: None,
            volume: None,
            fx: None,
            display: "--- -- ...".to_string(),
        }
    }
}

pub fn format_xrns_cell_display(
    note: Option<i32>,
    instr: Option<usize>,
    fx: Option<(u8, u8)>,
) -> String {
    let fx_str = match fx {
        Some((cmd, param)) => format!("{:X}{:02X}", cmd & 0xF, param),
        None => "...".to_string(),
    };
    match note {
        None => format!("--- -- {fx_str}"),
        Some(n) if n < 0 => format!("OFF -- {fx_str}"),
        Some(n) => format!(
            "{} {:02X} {fx_str}",
            format_xrns_note_str(n),
            instr.unwrap_or(0)
        ),
    }
}

#[derive(Clone)]
pub struct XrnsLine {
    pub order_idx: usize,
    pub pattern_idx: usize,
    pub row_idx: usize,
    pub cells: Vec<XrnsCell>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelTarget {
    Sample,
    Synth1,  // 303 A (tb303_1)
    Synth2,  // 303 B (tb303_2)
    Drum808, // 808 (tr808)
    Drum909, // 909 (tr909)
}

impl ChannelTarget {
    pub fn label(self) -> &'static str {
        match self {
            ChannelTarget::Sample => "SMP",
            ChannelTarget::Synth1 => "303 A",
            ChannelTarget::Synth2 => "303 B",
            ChannelTarget::Drum808 => "808",
            ChannelTarget::Drum909 => "909",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ChannelTarget::Sample => ChannelTarget::Synth1,
            ChannelTarget::Synth1 => ChannelTarget::Synth2,
            ChannelTarget::Synth2 => ChannelTarget::Drum808,
            ChannelTarget::Drum808 => ChannelTarget::Drum909,
            ChannelTarget::Drum909 => ChannelTarget::Sample,
        }
    }

    pub fn unit_index(self) -> Option<usize> {
        match self {
            ChannelTarget::Sample => None,
            ChannelTarget::Synth1 => Some(0),
            ChannelTarget::Synth2 => Some(1),
            ChannelTarget::Drum808 => Some(2),
            ChannelTarget::Drum909 => Some(3),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ModuleTrigger {
    NoteOn { note: u8, velocity: u8 },
    NoteOff,
}

#[derive(Clone)]
pub struct XrnsSong {
    pub bpm: f32,
    pub lpb: usize,
    pub num_tracks: usize,
    pub samples: Vec<Option<XrnsSample>>,
    pub timeline: Vec<XrnsLine>,
    pub channel_muted: Vec<bool>,
    pub channel_solo: Vec<bool>,
    pub channel_volume: Vec<f32>,
    pub channel_pan: Vec<f32>,
    pub channel_override_instr: Vec<Option<usize>>,
    pub channel_targets: Vec<ChannelTarget>,
}

#[derive(Clone)]
pub enum XrnsCommand {
    SetCell {
        timeline_idx: usize,
        ch: usize,
        note: Option<i32>,
        instrument: Option<usize>,
    },
    SetCellFx {
        timeline_idx: usize,
        ch: usize,
        fx: Option<(u8, u8)>,
    },
    ClearChannel {
        ch: usize,
    },
    ToggleMute {
        ch: usize,
    },
    ToggleSolo {
        ch: usize,
    },
    SetChannelVolume {
        ch: usize,
        volume: f32,
    },
    SetChannelPan {
        ch: usize,
        pan: f32,
    },
    SetChannelSample {
        ch: usize,
        sample: XrnsSample,
    },
    RemoveChannelSample {
        ch: usize,
    },
    SetChannelTarget {
        ch: usize,
        target: ChannelTarget,
    },
    SetTempo {
        bpm: f32,
        lpb: usize,
    },
    AppendPattern {
        lines: usize,
    },
    AddChannel,
    RemoveChannel,
}

struct XrnsVoice {
    active: bool,
    releasing: bool,
    instr: usize,
    pos: f64,
    base_step: f64,
    step: f64,
    vol: f32,
    env: f32,
    attack_env: f32,
    fx: Option<(u8, u8)>,
    vibrato_phase: f32,
    last_retrig_slot: usize,
}

impl XrnsVoice {
    fn new() -> Self {
        Self {
            active: false,
            releasing: false,
            instr: 0,
            pos: 0.0,
            base_step: 1.0,
            step: 1.0,
            vol: 1.0,
            env: 1.0,
            attack_env: 0.0,
            fx: None,
            vibrato_phase: 0.0,
            last_retrig_slot: 0,
        }
    }
}

pub struct XrnsPlayer {
    song: XrnsSong,
    sample_rate: f32,
    voices: Vec<XrnsVoice>,
    line_idx: usize,
    sample_counter: f64,
    samples_per_line: f64,
    total_samples: u64,
    started: bool,
    pending_triggers: [Option<ModuleTrigger>; 4],
    pub channel_waves: [[f32; 64]; 16],
    wave_pos: usize,
}

impl XrnsPlayer {
    pub fn new(song: XrnsSong, sample_rate: f32) -> Self {
        let num_ch = song.num_tracks.max(1);
        let lpb = song.lpb.max(1) as f64;
        let bpm = song.bpm.clamp(30.0, 300.0) as f64;
        let samples_per_line = (60.0 / (bpm * lpb)) * sample_rate as f64;
        Self {
            song,
            sample_rate,
            voices: (0..num_ch).map(|_| XrnsVoice::new()).collect(),
            line_idx: 0,
            sample_counter: 0.0,
            samples_per_line: samples_per_line.max(64.0),
            total_samples: 0,
            started: false,
            pending_triggers: [None; 4],
            channel_waves: [[0.0; 64]; 16],
            wave_pos: 0,
        }
    }

    pub fn goto_entry(&mut self, idx: usize) {
        if !self.song.timeline.is_empty() {
            self.line_idx = idx % self.song.timeline.len();
        } else {
            self.line_idx = 0;
        }
        self.sample_counter = 0.0;
        self.started = false;
        for v in &mut self.voices {
            v.active = false;
        }
    }

    pub fn timeline_index(&self) -> usize {
        self.line_idx
    }

    pub fn current_order(&self) -> usize {
        self.song
            .timeline
            .get(self.line_idx)
            .map(|l| l.order_idx)
            .unwrap_or(0)
    }

    pub fn current_pattern(&self) -> usize {
        self.song
            .timeline
            .get(self.line_idx)
            .map(|l| l.pattern_idx)
            .unwrap_or(0)
    }

    pub fn current_row(&self) -> usize {
        self.song
            .timeline
            .get(self.line_idx)
            .map(|l| l.row_idx)
            .unwrap_or(0)
    }

    pub fn bpm(&self) -> usize {
        self.song.bpm.round() as usize
    }

    pub fn position_seconds(&self) -> f64 {
        self.total_samples as f64 / self.sample_rate as f64
    }

    pub fn apply_command(&mut self, cmd: XrnsCommand) {
        match cmd {
            XrnsCommand::SetCell {
                timeline_idx,
                ch,
                note,
                instrument,
            } => {
                if let Some(line) = self.song.timeline.get_mut(timeline_idx) {
                    if let Some(cell) = line.cells.get_mut(ch) {
                        cell.note = note;
                        cell.instrument = instrument;
                        cell.volume = if note.is_some() { Some(1.0) } else { None };
                    }
                }
            }
            XrnsCommand::SetCellFx {
                timeline_idx,
                ch,
                fx,
            } => {
                if let Some(line) = self.song.timeline.get_mut(timeline_idx) {
                    if let Some(cell) = line.cells.get_mut(ch) {
                        cell.fx = fx;
                    }
                }
            }
            XrnsCommand::ClearChannel { ch } => {
                for line in &mut self.song.timeline {
                    if let Some(cell) = line.cells.get_mut(ch) {
                        *cell = XrnsCell::default();
                    }
                }
                if let Some(v) = self.voices.get_mut(ch) {
                    v.active = false;
                }
            }
            XrnsCommand::ToggleMute { ch } => {
                if let Some(m) = self.song.channel_muted.get_mut(ch) {
                    *m = !*m;
                    if *m {
                        if let Some(v) = self.voices.get_mut(ch) {
                            v.active = false;
                        }
                    }
                }
            }
            XrnsCommand::ToggleSolo { ch } => {
                if let Some(s) = self.song.channel_solo.get_mut(ch) {
                    *s = !*s;
                }
            }
            XrnsCommand::SetChannelVolume { ch, volume } => {
                if let Some(v) = self.song.channel_volume.get_mut(ch) {
                    *v = volume.clamp(0.0, 2.0);
                }
            }
            XrnsCommand::SetChannelPan { ch, pan } => {
                if let Some(p) = self.song.channel_pan.get_mut(ch) {
                    *p = pan.clamp(-1.0, 1.0);
                }
            }
            XrnsCommand::SetChannelSample { ch, sample } => {
                let new_idx = self.song.samples.len();
                self.song.samples.push(Some(sample));
                if ch < self.song.channel_override_instr.len() {
                    self.song.channel_override_instr[ch] = Some(new_idx);
                }
            }
            XrnsCommand::RemoveChannelSample { ch } => {
                if ch < self.song.channel_override_instr.len() {
                    self.song.channel_override_instr[ch] = None;
                }
            }
            XrnsCommand::SetChannelTarget { ch, target } => {
                if ch < self.song.channel_targets.len() {
                    let prev = self.song.channel_targets[ch];
                    self.song.channel_targets[ch] = target;
                    if target != ChannelTarget::Sample {
                        if let Some(v) = self.voices.get_mut(ch) {
                            v.active = false;
                        }
                    } else if let Some(u) = prev.unit_index() {
                        self.pending_triggers[u] = Some(ModuleTrigger::NoteOff);
                    }
                }
            }
            XrnsCommand::SetTempo { bpm, lpb } => {
                self.song.bpm = bpm.clamp(30.0, 300.0);
                self.song.lpb = lpb.clamp(1, 32);
                self.samples_per_line = ((60.0
                    / (self.song.bpm as f64 * self.song.lpb as f64))
                    * self.sample_rate as f64)
                    .max(64.0);
            }
            XrnsCommand::AppendPattern { lines } => {
                let next_ord = self
                    .song
                    .timeline
                    .last()
                    .map(|l| l.order_idx + 1)
                    .unwrap_or(0);
                let next_pat = self
                    .song
                    .timeline
                    .last()
                    .map(|l| l.pattern_idx + 1)
                    .unwrap_or(0);
                for r in 0..lines {
                    self.song.timeline.push(XrnsLine {
                        order_idx: next_ord,
                        pattern_idx: next_pat,
                        row_idx: r,
                        cells: vec![XrnsCell::default(); self.song.num_tracks],
                    });
                }
            }
            XrnsCommand::AddChannel => {
                if self.song.num_tracks < 16 {
                    self.song.num_tracks += 1;
                    self.song.channel_muted.push(false);
                    self.song.channel_solo.push(false);
                    self.song.channel_volume.push(1.0);
                    self.song.channel_pan.push(0.0);
                    self.song.channel_override_instr.push(None);
                    self.song.channel_targets.push(ChannelTarget::Sample);
                    self.voices.push(XrnsVoice::new());
                    for line in &mut self.song.timeline {
                        line.cells.push(XrnsCell::default());
                    }
                }
            }
            XrnsCommand::RemoveChannel => {
                if self.song.num_tracks > 1 {
                    self.song.num_tracks -= 1;
                    self.song.channel_muted.pop();
                    self.song.channel_solo.pop();
                    self.song.channel_volume.pop();
                    self.song.channel_pan.pop();
                    self.song.channel_override_instr.pop();
                    self.song.channel_targets.pop();
                    self.voices.pop();
                    for line in &mut self.song.timeline {
                        line.cells.pop();
                    }
                }
            }
        }
    }

    fn trigger_current_line(&mut self) {
        let Some(line) = self.song.timeline.get(self.line_idx) else {
            return;
        };
        for (ch, cell) in line.cells.iter().enumerate() {
            if ch >= self.voices.len() {
                break;
            }
            if self.song.channel_muted.get(ch).copied().unwrap_or(false) {
                continue;
            }
            let target = self
                .song
                .channel_targets
                .get(ch)
                .copied()
                .unwrap_or(ChannelTarget::Sample);

            if let Some(unit_idx) = target.unit_index() {
                self.voices[ch].active = false;
                if let Some(note) = cell.note {
                    if note < 0 {
                        self.pending_triggers[unit_idx] = Some(ModuleTrigger::NoteOff);
                    } else {
                        let vel = (cell.volume.unwrap_or(0.85) * 127.0).clamp(1.0, 127.0) as u8;
                        self.pending_triggers[unit_idx] = Some(ModuleTrigger::NoteOn {
                            note: note.clamp(0, 127) as u8,
                            velocity: vel,
                        });
                    }
                }
                continue;
            }

            let voice = &mut self.voices[ch];
            if let Some(note) = cell.note {
                if note < 0 {
                    // OFF
                    voice.releasing = true;
                } else {
                    let override_inst = self
                        .song
                        .channel_override_instr
                        .get(ch)
                        .and_then(|o| *o);
                    let instr_idx = override_inst
                        .or(cell.instrument)
                        .unwrap_or(voice.instr);
                    if let Some(Some(smp)) = self.song.samples.get(instr_idx) {
                        let ratio = 2.0_f64.powf((note as f64 - smp.base_note as f64) / 12.0);
                        let st = ratio * (smp.sample_rate as f64 / self.sample_rate as f64);
                        voice.active = true;
                        voice.releasing = false;
                        voice.instr = instr_idx;
                        voice.pos = 0.0;
                        voice.base_step = st;
                        voice.step = st;
                        voice.vol = cell.volume.unwrap_or(1.0) * smp.volume;
                        voice.env = 1.0;
                        voice.attack_env = 0.0;
                        voice.vibrato_phase = 0.0;
                    }
                }
            } else if let Some(vol) = cell.volume {
                voice.vol = vol;
            }
            voice.fx = cell.fx;
            voice.last_retrig_slot = 0;
            if let Some((0xC, param)) = cell.fx {
                voice.vol = (param.min(64) as f32 / 64.0).clamp(0.0, 1.0);
            }
        }
    }

    pub fn next_stereo(&mut self) -> (f32, f32, [Option<ModuleTrigger>; 4]) {
        if self.song.timeline.is_empty() {
            return (0.0, 0.0, [None; 4]);
        }

        self.pending_triggers = [None; 4];

        if !self.started {
            self.started = true;
            self.trigger_current_line();
        }

        self.sample_counter += 1.0;
        self.total_samples += 1;
        if self.sample_counter >= self.samples_per_line {
            self.sample_counter -= self.samples_per_line;
            self.line_idx = (self.line_idx + 1) % self.song.timeline.len();
            if self.line_idx == 0 {
                self.total_samples = 0;
            }
            self.trigger_current_line();
        }

        let mut mix_l = 0.0_f32;
        let mut mix_r = 0.0_f32;
        let release_coeff = (-1.0 / (0.025 * self.sample_rate)).exp();
        let attack_step = 1.0 / (0.002 * self.sample_rate).max(1.0);

        let wp = self.wave_pos;
        let line_frac = (self.sample_counter / self.samples_per_line.max(1.0)).clamp(0.0, 1.0);
        let any_solo = self.song.channel_solo.iter().any(|&s| s);
        for ch_w in &mut self.channel_waves {
            ch_w[wp] = 0.0;
        }
        for (ch, voice) in self.voices.iter_mut().enumerate() {
            if !voice.active {
                continue;
            }
            let muted = self.song.channel_muted.get(ch).copied().unwrap_or(false);
            let solo = self.song.channel_solo.get(ch).copied().unwrap_or(false);
            let audible = if any_solo { solo && !muted } else { !muted };
            // Apply live per-row Tracker FX (0xy Arp, 1xx Slide Up, 2xx Slide Down, 4xy Vibrato, Axy Vol Slide, E0x Retrig)
            voice.step = voice.base_step;
            if let Some((cmd, param)) = voice.fx {
                match cmd {
                    0x0 if param != 0 => {
                        let slot = ((line_frac * 6.0) as usize) % 3;
                        let semi = match slot {
                            1 => (param >> 4) as f64,
                            2 => (param & 0x0F) as f64,
                            _ => 0.0,
                        };
                        voice.step = voice.base_step * 2.0_f64.powf(semi / 12.0);
                    }
                    0x1 if param != 0 => {
                        voice.base_step = (voice.base_step * 2.0_f64.powf(param as f64 * 0.000018)).min(16.0);
                        voice.step = voice.base_step;
                    }
                    0x2 if param != 0 => {
                        voice.base_step = (voice.base_step * 2.0_f64.powf(-(param as f64) * 0.000018)).max(0.04);
                        voice.step = voice.base_step;
                    }
                    0x4 => {
                        let spd = ((param >> 4).max(1)) as f32;
                        let dep = ((param & 0x0F).max(1)) as f32;
                        voice.vibrato_phase += spd * 0.00028;
                        let semi = (voice.vibrato_phase * std::f32::consts::TAU).sin() * dep * 0.075;
                        voice.step = voice.base_step * 2.0_f64.powf(semi as f64 / 12.0);
                    }
                    0xA => {
                        let up = (param >> 4) as f32;
                        let dn = (param & 0x0F) as f32;
                        voice.vol = (voice.vol + (up - dn) * 0.000025).clamp(0.0, 1.5);
                    }
                    0xE => {
                        let div = ((param & 0x0F) as usize).clamp(2, 6);
                        let slot = (line_frac * div as f64) as usize;
                        if slot > voice.last_retrig_slot {
                            voice.last_retrig_slot = slot;
                            voice.pos = 0.0;
                            voice.attack_env = 0.0;
                        }
                    }
                    _ => {}
                }
            }
            let Some(Some(smp)) = self.song.samples.get(voice.instr) else {
                voice.active = false;
                continue;
            };
            let frames = smp.data.len() / smp.channels.max(1);
            if frames < 2 {
                voice.active = false;
                continue;
            }

            if let (Some(ls), Some(le)) = (smp.loop_start, smp.loop_end) {
                let le_clamped = le.min(frames);
                if le_clamped > ls + 1 && voice.pos >= (le_clamped - 1) as f64 {
                    let loop_len = (le_clamped - ls) as f64;
                    voice.pos = ls as f64 + ((voice.pos - ls as f64) % loop_len);
                }
            }

            let idx = voice.pos as usize;
            if idx >= frames - 1 {
                voice.active = false;
                continue;
            }

            let i0 = idx.min(frames - 2);
            let frac = (voice.pos - i0 as f64) as f32;
            let (l, r) = if smp.channels >= 2 {
                let l0 = smp.data[i0 * 2];
                let r0 = smp.data[i0 * 2 + 1];
                let l1 = smp.data[(i0 + 1) * 2];
                let r1 = smp.data[(i0 + 1) * 2 + 1];
                (l0 + (l1 - l0) * frac, r0 + (r1 - r0) * frac)
            } else {
                let s0 = smp.data[i0];
                let s1 = smp.data[i0 + 1];
                let s = s0 + (s1 - s0) * frac;
                (s, s)
            };

            if voice.attack_env < 1.0 {
                voice.attack_env = (voice.attack_env + attack_step).min(1.0);
            }
            if voice.releasing {
                voice.env *= release_coeff;
                if voice.env < 0.002 {
                    voice.active = false;
                }
            }

            let ch_vol = self.song.channel_volume.get(ch).copied().unwrap_or(1.0);
            let ch_pan = self.song.channel_pan.get(ch).copied().unwrap_or(0.0).clamp(-1.0, 1.0);
            let pan_l = 1.0 - ch_pan.max(0.0);
            let pan_r = 1.0 + ch_pan.min(0.0);

            let g = if audible {
                voice.vol * voice.env * voice.attack_env * 0.78 * ch_vol
            } else {
                0.0
            };
            let ch_l = l * g * pan_l;
            let ch_r = r * g * pan_r;
            if ch < 16 {
                self.channel_waves[ch][wp] = ((ch_l + ch_r) * 0.9).clamp(-1.0, 1.0);
            }
            mix_l += ch_l;
            mix_r += ch_r;
            voice.pos += voice.step;
        }
        self.wave_pos = (wp + 1) % 64;

        (mix_l.tanh(), mix_r.tanh(), self.pending_triggers)
    }
}

/// Load a Renoise `.xrns` ZIP song file into an `XrnsSong` + `TrackerInfo` for playback & viewing.
pub fn load_xrns(path: &Path) -> Result<(XrnsSong, TrackerInfo), String> {
    let file = File::open(path).map_err(|e| format!("Kunde inte öppna .xrns-filen: {e}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Ogiltigt .xrns ZIP-arkiv: {e}"))?;

    // 1. Read Song.xml
    let mut xml_text = String::new();
    {
        let mut song_xml = archive
            .by_name("Song.xml")
            .map_err(|_| "Saknar Song.xml i .xrns-arkivet".to_string())?;
        song_xml
            .read_to_string(&mut xml_text)
            .map_err(|e| format!("Kunde inte läsa Song.xml: {e}"))?;
    }

    let doc = roxmltree::Document::parse(&xml_text)
        .map_err(|e| format!("Kunde inte tolka Song.xml: {e}"))?;

    let title = find_child_text(doc.root_element(), "GlobalSongData", "SongName")
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Renoise Song")
                .to_string()
        });

    let bpm = find_child_text(doc.root_element(), "GlobalSongData", "BeatsPerMin")
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(125.0)
        .clamp(30.0, 300.0);

    let lpb = find_child_text(doc.root_element(), "GlobalSongData", "LinesPerBeat")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(4)
        .clamp(1, 32);

    // 2. Parse instrument metadata (BaseNote, Volume, Loop)
    let mut instr_meta: Vec<(f32, f32, Option<usize>, Option<usize>)> = Vec::new();
    if let Some(instruments_node) = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("Instruments"))
    {
        for inst in instruments_node
            .children()
            .filter(|n| n.has_tag_name("Instrument"))
        {
            let mut base_note = 48.0_f32;
            let mut vol = 1.0_f32;
            let mut loop_start = None;
            let mut loop_end = None;
            if let Some(sample_node) = inst
                .descendants()
                .find(|n| n.has_tag_name("Sample"))
            {
                if let Some(bn) = direct_text(sample_node, "BaseNote")
                    .and_then(|s| s.trim().parse::<f32>().ok())
                {
                    base_note = bn;
                }
                if let Some(v) = direct_text(sample_node, "Volume")
                    .and_then(|s| s.trim().parse::<f32>().ok())
                {
                    vol = v.clamp(0.0, 2.0);
                }
                let loop_mode = direct_text(sample_node, "LoopMode").unwrap_or("Off");
                if loop_mode != "Off" {
                    loop_start = direct_text(sample_node, "LoopStart")
                        .and_then(|s| s.trim().parse::<usize>().ok());
                    loop_end = direct_text(sample_node, "LoopEnd")
                        .and_then(|s| s.trim().parse::<usize>().ok());
                }
            }
            instr_meta.push((base_note, vol, loop_start, loop_end));
        }
    }

    // 3. Load audio samples from SampleData/InstrumentXX/Sample00.{flac,wav}
    let mut raw_samples: HashMap<usize, (Vec<f32>, usize, f32)> = HashMap::new();
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().replace('\\', "/");
        if !name.starts_with("SampleData/") {
            continue;
        }
        let Some(inst_idx) = parse_xrns_instrument_index(&name) else {
            continue;
        };
        // Only load first sample (Sample0 / Sample00) per instrument if not loaded yet
        if raw_samples.contains_key(&inst_idx) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".flac") && !lower.ends_with(".wav") {
            continue;
        }
        let mut buf = Vec::new();
        if entry.read_to_end(&mut buf).is_ok() {
            let decoded = if lower.ends_with(".flac") {
                decode_flac(&buf)
            } else {
                decode_wav(&buf)
            };
            if let Ok(pcm) = decoded {
                raw_samples.insert(inst_idx, pcm);
            }
        }
    }

    let num_instruments = instr_meta
        .len()
        .max(raw_samples.keys().copied().max().map(|m| m + 1).unwrap_or(0));
    let mut samples: Vec<Option<XrnsSample>> = vec![None; num_instruments];
    for i in 0..num_instruments {
        if let Some((data, channels, sample_rate)) = raw_samples.remove(&i) {
            let (base_note, volume, loop_start, loop_end) =
                instr_meta.get(i).copied().unwrap_or((48.0, 1.0, None, None));
            samples[i] = Some(XrnsSample {
                data,
                channels,
                sample_rate,
                base_note,
                volume,
                loop_start,
                loop_end,
            });
        }
    }

    // 4. Count SequencerTracks
    let num_tracks = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("Tracks"))
        .map(|t| {
            t.children()
                .filter(|n| n.has_tag_name("SequencerTrack"))
                .count()
        })
        .unwrap_or(4)
        .clamp(1, 16);

    // 5. Parse PatternPool
    let mut patterns: Vec<(usize, Vec<Vec<XrnsCell>>)> = Vec::new(); // (num_lines, [line][track])
    if let Some(pool) = doc
        .root_element()
        .descendants()
        .find(|n| n.has_tag_name("Patterns"))
    {
        for pat in pool.children().filter(|n| n.has_tag_name("Pattern")) {
            let num_lines = direct_text(pat, "NumberOfLines")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(64)
                .clamp(1, 512);
            let mut grid = vec![vec![XrnsCell::default(); num_tracks]; num_lines];

            if let Some(tracks_node) = pat.children().find(|n| n.has_tag_name("Tracks")) {
                for (t_idx, trk) in tracks_node
                    .children()
                    .filter(|n| n.has_tag_name("PatternTrack"))
                    .take(num_tracks)
                    .enumerate()
                {
                    if let Some(lines_node) = trk.children().find(|n| n.has_tag_name("Lines")) {
                        for line in lines_node.children().filter(|n| n.has_tag_name("Line")) {
                            let row = line
                                .attribute("index")
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(0);
                            if row >= num_lines {
                                continue;
                            }
                            if let Some(nc) = line
                                .descendants()
                                .find(|n| n.has_tag_name("NoteColumn"))
                            {
                                let note_str = direct_text(nc, "Note").unwrap_or("---").trim();
                                let inst_str = direct_text(nc, "Instrument").unwrap_or("..").trim();
                                let vol_str = direct_text(nc, "Volume").unwrap_or("..").trim();

                                let note_val = parse_xrns_note(note_str);
                                let inst_val = usize::from_str_radix(inst_str, 16).ok();
                                let vol_val = usize::from_str_radix(vol_str, 16)
                                    .ok()
                                    .map(|v| (v as f32 / 128.0).clamp(0.0, 1.0));

                                let disp_note = if note_str.is_empty() { "---" } else { note_str };
                                let disp_inst = if inst_str.is_empty() { ".." } else { inst_str };
                                let disp_vol = if vol_str.is_empty() { ".." } else { vol_str };

                                grid[row][t_idx] = XrnsCell {
                                    note: note_val,
                                    instrument: inst_val,
                                    volume: vol_val,
                                    fx: None,
                                    display: format!("{disp_note} {disp_inst} {disp_vol}"),
                                };
                            }
                        }
                    }
                }
            }
            patterns.push((num_lines, grid));
        }
    }

    // 6. Parse PatternSequence (order list)
    let mut order_list: Vec<usize> = Vec::new();
    if let Some(seq) = doc
        .root_element()
        .descendants()
        .find(|n| n.has_tag_name("SequenceEntries"))
    {
        for entry in seq
            .children()
            .filter(|n| n.has_tag_name("SequenceEntry"))
        {
            if let Some(p) = direct_text(entry, "Pattern")
                .and_then(|s| s.trim().parse::<usize>().ok())
            {
                if p < patterns.len() {
                    order_list.push(p);
                }
            }
        }
    }
    if order_list.is_empty() && !patterns.is_empty() {
        order_list.push(0);
    }

    // 7. Build linearised timeline + TrackerInfo rows
    let mut timeline = Vec::new();
    let mut view_rows = Vec::new();
    for (ord_idx, &pat_idx) in order_list.iter().enumerate() {
        let (num_lines, grid) = &patterns[pat_idx];
        for row_idx in 0..*num_lines {
            let cells = grid[row_idx].clone();
            let display_cells: Vec<String> = cells.iter().map(|c| c.display.clone()).collect();
            timeline.push(XrnsLine {
                order_idx: ord_idx,
                pattern_idx: pat_idx,
                row_idx,
                cells,
            });
            view_rows.push(TrackerRowView {
                order_idx: ord_idx,
                pattern_idx: pat_idx,
                row_idx,
                cells: display_cells,
            });
        }
    }

    let duration_secs = (timeline.len() as f64) * (60.0 / (bpm as f64 * lpb as f64));

    let song = XrnsSong {
        bpm,
        lpb,
        num_tracks,
        samples,
        timeline,
        channel_muted: vec![false; num_tracks],
        channel_solo: vec![false; num_tracks],
        channel_volume: vec![1.0; num_tracks],
        channel_pan: vec![0.0; num_tracks],
        channel_override_instr: vec![None; num_tracks],
        channel_targets: vec![ChannelTarget::Sample; num_tracks],
    };

    let info = TrackerInfo {
        title,
        format: "XRNS (Renoise)".to_string(),
        num_channels: num_tracks,
        num_instruments,
        duration_secs,
        rows: view_rows,
    };

    Ok((song, info))
}

/// Export ReBorn RB-338 patterns & synthesized instrument one-shots as a real Renoise `.xrns` file!
pub fn export_xrns(path: &Path, params: &RackParams) -> Result<String, String> {
    let file = File::create(path).map_err(|e| format!("Kunde inte skapa .xrns-fil: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ReBorn Song");

    let sr = 44_100u32;

    // 1. Render 10 real synthesized WAV samples:
    // Instrument 00: Synth #1 (C-3)
    // Instrument 01: Synth #2 (C-3)
    // Instrument 02..09: Drum #1 voices (BD..OH)
    let mut inst_names: Vec<String> = Vec::new();
    inst_names.push(format!("{} #1", params.tb303_1.model.name()));
    inst_names.push(format!("{} #2", params.tb303_2.model.name()));
    for v in 0..NUM_DRUM_VOICES {
        inst_names.push(format!("{} {}", params.tr808.model.name(), DRUM_NAMES[v]));
    }

    // Write SampleData/InstrumentXX/Sample00.wav
    let s1_wav = render_synth_oneshot_wav(&params.tb303_1, sr);
    zip.start_file("SampleData/Instrument00/Sample00.wav", opts)
        .map_err(|e| format!("ZIP-fel: {e}"))?;
    zip.write_all(&s1_wav).map_err(|e| format!("ZIP-fel: {e}"))?;

    let s2_wav = render_synth_oneshot_wav(&params.tb303_2, sr);
    zip.start_file("SampleData/Instrument01/Sample00.wav", opts)
        .map_err(|e| format!("ZIP-fel: {e}"))?;
    zip.write_all(&s2_wav).map_err(|e| format!("ZIP-fel: {e}"))?;

    for v in 0..NUM_DRUM_VOICES {
        let drum_wav = render_drum_oneshot_wav(&params.tr808, v, sr);
        let entry_name = format!("SampleData/Instrument{:02}/Sample00.wav", v + 2);
        zip.start_file(&entry_name, opts)
            .map_err(|e| format!("ZIP-fel: {e}"))?;
        zip.write_all(&drum_wav)
            .map_err(|e| format!("ZIP-fel: {e}"))?;
    }

    // 2. Build valid Renoise Song.xml (doc_version="70")
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<RenoiseSong doc_version=\"70\">\n");
    xml.push_str("  <GlobalSongData>\n");
    xml.push_str(&format!("    <BeatsPerMin>{:.0}</BeatsPerMin>\n", params.seq.bpm));
    xml.push_str("    <LinesPerBeat>4</LinesPerBeat>\n");
    xml.push_str("    <TicksPerLine>12</TicksPerLine>\n");
    xml.push_str(&format!("    <SongName>{}</SongName>\n", escape_xml(title)));
    xml.push_str("  </GlobalSongData>\n");

    // Instruments
    xml.push_str("  <Instruments>\n");
    for (idx, name) in inst_names.iter().enumerate() {
        let base_note = if idx < 2 { 36 } else { 48 }; // C-3 for synths, C-4 for drums
        xml.push_str("    <Instrument>\n");
        xml.push_str(&format!("      <Name>{}</Name>\n", escape_xml(name)));
        xml.push_str("      <SampleGenerator>\n        <Samples>\n          <Sample>\n");
        xml.push_str(&format!("            <Name>{}</Name>\n", escape_xml(name)));
        xml.push_str(&format!("            <BaseNote>{base_note}</BaseNote>\n"));
        xml.push_str("            <Volume>1.0</Volume>\n");
        xml.push_str("            <LoopMode>Off</LoopMode>\n");
        xml.push_str("          </Sample>\n        </Samples>\n      </SampleGenerator>\n");
        xml.push_str("    </Instrument>\n");
    }
    xml.push_str("  </Instruments>\n");

    // 4 SequencerTracks
    xml.push_str("  <Tracks>\n");
    for tname in [
        format!("{} #1", params.tb303_1.model.name()),
        format!("{} #2", params.tb303_2.model.name()),
        params.tr808.model.name().to_string(),
        params.tr909.model.name().to_string(),
    ] {
        xml.push_str("    <SequencerTrack type=\"SequencerTrack\">\n");
        xml.push_str(&format!("      <Name>{}</Name>\n", escape_xml(&tname)));
        xml.push_str("      <NumberOfVisibleNoteColumns>1</NumberOfVisibleNoteColumns>\n");
        xml.push_str("    </SequencerTrack>\n");
    }
    xml.push_str("    <SequencerMasterTrack type=\"SequencerMasterTrack\">\n      <Name>Master</Name>\n    </SequencerMasterTrack>\n");
    xml.push_str("  </Tracks>\n");

    // PatternPool (all 8 ReBorn patterns A1..B4)
    xml.push_str("  <PatternPool>\n    <Patterns>\n");
    for p_idx in 0..NUM_PATTERNS {
        let pat = &params.seq.patterns[p_idx];
        xml.push_str("      <Pattern>\n");
        xml.push_str(&format!("        <NumberOfLines>{NUM_STEPS}</NumberOfLines>\n"));
        xml.push_str(&format!("        <Name>{}</Name>\n", PATTERN_NAMES[p_idx]));
        xml.push_str("        <Tracks>\n");

        // Track 0: Synth 1
        xml.push_str("          <PatternTrack type=\"PatternTrack\">\n            <Lines>\n");
        for row in 0..NUM_STEPS {
            let s = pat.tb303_1[row];
            if s.gate {
                let n = format_reborn_xrns_note(s.note, s.octave);
                let vol = if s.accent { "7F" } else { "58" };
                xml.push_str(&format!(
                    "              <Line index=\"{row}\"><NoteColumns><NoteColumn><Note>{n}</Note><Instrument>00</Instrument><Volume>{vol}</Volume></NoteColumn></NoteColumns></Line>\n"
                ));
            }
        }
        xml.push_str("            </Lines>\n          </PatternTrack>\n");

        // Track 1: Synth 2
        xml.push_str("          <PatternTrack type=\"PatternTrack\">\n            <Lines>\n");
        for row in 0..NUM_STEPS {
            let s = pat.tb303_2[row];
            if s.gate {
                let n = format_reborn_xrns_note(s.note, s.octave);
                let vol = if s.accent { "7F" } else { "58" };
                xml.push_str(&format!(
                    "              <Line index=\"{row}\"><NoteColumns><NoteColumn><Note>{n}</Note><Instrument>01</Instrument><Volume>{vol}</Volume></NoteColumn></NoteColumns></Line>\n"
                ));
            }
        }
        xml.push_str("            </Lines>\n          </PatternTrack>\n");

        // Track 2: Drum 1 (TR-808)
        xml.push_str("          <PatternTrack type=\"PatternTrack\">\n            <Lines>\n");
        for row in 0..NUM_STEPS {
            if let Some(v) = (0..NUM_DRUM_VOICES).find(|&v| pat.tr808.steps[v][row]) {
                let vol = if pat.tr808.accent[row] { "7F" } else { "60" };
                xml.push_str(&format!(
                    "              <Line index=\"{row}\"><NoteColumns><NoteColumn><Note>C-4</Note><Instrument>{:02X}</Instrument><Volume>{vol}</Volume></NoteColumn></NoteColumns></Line>\n",
                    v + 2
                ));
            }
        }
        xml.push_str("            </Lines>\n          </PatternTrack>\n");

        // Track 3: Drum 2 (TR-909)
        xml.push_str("          <PatternTrack type=\"PatternTrack\">\n            <Lines>\n");
        for row in 0..NUM_STEPS {
            if let Some(v) = (0..NUM_DRUM_VOICES).find(|&v| pat.tr909.steps[v][row]) {
                let vol = if pat.tr909.accent[row] { "7F" } else { "60" };
                xml.push_str(&format!(
                    "              <Line index=\"{row}\"><NoteColumns><NoteColumn><Note>C-4</Note><Instrument>{:02X}</Instrument><Volume>{vol}</Volume></NoteColumn></NoteColumns></Line>\n",
                    v + 2
                ));
            }
        }
        xml.push_str("            </Lines>\n          </PatternTrack>\n");

        xml.push_str("        </Tracks>\n      </Pattern>\n");
    }
    xml.push_str("    </Patterns>\n  </PatternPool>\n");

    // PatternSequence
    xml.push_str("  <PatternSequence>\n    <SequenceEntries>\n");
    if !params.seq.song_bars.is_empty() {
        for bar in &params.seq.song_bars {
            xml.push_str(&format!(
                "      <SequenceEntry><Pattern>{}</Pattern></SequenceEntry>\n",
                bar[0].min(NUM_PATTERNS - 1)
            ));
        }
    } else {
        xml.push_str(&format!(
            "      <SequenceEntry><Pattern>{}</Pattern></SequenceEntry>\n",
            params.seq.current_pattern.min(NUM_PATTERNS - 1)
        ));
    }
    xml.push_str("    </SequenceEntries>\n  </PatternSequence>\n");
    xml.push_str("</RenoiseSong>\n");

    zip.start_file("Song.xml", opts)
        .map_err(|e| format!("ZIP-fel: {e}"))?;
    zip.write_all(xml.as_bytes())
        .map_err(|e| format!("ZIP-fel: {e}"))?;
    zip.finish().map_err(|e| format!("ZIP-fel: {e}"))?;

    Ok(format!("Exporterade Renoise-fil \"{title}.xrns\" (inkl. samplingar & patterns)"))
}

// === Helper functions ===

pub fn load_custom_xrns_sample(path: &Path) -> Result<(String, XrnsSample), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Kunde inte läsa ljudfil: {e}"))?;
    let lower = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower == "xi" {
        let xi = crate::dsp::sampler::decode_xi(&bytes)?;
        let name = if xi.name.is_empty() {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("XI Instrument")
                .to_string()
        } else {
            xi.name
        };
        return Ok((
            name,
            XrnsSample {
                data: xi.data,
                channels: 1,
                sample_rate: xi.sample_rate,
                base_note: 48.0, // C-4
                volume: xi.volume,
                loop_start: xi.loop_start,
                loop_end: xi.loop_end,
            },
        ));
    }
    let (data, channels, sample_rate) = if lower == "flac" {
        decode_flac(&bytes)?
    } else if lower == "wav" {
        decode_wav(&bytes)?
    } else {
        return Err("Stöder .wav, .flac och .xi (FastTracker II) instrument".to_string());
    };
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sample")
        .to_string();
    Ok((
        name,
        XrnsSample {
            data,
            channels,
            sample_rate,
            base_note: 48.0, // C-4
            volume: 1.0,
            loop_start: None,
            loop_end: None,
        },
    ))
}

pub fn format_xrns_note_str(midi: i32) -> String {
    let clamped = midi.clamp(0, 119);
    let semi = (clamped % 12) as usize;
    let oct = clamped / 12;
    format!("{}{oct}", NOTE_NAMES_XRNS[semi])
}

pub fn parse_xrns_note_public(s: &str) -> Option<i32> {
    parse_xrns_note(s)
}

/// Create a brand-new blank Renoise `.xrns` song with 4 channels, 64 rows, and 2 built-in starter samples
pub fn new_blank_xrns(bpm: f32, lpb: usize) -> (XrnsSong, TrackerInfo) {
    let sr = 44_100.0_f32;
    let num_tracks = 4usize;
    let num_rows = 64usize;

    // Generate 2 crisp starter samples (00: Synth Saw C-4, 01: Punchy Kick) so notes sound immediately
    let mut synth_pcm = Vec::with_capacity(20_000);
    let freq = 261.63_f32; // C-4
    for i in 0..20_000 {
        let t = i as f32 / sr;
        let phase = (t * freq) % 1.0;
        let env = (-t * 6.5).exp();
        synth_pcm.push((2.0 * phase - 1.0) * env * 0.75);
    }
    let mut kick_pcm = Vec::with_capacity(14_000);
    let mut ph = 0.0_f32;
    for i in 0..14_000 {
        let t = i as f32 / sr;
        let f = 50.0 + 160.0 * (-t * 34.0).exp();
        ph += f / sr;
        let env = (-t * 7.5).exp();
        kick_pcm.push(((ph * std::f32::consts::TAU).sin() * 1.6).tanh() * env);
    }

    let samples = vec![
        Some(XrnsSample {
            data: synth_pcm,
            channels: 1,
            sample_rate: sr,
            base_note: 48.0,
            volume: 1.0,
            loop_start: None,
            loop_end: None,
        }),
        Some(XrnsSample {
            data: kick_pcm,
            channels: 1,
            sample_rate: sr,
            base_note: 48.0,
            volume: 1.0,
            loop_start: None,
            loop_end: None,
        }),
    ];

    let mut timeline = Vec::with_capacity(num_rows);
    let mut rows = Vec::with_capacity(num_rows);
    for r in 0..num_rows {
        timeline.push(XrnsLine {
            order_idx: 0,
            pattern_idx: 0,
            row_idx: r,
            cells: vec![XrnsCell::default(); num_tracks],
        });
        rows.push(TrackerRowView {
            order_idx: 0,
            pattern_idx: 0,
            row_idx: r,
            cells: vec!["--- .. ..".to_string(); num_tracks],
        });
    }

    let song = XrnsSong {
        bpm,
        lpb,
        num_tracks,
        samples,
        timeline,
        channel_muted: vec![false; num_tracks],
        channel_solo: vec![false; num_tracks],
        channel_volume: vec![1.0; num_tracks],
        channel_pan: vec![0.0; num_tracks],
        channel_override_instr: vec![None; num_tracks],
        channel_targets: vec![ChannelTarget::Sample; num_tracks],
    };
    let duration_secs = (num_rows as f64) * (60.0 / (bpm as f64 * lpb as f64));
    let info = TrackerInfo {
        title: "Ny Renoise-låt".to_string(),
        format: "XRNS (Renoise)".to_string(),
        num_channels: num_tracks,
        num_instruments: 2,
        duration_secs,
        rows,
    };
    (song, info)
}

/// Save an edited `XrnsSong` back to a standard Renoise `.xrns` ZIP file (Song.xml + SampleData WAVs)
pub fn save_edited_xrns(path: &Path, song: &XrnsSong) -> Result<String, String> {
    let file = File::create(path).map_err(|e| format!("Kunde inte skapa .xrns-fil: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Renoise Song");

    // 1. Write all sample data as WAVs
    for (i, smp_opt) in song.samples.iter().enumerate() {
        if let Some(smp) = smp_opt {
            // Downmix to mono if needed for clean WAV export
            let mono: Vec<f32> = if smp.channels >= 2 {
                smp.data
                    .chunks(smp.channels)
                    .map(|c| c.iter().sum::<f32>() / c.len() as f32)
                    .collect()
            } else {
                smp.data.clone()
            };
            let wav = encode_mono_wav_bytes(&mono, smp.sample_rate.round() as u32);
            let name = format!("SampleData/Instrument{i:02}/Sample00.wav");
            zip.start_file(&name, opts)
                .map_err(|e| format!("ZIP-fel: {e}"))?;
            zip.write_all(&wav).map_err(|e| format!("ZIP-fel: {e}"))?;
        }
    }

    // 2. Group timeline lines into sequential patterns by order_idx
    let mut order_groups: Vec<Vec<&XrnsLine>> = Vec::new();
    for line in &song.timeline {
        if let Some(last) = order_groups.last_mut() {
            if last[0].order_idx == line.order_idx {
                last.push(line);
                continue;
            }
        }
        order_groups.push(vec![line]);
    }
    if order_groups.is_empty() {
        return Err("Låten har inga rader att spara".to_string());
    }

    // 3. Build Song.xml
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<RenoiseSong doc_version=\"70\">\n");
    xml.push_str("  <GlobalSongData>\n");
    xml.push_str(&format!("    <BeatsPerMin>{:.0}</BeatsPerMin>\n", song.bpm));
    xml.push_str(&format!("    <LinesPerBeat>{}</LinesPerBeat>\n", song.lpb));
    xml.push_str("    <TicksPerLine>12</TicksPerLine>\n");
    xml.push_str(&format!("    <SongName>{}</SongName>\n", escape_xml(title)));
    xml.push_str("  </GlobalSongData>\n");

    xml.push_str("  <Instruments>\n");
    for (i, smp_opt) in song.samples.iter().enumerate() {
        let base_note = smp_opt.as_ref().map(|s| s.base_note).unwrap_or(48.0);
        let vol = smp_opt.as_ref().map(|s| s.volume).unwrap_or(1.0);
        xml.push_str("    <Instrument>\n");
        xml.push_str(&format!("      <Name>Instrument {i:02}</Name>\n"));
        xml.push_str("      <SampleGenerator>\n        <Samples>\n          <Sample>\n");
        xml.push_str(&format!("            <Name>Sample {i:02}</Name>\n"));
        xml.push_str(&format!("            <BaseNote>{base_note:.0}</BaseNote>\n"));
        xml.push_str(&format!("            <Volume>{vol:.3}</Volume>\n"));
        xml.push_str("            <LoopMode>Off</LoopMode>\n");
        xml.push_str("          </Sample>\n        </Samples>\n      </SampleGenerator>\n");
        xml.push_str("    </Instrument>\n");
    }
    xml.push_str("  </Instruments>\n");

    xml.push_str("  <Tracks>\n");
    for ch in 0..song.num_tracks {
        xml.push_str("    <SequencerTrack type=\"SequencerTrack\">\n");
        xml.push_str(&format!("      <Name>Track {:02}</Name>\n", ch + 1));
        xml.push_str("      <NumberOfVisibleNoteColumns>1</NumberOfVisibleNoteColumns>\n");
        xml.push_str("    </SequencerTrack>\n");
    }
    xml.push_str("    <SequencerMasterTrack type=\"SequencerMasterTrack\">\n      <Name>Master</Name>\n    </SequencerMasterTrack>\n");
    xml.push_str("  </Tracks>\n");

    xml.push_str("  <PatternPool>\n    <Patterns>\n");
    for (p_idx, group) in order_groups.iter().enumerate() {
        xml.push_str("      <Pattern>\n");
        xml.push_str(&format!("        <NumberOfLines>{}</NumberOfLines>\n", group.len()));
        xml.push_str(&format!("        <Name>Pattern {p_idx:02}</Name>\n"));
        xml.push_str("        <Tracks>\n");
        for ch in 0..song.num_tracks {
            xml.push_str("          <PatternTrack type=\"PatternTrack\">\n            <Lines>\n");
            for (r_idx, line) in group.iter().enumerate() {
                if let Some(cell) = line.cells.get(ch) {
                    if let Some(note) = cell.note {
                        let note_s = if note < 0 {
                            "OFF".to_string()
                        } else {
                            format_xrns_note_str(note)
                        };
                        let inst_idx = song
                            .channel_override_instr
                            .get(ch)
                            .and_then(|o| *o)
                            .or(cell.instrument)
                            .unwrap_or(0);
                        let inst_s = if note < 0 {
                            "..".to_string()
                        } else {
                            format!("{inst_idx:02X}")
                        };
                        let vol_s = cell
                            .volume
                            .map(|v| format!("{:02X}", (v * 127.0).round() as u8))
                            .unwrap_or_else(|| "..".to_string());
                        xml.push_str(&format!(
                            "              <Line index=\"{r_idx}\"><NoteColumns><NoteColumn><Note>{note_s}</Note><Instrument>{inst_s}</Instrument><Volume>{vol_s}</Volume></NoteColumn></NoteColumns></Line>\n"
                        ));
                    }
                }
            }
            xml.push_str("            </Lines>\n          </PatternTrack>\n");
        }
        xml.push_str("        </Tracks>\n      </Pattern>\n");
    }
    xml.push_str("    </Patterns>\n  </PatternPool>\n");

    xml.push_str("  <PatternSequence>\n    <SequenceEntries>\n");
    for p_idx in 0..order_groups.len() {
        xml.push_str(&format!(
            "      <SequenceEntry><Pattern>{p_idx}</Pattern></SequenceEntry>\n"
        ));
    }
    xml.push_str("    </SequenceEntries>\n  </PatternSequence>\n");
    xml.push_str("</RenoiseSong>\n");

    zip.start_file("Song.xml", opts)
        .map_err(|e| format!("ZIP-fel: {e}"))?;
    zip.write_all(xml.as_bytes())
        .map_err(|e| format!("ZIP-fel: {e}"))?;
    zip.finish().map_err(|e| format!("ZIP-fel: {e}"))?;

    Ok(format!("Sparade Renoise-låt \"{title}.xrns\""))
}

fn find_child_text<'a>(
    root: roxmltree::Node<'a, 'a>,
    section: &str,
    tag: &str,
) -> Option<&'a str> {
    root.children()
        .find(|n| n.has_tag_name(section))
        .and_then(|sec| direct_text(sec, tag))
}

fn direct_text<'a>(parent: roxmltree::Node<'a, 'a>, tag: &str) -> Option<&'a str> {
    parent
        .children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
}

fn parse_xrns_instrument_index(path: &str) -> Option<usize> {
    // Matches SampleData/Instrument00.../Sample...
    let after = path.strip_prefix("SampleData/Instrument")?;
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok()
}

fn parse_xrns_note(s: &str) -> Option<i32> {
    if s == "OFF" {
        return Some(-1);
    }
    if s.len() != 3 || s == "---" {
        return None;
    }
    let prefix = &s[0..2];
    let oct = s[2..3].parse::<i32>().ok()?;
    let semi = NOTE_NAMES_XRNS.iter().position(|&n| n == prefix)? as i32;
    Some(oct * 12 + semi)
}

fn format_reborn_xrns_note(note: u8, octave: i8) -> String {
    let oct = (3 + octave as i32).clamp(0, 9);
    let n = NOTE_NAMES[(note % 12) as usize];
    if n.len() == 1 {
        format!("{n}-{oct}")
    } else {
        format!("{n}{oct}")
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn decode_flac(bytes: &[u8]) -> Result<(Vec<f32>, usize, f32), String> {
    let mut reader = claxon::FlacReader::new(Cursor::new(bytes))
        .map_err(|e| format!("FLAC-fel: {e}"))?;
    let info = reader.streaminfo();
    let channels = info.channels as usize;
    let sr = info.sample_rate as f32;
    let scale = (1u64 << (info.bits_per_sample.saturating_sub(1))) as f32;
    let mut out = Vec::new();
    for s in reader.samples() {
        if let Ok(v) = s {
            out.push((v as f32 / scale).clamp(-1.0, 1.0));
        }
    }
    Ok((out, channels.max(1), sr))
}

fn decode_wav(bytes: &[u8]) -> Result<(Vec<f32>, usize, f32), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Ogiltig WAV".to_string());
    }
    let mut pos = 12usize;
    let mut channels = 1usize;
    let mut sr = 44_100.0_f32;
    let mut bits = 16u16;
    let mut audio_fmt = 1u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = (pos + size).min(bytes.len());
        if id == b"fmt " && end - pos >= 16 {
            audio_fmt = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            channels = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            sr = u32::from_le_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as f32;
            bits = u16::from_le_bytes([bytes[pos + 14], bytes[pos + 15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[pos..end]);
        }
        pos = end + (size & 1);
    }

    let data = data_slice.ok_or_else(|| "Saknar data-chunk i WAV".to_string())?;
    let mut out = Vec::new();
    match (audio_fmt, bits) {
        (1, 16) => {
            for c in data.chunks_exact(2) {
                let v = i16::from_le_bytes([c[0], c[1]]);
                out.push(v as f32 / 32768.0);
            }
        }
        (1, 24) => {
            for c in data.chunks_exact(3) {
                let raw = ((c[2] as i32) << 24 | (c[1] as i32) << 16 | (c[0] as i32) << 8) >> 8;
                out.push(raw as f32 / 8_388_608.0);
            }
        }
        (3, 32) => {
            for c in data.chunks_exact(4) {
                let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                out.push(v.clamp(-1.0, 1.0));
            }
        }
        _ => return Err(format!("WAV-format stöds ej (fmt={audio_fmt}, bits={bits})")),
    }
    Ok((out, channels.max(1), sr))
}

fn encode_mono_wav_bytes(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn render_synth_oneshot_wav(params: &crate::dsp::tb303::Tb303Params, sr: u32) -> Vec<u8> {
    let mut synth = Tb303::new(sr as f32);
    synth.trigger(36.0, false, false); // C-3
    let total = (sr as f32 * 0.45) as usize;
    let rel = (sr as f32 * 0.30) as usize;
    let mut pcm = Vec::with_capacity(total);
    for i in 0..total {
        if i == rel {
            synth.release();
        }
        pcm.push(synth.process(params));
    }
    encode_mono_wav_bytes(&pcm, sr)
}

fn render_drum_oneshot_wav(
    params: &crate::dsp::drums::DrumParams,
    voice: usize,
    sr: u32,
) -> Vec<u8> {
    let mut dm = DrumMachine::new(params.model, sr as f32);
    dm.trigger(voice, false);
    let total = (sr as f32 * 0.45) as usize;
    let mut pcm = Vec::with_capacity(total);
    for _ in 0..total {
        pcm.push(dm.process(params));
    }
    encode_mono_wav_bytes(&pcm, sr)
}
