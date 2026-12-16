pub mod drums;
pub mod effects;
pub mod sampler;
pub mod tb303;

use std::f32::consts::PI;

#[inline]
pub fn midi_to_freq(midi: f32) -> f32 {
    440.0 * 2.0_f32.powf((midi - 69.0) / 12.0)
}

#[inline]
pub fn fast_tanh(x: f32) -> f32 {
    x.tanh()
}

/// Simple deterministic xorshift32 noise generator for drum synthesis
pub struct NoiseGen {
    state: u32,
}

impl NoiseGen {
    pub fn new(seed: u32) -> Self {
        Self {
            state: if seed == 0 { 0x1234_5678 } else { seed },
        }
    }

    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        // Map to [-1.0, 1.0]
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Simple 1-pole filter for tone shaping
#[derive(Clone, Copy)]
pub struct OnePole {
    z1: f32,
    a0: f32,
    b1: f32,
}

impl OnePole {
    pub fn new() -> Self {
        Self {
            z1: 0.0,
            a0: 1.0,
            b1: 0.0,
        }
    }

    pub fn set_lowpass(&mut self, cutoff_hz: f32, sample_rate: f32) {
        let fc = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let x = (-2.0 * PI * fc / sample_rate).exp();
        self.a0 = 1.0 - x;
        self.b1 = x;
    }

    #[inline]
    pub fn process_lp(&mut self, input: f32) -> f32 {
        self.z1 = input * self.a0 + self.z1 * self.b1;
        self.z1
    }

    #[inline]
    pub fn process_hp(&mut self, input: f32) -> f32 {
        input - self.process_lp(input)
    }
}
