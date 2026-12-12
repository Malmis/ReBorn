use super::{fast_tanh, NoiseGen, OnePole};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

pub const NUM_DRUM_VOICES: usize = 8;

pub const DRUM_NAMES: [&str; NUM_DRUM_VOICES] =
    ["BD", "SD", "LT", "MT", "HT", "CP", "CH", "OH"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DrumModel {
    Tr808,
    Tr909,
    Tr606,
    Tr707,
    Cr78,
}

impl Default for DrumModel {
    fn default() -> Self {
        Self::Tr808
    }
}

impl DrumModel {
    pub const ALL: [DrumModel; 5] = [
        DrumModel::Tr808,
        DrumModel::Tr909,
        DrumModel::Tr606,
        DrumModel::Tr707,
        DrumModel::Cr78,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            DrumModel::Tr808 => "TR-808",
            DrumModel::Tr909 => "TR-909",
            DrumModel::Tr606 => "TR-606",
            DrumModel::Tr707 => "TR-707",
            DrumModel::Cr78 => "CR-78",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DrumParams {
    #[serde(default)]
    pub model: DrumModel,
    pub volume: f32,
    pub mute: bool,
    pub solo: bool,
    pub dist_send: bool,
    pub delay_send: bool,
    pub pcf_send: bool,
    pub voice_levels: [f32; NUM_DRUM_VOICES],
}

impl Default for DrumParams {
    fn default() -> Self {
        Self {
            model: DrumModel::Tr808,
            volume: 0.8,
            mute: false,
            solo: false,
            dist_send: false,
            delay_send: false,
            pcf_send: false,
            voice_levels: [0.95, 0.85, 0.75, 0.75, 0.75, 0.80, 0.70, 0.72],
        }
    }
}

struct DrumVoice {
    active: bool,
    phase: f32,
    phase2: f32,
    time: f32,
    accent: f32,
    filter: OnePole,
}

impl DrumVoice {
    fn new() -> Self {
        Self {
            active: false,
            phase: 0.0,
            phase2: 0.0,
            time: 0.0,
            accent: 1.0,
            filter: OnePole::new(),
        }
    }

    fn trigger(&mut self, accent: bool) {
        self.active = true;
        self.phase = 0.0;
        self.phase2 = 0.0;
        self.time = 0.0;
        self.accent = if accent { 1.35 } else { 1.0 };
    }
}

pub struct DrumMachine {
    sample_rate: f32,
    voices: [DrumVoice; NUM_DRUM_VOICES],
    noise: NoiseGen,
}

impl DrumMachine {
    pub fn new(seed_model: DrumModel, sample_rate: f32) -> Self {
        let seed = match seed_model {
            DrumModel::Tr808 => 0x8080_1234,
            DrumModel::Tr909 => 0x9090_5678,
            DrumModel::Tr606 => 0x6060_2468,
            DrumModel::Tr707 => 0x7070_1357,
            DrumModel::Cr78 => 0x7878_9ABC,
        };
        Self {
            sample_rate,
            voices: [
                DrumVoice::new(),
                DrumVoice::new(),
                DrumVoice::new(),
                DrumVoice::new(),
                DrumVoice::new(),
                DrumVoice::new(),
                DrumVoice::new(),
                DrumVoice::new(),
            ],
            noise: NoiseGen::new(seed),
        }
    }

    pub fn trigger(&mut self, voice_idx: usize, accent: bool) {
        if voice_idx < NUM_DRUM_VOICES {
            self.voices[voice_idx].trigger(accent);
            // Closed hat chokes open hat
            if voice_idx == 6 {
                self.voices[7].active = false;
            }
        }
    }

    pub fn process(&mut self, params: &DrumParams) -> f32 {
        let mut sum = 0.0;
        let dt = 1.0 / self.sample_rate;
        let model = params.model;

        for i in 0..NUM_DRUM_VOICES {
            if !self.voices[i].active {
                continue;
            }
            let n = self.noise.next_f32();
            let v = &mut self.voices[i];
            v.time += dt;

            let sample = match (model, i) {
                // === BASS DRUMS (0) ===
                (DrumModel::Tr808, 0) => {
                    let pitch_env = (-v.time * 28.0).exp();
                    let freq = 46.0 + 130.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 4.5).exp();
                    if amp < 0.001 { v.active = false; }
                    fast_tanh((v.phase * 2.0 * PI).sin() * 1.4) * amp
                }
                (DrumModel::Tr909, 0) => {
                    let pitch_env = (-v.time * 38.0).exp();
                    let freq = 52.0 + 190.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 6.8).exp();
                    let click = (-v.time * 180.0).exp() * n * 0.45;
                    if amp < 0.001 { v.active = false; }
                    fast_tanh(((v.phase * 2.0 * PI).sin() * 1.8 + click) * 1.2) * amp
                }
                // TR-606: tight, punchy, slightly higher analog kick
                (DrumModel::Tr606, 0) => {
                    let pitch_env = (-v.time * 45.0).exp();
                    let freq = 58.0 + 140.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 11.0).exp();
                    if amp < 0.001 { v.active = false; }
                    fast_tanh((v.phase * 2.0 * PI).sin() * 1.65) * amp
                }
                // TR-707: snappy 80s digital electro kick with crisp attack
                (DrumModel::Tr707, 0) => {
                    let pitch_env = (-v.time * 55.0).exp();
                    let freq = 54.0 + 220.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 9.5).exp();
                    let snap = (-v.time * 240.0).exp() * n * 0.65;
                    if amp < 0.001 { v.active = false; }
                    fast_tanh(((v.phase * 2.0 * PI).sin() * 1.5 + snap) * 1.15) * amp
                }
                // CR-78: warm, soft vintage analog thump
                (DrumModel::Cr78, 0) => {
                    let pitch_env = (-v.time * 22.0).exp();
                    let freq = 62.0 + 75.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 7.5).exp();
                    if amp < 0.001 { v.active = false; }
                    (v.phase * 2.0 * PI).sin() * amp * 1.1
                }

                // === SNARE DRUMS (1) ===
                (model, 1) => {
                    let (tone_freq, lp_hz, decay, snap_lvl) = match model {
                        DrumModel::Tr808 => (185.0, 3800.0, 14.0, 0.85),
                        DrumModel::Tr909 => (210.0, 5500.0, 14.0, 0.90),
                        DrumModel::Tr606 => (240.0, 4800.0, 20.0, 0.95),
                        DrumModel::Tr707 => (195.0, 6800.0, 11.5, 1.05),
                        DrumModel::Cr78 => (165.0, 2600.0, 16.0, 0.65),
                    };
                    v.phase += tone_freq * dt;
                    let tone = (v.phase * 2.0 * PI).sin() * (-v.time * 18.0).exp() * 0.55;
                    v.filter.set_lowpass(lp_hz, self.sample_rate);
                    let snap = v.filter.process_lp(n) * (-v.time * decay).exp() * snap_lvl;
                    if v.time > 0.35 { v.active = false; }
                    fast_tanh(tone + snap)
                }

                // === TOMS (LT=2, MT=3, HT=4) ===
                (model, idx @ 2..=4) => {
                    let base = match (model, idx) {
                        (DrumModel::Tr808, 2) => 75.0,
                        (DrumModel::Tr808, 3) => 110.0,
                        (DrumModel::Tr808, 4) => 155.0,
                        (DrumModel::Tr909, 2) => 85.0,
                        (DrumModel::Tr909, 3) => 125.0,
                        (DrumModel::Tr909, 4) => 175.0,
                        (DrumModel::Tr606, 2) => 95.0,
                        (DrumModel::Tr606, 3) => 140.0,
                        (DrumModel::Tr606, 4) => 195.0,
                        (DrumModel::Tr707, 2) => 82.0,
                        (DrumModel::Tr707, 3) => 118.0,
                        (DrumModel::Tr707, 4) => 168.0,
                        (DrumModel::Cr78, 2) => 130.0, // Vintage bongos!
                        (DrumModel::Cr78, 3) => 210.0,
                        _ => 295.0,
                    };
                    let decay = if model == DrumModel::Cr78 { 14.0 } else { 9.0 };
                    let freq = base + base * 0.55 * (-v.time * 24.0).exp();
                    v.phase += freq * dt;
                    let amp = (-v.time * decay).exp();
                    if amp < 0.001 { v.active = false; }
                    (v.phase * 2.0 * PI).sin() * amp * 0.85
                }

                // === CLAP / COWBELL / RIM (5) ===
                (DrumModel::Tr707, 5) => {
                    // Iconic 707 metallic cowbell (two detuned square oscillators)
                    v.phase += 560.0 * dt;
                    v.phase2 += 845.0 * dt;
                    let sq1 = if (v.phase % 1.0) < 0.5 { 0.5 } else { -0.5 };
                    let sq2 = if (v.phase2 % 1.0) < 0.5 { 0.5 } else { -0.5 };
                    let amp = (-v.time * 12.0).exp();
                    if amp < 0.001 { v.active = false; }
                    (sq1 + sq2) * amp * 0.75
                }
                (DrumModel::Cr78, 5) => {
                    // Vintage CR-78 metallic guiro/claves
                    v.phase += 1950.0 * dt;
                    let amp = (-v.time * 32.0).exp();
                    if amp < 0.001 { v.active = false; }
                    (v.phase * 2.0 * PI).sin() * amp * 0.85
                }
                (_, 5) => {
                    // Multi-burst handclap (808 / 909 / 606)
                    let burst = if v.time < 0.032 {
                        let t_mod = v.time % 0.010;
                        (-t_mod * 220.0).exp()
                    } else {
                        (-((v.time - 0.032) * 14.0)).exp()
                    };
                    v.filter.set_lowpass(2400.0, self.sample_rate);
                    let bp = v.filter.process_hp(n) * 0.9;
                    if v.time > 0.35 { v.active = false; }
                    bp * burst * 0.95
                }

                // === CLOSED HI-HAT (6) ===
                (model, 6) => {
                    let (decay, hp_hz) = match model {
                        DrumModel::Tr808 => (38.0, 6500.0),
                        DrumModel::Tr909 => (30.0, 6800.0),
                        DrumModel::Tr606 => (42.0, 7800.0), // Sizzling 606 hat
                        DrumModel::Tr707 => (34.0, 7200.0),
                        DrumModel::Cr78 => (26.0, 5200.0),
                    };
                    let amp = (-v.time * decay).exp();
                    v.filter.set_lowpass(hp_hz, self.sample_rate);
                    let hp = v.filter.process_hp(n);
                    if amp < 0.001 { v.active = false; }
                    hp * amp * 0.68
                }

                // === OPEN HI-HAT (7) ===
                (model, 7) => {
                    let (decay, hp_hz) = match model {
                        DrumModel::Tr808 => (4.2, 6000.0),
                        DrumModel::Tr909 => (5.2, 6500.0),
                        DrumModel::Tr606 => (6.0, 7500.0),
                        DrumModel::Tr707 => (4.8, 7000.0),
                        DrumModel::Cr78 => (7.5, 4800.0),
                    };
                    let amp = (-v.time * decay).exp();
                    v.filter.set_lowpass(hp_hz, self.sample_rate);
                    let hp = v.filter.process_hp(n);
                    if amp < 0.001 { v.active = false; }
                    hp * amp * 0.62
                }
                _ => 0.0,
            };

            sum += sample * params.voice_levels[i] * v.accent;
        }

        sum * params.volume * 0.65
    }
}
