use mos6510::{Bus, Cpu, Model as CpuModel};
use mos6581::{Model as SidModel, Sid};
use std::path::Path;

const NOTE_NAMES: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];

#[derive(Clone, Debug, Default)]
pub struct SidVoiceView {
    pub gate: bool,
    pub note: String,
    pub waveform: String,
    pub pw_pct: u8,
    pub freq_hz: f32,
}

#[derive(Clone, Debug)]
pub struct SidMetadata {
    pub title: String,
    pub author: String,
    pub released: String,
    pub songs: usize,
    pub start_song: usize,
    pub is_ntsc: bool,
}

#[derive(Clone, Debug)]
pub struct SidTune {
    pub meta: SidMetadata,
    pub load_addr: u16,
    pub init_addr: u16,
    pub play_addr: u16,
    pub speed_flags: u32,
    pub payload: Vec<u8>,
}

fn read_be_u16(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}

fn read_be_u32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_latin1_str(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    b[..end]
        .iter()
        .map(|&c| if c >= 0x20 { c as char } else { ' ' })
        .collect::<String>()
        .trim()
        .to_string()
}

impl SidTune {
    pub fn parse(bytes: &[u8], fallback_title: &str) -> Result<Self, String> {
        if bytes.len() < 0x76 {
            return Err("Ogiltig .sid-fil (för kort header)".to_string());
        }
        let magic = &bytes[0..4];
        if magic != b"PSID" && magic != b"RSID" {
            return Err("Inte en giltig PSID/RSID-fil".to_string());
        }
        let version = read_be_u16(bytes, 0x04);
        let data_offset = read_be_u16(bytes, 0x06) as usize;
        if data_offset > bytes.len() || data_offset < 0x76 {
            return Err("Ogiltig data_offset i .sid-filen".to_string());
        }
        let mut load_addr = read_be_u16(bytes, 0x08);
        let mut init_addr = read_be_u16(bytes, 0x0A);
        let play_addr = read_be_u16(bytes, 0x0C);
        let songs = (read_be_u16(bytes, 0x0E) as usize).max(1);
        let start_song = (read_be_u16(bytes, 0x10) as usize).clamp(1, songs);
        let speed_flags = read_be_u32(bytes, 0x12);

        let raw_title = read_latin1_str(&bytes[0x16..0x36]);
        let title = if raw_title.is_empty() {
            fallback_title.to_string()
        } else {
            raw_title
        };
        let author = read_latin1_str(&bytes[0x36..0x56]);
        let released = read_latin1_str(&bytes[0x56..0x76]);

        let flags = if version >= 2 && bytes.len() >= 0x78 {
            read_be_u16(bytes, 0x76)
        } else {
            0
        };
        // Flags bits 2..3: 01 = PAL, 10 = NTSC, 11 = both (prefer PAL)
        let is_ntsc = ((flags >> 2) & 0x03) == 0b10;

        let mut payload_slice = &bytes[data_offset..];
        if load_addr == 0 {
            if payload_slice.len() < 2 {
                return Err("Saknar load-adress i .sid-payload".to_string());
            }
            load_addr = u16::from_le_bytes([payload_slice[0], payload_slice[1]]);
            payload_slice = &payload_slice[2..];
        }
        if init_addr == 0 {
            init_addr = load_addr;
        }

        Ok(Self {
            meta: SidMetadata {
                title,
                author,
                released,
                songs,
                start_song,
                is_ntsc,
            },
            load_addr,
            init_addr,
            play_addr,
            speed_flags,
            payload: payload_slice.to_vec(),
        })
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Kunde inte läsa .sid-fil: {e}"))?;
        let fallback = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("SID Tune");
        Self::parse(&bytes, fallback)
    }
}

struct C64Bus {
    ram: [u8; 65536],
    sid: Sid,
    sid_regs: [u8; 32],
    cia_timer_lo: u8,
    cia_timer_hi: u8,
    raster: u16,
    cycle_count: u64,
}

