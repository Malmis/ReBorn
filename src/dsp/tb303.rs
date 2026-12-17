use super::{fast_tanh, midi_to_freq};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SynthModel {
    Tb303,
    Sh101,
    Minimoog,
    Juno106,
    FmDx,
    Sid6581,
}

impl Default for SynthModel {
    fn default() -> Self {
        Self::Tb303
    }
}

impl SynthModel {
    pub const ALL: [SynthModel; 6] = [
        SynthModel::Tb303,
        SynthModel::Sh101,
        SynthModel::Minimoog,
        SynthModel::Juno106,
        SynthModel::FmDx,
        SynthModel::Sid6581,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            SynthModel::Tb303 => "TB-303",
            SynthModel::Sh101 => "SH-101",
            SynthModel::Minimoog => "MINIMOOG",
            SynthModel::Juno106 => "JUNO-106",
            SynthModel::FmDx => "FM-DX",
            SynthModel::Sid6581 => "SID-6581",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Waveform {
    Saw,
    Square,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Tb303Params {
    #[serde(default)]
    pub model: SynthModel,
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
            model: SynthModel::Tb303,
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
    phase2: f32,
    phase3: f32,
    sub_phase: f32,
    lfo_phase: f32,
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
            phase2: 0.0,
            phase3: 0.0,
            sub_phase: 0.0,
            lfo_phase: 0.0,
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
        // Portamento / slide (~45ms time constant)
        if self.slide_active {
            let slide_coeff = (-1.0 / (0.045 * self.sample_rate)).exp();
            self.current_midi =
                self.target_midi + (self.current_midi - self.target_midi) * slide_coeff;
        } else {
            self.current_midi = self.target_midi;
        }

        let freq = midi_to_freq(self.current_midi + params.tuning);
        let dt = 1.0 / self.sample_rate;

        self.phase = (self.phase + freq * dt) % 1.0;
        self.sub_phase = (self.sub_phase + (freq * 0.5) * dt) % 1.0;
        self.lfo_phase = (self.lfo_phase + 2.6 * dt) % 1.0;

        // Envelopes
        let decay_time = 0.03 + params.decay * params.decay * 1.25;
        let filt_decay_coeff = (-1.0 / (decay_time * self.sample_rate)).exp();
        self.filt_env *= filt_decay_coeff;

        let accent_decay_coeff = (-1.0 / (0.18 * self.sample_rate)).exp();
        self.accent_env *= accent_decay_coeff;

        if self.gate_open {
            let amp_decay = (-1.0 / (0.70 * self.sample_rate)).exp();
            self.amp_env *= amp_decay;
        } else {
            let amp_release = (-1.0 / (0.018 * self.sample_rate)).exp();
            self.amp_env *= amp_release;
        }

        // Oscillator stage per selected synth model
        let osc = match params.model {
            SynthModel::Tb303 => match params.waveform {
                Waveform::Saw => 2.0 * self.phase - 1.0,
                Waveform::Square => {
                    if self.phase < 0.5 { 0.85 } else { -0.85 }
                }
            },
            // SH-101: Saw/PWM + -1 octave Sub-Oscillator
            SynthModel::Sh101 => {
                let pwm = 0.5 + 0.28 * (self.lfo_phase * 2.0 * PI).sin();
                let main_osc = match params.waveform {
                    Waveform::Saw => 2.0 * self.phase - 1.0,
                    Waveform::Square => {
                        if self.phase < pwm { 0.85 } else { -0.85 }
                    }
                };
                let sub = if self.sub_phase < 0.5 { 0.55 } else { -0.55 };
                main_osc * 0.72 + sub * 0.48
            }
            // Minimoog: 3 fat detuned oscillators (main + detuned +5/-5 cents + -1 oct sub)
            SynthModel::Minimoog => {
                self.phase2 = (self.phase2 + (freq * 1.0045) * dt) % 1.0;
                self.phase3 = (self.phase3 + (freq * 0.9955) * dt) % 1.0;
                let (o1, o2, o3) = match params.waveform {
                    Waveform::Saw => (
                        2.0 * self.phase - 1.0,
                        2.0 * self.phase2 - 1.0,
                        2.0 * self.phase3 - 1.0,
                    ),
                    Waveform::Square => (
                        if self.phase < 0.5 { 0.8 } else { -0.8 },
                        if self.phase2 < 0.5 { 0.8 } else { -0.8 },
                        if self.sub_phase < 0.5 { 0.8 } else { -0.8 },
                    ),
                };
                (o1 + o2 + o3) * 0.42 + (if self.sub_phase < 0.5 { 0.35 } else { -0.35 })
            }
            // Juno-106: Classic house/techno minor-triad chord stab + warm chorus shimmer
            SynthModel::Juno106 => {
                // Root + minor 3rd (+3 semitones) + 5th (+7 semitones) with slight chorus detune
                let f2 = freq * 2.0_f32.powf(3.0 / 12.0) * (1.0 + 0.002 * (self.lfo_phase * 2.0 * PI).sin());
                let f3 = freq * 2.0_f32.powf(7.0 / 12.0) * (1.0 - 0.002 * (self.lfo_phase * 2.0 * PI).sin());
                self.phase2 = (self.phase2 + f2 * dt) % 1.0;
                self.phase3 = (self.phase3 + f3 * dt) % 1.0;
                let (o1, o2, o3) = match params.waveform {
                    Waveform::Saw => (
                        2.0 * self.phase - 1.0,
                        2.0 * self.phase2 - 1.0,
                        2.0 * self.phase3 - 1.0,
                    ),
                    Waveform::Square => (
                        if self.phase < 0.42 { 0.8 } else { -0.8 },
                        if self.phase2 < 0.50 { 0.8 } else { -0.8 },
                        if self.phase3 < 0.58 { 0.8 } else { -0.8 },
                    ),
                };
                o1 * 0.45 + o2 * 0.32 + o3 * 0.32
            }
            // FM-DX: 2-Operator FM synthesis (Saw = 2:1 rave bass, Square = 3.5:1 metallic bell)
            SynthModel::FmDx => {
                let ratio = match params.waveform {
                    Waveform::Saw => 2.0,
                    Waveform::Square => 3.5,
                };
                self.phase2 = (self.phase2 + (freq * ratio) * dt) % 1.0;
                let mod_index = (params.cutoff * 3.0 + self.filt_env * params.env_mod * 6.0)
                    * (1.0 + params.resonance * 1.2);
                let modulator = (self.phase2 * 2.0 * PI).sin() * mod_index;
                (self.phase * 2.0 * PI + modulator).sin() * 1.15
            }
            // MOS 6581 SID (Commodore 64): PWM Pulse & gritty 8-bit Saw + Ring-Mod harmonic
            SynthModel::Sid6581 => {
                // Carrier + ring-modulator oscillator (5th above for classic C64 grit)
                self.phase2 = (self.phase2 + (freq * 1.5) * dt) % 1.0;
                let pw = (0.12
                    + 0.36 * (0.5 + 0.5 * (self.lfo_phase * 2.0 * PI).sin())
                    + self.filt_env * params.env_mod * 0.28)
                    .clamp(0.08, 0.92);
                let raw = match params.waveform {
                    Waveform::Square => {
                        let pulse = if self.phase < pw { 0.9 } else { -0.9 };
                        let ring = if self.phase2 < 0.5 { 1.0 } else { -1.0 };
                        let ring_mix = if self.accent_active { params.accent * 0.35 } else { 0.08 };
                        pulse * (1.0 - ring_mix) + (pulse * ring) * ring_mix
                    }
                    Waveform::Saw => {
                        let saw = 2.0 * self.phase - 1.0;
                        let tri = 1.0 - 4.0 * (self.phase2 - 0.5).abs();
                        let ring_mix = if self.accent_active { params.accent * 0.4 } else { 0.15 };
                        saw * (1.0 - ring_mix) + (saw * tri) * ring_mix
                    }
                };
                // Subtle 8-bit SID DAC quantization character
                (raw * 36.0).round() / 36.0
            }
        };

        // Filter stage (FM-DX bypasses heavy ladder darkening unless cutoff is low)
        let filtered = if params.model == SynthModel::FmDx {
            let fm_cut = (400.0 + params.cutoff * 9000.0).clamp(200.0, self.sample_rate * 0.42);
            let g = (PI * fm_cut / self.sample_rate).tan().min(0.85);
            let g_norm = g / (1.0 + g);
            let v1 = (osc - self.s1) * g_norm;
            self.s1 += v1;
            let y1 = self.s1;
            self.s1 += v1;
            y1
        } else {
            let base_cutoff_hz = 40.0 * (400.0_f32).powf(params.cutoff);
            let env_amount = params.env_mod * 4500.0
                + if self.accent_active {
                    params.accent * self.accent_env * 3200.0
                } else {
                    0.0
                };
            let cutoff_hz = (base_cutoff_hz + self.filt_env * env_amount)
                .clamp(30.0, self.sample_rate * 0.42);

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

            y4
        };

        // VCA with accent boost
        let accent_gain = 1.0 + params.accent * self.accent_env * 0.85;
        let drive = if params.model == SynthModel::Minimoog { 1.9 } else { 1.6 };
        let raw_out = fast_tanh(filtered * drive) * self.amp_env * accent_gain;

        // Subtle DC-blocking HPF (~25 Hz)
        let hp_coeff = 0.996;
        let hp_out = hp_coeff * (self.hp_y1 + raw_out - self.hp_x1);
        self.hp_x1 = raw_out;
        self.hp_y1 = hp_out;

        hp_out * params.volume * 0.7
    }
}
