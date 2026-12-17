use crate::audio::{RackParams, SharedAudio};
use crate::dsp::drums::{DrumModel, DrumParams, DRUM_NAMES, NUM_DRUM_VOICES};
use crate::dsp::effects::{ModFxMode, PcfMode};
use crate::dsp::tb303::{SynthModel, Tb303Params, Waveform};
use crate::flp::import_flp;
use crate::knob::{arc_knob, mini_vu_bar, readout_box};
use crate::midi::MidiManager;
use crate::midi_file::{export_midi, import_midi};
use crate::rbs::{load_song, save_song};
use crate::sequencer::{
    DrumPattern, Pattern, Tb303Step, NOTE_NAMES, NUM_PATTERNS, NUM_STEPS, PATTERN_NAMES,
};
use crate::tracker::{SharedTracker, TrackerController};
use crate::vst_host::SharedVst;
use crate::wav_export::{export_mp3, export_tracker_audio, export_wav};
use crate::xrns::export_xrns;
use eframe::egui::{self, Color32, Frame, Margin, Pos2, Rect, RichText, Rounding, Stroke, Ui, Vec2};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

// Modern Obsidian Dark Palette (TerrorBirth-338 aesthetic)
const BG_APP: Color32 = Color32::from_rgb(13, 15, 20);
const BG_TOP: Color32 = Color32::from_rgb(18, 21, 28);
const BG_CARD: Color32 = Color32::from_rgb(22, 26, 35);
const BG_CARD_INNER: Color32 = Color32::from_rgb(16, 19, 26);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 44, 58);
const BTN_DARK: Color32 = Color32::from_rgb(30, 35, 46);
const BTN_ACTIVE_TAB: Color32 = Color32::from_rgb(48, 55, 72);
const TXT_MAIN: Color32 = Color32::from_rgb(232, 237, 245);
const TXT_MUTED: Color32 = Color32::from_rgb(130, 140, 160);
const INK_DARK: Color32 = Color32::from_rgb(16, 18, 24);