impl C64Bus {
    fn new(model: SidModel, sample_rate: f64) -> Self {
        let mut ram = [0u8; 65536];
        // Default 6510 port values ($00 = $2F, $01 = $37)
        ram[0x0000] = 0x2F;
        ram[0x0001] = 0x37;
        // Standard C64 KERNAL IRQ exit chain ($EA31 -> $EA7E -> $EA81)
        // $EA31: JMP $EA7E
        ram[0xEA31] = 0x4C;
        ram[0xEA32] = 0x7E;
        ram[0xEA33] = 0xEA;
        // $EA7E: LDA $DC0D (ack CIA1)
        ram[0xEA7E] = 0xAD;
        ram[0xEA7F] = 0x0D;
        ram[0xEA80] = 0xDC;
        // $EA81: PLA / TAY / PLA / TAX / PLA / RTI
        ram[0xEA81] = 0x68;
        ram[0xEA82] = 0xA8;
        ram[0xEA83] = 0x68;
        ram[0xEA84] = 0xAA;
        ram[0xEA85] = 0x68;
        ram[0xEA86] = 0x40;
        // $FEBC: NMI exit (PLA / TAY / PLA / TAX / PLA / RTI)
        ram[0xFEBC] = 0x68;
        ram[0xFEBD] = 0xA8;
        ram[0xFEBE] = 0x68;
        ram[0xFEBF] = 0xAA;
        ram[0xFEC0] = 0x68;
        ram[0xFEC1] = 0x40;
        // Default $0314/$0315 -> $EA31
        ram[0x0314] = 0x31;
        ram[0x0315] = 0xEA;
        Self {
            ram,
            sid: Sid::new(model, sample_rate),
            sid_regs: [0u8; 32],
            cia_timer_lo: 0,
            cia_timer_hi: 0,
            raster: 0,
            cycle_count: 0,
        }
    }

    fn cia_timer_cycles(&self) -> Option<u64> {
        let latch = u16::from_le_bytes([self.cia_timer_lo, self.cia_timer_hi]) as u64;
        if latch >= 2000 {
            Some(latch)
        } else {
            None
        }
    }
}

impl Bus for C64Bus {
    fn read(&mut self, addr: u16) -> u8 {
        match addr {
            0xD400..=0xD7FF => self.sid.read((addr & 0x1F) as usize),
            0xD012 => (self.raster & 0xFF) as u8,
            0xD011 => ((self.raster >> 1) & 0x80) as u8,
            0xDC04 => self.cia_timer_lo,
            0xDC05 => self.cia_timer_hi,
            0xDC0D => 0x81,
            _ => self.ram[addr as usize],
        }
    }

    fn write(&mut self, addr: u16, value: u8) {
        match addr {
            0xD400..=0xD7FF => {
                let reg = (addr & 0x1F) as usize;
                self.sid_regs[reg] = value;
                self.sid.write(reg, value);
            }
            0xDC04 => self.cia_timer_lo = value,
            0xDC05 => self.cia_timer_hi = value,
            _ => {
                self.ram[addr as usize] = value;
            }
        }
    }
}

pub struct SidPlayer {
    tune: SidTune,
    sample_rate: f64,
    model: SidModel,
    cpu: Cpu,
    bus: C64Bus,
    current_subsong: usize,
    total_samples: u64,
    halt_addr: u16,
    frame_idx: usize,
}

impl SidPlayer {
    pub fn new(tune: SidTune, sample_rate: u32) -> Self {
        let model = if tune.meta.is_ntsc {
            SidModel::Ntsc
        } else {
            SidModel::Pal
        };
        let sr = (sample_rate as f64).max(22_050.0);
        let subsong = tune.meta.start_song;
        let mut player = Self {
            tune,
            sample_rate: sr,
            model,
            cpu: Cpu::new(CpuModel::Mos6510),
            bus: C64Bus::new(model, sr),
            current_subsong: subsong,
            total_samples: 0,
            halt_addr: 0x03F0,
            frame_idx: 0,
        };
        player.select_subsong(subsong);
        player
    }

    pub fn current_subsong(&self) -> usize {
        self.current_subsong
    }

    pub fn position_seconds(&self) -> f64 {
        self.total_samples as f64 / self.sample_rate
    }

    pub fn frame_index(&self) -> usize {
        self.frame_idx
    }

