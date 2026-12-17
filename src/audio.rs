use crate::dsp::drums::{DrumMachine, DrumModel, DrumParams, NUM_DRUM_VOICES};
use crate::dsp::effects::{
    Compressor, CompressorParams, Delay, DelayParams, Distortion, DistortionParams, ModFx,
    ModFxParams, PcfFilter, PcfParams, Reverb, ReverbParams,
};
use crate::dsp::fast_tanh;
use crate::dsp::sampler::{ChannelSample, SamplerVoice, SharedSamples};
use crate::dsp::tb303::{Tb303, Tb303Params};
use crate::sequencer::{ControlSnapshot, SequencerState, NUM_STEPS};
use crate::tracker::SharedTracker;
use crate::vst_host::SharedVst;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug)]
pub enum MidiEvent {
    NoteOn { channel: u8, note: u8, velocity: u8 },
    NoteOff { channel: u8 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RackParams {
    pub tb303_1: Tb303Params,
    pub tb303_2: Tb303Params,
    pub tr808: DrumParams,
    pub tr909: DrumParams,
    pub distortion: DistortionParams,
    pub delay: DelayParams,
    pub pcf: PcfParams,
    #[serde(default)]
    pub compressor: CompressorParams,
    #[serde(default)]
    pub reverb: ReverbParams,
    #[serde(default)]
    pub mod_fx: ModFxParams,
    pub seq: SequencerState,
}

impl Default for RackParams {
    fn default() -> Self {
        let mut tb303_2 = Tb303Params::default();
        tb303_2.cutoff = 0.52;
        tb303_2.resonance = 0.72;
        tb303_2.delay_send = true;

        let mut tr808 = DrumParams::default();
        tr808.model = DrumModel::Tr808;
        tr808.volume = 0.72;

        let mut tr909 = DrumParams::default();
        tr909.model = DrumModel::Tr909;
        tr909.volume = 0.85;

        Self {
            tb303_1: Tb303Params::default(),
            tb303_2,
            tr808,
            tr909,
            distortion: DistortionParams::default(),
            delay: DelayParams::default(),
            pcf: PcfParams::default(),
            compressor: CompressorParams::default(),
            reverb: ReverbParams::default(),
            mod_fx: ModFxParams::default(),
            seq: SequencerState::default(),
        }
    }
}

impl RackParams {
    pub fn capture_controls(&self) -> ControlSnapshot {
        ControlSnapshot {
            tb303_1: self.tb303_1,
            tb303_2: self.tb303_2,
            tr808: self.tr808,
            tr909: self.tr909,
            distortion: self.distortion,
            delay: self.delay,
            pcf: self.pcf,
            compressor: self.compressor,
            reverb: self.reverb,
            mod_fx: self.mod_fx,
            swing: self.seq.swing,
            master_volume: self.seq.master_volume,
        }
    }

    pub fn apply_controls(&mut self, snap: &ControlSnapshot) {
        self.tb303_1 = snap.tb303_1;
        self.tb303_2 = snap.tb303_2;
        self.tr808 = snap.tr808;
        self.tr909 = snap.tr909;
        self.distortion = snap.distortion;
        self.delay = snap.delay;
        self.pcf = snap.pcf;
        self.compressor = snap.compressor;
        self.reverb = snap.reverb;
        self.mod_fx = snap.mod_fx;
        self.seq.swing = snap.swing;
        self.seq.master_volume = snap.master_volume;
    }

    pub fn reset_controls(&mut self) {
        self.apply_controls(&ControlSnapshot::default());
    }
}

#[derive(Clone)]
pub struct AudioVisuals {
    pub master_wave: [f32; 256],
    pub channel_waves: [[f32; 128]; 4],
    pub tracker_wave: [f32; 128],
    pub channel_peaks: [f32; 4],
}

impl Default for AudioVisuals {
    fn default() -> Self {
        Self {
            master_wave: [0.0; 256],
            channel_waves: [[0.0; 128]; 4],
            tracker_wave: [0.0; 128],
            channel_peaks: [0.0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum AuditionReq {
    Synth { unit: usize, note: f32 },
    Drum { unit: usize, voice: usize },
}

pub struct SharedAudio {
    pub params: Mutex<RackParams>,
    pub current_step: AtomicUsize,
    pub current_bar: AtomicUsize,
    pub active_patterns: [AtomicUsize; 4],
    pub recorded_events: Mutex<Vec<[usize; 4]>>,
    pub recorded_automation: Mutex<Vec<ControlSnapshot>>,
    pub playback_controls: Mutex<Option<ControlSnapshot>>,
    pub midi_notes: Mutex<Vec<MidiEvent>>,
    pub midi_tracker_notes: Mutex<Vec<(u8, u8)>>, // (channel, midi_note) for Tracker step entry
    pub midi_ccs: Mutex<Vec<(u8, u8)>>,
    pub midi_led: std::sync::atomic::AtomicBool,
    pub samples: Arc<SharedSamples>,
    pub preview_req: Mutex<Option<Option<ChannelSample>>>, // Some(Some(s)) = play, Some(None) = stop
    pub audition_req: Mutex<Option<AuditionReq>>,
    pub visuals: Mutex<AudioVisuals>,
    pub peak_bits: AtomicU32,
    pub comp_gr_bits: AtomicU32,
    pub sample_rate: AtomicU32,
}

impl SharedAudio {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            params: Mutex::new(RackParams::default()),
            current_step: AtomicUsize::new(0),
            current_bar: AtomicUsize::new(0),
            active_patterns: [
                AtomicUsize::new(0),
                AtomicUsize::new(0),
                AtomicUsize::new(0),
                AtomicUsize::new(0),
            ],
            recorded_events: Mutex::new(Vec::new()),
            recorded_automation: Mutex::new(Vec::new()),
            playback_controls: Mutex::new(None),
            midi_notes: Mutex::new(Vec::new()),
            midi_tracker_notes: Mutex::new(Vec::new()),
            midi_ccs: Mutex::new(Vec::new()),
            midi_led: std::sync::atomic::AtomicBool::new(false),
            samples: SharedSamples::new(),
            preview_req: Mutex::new(None),
            audition_req: Mutex::new(None),
            visuals: Mutex::new(AudioVisuals::default()),
            peak_bits: AtomicU32::new(0.0_f32.to_bits()),
            comp_gr_bits: AtomicU32::new(0.0_f32.to_bits()),
            sample_rate: AtomicU32::new(44_100),
        })
    }

    pub fn get_sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed)
    }

    pub fn get_peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.load(Ordering::Relaxed))
    }

    pub fn get_comp_gr(&self) -> f32 {
        f32::from_bits(self.comp_gr_bits.load(Ordering::Relaxed))
    }

    /// Trigger a live one-shot audition of a `ChannelSample` (auto-releases looped samples after ~1.8 s).
    pub fn preview_sample(&self, sample: ChannelSample) {
        if let Ok(mut req) = self.preview_req.lock() {
            *req = Some(Some(sample));
        }
    }

    /// Load and audition any `.wav`, `.flac`, or `.xi` file immediately.
    pub fn preview_file(&self, path: &std::path::Path) -> Result<String, String> {
        let smp = ChannelSample::load_file(path)?;
        let name = smp.name.clone();
        self.preview_sample(smp);
        Ok(name)
    }

    pub fn stop_preview(&self) {
        if let Ok(mut req) = self.preview_req.lock() {
            *req = Some(None);
        }
    }

    /// Audition a built-in ReBorn synth (0=303A, 1=303B) or drum voice (2=808, 3=909, voice 0..8)
    /// without replacing any sound or altering patterns.
    pub fn audition_unit(&self, unit: usize, voice: usize) {
        if unit <= 1 {
            if let Some(smp) = self.samples.get_channel_sample(unit) {
                self.preview_sample(smp);
                return;
            }
            if let Ok(mut req) = self.audition_req.lock() {
                *req = Some(AuditionReq::Synth { unit, note: 48.0 });
            }
        } else if unit <= 3 {
            if voice == 0 {
                if let Some(smp) = self.samples.get_channel_sample(unit) {
                    self.preview_sample(smp);
                }
            }
            if let Ok(mut req) = self.audition_req.lock() {
                *req = Some(AuditionReq::Drum { unit, voice });
            }
        }
    }
}