// 4 Signature Machine Accent Colors
const ACC_303_A: Color32 = Color32::from_rgb(255, 138, 43); // Orange
const ACC_303_B: Color32 = Color32::from_rgb(245, 197, 66); // Yellow
const ACC_808: Color32 = Color32::from_rgb(240, 82, 140);   // Magenta-Pink
const ACC_909: Color32 = Color32::from_rgb(229, 199, 158);  // Warm Sand-Cream
const ACC_RED: Color32 = Color32::from_rgb(235, 58, 58);
const ACC_GREEN: Color32 = Color32::from_rgb(62, 205, 110);
const ACC_CYAN: Color32 = Color32::from_rgb(76, 208, 238);

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainTab {
    Edit,
    Tracker,
    Song,
    Modules,
    Visual,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SoundBrowserTarget {
    RackChannel(usize), // 0 = 303 A, 1 = 303 B, 2 = 808, 3 = 909
    XrnsChannel(usize), // CH01..CH16 in MODULES
}

pub struct RebornApp {
    shared: Arc<SharedAudio>,
    params: RackParams,
    audio_error: Option<String>,
    current_file: Option<PathBuf>,
    status_text: Option<(String, bool)>,
    pattern_clipboard: Option<Pattern>,
    tb303_clipboard: Option<[Tb303Step; NUM_STEPS]>,
    drum_clipboard: Option<DrumPattern>,
    selected_unit: usize, // 0 = 303 A, 1 = 303 B, 2 = 808, 3 = 909
    main_tab: MainTab,
    gen_seed: u32,
    midi: MidiManager,
    tracker: TrackerController,
    tracker_edit_mode: bool,
    tracker_cursor_row: usize,
    tracker_cursor_ch: usize,
    tracker_edit_step: usize,
    tracker_base_oct: i8,
    vst: Arc<SharedVst>,
    show_vst_params: bool,
    xrns_selected_inst: usize,
    xrns_edit_mode: bool,
    xrns_cursor_row: usize,
    xrns_cursor_ch: usize,
    xrns_edit_step: usize,
    xrns_base_oct: i32,
    show_sound_browser: bool,
    browser_target: SoundBrowserTarget,
    browser_dir: Option<PathBuf>,
    browser_entries: Vec<(String, PathBuf, bool)>,
    browser_selected: Option<PathBuf>,
    browser_filter: String,
    browser_preview_sample: Option<crate::dsp::sampler::ChannelSample>,
    visualizer: crate::visualizer::VisualizerState,
    tracker_scope_mode: crate::visualizer::MiniScopeMode,
    xrns_fx_cmd: u8,
    xrns_fx_param: u8,
}

impl RebornApp {
    pub fn new(
        shared: Arc<SharedAudio>,
        shared_tracker: Arc<SharedTracker>,
        shared_vst: Arc<SharedVst>,
        audio_error: Option<String>,
    ) -> Self {
        let params = shared.params.lock().unwrap().clone();
        Self {
            shared,
            params,
            audio_error,
            current_file: None,
            status_text: Some((
                "Redo — välj maskin ovan, byt mellan EDIT / TRACKER / SONG / MODULES".to_string(),
                false,
            )),
            pattern_clipboard: None,
            tb303_clipboard: None,
            drum_clipboard: None,
            selected_unit: 0,
            main_tab: MainTab::Edit,
            gen_seed: 0x3380_1998,
            midi: MidiManager::new(),
            tracker: TrackerController::new(shared_tracker),
            tracker_edit_mode: true,
            tracker_cursor_row: 0,
            tracker_cursor_ch: 0,
            tracker_edit_step: 1,
            tracker_base_oct: 0,
            vst: shared_vst,
            show_vst_params: false,
            xrns_selected_inst: 0,
            xrns_edit_mode: true,
            xrns_cursor_row: 0,
            xrns_cursor_ch: 0,
            xrns_edit_step: 1,
            xrns_base_oct: 4,
            show_sound_browser: false,
            browser_target: SoundBrowserTarget::RackChannel(0),
            browser_dir: None,
            browser_entries: Vec::new(),
            browser_selected: None,
            browser_filter: String::new(),
            browser_preview_sample: None,
            visualizer: crate::visualizer::VisualizerState::default(),
            tracker_scope_mode: crate::visualizer::MiniScopeMode::Wave,
            xrns_fx_cmd: 0x0,
            xrns_fx_param: 0x37,
        }
    }

    fn sync_to_audio(&self) {
        if let Ok(mut guard) = self.shared.params.try_lock() {
            *guard = self.params.clone();
        }
    }

    fn switch_all_patterns(&mut self, target: usize) {
        let old_idx = self.params.seq.current_pattern;
        self.params.seq.patterns[old_idx].controls = self.params.capture_controls();
        self.params.seq.current_pattern = target;
        self.params.seq.unit_patterns = [target; 4];
        let next_ctrl = self.params.seq.patterns[target].controls.clone();
        self.params.apply_controls(&next_ctrl);
    }

    fn switch_unit_pattern(&mut self, unit: usize, target: usize) {
        if self.params.seq.link_patterns {
            self.switch_all_patterns(target);
            return;
        }
        let old_p = self.params.seq.unit_patterns[unit];
        if old_p == target {
            return;
        }
        match unit {
            0 => {
                self.params.seq.patterns[old_p].controls.tb303_1 = self.params.tb303_1;
                self.params.tb303_1 = self.params.seq.patterns[target].controls.tb303_1;
            }
            1 => {
                self.params.seq.patterns[old_p].controls.tb303_2 = self.params.tb303_2;
                self.params.tb303_2 = self.params.seq.patterns[target].controls.tb303_2;
            }
            2 => {
                self.params.seq.patterns[old_p].controls.tr808 = self.params.tr808;
                self.params.tr808 = self.params.seq.patterns[target].controls.tr808;
            }
            3 => {
                self.params.seq.patterns[old_p].controls.tr909 = self.params.tr909;
                self.params.tr909 = self.params.seq.patterns[target].controls.tr909;
            }
            _ => {}
        }
        self.params.seq.unit_patterns[unit] = target;
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.gen_seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.gen_seed = x;
        x
    }

    /// Generates a fresh musical acid bassline or techno drum groove on the selected unit!
    fn generate_pattern_for_selected(&mut self) {
        let u = self.selected_unit;
        let p = self.params.seq.unit_patterns[u].min(NUM_PATTERNS - 1);
        let scale: [u8; 5] = [0, 3, 5, 7, 10]; // Minor pentatonic acid scale

        match u {
            0 | 1 => {
                let mut steps = [Tb303Step::default(); NUM_STEPS];
                for i in 0..NUM_STEPS {
                    let r = self.next_rand();
                    let gate = (i % 4 == 0) || (r % 100) < 62;
                    let note = scale[(r as usize >> 4) % scale.len()];
                    let oct = match (r >> 8) % 5 {
                        0 => 1,
                        1 => -1,
                        _ => 0,
                    };
                    let accent = gate && ((r >> 12) % 4 == 0);
                    let slide = gate && ((r >> 16) % 4 == 0);
                    steps[i] = Tb303Step {
                        gate,
                        note,
                        octave: oct,
                        accent,
                        slide,
                    };
                }
                if u == 0 {
                    self.params.seq.patterns[p].tb303_1 = steps;
                } else {
                    self.params.seq.patterns[p].tb303_2 = steps;
                }
            }
            2 | 3 => {
                let mut dp = DrumPattern::default();
                for i in 0..NUM_STEPS {
                    let r = self.next_rand();
                    // 4-on-the-floor or syncopated kick
                    if i % 4 == 0 || (u == 2 && (i == 10 || i == 14) && (r % 2 == 0)) {
                        dp.steps[0][i] = true;
                    }
                    // Snare/Clap on 4 & 12
                    if i == 4 || i == 12 {
                        dp.steps[1][i] = true;
                        if r % 2 == 0 {
                            dp.steps[5][i] = true;
                        }
                    }
                    // Offbeat open hat & syncopated closed hat
                    if i % 4 == 2 {
                        dp.steps[7][i] = true;
                    } else if (r % 3) != 0 {
                        dp.steps[6][i] = true;
                    }
                    // Occasional tom groove
                    if (r >> 8) % 9 == 0 {
                        dp.steps[2 + ((r >> 12) as usize % 3)][i] = true;
                    }
                    if i % 4 == 0 {
                        dp.accent[i] = true;
                    }
                }
                if u == 2 {
                    self.params.seq.patterns[p].tr808 = dp;
                } else {
                    self.params.seq.patterns[p].tr909 = dp;
                }
            }
            _ => {}
        }
        self.status_text = Some((
            format!("Genererade nytt mönster på {}", PATTERN_NAMES[p]),
            false,
        ));
    }

    fn handle_open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Öppna ReBirth / Reborn / FL Studio / Renoise / Tracker / MIDI")
            .add_filter(
                "Alla låtformat",
                &[
                    "rbs", "reborn", "json", "flp", "mid", "midi", "rns", "xrns", "xm", "mod",
                    "s3m", "it", "sid", "dw",
                ],
            )
            .add_filter("FL Studio / Fruity Loops (.flp)", &["flp"])
            .add_filter("MIDI-filer (.mid)", &["mid", "midi"])
            .add_filter("Renoise Song (.rns, .xrns)", &["rns", "xrns"])
            .add_filter("Tracker-moduler (.xm/.mod/.s3m/.it)", &["xm", "mod", "s3m", "it", "sid", "dw"])
            .add_filter("ReBirth Song (.rbs)", &["rbs"])
            .add_filter("Reborn Song (.reborn)", &["reborn", "json"])
            .pick_file()
        {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "flp" {
                match import_flp(&path) {
                    Ok((p, msg)) => {
                        self.params = p;
                        self.current_file = None;
                        self.status_text = Some((msg, false));
                    }
                    Err(err) => self.status_text = Some((err, true)),
                }
                return;
            }
            if matches!(ext.as_str(), "mid" | "midi") {
                if self.main_tab == MainTab::Modules {
                    self.load_tracker_path(&path);
                } else {
                    match import_midi(&path) {
                        Ok((p, msg)) => {
                            self.params = p;
                            self.current_file = None;
                            self.status_text = Some((msg, false));
                        }
                        Err(err) => self.status_text = Some((err, true)),
                    }
                }
                return;
            }
            if matches!(ext.as_str(), "rns" | "xrns" | "xm" | "mod" | "s3m" | "it" | "sid" | "dw") {
                self.load_tracker_path(&path);
                return;
            }
            match load_song(&path) {
                Ok(res) => {
                    self.params = res.params;
                    let is_rbs = ext == "rbs";
                    self.current_file = if is_rbs { None } else { Some(path) };
                    self.status_text = Some((res.status_message, false));
                }
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_open_tracker_module(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Öppna Renoise / SID / Tracker / MIDI (.rns / .xrns / .sid / .mid / .xm / .mod / .it)")
            .add_filter(
                "Renoise, SID, Tracker & MIDI",
                &["rns", "xrns", "sid", "mid", "midi", "xm", "mod", "s3m", "it", "dw"],
            )
            .add_filter("Renoise Song (.rns, .xrns)", &["rns", "xrns"])
            .add_filter("Commodore 64 SID (.sid)", &["sid"])
            .add_filter("MIDI-filer (.mid)", &["mid", "midi"])
            .pick_file()
        {
            self.load_tracker_path(&path);
        }
    }

    fn load_tracker_path(&mut self, path: &std::path::Path) {
        let sr = self.shared.get_sample_rate();
        match self.tracker.load_file(path, sr) {
            Ok(msg) => {
                self.main_tab = MainTab::Modules;
                self.status_text = Some((msg, false));
            }
            Err(err) => self.status_text = Some((err, true)),
        }
    }

    fn handle_save(&mut self, save_as: bool) {
        let target = if !save_as && self.current_file.is_some() {
            self.current_file.clone()
        } else {
            rfd::FileDialog::new()
                .set_title("Spara Reborn-låt")
                .set_file_name("min_lat.reborn")
                .add_filter("Reborn Song (.reborn)", &["reborn"])
                .add_filter("JSON (.json)", &["json"])
                .save_file()
        };

        if let Some(path) = target {
            match save_song(&path, &self.params) {
                Ok(msg) => {
                    self.current_file = Some(path);
                    self.status_text = Some((msg, false));
                }
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_export_wav(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Exportera WAV")
            .set_file_name("reborn_export.wav")
            .add_filter("WAV Audio (.wav)", &["wav"])
            .save_file()
        {
            match export_wav(&path, &self.params) {
                Ok(msg) => self.status_text = Some((msg, false)),
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_export_mp3(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Exportera MP3 (320 kbps)")
            .set_file_name("reborn_export.mp3")
            .add_filter("MP3 Audio (.mp3)", &["mp3"])
            .save_file()
        {
            match export_mp3(&path, &self.params) {
                Ok(msg) => self.status_text = Some((msg, false)),
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_export_xrns(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Exportera som Renoise-fil (.xrns)")
            .set_file_name("reborn_song.xrns")
            .add_filter("Renoise Song (.xrns)", &["xrns"])
            .save_file()
        {
            match export_xrns(&path, &self.params) {
                Ok(msg) => self.status_text = Some((msg, false)),
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_export_midi(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Exportera som Standard MIDI-fil (.mid)")
            .set_file_name("reborn_song.mid")
            .add_filter("MIDI File (.mid)", &["mid"])
            .save_file()
        {
            match export_midi(&path, &self.params) {
                Ok(msg) => self.status_text = Some((msg, false)),
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_import_midi_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Importera MIDI (.mid)")
            .add_filter("MIDI File (.mid)", &["mid", "midi"])
            .pick_file()
        {
            match import_midi(&path) {
                Ok((p, msg)) => {
                    self.params = p;
                    self.status_text = Some((msg, false));
                }
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_load_vst(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Ladda 64-bit VST2 Plugin (.dll)")
            .add_filter("VST2 Plugin (.dll)", &["dll"])
            .pick_file()
        {
            let sr = self.shared.get_sample_rate() as f32;
            match self.vst.load_plugin(&path, sr) {
                Ok(msg) => self.status_text = Some((msg, false)),
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn handle_load_channel_sample(&mut self, ch: usize) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title(format!("Lägg till ljud/instrument (.wav / .flac / .xi) på CH0{}", ch + 1))
            .add_filter("Ljud & XI-instrument (.wav, .flac, .xi)", &["wav", "flac", "xi"])
            .pick_file()
        {
            if let Some(parent) = path.parent() {
                self.browser_dir = Some(parent.to_path_buf());
                self.refresh_browser_dir();
            }
            match self.shared.samples.load_for_channel(ch, &path) {
                Ok(msg) => {
                    if let Some(smp) = self.shared.samples.get_channel_sample(ch) {
                        self.shared.preview_sample(smp);
                    }
                    self.status_text = Some((msg, false));
                }
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn open_sound_browser(&mut self, target: SoundBrowserTarget) {
        self.browser_target = target;
        self.show_sound_browser = true;
        if self.browser_dir.is_none() {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Välj mapp med ljud/instrument (.wav, .flac, .xi)")
                .pick_folder()
            {
                self.browser_dir = Some(dir);
                self.refresh_browser_dir();
            }
        } else {
            self.refresh_browser_dir();
        }
    }

    fn refresh_browser_dir(&mut self) {
        self.browser_entries.clear();
        let Some(dir) = &self.browser_dir else {
            return;
        };
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                dirs.push((name, p, true));
            } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                let low = ext.to_ascii_lowercase();
                if matches!(low.as_str(), "wav" | "flac" | "xi") {
                    files.push((name, p, false));
                }
            }
        }
        dirs.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        self.browser_entries.extend(dirs);
        self.browser_entries.extend(files);
    }

    fn apply_browser_file(&mut self, path: &std::path::Path) {
        match self.browser_target {
            SoundBrowserTarget::RackChannel(ch) => {
                match self.shared.samples.load_for_channel(ch, path) {
                    Ok(msg) => {
                        if let Some(smp) = self.shared.samples.get_channel_sample(ch) {
                            self.shared.preview_sample(smp);
                        }
                        self.status_text = Some((msg, false));
                    }
                    Err(err) => self.status_text = Some((err, true)),
                }
            }
            SoundBrowserTarget::XrnsChannel(ch) => {
                match self.tracker.xrns_set_channel_sample(ch, path) {
                    Ok(msg) => {
                        let _ = self.shared.preview_file(path);
                        self.status_text = Some((msg, false));
                    }
                    Err(err) => self.status_text = Some((err, true)),
                }
            }
        }
    }

    fn draw_sound_browser_window(&mut self, ctx: &egui::Context) {
        if !self.show_sound_browser {
            return;
        }
        let target_label = match self.browser_target {
            SoundBrowserTarget::RackChannel(0) => "303 A".to_string(),
            SoundBrowserTarget::RackChannel(1) => "303 B".to_string(),
            SoundBrowserTarget::RackChannel(2) => "808".to_string(),
            SoundBrowserTarget::RackChannel(3) => "909".to_string(),
            SoundBrowserTarget::RackChannel(u) => format!("CH0{}", u + 1),
            SoundBrowserTarget::XrnsChannel(ch) => format!("MODULES CH{:02}", ch + 1),
        };
        let mut open = self.show_sound_browser;
        let mut new_dir: Option<PathBuf> = None;
        let mut pick_folder = false;
        let mut preview_path: Option<PathBuf> = None;
        let mut apply_path: Option<PathBuf> = None;
        let mut stop_prev = false;

        egui::Window::new(format!("Bläddra & Provlyssna -> {target_label}"))
            .open(&mut open)
            .default_width(420.0)
            .default_height(460.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Välj mapp...").clicked() {
                        pick_folder = true;
                    }
                    if let Some(cur) = &self.browser_dir {
                        if let Some(parent) = cur.parent() {
                            if ui.small_button(".. Upp").clicked() {
                                new_dir = Some(parent.to_path_buf());
                            }
                        }
                    }
                    if ui
                        .add(egui::Button::new(RichText::new("Stopp").color(Color32::WHITE)).fill(ACC_RED).small())
                        .clicked()
                    {
                        stop_prev = true;
                    }
                });
                if let Some(dir) = &self.browser_dir {
                    ui.label(RichText::new(dir.display().to_string()).size(9.5).color(TXT_MUTED));
                } else {
                    ui.label(RichText::new("Klicka 'Välj mapp...' för att bläddra bland .wav, .flac och .xi").size(10.0).color(ACC_303_B));
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Sök:").size(10.0).color(TXT_MUTED));
                    ui.text_edit_singleline(&mut self.browser_filter);
                });
                ui.label(
                    RichText::new("Klick = Provlyssna direkt  |  Dubbelklick eller 'Använd' = Lägg till på kanalen")
                        .size(9.5)
                        .color(ACC_CYAN),
                );
                ui.separator();

                let filt = self.browser_filter.to_lowercase();
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (name, path, is_dir) in &self.browser_entries {
                        if !filt.is_empty() && !name.to_lowercase().contains(&filt) {
                            continue;
                        }
                        if *is_dir {
                            if ui
                                .selectable_label(false, RichText::new(format!("[{name}]")).color(ACC_303_B))
                                .clicked()
                            {
                                new_dir = Some(path.clone());
                            }
                        } else {
                            let is_sel = self.browser_selected.as_ref() == Some(path);
                            let resp = ui.selectable_label(
                                is_sel,
                                RichText::new(name).monospace().size(11.0).color(if is_sel { ACC_303_A } else { TXT_MAIN }),
                            );
                            if resp.clicked() {
                                self.browser_selected = Some(path.clone());
                                preview_path = Some(path.clone());
                            }
                            if resp.double_clicked() {
                                apply_path = Some(path.clone());
                            }
                        }
                    }
                });

                ui.separator();
                if let Some(psmp) = &self.browser_preview_sample {
                    crate::visualizer::draw_static_sample_waveform(
                        ui,
                        &psmp.data,
                        psmp.loop_start,
                        psmp.loop_end,
                        44.0,
                        ACC_CYAN,
                        &format!(
                            "{} ({:.0} Hz{})",
                            psmp.name,
                            psmp.sample_rate,
                            if psmp.loop_start.is_some() { ", LOOP" } else { "" }
                        ),
                    );
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    let sel = self.browser_selected.clone();
                    if ui
                        .add_enabled(sel.is_some(), egui::Button::new("Provlyssna igen"))
                        .clicked()
                    {
                        preview_path = sel.clone();
                    }
                    if ui
                        .add_enabled(
                            sel.is_some(),
                            egui::Button::new(
                                RichText::new(format!("Använd på {target_label}"))
                                    .strong()
                                    .color(INK_DARK),
                            )
                            .fill(ACC_GREEN),
                        )
                        .clicked()
                    {
                        apply_path = sel;
                    }
                });
            });

        self.show_sound_browser = open;
        if stop_prev {
            self.shared.stop_preview();
        }
        if pick_folder {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Välj mapp med ljud/instrument (.wav, .flac, .xi)")
                .pick_folder()
            {
                self.browser_dir = Some(dir);
                self.browser_selected = None;
                self.refresh_browser_dir();
            }
        }
        if let Some(dir) = new_dir {
            self.browser_dir = Some(dir);
            self.browser_selected = None;
            self.refresh_browser_dir();
        }
        if let Some(p) = preview_path {
            match crate::dsp::sampler::ChannelSample::load_file(&p) {
                Ok(smp) => {
                    let n = smp.name.clone();
                    self.browser_preview_sample = Some(smp.clone());
                    self.shared.preview_sample(smp);
                    self.status_text = Some((format!("Provlyssnar: {n}"), false));
                }
                Err(e) => self.status_text = Some((e, true)),
            }
        }
        if let Some(p) = apply_path {
            self.apply_browser_file(&p);
        }
    }

    fn apply_midi_cc(&mut self, cc: u8, val: u8) {
        let norm = val as f32 / 127.0;
        match cc {
            74 => self.params.tb303_1.cutoff = norm,
            71 => self.params.tb303_1.resonance = norm,
            1 => self.params.tb303_1.env_mod = norm,
            75 => self.params.tb303_1.decay = norm,
            7 => self.params.seq.master_volume = norm * 1.2,
            91 => self.params.delay.level = norm,
            93 => self.params.distortion.amount = norm,
            _ => {}
        }
    }
}

impl eframe::App for RebornApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Apply sleek obsidian dark theme visuals
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG_APP;
        visuals.window_fill = BG_CARD;
        visuals.widgets.inactive.bg_fill = BTN_DARK;
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 48, 64);
        visuals.widgets.active.bg_fill = Color32::from_rgb(56, 64, 84);
        ctx.set_visuals(visuals);

        self.vst.poll_editor();
        let vst_summary = self.vst.summary();
        if self.params.seq.playing
            || self.tracker.shared.playing.load(Ordering::Relaxed)
            || vst_summary.as_ref().map(|s| s.editor_open).unwrap_or(false)
        {
            ctx.request_repaint();
        }

        // Drain recorded bar & automation events
        if let Ok(mut events) = self.shared.recorded_events.try_lock() {
            if !events.is_empty() {
                self.params.seq.song_bars.extend(events.drain(..));
            }
        }
        if let Ok(mut auto) = self.shared.recorded_automation.try_lock() {
            if !auto.is_empty() {
                self.params.seq.song_automation.extend(auto.drain(..));
            }
        }

        // Drain incoming MIDI CC messages
        let mut ccs_to_apply = Vec::new();
        if let Ok(mut ccs) = self.shared.midi_ccs.try_lock() {
            if !ccs.is_empty() {
                ccs_to_apply.extend(ccs.drain(..));
            }
        }
        for (cc, val) in ccs_to_apply {
            self.apply_midi_cc(cc, val);
        }
        if self.midi.connected_port.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }

        // Drain incoming MIDI tracker notes when in Tracker / Modules Edit mode
        let mut midi_tracker_notes = Vec::new();
        if let Ok(mut tq) = self.shared.midi_tracker_notes.try_lock() {
            if !tq.is_empty() {
                midi_tracker_notes.extend(tq.drain(..));
            }
        }
        if !midi_tracker_notes.is_empty() {
            match self.main_tab {
                MainTab::Tracker if self.tracker_edit_mode => {
                    let unit_pats = self.params.seq.unit_patterns;
                    for (_ch, note) in midi_tracker_notes {
                        let row = self.tracker_cursor_row;
                        let semi = note % 12;
                        let oct = ((note as i32 / 12) - 3).clamp(-1, 1) as i8;
                        match self.tracker_cursor_ch {
                            0 => {
                                let p = unit_pats[0].min(NUM_PATTERNS - 1);
                                let st = &mut self.params.seq.patterns[p].tb303_1[row];
                                st.gate = true;
                                st.note = semi;
                                st.octave = oct;
                            }
                            1 => {
                                let p = unit_pats[1].min(NUM_PATTERNS - 1);
                                let st = &mut self.params.seq.patterns[p].tb303_2[row];
                                st.gate = true;
                                st.note = semi;
                                st.octave = oct;
                            }
                            2 | 3 => {
                                let v = (note as usize) % NUM_DRUM_VOICES;
                                if self.tracker_cursor_ch == 2 {
                                    let p = unit_pats[2].min(NUM_PATTERNS - 1);
                                    self.params.seq.patterns[p].tr808.steps[v][row] = true;
                                } else {
                                    let p = unit_pats[3].min(NUM_PATTERNS - 1);
                                    self.params.seq.patterns[p].tr909.steps[v][row] = true;
                                }
                            }
                            _ => {}
                        }
                        self.tracker_cursor_row =
                            (self.tracker_cursor_row + self.tracker_edit_step) % NUM_STEPS;
                    }
                }
                MainTab::Modules if self.tracker.is_xrns() && self.xrns_edit_mode => {
                    let total_rows = self.tracker.info.as_ref().map(|i| i.rows.len()).unwrap_or(0);
                    if total_rows > 0 {
                        for (_ch, note) in midi_tracker_notes {
                            self.tracker.xrns_set_cell_exact(
                                self.xrns_cursor_row.min(total_rows - 1),
                                self.xrns_cursor_ch,
                                Some(note as i32),
                                Some(self.xrns_selected_inst),
                            );
                            self.xrns_cursor_row =
                                (self.xrns_cursor_row + self.xrns_edit_step) % total_rows;
                        }
                    }
                }
                _ => {}
            }
        }

        // Live-animate knobs during SONG playback
        if self.params.seq.playing && self.params.seq.song_mode && !self.params.seq.recording {
            if let Ok(pc) = self.shared.playback_controls.try_lock() {
                if let Some(snap) = pc.as_ref() {
                    self.params.apply_controls(snap);
                }
            }
        }

        let current_step = self.shared.current_step.load(Ordering::Relaxed);
        let current_bar = self.shared.current_bar.load(Ordering::Relaxed);
        let active_patterns = [
            self.shared.active_patterns[0].load(Ordering::Relaxed),
            self.shared.active_patterns[1].load(Ordering::Relaxed),
            self.shared.active_patterns[2].load(Ordering::Relaxed),
            self.shared.active_patterns[3].load(Ordering::Relaxed),
        ];
        let peak = self.shared.get_peak();
        let comp_gr = self.shared.get_comp_gr();

        let in_song_play = self.params.seq.playing
            && self.params.seq.song_mode
            && !self.params.seq.recording
            && !self.params.seq.song_bars.is_empty();

        let unit_pats = if in_song_play {
            [
                active_patterns[0].min(NUM_PATTERNS - 1),
                active_patterns[1].min(NUM_PATTERNS - 1),
                active_patterns[2].min(NUM_PATTERNS - 1),
                active_patterns[3].min(NUM_PATTERNS - 1),
            ]
        } else {
            [
                self.params.seq.unit_patterns[0].min(NUM_PATTERNS - 1),
                self.params.seq.unit_patterns[1].min(NUM_PATTERNS - 1),
                self.params.seq.unit_patterns[2].min(NUM_PATTERNS - 1),
                self.params.seq.unit_patterns[3].min(NUM_PATTERNS - 1),
            ]
        };

        let mut pending_unit_switch: Option<(usize, usize)> = None;

        // === TOP HEADER BAR (TerrorBirth-338 sleek dark bar) ===
        egui::TopBottomPanel::top("reborn_top_bar")
            .frame(
                Frame::none()
                    .fill(BG_TOP)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(12.0, 7.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Wordmark: REBORN-338
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.label(RichText::new("REBORN").strong().size(18.0).color(TXT_MAIN));
                        ui.label(RichText::new("-338").strong().size(18.0).color(ACC_303_A));
                    });

                    ui.add_space(10.0);

                    // FILE dropdown menu
                    ui.menu_button(
                        RichText::new("FILE").strong().size(10.5).color(TXT_MAIN),
                        |ui| {
                            if ui.button("Öppna (.rbs/.reborn/.flp/.mid/.xrns/.xm/.mod/.it)").clicked() {
                                self.handle_open();
                                ui.close_menu();
                            }
                            if ui.button("Spara (.reborn)").clicked() {
                                self.handle_save(false);
                                ui.close_menu();
                            }
                            if ui.button("Spara som...").clicked() {
                                self.handle_save(true);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Export WAV (.wav)").clicked() {
                                self.handle_export_wav();
                                ui.close_menu();
                            }
                            if ui.button("Export MP3 (.mp3)").clicked() {
                                self.handle_export_mp3();
                                ui.close_menu();
                            }
                            if ui.button("Export Renoise (.xrns)").clicked() {
                                self.handle_export_xrns();
                                ui.close_menu();
                            }
                            if ui.button("Export MIDI (.mid)").clicked() {
                                self.handle_export_midi();
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Reset alla reglage").clicked() {
                                self.params.reset_controls();
                                self.status_text = Some((
                                    "Återställde alla reglage till ursprungsläge".to_string(),
                                    false,
                                ));
                                ui.close_menu();
                            }
                        },
                    );

                    // MIDI menu + live green LED
                    let midi_active = self.shared.midi_led.swap(false, Ordering::Relaxed);
                    let (led_r, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                    let led_col = if midi_active {
                        Color32::from_rgb(70, 255, 110)
                    } else if self.midi.connected_port.is_some() {
                        ACC_GREEN
                    } else {
                        Color32::from_rgb(52, 58, 70)
                    };
                    ui.painter().circle_filled(led_r.center(), 4.0, led_col);

                    ui.menu_button(
                        RichText::new(if self.midi.connected_port.is_some() {
                            "MIDI: ON"
                        } else {
                            "MIDI"
                        })
                        .strong()
                        .size(10.5)
                        .color(TXT_MAIN),
                        |ui| {
                            if ui.button("Uppdatera MIDI-enheter").clicked() {
                                self.midi.refresh_ports();
                            }
                            if self.midi.connected_port.is_some() && ui.button("Koppla från MIDI").clicked() {
                                self.midi.disconnect();
                                self.status_text = Some(("MIDI frånkopplad".to_string(), false));
                                ui.close_menu();
                            }
                            ui.separator();
                            if self.midi.available_ports.is_empty() {
                                ui.label("Inga MIDI-enheter hittades");
                            } else {
                                let ports = self.midi.available_ports.clone();
                                for (idx, name) in ports.iter().enumerate() {
                                    let is_conn =
                                        self.midi.connected_port.as_deref() == Some(name.as_str());
                                    if ui.selectable_label(is_conn, name).clicked() {
                                        match self.midi.connect(idx, self.shared.clone()) {
                                            Ok(msg) => self.status_text = Some((msg, false)),
                                            Err(err) => self.status_text = Some((err, true)),
                                        }
                                        ui.close_menu();
                                    }
                                }
                            }
                        },
                    );

                    ui.add_space(12.0);

                    // Segmented PATTERN / SONG toggle
                    Frame::none()
                        .fill(BG_CARD_INNER)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(5.0))
                        .inner_margin(Margin::same(2.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let p_on = !self.params.seq.song_mode;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("PATTERN")
                                                .strong()
                                                .size(10.0)
                                                .color(if p_on { TXT_MAIN } else { TXT_MUTED }),
                                        )
                                        .fill(if p_on { BTN_ACTIVE_TAB } else { Color32::TRANSPARENT })
                                        .rounding(Rounding::same(4.0)),
                                    )
                                    .clicked()
                                {
                                    self.params.seq.song_mode = false;
                                }
                                let s_on = self.params.seq.song_mode;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("SONG")
                                                .strong()
                                                .size(10.0)
                                                .color(if s_on { TXT_MAIN } else { TXT_MUTED }),
                                        )
                                        .fill(if s_on { BTN_ACTIVE_TAB } else { Color32::TRANSPARENT })
                                        .rounding(Rounding::same(4.0)),
                                    )
                                    .clicked()
                                {
                                    self.params.seq.song_mode = true;
                                }
                            });
                        });

                    ui.add_space(8.0);

                    // Transport Controls: PLAY | STOP | REC
                    let mod_playing = self.tracker.shared.playing.load(Ordering::Relaxed);
                    let in_mod_player = self.main_tab == MainTab::Modules && self.tracker.info.is_some();
                    let any_playing = self.params.seq.playing || mod_playing;

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("PLAY")
                                    .strong()
                                    .size(10.5)
                                    .color(if any_playing { INK_DARK } else { TXT_MAIN }),
                            )
                            .min_size(Vec2::new(48.0, 28.0))
                            .rounding(Rounding::same(5.0))
                            .fill(if any_playing { ACC_GREEN } else { BTN_DARK }),
                        )
                        .clicked()
                    {
                        if in_mod_player {
                            self.tracker.set_playing(true);
                        } else if !self.params.seq.playing {
                            if self.params.seq.song_mode {
                                if let Some(init) = self.params.seq.song_initial_controls.clone() {
                                    self.params.apply_controls(&init);
                                }
                            }
                            self.params.seq.playing = true;
                        }
                    }

                    if ui
                        .add(
                            egui::Button::new(RichText::new("STOP").strong().size(10.5).color(TXT_MAIN))
                                .min_size(Vec2::new(46.0, 28.0))
                                .rounding(Rounding::same(5.0))
                                .fill(BTN_DARK),
                        )
                        .clicked()
                    {
                        if mod_playing {
                            self.tracker.set_playing(false);
                        }
                        self.params.seq.playing = false;
                        if self.params.seq.recording {
                            self.params.seq.recording = false;
                            if let Some(init) = self.params.seq.song_initial_controls.clone() {
                                self.params.apply_controls(&init);
                            }
                            if !self.params.seq.song_bars.is_empty() {
                                self.params.seq.song_mode = true;
                                self.status_text = Some((
                                    format!(
                                        "Låt inspelad ({} takter + reglage)!",
                                        self.params.seq.song_bars.len()
                                    ),
                                    false,
                                ));
                            }
                        } else if self.params.seq.song_mode {
                            if let Some(init) = self.params.seq.song_initial_controls.clone() {
                                self.params.apply_controls(&init);
                            }
                        }
                    }

                    let rec_on = self.params.seq.recording;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("REC")
                                    .strong()
                                    .size(10.5)
                                    .color(if rec_on { Color32::WHITE } else { ACC_RED }),
                            )
                            .min_size(Vec2::new(42.0, 28.0))
                            .rounding(Rounding::same(5.0))
                            .fill(if rec_on { ACC_RED } else { Color32::from_rgb(46, 24, 28) }),
                        )
                        .on_hover_text("Spela in låt (patterns + reglage-automation)")
                        .clicked()
                    {
                        if self.params.seq.recording {
                            self.params.seq.recording = false;
                            self.params.seq.playing = false;
                            if let Some(init) = self.params.seq.song_initial_controls.clone() {
                                self.params.apply_controls(&init);
                            }
                            if !self.params.seq.song_bars.is_empty() {
                                self.params.seq.song_mode = true;
                            }
                        } else {
                            self.params.seq.song_bars.clear();
                            self.params.seq.song_automation.clear();
                            self.params.seq.song_initial_controls =
                                Some(self.params.capture_controls());
                            if let Ok(mut ev) = self.shared.recorded_events.try_lock() {
                                ev.clear();
                            }
                            if let Ok(mut auto) = self.shared.recorded_automation.try_lock() {
                                auto.clear();
                            }
                            self.params.seq.song_mode = false;
                            self.params.seq.recording = true;
                            self.params.seq.playing = true;
                            self.status_text = Some((
                                "REC aktiv: byt patterns och vrid rattar live, tryck STOP när du är klar!".to_string(),
                                false,
                            ));
                        }
                    }

                    // Right-side digital readouts: SHUFFLE | TEMPO | POSITION | LINK/INDEP
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let link_on = self.params.seq.link_patterns;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if link_on { "LINK" } else { "INDEP" })
                                        .strong()
                                        .size(10.5)
                                        .color(INK_DARK),
                                )
                                .min_size(Vec2::new(56.0, 28.0))
                                .rounding(Rounding::same(5.0))
                                .fill(if link_on { ACC_303_A } else { ACC_303_B }),
                            )
                            .on_hover_text("LINK: alla 4 maskiner följer varandra | INDEP: egna patterns per maskin")
                            .clicked()
                        {
                            self.params.seq.link_patterns = !self.params.seq.link_patterns;
                            if self.params.seq.link_patterns {
                                let p = self.params.seq.unit_patterns[self.selected_unit];
                                self.switch_all_patterns(p);
                            }
                        }

                        // POSITION box
                        let bar_n = if self.params.seq.playing {
                            if self.params.seq.song_mode && !self.params.seq.song_bars.is_empty() {
                                (current_bar % self.params.seq.song_bars.len()) + 1
                            } else {
                                current_bar + 1
                            }
                        } else {
                            1
                        };
                        let beat_n = (current_step / 4) + 1;
                        let sub_n = (current_step % 4) + 1;
                        readout_box(ui, "POSITION", &format!("{bar_n}.{beat_n}.{sub_n}"), 68.0);

                        // Interactive TEMPO box (fixed width so right_to_left doesn't stretch/collapse it)
                        Frame::none()
                            .fill(Color32::from_rgb(12, 14, 19))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(4.0))
                            .inner_margin(Margin::symmetric(4.0, 2.0))
                            .show(ui, |ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(62.0, 28.0),
                                    egui::Layout::top_down(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.label(RichText::new("TEMPO").size(7.5).color(TXT_MUTED));
                                        ui.add(
                                            egui::DragValue::new(&mut self.params.seq.bpm)
                                                .range(60.0..=200.0)
                                                .speed(0.4)
                                                .fixed_decimals(1),
                                        );
                                    },
                                );
                            });

                        // Interactive SHUFFLE box
                        Frame::none()
                            .fill(Color32::from_rgb(12, 14, 19))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .rounding(Rounding::same(4.0))
                            .inner_margin(Margin::symmetric(4.0, 2.0))
                            .show(ui, |ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(62.0, 28.0),
                                    egui::Layout::top_down(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.label(RichText::new("SHUFFLE").size(7.5).color(TXT_MUTED));
                                        let mut pct = self.params.seq.swing * 100.0;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut pct)
                                                    .range(0.0..=75.0)
                                                    .speed(0.5)
                                                    .fixed_decimals(1),
                                            )
                                            .changed()
                                        {
                                            self.params.seq.swing = (pct / 100.0).clamp(0.0, 0.75);
                                        }
                                    },
                                );
                            });
                    });
                });

                // Subtle status line
                if let Some((msg, is_err)) = &self.status_text {
                    ui.add_space(2.0);
                    let col = if *is_err { ACC_RED } else { TXT_MUTED };
                    ui.label(RichText::new(msg).size(10.0).color(col));
                }
                if let Some(err) = &self.audio_error {
                    ui.colored_label(ACC_RED, format!("Audio Error: {err}"));
                }
            });

        // === FAR-RIGHT COLUMN: FX & MASTER RACK ===
        egui::SidePanel::right("reborn_fx_master")
            .resizable(false)
            .exact_width(198.0)
            .frame(Frame::none().fill(BG_APP).inner_margin(Margin::same(6.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // DELAY Card
                    dark_card(ui, |ui| {
                        card_dot_header(ui, "DELAY", ACC_303_A);
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            arc_knob(ui, &mut self.params.delay.time_ms, 40.0..=800.0, 280.0, "TIME", Color32::WHITE, 28.0, false);
                            arc_knob(ui, &mut self.params.delay.feedback, 0.0..=0.85, 0.42, "F.BACK", Color32::WHITE, 28.0, false);
                            arc_knob(ui, &mut self.params.delay.level, 0.0..=1.0, 0.55, "LEVEL", Color32::WHITE, 28.0, false);
                        });
                    });
                    ui.add_space(5.0);

                    // DIST Card
                    dark_card(ui, |ui| {
                        card_dot_header(ui, "DIST", ACC_303_A);
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(16.0);
                            arc_knob(ui, &mut self.params.distortion.amount, 0.0..=1.0, 0.45, "AMOUNT", Color32::WHITE, 30.0, false);
                            ui.add_space(16.0);
                            arc_knob(ui, &mut self.params.distortion.shape, 0.0..=1.0, 0.5, "SHAPE", Color32::WHITE, 30.0, false);
                        });
                    });
                    ui.add_space(5.0);

                    // PCF Card
                    dark_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            card_dot_header(ui, "PCF", ACC_303_A);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.selectable_value(&mut self.params.pcf.mode, PcfMode::Lowpass, "LP");
                                ui.selectable_value(&mut self.params.pcf.mode, PcfMode::Bandpass, "BP");
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(16.0);
                            arc_knob(ui, &mut self.params.pcf.cutoff, 0.0..=1.0, 0.55, "FREQ", Color32::WHITE, 30.0, false);
                            ui.add_space(16.0);
                            arc_knob(ui, &mut self.params.pcf.resonance, 0.0..=1.0, 0.5, "RESO", Color32::WHITE, 30.0, false);
                        });
                    });
                    ui.add_space(5.0);

                    // COMP Card
                    dark_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let on = self.params.compressor.enabled;
                            let (dot_r, dot_resp) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), egui::Sense::click());
                            ui.painter().circle_filled(dot_r.center(), 4.0, if on { ACC_303_A } else { TXT_MUTED });
                            if dot_resp.on_hover_text("Slå på/av Compressor").clicked() {
                                self.params.compressor.enabled = !on;
                            }
                            ui.label(RichText::new("COMP").strong().size(10.5).color(TXT_MAIN));
                        });
                        // Green GAIN reduction LED bar
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("GR").size(8.5).color(TXT_MUTED));
                            let (gr_rect, _) = ui.allocate_exact_size(Vec2::new(136.0, 8.0), egui::Sense::hover());
                            let p = ui.painter();
                            p.rect_filled(gr_rect, 2.0, BG_CARD_INNER);
                            let segs = 12;
                            let sw = (gr_rect.width() - 4.0) / segs as f32;
                            let lit = (comp_gr.clamp(0.0, 1.0) * segs as f32).round() as usize;
                            for i in 0..segs {
                                let col = if i < lit {
                                    if i >= 8 { ACC_RED } else { ACC_GREEN }
                                } else {
                                    Color32::from_rgb(28, 36, 32)
                                };
                                p.rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(gr_rect.left() + 2.0 + i as f32 * sw, gr_rect.top() + 2.0),
                                        Vec2::new((sw - 1.5).max(2.0), gr_rect.height() - 4.0),
                                    ),
                                    1.0,
                                    col,
                                );
                            }
                        });
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.add_space(16.0);
                            arc_knob(ui, &mut self.params.compressor.ratio, 0.0..=1.0, 0.40, "AMOUNT", Color32::WHITE, 28.0, false);
                            ui.add_space(16.0);
                            arc_knob(ui, &mut self.params.compressor.threshold, 0.0..=1.0, 0.45, "THRESH", Color32::WHITE, 28.0, false);
                        });
                    });
                    ui.add_space(5.0);

                    // REVERB & MOD FX Card
                    dark_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let r_on = self.params.reverb.enabled;
                            if ui.selectable_label(r_on, RichText::new("REVERB").strong().size(9.5)).clicked() {
                                self.params.reverb.enabled = !r_on;
                            }
                            let m_on = self.params.mod_fx.enabled;
                            if ui.selectable_label(m_on, RichText::new("MOD FX").strong().size(9.5)).clicked() {
                                self.params.mod_fx.enabled = !m_on;
                            }
                        });
                        if self.params.reverb.enabled {
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                arc_knob(ui, &mut self.params.reverb.size, 0.0..=1.0, 0.55, "SIZE", ACC_CYAN, 26.0, false);
                                ui.add_space(14.0);
                                arc_knob(ui, &mut self.params.reverb.mix, 0.0..=1.0, 0.30, "MIX", ACC_CYAN, 26.0, false);
                            });
                        }
                        if self.params.mod_fx.enabled {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.params.mod_fx.mode, ModFxMode::Chorus, "CHOR");
                                ui.selectable_value(&mut self.params.mod_fx.mode, ModFxMode::Phaser, "PHAS");
                                ui.selectable_value(&mut self.params.mod_fx.mode, ModFxMode::Bitcrush, "CRUSH");
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                arc_knob(ui, &mut self.params.mod_fx.depth, 0.0..=1.0, 0.50, "DEPTH", ACC_808, 26.0, false);
                                ui.add_space(14.0);
                                arc_knob(ui, &mut self.params.mod_fx.rate, 0.0..=1.0, 0.35, "RATE", ACC_808, 26.0, false);
                            });
                        }
                    });
                    ui.add_space(5.0);

                    // VST2 Card
                    dark_card(ui, |ui| {
                        let vst_on = self.vst.enabled.load(Ordering::Relaxed);
                        ui.horizontal(|ui| {
                            let (dot_r, dot_resp) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), egui::Sense::click());
                            ui.painter().circle_filled(
                                dot_r.center(),
                                4.0,
                                if vst_on && vst_summary.is_some() { ACC_GREEN } else { TXT_MUTED },
                            );
                            if dot_resp.on_hover_text("Slå på/av VST2").clicked() {
                                self.vst.enabled.store(!vst_on, Ordering::Relaxed);
                            }
                            ui.label(RichText::new("VST2").strong().size(10.0).color(TXT_MAIN));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Load .dll").clicked() {
                                    self.handle_load_vst();
                                }
                            });
                        });
                        if let Some(info) = &vst_summary {
                            ui.label(RichText::new(&info.name).size(9.5).color(ACC_303_B));
                            ui.horizontal(|ui| {
                                let mut mix = self.vst.mix();
                                if arc_knob(ui, &mut mix, 0.0..=1.0, 1.0, "MIX", ACC_CYAN, 24.0, false).changed() {
                                    self.vst.set_mix(mix);
                                }
                                ui.vertical(|ui| {
                                    if info.has_editor && ui.small_button(if info.editor_open { "Stäng GUI" } else { "GUI" }).clicked() {
                                        if info.editor_open {
                                            self.vst.close_editor();
                                        } else if let Err(e) = self.vst.open_editor() {
                                            self.status_text = Some((e, true));
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        if info.num_params > 0 && ui.small_button("Params").clicked() {
                                            self.show_vst_params = !self.show_vst_params;
                                        }
                                        if ui.small_button("X").clicked() {
                                            self.show_vst_params = false;
                                            self.vst.unload();
                                        }
                                    });
                                });
                            });
                        }
                    });
                    ui.add_space(5.0);

                    // MASTER Card (bottom-right, matching screenshot!)
                    dark_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("MASTER").strong().size(10.5).color(TXT_MAIN));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{} HZ", self.shared.get_sample_rate()))
                                        .monospace()
                                        .size(8.5)
                                        .color(TXT_MUTED),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            let ch_p = self
                                .shared
                                .visuals
                                .try_lock()
                                .map(|v| v.channel_peaks)
                                .unwrap_or([0.0; 4]);
                            mini_vu_bar(ui, (ch_p[0] * 1.4).min(1.0), 52.0, ACC_303_A, "A");
                            mini_vu_bar(ui, (ch_p[1] * 1.4).min(1.0), 52.0, ACC_303_B, "B");
                            mini_vu_bar(ui, (ch_p[2] * 1.4).min(1.0), 52.0, ACC_808, "8");
                            mini_vu_bar(ui, (ch_p[3] * 1.4).min(1.0), 52.0, ACC_909, "9");
                            ui.add_space(8.0);
                            mini_vu_bar(ui, peak, 52.0, ACC_GREEN, "L");
                            mini_vu_bar(ui, peak * 0.97, 52.0, ACC_GREEN, "R");
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(58.0);
                            arc_knob(
                                ui,
                                &mut self.params.seq.master_volume,
                                0.0..=1.2,
                                0.8,
                                "LEVEL",
                                Color32::WHITE,
                                34.0,
                                false,
                            );
                        });
                    });
                });
            });

        // === MIDDLE-RIGHT COLUMN: PATTERNS MATRIX PANEL ===
        egui::SidePanel::right("reborn_patterns_col")
            .resizable(false)
            .exact_width(214.0)
            .frame(Frame::none().fill(BG_APP).inner_margin(Margin::symmetric(4.0, 6.0)))
            .show(ctx, |ui| {
                dark_card(ui, |ui| {
                    ui.set_min_height(ui.available_height() - 12.0);
                    ui.label(RichText::new("PATTERNS").strong().size(11.0).color(TXT_MAIN));
                    ui.add_space(6.0);

                    let units_meta = [
                        ("303 A", ACC_303_A, 0usize),
                        ("303 B", ACC_303_B, 1usize),
                        ("808", ACC_808, 2usize),
                        ("909", ACC_909, 3usize),
                    ];
                    for (name, col, u_idx) in units_meta {
                        ui.horizontal(|ui| {
                            card_dot_header(ui, name, col);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(PATTERN_NAMES[unit_pats[u_idx]])
                                        .monospace()
                                        .size(9.5)
                                        .color(TXT_MUTED),
                                );
                            });
                        });
                        ui.add_space(3.0);
                        // 2 rows x 4 cols (A1-A4, B1-B4)
                        for row_off in [0usize, 4usize] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                for c in 0..4 {
                                    let p = row_off + c;
                                    let active = unit_pats[u_idx] == p;
                                    let btn = egui::Button::new(
                                        RichText::new(PATTERN_NAMES[p])
                                            .monospace()
                                            .size(10.0)
                                            .color(if active { TXT_MAIN } else { TXT_MUTED }),
                                    )
                                    .min_size(Vec2::new(43.0, 22.0))
                                    .rounding(Rounding::same(3.0))
                                    .fill(if active { BTN_ACTIVE_TAB } else { BG_CARD_INNER })
                                    .stroke(if active {
                                        Stroke::new(1.5_f32, col)
                                    } else {
                                        Stroke::new(1.0_f32, BORDER_SUBTLE)
                                    });
                                    if ui.add(btn).clicked() {
                                        self.selected_unit = u_idx;
                                        pending_unit_switch = Some((u_idx, p));
                                    }
                                }
                            });
                            ui.add_space(2.0);
                        }
                        ui.add_space(8.0);
                    }

                    ui.separator();
                    ui.add_space(6.0);

                    // Utility buttons: GENERATE | IMPORT MIDI | COPY | PASTE | CLEAR
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("GENERATE").strong().size(9.5).color(TXT_MAIN))
                                    .min_size(Vec2::new(90.0, 24.0))
                                    .fill(BTN_DARK),
                            )
                            .on_hover_text("Generera ett nytt acid/techno-mönster på vald maskin")
                            .clicked()
                        {
                            self.generate_pattern_for_selected();
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("IMPORT MIDI").strong().size(9.5).color(TXT_MAIN))
                                    .min_size(Vec2::new(90.0, 24.0))
                                    .fill(BTN_DARK),
                            )
                            .clicked()
                        {
                            self.handle_import_midi_dialog();
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("COPY").strong().size(9.5).color(TXT_MAIN))
                                    .min_size(Vec2::new(58.0, 24.0))
                                    .fill(BTN_DARK),
                            )
                            .clicked()
                        {
                            let idx = self.params.seq.unit_patterns[self.selected_unit];
                            self.params.seq.patterns[idx].controls = self.params.capture_controls();
                            self.pattern_clipboard = Some(self.params.seq.patterns[idx].clone());
                            self.status_text = Some((
                                format!("Kopierade pattern {}", PATTERN_NAMES[idx]),
                                false,
                            ));
                        }
                        if ui
                            .add_enabled(
                                self.pattern_clipboard.is_some(),
                                egui::Button::new(RichText::new("PASTE").strong().size(9.5).color(TXT_MAIN))
                                    .min_size(Vec2::new(58.0, 24.0))
                                    .fill(BTN_DARK),
                            )
                            .clicked()
                        {
                            if let Some(copied) = &self.pattern_clipboard {
                                let idx = self.params.seq.unit_patterns[self.selected_unit];
                                self.params.seq.patterns[idx] = copied.clone();
                                self.params.apply_controls(&copied.controls);
                                self.status_text = Some((
                                    format!("Klistrade in pattern i {}", PATTERN_NAMES[idx]),
                                    false,
                                ));
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("CLEAR").strong().size(9.5).color(TXT_MAIN))
                                    .min_size(Vec2::new(58.0, 24.0))
                                    .fill(BTN_DARK),
                            )
                            .clicked()
                        {
                            let idx = self.params.seq.unit_patterns[self.selected_unit];
                            self.params.seq.patterns[idx] = Pattern::default();
                            self.status_text = Some((
                                format!("Rensade pattern {}", PATTERN_NAMES[idx]),
                                false,
                            ));
                        }
                    });
                });
            });

        // === MAIN LEFT/CENTER WORKSPACE: 4 MACHINE CARDS + EDIT/TRACKER/SONG/MODULES ===
        egui::CentralPanel::default()
            .frame(Frame::none().fill(BG_APP).inner_margin(Margin::same(6.0)))
            .show(ctx, |ui| {
                // TOP ROW: 4 Sleek Machine Channel Cards side-by-side!
                ui.columns(4, |cols| {
                    // Card 0: 303 A (Orange)
                    if let Some(p) = draw_synth_channel_card(
                        &mut cols[0],
                        0,
                        "303 A",
                        ACC_303_A,
                        self.selected_unit == 0,
                        unit_pats[0],
                        &mut self.params.tb303_1,
                        &self.params.seq.patterns[unit_pats[0]].tb303_1,
                        current_step,
                        self.params.seq.playing,
                        &mut self.selected_unit,
                    ) {
                        pending_unit_switch = Some((0, p));
                    }
                    // Card 1: 303 B (Yellow)
                    if let Some(p) = draw_synth_channel_card(
                        &mut cols[1],
                        1,
                        "303 B",
                        ACC_303_B,
                        self.selected_unit == 1,
                        unit_pats[1],
                        &mut self.params.tb303_2,
                        &self.params.seq.patterns[unit_pats[1]].tb303_2,
                        current_step,
                        self.params.seq.playing,
                        &mut self.selected_unit,
                    ) {
                        pending_unit_switch = Some((1, p));
                    }
                    // Card 2: 808 (Magenta-Pink)
                    if let Some(p) = draw_drum_channel_card(
                        &mut cols[2],
                        2,
                        "808",
                        ACC_808,
                        self.selected_unit == 2,
                        unit_pats[2],
                        &mut self.params.tr808,
                        &self.params.seq.patterns[unit_pats[2]].tr808,
                        current_step,
                        self.params.seq.playing,
                        &mut self.selected_unit,
                    ) {
                        pending_unit_switch = Some((2, p));
                    }
                    // Card 3: 909 (Warm Sand-Cream)
                    if let Some(p) = draw_drum_channel_card(
                        &mut cols[3],
                        3,
                        "909",
                        ACC_909,
                        self.selected_unit == 3,
                        unit_pats[3],
                        &mut self.params.tr909,
                        &self.params.seq.patterns[unit_pats[3]].tr909,
                        current_step,
                        self.params.seq.playing,
                        &mut self.selected_unit,
                    ) {
                        pending_unit_switch = Some((3, p));
                    }
                });

                ui.add_space(6.0);

                // BOTTOM MAIN PANEL: [EDIT | TRACKER | SONG | MODULES]
                Frame::none()
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_min_height(ui.available_height());
                        ui.set_min_width(ui.available_width());

                        // Tab Switcher Row
                        ui.horizontal(|ui| {
                            Frame::none()
                                .fill(BG_CARD_INNER)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .rounding(Rounding::same(5.0))
                                .inner_margin(Margin::same(2.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        for (tab, lbl) in [
                                            (MainTab::Edit, "EDIT"),
                                            (MainTab::Tracker, "TRACKER"),
                                            (MainTab::Song, "SONG"),
                                            (MainTab::Modules, "MODULES (.SID/.XRNS/.XM/.MID)"),
                                            (MainTab::Visual, "VISUAL"),
                                        ] {
                                            let on = self.main_tab == tab;
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(lbl)
                                                            .strong()
                                                            .size(10.0)
                                                            .color(if on { TXT_MAIN } else { TXT_MUTED }),
                                                    )
                                                    .fill(if on { BTN_ACTIVE_TAB } else { Color32::TRANSPARENT })
                                                    .rounding(Rounding::same(4.0)),
                                                )
                                                .clicked()
                                            {
                                                self.main_tab = tab;
                                            }
                                        }
                                    });
                                });
                        });

                        ui.add_space(8.0);

                        egui::ScrollArea::vertical().id_salt("main_editor_vscroll").show(ui, |ui| {
                            match self.main_tab {
                                MainTab::Edit => self.draw_edit_tab(ui, unit_pats, current_step),
                                MainTab::Tracker => self.draw_tracker_tab(ui, unit_pats, current_step),
                                MainTab::Song => self.draw_song_tab(ui, current_bar),
                                MainTab::Modules => self.draw_modules_tab(ui),
                                MainTab::Visual => self.draw_visual_tab(ui),
                            }
                        });
                    });
            });

        // Floating Sound Browser & Live Preview Window
        self.draw_sound_browser_window(ctx);

        // Floating VST2 Parameter Window
        if self.show_vst_params {
            if let Some(info) = &vst_summary {
                let mut open = self.show_vst_params;
                egui::Window::new(format!("VST2 Parametrar - {}", info.name))
                    .open(&mut open)
                    .default_width(340.0)
                    .default_height(420.0)
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for p in self.vst.get_params() {
                                let mut v = p.value;
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(egui::Slider::new(&mut v, 0.0..=1.0).text(&p.name))
                                        .changed()
                                    {
                                        self.vst.set_param(p.index, v);
                                    }
                                    if !p.text.trim().is_empty() {
                                        ui.label(RichText::new(p.text.trim()).size(10.0).color(TXT_MUTED));
                                    }
                                });
                            }
                        });
                    });
                self.show_vst_params = open;
            } else {
                self.show_vst_params = false;
            }
        }

        if let Some((unit, target_pat)) = pending_unit_switch {
            self.switch_unit_pattern(unit, target_pat);
        }

        // Keep active pattern controls synced when not playing back recorded song automation
        if !(self.params.seq.playing && self.params.seq.song_mode && !self.params.seq.recording) {
            if self.params.seq.link_patterns {
                let idx = self.params.seq.current_pattern;
                self.params.seq.patterns[idx].controls = self.params.capture_controls();
            } else {
                let u = self.params.seq.unit_patterns;
                self.params.seq.patterns[u[0]].controls.tb303_1 = self.params.tb303_1;
                self.params.seq.patterns[u[1]].controls.tb303_2 = self.params.tb303_2;
                self.params.seq.patterns[u[2]].controls.tr808 = self.params.tr808;
                self.params.seq.patterns[u[3]].controls.tr909 = self.params.tr909;
            }
        }

        self.sync_to_audio();
    }
}

