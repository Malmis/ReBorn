use super::{fast_tanh, midi_to_freq};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Waveform {
    Saw,
    Square,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Tb303Params {
    pub waveform: Waveform,
    pub tuning: f32,    // -12.0 .. +12.0 semitones
    pub cutoff: f32,    // 0.0 .. 1.0
    pub resonance: f32, // 0.0 .. 1.0
    pub env_mod: f32,   // 0.0 .. 1.0
    pub decay: f32,     // 0.0 .. 1.0
    pub accent: f32,    // 0.0 .. 1.0
    pub volume: f32,    // 0.0 .. 1.0
    pub mute: bool,
    pub solo: bool,
    pub dist_send: bool,
    pub delay_send: bool,
    pub pcf_send: bool,
}

impl Default for Tb303Params {
    fn default() -> Self {
        Self {
            waveform: Waveform::Saw,
            tuning: 0.0,
            cutoff: 0.38,
            resonance: 0.65,
            env_mod: 0.62,
            decay: 0.45,
            accent: 0.7,
            volume: 0.75,
            mute: false,
            solo: false,
            dist_send: false,
            delay_send: false,
            pcf_send: false,
        }
    }
}

pub struct Tb303 {
    sample_rate: f32,
    phase: f32,
    current_midi: f32,
    target_midi: f32,
    slide_active: bool,
    gate_open: bool,
    accent_active: bool,

    // Envelopes
    amp_env: f32,
    filt_env: f32,
    accent_env: f32,

    // 4-pole ladder filter state
    s1: f32,
    s2: f32,
    s3: f32,
    s4: f32,

    // High-pass DC blocker
    hp_x1: f32,
    hp_y1: f32,
}

impl Tb303 {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            phase: 0.0,
            current_midi: 36.0,
            target_midi: 36.0,
            slide_active: false,
            gate_open: false,
            accent_active: false,
            amp_env: 0.0,
            filt_env: 0.0,
            accent_env: 0.0,
            s1: 0.0,
            s2: 0.0,
            s3: 0.0,
            s4: 0.0,
            hp_x1: 0.0,
            hp_y1: 0.0,
        }
    }

    pub fn trigger(&mut self, midi_note: f32, accent: bool, slide: bool) {
        self.target_midi = midi_note;
        self.slide_active = slide;
        self.accent_active = accent;

        if !self.gate_open || !slide {
            if !slide {
                self.current_midi = midi_note;
            }
            self.amp_env = 1.0;
            self.filt_env = 1.0;
            if accent {
                self.accent_env = 1.0;
            }
        }
        self.gate_open = true;
    }

    pub fn release(&mut self) {
        self.gate_open = false;
    }

    pub fn process(&mut self, params: &Tb303Params) -> f32 {
        // Portamento / slide (~60ms time constant)
        if self.slide_active {
            let slide_coeff = (-1.0 / (0.045 * self.sample_rate)).exp();
            self.current_midi =
                self.target_midi + (self.current_midi - self.target_midi) * slide_coeff;
        } else {
            self.current_midi = self.target_midi;
        }

        let freq = midi_to_freq(self.current_midi + params.tuning);
        let phase_inc = freq / self.sample_rate;
        self.phase += phase_inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }

        // Oscillator (Saw or Square)
        let osc = match params.waveform {
            Waveform::Saw => 2.0 * self.phase - 1.0,
            Waveform::Square => {
                if self.phase < 0.5 {
                    0.85
                } else {
                    -0.85
                }
            }
        };

        // Envelopes
        let decay_time = 0.03 + params.decay * params.decay * 1.2;
        let filt_decay_coeff = (-1.0 / (decay_time * self.sample_rate)).exp();
        self.filt_env *= filt_decay_coeff;

        let accent_decay_coeff = (-1.0 / (0.18 * self.sample_rate)).exp();
        self.accent_env *= accent_decay_coeff;

        if self.gate_open {
            let amp_decay = (-1.0 / (0.65 * self.sample_rate)).exp();
            self.amp_env *= amp_decay;
        } else {
            let amp_release = (-1.0 / (0.015 * self.sample_rate)).exp();
            self.amp_env *= amp_release;
        }

        // Filter cutoff calculation
        let base_cutoff_hz = 40.0 * (400.0_f32).powf(params.cutoff);
        let env_amount = params.env_mod * 4500.0
            + if self.accent_active {
                params.accent * self.accent_env * 3200.0
            } else {
                0.0
            };
        let cutoff_hz = (base_cutoff_hz + self.filt_env * env_amount)
            .clamp(30.0, self.sample_rate * 0.42);

        // 4-pole diode/ladder-style resonant lowpass
        let g = (PI * cutoff_hz / self.sample_rate).tan().min(0.85);
        let g_norm = g / (1.0 + g);

        let res_boost = if self.accent_active {
            params.accent * 0.12
        } else {
            0.0
        };
        let k = ((params.resonance + res_boost).clamp(0.0, 1.0)) * 3.85;

        let input = osc - k * fast_tanh(self.s4 * 1.1);
        let v1 = (input - self.s1) * g_norm;
        self.s1 += v1;
        let y1 = self.s1;
        self.s1 += v1;

        let v2 = (y1 - self.s2) * g_norm;
        self.s2 += v2;
        let y2 = self.s2;
        self.s2 += v2;

        let v3 = (y2 - self.s3) * g_norm;
        self.s3 += v3;
        let y3 = self.s3;
        self.s3 += v3;

        let v4 = (y3 - self.s4) * g_norm;
        self.s4 += v4;
        let y4 = self.s4;
        self.s4 += v4;

        // VCA with accent boost
        let accent_gain = 1.0 + params.accent * self.accent_env * 0.85;
        let raw_out = fast_tanh(y4 * 1.6) * self.amp_env * accent_gain;

        // Subtle DC-blocking HPF (~25 Hz)
        let hp_coeff = 0.996;
        let hp_out = hp_coeff * (self.hp_y1 + raw_out - self.hp_x1);
        self.hp_x1 = raw_out;
        self.hp_y1 = hp_out;

        hp_out * params.volume * 0.7
    }
}
