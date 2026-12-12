use crate::dsp::drums::{DrumModel, DrumParams, NUM_DRUM_VOICES};
use crate::dsp::effects::{
    CompressorParams, DelayParams, DistortionParams, ModFxParams, PcfParams, ReverbParams,
};
use crate::dsp::tb303::Tb303Params;
use serde::{Deserialize, Serialize};

pub const NUM_STEPS: usize = 16;
pub const NUM_PATTERNS: usize = 8;

pub const PATTERN_NAMES: [&str; NUM_PATTERNS] =
    ["A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4"];

pub const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Tb303Step {
    pub gate: bool,
    pub note: u8,   // 0..11
    pub octave: i8, // -1, 0, +1 (base C2 = MIDI 36)
    pub accent: bool,
    pub slide: bool,
}

impl Default for Tb303Step {
    fn default() -> Self {
        Self {
            gate: false,
            note: 0,
            octave: 0,
            accent: false,
            slide: false,
        }
    }
}

impl Tb303Step {
    pub fn midi_note(&self) -> f32 {
        (36 + (self.octave as i32) * 12 + (self.note as i32)) as f32
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DrumPattern {
    pub steps: [[bool; NUM_STEPS]; NUM_DRUM_VOICES],
    pub accent: [bool; NUM_STEPS],
}

impl Default for DrumPattern {
    fn default() -> Self {
        Self {
            steps: [[false; NUM_STEPS]; NUM_DRUM_VOICES],
            accent: [false; NUM_STEPS],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pattern {
    pub tb303_1: [Tb303Step; NUM_STEPS],
    pub tb303_2: [Tb303Step; NUM_STEPS],
    pub tr808: DrumPattern,
    pub tr909: DrumPattern,
    #[serde(default)]
    pub controls: ControlSnapshot,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            tb303_1: [Tb303Step::default(); NUM_STEPS],
            tb303_2: [Tb303Step::default(); NUM_STEPS],
            tr808: DrumPattern::default(),
            tr909: DrumPattern::default(),
            controls: ControlSnapshot::default(),
        }
    }
}

impl Pattern {
    /// Classic acid/techno demo pattern for A1
    pub fn demo_acid() -> Self {
        let mut p = Self::default();

        // TB-303 #1: classic acid bassline
        let notes_1: [(bool, u8, i8, bool, bool); 16] = [
            (true, 0, 0, true, false),   // C2 acc
            (true, 0, 0, false, false),  // C2
            (true, 0, 1, false, true),   // C3 slide
            (true, 3, 0, false, false),  // D#2
            (true, 0, 0, true, false),   // C2 acc
            (false, 0, 0, false, false), // rest
            (true, 7, 0, false, true),   // G2 slide
            (true, 10, 0, false, false), // A#2
            (true, 0, 0, true, false),   // C2 acc
            (true, 0, 0, false, false),  // C2
            (true, 0, 1, true, true),    // C3 acc slide
            (true, 7, 0, false, false),  // G2
            (true, 3, 0, false, false),  // D#2
            (true, 5, 0, false, true),   // F2 slide
            (true, 7, 0, true, false),   // G2 acc
            (false, 0, 0, false, false), // rest
        ];
        for (i, &(g, n, o, a, s)) in notes_1.iter().enumerate() {
            p.tb303_1[i] = Tb303Step {
                gate: g,
                note: n,
                octave: o,
                accent: a,
                slide: s,
            };
        }

        // TB-303 #2: higher counter-melody
        let notes_2: [(bool, u8, i8, bool, bool); 16] = [
            (false, 0, 1, false, false),
            (false, 0, 1, false, false),
            (true, 7, 1, false, false),
            (false, 0, 1, false, false),
            (false, 0, 1, false, false),
            (true, 10, 1, true, true),
            (true, 0, 1, false, false),
            (false, 0, 1, false, false),
            (false, 0, 1, false, false),
            (false, 0, 1, false, false),
            (true, 3, 1, false, false),
            (false, 0, 1, false, false),
            (true, 7, 1, true, false),
            (false, 0, 1, false, false),
            (true, 10, 1, false, true),
            (true, 0, 1, false, false),
        ];
        for (i, &(g, n, o, a, s)) in notes_2.iter().enumerate() {
            p.tb303_2[i] = Tb303Step {
                gate: g,
                note: n,
                octave: o,
                accent: a,
                slide: s,
            };
        }

        // TR-909: 4-on-the-floor kick, snare/clap on 4 & 12, offbeat open hat
        for i in [0, 4, 8, 12] {
            p.tr909.steps[0][i] = true; // BD
        }
        for i in [4, 12] {
            p.tr909.steps[1][i] = true; // SD
            p.tr909.steps[5][i] = true; // CP
        }
        for i in [2, 6, 10, 14] {
            p.tr909.steps[7][i] = true; // OH
        }
        for i in [0, 3, 8, 11, 15] {
            p.tr909.steps[6][i] = true; // CH
        }

        // TR-808: syncopated sub kick + rim/clap + hihats
        for i in [0, 10] {
            p.tr808.steps[0][i] = true; // BD
        }
        for i in [6, 14] {
            p.tr808.steps[2][i] = true; // LT
        }
        for i in [1, 5, 9, 13] {
            p.tr808.steps[6][i] = true; // CH
        }

        p
    }
}

/// Full snapshot of all rack knobs, volumes, mutes, solos, and effect settings
/// used for Reset Controls and Song Mode automation recording/playback.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlSnapshot {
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
    pub swing: f32,
    pub master_volume: f32,
}

impl Default for ControlSnapshot {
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
            swing: 0.12,
            master_volume: 0.8,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SequencerState {
    pub playing: bool,
    pub bpm: f32,
    pub swing: f32, // 0.0 .. 0.75
    pub master_volume: f32,
    pub current_pattern: usize,
    /// Per-machine active pattern: [TB-303 #1, TB-303 #2, TR-808, TR-909]
    #[serde(default)]
    pub unit_patterns: [usize; 4],
    /// When true, switching any pattern switches all 4 machines together.
    /// When false, each machine selects its own pattern independently (like real ReBirth!).
    #[serde(default)]
    pub link_patterns: bool,
    pub patterns: [Pattern; NUM_PATTERNS],
    #[serde(default)]
    pub song_mode: bool,
    #[serde(default)]
    pub recording: bool,
    /// Recorded bars: each bar stores [pat_303_1, pat_303_2, pat_808, pat_909]
    #[serde(default)]
    pub song_bars: Vec<[usize; 4]>,
    #[serde(default)]
    pub song_initial_controls: Option<ControlSnapshot>,
    #[serde(default)]
    pub song_automation: Vec<ControlSnapshot>,
}

impl Default for SequencerState {
    fn default() -> Self {
        let mut patterns = std::array::from_fn(|_| Pattern::default());
        patterns[0] = Pattern::demo_acid();
        Self {
            playing: false,
            bpm: 134.0,
            swing: 0.12,
            master_volume: 0.8,
            current_pattern: 0,
            unit_patterns: [0, 0, 0, 0],
            link_patterns: false,
            patterns,
            song_mode: false,
            recording: false,
            song_bars: Vec::new(),
            song_initial_controls: None,
            song_automation: Vec::new(),
        }
    }
}