// ============================================================================
// TAB 1: EDIT (Spacious single-machine editor — Screenshot 2!)
// ============================================================================
impl RebornApp {
    fn draw_edit_tab(&mut self, ui: &mut Ui, unit_pats: [usize; 4], current_step: usize) {
        let u = self.selected_unit;
        let pat_idx = unit_pats[u];
        let mut load_smp = false;
        let mut browse_smp = false;
        let mut preview_smp = false;
        let mut clear_smp = false;
        let custom_smp = self.shared.samples.channel_name(u);

        match u {
            0 | 1 => {
                let (title, acc_col) = if u == 0 {
                    ("303 A", ACC_303_A)
                } else {
                    ("303 B", ACC_303_B)
                };
                let params = if u == 0 {
                    &mut self.params.tb303_1
                } else {
                    &mut self.params.tb303_2
                };
                let steps = if u == 0 {
                    &mut self.params.seq.patterns[pat_idx].tb303_1
                } else {
                    &mut self.params.seq.patterns[pat_idx].tb303_2
                };

                // Header: Dot + Model + Pattern + WAVE SAW/SQUARE + Custom Sample
                ui.horizontal(|ui| {
                    card_dot_header(ui, &format!("{title}  PATTERN {}", PATTERN_NAMES[pat_idx]), acc_col);
                    ui.add_space(12.0);
                    ui.label(RichText::new("WAVE").size(9.5).color(TXT_MUTED));
                    let saw = params.waveform == Waveform::Saw;
                    if ui
                        .add(
                            egui::Button::new(RichText::new("SAW").strong().size(9.5).color(if saw { TXT_MAIN } else { TXT_MUTED }))
                                .fill(if saw { BTN_ACTIVE_TAB } else { BG_CARD_INNER }),
                        )
                        .clicked()
                    {
                        params.waveform = Waveform::Saw;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("SQUARE").strong().size(9.5).color(if !saw { TXT_MAIN } else { TXT_MUTED }))
                                .fill(if !saw { BTN_ACTIVE_TAB } else { BG_CARD_INNER }),
                        )
                        .clicked()
                    {
                        params.waveform = Waveform::Square;
                    }

                    ui.separator();
                    if ui
                        .add(egui::Button::new(RichText::new("Provlyssna").strong().size(9.5).color(ACC_GREEN)).small())
                        .on_hover_text("Provlyssna på nuvarande ljud utan att ändra något")
                        .clicked()
                    {
                        preview_smp = true;
                    }
                    if let Some(sname) = &custom_smp {
                        ui.label(RichText::new(format!("SMP: {sname}")).size(10.0).color(ACC_CYAN));
                        if ui.small_button("X").clicked() {
                            clear_smp = true;
                        }
                    }
                    if ui.small_button("+ Ljud").on_hover_text("Välj en .wav / .flac / .xi-fil").clicked() {
                        load_smp = true;
                    }
                    if ui
                        .add(egui::Button::new(RichText::new("Bläddra & Provlyssna").size(9.5).color(ACC_303_B)).small())
                        .clicked()
                    {
                        browse_smp = true;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(self.tb303_clipboard.is_some(), egui::Button::new("Paste").small())
                            .clicked()
                        {
                            if let Some(c) = self.tb303_clipboard {
                                *steps = c;
                            }
                        }
                        if ui.small_button("Copy").clicked() {
                            self.tb303_clipboard = Some(*steps);
                        }
                    });
                });

                ui.add_space(10.0);

                // 6 Large Glowing Arc Knobs with Numeric Readouts!
                ui.horizontal(|ui| {
                    let gap = ((ui.available_width() - 420.0) / 7.0).clamp(8.0, 42.0);
                    arc_knob(ui, &mut params.tuning, -12.0..=12.0, 0.0, "TUNE", acc_col, 42.0, true);
                    ui.add_space(gap);
                    arc_knob(ui, &mut params.cutoff, 0.0..=1.0, 0.38, "CUTOFF", acc_col, 42.0, true);
                    ui.add_space(gap);
                    arc_knob(ui, &mut params.resonance, 0.0..=1.0, 0.65, "RESO", acc_col, 42.0, true);
                    ui.add_space(gap);
                    arc_knob(ui, &mut params.env_mod, 0.0..=1.0, 0.62, "ENV MOD", acc_col, 42.0, true);
                    ui.add_space(gap);
                    arc_knob(ui, &mut params.decay, 0.0..=1.0, 0.45, "DECAY", acc_col, 42.0, true);
                    ui.add_space(gap);
                    arc_knob(ui, &mut params.accent, 0.0..=1.0, 0.70, "ACCENT", acc_col, 42.0, true);
                });

                ui.add_space(14.0);

                // 5-Row × 16-Step Big Touch-Friendly Matrix (NOTE | UP | DOWN | ACCENT | SLIDE)
                let avail_w = ui.available_width();
                let label_w = 54.0_f32;
                let pad_w = ((avail_w - label_w - 16.0 * 4.0) / 16.0).clamp(32.0, 62.0);
                let pad_h = 40.0_f32;

                // Step numbers 1..16
                ui.horizontal(|ui| {
                    ui.add_space(label_w + 4.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for i in 0..NUM_STEPS {
                        let is_now = self.params.seq.playing && i == current_step;
                        let col = if is_now { acc_col } else { TXT_MUTED };
                        ui.add_sized(
                            Vec2::new(pad_w, 14.0),
                            egui::Label::new(RichText::new(format!("{}", i + 1)).monospace().size(9.5).color(col)),
                        );
                    }
                });

                // Row 1: NOTE
                ui.horizontal(|ui| {
                    ui.add_sized(Vec2::new(label_w, pad_h), egui::Label::new(RichText::new("NOTE").size(9.5).color(TXT_MUTED)));
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for i in 0..NUM_STEPS {
                        let st = &mut steps[i];
                        let is_now = self.params.seq.playing && i == current_step;
                        let txt = if st.gate { NOTE_NAMES[st.note as usize] } else { "-" };
                        let fill = if is_now {
                            Color32::from_rgb(56, 66, 86)
                        } else if st.gate {
                            Color32::from_rgb(38, 44, 58)
                        } else {
                            BG_CARD_INNER
                        };
                        let resp = ui
                            .add(
                                egui::Button::new(RichText::new(txt).strong().size(12.0).color(if st.gate { TXT_MAIN } else { TXT_MUTED }))
                                    .min_size(Vec2::new(pad_w, pad_h))
                                    .rounding(Rounding::same(4.0))
                                    .fill(fill),
                            )
                            .on_hover_text("Vänsterklick: på/+1 halvton | Högerklick: av");
                        if resp.clicked() {
                            if !st.gate {
                                st.gate = true;
                            } else {
                                st.note = (st.note + 1) % 12;
                            }
                        }
                        if resp.secondary_clicked() {
                            st.gate = false;
                        }
                    }
                });
                ui.add_space(4.0);

                // Row 2: UP (+1 oct)
                ui.horizontal(|ui| {
                    ui.add_sized(Vec2::new(label_w, pad_h), egui::Label::new(RichText::new("UP").size(9.5).color(TXT_MUTED)));
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for i in 0..NUM_STEPS {
                        let st = &mut steps[i];
                        let on = st.gate && st.octave > 0;
                        if ui
                            .add(
                                egui::Button::new("")
                                    .min_size(Vec2::new(pad_w, pad_h))
                                    .rounding(Rounding::same(4.0))
                                    .fill(if on { acc_col } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            st.octave = if st.octave > 0 { 0 } else { 1 };
                        }
                    }
                });
                ui.add_space(4.0);

                // Row 3: DOWN (-1 oct)
                ui.horizontal(|ui| {
                    ui.add_sized(Vec2::new(label_w, pad_h), egui::Label::new(RichText::new("DOWN").size(9.5).color(TXT_MUTED)));
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for i in 0..NUM_STEPS {
                        let st = &mut steps[i];
                        let on = st.gate && st.octave < 0;
                        if ui
                            .add(
                                egui::Button::new("")
                                    .min_size(Vec2::new(pad_w, pad_h))
                                    .rounding(Rounding::same(4.0))
                                    .fill(if on { acc_col } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            st.octave = if st.octave < 0 { 0 } else { -1 };
                        }
                    }
                });
                ui.add_space(4.0);

                // Row 4: ACCENT
                ui.horizontal(|ui| {
                    ui.add_sized(Vec2::new(label_w, pad_h), egui::Label::new(RichText::new("ACCENT").size(9.5).color(TXT_MUTED)));
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for i in 0..NUM_STEPS {
                        let st = &mut steps[i];
                        if ui
                            .add(
                                egui::Button::new("")
                                    .min_size(Vec2::new(pad_w, pad_h))
                                    .rounding(Rounding::same(4.0))
                                    .fill(if st.accent { acc_col } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            st.accent = !st.accent;
                        }
                    }
                });
                ui.add_space(4.0);

                // Row 5: SLIDE
                ui.horizontal(|ui| {
                    ui.add_sized(Vec2::new(label_w, pad_h), egui::Label::new(RichText::new("SLIDE").size(9.5).color(TXT_MUTED)));
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for i in 0..NUM_STEPS {
                        let st = &mut steps[i];
                        if ui
                            .add(
                                egui::Button::new("")
                                    .min_size(Vec2::new(pad_w, pad_h))
                                    .rounding(Rounding::same(4.0))
                                    .fill(if st.slide { acc_col } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            st.slide = !st.slide;
                        }
                    }
                });
            }
            2 | 3 => {
                let (title, acc_col) = if u == 2 {
                    ("808", ACC_808)
                } else {
                    ("909", ACC_909)
                };
                let params = if u == 2 {
                    &mut self.params.tr808
                } else {
                    &mut self.params.tr909
                };
                let pat = if u == 2 {
                    &mut self.params.seq.patterns[pat_idx].tr808
                } else {
                    &mut self.params.seq.patterns[pat_idx].tr909
                };

                ui.horizontal(|ui| {
                    card_dot_header(
                        ui,
                        &format!("{} ({title})  PATTERN {}", params.model.name(), PATTERN_NAMES[pat_idx]),
                        acc_col,
                    );
                    ui.separator();
                    if ui
                        .add(egui::Button::new(RichText::new("Provlyssna").strong().size(9.5).color(ACC_GREEN)).small())
                        .on_hover_text("Provlyssna på nuvarande trumljud (eller klicka BD/SD/LT/MT/HT/CP/CH/OH nedan)")
                        .clicked()
                    {
                        preview_smp = true;
                    }
                    if let Some(sname) = &custom_smp {
                        ui.label(RichText::new(format!("BD: {sname}")).size(10.0).color(ACC_CYAN));
                        if ui.small_button("X").clicked() {
                            clear_smp = true;
                        }
                    }
                    if ui.small_button("+ Ljud").on_hover_text("Välj en .wav / .flac / .xi-fil").clicked() {
                        load_smp = true;
                    }
                    if ui
                        .add(egui::Button::new(RichText::new("Bläddra & Provlyssna").size(9.5).color(ACC_303_B)).small())
                        .clicked()
                    {
                        browse_smp = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(self.drum_clipboard.is_some(), egui::Button::new("Paste").small())
                            .clicked()
                        {
                            if let Some(c) = &self.drum_clipboard {
                                *pat = c.clone();
                            }
                        }
                        if ui.small_button("Copy").clicked() {
                            self.drum_clipboard = Some(pat.clone());
                        }
                    });
                });

                ui.add_space(8.0);

                // 8 Voice Level Arc Knobs
                ui.horizontal(|ui| {
                    let gap = ((ui.available_width() - 480.0) / 9.0).clamp(4.0, 26.0);
                    for v in 0..NUM_DRUM_VOICES {
                        arc_knob(ui, &mut params.voice_levels[v], 0.0..=1.2, 0.85, DRUM_NAMES[v], acc_col, 34.0, false);
                        ui.add_space(gap);
                    }
                });

                ui.add_space(10.0);

                // Full 9-row × 16-step glowing Drum Matrix
                let avail_w = ui.available_width();
                let label_w = 42.0_f32;
                let pad_w = ((avail_w - label_w - 16.0 * 3.0) / 16.0).clamp(28.0, 56.0);
                let pad_h = 24.0_f32;

                let mut drum_audition_voice: Option<usize> = None;
                for v in 0..NUM_DRUM_VOICES {
                    ui.horizontal(|ui| {
                        if ui
                            .add_sized(
                                Vec2::new(label_w, pad_h),
                                egui::Button::new(RichText::new(DRUM_NAMES[v]).monospace().strong().size(10.0).color(acc_col))
                                    .fill(BG_CARD_INNER)
                                    .rounding(Rounding::same(3.0)),
                            )
                            .on_hover_text(format!("Klicka för att provlyssna på {}", DRUM_NAMES[v]))
                            .clicked()
                        {
                            drum_audition_voice = Some(v);
                        }
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for s in 0..NUM_STEPS {
                            let on = pat.steps[v][s];
                            let is_now = self.params.seq.playing && s == current_step;
                            let fill = if is_now && on {
                                Color32::WHITE
                            } else if on {
                                acc_col
                            } else if s % 4 == 0 {
                                Color32::from_rgb(26, 30, 40)
                            } else {
                                BG_CARD_INNER
                            };
                            if ui
                                .add(
                                    egui::Button::new("")
                                        .min_size(Vec2::new(pad_w, pad_h))
                                        .rounding(Rounding::same(3.0))
                                        .fill(fill),
                                )
                                .clicked()
                            {
                                pat.steps[v][s] = !on;
                            }
                        }
                    });
                    ui.add_space(3.0);
                }

                // Accent row
                ui.horizontal(|ui| {
                    ui.add_sized(
                        Vec2::new(label_w, pad_h),
                        egui::Label::new(RichText::new("ACC").monospace().strong().size(10.0).color(ACC_303_B)),
                    );
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for s in 0..NUM_STEPS {
                        let on = pat.accent[s];
                        if ui
                            .add(
                                egui::Button::new("")
                                    .min_size(Vec2::new(pad_w, pad_h))
                                    .rounding(Rounding::same(3.0))
                                    .fill(if on { ACC_303_B } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            pat.accent[s] = !on;
                        }
                    }
                });
                if let Some(dv) = drum_audition_voice {
                    self.shared.audition_unit(u, dv);
                }
            }
            _ => {}
        }

        if preview_smp {
            self.shared.audition_unit(u, 0);
        }
        if load_smp {
            self.handle_load_channel_sample(u);
        }
        if browse_smp {
            self.open_sound_browser(SoundBrowserTarget::RackChannel(u));
        }
        if clear_smp {
            self.shared.samples.clear_channel(u);
            self.status_text = Some((format!("Återställde CH0{} till inbyggt ljud", u + 1), false));
        }

        // Compact static waveform preview when a custom sample (.wav/.flac/.xi) is loaded on this unit
        if let Some(smp) = self.shared.samples.get_channel_sample(u) {
            ui.add_space(6.0);
            let col = match u {
                0 => ACC_303_A,
                1 => ACC_303_B,
                2 => ACC_808,
                _ => ACC_909,
            };
            crate::visualizer::draw_static_sample_waveform(
                ui,
                &smp.data,
                smp.loop_start,
                smp.loop_end,
                38.0,
                col,
                &format!(
                    "VÅGFORM: {} ({:.0} Hz{})",
                    smp.name,
                    smp.sample_rate,
                    if smp.loop_start.is_some() { ", LOOP" } else { "" }
                ),
            );
        }
    }

    // ========================================================================
    // TAB 2: TRACKER (Color-coded 4-CH Tracker — Screenshot 1!)
    // ========================================================================
    fn draw_tracker_tab(&mut self, ui: &mut Ui, unit_pats: [usize; 4], current_step: usize) {
        ui.horizontal(|ui| {
            let edit_col = if self.tracker_edit_mode { ACC_303_A } else { BTN_DARK };
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(if self.tracker_edit_mode { "EDIT: ON" } else { "EDIT: OFF" })
                            .strong()
                            .size(10.0)
                            .color(if self.tracker_edit_mode { INK_DARK } else { TXT_MAIN }),
                    )
                    .fill(edit_col),
                )
                .clicked()
            {
                self.tracker_edit_mode = !self.tracker_edit_mode;
            }
            ui.label(RichText::new("STEP:").size(9.5).color(TXT_MUTED));
            for st in 0..=4 {
                if ui.selectable_label(self.tracker_edit_step == st, format!("{st}")).clicked() {
                    self.tracker_edit_step = st;
                }
            }
            ui.label(RichText::new("OCT:").size(9.5).color(TXT_MUTED));
            for (o, l) in [(-1, "-1"), (0, "0"), (1, "+1")] {
                if ui.selectable_label(self.tracker_base_oct == o, l).clicked() {
                    self.tracker_base_oct = o;
                }
            }
            ui.separator();
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("VIS: {}", self.tracker_scope_mode.label()))
                            .strong()
                            .size(9.5)
                            .color(ACC_CYAN),
                    )
                    .fill(BTN_DARK),
                )
                .on_hover_text("Växla kanal-visualiserare mellan Vågform (WAVE) och Spektrum (SPEC)")
                .clicked()
            {
                self.tracker_scope_mode = self.tracker_scope_mode.toggle();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("NOTES Z-M, Q-U  |  REST DEL  |  DRUMS 1-8  |  SPACE PLAY")
                        .monospace()
                        .size(9.5)
                        .color(TXT_MUTED),
                );
            });
        });

        if self.tracker_edit_mode {
            self.handle_tracker_keyboard_input(ui.ctx(), unit_pats);
        }

        ui.add_space(8.0);

        let ch_waves = self
            .shared
            .visuals
            .try_lock()
            .map(|v| v.channel_waves)
            .unwrap_or([[0.0; 128]; 4]);

        // Color-coded 4-channel vertical tracker grid (matching Screenshot 1!)
        egui::Grid::new("terror_4ch_tracker")
            .spacing([14.0, 3.0])
            .show(ui, |ui| {
                // Colored underline headers + live per-channel mini scope/spectrum above each channel!
                ui.label(RichText::new("  ").monospace().size(10.0));
                ui.vertical(|ui| {
                    crate::visualizer::draw_mini_channel_scope(
                        ui,
                        &ch_waves[0],
                        136.0,
                        28.0,
                        ACC_303_A,
                        self.tracker_scope_mode,
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.label(RichText::new(format!("303 A {}", PATTERN_NAMES[unit_pats[0]])).strong().size(10.0).color(ACC_303_A));
                        mini_fx_toggle(ui, "D", &mut self.params.tb303_1.dist_send, ACC_303_A, "Distortion");
                        mini_fx_toggle(ui, "P", &mut self.params.tb303_1.pcf_send, ACC_303_A, "PCF Filter");
                        mini_fx_toggle(ui, "E", &mut self.params.tb303_1.delay_send, ACC_303_A, "Delay");
                    });
                    ui.label(RichText::new("NOTE   U  D  A  S").monospace().size(9.0).color(TXT_MUTED));
                });
                ui.vertical(|ui| {
                    crate::visualizer::draw_mini_channel_scope(
                        ui,
                        &ch_waves[1],
                        136.0,
                        28.0,
                        ACC_303_B,
                        self.tracker_scope_mode,
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.label(RichText::new(format!("303 B {}", PATTERN_NAMES[unit_pats[1]])).strong().size(10.0).color(ACC_303_B));
                        mini_fx_toggle(ui, "D", &mut self.params.tb303_2.dist_send, ACC_303_B, "Distortion");
                        mini_fx_toggle(ui, "P", &mut self.params.tb303_2.pcf_send, ACC_303_B, "PCF Filter");
                        mini_fx_toggle(ui, "E", &mut self.params.tb303_2.delay_send, ACC_303_B, "Delay");
                    });
                    ui.label(RichText::new("NOTE   U  D  A  S").monospace().size(9.0).color(TXT_MUTED));
                });
                ui.vertical(|ui| {
                    crate::visualizer::draw_mini_channel_scope(
                        ui,
                        &ch_waves[2],
                        160.0,
                        28.0,
                        ACC_808,
                        self.tracker_scope_mode,
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.label(RichText::new(format!("808 {}", PATTERN_NAMES[unit_pats[2]])).strong().size(10.0).color(ACC_808));
                        mini_fx_toggle(ui, "DIST", &mut self.params.tr808.dist_send, ACC_808, "Distortion");
                        mini_fx_toggle(ui, "PCF", &mut self.params.tr808.pcf_send, ACC_808, "PCF Filter");
                        mini_fx_toggle(ui, "DLY", &mut self.params.tr808.delay_send, ACC_808, "Delay");
                    });
                    ui.label(RichText::new("BD SD LT MT HT CP CH OH").monospace().size(9.0).color(TXT_MUTED));
                });
                ui.vertical(|ui| {
                    crate::visualizer::draw_mini_channel_scope(
                        ui,
                        &ch_waves[3],
                        160.0,
                        28.0,
                        ACC_909,
                        self.tracker_scope_mode,
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.label(RichText::new(format!("909 {}", PATTERN_NAMES[unit_pats[3]])).strong().size(10.0).color(ACC_909));
                        mini_fx_toggle(ui, "DIST", &mut self.params.tr909.dist_send, ACC_909, "Distortion");
                        mini_fx_toggle(ui, "PCF", &mut self.params.tr909.pcf_send, ACC_909, "PCF Filter");
                        mini_fx_toggle(ui, "DLY", &mut self.params.tr909.delay_send, ACC_909, "Delay");
                    });
                    ui.label(RichText::new("BD SD LT MT HT CP CH OH").monospace().size(9.0).color(TXT_MUTED));
                });
                ui.end_row();

                for row in 0..NUM_STEPS {
                    let is_now = self.params.seq.playing && row == current_step;
                    let row_col = if is_now {
                        ACC_303_A
                    } else if row % 4 == 0 {
                        TXT_MAIN
                    } else {
                        TXT_MUTED
                    };
                    ui.label(RichText::new(format!("{:02}", row + 1)).monospace().strong().size(11.5).color(row_col));

                    // 303 A
                    ui.push_id(("tr_a", row), |ui| {
                        let is_cur = self.tracker_cursor_row == row && self.tracker_cursor_ch == 0;
                        let st = &mut self.params.seq.patterns[unit_pats[0]].tb303_1[row];
                        if draw_modern_tracker_synth_cell(ui, st, is_now, is_cur, ACC_303_A) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 0;
                        }
                    });

                    // 303 B
                    ui.push_id(("tr_b", row), |ui| {
                        let is_cur = self.tracker_cursor_row == row && self.tracker_cursor_ch == 1;
                        let st = &mut self.params.seq.patterns[unit_pats[1]].tb303_2[row];
                        if draw_modern_tracker_synth_cell(ui, st, is_now, is_cur, ACC_303_B) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 1;
                        }
                    });

                    // 808 dots
                    ui.push_id(("tr_8", row), |ui| {
                        let is_cur = self.tracker_cursor_row == row && self.tracker_cursor_ch == 2;
                        let dp = &mut self.params.seq.patterns[unit_pats[2]].tr808;
                        if draw_modern_tracker_drum_dots(ui, dp, row, is_now, is_cur, ACC_808) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 2;
                        }
                    });

                    // 909 dots
                    ui.push_id(("tr_9", row), |ui| {
                        let is_cur = self.tracker_cursor_row == row && self.tracker_cursor_ch == 3;
                        let dp = &mut self.params.seq.patterns[unit_pats[3]].tr909;
                        if draw_modern_tracker_drum_dots(ui, dp, row, is_now, is_cur, ACC_909) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 3;
                        }
                    });

                    ui.end_row();
                }
            });
    }

    // ========================================================================
    // TAB 3: SONG (4-Track Horizontal Arrangement Grid — Screenshot 3!)
    // ========================================================================
    fn draw_song_tab(&mut self, ui: &mut Ui, current_bar: usize) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("SONG ARRANGEMENT").strong().size(12.0).color(TXT_MAIN));
            ui.add_space(10.0);
            if ui.button("+ Bar").clicked() {
                let p = self.params.seq.unit_patterns;
                self.params.seq.song_bars.push(p);
                self.params.seq.song_mode = true;
            }
            if ui
                .add_enabled(!self.params.seq.song_bars.is_empty(), egui::Button::new("- Bar"))
                .clicked()
            {
                self.params.seq.song_bars.pop();
            }
            if ui.button("Clear Song").clicked() {
                self.params.seq.song_bars.clear();
                self.params.seq.song_automation.clear();
                self.params.seq.song_initial_controls = None;
                self.params.seq.song_mode = false;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Vänsterklick: byt pattern | Högerklick: ta bort takt | Eller tryck REC för live-inspelning")
                        .size(10.0)
                        .color(TXT_MUTED),
                );
            });
        });

        ui.add_space(10.0);

        // Ensure at least 8 visible bar slots when empty so user can click to arrange immediately!
        let display_bars = self.params.seq.song_bars.len().max(12);
        let lanes = [
            ("303 A", ACC_303_A, 0usize),
            ("303 B", ACC_303_B, 1usize),
            ("808", ACC_808, 2usize),
            ("909", ACC_909, 3usize),
        ];

        egui::ScrollArea::horizontal()
            .id_salt("song_arr_hscroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                // Bar number ruler
                ui.horizontal(|ui| {
                    ui.add_space(68.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for b in 0..display_bars {
                        let is_playing_bar = self.params.seq.playing
                            && self.params.seq.song_mode
                            && !self.params.seq.song_bars.is_empty()
                            && (current_bar % self.params.seq.song_bars.len()) == b;
                        let col = if is_playing_bar { ACC_303_A } else { TXT_MUTED };
                        ui.add_sized(
                            Vec2::new(48.0, 16.0),
                            egui::Label::new(RichText::new(format!("{}", b + 1)).monospace().strong().size(10.0).color(col)),
                        );
                    }
                });
                ui.add_space(4.0);

                // 4 horizontal colored lanes
                for (name, col, lane_idx) in lanes {
                    ui.horizontal(|ui| {
                        let (lbl_rect, _) = ui.allocate_exact_size(Vec2::new(64.0, 62.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            egui::pos2(lbl_rect.left() + 8.0, lbl_rect.center().y),
                            3.5,
                            col,
                        );
                        ui.painter().text(
                            egui::pos2(lbl_rect.left() + 18.0, lbl_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            name,
                            egui::FontId::proportional(11.0),
                            col,
                        );
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for b in 0..display_bars {
                            let has_bar = b < self.params.seq.song_bars.len();
                            let is_playing_bar = self.params.seq.playing
                                && self.params.seq.song_mode
                                && has_bar
                                && (current_bar % self.params.seq.song_bars.len()) == b;

                            let (lbl, fill, txt_col) = if has_bar {
                                let p = self.params.seq.song_bars[b][lane_idx].min(NUM_PATTERNS - 1);
                                (PATTERN_NAMES[p], col, INK_DARK)
                            } else {
                                ("OFF", BG_CARD_INNER, Color32::from_rgb(60, 66, 80))
                            };

                            let stroke = if is_playing_bar {
                                Stroke::new(2.0_f32, Color32::WHITE)
                            } else {
                                Stroke::new(1.0_f32, BORDER_SUBTLE)
                            };

                            let resp = ui.add(
                                egui::Button::new(RichText::new(lbl).strong().size(11.0).color(txt_col))
                                    .min_size(Vec2::new(48.0, 62.0))
                                    .rounding(Rounding::same(5.0))
                                    .fill(fill)
                                    .stroke(stroke),
                            );
                            if resp.clicked() {
                                while self.params.seq.song_bars.len() <= b {
                                    self.params.seq.song_bars.push(self.params.seq.unit_patterns);
                                }
                                let next = (self.params.seq.song_bars[b][lane_idx] + 1) % NUM_PATTERNS;
                                self.params.seq.song_bars[b][lane_idx] = next;
                                self.params.seq.song_mode = true;
                            }
                            if resp.secondary_clicked() && has_bar {
                                self.params.seq.song_bars.remove(b);
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            });
    }

    // ========================================================================
    // TAB 4: MODULES (.XRNS Renoise Editor + .MID/.XM/.MOD/.S3M/.IT Player)
    // ========================================================================
    fn draw_modules_tab(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("Öppna .rns / .xrns / .sid / .mid / .xm / .mod").clicked() {
                self.handle_open_tracker_module();
            }
            if ui.button("Ny Renoise-låt").clicked() {
                let sr = self.shared.get_sample_rate();
                let msg = self.tracker.new_blank_xrns_session(sr);
                self.xrns_cursor_row = 0;
                self.xrns_cursor_ch = 0;
                self.status_text = Some((msg, false));
            }
            if self.tracker.info.is_some() {
                let mod_playing = self.tracker.shared.playing.load(Ordering::Relaxed);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if mod_playing { "PAUSE" } else { "PLAY MOD" })
                                .strong()
                                .size(10.0)
                                .color(INK_DARK),
                        )
                        .fill(if mod_playing { ACC_303_A } else { ACC_GREEN }),
                    )
                    .clicked()
                {
                    self.tracker.set_playing(!mod_playing);
                }
                if ui.small_button("RESTART").clicked() {
                    self.tracker.restart();
                }
                let mut vol = self.tracker.shared.volume();
                ui.label(RichText::new("VOL:").size(9.5).color(TXT_MUTED));
                if ui
                    .add(egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false))
                    .changed()
                {
                    self.tracker.shared.set_volume(vol);
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("VIS: {}", self.tracker_scope_mode.label()))
                                .strong()
                                .size(9.0)
                                .color(ACC_CYAN),
                        )
                        .fill(BTN_DARK),
                    )
                    .on_hover_text("Växla kanal-visualiserare mellan Vågform (WAVE) och Spektrum (SPEC)")
                    .clicked()
                {
                    self.tracker_scope_mode = self.tracker_scope_mode.toggle();
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Export MP3").strong().size(9.5).color(INK_DARK))
                            .fill(ACC_303_A),
                    )
                    .on_hover_text("Exportera öppen .SID / .XM / .MOD / .S3M / .IT / .MID / .XRNS till 320 kbps MP3")
                    .clicked()
                {
                    let default_name = self
                        .tracker
                        .info
                        .as_ref()
                        .map(|i| format!("{}.mp3", i.title.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")))
                        .unwrap_or_else(|| "tracker_export.mp3".to_string());
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("Exportera Tracker-låt till MP3 (320 kbps)")
                        .set_file_name(&default_name)
                        .add_filter("MP3 Audio (.mp3)", &["mp3"])
                        .save_file()
                    {
                        match export_tracker_audio(&path, true, &self.tracker, &self.params) {
                            Ok(msg) => self.status_text = Some((msg, false)),
                            Err(err) => self.status_text = Some((err, true)),
                        }
                    }
                }
                if ui
                    .small_button("Export WAV")
                    .on_hover_text("Exportera öppen .SID / .XM / .MOD / .S3M / .IT / .MID / .XRNS till 16-bit WAV")
                    .clicked()
                {
                    let default_name = self
                        .tracker
                        .info
                        .as_ref()
                        .map(|i| format!("{}.wav", i.title.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")))
                        .unwrap_or_else(|| "tracker_export.wav".to_string());
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("Exportera Tracker-låt till WAV")
                        .set_file_name(&default_name)
                        .add_filter("WAV Audio (.wav)", &["wav"])
                        .save_file()
                    {
                        match export_tracker_audio(&path, false, &self.tracker, &self.params) {
                            Ok(msg) => self.status_text = Some((msg, false)),
                            Err(err) => self.status_text = Some((err, true)),
                        }
                    }
                }
            }
        });

        ui.add_space(6.0);

        if self.tracker.info.is_none() {
            ui.add_space(28.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Öppna en .sid (C64), .xrns, .mid, .xm, .mod, .s3m eller .it — eller skapa en ny Renoise-låt ovan!").size(12.5).color(TXT_MUTED));
            });
            return;
        }

        let (title, format, num_channels, num_instruments, duration_secs, total_rows, vis_ch) = {
            let info = self.tracker.info.as_ref().unwrap();
            let vc = info.rows.first().map(|r| r.cells.len()).unwrap_or(info.num_channels);
            (
                info.title.clone(),
                info.format.clone(),
                info.num_channels,
                info.num_instruments,
                info.duration_secs,
                info.rows.len(),
                vc,
            )
        };

        if ui.ctx().input(|i| i.key_pressed(egui::Key::Space)) {
            let p = self.tracker.shared.playing.load(Ordering::Relaxed);
            self.tracker.set_playing(!p);
        }

        let cur_tl = self.tracker.shared.current_timeline_idx.load(Ordering::Relaxed);
        let cur_ord = self.tracker.shared.current_order.load(Ordering::Relaxed);
        let cur_pat = self.tracker.shared.current_pattern.load(Ordering::Relaxed);
        let cur_row = self.tracker.shared.current_row.load(Ordering::Relaxed);
        let cur_bpm = self.tracker.shared.current_bpm.load(Ordering::Relaxed);
        let pos_s = self.tracker.shared.pos_ms.load(Ordering::Relaxed) as f64 / 1000.0;

        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{title} [{format}]")).strong().size(12.5).color(ACC_303_B));
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "ORD {:02X}  PAT {:02X}  ROW {:02X}  BPM {:03}  |  {:02}:{:02}/{:02}:{:02} ({num_channels}ch)",
                    cur_ord,
                    cur_pat,
                    cur_row,
                    cur_bpm,
                    (pos_s / 60.0) as u32,
                    (pos_s % 60.0) as u32,
                    (duration_secs / 60.0) as u32,
                    (duration_secs % 60.0) as u32
                ))
                .monospace()
                .size(10.5)
                .color(ACC_CYAN),
            );
        });

        // Dedicated Commodore 64 MOS 6581 SID Monitor & Subtune Player
        if let Some(meta) = self.tracker.sid_meta.clone() {
            let cur_sub = self.tracker.shared.sid_current_subsong.load(Ordering::Relaxed);
            let voices = self
                .tracker
                .shared
                .sid_voices
                .try_lock()
                .map(|g| g.clone())
                .unwrap_or_default();

            ui.add_space(8.0);
            Frame::none()
                .fill(BG_CARD_INNER)
                .stroke(Stroke::new(1.0_f32, ACC_CYAN))
                .rounding(Rounding::same(6.0))
                .inner_margin(Margin::same(10.0))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("COMMODORE 64 — MOS 6581 SID").strong().size(12.0).color(ACC_CYAN));
                            ui.separator();
                            if !meta.author.is_empty() {
                                ui.label(RichText::new(format!("Av: {}", meta.author)).size(11.0).color(TXT_MAIN));
                            }
                            if !meta.released.is_empty() {
                                ui.label(RichText::new(format!("({})", meta.released)).size(10.5).color(TXT_MUTED));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if meta.songs > 1 {
                                    if ui.small_button(">").clicked() {
                                        let next = if cur_sub >= meta.songs { 1 } else { cur_sub + 1 };
                                        self.tracker.sid_select_subsong(next);
                                    }
                                    ui.label(
                                        RichText::new(format!("SUBTUNE {cur_sub} / {}", meta.songs))
                                            .monospace()
                                            .strong()
                                            .size(10.5)
                                            .color(ACC_303_B),
                                    );
                                    if ui.small_button("<").clicked() {
                                        let prev = if cur_sub <= 1 { meta.songs } else { cur_sub - 1 };
                                        self.tracker.sid_select_subsong(prev);
                                    }
                                } else {
                                    ui.label(RichText::new("SUBTUNE 1 / 1").monospace().size(10.0).color(TXT_MUTED));
                                }
                            });
                        });

                        ui.add_space(10.0);
                        let vcols = [ACC_303_A, ACC_303_B, ACC_808];
                        ui.columns(3, |cols| {
                            for (i, v) in voices.iter().enumerate() {
                                let col = vcols[i];
                                Frame::none()
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, if v.gate { col } else { BORDER_SUBTLE }))
                                    .rounding(Rounding::same(5.0))
                                    .inner_margin(Margin::same(10.0))
                                    .show(&mut cols[i], |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                let (dr, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), egui::Sense::hover());
                                                ui.painter().circle_filled(
                                                    dr.center(),
                                                    4.0,
                                                    if v.gate { col } else { TXT_MUTED },
                                                );
                                                ui.label(RichText::new(format!("SID VOICE {}", i + 1)).strong().size(10.5).color(col));
                                                ui.add_space(8.0);
                                                ui.label(
                                                    RichText::new(&v.waveform)
                                                        .monospace()
                                                        .strong()
                                                        .size(10.5)
                                                        .color(if v.gate { TXT_MAIN } else { TXT_MUTED }),
                                                );
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&v.note)
                                                        .monospace()
                                                        .strong()
                                                        .size(20.0)
                                                        .color(if v.gate { Color32::WHITE } else { TXT_MUTED }),
                                                );
                                                ui.add_space(10.0);
                                                ui.label(
                                                    RichText::new(format!("{:6.1} Hz  PW {:2}%", v.freq_hz, v.pw_pct))
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(TXT_MUTED),
                                                );
                                            });
                                        });
                                    });
                            }
                        });
                        ui.add_space(10.0);
                        let mut edit_sid_clicked = false;
                        let mut edit_sid_and_link = false;
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Redigera .SID i Trackern (3-spårs)")
                                            .strong()
                                            .size(10.5)
                                            .color(INK_DARK),
                                    )
                                    .fill(ACC_303_B),
                                )
                                .on_hover_text(
                                    "Transkribera nuvarande SID-subtune till redigerbar 3-kanals tracker med SID-ljud (Pulse/Saw/Tri/Noise)",
                                )
                                .clicked()
                            {
                                edit_sid_clicked = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Redigera & Link -> ReBorn (303/808)")
                                            .strong()
                                            .size(10.5)
                                            .color(INK_DARK),
                                    )
                                    .fill(ACC_303_A),
                                )
                                .on_hover_text(
                                    "Konvertera .SID till redigerbar tracker och koppla CH01-CH03 direkt till 303 A, 303 B och 808",
                                )
                                .clicked()
                            {
                                edit_sid_and_link = true;
                            }
                        });
                        if edit_sid_clicked || edit_sid_and_link {
                            let sr = self.shared.get_sample_rate();
                            match self.tracker.convert_loaded_sid_to_xrns_editor(sr) {
                                Ok(msg) => {
                                    self.xrns_cursor_row = 0;
                                    self.xrns_cursor_ch = 0;
                                    if edit_sid_and_link {
                                        let link_msg = self.tracker.xrns_toggle_auto_link_reborn();
                                        self.status_text = Some((link_msg, false));
                                    } else {
                                        self.status_text = Some((msg, false));
                                    }
                                }
                                Err(err) => self.status_text = Some((err, true)),
                            }
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Tips: Du kan även välja \"SID-6581\" som syntmodell på 303 A eller 303 B ovan för eget C64-ljud i sequencer & tracker!")
                                .size(10.0)
                                .color(TXT_MUTED),
                        );
                    });
                });
            return;
        }

        if total_rows == 0 {
            return;
        }

        let is_xrns = self.tracker.is_xrns();
        let mut xrns_load_ch: Option<usize> = None;
        let mut xrns_browse_ch: Option<usize> = None;
        let mut xrns_preview_ch: Option<usize> = None;
        let mut xrns_remove_smp_ch: Option<usize> = None;
        let mut xrns_clear_ch: Option<usize> = None;
        let mut xrns_mute_ch: Option<usize> = None;
        let mut xrns_solo_ch: Option<usize> = None;
        let mut xrns_vol_change: Option<(usize, f32)> = None;
        let mut xrns_pan_change: Option<(usize, f32)> = None;
        let mut xrns_target_change: Option<(usize, crate::xrns::ChannelTarget)> = None;

        if !is_xrns && self.tracker.loaded_xmrs_bytes.is_some() {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Redigera & Byt ljud (Renoise-editor)").strong().size(10.5).color(INK_DARK))
                            .fill(ACC_303_B),
                    )
                    .clicked()
                {
                    let sr = self.shared.get_sample_rate();
                    match self.tracker.convert_loaded_module_to_xrns_editor(sr) {
                        Ok(msg) => {
                            self.xrns_cursor_row = 0;
                            self.xrns_cursor_ch = 0;
                            self.status_text = Some((msg, false));
                        }
                        Err(err) => self.status_text = Some((err, true)),
                    }
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Link -> ReBorn (303/808/909)").strong().size(10.5).color(INK_DARK))
                            .fill(ACC_303_A),
                    )
                    .on_hover_text("Konvertera modul till editorn och koppla CH01-CH04 direkt till 303 A, 303 B, 808 & 909")
                    .clicked()
                {
                    let sr = self.shared.get_sample_rate();
                    match self.tracker.convert_loaded_module_to_xrns_editor(sr) {
                        Ok(_) => {
                            self.xrns_cursor_row = 0;
                            self.xrns_cursor_ch = 0;
                            let link_msg = self.tracker.xrns_toggle_auto_link_reborn();
                            self.status_text = Some((link_msg, false));
                        }
                        Err(err) => self.status_text = Some((err, true)),
                    }
                }
            });
        }

        if is_xrns {
            ui.add_space(4.0);
            let mut save_xrns_clicked = false;
            let mut append_pat_clicked = false;
            let mut add_ch_clicked = false;
            let mut remove_ch_clicked = false;
            let mut auto_link_clicked = false;
            let mut tempo_changed: Option<(f32, usize)> = None;

            ui.horizontal(|ui| {
                let edit_col = if self.xrns_edit_mode { ACC_303_A } else { BTN_DARK };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if self.xrns_edit_mode { "EDIT: ON" } else { "EDIT: OFF" })
                                .strong()
                                .size(9.5)
                                .color(if self.xrns_edit_mode { INK_DARK } else { TXT_MAIN }),
                        )
                        .fill(edit_col),
                    )
                    .clicked()
                {
                    self.xrns_edit_mode = !self.xrns_edit_mode;
                }
                ui.label(RichText::new("STEP:").size(9.0).color(TXT_MUTED));
                for st in 0..=4 {
                    if ui.selectable_label(self.xrns_edit_step == st, format!("{st}")).clicked() {
                        self.xrns_edit_step = st;
                    }
                }
                ui.label(RichText::new("OCT:").size(9.0).color(TXT_MUTED));
                ui.add(egui::DragValue::new(&mut self.xrns_base_oct).range(1..=7));
                ui.label(RichText::new("INST:").size(9.0).color(TXT_MUTED));
                let max_inst = num_instruments.saturating_sub(1);
                if self.xrns_selected_inst > max_inst {
                    self.xrns_selected_inst = 0;
                }
                ui.add(egui::DragValue::new(&mut self.xrns_selected_inst).range(0..=max_inst).prefix("0x"));
                if ui
                    .add(egui::Button::new(RichText::new("Provlyssna").size(9.0).color(ACC_GREEN)).small())
                    .on_hover_text("Provlyssna på valt instrument (INST) utan att ändra låten")
                    .clicked()
                {
                    if let Some(smp) = self.tracker.xrns_get_instrument_preview(self.xrns_selected_inst) {
                        self.shared.preview_sample(smp);
                    }
                }

                if let Some(song) = &self.tracker.xrns_song {
                    let mut bpm = song.bpm;
                    let mut lpb = song.lpb;
                    ui.label(RichText::new("BPM:").size(9.0).color(TXT_MUTED));
                    let bc = ui.add(egui::DragValue::new(&mut bpm).range(40.0..=260.0)).changed();
                    ui.label(RichText::new("LPB:").size(9.0).color(TXT_MUTED));
                    let lc = ui.add(egui::DragValue::new(&mut lpb).range(1..=16)).changed();
                    if bc || lc {
                        tempo_changed = Some((bpm, lpb));
                    }
                }

                if ui.small_button("+Pat").clicked() {
                    append_pat_clicked = true;
                }
                if ui.small_button("+Ch").clicked() {
                    add_ch_clicked = true;
                }
                if ui.add_enabled(vis_ch > 1, egui::Button::new("-Ch").small()).clicked() {
                    remove_ch_clicked = true;
                }
                let any_linked = self.tracker.xrns_any_linked();
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if any_linked { "LINKED: REBORN" } else { "Link -> ReBorn" })
                                .strong()
                                .size(9.5)
                                .color(if any_linked { INK_DARK } else { ACC_303_A }),
                        )
                        .fill(if any_linked { ACC_303_A } else { BTN_DARK }),
                    )
                    .on_hover_text("Koppla CH01-CH04 till 303 A, 303 B, 808 & 909 (klicka igen för att koppla loss)")
                    .clicked()
                {
                    auto_link_clicked = true;
                }
                if ui
                    .add(egui::Button::new(RichText::new("Spara .xrns").strong().size(9.5).color(INK_DARK)).fill(ACC_GREEN))
                    .clicked()
                {
                    save_xrns_clicked = true;
                }
            });

            if auto_link_clicked {
                let msg = self.tracker.xrns_toggle_auto_link_reborn();
                self.status_text = Some((msg, false));
            }

            // Tracker FX editor bar (0xy Arp, 1xx Slide Up, 2xx Slide Down, 4xy Vibrato, Axy Fade, Cxx Vol, E0x Retrig)
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new("FX:").strong().size(9.5).color(ACC_CYAN));
                let presets: [(&str, u8, u8); 8] = [
                    ("037 Arp-m", 0x0, 0x37),
                    ("047 Arp-M", 0x0, 0x47),
                    ("106 Up", 0x1, 0x06),
                    ("206 Dn", 0x2, 0x06),
                    ("454 Vib", 0x4, 0x54),
                    ("A06 Fade", 0xA, 0x06),
                    ("E02 Retrig", 0xE, 0x02),
                    ("C20 Vol", 0xC, 0x20),
                ];
                for (lbl, c, p) in presets {
                    let sel = self.xrns_fx_cmd == c && self.xrns_fx_param == p;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(lbl)
                                    .monospace()
                                    .size(8.5)
                                    .color(if sel { INK_DARK } else { TXT_MAIN }),
                            )
                            .fill(if sel { ACC_CYAN } else { BTN_DARK })
                            .small(),
                        )
                        .clicked()
                    {
                        self.xrns_fx_cmd = c;
                        self.xrns_fx_param = p;
                    }
                }
                ui.separator();
                ui.label(RichText::new("Cmd:").size(8.5).color(TXT_MUTED));
                ui.add(egui::DragValue::new(&mut self.xrns_fx_cmd).range(0..=15).hexadecimal(1, false, true));
                ui.label(RichText::new("Par:").size(8.5).color(TXT_MUTED));
                ui.add(egui::DragValue::new(&mut self.xrns_fx_param).range(0..=255).hexadecimal(2, false, true));
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("Sätt {:X}{:02X} (F)", self.xrns_fx_cmd, self.xrns_fx_param))
                                .strong()
                                .size(9.0)
                                .color(INK_DARK),
                        )
                        .fill(ACC_303_B)
                        .small(),
                    )
                    .on_hover_text("Lägg till vald tracker-effekt på markerad rad/kanal (eller tryck F i EDIT: ON)")
                    .clicked()
                {
                    let r = self.xrns_cursor_row.min(total_rows.saturating_sub(1));
                    let c = self.xrns_cursor_ch.min(vis_ch.saturating_sub(1));
                    self.tracker
                        .xrns_set_cell_fx(r, c, Some((self.xrns_fx_cmd, self.xrns_fx_param)));
                }
                if ui.small_button("Rensa FX").clicked() {
                    let r = self.xrns_cursor_row.min(total_rows.saturating_sub(1));
                    let c = self.xrns_cursor_ch.min(vis_ch.saturating_sub(1));
                    self.tracker.xrns_set_cell_fx(r, c, None);
                }
            });

            if let Some((bpm, lpb)) = tempo_changed {
                self.tracker.xrns_set_tempo(bpm, lpb);
            }
            if append_pat_clicked {
                self.tracker.xrns_append_pattern(64);
            }
            if add_ch_clicked {
                self.tracker.xrns_add_channel();
            }
            if remove_ch_clicked {
                self.tracker.xrns_remove_channel();
                self.xrns_cursor_ch = self.xrns_cursor_ch.min(vis_ch.saturating_sub(2));
            }
            if save_xrns_clicked {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Spara redigerad Renoise-låt (.xrns)")
                    .set_file_name("min_renoise_lat.xrns")
                    .add_filter("Renoise Song (.xrns)", &["xrns"])
                    .save_file()
                {
                    match self.tracker.xrns_save(&path) {
                        Ok(msg) => self.status_text = Some((msg, false)),
                        Err(err) => self.status_text = Some((err, true)),
                    }
                }
            }
            if self.xrns_edit_mode {
                self.handle_xrns_keyboard_input(ui.ctx(), total_rows, vis_ch);
            }
        }

        ui.add_space(4.0);

        let mod_playing = self.tracker.shared.playing.load(Ordering::Relaxed);
        let focus_row = if is_xrns && !mod_playing {
            self.xrns_cursor_row.min(total_rows - 1)
        } else {
            cur_tl.min(total_rows - 1)
        };
        let center = cur_tl.min(total_rows - 1);
        let start = focus_row.saturating_sub(11);
        let end = (start + 24).min(total_rows);

        let mut seek_target: Option<usize> = None;
        let mut cell_add_step: Option<(usize, usize)> = None;
        let mut cell_delete: Option<(usize, usize)> = None;

        let xrns_waves = self
            .tracker
            .shared
            .xrns_channel_waves
            .try_lock()
            .map(|w| *w)
            .unwrap_or([[0.0; 64]; 16]);
        let rack_ch_waves = self
            .shared
            .visuals
            .try_lock()
            .map(|v| v.channel_waves)
            .unwrap_or([[0.0; 128]; 4]);

        if let Some(info_ref) = self.tracker.info.as_ref() {
            let actual_end = end.min(info_ref.rows.len());
            egui::ScrollArea::horizontal()
                .id_salt("mod_tracker_hscroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .show(ui, |ui| {
                    egui::Grid::new("mod_tracker_rows").spacing([5.0, 2.0]).show(ui, |ui| {
                        ui.label(RichText::new("POS ROW").monospace().strong().size(10.0).color(TXT_MUTED));
                        for ch in 0..vis_ch {
                            if is_xrns {
                                let muted = self.tracker.xrns_channel_muted.get(ch).copied().unwrap_or(false);
                                let solo = self.tracker.xrns_channel_solo.get(ch).copied().unwrap_or(false);
                                let ch_vol = self.tracker.xrns_channel_vol.get(ch).copied().unwrap_or(1.0);
                                let ch_pan = self.tracker.xrns_channel_pan.get(ch).copied().unwrap_or(0.0);
                                let custom_name = self.tracker.xrns_channel_custom.get(ch).and_then(|o| o.as_deref());
                                let target = self
                                    .tracker
                                    .xrns_channel_targets
                                    .get(ch)
                                    .copied()
                                    .unwrap_or(crate::xrns::ChannelTarget::Sample);
                                let target_col = match target {
                                    crate::xrns::ChannelTarget::Sample => BTN_DARK,
                                    crate::xrns::ChannelTarget::Synth1 => ACC_303_A,
                                    crate::xrns::ChannelTarget::Synth2 => ACC_303_B,
                                    crate::xrns::ChannelTarget::Drum808 => ACC_808,
                                    crate::xrns::ChannelTarget::Drum909 => ACC_909,
                                };
                                let border_col = if target == crate::xrns::ChannelTarget::Sample {
                                    BORDER_SUBTLE
                                } else {
                                    target_col
                                };
                                Frame::none()
                                    .fill(BG_CARD_INNER)
                                    .stroke(Stroke::new(1.0_f32, border_col))
                                    .rounding(Rounding::same(3.0))
                                    .inner_margin(Margin::symmetric(3.0, 2.0))
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            let scope_col = if target == crate::xrns::ChannelTarget::Sample {
                                                ACC_CYAN
                                            } else {
                                                target_col
                                            };
                                            let scope_samples: &[f32] = if let Some(u) = target.unit_index() {
                                                &rack_ch_waves[u]
                                            } else if ch < 16 {
                                                &xrns_waves[ch]
                                            } else {
                                                &[]
                                            };
                                            crate::visualizer::draw_mini_channel_scope(
                                                ui,
                                                scope_samples,
                                                86.0,
                                                22.0,
                                                if muted { TXT_MUTED } else { scope_col },
                                                self.tracker_scope_mode,
                                            );
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                ui.label(
                                                    RichText::new(format!("CH{:02}", ch + 1))
                                                        .monospace()
                                                        .strong()
                                                        .size(9.5)
                                                        .color(if muted {
                                                            TXT_MUTED
                                                        } else if target != crate::xrns::ChannelTarget::Sample {
                                                            target_col
                                                        } else {
                                                            ACC_303_B
                                                        }),
                                                );
                                                if ui
                                                    .add(
                                                        egui::Button::new(RichText::new("M").size(8.5).color(Color32::WHITE))
                                                            .fill(if muted { ACC_RED } else { BTN_DARK })
                                                            .small(),
                                                    )
                                                    .on_hover_text("Mute kanal")
                                                    .clicked()
                                                {
                                                    xrns_mute_ch = Some(ch);
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("S")
                                                                .size(8.5)
                                                                .color(if solo { INK_DARK } else { Color32::WHITE }),
                                                        )
                                                        .fill(if solo { ACC_303_B } else { BTN_DARK })
                                                        .small(),
                                                    )
                                                    .on_hover_text("Solo kanal")
                                                    .clicked()
                                                {
                                                    xrns_solo_ch = Some(ch);
                                                }
                                                if ui.small_button("C").on_hover_text("Rensa kanal").clicked() {
                                                    xrns_clear_ch = Some(ch);
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(RichText::new(">").strong().size(8.5).color(ACC_GREEN))
                                                            .fill(BTN_DARK)
                                                            .small(),
                                                    )
                                                    .on_hover_text("Provlyssna på kanalens befintliga ljud")
                                                    .clicked()
                                                {
                                                    xrns_preview_ch = Some(ch);
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                let tgt_resp = ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(target.label())
                                                                .strong()
                                                                .size(8.5)
                                                                .color(if target == crate::xrns::ChannelTarget::Sample {
                                                                    TXT_MUTED
                                                                } else {
                                                                    INK_DARK
                                                                }),
                                                        )
                                                        .fill(target_col)
                                                        .small(),
                                                    )
                                                    .on_hover_text(
                                                        "Vänsterklick: byt instrument (SMP -> 303 A -> 303 B -> 808 -> 909) | Högerklick: återställ SMP",
                                                    );
                                                if tgt_resp.clicked() {
                                                    xrns_target_change = Some((ch, target.next()));
                                                }
                                                if tgt_resp.secondary_clicked() {
                                                    xrns_target_change =
                                                        Some((ch, crate::xrns::ChannelTarget::Sample));
                                                }
                                                if target == crate::xrns::ChannelTarget::Sample {
                                                    if ui.small_button("+Ljud").on_hover_text("Välj .wav / .flac / .xi").clicked() {
                                                        xrns_load_ch = Some(ch);
                                                    }
                                                    if ui
                                                        .small_button("B")
                                                        .on_hover_text("Bläddra & Provlyssna ljud i mapp")
                                                        .clicked()
                                                    {
                                                        xrns_browse_ch = Some(ch);
                                                    }
                                                    if let Some(cn) = custom_name {
                                                        let short: String = cn.chars().take(5).collect();
                                                        ui.label(RichText::new(short).size(8.0).color(ACC_CYAN));
                                                        if ui.small_button("X").clicked() {
                                                            xrns_remove_smp_ch = Some(ch);
                                                        }
                                                    }
                                                }
                                            });
                                            // Per-channel Volume & Pan controls (drag to adjust, right-click to reset)
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                let mut vol_pct = (ch_vol * 100.0).round() as i32;
                                                let v_resp = ui
                                                    .add(
                                                        egui::DragValue::new(&mut vol_pct)
                                                            .range(0..=200)
                                                            .speed(1.0)
                                                            .prefix("V")
                                                            .suffix("%"),
                                                    )
                                                    .on_hover_text("Kanalvolym (dra upp/ner, högerklick = 100%)");
                                                if v_resp.changed() {
                                                    xrns_vol_change = Some((ch, vol_pct as f32 / 100.0));
                                                }
                                                if v_resp.secondary_clicked() {
                                                    xrns_vol_change = Some((ch, 1.0));
                                                }

                                                let mut pan_i = (ch_pan * 100.0).round() as i32;
                                                let p_resp = ui
                                                    .add(
                                                        egui::DragValue::new(&mut pan_i)
                                                            .range(-100..=100)
                                                            .speed(1.5)
                                                            .prefix("P"),
                                                    )
                                                    .on_hover_text("Panorering (-100 Vänster .. 0 Center .. +100 Höger, högerklick = 0)");
                                                if p_resp.changed() {
                                                    xrns_pan_change = Some((ch, pan_i as f32 / 100.0));
                                                }
                                                if p_resp.secondary_clicked() {
                                                    xrns_pan_change = Some((ch, 0.0));
                                                }
                                            });
                                        });
                                    });
                            } else {
                                ui.label(RichText::new(format!(" CH{:02} ", ch + 1)).monospace().strong().size(10.0).color(ACC_CYAN));
                            }
                        }
                        ui.end_row();

                        for idx in start..actual_end {
                            let r = &info_ref.rows[idx];
                            let is_cur = idx == center;
                            let bg = if is_cur {
                                Color32::from_rgb(38, 68, 108)
                            } else if r.row_idx % 4 == 0 {
                                Color32::from_rgb(20, 24, 34)
                            } else {
                                BG_CARD_INNER
                            };
                            let row_txt = format!("{:02X}:{:02X}", r.order_idx, r.row_idx);
                            if ui
                                .add(egui::Button::new(RichText::new(row_txt).monospace().size(10.5).color(if is_cur { ACC_303_B } else { TXT_MUTED })).fill(bg))
                                .clicked()
                            {
                                seek_target = Some(idx);
                            }
                            for (ch, cell) in r.cells.iter().enumerate() {
                                let linked_col = self
                                    .tracker
                                    .xrns_channel_targets
                                    .get(ch)
                                    .copied()
                                    .and_then(|t| match t {
                                        crate::xrns::ChannelTarget::Sample => None,
                                        crate::xrns::ChannelTarget::Synth1 => Some(ACC_303_A),
                                        crate::xrns::ChannelTarget::Synth2 => Some(ACC_303_B),
                                        crate::xrns::ChannelTarget::Drum808 => Some(ACC_808),
                                        crate::xrns::ChannelTarget::Drum909 => Some(ACC_909),
                                    });
                                let c_col = if is_cur {
                                    Color32::WHITE
                                } else if cell.starts_with("---") {
                                    Color32::from_rgb(65, 74, 90)
                                } else if cell.starts_with("OFF") || cell.starts_with("===") {
                                    ACC_RED
                                } else {
                                    linked_col.unwrap_or(ACC_GREEN)
                                };
                                if is_xrns {
                                    let is_cursor = idx == self.xrns_cursor_row && ch == self.xrns_cursor_ch;
                                    let resp = ui.add(
                                        egui::Button::new(RichText::new(cell).monospace().size(10.5).color(c_col))
                                            .fill(if is_cursor { Color32::from_rgb(30, 96, 128) } else { bg })
                                            .frame(is_cursor),
                                    );
                                    if resp.clicked() {
                                        self.xrns_cursor_row = idx;
                                        self.xrns_cursor_ch = ch;
                                        cell_add_step = Some((idx, ch));
                                    }
                                    if resp.secondary_clicked() {
                                        self.xrns_cursor_row = idx;
                                        self.xrns_cursor_ch = ch;
                                        cell_delete = Some((idx, ch));
                                    }
                                } else {
                                    Frame::none().fill(bg).inner_margin(Margin::symmetric(3.0, 1.0)).show(ui, |ui| {
                                        ui.label(RichText::new(cell).monospace().size(10.5).color(c_col));
                                    });
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
        }

        if let Some(target) = seek_target {
            self.tracker.seek_to_timeline_row(target);
        }
        if let Some((idx, ch)) = cell_add_step {
            self.tracker.xrns_add_or_step_cell(idx, ch, self.xrns_selected_inst);
        }
        if let Some((idx, ch)) = cell_delete {
            self.tracker.xrns_delete_cell(idx, ch);
        }
        if let Some((ch, target)) = xrns_target_change {
            self.tracker.xrns_set_channel_target(ch, target);
            self.status_text = Some((
                format!(
                    "CH{:02} kopplad till {}",
                    ch + 1,
                    if target == crate::xrns::ChannelTarget::Sample {
                        "Sample (eget ljud)"
                    } else {
                        target.label()
                    }
                ),
                false,
            ));
        }
        if let Some(ch) = xrns_mute_ch {
            self.tracker.xrns_toggle_mute(ch);
        }
        if let Some(ch) = xrns_solo_ch {
            self.tracker.xrns_toggle_solo(ch);
        }
        if let Some((ch, v)) = xrns_vol_change {
            self.tracker.xrns_set_channel_volume(ch, v);
        }
        if let Some((ch, p)) = xrns_pan_change {
            self.tracker.xrns_set_channel_pan(ch, p);
        }
        if let Some(ch) = xrns_clear_ch {
            self.tracker.xrns_clear_channel(ch);
        }
        if let Some(ch) = xrns_remove_smp_ch {
            self.tracker.xrns_remove_channel_sample(ch);
        }
        if let Some(ch) = xrns_preview_ch {
            let tgt = self
                .tracker
                .xrns_channel_targets
                .get(ch)
                .copied()
                .unwrap_or(crate::xrns::ChannelTarget::Sample);
            if let Some(unit) = tgt.unit_index() {
                self.shared.audition_unit(unit, 0);
            } else if let Some(smp) = self.tracker.xrns_get_channel_preview(ch) {
                self.shared.preview_sample(smp);
            }
        }
        if let Some(ch) = xrns_browse_ch {
            self.open_sound_browser(SoundBrowserTarget::XrnsChannel(ch));
        }
        if let Some(ch) = xrns_load_ch {
            if let Some(path) = rfd::FileDialog::new()
                .set_title(format!("Välj nytt ljud/instrument (.wav/.flac/.xi) för CH{:02}", ch + 1))
                .add_filter("Ljud & XI-instrument (.wav, .flac, .xi)", &["wav", "flac", "xi"])
                .pick_file()
            {
                if let Some(parent) = path.parent() {
                    self.browser_dir = Some(parent.to_path_buf());
                    self.refresh_browser_dir();
                }
                match self.tracker.xrns_set_channel_sample(ch, &path) {
                    Ok(msg) => {
                        let _ = self.shared.preview_file(&path);
                        self.status_text = Some((msg, false));
                    }
                    Err(err) => self.status_text = Some((err, true)),
                }
            }
        }
    }

    // ========================================================================
    // TAB 5: VISUAL (Oscilloscope, 32-Band FFT Spectrum, Spectrogram & Channel Scopes)
    // ========================================================================
    fn draw_visual_tab(&mut self, ui: &mut Ui) {
        use crate::visualizer::{
            draw_oscilloscope, draw_spectrogram, draw_spectrum_analyzer, VisualizerSource,
        };

        let vis_snap = self
            .shared
            .visuals
            .try_lock()
            .map(|v| v.clone())
            .unwrap_or_default();

        // Source selector bar
        ui.horizontal(|ui| {
            ui.label(RichText::new("KÄLLA:").strong().size(10.0).color(TXT_MUTED));
            for src in VisualizerSource::ALL {
                let active = self.visualizer.source == src;
                let col = match src {
                    VisualizerSource::Master => ACC_GREEN,
                    VisualizerSource::Unit0 => ACC_303_A,
                    VisualizerSource::Unit1 => ACC_303_B,
                    VisualizerSource::Unit2 => ACC_808,
                    VisualizerSource::Unit3 => ACC_909,
                    VisualizerSource::Tracker => ACC_CYAN,
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(src.label())
                                .strong()
                                .size(10.0)
                                .color(if active { INK_DARK } else { col }),
                        )
                        .fill(if active { col } else { BTN_DARK })
                        .rounding(Rounding::same(4.0)),
                    )
                    .clicked()
                {
                    self.visualizer.source = src;
                }
            }
        });

        let (active_samples, active_col, scope_title): (&[f32], Color32, &str) = match self.visualizer.source {
            VisualizerSource::Master => (&vis_snap.master_wave, ACC_GREEN, "MASTER OSCILLOSKOP / VÅGFORM"),
            VisualizerSource::Unit0 => (&vis_snap.channel_waves[0], ACC_303_A, "303 A — LIVE VÅGFORM"),
            VisualizerSource::Unit1 => (&vis_snap.channel_waves[1], ACC_303_B, "303 B — LIVE VÅGFORM"),
            VisualizerSource::Unit2 => (&vis_snap.channel_waves[2], ACC_808, "808 — LIVE VÅGFORM"),
            VisualizerSource::Unit3 => (&vis_snap.channel_waves[3], ACC_909, "909 — LIVE VÅGFORM"),
            VisualizerSource::Tracker => (&vis_snap.tracker_wave, ACC_CYAN, "MODULES / SID — LIVE VÅGFORM"),
        };

        self.visualizer.update_from_samples(active_samples);

        ui.add_space(6.0);
        // 1. Live Oscilloscope
        draw_oscilloscope(ui, active_samples, 96.0, active_col, scope_title);
        ui.add_space(6.0);

        // 2. Side-by-side 32-Band FFT Spectrum Analyzer + Rolling Spectrogram
        ui.columns(2, |cols| {
            draw_spectrum_analyzer(&mut cols[0], &self.visualizer, 150.0, active_col);
            draw_spectrogram(&mut cols[1], &self.visualizer, 150.0);
        });
        ui.add_space(6.0);

        // 3. All 4 ReBorn Hardware Channels Live Waveform Strip
        ui.label(RichText::new("KANAL-VÅGFORMER (LIVE)").strong().size(9.5).color(TXT_MUTED));
        ui.add_space(2.0);
        let ch_meta = [
            ("303 A", ACC_303_A),
            ("303 B", ACC_303_B),
            ("808", ACC_808),
            ("909", ACC_909),
        ];
        ui.columns(4, |cols| {
            for i in 0..4 {
                draw_oscilloscope(&mut cols[i], &vis_snap.channel_waves[i], 68.0, ch_meta[i].1, ch_meta[i].0);
            }
        });
    }

    fn handle_tracker_keyboard_input(&mut self, ctx: &egui::Context, unit_pats: [usize; 4]) {
        use egui::Key;
        ctx.input(|i| {
            if i.key_pressed(Key::ArrowUp) {
                self.tracker_cursor_row = (self.tracker_cursor_row + NUM_STEPS - 1) % NUM_STEPS;
            }
            if i.key_pressed(Key::ArrowDown) {
                self.tracker_cursor_row = (self.tracker_cursor_row + 1) % NUM_STEPS;
            }
            if i.key_pressed(Key::ArrowLeft) {
                self.tracker_cursor_ch = (self.tracker_cursor_ch + 3) % 4;
            }
            if i.key_pressed(Key::ArrowRight) {
                self.tracker_cursor_ch = (self.tracker_cursor_ch + 1) % 4;
            }
            if i.key_pressed(Key::Space) {
                self.params.seq.playing = !self.params.seq.playing;
            }

            let row = self.tracker_cursor_row;
            let ch = self.tracker_cursor_ch;
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                match ch {
                    0 => self.params.seq.patterns[unit_pats[0]].tb303_1[row].gate = false,
                    1 => self.params.seq.patterns[unit_pats[1]].tb303_2[row].gate = false,
                    2 => {
                        for v in 0..NUM_DRUM_VOICES {
                            self.params.seq.patterns[unit_pats[2]].tr808.steps[v][row] = false;
                        }
                    }
                    3 => {
                        for v in 0..NUM_DRUM_VOICES {
                            self.params.seq.patterns[unit_pats[3]].tr909.steps[v][row] = false;
                        }
                    }
                    _ => {}
                }
                self.tracker_cursor_row = (self.tracker_cursor_row + self.tracker_edit_step) % NUM_STEPS;
                return;
            }

            if ch == 0 || ch == 1 {
                let piano: [(Key, u8, i8); 24] = [
                    (Key::Z, 0, 0), (Key::S, 1, 0), (Key::X, 2, 0), (Key::D, 3, 0),
                    (Key::C, 4, 0), (Key::V, 5, 0), (Key::G, 6, 0), (Key::B, 7, 0),
                    (Key::H, 8, 0), (Key::N, 9, 0), (Key::J, 10, 0), (Key::M, 11, 0),
                    (Key::Q, 0, 1), (Key::Num2, 1, 1), (Key::W, 2, 1), (Key::Num3, 3, 1),
                    (Key::E, 4, 1), (Key::R, 5, 1), (Key::Num5, 6, 1), (Key::T, 7, 1),
                    (Key::Num6, 8, 1), (Key::Y, 9, 1), (Key::Num7, 10, 1), (Key::U, 11, 1),
                ];
                for (key, semi, oct_off) in piano {
                    if i.key_pressed(key) {
                        let st = if ch == 0 {
                            &mut self.params.seq.patterns[unit_pats[0]].tb303_1[row]
                        } else {
                            &mut self.params.seq.patterns[unit_pats[1]].tb303_2[row]
                        };
                        st.gate = true;
                        st.note = semi;
                        st.octave = (self.tracker_base_oct + oct_off).clamp(-1, 1);
                        self.tracker_cursor_row = (self.tracker_cursor_row + self.tracker_edit_step) % NUM_STEPS;
                        break;
                    }
                }
            } else {
                let dkeys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
                for (v, &key) in dkeys.iter().enumerate() {
                    if i.key_pressed(key) {
                        let dp = if ch == 2 {
                            &mut self.params.seq.patterns[unit_pats[2]].tr808
                        } else {
                            &mut self.params.seq.patterns[unit_pats[3]].tr909
                        };
                        dp.steps[v][row] = !dp.steps[v][row];
                        self.tracker_cursor_row = (self.tracker_cursor_row + self.tracker_edit_step) % NUM_STEPS;
                        break;
                    }
                }
            }
        });
    }

    fn handle_xrns_keyboard_input(&mut self, ctx: &egui::Context, total_rows: usize, num_ch: usize) {
        use egui::Key;
        if total_rows == 0 || num_ch == 0 {
            return;
        }
        self.xrns_cursor_row = self.xrns_cursor_row.min(total_rows - 1);
        self.xrns_cursor_ch = self.xrns_cursor_ch.min(num_ch - 1);

        let mut note_to_write: Option<Option<i32>> = None;
        let mut apply_fx = false;
        let mut advance = false;

        ctx.input(|i| {
            if i.key_pressed(Key::F) {
                apply_fx = true;
                advance = true;
            }
            if i.key_pressed(Key::ArrowUp) {
                self.xrns_cursor_row = (self.xrns_cursor_row + total_rows - 1) % total_rows;
            }
            if i.key_pressed(Key::ArrowDown) {
                self.xrns_cursor_row = (self.xrns_cursor_row + 1) % total_rows;
            }
            if i.key_pressed(Key::PageUp) {
                self.xrns_cursor_row = self.xrns_cursor_row.saturating_sub(16);
            }
            if i.key_pressed(Key::PageDown) {
                self.xrns_cursor_row = (self.xrns_cursor_row + 16).min(total_rows - 1);
            }
            if i.key_pressed(Key::ArrowLeft) {
                self.xrns_cursor_ch = (self.xrns_cursor_ch + num_ch - 1) % num_ch;
            }
            if i.key_pressed(Key::ArrowRight) {
                self.xrns_cursor_ch = (self.xrns_cursor_ch + 1) % num_ch;
            }
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                note_to_write = Some(None);
                advance = true;
                return;
            }
            if i.key_pressed(Key::A) {
                note_to_write = Some(Some(-1));
                advance = true;
                return;
            }
            let piano: [(Key, i32, i32); 24] = [
                (Key::Z, 0, 0), (Key::S, 1, 0), (Key::X, 2, 0), (Key::D, 3, 0),
                (Key::C, 4, 0), (Key::V, 5, 0), (Key::G, 6, 0), (Key::B, 7, 0),
                (Key::H, 8, 0), (Key::N, 9, 0), (Key::J, 10, 0), (Key::M, 11, 0),
                (Key::Q, 0, 1), (Key::Num2, 1, 1), (Key::W, 2, 1), (Key::Num3, 3, 1),
                (Key::E, 4, 1), (Key::R, 5, 1), (Key::Num5, 6, 1), (Key::T, 7, 1),
                (Key::Num6, 8, 1), (Key::Y, 9, 1), (Key::Num7, 10, 1), (Key::U, 11, 1),
            ];
            for (key, semi, oct_off) in piano {
                if i.key_pressed(key) {
                    let midi = ((self.xrns_base_oct + oct_off).clamp(0, 9) * 12 + semi).clamp(0, 119);
                    note_to_write = Some(Some(midi));
                    advance = true;
                    break;
                }
            }
        });

        if apply_fx {
            self.tracker.xrns_set_cell_fx(
                self.xrns_cursor_row,
                self.xrns_cursor_ch,
                Some((self.xrns_fx_cmd, self.xrns_fx_param)),
            );
        }
        if let Some(n_opt) = note_to_write {
            let inst = if n_opt.map(|n| n >= 0).unwrap_or(false) {
                Some(self.xrns_selected_inst)
            } else {
                None
            };
            self.tracker
                .xrns_set_cell_exact(self.xrns_cursor_row, self.xrns_cursor_ch, n_opt, inst);
            // Audition live on linked ReBorn module when entering notes!
            if let Some(note) = n_opt {
                if let Some(&target) = self.tracker.xrns_channel_targets.get(self.xrns_cursor_ch) {
                    if let Some(unit) = target.unit_index() {
                        let midi_ch = match unit {
                            0 => 0,
                            1 => 1,
                            _ => 9,
                        };
                        if let Ok(mut q) = self.shared.midi_notes.lock() {
                            if note < 0 {
                                q.push(crate::audio::MidiEvent::NoteOff { channel: midi_ch });
                            } else {
                                q.push(crate::audio::MidiEvent::NoteOn {
                                    channel: midi_ch,
                                    note: note.clamp(0, 127) as u8,
                                    velocity: 100,
                                });
                            }
                        }
                    }
                }
            }
        }
        if advance {
            self.xrns_cursor_row = (self.xrns_cursor_row + self.xrns_edit_step) % total_rows;
        }
    }
}