    pub fn select_subsong(&mut self, subsong: usize) {
        let clamped = subsong.clamp(1, self.tune.meta.songs);
        self.current_subsong = clamped;
        self.total_samples = 0;
        self.frame_idx = 0;

        self.bus = C64Bus::new(self.model, self.sample_rate);
        self.cpu = Cpu::new(CpuModel::Mos6510);

        // Load PRG payload into 64 KB RAM
        let start = self.tune.load_addr as usize;
        let max_len = 65536usize.saturating_sub(start);
        let copy_len = self.tune.payload.len().min(max_len);
        self.bus.ram[start..start + copy_len].copy_from_slice(&self.tune.payload[..copy_len]);

        // Pick a safe halt address outside the tune's payload
        let end = start + copy_len;
        self.halt_addr = if start >= 0x0400 || end < 0x03E0 {
            0x03F0
        } else {
            0xFF80
        };
        self.bus.ram[self.halt_addr as usize] = 0xEA; // NOP

        // Run INIT routine with A = subsong - 1
        let mut dummy = Vec::new();
        self.call_routine(self.tune.init_addr, (clamped - 1) as u8, false, 200_000, &mut dummy);
    }

    fn call_routine(
        &mut self,
        addr: u16,
        a_reg: u8,
        is_irq: bool,
        max_cycles: u64,
        out: &mut Vec<f32>,
    ) -> u64 {
        if addr == 0 || addr == 0xEA31 || addr == 0xEA81 || addr == 0xFEBC {
            return 0;
        }
        if is_irq {
            // Proper 6502/6510 IRQ stack frame: PC_hi, PC_lo, P (and saved A, X, Y if KERNAL entry)
            let ret = self.halt_addr;
            self.bus.ram[0x01FF] = (ret >> 8) as u8;
            self.bus.ram[0x01FE] = (ret & 0xFF) as u8;
            self.bus.ram[0x01FD] = self.cpu.p & !0x10;
            // Also push A, X, Y below for tunes installed in $0314 that exit via JMP $EA31/$EA81
            self.bus.ram[0x01FC] = 0;
            self.bus.ram[0x01FB] = 0;
            self.bus.ram[0x01FA] = 0;
            self.cpu.s = 0xF9;
        } else {
            // Standard JSR stack frame: (halt_addr - 1) so RTS returns cleanly to halt_addr
            let ret = self.halt_addr.wrapping_sub(1);
            self.bus.ram[0x01FF] = (ret >> 8) as u8;
            self.bus.ram[0x01FE] = (ret & 0xFF) as u8;
            self.cpu.s = 0xFD;
        }
        self.cpu.a = a_reg;
        self.cpu.x = 0;
        self.cpu.y = 0;
        self.cpu.jump(addr);

        let mut cycles = 0u64;
        while cycles < max_cycles {
            self.cpu.tick(&mut self.bus);
            self.bus.sid.render_cycles(1, out);
            cycles += 1;
            self.bus.cycle_count += 1;
            if (self.bus.cycle_count & 63) == 0 {
                self.bus.raster = (self.bus.raster + 1) % 312;
            }
            if self.cpu.pc == self.halt_addr {
                break;
            }
            // If a JSR-called play routine exits via KERNAL JMP $EA31/$EA81, treat as done
            if !is_irq
                && (self.cpu.pc == 0xEA31
                    || self.cpu.pc == 0xEA7E
                    || self.cpu.pc == 0xEA81
                    || self.cpu.pc == 0xFEBC)
            {
                break;
            }
        }
        cycles
    }

    fn frame_cycles(&self) -> u64 {
        let bit_idx = (self.current_subsong - 1).min(31);
        let use_cia = (self.tune.speed_flags & (1u32 << bit_idx)) != 0;
        if use_cia {
            if let Some(cia) = self.bus.cia_timer_cycles() {
                return cia;
            }
        }
        if self.tune.meta.is_ntsc {
            17_045 // ~60 Hz NTSC
        } else {
            19_656 // ~50 Hz PAL
        }
    }

    /// Render one C64 frame (50 Hz PAL / 60 Hz NTSC or CIA speed) into `out`.
    pub fn render_frame(&mut self, out: &mut Vec<f32>) {
        out.clear();
        let target_cycles = self.frame_cycles();

        // If play_addr == 0, check RAM IRQ vector ($0314/$0315) or hardware IRQ vector ($FFFE/$FFFF)
        let (play_addr, is_irq) = if self.tune.play_addr != 0 {
            (self.tune.play_addr, false)
        } else {
            let cinv = u16::from_le_bytes([self.bus.ram[0x0314], self.bus.ram[0x0315]]);
            if cinv != 0 && cinv != 0xEA31 {
                (cinv, true)
            } else {
                let hw_irq = u16::from_le_bytes([self.bus.ram[0xFFFE], self.bus.ram[0xFFFF]]);
                (hw_irq, true)
            }
        };

        let used = self.call_routine(play_addr, 0, is_irq, target_cycles.min(18_000), out);
        let remaining = target_cycles.saturating_sub(used);
        if remaining > 0 {
            self.bus.sid.render_cycles(remaining, out);
            self.bus.cycle_count += remaining;
        }
        self.total_samples += out.len() as u64;
        self.frame_idx = self.frame_idx.wrapping_add(1);
    }

