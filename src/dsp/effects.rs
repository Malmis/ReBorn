use super::fast_tanh;
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DistortionParams {
    pub amount: f32, // 0.0 .. 1.0
    pub shape: f32,  // 0.0 .. 1.0
}

impl Default for DistortionParams {
    fn default() -> Self {
        Self {
            amount: 0.45,
            shape: 0.5,
        }
    }
}

pub struct Distortion {
    z1: f32,
}

impl Distortion {
    pub fn new() -> Self {
        Self { z1: 0.0 }
    }

    pub fn process(&mut self, input: f32, params: &DistortionParams) -> f32 {
        let drive = 1.0 + params.amount * 18.0;
        let shaped = fast_tanh(input * drive + params.shape * 0.15 * input * input);
        // Gentle tone smoothing
        self.z1 = self.z1 * 0.35 + shaped * 0.65;
        self.z1 * 0.75
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DelayParams {
    pub time_ms: f32,  // 40.0 .. 800.0
    pub feedback: f32, // 0.0 .. 0.85
    pub level: f32,    // 0.0 .. 1.0
}

impl Default for DelayParams {
    fn default() -> Self {
        Self {
            time_ms: 280.0,
            feedback: 0.42,
            level: 0.55,
        }
    }
}

pub struct Delay {
    buffer: Vec<f32>,
    write_pos: usize,
    sample_rate: f32,
}

impl Delay {
    pub fn new(sample_rate: f32) -> Self {
        let max_samples = (sample_rate * 1.5) as usize;
        Self {
            buffer: vec![0.0; max_samples.max(1)],
            write_pos: 0,
            sample_rate,
        }
    }

    pub fn process(&mut self, input: f32, params: &DelayParams) -> f32 {
        let len = self.buffer.len();
        let delay_samples = ((params.time_ms * 0.001) * self.sample_rate)
            .clamp(1.0, (len - 1) as f32) as usize;
        let read_pos = (self.write_pos + len - delay_samples) % len;
        let delayed = self.buffer[read_pos];

        let fb = params.feedback.clamp(0.0, 0.88);
        self.buffer[self.write_pos] = fast_tanh(input + delayed * fb);
        self.write_pos = (self.write_pos + 1) % len;

        delayed * params.level
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PcfMode {
    Lowpass,
    Bandpass,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PcfParams {
    pub cutoff: f32,    // 0.0 .. 1.0
    pub resonance: f32, // 0.0 .. 1.0
    pub mode: PcfMode,
}

impl Default for PcfParams {
    fn default() -> Self {
        Self {
            cutoff: 0.55,
            resonance: 0.5,
            mode: PcfMode::Bandpass,
        }
    }
}

/// State-variable filter for RB-338's Pattern Controlled Filter (PCF)
pub struct PcfFilter {
    sample_rate: f32,
    low: f32,
    band: f32,
}

impl PcfFilter {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            low: 0.0,
            band: 0.0,
        }
    }

    pub fn process(&mut self, input: f32, params: &PcfParams) -> f32 {
        let cutoff_hz = 80.0 * (120.0_f32).powf(params.cutoff);
        let f = (2.0 * (PI * cutoff_hz / self.sample_rate).sin()).clamp(0.01, 0.85);
        let q = (1.0 - params.resonance * 0.88).clamp(0.1, 1.0);

        let high = input - self.low - q * self.band;
        self.band += f * high;
        self.low += f * self.band;

        match params.mode {
            PcfMode::Lowpass => fast_tanh(self.low),
            PcfMode::Bandpass => fast_tanh(self.band),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CompressorParams {
    pub enabled: bool,
    pub threshold: f32, // 0.0 .. 1.0 (maps to -30 dB .. 0 dB)
    pub ratio: f32,     // 0.0 .. 1.0 (maps to 1:1 .. 10:1)
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold: 0.45,
            ratio: 0.40,
        }
    }
}

/// Classic master bus compressor (ReBirth RB-338 COMP)
pub struct Compressor {
    env: f32,
    attack_coeff: f32,
    release_coeff: f32,
    pub gain_reduction: f32, // 0.0 .. 1.0 for meter display
}

impl Compressor {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            env: 0.0,
            attack_coeff: (-1.0 / (0.006 * sample_rate)).exp(),
            release_coeff: (-1.0 / (0.120 * sample_rate)).exp(),
            gain_reduction: 0.0,
        }
    }

    pub fn process(&mut self, input: f32, params: &CompressorParams) -> f32 {
        if !params.enabled {
            self.gain_reduction = 0.0;
            return input;
        }

        let level = input.abs();
        if level > self.env {
            self.env = self.attack_coeff * self.env + (1.0 - self.attack_coeff) * level;
        } else {
            self.env = self.release_coeff * self.env + (1.0 - self.release_coeff) * level;
        }

        // Threshold in linear amplitude (~0.08 to 1.0)
        let thresh_db = -28.0 + params.threshold * 28.0;
        let thresh_lin = 10.0_f32.powf(thresh_db / 20.0);
        let ratio = 1.0 + params.ratio * 9.0; // 1:1 to 10:1

        let gain = if self.env > thresh_lin && self.env > 1e-6 {
            let env_db = 20.0 * self.env.log10();
            let over_db = env_db - thresh_db;
            let reduced_db = over_db * (1.0 - 1.0 / ratio);
            self.gain_reduction = (reduced_db / 18.0).clamp(0.0, 1.0);
            10.0_f32.powf(-reduced_db / 20.0)
        } else {
            self.gain_reduction *= 0.995;
            1.0
        };

        // Subtle automatic makeup gain
        let makeup = 1.0 + params.ratio * (1.0 - params.threshold) * 0.65;
        fast_tanh(input * gain * makeup)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ReverbParams {
    pub enabled: bool,
    pub size: f32, // 0.0 .. 1.0
    pub mix: f32,  // 0.0 .. 1.0
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self {
            enabled: false,
            size: 0.55,
            mix: 0.30,
        }
    }
}

/// Compact 4-comb Schroeder hall reverb
pub struct Reverb {
    combs: [Vec<f32>; 4],
    pos: [usize; 4],
    lp: [f32; 4],
}

impl Reverb {
    pub fn new(sample_rate: f32) -> Self {
        let scale = sample_rate / 44_100.0;
        let lens = [
            (1116.0 * scale) as usize,
            (1188.0 * scale) as usize,
            (1277.0 * scale) as usize,
            (1356.0 * scale) as usize,
        ];
        Self {
            combs: [
                vec![0.0; lens[0].max(16)],
                vec![0.0; lens[1].max(16)],
                vec![0.0; lens[2].max(16)],
                vec![0.0; lens[3].max(16)],
            ],
            pos: [0; 4],
            lp: [0.0; 4],
        }
    }

    pub fn process(&mut self, input: f32, params: &ReverbParams) -> f32 {
        if !params.enabled {
            return input;
        }
        let fb = 0.45 + params.size.clamp(0.0, 1.0) * 0.43;
        let mut wet = 0.0;
        for i in 0..4 {
            let buf = &mut self.combs[i];
            let p = self.pos[i];
            let out = buf[p];
            self.lp[i] = out * 0.72 + self.lp[i] * 0.28;
            buf[p] = fast_tanh(input + self.lp[i] * fb);
            self.pos[i] = (p + 1) % buf.len();
            wet += out;
        }
        wet *= 0.32;
        let m = params.mix.clamp(0.0, 1.0);
        input * (1.0 - m * 0.4) + wet * m
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ModFxMode {
    Chorus,
    Phaser,
    Bitcrush,
}

impl Default for ModFxMode {
    fn default() -> Self {
        Self::Chorus
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ModFxParams {
    pub enabled: bool,
    pub mode: ModFxMode,
    pub depth: f32, // 0.0 .. 1.0
    pub rate: f32,  // 0.0 .. 1.0
}

impl Default for ModFxParams {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: ModFxMode::Chorus,
            depth: 0.50,
            rate: 0.35,
        }
    }
}

/// Multi-mode modulation & lo-fi processor (Chorus / Phaser / Bitcrusher)
pub struct ModFx {
    sample_rate: f32,
    buf: Vec<f32>,
    write_pos: usize,
    lfo_phase: f32,
    ap1: f32,
    ap2: f32,
    hold_sample: f32,
    hold_counter: u32,
}

impl ModFx {
    pub fn new(sample_rate: f32) -> Self {
        let max_len = (sample_rate * 0.06) as usize;
        Self {
            sample_rate,
            buf: vec![0.0; max_len.max(64)],
            write_pos: 0,
            lfo_phase: 0.0,
            ap1: 0.0,
            ap2: 0.0,
            hold_sample: 0.0,
            hold_counter: 0,
        }
    }

    pub fn process(&mut self, input: f32, params: &ModFxParams) -> f32 {
        if !params.enabled {
            return input;
        }

        let lfo_hz = 0.25 + params.rate * 5.5;
        self.lfo_phase = (self.lfo_phase + lfo_hz / self.sample_rate) % 1.0;
        let lfo = (self.lfo_phase * 2.0 * PI).sin();

        match params.mode {
            ModFxMode::Chorus => {
                let len = self.buf.len();
                self.buf[self.write_pos] = input;
                let base_delay = self.sample_rate * 0.015;
                let mod_delay = base_delay + lfo * (self.sample_rate * 0.008 * params.depth);
                let d = mod_delay.clamp(2.0, (len - 2) as f32) as usize;
                let read_pos = (self.write_pos + len - d) % len;
                let wet = self.buf[read_pos];
                self.write_pos = (self.write_pos + 1) % len;
                input * 0.72 + wet * (0.55 * params.depth)
            }
            ModFxMode::Phaser => {
                let a = (0.15 + (0.5 + 0.5 * lfo) * 0.65 * params.depth).clamp(0.05, 0.9);
                let y1 = -a * input + self.ap1;
                self.ap1 = input + a * y1;
                let y2 = -a * y1 + self.ap2;
                self.ap2 = y1 + a * y2;
                fast_tanh(input * 0.7 + y2 * (0.65 * params.depth))
            }
            ModFxMode::Bitcrush => {
                // Rate controls sample-rate reduction, Depth controls bit-depth quantization
                let downsample = (1.0 + params.rate * 18.0) as u32;
                self.hold_counter += 1;
                if self.hold_counter >= downsample {
                    self.hold_counter = 0;
                    let steps = 2.0_f32.powf(2.5 + (1.0 - params.depth) * 10.0);
                    self.hold_sample = (input * steps).round() / steps;
                }
                self.hold_sample
            }
        }
    }
}