// ============================================================================
// UI HELPERS & TOP 4 CHANNEL CARDS
// ============================================================================

fn mini_fx_toggle(ui: &mut Ui, label: &str, active: &mut bool, col: Color32, tip: &str) {
    let resp = ui
        .add(
            egui::Button::new(
                RichText::new(label)
                    .strong()
                    .size(8.0)
                    .color(if *active { INK_DARK } else { TXT_MUTED }),
            )
            .fill(if *active { col } else { BTN_DARK })
            .rounding(Rounding::same(3.0))
            .small(),
        )
        .on_hover_text(tip);
    if resp.clicked() {
        *active = !*active;
    }
}

fn dark_card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    Frame::none()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::same(8.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

fn card_dot_header(ui: &mut Ui, title: &str, dot_col: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let (r, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, dot_col);
        ui.label(RichText::new(title).strong().size(10.5).color(TXT_MAIN));
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_synth_channel_card(
    ui: &mut Ui,
    unit_idx: usize,
    slot_label: &str,
    accent: Color32,
    selected: bool,
    pat_idx: usize,
    params: &mut Tb303Params,
    steps: &[Tb303Step; NUM_STEPS],
    current_step: usize,
    playing: bool,
    selected_unit: &mut usize,
) -> Option<usize> {
    let mut next_pat = None;
    let border = if selected {
        Stroke::new(1.6_f32, accent)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };

    Frame::none()
        .fill(BG_CARD)
        .stroke(border)
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::same(8.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());

            // Header: Dot + Selectable Title + Model Dropdown + M / S
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, accent);
                if ui
                    .add(egui::Button::new(RichText::new(slot_label).strong().size(11.0).color(TXT_MAIN)).frame(false))
                    .clicked()
                {
                    *selected_unit = unit_idx;
                }
                egui::ComboBox::from_id_salt(format!("top_synth_m_{unit_idx}"))
                    .selected_text(RichText::new(params.model.name()).size(9.0).color(TXT_MUTED))
                    .width(66.0)
                    .show_ui(ui, |ui| {
                        for m in SynthModel::ALL {
                            ui.selectable_value(&mut params.model, m, m.name());
                        }
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui
                        .add(
                            egui::Button::new(RichText::new("S").size(9.0).color(if params.solo { INK_DARK } else { TXT_MUTED }))
                                .min_size(Vec2::new(18.0, 16.0))
                                .fill(if params.solo { ACC_303_B } else { BG_CARD_INNER }),
                        )
                        .clicked()
                    {
                        params.solo = !params.solo;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("M").size(9.0).color(if params.mute { Color32::WHITE } else { TXT_MUTED }))
                                .min_size(Vec2::new(18.0, 16.0))
                                .fill(if params.mute { ACC_RED } else { BG_CARD_INNER }),
                        )
                        .clicked()
                    {
                        params.mute = !params.mute;
                    }
                });
            });

            ui.add_space(4.0);

            // Pattern stepper: < A1 >
            ui.horizontal(|ui| {
                if ui.small_button("<").clicked() {
                    next_pat = Some((pat_idx + NUM_PATTERNS - 1) % NUM_PATTERNS);
                    *selected_unit = unit_idx;
                }
                let pat_resp = ui.add(
                    egui::Button::new(RichText::new(PATTERN_NAMES[pat_idx]).monospace().strong().size(11.0).color(TXT_MAIN))
                        .min_size(Vec2::new((ui.available_width() - 28.0).max(40.0), 20.0))
                        .fill(BG_CARD_INNER),
                );
                if pat_resp.clicked() {
                    *selected_unit = unit_idx;
                }
                if ui.small_button(">").clicked() {
                    next_pat = Some((pat_idx + 1) % NUM_PATTERNS);
                    *selected_unit = unit_idx;
                }
            });

            ui.add_space(4.0);

            // 16-step mini activity LEDs
            let (led_row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), egui::Sense::hover());
            let p = ui.painter();
            let sw = (led_row.width() - 15.0 * 2.0) / 16.0;
            for i in 0..NUM_STEPS {
                let is_now = playing && i == current_step;
                let col = if is_now {
                    Color32::WHITE
                } else if steps[i].gate {
                    accent
                } else {
                    Color32::from_rgb(32, 36, 46)
                };
                p.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(led_row.left() + i as f32 * (sw + 2.0), led_row.top()),
                        Vec2::new(sw.max(3.0), 6.0),
                    ),
                    1.5,
                    col,
                );
            }

            ui.add_space(5.0);

            // Bottom Row: 2 Arc Knobs (LEVEL, CUTOFF) + Glowing Send Pills (DIST, PCF, DLY)
            ui.horizontal(|ui| {
                arc_knob(ui, &mut params.volume, 0.0..=1.0, 0.75, "LEVEL", accent, 26.0, false);
                arc_knob(ui, &mut params.cutoff, 0.0..=1.0, 0.38, "CUT", accent, 26.0, false);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (lbl, flag) in [
                        ("DIST", &mut params.dist_send),
                        ("PCF", &mut params.pcf_send),
                        ("DLY", &mut params.delay_send),
                    ] {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(lbl)
                                        .strong()
                                        .size(8.5)
                                        .color(if *flag { INK_DARK } else { TXT_MUTED }),
                                )
                                .min_size(Vec2::new(40.0, 14.0))
                                .rounding(Rounding::same(3.0))
                                .fill(if *flag { accent } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            *flag = !*flag;
                        }
                    }
                });
            });
        });

    next_pat
}