    /// Fast CPU-only frame step (no audio resampling) used to transcribe a `.sid` tune
    /// into editable 3-channel tracker patterns in milliseconds.
    pub fn step_frame_registers_only(&mut self) {
        let target_cycles = self.frame_cycles();
        let (play_addr, is_irq) = if self.tune.play_addr != 0 {
            (self.tune.play_addr, false)
        } else {
            let cinv = u16::from_le_bytes([self.bus.ram[0x0314], self.bus.ram[0x0315]]);
            if cinv != 0 && cinv != 0xEA31 {
                (cinv, true)
            } else {
                let hw_irq = u16::from_le_bytes([self.bus.ram[0xFFFE], self.bus.ram[0xFFFF]]);
                (hw_irq, true)
            }
        };
        if play_addr == 0 || play_addr == 0xEA31 || play_addr == 0xEA81 || play_addr == 0xFEBC {
            self.frame_idx = self.frame_idx.wrapping_add(1);
            return;
        }
        if is_irq {
            let ret = self.halt_addr;
            self.bus.ram[0x01FF] = (ret >> 8) as u8;
            self.bus.ram[0x01FE] = (ret & 0xFF) as u8;
            self.bus.ram[0x01FD] = self.cpu.p & !0x10;
            self.bus.ram[0x01FC] = 0;
            self.bus.ram[0x01FB] = 0;
            self.bus.ram[0x01FA] = 0;
            self.cpu.s = 0xF9;
        } else {
            let ret = self.halt_addr.wrapping_sub(1);
            self.bus.ram[0x01FF] = (ret >> 8) as u8;
            self.bus.ram[0x01FE] = (ret & 0xFF) as u8;
            self.cpu.s = 0xFD;
        }
        self.cpu.a = 0;
        self.cpu.x = 0;
        self.cpu.y = 0;
        self.cpu.jump(play_addr);

        let max_c = target_cycles.min(18_000);
        for _ in 0..max_c {
            self.cpu.tick(&mut self.bus);
            self.bus.cycle_count += 1;
            if (self.bus.cycle_count & 63) == 0 {
                self.bus.raster = (self.bus.raster + 1) % 312;
            }
            if self.cpu.pc == self.halt_addr {
                break;
            }
            if !is_irq
                && (self.cpu.pc == 0xEA31
                    || self.cpu.pc == 0xEA7E
                    || self.cpu.pc == 0xEA81
                    || self.cpu.pc == 0xFEBC)
            {
                break;
            }
        }
        self.frame_idx = self.frame_idx.wrapping_add(1);
    }

    fn voice_raw_state(&self, v: usize) -> (bool, Option<i32>, usize) {
        let clock = self.model.clock_hz();
        let base = v * 7;
        let f_reg = u16::from_le_bytes([self.bus.sid_regs[base], self.bus.sid_regs[base + 1]]);
        let ctrl = self.bus.sid_regs[base + 4];
        let gate = (ctrl & 0x01) != 0;
        let freq_hz = (f_reg as f64 * clock / 16_777_216.0) as f32;
        let midi = if gate && freq_hz > 16.0 {
            let m = (69.0 + 12.0 * (freq_hz / 440.0).log2()).round() as i32;
            Some(m.clamp(0, 119))
        } else {
            None
        };
        // Instrument index: 0 = Pulse, 1 = Saw, 2 = Tri, 3 = Noise
        let inst = if (ctrl & 0x80) != 0 {
            3
        } else if (ctrl & 0x40) != 0 {
            0
        } else if (ctrl & 0x20) != 0 {
            1
        } else {
            2
        };
        (gate, midi, inst)
    }