pub struct AudioEngine {
    sample_rate: f32,
    tb303_1: Tb303,
    tb303_2: Tb303,
    tr808: DrumMachine,
    tr909: DrumMachine,
    distortion: Distortion,
    delay: Delay,
    pcf: PcfFilter,
    compressor: Compressor,
    reverb: Reverb,
    mod_fx: ModFx,
    samplers: [SamplerVoice; 4],
    custom_samples: [Option<ChannelSample>; 4],
    preview_voice: SamplerVoice,
    preview_sample: Option<ChannelSample>,
    preview_remaining: usize,
    audition_release_rem: [usize; 2],
    pub last_ch_out: [f32; 4],

    // Sequencer clock
    sample_counter: f64,
    step_idx: usize,
    bar_idx: usize,
    was_playing: bool,
}

impl AudioEngine {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            tb303_1: Tb303::new(sample_rate),
            tb303_2: Tb303::new(sample_rate),
            tr808: DrumMachine::new(DrumModel::Tr808, sample_rate),
            tr909: DrumMachine::new(DrumModel::Tr909, sample_rate),
            distortion: Distortion::new(),
            delay: Delay::new(sample_rate),
            pcf: PcfFilter::new(sample_rate),
            compressor: Compressor::new(sample_rate),
            reverb: Reverb::new(sample_rate),
            mod_fx: ModFx::new(sample_rate),
            samplers: [
                SamplerVoice::new(sample_rate),
                SamplerVoice::new(sample_rate),
                SamplerVoice::new(sample_rate),
                SamplerVoice::new(sample_rate),
            ],
            custom_samples: [None, None, None, None],
            preview_voice: SamplerVoice::new(sample_rate),
            preview_sample: None,
            preview_remaining: 0,
            audition_release_rem: [0, 0],
            last_ch_out: [0.0; 4],
            sample_counter: 0.0,
            step_idx: 0,
            bar_idx: 0,
            was_playing: false,
        }
    }

    pub fn handle_tracker_triggers(
        &mut self,
        triggers: [Option<crate::xrns::ModuleTrigger>; 4],
    ) {
        use crate::xrns::ModuleTrigger;
        // Unit 0: 303 A (Synth 1)
        if let Some(ev) = triggers[0] {
            match ev {
                ModuleTrigger::NoteOn { note, velocity } => {
                    self.tb303_1.trigger(note as f32, velocity >= 100, false);
                }
                ModuleTrigger::NoteOff => self.tb303_1.release(),
            }
        }
        // Unit 1: 303 B (Synth 2)
        if let Some(ev) = triggers[1] {
            match ev {
                ModuleTrigger::NoteOn { note, velocity } => {
                    self.tb303_2.trigger(note as f32, velocity >= 100, false);
                }
                ModuleTrigger::NoteOff => self.tb303_2.release(),
            }
        }
        // Unit 2: 808 (Drum 1)
        if let Some(ModuleTrigger::NoteOn { note, velocity }) = triggers[2] {
            let voice = map_tracker_note_to_drum(note);
            self.tr808.trigger(voice, velocity >= 100);
        }
        // Unit 3: 909 (Drum 2)
        if let Some(ModuleTrigger::NoteOn { note, velocity }) = triggers[3] {
            let voice = map_tracker_note_to_drum(note);
            self.tr909.trigger(voice, velocity >= 100);
        }
    }

    pub fn release_linked_synths(&mut self) {
        self.tb303_1.release();
        self.tb303_2.release();
    }

    pub fn handle_midi_event(&mut self, ev: MidiEvent) {
        match ev {
            MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            } => {
                let accent = velocity >= 100;
                match channel {
                    // Ch 1 (0): TB-303 #1
                    0 => self.tb303_1.trigger(note as f32, accent, false),
                    // Ch 2 (1): TB-303 #2
                    1 => self.tb303_2.trigger(note as f32, accent, false),
                    // Ch 10 (9): General MIDI Drums (808 & 909)
                    9 => {
                        let voice = match note {
                            35 | 36 => Some(0), // BD
                            38 | 40 => Some(1), // SD
                            41 | 43 => Some(2), // LT
                            45 | 47 => Some(3), // MT
                            48 | 50 => Some(4), // HT
                            39 => Some(5),      // CP
                            42 | 44 => Some(6), // CH
                            46 => Some(7),      // OH
                            _ => None,
                        };
                        if let Some(v) = voice {
                            self.tr808.trigger(v, accent);
                            self.tr909.trigger(v, accent);
                        }
                    }
                    // Any other channel defaults to TB-303 #1
                    _ => self.tb303_1.trigger(note as f32, accent, false),
                }
            }
            MidiEvent::NoteOff { channel } => match channel {
                1 => self.tb303_2.release(),
                9 => {}
                _ => self.tb303_1.release(),
            },
        }
    }

    /// Render one DSP sample for linked tracker modules without advancing the ReBorn step sequencer.
    pub fn process_linked_offline_sample(&mut self, params: &RackParams) -> f32 {
        let ctrl = params.capture_controls();
        self.render_dsp(&ctrl)
    }

    /// Offline render helper for WAV export (no shared atomics needed)
    pub fn process_offline_sample(&mut self, params: &RackParams, bar_out: &mut usize) -> f32 {
        if !self.was_playing {
            self.was_playing = true;
            self.step_idx = 0;
            self.bar_idx = 0;
            self.sample_counter = 0.0;
            self.trigger_step_offline(0, params);
        }

        let ctrl_for_clock = self.active_controls(params);
        let base_step_samples = (60.0 / params.seq.bpm as f64) * 0.25 * self.sample_rate as f64;
        let swing_offset = if self.step_idx % 2 == 0 {
            base_step_samples * (ctrl_for_clock.swing as f64 * 0.45)
        } else {
            -base_step_samples * (ctrl_for_clock.swing as f64 * 0.45)
        };
        let step_samples = (base_step_samples + swing_offset).max(64.0);

        self.sample_counter += 1.0;
        if self.sample_counter >= step_samples {
            self.sample_counter -= step_samples;
            self.step_idx = (self.step_idx + 1) % NUM_STEPS;
            if self.step_idx == 0 {
                self.bar_idx += 1;
            }
            self.trigger_step_offline(self.step_idx, params);
        }
        *bar_out = self.bar_idx;

        let ctrl = self.active_controls(params);
        self.render_dsp(&ctrl)
    }

    fn trigger_step_offline(&mut self, step: usize, params: &RackParams) {
        let pats = self.resolve_patterns(params);
        let s1 = params.seq.patterns[pats[0]].tb303_1[step];
        if s1.gate {
            self.tb303_1.trigger(s1.midi_note(), s1.accent, s1.slide);
        } else {
            self.tb303_1.release();
        }
        let s2 = params.seq.patterns[pats[1]].tb303_2[step];
        if s2.gate {
            self.tb303_2.trigger(s2.midi_note(), s2.accent, s2.slide);
        } else {
            self.tb303_2.release();
        }
        let p808 = &params.seq.patterns[pats[2]].tr808;
        let acc808 = p808.accent[step];
        for v in 0..NUM_DRUM_VOICES {
            if p808.steps[v][step] {
                self.tr808.trigger(v, acc808);
            }
        }
        let p909 = &params.seq.patterns[pats[3]].tr909;
        let acc909 = p909.accent[step];
        for v in 0..NUM_DRUM_VOICES {
            if p909.steps[v][step] {
                self.tr909.trigger(v, acc909);
            }
        }
    }

    fn resolve_patterns(&self, params: &RackParams) -> [usize; 4] {
        let max_p = params.seq.patterns.len() - 1;
        if params.seq.song_mode && !params.seq.recording && !params.seq.song_bars.is_empty() {
            let idx = self.bar_idx % params.seq.song_bars.len();
            let bar = params.seq.song_bars[idx];
            [
                bar[0].min(max_p),
                bar[1].min(max_p),
                bar[2].min(max_p),
                bar[3].min(max_p),
            ]
        } else {
            [
                params.seq.unit_patterns[0].min(max_p),
                params.seq.unit_patterns[1].min(max_p),
                params.seq.unit_patterns[2].min(max_p),
                params.seq.unit_patterns[3].min(max_p),
            ]
        }
    }

    fn trigger_step(&mut self, step: usize, params: &RackParams, shared: &SharedAudio) {
        let pats = self.resolve_patterns(params);
        for u in 0..4 {
            shared.active_patterns[u].store(pats[u], Ordering::Relaxed);
        }

        // TB-303 #1 (or custom CH01 sample)
        let s1 = params.seq.patterns[pats[0]].tb303_1[step];
        if s1.gate {
            if let Some(smp) = &self.custom_samples[0] {
                self.samplers[0].trigger(smp, s1.midi_note() + params.tb303_1.tuning, 36.0, s1.accent);
            } else {
                self.tb303_1.trigger(s1.midi_note(), s1.accent, s1.slide);
            }
        } else {
            self.tb303_1.release();
            self.samplers[0].release();
        }

        // TB-303 #2 (or custom CH02 sample)
        let s2 = params.seq.patterns[pats[1]].tb303_2[step];
        if s2.gate {
            if let Some(smp) = &self.custom_samples[1] {
                self.samplers[1].trigger(smp, s2.midi_note() + params.tb303_2.tuning, 36.0, s2.accent);
            } else {
                self.tb303_2.trigger(s2.midi_note(), s2.accent, s2.slide);
            }
        } else {
            self.tb303_2.release();
            self.samplers[1].release();
        }

        // TR-808 (custom CH03 sample replaces BD when loaded)
        let p808 = &params.seq.patterns[pats[2]].tr808;
        let acc808 = p808.accent[step];
        for v in 0..NUM_DRUM_VOICES {
            if p808.steps[v][step] {
                if v == 0 {
                    if let Some(smp) = &self.custom_samples[2] {
                        self.samplers[2].trigger(smp, 36.0, 36.0, acc808);
                        continue;
                    }
                }
                self.tr808.trigger(v, acc808);
            }
        }

        // TR-909 (custom CH04 sample replaces BD when loaded)
        let p909 = &params.seq.patterns[pats[3]].tr909;
        let acc909 = p909.accent[step];
        for v in 0..NUM_DRUM_VOICES {
            if p909.steps[v][step] {
                if v == 0 {
                    if let Some(smp) = &self.custom_samples[3] {
                        self.samplers[3].trigger(smp, 36.0, 36.0, acc909);
                        continue;
                    }
                }
                self.tr909.trigger(v, acc909);
            }
        }
    }

    fn record_bar_if_needed(&self, params: &RackParams, shared: &SharedAudio) {
        if params.seq.recording {
            if let Ok(mut ev) = shared.recorded_events.try_lock() {
                ev.push(params.seq.unit_patterns);
            }
        }
    }

    fn record_step_automation(&self, params: &RackParams, shared: &SharedAudio) {
        if params.seq.recording {
            if let Ok(mut auto) = shared.recorded_automation.try_lock() {
                auto.push(params.capture_controls());
            }
        }
    }

    fn active_controls(&self, params: &RackParams) -> ControlSnapshot {
        if params.seq.playing
            && params.seq.song_mode
            && !params.seq.recording
            && !params.seq.song_automation.is_empty()
        {
            let total_bars = params.seq.song_bars.len().max(1);
            let bar = self.bar_idx % total_bars;
            let global_step = bar * NUM_STEPS + self.step_idx;
            let idx = global_step.min(params.seq.song_automation.len() - 1);
            params.seq.song_automation[idx].clone()
        } else {
            params.capture_controls()
        }
    }

    fn process_sample(&mut self, params: &RackParams, shared: &SharedAudio) -> f32 {
        if params.seq.playing {
            if !self.was_playing {
                self.was_playing = true;
                self.step_idx = 0;
                self.bar_idx = 0;
                self.sample_counter = 0.0;
                shared.current_bar.store(0, Ordering::Relaxed);
                self.record_bar_if_needed(params, shared);
                self.record_step_automation(params, shared);
                self.trigger_step(0, params, shared);
                shared.current_step.store(0, Ordering::Relaxed);
                if params.seq.song_mode && !params.seq.recording && !params.seq.song_automation.is_empty() {
                    if let Ok(mut pc) = shared.playback_controls.try_lock() {
                        *pc = Some(self.active_controls(params));
                    }
                }
            }

            let ctrl_for_clock = self.active_controls(params);
            // 16th-note duration in samples, with swing on odd steps
            let base_step_samples = (60.0 / params.seq.bpm as f64) * 0.25 * self.sample_rate as f64;
            let swing_offset = if self.step_idx % 2 == 0 {
                base_step_samples * (ctrl_for_clock.swing as f64 * 0.45)
            } else {
                -base_step_samples * (ctrl_for_clock.swing as f64 * 0.45)
            };
            let step_samples = (base_step_samples + swing_offset).max(64.0);

            self.sample_counter += 1.0;
            if self.sample_counter >= step_samples {
                self.sample_counter -= step_samples;
                self.step_idx = (self.step_idx + 1) % NUM_STEPS;
                if self.step_idx == 0 {
                    if params.seq.song_mode
                        && !params.seq.recording
                        && !params.seq.song_bars.is_empty()
                    {
                        self.bar_idx = (self.bar_idx + 1) % params.seq.song_bars.len();
                    } else {
                        self.bar_idx += 1;
                    }
                    shared.current_bar.store(self.bar_idx, Ordering::Relaxed);
                    self.record_bar_if_needed(params, shared);
                }
                self.record_step_automation(params, shared);
                self.trigger_step(self.step_idx, params, shared);
                shared.current_step.store(self.step_idx, Ordering::Relaxed);
                if params.seq.song_mode && !params.seq.recording && !params.seq.song_automation.is_empty() {
                    if let Ok(mut pc) = shared.playback_controls.try_lock() {
                        *pc = Some(self.active_controls(params));
                    }
                }
            }
        } else if self.was_playing {
            self.was_playing = false;
            self.tb303_1.release();
            self.tb303_2.release();
            if let Ok(mut pc) = shared.playback_controls.try_lock() {
                *pc = None;
            }
        }

        let ctrl = self.active_controls(params);
        for u in 0..2 {
            if self.audition_release_rem[u] > 0 {
                self.audition_release_rem[u] -= 1;
                if self.audition_release_rem[u] == 0 {
                    if u == 0 {
                        self.tb303_1.release();
                    } else {
                        self.tb303_2.release();
                    }
                }
            }
        }
        let out = self.render_dsp(&ctrl);
        shared
            .comp_gr_bits
            .store(self.compressor.gain_reduction.to_bits(), Ordering::Relaxed);
        out
    }

    fn render_dsp(&mut self, ctrl: &ControlSnapshot) -> f32 {
        let any_solo =
            ctrl.tb303_1.solo || ctrl.tb303_2.solo || ctrl.tr808.solo || ctrl.tr909.solo;

        let active = |mute: bool, solo: bool| -> bool {
            if any_solo {
                solo && !mute
            } else {
                !mute
            }
        };

        let mut dry_mix = 0.0;
        let mut delay_bus = 0.0;
        let mut pcf_bus = 0.0;

        // TB-303 #1 (or custom CH01 sample)
        let mut out_303_1 = if let Some(smp) = &self.custom_samples[0] {
            self.samplers[0].process(smp, ctrl.tb303_1.volume)
        } else {
            self.tb303_1.process(&ctrl.tb303_1)
        };
        if active(ctrl.tb303_1.mute, ctrl.tb303_1.solo) {
            if ctrl.tb303_1.dist_send {
                out_303_1 = self.distortion.process(out_303_1, &ctrl.distortion);
            }
            if ctrl.tb303_1.pcf_send {
                pcf_bus += out_303_1;
            } else {
                dry_mix += out_303_1;
            }
            if ctrl.tb303_1.delay_send {
                delay_bus += out_303_1;
            }
            self.last_ch_out[0] = out_303_1;
        } else {
            self.last_ch_out[0] = 0.0;
        }

        // TB-303 #2 (or custom CH02 sample)
        let mut out_303_2 = if let Some(smp) = &self.custom_samples[1] {
            self.samplers[1].process(smp, ctrl.tb303_2.volume)
        } else {
            self.tb303_2.process(&ctrl.tb303_2)
        };
        if active(ctrl.tb303_2.mute, ctrl.tb303_2.solo) {
            if ctrl.tb303_2.dist_send {
                out_303_2 = self.distortion.process(out_303_2, &ctrl.distortion);
            }
            if ctrl.tb303_2.pcf_send {
                pcf_bus += out_303_2;
            } else {
                dry_mix += out_303_2;
            }
            if ctrl.tb303_2.delay_send {
                delay_bus += out_303_2;
            }
            self.last_ch_out[1] = out_303_2;
        } else {
            self.last_ch_out[1] = 0.0;
        }

        // TR-808 (+ custom CH03 sample if loaded)
        let mut out_808 = self.tr808.process(&ctrl.tr808);
        if let Some(smp) = &self.custom_samples[2] {
            out_808 += self.samplers[2].process(smp, ctrl.tr808.volume * ctrl.tr808.voice_levels[0]);
        }
        if active(ctrl.tr808.mute, ctrl.tr808.solo) {
            if ctrl.tr808.dist_send {
                out_808 = self.distortion.process(out_808, &ctrl.distortion);
            }
            if ctrl.tr808.pcf_send {
                pcf_bus += out_808;
            } else {
                dry_mix += out_808;
            }
            if ctrl.tr808.delay_send {
                delay_bus += out_808;
            }
            self.last_ch_out[2] = out_808;
        } else {
            self.last_ch_out[2] = 0.0;
        }

        // TR-909 (+ custom CH04 sample if loaded)
        let mut out_909 = self.tr909.process(&ctrl.tr909);
        if let Some(smp) = &self.custom_samples[3] {
            out_909 += self.samplers[3].process(smp, ctrl.tr909.volume * ctrl.tr909.voice_levels[0]);
        }
        if active(ctrl.tr909.mute, ctrl.tr909.solo) {
            if ctrl.tr909.dist_send {
                out_909 = self.distortion.process(out_909, &ctrl.distortion);
            }
            if ctrl.tr909.pcf_send {
                pcf_bus += out_909;
            } else {
                dry_mix += out_909;
            }
            if ctrl.tr909.delay_send {
                delay_bus += out_909;
            }
            self.last_ch_out[3] = out_909;
        } else {
            self.last_ch_out[3] = 0.0;
        }

        let pcf_out = self.pcf.process(pcf_bus, &ctrl.pcf);
        let delay_out = self.delay.process(delay_bus, &ctrl.delay);

        let summed = (dry_mix + pcf_out + delay_out) * ctrl.master_volume;
        let modded = self.mod_fx.process(summed, &ctrl.mod_fx);
        let reverbed = self.reverb.process(modded, &ctrl.reverb);
        let compressed = self.compressor.process(reverbed, &ctrl.compressor);
        let preview_out = if let Some(psmp) = &self.preview_sample {
            if self.preview_remaining > 0 {
                self.preview_remaining -= 1;
                if self.preview_remaining == 0 {
                    self.preview_voice.release();
                }
            }
            self.preview_voice.process(psmp, 0.85 * ctrl.master_volume)
        } else {
            0.0
        };
        fast_tanh(compressed + preview_out)
    }
}