#[allow(clippy::too_many_arguments)]
fn draw_drum_channel_card(
    ui: &mut Ui,
    unit_idx: usize,
    slot_label: &str,
    accent: Color32,
    selected: bool,
    pat_idx: usize,
    params: &mut DrumParams,
    pat: &DrumPattern,
    current_step: usize,
    playing: bool,
    selected_unit: &mut usize,
) -> Option<usize> {
    let mut next_pat = None;
    let border = if selected {
        Stroke::new(1.6_f32, accent)
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };

    Frame::none()
        .fill(BG_CARD)
        .stroke(border)
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::same(8.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());

            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, accent);
                if ui
                    .add(egui::Button::new(RichText::new(slot_label).strong().size(11.0).color(TXT_MAIN)).frame(false))
                    .clicked()
                {
                    *selected_unit = unit_idx;
                }
                egui::ComboBox::from_id_salt(format!("top_drum_m_{unit_idx}"))
                    .selected_text(RichText::new(params.model.name()).size(9.0).color(TXT_MUTED))
                    .width(62.0)
                    .show_ui(ui, |ui| {
                        for m in DrumModel::ALL {
                            ui.selectable_value(&mut params.model, m, m.name());
                        }
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui
                        .add(
                            egui::Button::new(RichText::new("S").size(9.0).color(if params.solo { INK_DARK } else { TXT_MUTED }))
                                .min_size(Vec2::new(18.0, 16.0))
                                .fill(if params.solo { ACC_303_B } else { BG_CARD_INNER }),
                        )
                        .clicked()
                    {
                        params.solo = !params.solo;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("M").size(9.0).color(if params.mute { Color32::WHITE } else { TXT_MUTED }))
                                .min_size(Vec2::new(18.0, 16.0))
                                .fill(if params.mute { ACC_RED } else { BG_CARD_INNER }),
                        )
                        .clicked()
                    {
                        params.mute = !params.mute;
                    }
                });
            });

            ui.add_space(4.0);

            ui.horizontal(|ui| {
                if ui.small_button("<").clicked() {
                    next_pat = Some((pat_idx + NUM_PATTERNS - 1) % NUM_PATTERNS);
                    *selected_unit = unit_idx;
                }
                let pat_resp = ui.add(
                    egui::Button::new(RichText::new(PATTERN_NAMES[pat_idx]).monospace().strong().size(11.0).color(TXT_MAIN))
                        .min_size(Vec2::new((ui.available_width() - 28.0).max(40.0), 20.0))
                        .fill(BG_CARD_INNER),
                );
                if pat_resp.clicked() {
                    *selected_unit = unit_idx;
                }
                if ui.small_button(">").clicked() {
                    next_pat = Some((pat_idx + 1) % NUM_PATTERNS);
                    *selected_unit = unit_idx;
                }
            });

            ui.add_space(4.0);

            let (led_row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), egui::Sense::hover());
            let p = ui.painter();
            let sw = (led_row.width() - 15.0 * 2.0) / 16.0;
            for i in 0..NUM_STEPS {
                let any_hit = (0..NUM_DRUM_VOICES).any(|v| pat.steps[v][i]);
                let is_now = playing && i == current_step;
                let col = if is_now {
                    Color32::WHITE
                } else if any_hit {
                    accent
                } else {
                    Color32::from_rgb(32, 36, 46)
                };
                p.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(led_row.left() + i as f32 * (sw + 2.0), led_row.top()),
                        Vec2::new(sw.max(3.0), 6.0),
                    ),
                    1.5,
                    col,
                );
            }

            ui.add_space(5.0);

            ui.horizontal(|ui| {
                arc_knob(ui, &mut params.volume, 0.0..=1.2, 0.80, "LEVEL", accent, 26.0, false);
                arc_knob(ui, &mut params.voice_levels[0], 0.0..=1.2, 0.95, "BD", accent, 26.0, false);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (lbl, flag) in [
                        ("DIST", &mut params.dist_send),
                        ("PCF", &mut params.pcf_send),
                        ("DLY", &mut params.delay_send),
                    ] {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(lbl)
                                        .strong()
                                        .size(8.5)
                                        .color(if *flag { INK_DARK } else { TXT_MUTED }),
                                )
                                .min_size(Vec2::new(40.0, 14.0))
                                .rounding(Rounding::same(3.0))
                                .fill(if *flag { accent } else { BG_CARD_INNER }),
                            )
                            .clicked()
                        {
                            *flag = !*flag;
                        }
                    }
                });
            });
        });

    next_pat
}