    /// Snapshot the live 3 SID voices (note name, waveform, pulse width, gate) for UI display.
    pub fn voice_views(&self) -> [SidVoiceView; 3] {
        let clock = self.model.clock_hz();
        let mut views = [
            SidVoiceView::default(),
            SidVoiceView::default(),
            SidVoiceView::default(),
        ];
        for v in 0..3 {
            let base = v * 7;
            let f_reg = u16::from_le_bytes([self.bus.sid_regs[base], self.bus.sid_regs[base + 1]]);
            let pw = ((u16::from(self.bus.sid_regs[base + 3] & 0x0F) << 8)
                | u16::from(self.bus.sid_regs[base + 2]))
            .min(4095);
            let ctrl = self.bus.sid_regs[base + 4];
            let gate = (ctrl & 0x01) != 0;
            let freq_hz = (f_reg as f64 * clock / 16_777_216.0) as f32;
            let note = if gate && freq_hz > 16.0 {
                let midi = (69.0 + 12.0 * (freq_hz / 440.0).log2()).round() as i32;
                let clamped = midi.clamp(0, 119);
                let n = (clamped % 12) as usize;
                let oct = clamped / 12;
                format!("{}{}", NOTE_NAMES[n], oct)
            } else {
                "---".to_string()
            };
            let waveform = match ctrl & 0xF0 {
                0x80 => "NOI",
                0x40 => "PUL",
                0x20 => "SAW",
                0x10 => "TRI",
                0x60 => "P+S",
                0x50 => "P+T",
                0x30 => "S+T",
                _ => "---",
            }
            .to_string();
            views[v] = SidVoiceView {
                gate,
                note,
                waveform,
                pw_pct: ((pw as f32 / 4095.0) * 100.0).round() as u8,
                freq_hz,
            };
        }
        views
    }
}

/// Build 4 classic C64 SID waveform instruments (Pulse, Saw, Triangle, Noise) at 44.1 kHz
/// so a transcribed `.sid` song plays back with authentic chiptune sound and can be edited freely.
fn build_sid_xrns_samples() -> Vec<Option<crate::xrns::XrnsSample>> {
    use crate::xrns::XrnsSample;
    let sr = 44_100.0_f32;
    // Reference note: C-4 (MIDI 48 in Renoise -> 261.6256 Hz)
    let c4_hz = 261.6256_f32;
    let period_frames = (sr / c4_hz).round() as usize;
    let cycles = 32usize;
    let len = period_frames * cycles;

    // 0: SID Pulse (35% duty, 8-bit quantized)
    let mut pulse = Vec::with_capacity(len);
    for i in 0..len {
        let ph = (i % period_frames) as f32 / period_frames as f32;
        let v = if ph < 0.35 { 0.72 } else { -0.72 };
        pulse.push(v);
    }

    // 1: SID Sawtooth (8-bit quantized)
    let mut saw = Vec::with_capacity(len);
    for i in 0..len {
        let ph = (i % period_frames) as f32 / period_frames as f32;
        let raw = (2.0 * ph - 1.0) * 0.75;
        saw.push((raw * 32.0).round() / 32.0);
    }

    // 2: SID Triangle (warm C64 bass/lead)
    let mut tri = Vec::with_capacity(len);
    for i in 0..len {
        let ph = (i % period_frames) as f32 / period_frames as f32;
        let raw = (1.0 - 4.0 * (ph - 0.5).abs()) * 0.85;
        tri.push((raw * 32.0).round() / 32.0);
    }

    // 3: SID LFSR Noise (percussive snare/hat burst)
    let noise_len = (sr * 0.22) as usize;
    let mut noise = Vec::with_capacity(noise_len);
    let mut lfsr: u32 = 0x7F_FFFF;
    for i in 0..noise_len {
        if i % 4 == 0 {
            let b0 = ((lfsr >> 22) ^ (lfsr >> 17)) & 1;
            lfsr = ((lfsr << 1) | b0) & 0x7F_FFFF;
        }
        let env = (1.0 - i as f32 / noise_len as f32).powf(1.6);
        let sample = (((lfsr & 0xFF) as f32 / 128.0) - 1.0) * 0.8 * env;
        noise.push(sample);
    }

    vec![
        Some(XrnsSample {
            data: pulse,
            channels: 1,
            sample_rate: sr,
            base_note: 48.0,
            volume: 0.75,
            loop_start: Some(0),
            loop_end: Some(len),
        }),
        Some(XrnsSample {
            data: saw,
            channels: 1,
            sample_rate: sr,
            base_note: 48.0,
            volume: 0.75,
            loop_start: Some(0),
            loop_end: Some(len),
        }),
        Some(XrnsSample {
            data: tri,
            channels: 1,
            sample_rate: sr,
            base_note: 48.0,
            volume: 0.85,
            loop_start: Some(0),
            loop_end: Some(len),
        }),
        Some(XrnsSample {
            data: noise,
            channels: 1,
            sample_rate: sr,
            base_note: 48.0,
            volume: 0.85,
            loop_start: None,
            loop_end: None,
        }),
    ]
}

