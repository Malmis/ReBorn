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
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DrumParams {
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
    env1: f32,
    env2: f32,
    time: f32,
    accent: f32,
    filter: OnePole,
}

impl DrumVoice {
    fn new() -> Self {
        Self {
            active: false,
            phase: 0.0,
            env1: 0.0,
            env2: 0.0,
            time: 0.0,
            accent: 1.0,
            filter: OnePole::new(),
        }
    }

    fn trigger(&mut self, accent: bool) {
        self.active = true;
        self.phase = 0.0;
        self.env1 = 1.0;
        self.env2 = 1.0;
        self.time = 0.0;
        self.accent = if accent { 1.35 } else { 1.0 };
    }
}

pub struct DrumMachine {
    model: DrumModel,
    sample_rate: f32,
    voices: [DrumVoice; NUM_DRUM_VOICES],
    noise: NoiseGen,
}

impl DrumMachine {
    pub fn new(model: DrumModel, sample_rate: f32) -> Self {
        let seed = match model {
            DrumModel::Tr808 => 0x8080_1234,
            DrumModel::Tr909 => 0x9090_5678,
        };
        Self {
            model,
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

        for i in 0..NUM_DRUM_VOICES {
            if !self.voices[i].active {
                continue;
            }
            let n = self.noise.next_f32();
            let v = &mut self.voices[i];
            v.time += dt;

            let sample = match (self.model, i) {
                // 808 Bass Drum: deep subby sine with fast pitch drop
                (DrumModel::Tr808, 0) => {
                    let pitch_env = (-v.time * 28.0).exp();
                    let freq = 46.0 + 130.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 4.5).exp();
                    if amp < 0.001 {
                        v.active = false;
                    }
                    fast_tanh((v.phase * 2.0 * PI).sin() * 1.4) * amp
                }
                // 909 Bass Drum: punchy attack + click + harder body
                (DrumModel::Tr909, 0) => {
                    let pitch_env = (-v.time * 38.0).exp();
                    let freq = 52.0 + 190.0 * pitch_env;
                    v.phase += freq * dt;
                    let amp = (-v.time * 6.8).exp();
                    let click = (-v.time * 180.0).exp() * n * 0.45;
                    if amp < 0.001 {
                        v.active = false;
                    }
                    fast_tanh(((v.phase * 2.0 * PI).sin() * 1.8 + click) * 1.2) * amp
                }
                // Snare Drum (808 / 909)
                (model, 1) => {
                    let tone_freq = match model {
                        DrumModel::Tr808 => 185.0,
                        DrumModel::Tr909 => 210.0,
                    };
                    v.phase += tone_freq * dt;
                    let tone = (v.phase * 2.0 * PI).sin() * (-v.time * 18.0).exp() * 0.55;
                    v.filter.set_lowpass(
                        if model == DrumModel::Tr808 { 3800.0 } else { 5500.0 },
                        self.sample_rate,
                    );
                    let snap = v.filter.process_lp(n) * (-v.time * 14.0).exp() * 0.85;
                    let out = tone + snap;
                    if v.time > 0.35 {
                        v.active = false;
                    }
                    out
                }
                // Toms (LT=2, MT=3, HT=4)
                (model, idx @ 2..=4) => {
                    let base = match (model, idx) {
                        (DrumModel::Tr808, 2) => 75.0,
                        (DrumModel::Tr808, 3) => 110.0,
                        (DrumModel::Tr808, 4) => 155.0,
                        (DrumModel::Tr909, 2) => 85.0,
                        (DrumModel::Tr909, 3) => 125.0,
                        _ => 175.0,
                    };
                    let freq = base + base * 0.6 * (-v.time * 22.0).exp();
                    v.phase += freq * dt;
                    let amp = (-v.time * 9.0).exp();
                    if amp < 0.001 {
                        v.active = false;
                    }
                    (v.phase * 2.0 * PI).sin() * amp * 0.85
                }
                // Clap (5)
                (_, 5) => {
                    // Multi-burst envelope
                    let burst = if v.time < 0.032 {
                        let t_mod = v.time % 0.010;
                        (-t_mod * 220.0).exp()
                    } else {
                        (-((v.time - 0.032) * 14.0)).exp()
                    };
                    v.filter.set_lowpass(2400.0, self.sample_rate);
                    let bp = v.filter.process_hp(n) * 0.9;
                    if v.time > 0.35 {
                        v.active = false;
                    }
                    bp * burst * 0.95
                }
                // Closed Hi-Hat (6)
                (model, 6) => {
                    let decay = if model == DrumModel::Tr808 { 38.0 } else { 30.0 };
                    let amp = (-v.time * decay).exp();
                    v.filter.set_lowpass(6500.0, self.sample_rate);
                    let hp = v.filter.process_hp(n);
                    if amp < 0.001 {
                        v.active = false;
                    }
                    hp * amp * 0.65
                }
                // Open Hi-Hat (7)
                (model, 7) => {
                    let decay = if model == DrumModel::Tr808 { 4.2 } else { 5.2 };
                    let amp = (-v.time * decay).exp();
                    v.filter.set_lowpass(6000.0, self.sample_rate);
                    let hp = v.filter.process_hp(n);
                    if amp < 0.001 {
                        v.active = false;
                    }
                    hp * amp * 0.6
                }
                _ => 0.0,
            };

            sum += sample * params.voice_levels[i] * v.accent;
        }

        sum * params.volume * 0.65
    }
}