fn draw_modern_tracker_synth_cell(
    ui: &mut Ui,
    step: &mut Tb303Step,
    is_now: bool,
    is_cursor: bool,
    accent: Color32,
) -> bool {
    let mut clicked = false;
    let stroke = if is_cursor {
        Stroke::new(1.5_f32, accent)
    } else {
        Stroke::NONE
    };
    Frame::none()
        .fill(if is_now { Color32::from_rgb(34, 40, 54) } else { BG_CARD_INNER })
        .stroke(stroke)
        .rounding(Rounding::same(3.0))
        .inner_margin(Margin::symmetric(4.0, 2.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let note_txt = if step.gate {
                    NOTE_NAMES[step.note as usize]
                } else {
                    "..."
                };
                let r = ui.add(
                    egui::Button::new(
                        RichText::new(format!("{note_txt:<3}"))
                            .monospace()
                            .strong()
                            .size(11.0)
                            .color(if step.gate { TXT_MAIN } else { Color32::from_rgb(66, 74, 90) }),
                    )
                    .frame(false),
                );
                if r.clicked() {
                    clicked = true;
                    if !step.gate {
                        step.gate = true;
                    } else {
                        step.note = (step.note + 1) % 12;
                    }
                }
                if r.secondary_clicked() {
                    clicked = true;
                    step.gate = false;
                }

                // U / D / A / S compact indicators
                let u_on = step.gate && step.octave > 0;
                if ui
                    .add(egui::Button::new(RichText::new(if u_on { "U" } else { "." }).monospace().size(10.5).color(if u_on { accent } else { Color32::from_rgb(66, 74, 90) })).frame(false))
                    .clicked()
                {
                    clicked = true;
                    step.octave = if u_on { 0 } else { 1 };
                }
                let d_on = step.gate && step.octave < 0;
                if ui
                    .add(egui::Button::new(RichText::new(if d_on { "D" } else { "." }).monospace().size(10.5).color(if d_on { accent } else { Color32::from_rgb(66, 74, 90) })).frame(false))
                    .clicked()
                {
                    clicked = true;
                    step.octave = if d_on { 0 } else { -1 };
                }
                if ui
                    .add(egui::Button::new(RichText::new(if step.accent { "A" } else { "." }).monospace().size(10.5).color(if step.accent { accent } else { Color32::from_rgb(66, 74, 90) })).frame(false))
                    .clicked()
                {
                    clicked = true;
                    step.accent = !step.accent;
                }
                if ui
                    .add(egui::Button::new(RichText::new(if step.slide { "S" } else { "." }).monospace().size(10.5).color(if step.slide { accent } else { Color32::from_rgb(66, 74, 90) })).frame(false))
                    .clicked()
                {
                    clicked = true;
                    step.slide = !step.slide;
                }
            });
        });
    clicked
}

fn draw_modern_tracker_drum_dots(
    ui: &mut Ui,
    pat: &mut DrumPattern,
    row: usize,
    is_now: bool,
    is_cursor: bool,
    accent: Color32,
) -> bool {
    let mut clicked = false;
    let stroke = if is_cursor {
        Stroke::new(1.5_f32, accent)
    } else {
        Stroke::NONE
    };
    Frame::none()
        .fill(if is_now { Color32::from_rgb(34, 40, 54) } else { BG_CARD_INNER })
        .stroke(stroke)
        .rounding(Rounding::same(3.0))
        .inner_margin(Margin::symmetric(4.0, 2.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for v in 0..NUM_DRUM_VOICES {
                    let on = pat.steps[v][row];
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(13.0, 16.0), egui::Sense::click());
                    let p = ui.painter();
                    if on {
                        p.circle_filled(rect.center(), 4.2, accent);
                    } else {
                        p.circle_filled(rect.center(), 1.3, Color32::from_rgb(62, 70, 86));
                    }
                    if resp.on_hover_text(DRUM_NAMES[v]).clicked() {
                        clicked = true;
                        pat.steps[v][row] = !on;
                    }
                }
            });
        });
    clicked
}