/// Offline-transcribe a C64 `.sid` subtune into a live-editable 3-channel XRNS tracker song
/// (512 rows = 8 patterns × 64 rows). Runs in ~10 ms using CPU-only frame stepping.
pub fn transcribe_sid_to_xrns(
    tune: &SidTune,
    subsong: usize,
    sample_rate: u32,
) -> (crate::xrns::XrnsSong, crate::tracker::TrackerInfo) {
    use crate::tracker::{TrackerInfo, TrackerRowView};
    use crate::xrns::{ChannelTarget, XrnsCell, XrnsLine, XrnsSong};

    let mut player = SidPlayer::new(tune.clone(), sample_rate);
    player.select_subsong(subsong);

    let frames_per_row: usize = 6; // 6 PAL frames (120 ms) = 125 BPM @ 4 LPB
    let bpm = if tune.meta.is_ntsc { 150.0_f32 } else { 125.0_f32 };
    let lpb = 4usize;
    let total_rows = 512usize; // 8 patterns of 64 rows (~61 seconds)
    let num_tracks = 3usize;

    let mut timeline = Vec::with_capacity(total_rows);
    let mut view_rows = Vec::with_capacity(total_rows);
    let mut prev_gate = [false; 3];
    let mut prev_midi: [Option<i32>; 3] = [None; 3];
    let mut prev_inst = [0usize; 3];

    for r in 0..total_rows {
        let mut cells = Vec::with_capacity(num_tracks);
        let mut row_strs = Vec::with_capacity(num_tracks);

        // Step 6 C64 frames per tracker row, watching for any gate/note trigger during the row
        let mut triggered_midi: [Option<i32>; 3] = [None; 3];
        let mut triggered_inst = [0usize; 3];
        let mut triggered_off = [false; 3];

        for _ in 0..frames_per_row {
            player.step_frame_registers_only();
            for v in 0..3 {
                let (gate, midi, inst) = player.voice_raw_state(v);
                if gate {
                    if !prev_gate[v] || midi != prev_midi[v] || inst != prev_inst[v] {
                        if let Some(m) = midi {
                            triggered_midi[v] = Some(m);
                            triggered_inst[v] = inst;
                            triggered_off[v] = false;
                        }
                    }
                } else if prev_gate[v] && triggered_midi[v].is_none() {
                    triggered_off[v] = true;
                }
                prev_gate[v] = gate;
                prev_midi[v] = midi;
                prev_inst[v] = inst;
            }
        }

        for v in 0..3 {
            if let Some(m) = triggered_midi[v] {
                // Transpose down 1 octave (-12) so C-4 in SID maps naturally to Renoise C-4
                let adj = (m - 12).clamp(0, 119);
                let inst = triggered_inst[v];
                let nstr = crate::xrns::format_xrns_note_str(adj);
                let disp = format!("{nstr} {:02X} 7F", inst);
                cells.push(XrnsCell {
                    note: Some(adj),
                    instrument: Some(inst),
                    volume: Some(0.95),
                    fx: None,
                    display: disp.clone(),
                });
                row_strs.push(disp);
            } else if triggered_off[v] {
                let disp = "OFF -- ..".to_string();
                cells.push(XrnsCell {
                    note: Some(-1),
                    instrument: None,
                    volume: None,
                    fx: None,
                    display: disp.clone(),
                });
                row_strs.push(disp);
            } else {
                cells.push(XrnsCell::default());
                row_strs.push("--- -- ..".to_string());
            }
        }

        let order_idx = r / 64;
        let row_idx = r % 64;
        timeline.push(XrnsLine {
            order_idx,
            pattern_idx: order_idx,
            row_idx,
            cells,
        });
        view_rows.push(TrackerRowView {
            order_idx,
            pattern_idx: order_idx,
            row_idx,
            cells: row_strs,
        });
    }

    let samples = build_sid_xrns_samples();
    let duration_secs = (total_rows as f64) * (60.0 / (bpm as f64 * lpb as f64));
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
        title: format!("{} (SID #{subsong})", tune.meta.title),
        format: "C64 SID -> XRNS (Redigerbar)".to_string(),
        num_channels: num_tracks,
        num_instruments: 4,
        duration_secs,
        rows: view_rows,
    };
    (song, info)
}