pub fn start_audio_stream(
    shared: Arc<SharedAudio>,
    shared_tracker: Arc<SharedTracker>,
    shared_vst: Arc<SharedVst>,
) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No default audio output device found".to_string())?;

    let config = device
        .default_output_config()
        .map_err(|e| format!("Failed to get default output config: {e}"))?;

    let sample_rate_u32 = config.sample_rate().0;
    shared.sample_rate.store(sample_rate_u32, Ordering::Relaxed);
    let sample_rate = sample_rate_u32 as f32;
    let channels = config.channels() as usize;
    let mut engine = AudioEngine::new(sample_rate);
    let mut cached_params = RackParams::default();
    let mut block_l = vec![0.0_f32; 4096];
    let mut block_r = vec![0.0_f32; 4096];
    let mut tracker_was_playing = false;
    let mut vis_local = AudioVisuals::default();

    let err_fn = |err| eprintln!("Audio stream error: {err}");

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &config.into(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if let Ok(guard) = shared.params.try_lock() {
                    cached_params = guard.clone();
                }
                if let Ok(smps) = shared.samples.slots.try_lock() {
                    engine.custom_samples = smps.clone();
                }
                if let Ok(mut preq) = shared.preview_req.try_lock() {
                    if let Some(cmd) = preq.take() {
                        match cmd {
                            Some(smp) => {
                                engine.preview_voice.trigger(&smp, 48.0, 48.0, false);
                                engine.preview_remaining = (sample_rate * 1.8) as usize;
                                engine.preview_sample = Some(smp);
                            }
                            None => {
                                engine.preview_voice.release();
                                engine.preview_remaining = 0;
                            }
                        }
                    }
                }
                if let Ok(mut areq) = shared.audition_req.try_lock() {
                    if let Some(req) = areq.take() {
                        match req {
                            AuditionReq::Synth { unit, note } => {
                                let dur = (sample_rate * 0.35) as usize;
                                if unit == 0 {
                                    engine.tb303_1.trigger(note, false, false);
                                    engine.audition_release_rem[0] = dur;
                                } else if unit == 1 {
                                    engine.tb303_2.trigger(note, false, false);
                                    engine.audition_release_rem[1] = dur;
                                }
                            }
                            AuditionReq::Drum { unit, voice } => {
                                let v = voice.min(NUM_DRUM_VOICES - 1);
                                if unit == 2 {
                                    engine.tr808.trigger(v, false);
                                } else if unit == 3 {
                                    engine.tr909.trigger(v, false);
                                }
                            }
                        }
                    }
                }
                if let Ok(mut notes) = shared.midi_notes.try_lock() {
                    for ev in notes.drain(..) {
                        engine.handle_midi_event(ev);
                        match ev {
                            MidiEvent::NoteOn {
                                channel,
                                note,
                                velocity,
                            } => shared_vst.send_midi(0x90 | (channel & 0x0F), note, velocity),
                            MidiEvent::NoteOff { channel } => {
                                shared_vst.send_midi(0x80 | (channel & 0x0F), 60, 0)
                            }
                        }
                    }
                }
                let tracker_now_playing = shared_tracker.playing.load(Ordering::Relaxed);
                if tracker_was_playing && !tracker_now_playing && !cached_params.seq.playing {
                    engine.release_linked_synths();
                }
                tracker_was_playing = tracker_now_playing;

                let frames = (data.len() / channels).min(block_l.len());
                let mut ch_peaks = [0.0_f32; 4];
                for i in 0..frames {
                    let (tl, tr, trigs) = shared_tracker.pop_sample();
                    engine.handle_tracker_triggers(trigs);
                    let s = engine.process_sample(&cached_params, &shared);
                    let t_mono = (tl + tr) * 0.5 * cached_params.seq.master_volume;
                    block_l[i] = s + tl * cached_params.seq.master_volume;
                    block_r[i] = s + tr * cached_params.seq.master_volume;

                    for u in 0..4 {
                        let cv = engine.last_ch_out[u];
                        ch_peaks[u] = ch_peaks[u].max(cv.abs());
                        if frames - i <= 128 {
                            let idx = 128 - (frames - i);
                            vis_local.channel_waves[u][idx] = cv;
                        }
                    }
                    if frames - i <= 128 {
                        let idx = 128 - (frames - i);
                        vis_local.tracker_wave[idx] = t_mono;
                    }
                }
                shared_vst.process_block(&mut block_l[..frames], &mut block_r[..frames]);

                let mut peak = 0.0_f32;
                for (i, frame) in data.chunks_mut(channels).take(frames).enumerate() {
                    let out_l = fast_tanh(block_l[i]);
                    let out_r = fast_tanh(block_r[i]);
                    let mono = (out_l + out_r) * 0.5;
                    if frames - i <= 256 {
                        let idx = 256 - (frames - i);
                        vis_local.master_wave[idx] = mono;
                    }
                    peak = peak.max(out_l.abs()).max(out_r.abs());
                    for (ch, sample) in frame.iter_mut().enumerate() {
                        *sample = if ch % 2 == 0 { out_l } else { out_r };
                    }
                }
                vis_local.channel_peaks = ch_peaks;
                if let Ok(mut v) = shared.visuals.try_lock() {
                    *v = vis_local.clone();
                }
                shared.peak_bits.store(peak.to_bits(), Ordering::Relaxed);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            &config.into(),
            move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                if let Ok(guard) = shared.params.try_lock() {
                    cached_params = guard.clone();
                }
                if let Ok(smps) = shared.samples.slots.try_lock() {
                    engine.custom_samples = smps.clone();
                }
                if let Ok(mut preq) = shared.preview_req.try_lock() {
                    if let Some(cmd) = preq.take() {
                        match cmd {
                            Some(smp) => {
                                engine.preview_voice.trigger(&smp, 48.0, 48.0, false);
                                engine.preview_remaining = (sample_rate * 1.8) as usize;
                                engine.preview_sample = Some(smp);
                            }
                            None => {
                                engine.preview_voice.release();
                                engine.preview_remaining = 0;
                            }
                        }
                    }
                }
                if let Ok(mut areq) = shared.audition_req.try_lock() {
                    if let Some(req) = areq.take() {
                        match req {
                            AuditionReq::Synth { unit, note } => {
                                let dur = (sample_rate * 0.35) as usize;
                                if unit == 0 {
                                    engine.tb303_1.trigger(note, false, false);
                                    engine.audition_release_rem[0] = dur;
                                } else if unit == 1 {
                                    engine.tb303_2.trigger(note, false, false);
                                    engine.audition_release_rem[1] = dur;
                                }
                            }
                            AuditionReq::Drum { unit, voice } => {
                                let v = voice.min(NUM_DRUM_VOICES - 1);
                                if unit == 2 {
                                    engine.tr808.trigger(v, false);
                                } else if unit == 3 {
                                    engine.tr909.trigger(v, false);
                                }
                            }
                        }
                    }
                }
                if let Ok(mut notes) = shared.midi_notes.try_lock() {
                    for ev in notes.drain(..) {
                        engine.handle_midi_event(ev);
                        match ev {
                            MidiEvent::NoteOn {
                                channel,
                                note,
                                velocity,
                            } => shared_vst.send_midi(0x90 | (channel & 0x0F), note, velocity),
                            MidiEvent::NoteOff { channel } => {
                                shared_vst.send_midi(0x80 | (channel & 0x0F), 60, 0)
                            }
                        }
                    }
                }
                let tracker_now_playing = shared_tracker.playing.load(Ordering::Relaxed);
                if tracker_was_playing && !tracker_now_playing && !cached_params.seq.playing {
                    engine.release_linked_synths();
                }
                tracker_was_playing = tracker_now_playing;

                let frames = (data.len() / channels).min(block_l.len());
                for i in 0..frames {
                    let (tl, tr, trigs) = shared_tracker.pop_sample();
                    engine.handle_tracker_triggers(trigs);
                    let s = engine.process_sample(&cached_params, &shared);
                    block_l[i] = s + tl * cached_params.seq.master_volume;
                    block_r[i] = s + tr * cached_params.seq.master_volume;
                }
                shared_vst.process_block(&mut block_l[..frames], &mut block_r[..frames]);

                let mut peak = 0.0_f32;
                for (i, frame) in data.chunks_mut(channels).take(frames).enumerate() {
                    let out_l = fast_tanh(block_l[i]);
                    let out_r = fast_tanh(block_r[i]);
                    peak = peak.max(out_l.abs()).max(out_r.abs());
                    let vl = (out_l.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    let vr = (out_r.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    for (ch, sample) in frame.iter_mut().enumerate() {
                        *sample = if ch % 2 == 0 { vl } else { vr };
                    }
                }
                shared.peak_bits.store(peak.to_bits(), Ordering::Relaxed);
            },
            err_fn,
            None,
        ),
        fmt => return Err(format!("Unsupported sample format: {fmt:?}")),
    }
    .map_err(|e| format!("Failed to build output stream: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;

    Ok(stream)
}

/// Maps a tracker MIDI note to one of the 8 drum voices (BD, SD, LT, MT, HT, CP, CH, OH).
/// Recognizes standard General MIDI drum pitches first, and falls back to `note % 8` so any
/// note written on a drum-linked tracker channel triggers a drum hit.
fn map_tracker_note_to_drum(note: u8) -> usize {
    match note {
        35 | 36 => 0, // BD
        38 | 40 => 1, // SD
        41 | 43 => 2, // LT
        45 | 47 => 3, // MT
        48 | 50 => 4, // HT
        39 => 5,      // CP
        42 | 44 => 6, // CH
        46 => 7,      // OH
        _ => (note as usize) % NUM_DRUM_VOICES,
    }
}
