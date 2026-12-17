use crate::audio::{RackParams, SharedAudio};
use crate::dsp::drums::{DrumModel, DrumParams, DRUM_NAMES, NUM_DRUM_VOICES};
use crate::dsp::effects::{ModFxMode, PcfMode};
use crate::dsp::tb303::{SynthModel, Tb303Params, Waveform};
use crate::flp::import_flp;
use crate::knob::{led_display, rotary_knob, vertical_fader};
use crate::midi::MidiManager;
use crate::midi_file::{export_midi, import_midi};
use crate::rbs::{load_song, save_song};
use crate::sequencer::{
    DrumPattern, Pattern, Tb303Step, NOTE_NAMES, NUM_PATTERNS, NUM_STEPS, PATTERN_NAMES,
};
use crate::tracker::{SharedTracker, TrackerController};
use crate::vst_host::SharedVst;
use crate::wav_export::export_wav;
use crate::xrns::export_xrns;
use eframe::egui::{self, Color32, Frame, Margin, RichText, Rounding, Stroke, Ui, Vec2};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

// Authentic ReBirth RB-338 Hardware Color Palette
const STEEL_TOP: Color32 = Color32::from_rgb(86, 96, 110);
const STEEL_DARK: Color32 = Color32::from_rgb(66, 74, 86);
const STEEL_MIX: Color32 = Color32::from_rgb(96, 108, 122);
const STEEL_PAT: Color32 = Color32::from_rgb(82, 92, 104);
const SILVER_303: Color32 = Color32::from_rgb(202, 206, 212);
const CHARCOAL_808: Color32 = Color32::from_rgb(42, 38, 36);
const GREY_909: Color32 = Color32::from_rgb(200, 197, 188);
const HEADER_GREEN: Color32 = Color32::from_rgb(122, 146, 48);
const HEADER_RED: Color32 = Color32::from_rgb(185, 42, 38);
const HEADER_BLUE: Color32 = Color32::from_rgb(46, 102, 166);
const KNOB_DARK: Color32 = Color32::from_rgb(44, 48, 54);
const KNOB_RED_808: Color32 = Color32::from_rgb(188, 38, 32);
const INK_DARK: Color32 = Color32::from_rgb(24, 26, 30);
const INK_CREAM: Color32 = Color32::from_rgb(232, 226, 208);

const PAT_COL_W: f32 = 104.0;
const MIX_COL_W: f32 = 122.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Rack,
    Tracker,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrackerTab {
    ModulePlayer,
    RebornGrid,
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
    selected_808_voice: usize, // 0..7 = BD..OH, 8 = ACC
    selected_909_voice: usize, // 0..7 = BD..OH, 8 = ACC
    midi: MidiManager,
    tracker: TrackerController,
    view_mode: ViewMode,
    tracker_tab: TrackerTab,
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
                "Redo - öppna .rbs/.reborn/.xrns/.xm/.mod/.it eller tryck PLAY".to_string(),
                false,
            )),
            pattern_clipboard: None,
            tb303_clipboard: None,
            drum_clipboard: None,
            selected_808_voice: 0,
            selected_909_voice: 0,
            midi: MidiManager::new(),
            tracker: TrackerController::new(shared_tracker),
            view_mode: ViewMode::Rack,
            tracker_tab: TrackerTab::RebornGrid,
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
        // Save leaving unit's own controls to its old pattern, load new pattern's controls for this unit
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

    fn handle_open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Öppna ReBirth / Reborn / FL Studio / Renoise / Tracker / MIDI")
            .add_filter(
                "Alla låtformat",
                &[
                    "rbs", "reborn", "json", "flp", "mid", "midi", "xrns", "xm", "mod", "s3m",
                    "it", "sid", "dw",
                ],
            )
            .add_filter("FL Studio / Fruity Loops (.flp)", &["flp"])
            .add_filter("MIDI-filer (.mid)", &["mid", "midi"])
            .add_filter("Renoise Song (.xrns)", &["xrns"])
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
                if self.view_mode == ViewMode::Tracker {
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
            if matches!(ext.as_str(), "xrns" | "xm" | "mod" | "s3m" | "it" | "sid" | "dw") {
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
                Err(err) => {
                    self.status_text = Some((err, true));
                }
            }
        }
    }

    fn handle_open_tracker_module(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Öppna Renoise / Tracker / MIDI (.xrns / .mid / .xm / .mod / .s3m / .it)")
            .add_filter(
                "Renoise, Tracker & MIDI",
                &["xrns", "mid", "midi", "xm", "mod", "s3m", "it", "sid", "dw"],
            )
            .add_filter("MIDI-filer (.mid)", &["mid", "midi"])
            .pick_file()
        {
            self.load_tracker_path(&path);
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
            .set_title(format!("Lägg till ljudfil (.wav / .flac) på CH0{}", ch + 1))
            .add_filter("Ljudfiler (.wav, .flac)", &["wav", "flac"])
            .pick_file()
        {
            match self.shared.samples.load_for_channel(ch, &path) {
                Ok(msg) => self.status_text = Some((msg, false)),
                Err(err) => self.status_text = Some((err, true)),
            }
        }
    }

    fn load_tracker_path(&mut self, path: &std::path::Path) {
        let sr = self.shared.get_sample_rate();
        match self.tracker.load_file(path, sr) {
            Ok(msg) => {
                self.view_mode = ViewMode::Tracker;
                self.tracker_tab = TrackerTab::ModulePlayer;
                self.status_text = Some((msg, false));
            }
            Err(err) => {
                self.status_text = Some((err, true));
            }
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
                Err(err) => {
                    self.status_text = Some((err, true));
                }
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

    fn draw_tracker_view(&mut self, ui: &mut Ui, unit_pats: [usize; 4], current_step: usize) {
        Frame::none()
            .fill(Color32::from_rgb(16, 20, 26))
            .stroke(Stroke::new(1.5_f32, Color32::from_rgb(60, 74, 92)))
            .inner_margin(Margin::same(10.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Tracker Top Bar: Sub-tabs + Module Open + Module Transport
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("REBORN TRACKER")
                            .strong()
                            .size(14.0)
                            .color(Color32::from_rgb(80, 215, 240)),
                    );
                    ui.separator();

                    let is_grid = self.tracker_tab == TrackerTab::RebornGrid;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("REBORN 4-CH TRACKER")
                                    .strong()
                                    .size(10.5)
                                    .color(if is_grid { INK_DARK } else { Color32::WHITE }),
                            )
                            .fill(if is_grid {
                                Color32::from_rgb(235, 195, 50)
                            } else {
                                Color32::from_rgb(44, 52, 64)
                            }),
                        )
                        .clicked()
                    {
                        self.tracker_tab = TrackerTab::RebornGrid;
                    }

                    let is_mod = self.tracker_tab == TrackerTab::ModulePlayer;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("RENOISE (.XRNS) / MOD / XM / IT")
                                    .strong()
                                    .size(10.5)
                                    .color(if is_mod { INK_DARK } else { Color32::WHITE }),
                            )
                            .fill(if is_mod {
                                Color32::from_rgb(80, 210, 235)
                            } else {
                                Color32::from_rgb(44, 52, 64)
                            }),
                        )
                        .clicked()
                    {
                        self.tracker_tab = TrackerTab::ModulePlayer;
                    }

                    ui.separator();
                    if ui
                        .button("Öppna .xrns / .mid / .xm / .mod / .it")
                        .clicked()
                    {
                        self.handle_open_tracker_module();
                    }
                    if ui
                        .button("Ny Renoise-låt")
                        .on_hover_text("Skapa en ny tom .xrns-låt att editera direkt")
                        .clicked()
                    {
                        let sr = self.shared.get_sample_rate();
                        let msg = self.tracker.new_blank_xrns_session(sr);
                        self.tracker_tab = TrackerTab::ModulePlayer;
                        self.xrns_cursor_row = 0;
                        self.xrns_cursor_ch = 0;
                        self.status_text = Some((msg, false));
                    }

                    // Module Player Transport (always accessible in Tracker View)
                    if self.tracker.info.is_some() {
                        ui.separator();
                        let mod_playing = self.tracker.shared.playing.load(Ordering::Relaxed);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if mod_playing { "PAUSE MOD" } else { "PLAY MOD" })
                                        .strong()
                                        .size(10.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(if mod_playing {
                                    Color32::from_rgb(200, 120, 35)
                                } else {
                                    Color32::from_rgb(46, 170, 72)
                                }),
                            )
                            .clicked()
                        {
                            self.tracker.set_playing(!mod_playing);
                        }
                        if ui.button("RESTART").clicked() {
                            self.tracker.restart();
                        }
                        let mut vol = self.tracker.shared.volume();
                        ui.label(RichText::new("MOD VOL:").size(10.0).color(Color32::LIGHT_GRAY));
                        if ui
                            .add(egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false))
                            .changed()
                        {
                            self.tracker.shared.set_volume(vol);
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                match self.tracker_tab {
                    TrackerTab::RebornGrid => {
                        self.draw_reborn_4ch_tracker(ui, unit_pats, current_step);
                    }
                    TrackerTab::ModulePlayer => {
                        self.draw_module_tracker_player(ui);
                    }
                }
            });
    }

    /// Classic vertical Renoise / ProTracker-style 4-channel editor with QWERTY piano entry!
    fn draw_reborn_4ch_tracker(&mut self, ui: &mut Ui, unit_pats: [usize; 4], current_step: usize) {
        // Renoise-style Edit Mode, Edit Step & Octave controls
        ui.horizontal(|ui| {
            let edit_col = if self.tracker_edit_mode {
                HEADER_RED
            } else {
                Color32::from_rgb(52, 58, 68)
            };
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(if self.tracker_edit_mode { "EDIT: ON" } else { "EDIT: OFF" })
                            .strong()
                            .size(10.5)
                            .color(Color32::WHITE),
                    )
                    .fill(edit_col),
                )
                .on_hover_text("Slå på/av Renoise-tangentbordsinmatning")
                .clicked()
            {
                self.tracker_edit_mode = !self.tracker_edit_mode;
            }

            ui.separator();
            ui.label(RichText::new("STEP:").size(10.0).color(Color32::LIGHT_GRAY));
            for st in 0..=4 {
                if ui
                    .selectable_label(self.tracker_edit_step == st, format!("{st}"))
                    .clicked()
                {
                    self.tracker_edit_step = st;
                }
            }

            ui.separator();
            ui.label(RichText::new("OCT:").size(10.0).color(Color32::LIGHT_GRAY));
            for (oct, lbl) in [(-1, "-1"), (0, "0"), (1, "+1")] {
                if ui.selectable_label(self.tracker_base_oct == oct, lbl).clicked() {
                    self.tracker_base_oct = oct;
                }
            }

            ui.separator();
            if ui
                .button("Exportera till Renoise (.xrns)")
                .clicked()
            {
                self.handle_export_xrns();
            }
        });

        ui.label(
            RichText::new("Renoise-tangenter (när EDIT: ON): Z-M / Q-U = Piano-noter (CH01/CH02) | 1-8 = Trumslag (CH03/CH04) | Pilar = Markör | Del = Rensa | Space = Play/Stop")
                .size(10.0)
                .color(Color32::from_rgb(145, 165, 185)),
        );

        // Handle Renoise-style QWERTY keyboard note entry
        if self.tracker_edit_mode {
            self.handle_tracker_keyboard_input(ui.ctx(), unit_pats);
        }

        ui.add_space(6.0);

        // Per-Channel Sound & Instrument Strip (swap models, load custom WAV/FLAC, tweak knobs right in Tracker!)
        let mut load_sample_ch: Option<usize> = None;
        let mut clear_sample_ch: Option<usize> = None;
        let smp_names = [
            self.shared.samples.channel_name(0),
            self.shared.samples.channel_name(1),
            self.shared.samples.channel_name(2),
            self.shared.samples.channel_name(3),
        ];

        ui.columns(4, |cols| {
            // CH01 (Synth 1)
            draw_tracker_synth_sound_card(
                &mut cols[0],
                "CH01",
                PATTERN_NAMES[unit_pats[0]],
                Color32::from_rgb(255, 145, 110),
                &mut self.params.tb303_1,
                smp_names[0].as_deref(),
                &mut || load_sample_ch = Some(0),
                &mut || clear_sample_ch = Some(0),
            );
            // CH02 (Synth 2)
            draw_tracker_synth_sound_card(
                &mut cols[1],
                "CH02",
                PATTERN_NAMES[unit_pats[1]],
                Color32::from_rgb(255, 205, 95),
                &mut self.params.tb303_2,
                smp_names[1].as_deref(),
                &mut || load_sample_ch = Some(1),
                &mut || clear_sample_ch = Some(1),
            );
            // CH03 (Drum 1)
            draw_tracker_drum_sound_card(
                &mut cols[2],
                "CH03",
                PATTERN_NAMES[unit_pats[2]],
                Color32::from_rgb(245, 130, 55),
                &mut self.params.tr808,
                smp_names[2].as_deref(),
                &mut || load_sample_ch = Some(2),
                &mut || clear_sample_ch = Some(2),
            );
            // CH04 (Drum 2)
            draw_tracker_drum_sound_card(
                &mut cols[3],
                "CH04",
                PATTERN_NAMES[unit_pats[3]],
                Color32::from_rgb(95, 185, 245),
                &mut self.params.tr909,
                smp_names[3].as_deref(),
                &mut || load_sample_ch = Some(3),
                &mut || clear_sample_ch = Some(3),
            );
        });

        if let Some(ch) = load_sample_ch {
            self.handle_load_channel_sample(ch);
        }
        if let Some(ch) = clear_sample_ch {
            self.shared.samples.clear_channel(ch);
            self.status_text = Some((
                format!("Återställde CH0{} till inbyggt ljud", ch + 1),
                false,
            ));
        }

        ui.add_space(6.0);

        egui::Grid::new("reborn_4ch_tracker_grid")
            .striped(true)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                // Header row
                ui.label(RichText::new("ROW").monospace().strong().color(Color32::from_rgb(130, 185, 220)));
                for (ch_i, (lbl, col)) in [
                    ("CH01 (SYNTH 1)", Color32::from_rgb(255, 145, 110)),
                    ("CH02 (SYNTH 2)", Color32::from_rgb(255, 205, 95)),
                    ("CH03 (DRUM 1)", Color32::from_rgb(245, 130, 55)),
                    ("CH04 (DRUM 2)", Color32::from_rgb(95, 185, 245)),
                ]
                .iter()
                .enumerate()
                {
                    let sel = self.tracker_cursor_ch == ch_i;
                    if ui
                        .selectable_label(sel, RichText::new(*lbl).monospace().strong().color(*col))
                        .clicked()
                    {
                        self.tracker_cursor_ch = ch_i;
                    }
                }
                ui.end_row();

                for row in 0..NUM_STEPS {
                    let is_now = self.params.seq.playing && row == current_step;
                    let is_cur_row = self.tracker_cursor_row == row;
                    let row_col = if is_now {
                        Color32::from_rgb(255, 235, 70)
                    } else if is_cur_row {
                        Color32::from_rgb(80, 230, 255)
                    } else if row % 4 == 0 {
                        Color32::from_rgb(160, 220, 255)
                    } else {
                        Color32::from_rgb(120, 132, 148)
                    };
                    if ui
                        .selectable_label(
                            is_cur_row,
                            RichText::new(format!("{row:02X}")).monospace().strong().size(13.0).color(row_col),
                        )
                        .clicked()
                    {
                        self.tracker_cursor_row = row;
                    }

                    // CH01: Synth 1
                    ui.push_id(("trk_s1", row), |ui| {
                        let is_cursor = self.tracker_cursor_row == row && self.tracker_cursor_ch == 0;
                        let s = &mut self.params.seq.patterns[unit_pats[0]].tb303_1[row];
                        if draw_tracker_synth_cell(ui, s, is_now, is_cursor) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 0;
                        }
                    });

                    // CH02: Synth 2
                    ui.push_id(("trk_s2", row), |ui| {
                        let is_cursor = self.tracker_cursor_row == row && self.tracker_cursor_ch == 1;
                        let s = &mut self.params.seq.patterns[unit_pats[1]].tb303_2[row];
                        if draw_tracker_synth_cell(ui, s, is_now, is_cursor) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 1;
                        }
                    });

                    // CH03: Drum 1
                    ui.push_id(("trk_d1", row), |ui| {
                        let is_cursor = self.tracker_cursor_row == row && self.tracker_cursor_ch == 2;
                        let d = &mut self.params.seq.patterns[unit_pats[2]].tr808;
                        if draw_tracker_drum_cell(ui, d, row, is_now, is_cursor, Color32::from_rgb(235, 115, 40)) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 2;
                        }
                    });

                    // CH04: Drum 2
                    ui.push_id(("trk_d2", row), |ui| {
                        let is_cursor = self.tracker_cursor_row == row && self.tracker_cursor_ch == 3;
                        let d = &mut self.params.seq.patterns[unit_pats[3]].tr909;
                        if draw_tracker_drum_cell(ui, d, row, is_now, is_cursor, Color32::from_rgb(75, 165, 235)) {
                            self.tracker_cursor_row = row;
                            self.tracker_cursor_ch = 3;
                        }
                    });

                    ui.end_row();
                }
            });
    }

    fn handle_tracker_keyboard_input(&mut self, ctx: &egui::Context, unit_pats: [usize; 4]) {
        use egui::Key;

        ctx.input(|i| {
            // Arrow navigation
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

            // Delete / Backspace clears current cell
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
                // Classic Renoise / FT2 QWERTY piano mapping: (Key, semitone 0..11, oct_offset 0..1)
                let piano: [(Key, u8, i8); 24] = [
                    (Key::Z, 0, 0),
                    (Key::S, 1, 0),
                    (Key::X, 2, 0),
                    (Key::D, 3, 0),
                    (Key::C, 4, 0),
                    (Key::V, 5, 0),
                    (Key::G, 6, 0),
                    (Key::B, 7, 0),
                    (Key::H, 8, 0),
                    (Key::N, 9, 0),
                    (Key::J, 10, 0),
                    (Key::M, 11, 0),
                    (Key::Q, 0, 1),
                    (Key::Num2, 1, 1),
                    (Key::W, 2, 1),
                    (Key::Num3, 3, 1),
                    (Key::E, 4, 1),
                    (Key::R, 5, 1),
                    (Key::Num5, 6, 1),
                    (Key::T, 7, 1),
                    (Key::Num6, 8, 1),
                    (Key::Y, 9, 1),
                    (Key::Num7, 10, 1),
                    (Key::U, 11, 1),
                ];

                for (key, semi, oct_off) in piano {
                    if i.key_pressed(key) {
                        let step = if ch == 0 {
                            &mut self.params.seq.patterns[unit_pats[0]].tb303_1[row]
                        } else {
                            &mut self.params.seq.patterns[unit_pats[1]].tb303_2[row]
                        };
                        step.gate = true;
                        step.note = semi;
                        step.octave = (self.tracker_base_oct + oct_off).clamp(-1, 1);
                        self.tracker_cursor_row =
                            (self.tracker_cursor_row + self.tracker_edit_step) % NUM_STEPS;
                        break;
                    }
                }
            } else {
                // Drum channels CH03 / CH04: Keys 1..8 toggle voices BD..OH
                let drum_keys = [
                    Key::Num1,
                    Key::Num2,
                    Key::Num3,
                    Key::Num4,
                    Key::Num5,
                    Key::Num6,
                    Key::Num7,
                    Key::Num8,
                ];
                for (v, &key) in drum_keys.iter().enumerate() {
                    if i.key_pressed(key) {
                        let dp = if ch == 2 {
                            &mut self.params.seq.patterns[unit_pats[2]].tr808
                        } else {
                            &mut self.params.seq.patterns[unit_pats[3]].tr909
                        };
                        dp.steps[v][row] = !dp.steps[v][row];
                        self.tracker_cursor_row =
                            (self.tracker_cursor_row + self.tracker_edit_step) % NUM_STEPS;
                        break;
                    }
                }
            }
        });
    }

    /// Live-scrolling ProTracker / FastTracker 2 / Renoise module player & editor (ZERO per-frame cloning!)
    fn draw_module_tracker_player(&mut self, ui: &mut Ui) {
        if self.tracker.info.is_none() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Ingen tracker-modul laddad ännu")
                        .strong()
                        .size(16.0)
                        .color(Color32::from_rgb(190, 205, 220)),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Stöder .xrns (Renoise), .mid (MIDI), .xm (FastTracker 2), .mod (Amiga ProTracker), .s3m (ScreamTracker 3), .it (Impulse Tracker), .sid (C64) & .dw")
                        .size(12.0)
                        .color(Color32::from_rgb(135, 150, 168)),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 460.0).max(0.0) * 0.5);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Öppna .xrns / .mid / .xm / .mod / .it")
                                    .strong()
                                    .size(12.5)
                                    .color(Color32::WHITE),
                            )
                            .fill(HEADER_BLUE)
                            .min_size(Vec2::new(260.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.handle_open_tracker_module();
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Ny tom Renoise-låt (.xrns)")
                                    .strong()
                                    .size(12.5)
                                    .color(INK_DARK),
                            )
                            .fill(Color32::from_rgb(235, 195, 50))
                            .min_size(Vec2::new(190.0, 34.0)),
                        )
                        .clicked()
                    {
                        let sr = self.shared.get_sample_rate();
                        let msg = self.tracker.new_blank_xrns_session(sr);
                        self.xrns_cursor_row = 0;
                        self.xrns_cursor_ch = 0;
                        self.status_text = Some((msg, false));
                    }
                });
            });
            return;
        }

        // Read lightweight header metadata without cloning the thousands of pattern rows!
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

        // Spacebar toggles Play/Stop for the loaded tracker module
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Space)) {
            let playing = self.tracker.shared.playing.load(Ordering::Relaxed);
            self.tracker.set_playing(!playing);
        }

        let cur_tl = self.tracker.shared.current_timeline_idx.load(Ordering::Relaxed);
        let cur_ord = self.tracker.shared.current_order.load(Ordering::Relaxed);
        let cur_pat = self.tracker.shared.current_pattern.load(Ordering::Relaxed);
        let cur_row = self.tracker.shared.current_row.load(Ordering::Relaxed);
        let cur_bpm = self.tracker.shared.current_bpm.load(Ordering::Relaxed);
        let pos_s = self.tracker.shared.pos_ms.load(Ordering::Relaxed) as f64 / 1000.0;

        // Module info & live LED telemetry
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{title} [{format}]"))
                    .strong()
                    .size(14.0)
                    .color(Color32::from_rgb(255, 215, 90)),
            );
            ui.separator();
            ui.label(RichText::new("ORD").size(9.5).color(Color32::LIGHT_GRAY));
            led_display(ui, &format!("{cur_ord:02X}"), 34.0, 20.0);
            ui.label(RichText::new("PAT").size(9.5).color(Color32::LIGHT_GRAY));
            led_display(ui, &format!("{cur_pat:02X}"), 34.0, 20.0);
            ui.label(RichText::new("ROW").size(9.5).color(Color32::LIGHT_GRAY));
            led_display(ui, &format!("{cur_row:02X}"), 34.0, 20.0);
            ui.label(RichText::new("BPM").size(9.5).color(Color32::LIGHT_GRAY));
            led_display(ui, &format!("{cur_bpm:03}"), 42.0, 20.0);
            ui.separator();
            let pm = (pos_s / 60.0) as u32;
            let ps = (pos_s % 60.0) as u32;
            let dm = (duration_secs / 60.0) as u32;
            let ds = (duration_secs % 60.0) as u32;
            ui.label(
                RichText::new(format!("{pm:02}:{ps:02} / {dm:02}:{ds:02}  ({num_channels} ch, {num_instruments} inst)"))
                    .monospace()
                    .size(11.5)
                    .color(Color32::from_rgb(175, 215, 235)),
            );
        });

        ui.add_space(6.0);

        if total_rows == 0 {
            ui.label("Modulen har inga synliga pattern-rader.");
            return;
        }

        let is_xrns = self.tracker.is_xrns();

        // Renoise (.xrns) interactive channel sound bar: change/add/remove sounds per channel!
        let mut xrns_load_ch: Option<usize> = None;
        let mut xrns_remove_smp_ch: Option<usize> = None;
        let mut xrns_clear_ch: Option<usize> = None;
        let mut xrns_mute_ch: Option<usize> = None;

        if !is_xrns && self.tracker.loaded_xmrs_bytes.is_some() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Skrivskyddad .xm/.mod/.s3m/.it-uppspelning — vill du byta ljud, editera noter eller spara som .xrns?")
                        .size(10.5)
                        .color(Color32::from_rgb(200, 210, 225)),
                );
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Redigera & Byt ljud (Öppna i Renoise-editor)")
                                .strong()
                                .size(10.5)
                                .color(INK_DARK),
                        )
                        .fill(Color32::from_rgb(235, 195, 50)),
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
            });
            ui.add_space(4.0);
        }

        if is_xrns {
            // Full Renoise Song Edit Toolbar (EDIT, STEP, OCT, Inst, BPM, LPB, +Pattern, +Channel, Save .xrns)
            let mut save_xrns_clicked = false;
            let mut append_pat_clicked = false;
            let mut add_ch_clicked = false;
            let mut remove_ch_clicked = false;
            let mut tempo_changed: Option<(f32, usize)> = None;

            ui.horizontal(|ui| {
                let edit_col = if self.xrns_edit_mode {
                    HEADER_RED
                } else {
                    Color32::from_rgb(52, 58, 68)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(if self.xrns_edit_mode { "EDIT: ON" } else { "EDIT: OFF" })
                                .strong()
                                .size(10.0)
                                .color(Color32::WHITE),
                        )
                        .fill(edit_col),
                    )
                    .clicked()
                {
                    self.xrns_edit_mode = !self.xrns_edit_mode;
                }

                ui.label(RichText::new("STEP:").size(9.5).color(Color32::LIGHT_GRAY));
                for st in 0..=4 {
                    if ui.selectable_label(self.xrns_edit_step == st, format!("{st}")).clicked() {
                        self.xrns_edit_step = st;
                    }
                }

                ui.label(RichText::new("OCT:").size(9.5).color(Color32::LIGHT_GRAY));
                ui.add(egui::DragValue::new(&mut self.xrns_base_oct).range(1..=7));

                ui.label(RichText::new("INST:").size(9.5).color(Color32::LIGHT_GRAY));
                let max_inst = num_instruments.saturating_sub(1);
                if self.xrns_selected_inst > max_inst {
                    self.xrns_selected_inst = 0;
                }
                ui.add(
                    egui::DragValue::new(&mut self.xrns_selected_inst)
                        .range(0..=max_inst)
                        .prefix("0x"),
                );

                if let Some(song) = &self.tracker.xrns_song {
                    let mut bpm = song.bpm;
                    let mut lpb = song.lpb;
                    ui.separator();
                    ui.label(RichText::new("BPM:").size(9.5).color(Color32::LIGHT_GRAY));
                    let b_chg = ui.add(egui::DragValue::new(&mut bpm).range(40.0..=260.0)).changed();
                    ui.label(RichText::new("LPB:").size(9.5).color(Color32::LIGHT_GRAY));
                    let l_chg = ui.add(egui::DragValue::new(&mut lpb).range(1..=16)).changed();
                    if b_chg || l_chg {
                        tempo_changed = Some((bpm, lpb));
                    }
                }

                ui.separator();
                if ui.small_button("+ Pattern (64)").on_hover_text("Lägg till ett nytt 64-raders pattern i slutet").clicked() {
                    append_pat_clicked = true;
                }
                if ui.small_button("+ Kanal").on_hover_text("Lägg till ett nytt spår (upp till 16)").clicked() {
                    add_ch_clicked = true;
                }
                if ui
                    .add_enabled(vis_ch > 1, egui::Button::new("- Kanal").small())
                    .on_hover_text("Ta bort sista kanalen")
                    .clicked()
                {
                    remove_ch_clicked = true;
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Spara .xrns").strong().size(10.0).color(Color32::WHITE))
                            .fill(Color32::from_rgb(46, 150, 82)),
                    )
                    .clicked()
                {
                    save_xrns_clicked = true;
                }
            });

            if let Some((bpm, lpb)) = tempo_changed {
                self.tracker.xrns_set_tempo(bpm, lpb);
            }
            if append_pat_clicked {
                self.tracker.xrns_append_pattern(64);
                self.status_text = Some(("Lade till nytt 64-raders pattern i Renoise-låten".to_string(), false));
            }
            if add_ch_clicked {
                self.tracker.xrns_add_channel();
                self.status_text = Some(("Lade till ny kanal i Renoise-låten".to_string(), false));
            }
            if remove_ch_clicked {
                self.tracker.xrns_remove_channel();
                self.xrns_cursor_ch = self.xrns_cursor_ch.min(vis_ch.saturating_sub(2));
                self.status_text = Some(("Tog bort sista kanalen i Renoise-låten".to_string(), false));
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

            ui.label(
                RichText::new("Tangenter (EDIT: ON): Z-M / Q-U = Noter | A = OFF | Del = Rensa | Pilar / PgUp / PgDn = Flytta markör | Space = Play/Pause")
                    .size(9.5)
                    .color(Color32::from_rgb(145, 175, 198)),
            );

            // Handle full Renoise QWERTY keyboard editing
            if self.xrns_edit_mode {
                self.handle_xrns_keyboard_input(ui.ctx(), total_rows, vis_ch);
            }

            ui.add_space(4.0);
        }

        // Unified horizontal scroll area: channel sound controls sit directly above each channel column!
        let total = total_rows;
        let mod_playing = self.tracker.shared.playing.load(Ordering::Relaxed);
        let focus_row = if is_xrns && !mod_playing {
            self.xrns_cursor_row.min(total - 1)
        } else {
            cur_tl.min(total - 1)
        };
        let center = cur_tl.min(total - 1);
        let half_win = 14usize;
        let start = focus_row.saturating_sub(half_win);
        let end = (start + 29).min(total);

        let mut seek_target: Option<usize> = None;
        let mut cell_add_step: Option<(usize, usize)> = None;
        let mut cell_delete: Option<(usize, usize)> = None;

        if let Some(info_ref) = self.tracker.info.as_ref() {
        let actual_end = end.min(info_ref.rows.len());
        egui::ScrollArea::horizontal()
            .id_salt("mod_tracker_hscroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
            egui::Grid::new("mod_tracker_rows")
                .spacing([5.0, 2.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("POS  ROW").monospace().strong().size(11.0).color(Color32::from_rgb(130, 185, 220)));
                    for ch in 0..vis_ch {
                        if is_xrns {
                            let muted = self.tracker.xrns_channel_muted.get(ch).copied().unwrap_or(false);
                            let custom_name = self.tracker.xrns_channel_custom.get(ch).and_then(|o| o.as_deref());
                            Frame::none()
                                .fill(Color32::from_rgb(24, 30, 40))
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(52, 66, 84)))
                                .rounding(Rounding::same(2.0))
                                .inner_margin(Margin::symmetric(3.0, 2.0))
                                .show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 2.0;
                                            ui.label(
                                                RichText::new(format!("CH{:02}", ch + 1))
                                                    .monospace()
                                                    .strong()
                                                    .size(10.0)
                                                    .color(if muted {
                                                        Color32::from_rgb(120, 125, 135)
                                                    } else {
                                                        Color32::from_rgb(255, 215, 95)
                                                    }),
                                            );
                                            if ui
                                                .add(
                                                    egui::Button::new(RichText::new("M").size(8.5).color(Color32::WHITE))
                                                        .fill(if muted { HEADER_RED } else { Color32::from_rgb(52, 58, 68) })
                                                        .small(),
                                                )
                                                .on_hover_text("Mute/Unmute kanal")
                                                .clicked()
                                            {
                                                xrns_mute_ch = Some(ch);
                                            }
                                            if ui
                                                .small_button("C")
                                                .on_hover_text("Rensa alla noter på denna kanal")
                                                .clicked()
                                            {
                                                xrns_clear_ch = Some(ch);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 2.0;
                                            if ui
                                                .small_button("+Ljud")
                                                .on_hover_text("Byt/lägg till .wav/.flac-ljud på denna kanal")
                                                .clicked()
                                            {
                                                xrns_load_ch = Some(ch);
                                            }
                                            if let Some(cname) = custom_name {
                                                let short: String = cname.chars().take(6).collect();
                                                ui.label(
                                                    RichText::new(short)
                                                        .size(8.5)
                                                        .color(Color32::from_rgb(90, 230, 250)),
                                                );
                                                if ui
                                                    .small_button("X")
                                                    .on_hover_text("Ta bort eget ljud (återgå till original)")
                                                    .clicked()
                                                {
                                                    xrns_remove_smp_ch = Some(ch);
                                                }
                                            }
                                        });
                                    });
                                });
                        } else {
                            ui.label(
                                RichText::new(format!("  CH{:02}  ", ch + 1))
                                    .monospace()
                                    .strong()
                                    .size(11.0)
                                    .color(Color32::from_rgb(130, 185, 220)),
                            );
                        }
                    }
                    ui.end_row();

                    for idx in start..actual_end {
                        let r = &info_ref.rows[idx];
                        let is_cur = idx == center;
                        let bg = if is_cur {
                            Color32::from_rgb(38, 86, 138)
                        } else if r.row_idx % 4 == 0 {
                            Color32::from_rgb(24, 30, 38)
                        } else {
                            Color32::from_rgb(16, 20, 26)
                        };

                        let row_txt = format!("{:02X}:{:02X} {:02X}", r.order_idx, r.pattern_idx, r.row_idx);
                        let row_col = if is_cur {
                            Color32::from_rgb(255, 240, 90)
                        } else if r.row_idx % 4 == 0 {
                            Color32::from_rgb(155, 210, 245)
                        } else {
                            Color32::from_rgb(110, 122, 138)
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(row_txt).monospace().size(11.5).color(row_col))
                                    .fill(bg)
                                    .frame(true),
                            )
                            .on_hover_text("Klicka för att hoppa hit i låten")
                            .clicked()
                        {
                            seek_target = Some(idx);
                        }

                        for (ch, cell) in r.cells.iter().enumerate() {
                            let c_col = if is_cur {
                                Color32::WHITE
                            } else if cell.starts_with("---") {
                                Color32::from_rgb(72, 82, 96)
                            } else if cell.starts_with("===") || cell.starts_with("^^^") || cell.starts_with("OFF") {
                                Color32::from_rgb(225, 110, 110)
                            } else {
                                Color32::from_rgb(125, 235, 165)
                            };
                            if is_xrns {
                                let is_cursor_cell =
                                    idx == self.xrns_cursor_row && ch == self.xrns_cursor_ch;
                                let cell_bg = if is_cursor_cell {
                                    Color32::from_rgb(28, 118, 148)
                                } else {
                                    bg
                                };
                                let resp = ui
                                    .add(
                                        egui::Button::new(RichText::new(cell).monospace().size(11.5).color(c_col))
                                            .fill(cell_bg)
                                            .frame(is_cursor_cell),
                                    )
                                    .on_hover_text("Vänsterklick: markera / lägg till not | Högerklick: ta bort not");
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
                                Frame::none()
                                    .fill(bg)
                                    .inner_margin(Margin::symmetric(4.0, 1.0))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(cell).monospace().size(11.5).color(c_col));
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
            self.tracker
                .xrns_add_or_step_cell(idx, ch, self.xrns_selected_inst);
        }
        if let Some((idx, ch)) = cell_delete {
            self.tracker.xrns_delete_cell(idx, ch);
        }
        if let Some(ch) = xrns_mute_ch {
            self.tracker.xrns_toggle_mute(ch);
        }
        if let Some(ch) = xrns_clear_ch {
            self.tracker.xrns_clear_channel(ch);
            self.status_text = Some((format!("Rensade alla noter på CH{:02}", ch + 1), false));
        }
        if let Some(ch) = xrns_remove_smp_ch {
            self.tracker.xrns_remove_channel_sample(ch);
            self.status_text = Some((format!("Återställde CH{:02} till original-ljud", ch + 1), false));
        }
        if let Some(ch) = xrns_load_ch {
            if let Some(path) = rfd::FileDialog::new()
                .set_title(format!("Välj nytt ljud (.wav/.flac) för Renoise CH{:02}", ch + 1))
                .add_filter("Ljudfiler (.wav, .flac)", &["wav", "flac"])
                .pick_file()
            {
                match self.tracker.xrns_set_channel_sample(ch, &path) {
                    Ok(msg) => self.status_text = Some((msg, false)),
                    Err(err) => self.status_text = Some((err, true)),
                }
            }
        }
    }

    fn handle_xrns_keyboard_input(&mut self, ctx: &egui::Context, total_rows: usize, num_ch: usize) {
        use egui::Key;
        if total_rows == 0 || num_ch == 0 {
            return;
        }
        self.xrns_cursor_row = self.xrns_cursor_row.min(total_rows - 1);
        self.xrns_cursor_ch = self.xrns_cursor_ch.min(num_ch - 1);

        let mut note_to_write: Option<Option<i32>> = None; // Some(Some(midi)) | Some(Some(-1)) | Some(None)
        let mut advance = false;

        ctx.input(|i| {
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
                note_to_write = Some(Some(-1)); // OFF
                advance = true;
                return;
            }

            let piano: [(Key, i32, i32); 24] = [
                (Key::Z, 0, 0),
                (Key::S, 1, 0),
                (Key::X, 2, 0),
                (Key::D, 3, 0),
                (Key::C, 4, 0),
                (Key::V, 5, 0),
                (Key::G, 6, 0),
                (Key::B, 7, 0),
                (Key::H, 8, 0),
                (Key::N, 9, 0),
                (Key::J, 10, 0),
                (Key::M, 11, 0),
                (Key::Q, 0, 1),
                (Key::Num2, 1, 1),
                (Key::W, 2, 1),
                (Key::Num3, 3, 1),
                (Key::E, 4, 1),
                (Key::R, 5, 1),
                (Key::Num5, 6, 1),
                (Key::T, 7, 1),
                (Key::Num6, 8, 1),
                (Key::Y, 9, 1),
                (Key::Num7, 10, 1),
                (Key::U, 11, 1),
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

        if let Some(n_opt) = note_to_write {
            let inst = if n_opt.map(|n| n >= 0).unwrap_or(false) {
                Some(self.xrns_selected_inst)
            } else {
                None
            };
            self.tracker.xrns_set_cell_exact(
                self.xrns_cursor_row,
                self.xrns_cursor_ch,
                n_opt,
                inst,
            );
        }
        if advance {
            self.xrns_cursor_row = (self.xrns_cursor_row + self.xrns_edit_step) % total_rows;
        }
    }
}

fn draw_tracker_synth_sound_card(
    ui: &mut Ui,
    ch_label: &str,
    pat_name: &str,
    title_col: Color32,
    params: &mut Tb303Params,
    custom_sample: Option<&str>,
    on_load: &mut dyn FnMut(),
    on_clear: &mut dyn FnMut(),
) {
    Frame::none()
        .fill(Color32::from_rgb(26, 32, 42))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 84)))
        .rounding(Rounding::same(3.0))
        .inner_margin(Margin::same(5.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{ch_label} ({pat_name})"))
                        .monospace()
                        .strong()
                        .size(10.5)
                        .color(title_col),
                );
                egui::ComboBox::from_id_salt(format!("trk_card_{ch_label}"))
                    .selected_text(RichText::new(params.model.name()).size(10.0))
                    .width(76.0)
                    .show_ui(ui, |ui| {
                        for m in SynthModel::ALL {
                            ui.selectable_value(&mut params.model, m, m.name());
                        }
                    });
            });

            ui.horizontal(|ui| {
                if let Some(name) = custom_sample {
                    ui.label(
                        RichText::new(format!("SMP: {name}"))
                            .size(9.5)
                            .color(Color32::from_rgb(90, 230, 250)),
                    );
                    if ui.small_button("X").on_hover_text("Återgå till synt").clicked() {
                        on_clear();
                    }
                } else {
                    let saw = params.waveform == Waveform::Saw;
                    if ui
                        .add(
                            egui::Button::new(RichText::new("SAW").size(9.0).color(Color32::WHITE))
                                .fill(if saw { HEADER_RED } else { Color32::from_rgb(55, 62, 72) }),
                        )
                        .clicked()
                    {
                        params.waveform = Waveform::Saw;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("SQR").size(9.0).color(Color32::WHITE))
                                .fill(if !saw { HEADER_RED } else { Color32::from_rgb(55, 62, 72) }),
                        )
                        .clicked()
                    {
                        params.waveform = Waveform::Square;
                    }
                }
                if ui
                    .small_button("+ Ljud")
                    .on_hover_text("Ladda egen .wav/.flac-sampling på denna kanal")
                    .clicked()
                {
                    on_load();
                }
            });

            ui.horizontal(|ui| {
                rotary_knob(ui, &mut params.cutoff, 0.0..=1.0, 0.38, "CUT", KNOB_DARK, Color32::LIGHT_GRAY, 22.0);
                rotary_knob(ui, &mut params.resonance, 0.0..=1.0, 0.65, "RES", KNOB_DARK, Color32::LIGHT_GRAY, 22.0);
                rotary_knob(ui, &mut params.decay, 0.0..=1.0, 0.45, "DEC", KNOB_DARK, Color32::LIGHT_GRAY, 22.0);
                rotary_knob(ui, &mut params.volume, 0.0..=1.0, 0.75, "VOL", KNOB_DARK, Color32::from_rgb(120, 230, 145), 22.0);
            });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.toggle_value(&mut params.mute, RichText::new("M").size(9.0));
                ui.toggle_value(&mut params.solo, RichText::new("S").size(9.0));
                ui.toggle_value(&mut params.dist_send, RichText::new("DST").size(9.0));
                ui.toggle_value(&mut params.delay_send, RichText::new("DLY").size(9.0));
                ui.toggle_value(&mut params.pcf_send, RichText::new("PCF").size(9.0));
            });
        });
}

fn draw_tracker_drum_sound_card(
    ui: &mut Ui,
    ch_label: &str,
    pat_name: &str,
    title_col: Color32,
    params: &mut DrumParams,
    custom_sample: Option<&str>,
    on_load: &mut dyn FnMut(),
    on_clear: &mut dyn FnMut(),
) {
    Frame::none()
        .fill(Color32::from_rgb(26, 32, 42))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 84)))
        .rounding(Rounding::same(3.0))
        .inner_margin(Margin::same(5.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{ch_label} ({pat_name})"))
                        .monospace()
                        .strong()
                        .size(10.5)
                        .color(title_col),
                );
                egui::ComboBox::from_id_salt(format!("trk_card_{ch_label}"))
                    .selected_text(RichText::new(params.model.name()).size(10.0))
                    .width(72.0)
                    .show_ui(ui, |ui| {
                        for m in DrumModel::ALL {
                            ui.selectable_value(&mut params.model, m, m.name());
                        }
                    });
            });

            ui.horizontal(|ui| {
                if let Some(name) = custom_sample {
                    ui.label(
                        RichText::new(format!("BD: {name}"))
                            .size(9.5)
                            .color(Color32::from_rgb(90, 230, 250)),
                    );
                    if ui.small_button("X").on_hover_text("Återgå till standard-BD").clicked() {
                        on_clear();
                    }
                } else {
                    ui.label(
                        RichText::new("Inbyggt kit")
                            .size(9.5)
                            .color(Color32::from_rgb(150, 160, 175)),
                    );
                }
                if ui
                    .small_button("+ Ljud")
                    .on_hover_text("Ladda egen .wav/.flac-sampling (ersätter BD på denna kanal)")
                    .clicked()
                {
                    on_load();
                }
            });

            ui.horizontal(|ui| {
                rotary_knob(ui, &mut params.voice_levels[0], 0.0..=1.2, 0.95, "BD", KNOB_DARK, Color32::LIGHT_GRAY, 22.0);
                rotary_knob(ui, &mut params.voice_levels[1], 0.0..=1.2, 0.85, "SD", KNOB_DARK, Color32::LIGHT_GRAY, 22.0);
                rotary_knob(ui, &mut params.voice_levels[6], 0.0..=1.2, 0.70, "CH", KNOB_DARK, Color32::LIGHT_GRAY, 22.0);
                rotary_knob(ui, &mut params.volume, 0.0..=1.2, 0.80, "VOL", KNOB_DARK, Color32::from_rgb(120, 230, 145), 22.0);
            });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.toggle_value(&mut params.mute, RichText::new("M").size(9.0));
                ui.toggle_value(&mut params.solo, RichText::new("S").size(9.0));
                ui.toggle_value(&mut params.dist_send, RichText::new("DST").size(9.0));
                ui.toggle_value(&mut params.delay_send, RichText::new("DLY").size(9.0));
                ui.toggle_value(&mut params.pcf_send, RichText::new("PCF").size(9.0));
            });
        });
}

fn draw_tracker_synth_cell(
    ui: &mut Ui,
    step: &mut Tb303Step,
    is_now: bool,
    is_cursor: bool,
) -> bool {
    let mut interacted = false;
    let frame_stroke = if is_cursor {
        Stroke::new(1.5_f32, Color32::from_rgb(80, 230, 255))
    } else {
        Stroke::NONE
    };
    Frame::none().stroke(frame_stroke).inner_margin(Margin::same(1.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let note_str = if step.gate {
                let oct = 2 + step.octave as i32;
                format!("{}{}", NOTE_NAMES[step.note as usize], oct)
            } else {
                "---".to_string()
            };
            let bg = if is_now {
                Color32::from_rgb(45, 105, 165)
            } else if step.gate {
                Color32::from_rgb(36, 46, 58)
            } else {
                Color32::from_rgb(22, 26, 32)
            };
            let fg = if step.gate {
                Color32::from_rgb(130, 240, 175)
            } else {
                Color32::from_rgb(80, 90, 104)
            };
            let r = ui
                .add(
                    egui::Button::new(RichText::new(note_str).monospace().strong().size(12.0).color(fg))
                        .min_size(Vec2::new(42.0, 20.0))
                        .fill(bg),
                )
                .on_hover_text("Vänsterklick: byt ton / slå på | Högerklick: -1 halvton");
            if r.clicked() {
                interacted = true;
                if !step.gate {
                    step.gate = true;
                } else {
                    step.note = (step.note + 1) % 12;
                }
            }
            if r.secondary_clicked() {
                interacted = true;
                if step.gate {
                    step.note = (step.note + 11) % 12;
                }
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new(if step.gate { "ON" } else { ".." })
                            .monospace()
                            .size(10.0)
                            .color(Color32::WHITE),
                    )
                    .min_size(Vec2::new(26.0, 20.0))
                    .fill(if step.gate {
                        Color32::from_rgb(50, 130, 75)
                    } else {
                        Color32::from_rgb(36, 40, 46)
                    }),
                )
                .clicked()
            {
                interacted = true;
                step.gate = !step.gate;
            }

            if ui
                .add(
                    egui::Button::new(RichText::new("A").monospace().size(10.0).color(Color32::WHITE))
                        .min_size(Vec2::new(20.0, 20.0))
                        .fill(if step.accent {
                            Color32::from_rgb(220, 125, 30)
                        } else {
                            Color32::from_rgb(36, 40, 46)
                        }),
                )
                .clicked()
            {
                interacted = true;
                step.accent = !step.accent;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("S").monospace().size(10.0).color(Color32::WHITE))
                        .min_size(Vec2::new(20.0, 20.0))
                        .fill(if step.slide {
                            Color32::from_rgb(48, 135, 210)
                        } else {
                            Color32::from_rgb(36, 40, 46)
                        }),
                )
                .clicked()
            {
                interacted = true;
                step.slide = !step.slide;
            }
        });
    });
    interacted
}

fn draw_tracker_drum_cell(
    ui: &mut Ui,
    pat: &mut DrumPattern,
    row: usize,
    is_now: bool,
    is_cursor: bool,
    accent_col: Color32,
) -> bool {
    let mut interacted = false;
    let frame_stroke = if is_cursor {
        Stroke::new(1.5_f32, Color32::from_rgb(80, 230, 255))
    } else {
        Stroke::NONE
    };
    Frame::none().stroke(frame_stroke).inner_margin(Margin::same(1.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for v in 0..NUM_DRUM_VOICES {
                let on = pat.steps[v][row];
                let bg = if is_now && on {
                    Color32::from_rgb(255, 230, 70)
                } else if on {
                    accent_col
                } else {
                    Color32::from_rgb(28, 32, 38)
                };
                let fg = if on { INK_DARK } else { Color32::from_rgb(85, 92, 102) };
                if ui
                    .add(
                        egui::Button::new(RichText::new(DRUM_NAMES[v]).monospace().size(9.5).color(fg))
                            .min_size(Vec2::new(24.0, 20.0))
                            .fill(bg),
                    )
                    .clicked()
                {
                    interacted = true;
                    pat.steps[v][row] = !on;
                }
            }
        });
    });
    interacted
}

impl eframe::App for RebornApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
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

        // Drain incoming MIDI tracker notes when in Tracker Edit mode
        let mut midi_tracker_notes = Vec::new();
        if let Ok(mut tq) = self.shared.midi_tracker_notes.try_lock() {
            if !tq.is_empty() {
                midi_tracker_notes.extend(tq.drain(..));
            }
        }
        if !midi_tracker_notes.is_empty() && self.view_mode == ViewMode::Tracker {
            match self.tracker_tab {
                TrackerTab::RebornGrid if self.tracker_edit_mode => {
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
                TrackerTab::ModulePlayer if self.tracker.is_xrns() && self.xrns_edit_mode => {
                    let total_rows = self
                        .tracker
                        .info
                        .as_ref()
                        .map(|i| i.rows.len())
                        .unwrap_or(0);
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

        let mut pending_all_switch: Option<usize> = None;
        let mut pending_unit_switch: Option<(usize, usize)> = None;

        // === TOP TRANSPORT BAR (ReBirth brushed steel header) ===
        egui::TopBottomPanel::top("rebirth_transport")
            .frame(Frame::none().fill(STEEL_TOP).inner_margin(Margin::symmetric(8.0, 5.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Shuffle
                    ui.vertical(|ui| {
                        ui.label(RichText::new("SHUFFLE").size(9.0).strong().color(Color32::WHITE));
                        ui.add(
                            egui::Slider::new(&mut self.params.seq.swing, 0.0..=0.75)
                                .show_value(false)
                                .trailing_fill(true),
                        );
                    });

                    ui.separator();

                    // Tempo with - [LED] +
                    ui.vertical(|ui| {
                        ui.label(RichText::new("TEMPO").size(9.0).strong().color(Color32::WHITE));
                        ui.horizontal(|ui| {
                            if ui.small_button("-").clicked() {
                                self.params.seq.bpm = (self.params.seq.bpm - 1.0).max(60.0);
                            }
                            led_display(ui, &format!("{:03.0}", self.params.seq.bpm), 46.0, 22.0);
                            if ui.small_button("+").clicked() {
                                self.params.seq.bpm = (self.params.seq.bpm + 1.0).min(200.0);
                            }
                        });
                    });

                    ui.separator();

                    // Pattern / Song Mode toggle
                    ui.vertical(|ui| {
                        ui.label(RichText::new("MODE").size(9.0).strong().color(Color32::WHITE));
                        ui.horizontal(|ui| {
                            let pat_col = if !self.params.seq.song_mode {
                                Color32::from_rgb(235, 195, 50)
                            } else {
                                Color32::from_rgb(55, 62, 72)
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("PAT").size(10.0).color(
                                        if !self.params.seq.song_mode {
                                            INK_DARK
                                        } else {
                                            Color32::WHITE
                                        },
                                    ))
                                    .fill(pat_col),
                                )
                                .clicked()
                            {
                                self.params.seq.song_mode = false;
                            }
                            let song_col = if self.params.seq.song_mode {
                                Color32::from_rgb(235, 195, 50)
                            } else {
                                Color32::from_rgb(55, 62, 72)
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("SONG").size(10.0).color(
                                        if self.params.seq.song_mode {
                                            INK_DARK
                                        } else {
                                            Color32::WHITE
                                        },
                                    ))
                                    .fill(song_col),
                                )
                                .clicked()
                            {
                                self.params.seq.song_mode = true;
                            }
                        });
                    });

                    ui.separator();

                    // Transport: PLAY | STOP | REC (linked to both Rack & Tracker Module Player!)
                    let mod_playing = self.tracker.shared.playing.load(Ordering::Relaxed);
                    let in_mod_player = self.view_mode == ViewMode::Tracker
                        && self.tracker_tab == TrackerTab::ModulePlayer
                        && self.tracker.info.is_some();
                    let any_playing = self.params.seq.playing || mod_playing;

                    let play_fill = if any_playing {
                        Color32::from_rgb(46, 170, 72)
                    } else {
                        Color32::from_rgb(60, 68, 80)
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new("PLAY").strong().size(11.0).color(Color32::WHITE))
                                .min_size(Vec2::new(46.0, 28.0))
                                .fill(play_fill),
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
                            egui::Button::new(RichText::new("STOP").strong().size(11.0).color(Color32::WHITE))
                                .min_size(Vec2::new(46.0, 28.0))
                                .fill(Color32::from_rgb(60, 68, 80)),
                        )
                        .clicked()
                    {
                        // Universal STOP: stops both Tracker module and ReBorn sequencer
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
                                        "Låt inspelad ({} takter + reglage) - reglage återställda!",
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

                    let rec_fill = if self.params.seq.recording {
                        Color32::from_rgb(225, 35, 35)
                    } else {
                        Color32::from_rgb(92, 42, 46)
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("REC")
                                    .strong()
                                    .size(11.0)
                                    .color(if self.params.seq.recording {
                                        Color32::WHITE
                                    } else {
                                        Color32::from_rgb(255, 175, 175)
                                    }),
                            )
                            .min_size(Vec2::new(42.0, 28.0))
                            .fill(rec_fill),
                        )
                        .on_hover_text("Spela in låt (patterns + reglage)")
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
                                self.status_text = Some((
                                    format!(
                                        "Låt inspelad ({} takter + reglage) - reglage återställda!",
                                        self.params.seq.song_bars.len()
                                    ),
                                    false,
                                ));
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
                                "REC: Byt patterns (A1-B4) och vrid på rattar live, tryck STOP när du är klar!".to_string(),
                                false,
                            ));
                        }
                    }

                    ui.separator();

                    // BAR LED Display
                    ui.vertical(|ui| {
                        ui.label(RichText::new("BAR").size(9.0).strong().color(Color32::WHITE));
                        let bar_num = if self.params.seq.playing {
                            if self.params.seq.song_mode && !self.params.seq.song_bars.is_empty() {
                                (current_bar % self.params.seq.song_bars.len()) + 1
                            } else {
                                current_bar + 1
                            }
                        } else {
                            1
                        };
                        led_display(ui, &format!("{bar_num:03}"), 44.0, 22.0);
                    });

                    ui.separator();

                    // File, WAV Export, MIDI & Reset buttons
                    if ui.button("Öppna").on_hover_text("Öppna .rbs eller .reborn").clicked() {
                        self.handle_open();
                    }
                    if ui.button("Spara").clicked() {
                        self.handle_save(false);
                    }
                    if ui.button("Spara som").clicked() {
                        self.handle_save(true);
                    }
                    if ui
                        .button("Export WAV")
                        .on_hover_text("Exportera inspelad låt (eller 4 takter pattern) som WAV-ljudfil")
                        .clicked()
                    {
                        self.handle_export_wav();
                    }
                    if ui
                        .button("Export XRNS")
                        .on_hover_text("Exportera patterns & samplingar till Renoise (.xrns)")
                        .clicked()
                    {
                        self.handle_export_xrns();
                    }
                    if ui
                        .button("Export MIDI")
                        .on_hover_text("Exportera patterns/låt som Standard MIDI-fil (.mid)")
                        .clicked()
                    {
                        self.handle_export_midi();
                    }
                    if ui
                        .button("Reset")
                        .on_hover_text("Återställ alla reglage till ursprungsläge")
                        .clicked()
                    {
                        self.params.reset_controls();
                        self.status_text = Some((
                            "Återställde alla reglage till ursprungsläge".to_string(),
                            false,
                        ));
                    }

                    // MIDI Input selector popup + live green activity LED
                    let midi_active = self.shared.midi_led.swap(false, Ordering::Relaxed);
                    let (led_r, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                    let led_col = if midi_active {
                        Color32::from_rgb(70, 255, 110)
                    } else if self.midi.connected_port.is_some() {
                        Color32::from_rgb(45, 145, 75)
                    } else {
                        Color32::from_rgb(55, 60, 68)
                    };
                    ui.painter().circle_filled(led_r.center(), 4.0, led_col);

                    let midi_label = match &self.midi.connected_port {
                        Some(_) => "MIDI: ON",
                        None => "MIDI",
                    };
                    let midi_fill = if self.midi.connected_port.is_some() {
                        Color32::from_rgb(55, 165, 95)
                    } else {
                        Color32::from_rgb(60, 68, 80)
                    };
                    ui.menu_button(
                        RichText::new(midi_label).strong().size(10.5).color(Color32::WHITE),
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
                                    let is_conn = self.midi.connected_port.as_deref() == Some(name.as_str());
                                    if ui.selectable_label(is_conn, name).clicked() {
                                        match self.midi.connect(idx, self.shared.clone()) {
                                            Ok(msg) => self.status_text = Some((msg, false)),
                                            Err(err) => self.status_text = Some((err, true)),
                                        }
                                        ui.close_menu();
                                    }
                                }
                            }
                            ui.separator();
                            ui.label(
                                RichText::new("Ch1: 303#1 | Ch2: 303#2 | Ch10: Trummor\nCC74: Cutoff | CC71: Reso | CC1: EnvMod")
                                    .size(9.5)
                                    .color(Color32::from_rgb(175, 185, 195)),
                            );
                        },
                    )
                    .response
                    .on_hover_text("Anslut MIDI-keyboard eller controller");
                    let _ = midi_fill;

                    // Compact right-aligned ReBorn RB-338 logo badge
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        Frame::none()
                            .fill(Color32::from_rgb(54, 64, 78))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(138, 150, 166)))
                            .rounding(Rounding::same(3.0))
                            .inner_margin(Margin::symmetric(10.0, 3.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(86.0);
                                    ui.label(
                                        RichText::new("ReBorn")
                                            .strong()
                                            .size(15.0)
                                            .color(Color32::from_rgb(240, 244, 250)),
                                    );
                                    ui.label(
                                        RichText::new("RB-338")
                                            .strong()
                                            .size(10.0)
                                            .color(Color32::from_rgb(180, 195, 215)),
                                    );
                                });
                            });
                    });
                });

                ui.add_space(3.0);

                // Row 2: View switcher (RACK / TRACKER) + Global Pattern Bank + LINK/INDEP + Copy / Paste / Clear + Status
                ui.horizontal(|ui| {
                    let rack_sel = self.view_mode == ViewMode::Rack;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("RACK").strong().size(10.5).color(if rack_sel {
                                    INK_DARK
                                } else {
                                    Color32::WHITE
                                }),
                            )
                            .fill(if rack_sel {
                                Color32::from_rgb(235, 195, 50)
                            } else {
                                Color32::from_rgb(55, 62, 74)
                            }),
                        )
                        .on_hover_text("Visa klassiska ReBorn RB-338-racket")
                        .clicked()
                    {
                        self.view_mode = ViewMode::Rack;
                    }
                    let trk_sel = self.view_mode == ViewMode::Tracker;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("TRACKER").strong().size(10.5).color(if trk_sel {
                                    INK_DARK
                                } else {
                                    Color32::WHITE
                                }),
                            )
                            .fill(if trk_sel {
                                Color32::from_rgb(80, 210, 235)
                            } else {
                                Color32::from_rgb(55, 62, 74)
                            }),
                        )
                        .on_hover_text("Visa inbyggd Tracker & .xm/.mod/.s3m/.it-spelare")
                        .clicked()
                    {
                        self.view_mode = ViewMode::Tracker;
                    }

                    ui.separator();
                    ui.label(RichText::new("PATTERN:").strong().size(10.5).color(Color32::WHITE));
                    for i in 0..NUM_PATTERNS {
                        let is_sel = self.params.seq.current_pattern == i;
                        let fill = if is_sel {
                            HEADER_RED
                        } else {
                            Color32::from_rgb(55, 62, 74)
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(PATTERN_NAMES[i])
                                        .size(10.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(fill),
                            )
                            .clicked()
                        {
                            pending_all_switch = Some(i);
                        }
                    }

                    ui.separator();
                    let link_on = self.params.seq.link_patterns;
                    let link_col = if link_on {
                        Color32::from_rgb(55, 160, 95)
                    } else {
                        Color32::from_rgb(215, 155, 45)
                    };
                    let link_txt = if link_on { "LINK" } else { "INDEP" };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(link_txt).strong().size(10.0).color(INK_DARK))
                                .fill(link_col),
                        )
                        .on_hover_text(
                            "LINK: alla 4 maskiner följer samma pattern | INDEP: varje maskin väljer eget pattern",
                        )
                        .clicked()
                    {
                        self.params.seq.link_patterns = !self.params.seq.link_patterns;
                        if self.params.seq.link_patterns {
                            let p = self.params.seq.current_pattern;
                            self.params.seq.unit_patterns = [p; 4];
                            self.status_text = Some((
                                "Pattern-läge: LINK (alla maskiner följer varandra)".to_string(),
                                false,
                            ));
                        } else {
                            self.status_text = Some((
                                "Pattern-läge: INDEP (varje maskin har egna patterns)".to_string(),
                                false,
                            ));
                        }
                    }

                    ui.separator();
                    if ui
                        .small_button("Copy")
                        .on_hover_text("Kopiera hela nuvarande pattern + rattlägen")
                        .clicked()
                    {
                        let idx = self.params.seq.current_pattern;
                        self.params.seq.patterns[idx].controls = self.params.capture_controls();
                        self.pattern_clipboard = Some(self.params.seq.patterns[idx].clone());
                        self.status_text = Some((
                            format!("Kopierade hela pattern {} (inkl. reglage)", PATTERN_NAMES[idx]),
                            false,
                        ));
                    }
                    if ui
                        .add_enabled(
                            self.pattern_clipboard.is_some(),
                            egui::Button::new("Paste").small(),
                        )
                        .on_hover_text("Klistra in kopierat pattern + rattlägen")
                        .clicked()
                    {
                        if let Some(copied) = &self.pattern_clipboard {
                            let idx = self.params.seq.current_pattern;
                            self.params.seq.patterns[idx] = copied.clone();
                            self.params.apply_controls(&copied.controls);
                            self.status_text = Some((
                                format!("Klistrade in pattern + reglage i {}", PATTERN_NAMES[idx]),
                                false,
                            ));
                        }
                    }
                    if ui.small_button("Clear").clicked() {
                        let idx = self.params.seq.current_pattern;
                        self.params.seq.patterns[idx] = Pattern::default();
                        self.params.reset_controls();
                        self.status_text = Some((
                            format!("Rensade pattern {}", PATTERN_NAMES[idx]),
                            false,
                        ));
                    }

                    if let Some((msg, is_err)) = &self.status_text {
                        ui.separator();
                        let col = if *is_err {
                            Color32::from_rgb(255, 110, 110)
                        } else {
                            Color32::from_rgb(215, 235, 210)
                        };
                        ui.label(RichText::new(msg).size(11.0).color(col));
                    }
                });

                // Song timeline strip
                if self.params.seq.recording || !self.params.seq.song_bars.is_empty() {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        let header_col = if self.params.seq.recording {
                            Color32::from_rgb(255, 95, 95)
                        } else {
                            Color32::from_rgb(255, 215, 85)
                        };
                        ui.label(
                            RichText::new(format!("SONG ({} takter):", self.params.seq.song_bars.len()))
                                .strong()
                                .size(10.5)
                                .color(header_col),
                        );

                        egui::ScrollArea::horizontal()
                            .id_salt("song_timeline")
                            .max_width(ui.available_width() - 85.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let mut remove_idx: Option<usize> = None;
                                    let bar_count = self.params.seq.song_bars.len();
                                    for (b_idx, bar_pats) in
                                        self.params.seq.song_bars.iter_mut().enumerate()
                                    {
                                        let is_playing_bar = self.params.seq.playing
                                            && self.params.seq.song_mode
                                            && !self.params.seq.recording
                                            && bar_count > 0
                                            && (current_bar % bar_count) == b_idx;
                                        let is_rec_latest = self.params.seq.recording
                                            && b_idx + 1 == bar_count;
                                        let fill = if is_rec_latest {
                                            Color32::from_rgb(215, 45, 45)
                                        } else if is_playing_bar {
                                            Color32::from_rgb(55, 175, 85)
                                        } else {
                                            Color32::from_rgb(48, 54, 64)
                                        };
                                        let all_same = bar_pats[0] == bar_pats[1]
                                            && bar_pats[1] == bar_pats[2]
                                            && bar_pats[2] == bar_pats[3];
                                        let label = if all_same {
                                            format!(
                                                "{}:{}",
                                                b_idx + 1,
                                                PATTERN_NAMES[bar_pats[0].min(NUM_PATTERNS - 1)]
                                            )
                                        } else {
                                            format!(
                                                "{}:{}/{}/{}/{}",
                                                b_idx + 1,
                                                PATTERN_NAMES[bar_pats[0].min(NUM_PATTERNS - 1)],
                                                PATTERN_NAMES[bar_pats[1].min(NUM_PATTERNS - 1)],
                                                PATTERN_NAMES[bar_pats[2].min(NUM_PATTERNS - 1)],
                                                PATTERN_NAMES[bar_pats[3].min(NUM_PATTERNS - 1)],
                                            )
                                        };
                                        let resp = ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(label)
                                                        .size(10.5)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(fill),
                                            )
                                            .on_hover_text(
                                                "Vänsterklick: byt pattern | Högerklick: ta bort",
                                            );
                                        if resp.clicked() {
                                            let next = (bar_pats[0] + 1) % NUM_PATTERNS;
                                            *bar_pats = [next; 4];
                                        }
                                        if resp.secondary_clicked() {
                                            remove_idx = Some(b_idx);
                                        }
                                    }
                                    if let Some(idx) = remove_idx {
                                        self.params.seq.song_bars.remove(idx);
                                    }
                                });
                            });

                        if ui.small_button("Clear Song").clicked() {
                            self.params.seq.song_bars.clear();
                            self.params.seq.song_automation.clear();
                            self.params.seq.song_initial_controls = None;
                            self.params.seq.song_mode = false;
                            self.status_text = Some(("Rensade inspelad låt".to_string(), false));
                        }
                    });
                }

                if let Some(err) = &self.audio_error {
                    ui.colored_label(Color32::RED, format!("Audio Error: {err}"));
                }
            });

        // === RIGHT COLUMN: MASTER + PCF + DELAY + DIST ===
        egui::SidePanel::right("rebirth_master_fx")
            .resizable(false)
            .exact_width(188.0)
            .frame(Frame::none().fill(STEEL_DARK).inner_margin(Margin::same(6.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    section_header(ui, "MASTER", HEADER_GREEN, false);
                    ui.add_space(4.0);
                    ui.horizontal_top(|ui| {
                        ui.add_space(44.0);
                        ui.vertical(|ui| {
                            ui.add_space(5.0);
                            draw_led_vu(ui, peak, 95.0);
                        });
                        ui.add_space(10.0);
                        vertical_fader(
                            ui,
                            &mut self.params.seq.master_volume,
                            0.0..=1.2,
                            0.8,
                            "LEVEL",
                            105.0,
                        );
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.add_space(5.0);
                            draw_led_vu(ui, peak * 0.96, 95.0);
                        });
                    });

                    ui.add_space(8.0);

                    section_header(ui, "PCF", HEADER_BLUE, true);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(28.0);
                        ui.selectable_value(&mut self.params.pcf.mode, PcfMode::Bandpass, "BP");
                        ui.selectable_value(&mut self.params.pcf.mode, PcfMode::Lowpass, "LP");
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(26.0);
                        vertical_fader(ui, &mut self.params.pcf.cutoff, 0.0..=1.0, 0.55, "FREQ", 72.0);
                        ui.add_space(22.0);
                        vertical_fader(ui, &mut self.params.pcf.resonance, 0.0..=1.0, 0.5, "Q", 72.0);
                    });

                    ui.add_space(8.0);

                    section_header(ui, "DELAY", HEADER_BLUE, true);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(42.0);
                        led_display(ui, &format!("{:03.0}ms", self.params.delay.time_ms), 78.0, 22.0);
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        rotary_knob(
                            ui,
                            &mut self.params.delay.time_ms,
                            40.0..=800.0,
                            280.0,
                            "TIME",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                        rotary_knob(
                            ui,
                            &mut self.params.delay.feedback,
                            0.0..=0.85,
                            0.42,
                            "F.BACK",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                        rotary_knob(
                            ui,
                            &mut self.params.delay.level,
                            0.0..=1.0,
                            0.55,
                            "LEVEL",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                    });

                    ui.add_space(8.0);

                    section_header(ui, "DIST", HEADER_BLUE, true);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        rotary_knob(
                            ui,
                            &mut self.params.distortion.amount,
                            0.0..=1.0,
                            0.45,
                            "AMOUNT",
                            KNOB_DARK,
                            Color32::WHITE,
                            32.0,
                        );
                        ui.add_space(14.0);
                        rotary_knob(
                            ui,
                            &mut self.params.distortion.shape,
                            0.0..=1.0,
                            0.5,
                            "SHAPE",
                            KNOB_DARK,
                            Color32::WHITE,
                            32.0,
                        );
                    });

                    ui.add_space(8.0);

                    // --- COMPRESSOR SECTION (classic ReBirth bottom-right COMP) ---
                    Frame::none()
                        .fill(HEADER_BLUE)
                        .rounding(Rounding::same(2.0))
                        .inner_margin(Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let led_col = if self.params.compressor.enabled {
                                    Color32::from_rgb(245, 55, 45)
                                } else {
                                    Color32::from_rgb(70, 30, 30)
                                };
                                if ui
                                    .add(
                                        egui::Button::new("")
                                            .min_size(Vec2::new(16.0, 10.0))
                                            .fill(led_col),
                                    )
                                    .on_hover_text("Slå på/av Master Compressor")
                                    .clicked()
                                {
                                    self.params.compressor.enabled = !self.params.compressor.enabled;
                                }
                                ui.label(RichText::new("COMP").strong().size(10.5).color(Color32::WHITE));
                            });
                        });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        rotary_knob(
                            ui,
                            &mut self.params.compressor.ratio,
                            0.0..=1.0,
                            0.40,
                            "RATIO",
                            KNOB_DARK,
                            Color32::WHITE,
                            32.0,
                        );
                        ui.add_space(14.0);
                        rotary_knob(
                            ui,
                            &mut self.params.compressor.threshold,
                            0.0..=1.0,
                            0.45,
                            "THRES",
                            KNOB_DARK,
                            Color32::WHITE,
                            32.0,
                        );
                    });
                    ui.add_space(3.0);
                    // Horizontal Gain Reduction LED meter
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new("GR").size(8.5).color(Color32::from_rgb(190, 200, 210)));
                        let (gr_rect, _) =
                            ui.allocate_exact_size(Vec2::new(134.0, 9.0), egui::Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(gr_rect, 1.5, Color32::from_rgb(18, 20, 24));
                        let segs = 12;
                        let seg_w = (gr_rect.width() - 4.0) / segs as f32;
                        let lit = (comp_gr.clamp(0.0, 1.0) * segs as f32).round() as usize;
                        for i in 0..segs {
                            let is_lit = i < lit;
                            let col = if is_lit {
                                if i >= 8 {
                                    Color32::from_rgb(245, 55, 45)
                                } else {
                                    Color32::from_rgb(245, 175, 45)
                                }
                            } else {
                                Color32::from_rgb(45, 36, 26)
                            };
                            let r = egui::Rect::from_min_size(
                                egui::pos2(gr_rect.left() + 2.0 + i as f32 * seg_w, gr_rect.top() + 2.0),
                                Vec2::new((seg_w - 1.5).max(2.0), gr_rect.height() - 4.0),
                            );
                            p.rect_filled(r, 1.0, col);
                        }
                    });

                    ui.add_space(8.0);

                    // --- REVERB SECTION ---
                    Frame::none()
                        .fill(HEADER_BLUE)
                        .rounding(Rounding::same(2.0))
                        .inner_margin(Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let led_col = if self.params.reverb.enabled {
                                    Color32::from_rgb(245, 55, 45)
                                } else {
                                    Color32::from_rgb(70, 30, 30)
                                };
                                if ui
                                    .add(
                                        egui::Button::new("")
                                            .min_size(Vec2::new(16.0, 10.0))
                                            .fill(led_col),
                                    )
                                    .on_hover_text("Slå på/av Hall Reverb")
                                    .clicked()
                                {
                                    self.params.reverb.enabled = !self.params.reverb.enabled;
                                }
                                ui.label(RichText::new("REVERB").strong().size(10.5).color(Color32::WHITE));
                            });
                        });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        rotary_knob(
                            ui,
                            &mut self.params.reverb.size,
                            0.0..=1.0,
                            0.55,
                            "SIZE",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                        ui.add_space(16.0);
                        rotary_knob(
                            ui,
                            &mut self.params.reverb.mix,
                            0.0..=1.0,
                            0.30,
                            "MIX",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                    });

                    ui.add_space(8.0);

                    // --- MOD FX SECTION (Chorus / Phaser / Bitcrush) ---
                    Frame::none()
                        .fill(HEADER_BLUE)
                        .rounding(Rounding::same(2.0))
                        .inner_margin(Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let led_col = if self.params.mod_fx.enabled {
                                    Color32::from_rgb(245, 55, 45)
                                } else {
                                    Color32::from_rgb(70, 30, 30)
                                };
                                if ui
                                    .add(
                                        egui::Button::new("")
                                            .min_size(Vec2::new(16.0, 10.0))
                                            .fill(led_col),
                                    )
                                    .on_hover_text("Slå på/av Chorus / Phaser / Bitcrusher")
                                    .clicked()
                                {
                                    self.params.mod_fx.enabled = !self.params.mod_fx.enabled;
                                }
                                ui.label(RichText::new("MOD FX").strong().size(10.5).color(Color32::WHITE));
                            });
                        });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.selectable_value(&mut self.params.mod_fx.mode, ModFxMode::Chorus, "CHOR");
                        ui.selectable_value(&mut self.params.mod_fx.mode, ModFxMode::Phaser, "PHAS");
                        ui.selectable_value(&mut self.params.mod_fx.mode, ModFxMode::Bitcrush, "CRUSH");
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        rotary_knob(
                            ui,
                            &mut self.params.mod_fx.depth,
                            0.0..=1.0,
                            0.50,
                            "DEPTH",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                        ui.add_space(16.0);
                        rotary_knob(
                            ui,
                            &mut self.params.mod_fx.rate,
                            0.0..=1.0,
                            0.35,
                            "RATE",
                            KNOB_DARK,
                            Color32::WHITE,
                            30.0,
                        );
                    });

                    ui.add_space(8.0);

                    // --- VST2 PLUGIN SLOT ---
                    let vst_on = self.vst.enabled.load(Ordering::Relaxed);
                    Frame::none()
                        .fill(HEADER_BLUE)
                        .rounding(Rounding::same(2.0))
                        .inner_margin(Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let led_col = if vst_on && vst_summary.is_some() {
                                    Color32::from_rgb(245, 55, 45)
                                } else {
                                    Color32::from_rgb(70, 30, 30)
                                };
                                if ui
                                    .add(
                                        egui::Button::new("")
                                            .min_size(Vec2::new(16.0, 10.0))
                                            .fill(led_col),
                                    )
                                    .on_hover_text("Slå på/av VST2-plugin (Bypass)")
                                    .clicked()
                                {
                                    self.vst.enabled.store(!vst_on, Ordering::Relaxed);
                                }
                                ui.label(RichText::new("VST2 SLOT").strong().size(10.5).color(Color32::WHITE));
                            });
                        });
                    ui.add_space(4.0);
                    if let Some(info) = &vst_summary {
                        let kind = if info.is_synth { "SYNTH" } else { "FX" };
                        ui.label(
                            RichText::new(format!("{} [{}]", info.name, kind))
                                .strong()
                                .size(10.5)
                                .color(Color32::from_rgb(240, 215, 110)),
                        );
                        if !info.vendor.is_empty() {
                            ui.label(
                                RichText::new(&info.vendor)
                                    .size(9.0)
                                    .color(Color32::from_rgb(175, 185, 198)),
                            );
                        }
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let mut mix = self.vst.mix();
                            if rotary_knob(
                                ui,
                                &mut mix,
                                0.0..=1.0,
                                1.0,
                                "MIX",
                                KNOB_DARK,
                                Color32::WHITE,
                                28.0,
                            )
                            .changed()
                            {
                                self.vst.set_mix(mix);
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    if info.has_editor {
                                        let lbl = if info.editor_open { "Stäng GUI" } else { "GUI" };
                                        if ui.small_button(lbl).clicked() {
                                            if info.editor_open {
                                                self.vst.close_editor();
                                            } else if let Err(err) = self.vst.open_editor() {
                                                self.status_text = Some((err, true));
                                            }
                                        }
                                    }
                                    if info.num_params > 0 && ui.small_button("Params").clicked() {
                                        self.show_vst_params = !self.show_vst_params;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if ui.small_button("Byt .dll").clicked() {
                                        self.handle_load_vst();
                                    }
                                    if ui.small_button("X").on_hover_text("Ta bort plugin").clicked() {
                                        self.show_vst_params = false;
                                        self.vst.unload();
                                        self.status_text =
                                            Some(("VST2-plugin borttagen".to_string(), false));
                                    }
                                });
                            });
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Ladda VST2 (.dll)")
                                            .strong()
                                            .size(10.5)
                                            .color(Color32::WHITE),
                                    )
                                    .min_size(Vec2::new(146.0, 24.0))
                                    .fill(Color32::from_rgb(56, 68, 84)),
                                )
                                .on_hover_text("Ladda en 64-bitars VST2 effekt- eller synt-DLL")
                                .clicked()
                            {
                                self.handle_load_vst();
                            }
                        });
                    }
                });
            });

        // Optional floating VST2 Parameter Editor Window
        if self.show_vst_params {
            if let Some(info) = &vst_summary {
                let mut open = self.show_vst_params;
                egui::Window::new(format!("VST2 Parametrar - {}", info.name))
                    .open(&mut open)
                    .default_width(340.0)
                    .default_height(420.0)
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            let params = self.vst.get_params();
                            for p in params {
                                let mut v = p.value;
                                ui.horizontal(|ui| {
                                    ui.set_min_width(310.0);
                                    if ui
                                        .add(egui::Slider::new(&mut v, 0.0..=1.0).text(&p.name))
                                        .changed()
                                    {
                                        self.vst.set_param(p.index, v);
                                    }
                                    if !p.text.trim().is_empty() {
                                        ui.label(
                                            RichText::new(p.text.trim())
                                                .size(10.0)
                                                .color(Color32::LIGHT_GRAY),
                                        );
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

        // === MAIN RACK: 4 STACKED HARDWARE UNITS (each = [PATTERN] [FACEPLATE] [MIX]) ===
        egui::CentralPanel::default()
            .frame(Frame::none().fill(Color32::from_rgb(24, 26, 30)).inner_margin(Margin::same(4.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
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

                    if self.view_mode == ViewMode::Tracker {
                        self.draw_tracker_view(ui, unit_pats, current_step);
                        return;
                    }

                    // Compute exact shared faceplate width so all 4 units & MIX strips align pixel-perfectly!
                    let total_w = ui.available_width();
                    let faceplate_w = (total_w - PAT_COL_W - MIX_COL_W - 44.0).max(560.0);

                    // 1. TB-303 #1
                    ui.push_id("unit_tb303_1", |ui| {
                        if let Some(p) = draw_tb303_rack_unit(
                            ui,
                            "TB-303 #1",
                            faceplate_w,
                            unit_pats[0],
                            &mut self.params.tb303_1,
                            &mut self.params.seq.patterns[unit_pats[0]].tb303_1,
                            &mut self.tb303_clipboard,
                            &mut self.status_text,
                            current_step,
                            self.params.seq.playing,
                        ) {
                            pending_unit_switch = Some((0, p));
                        }
                    });
                    ui.add_space(4.0);

                    // 2. TB-303 #2
                    ui.push_id("unit_tb303_2", |ui| {
                        if let Some(p) = draw_tb303_rack_unit(
                            ui,
                            "TB-303 #2",
                            faceplate_w,
                            unit_pats[1],
                            &mut self.params.tb303_2,
                            &mut self.params.seq.patterns[unit_pats[1]].tb303_2,
                            &mut self.tb303_clipboard,
                            &mut self.status_text,
                            current_step,
                            self.params.seq.playing,
                        ) {
                            pending_unit_switch = Some((1, p));
                        }
                    });
                    ui.add_space(4.0);

                    // 3. Drum Unit #1 (Default TR-808, switchable to 808/909/606/707/CR-78)
                    ui.push_id("unit_drum_1", |ui| {
                        if let Some(p) = draw_drum_rack_unit(
                            ui,
                            "drum_slot_1",
                            faceplate_w,
                            unit_pats[2],
                            &mut self.params.tr808,
                            &mut self.params.seq.patterns[unit_pats[2]].tr808,
                            &mut self.selected_808_voice,
                            &mut self.drum_clipboard,
                            &mut self.status_text,
                            current_step,
                            self.params.seq.playing,
                        ) {
                            pending_unit_switch = Some((2, p));
                        }
                    });
                    ui.add_space(4.0);

                    // 4. Drum Unit #2 (Default TR-909, switchable to 808/909/606/707/CR-78)
                    ui.push_id("unit_drum_2", |ui| {
                        if let Some(p) = draw_drum_rack_unit(
                            ui,
                            "drum_slot_2",
                            faceplate_w,
                            unit_pats[3],
                            &mut self.params.tr909,
                            &mut self.params.seq.patterns[unit_pats[3]].tr909,
                            &mut self.selected_909_voice,
                            &mut self.drum_clipboard,
                            &mut self.status_text,
                            current_step,
                            self.params.seq.playing,
                        ) {
                            pending_unit_switch = Some((3, p));
                        }
                    });
                });
            });

        if let Some(target_pat) = pending_all_switch {
            self.switch_all_patterns(target_pat);
        } else if let Some((unit, target_pat)) = pending_unit_switch {
            self.switch_unit_pattern(unit, target_pat);
        }

        // Keep each unit's active pattern controls synced when not playing back recorded song automation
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

fn section_header(ui: &mut Ui, title: &str, bg: Color32, with_red_led: bool) {
    Frame::none()
        .fill(bg)
        .rounding(Rounding::same(2.0))
        .inner_margin(Margin::symmetric(6.0, 2.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                if with_red_led {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(14.0, 8.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, Color32::from_rgb(245, 55, 45));
                }
                ui.label(RichText::new(title).strong().size(10.5).color(Color32::WHITE));
            });
        });
}

fn draw_led_vu(ui: &mut Ui, level: f32, height: f32) {
    let segs = 12;
    let w = 10.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 1.5, Color32::from_rgb(18, 20, 24));
    let seg_h = (height - 4.0) / segs as f32;
    let lit_count = (level.clamp(0.0, 1.0) * segs as f32).round() as usize;
    for i in 0..segs {
        let from_bottom = segs - 1 - i;
        let lit = from_bottom < lit_count;
        let col = if from_bottom >= segs - 2 {
            if lit { Color32::from_rgb(245, 45, 40) } else { Color32::from_rgb(55, 22, 22) }
        } else if from_bottom >= segs - 5 {
            if lit { Color32::from_rgb(245, 200, 40) } else { Color32::from_rgb(55, 48, 22) }
        } else if lit {
            Color32::from_rgb(55, 225, 85)
        } else {
            Color32::from_rgb(22, 50, 28)
        };
        let r = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 2.0, rect.top() + 2.0 + i as f32 * seg_h),
            Vec2::new(w - 4.0, (seg_h - 1.5).max(2.0)),
        );
        painter.rect_filled(r, 1.0, col);
    }
}

/// Classic ReBirth left-side red PATTERN selector block on every hardware unit
fn draw_unit_pattern_strip(ui: &mut Ui, active_pat: usize) -> Option<usize> {
    let mut clicked = None;
    Frame::none()
        .fill(STEEL_PAT)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 50, 58)))
        .inner_margin(Margin::same(5.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(PAT_COL_W - 10.0);
                section_header(ui, "PATTERN", HEADER_RED, false);
                ui.add_space(5.0);

                // Row A: A1..A4
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for i in 0..4 {
                        let sel = active_pat == i;
                        let fill = if sel {
                            HEADER_RED
                        } else {
                            Color32::from_rgb(155, 162, 172)
                        };
                        let txt = if sel { Color32::WHITE } else { INK_DARK };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(PATTERN_NAMES[i]).strong().size(9.5).color(txt),
                                )
                                .min_size(Vec2::new(22.0, 22.0))
                                .fill(fill),
                            )
                            .clicked()
                        {
                            clicked = Some(i);
                        }
                    }
                });

                ui.add_space(2.0);

                // Row B: B1..B4
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for i in 4..8 {
                        let sel = active_pat == i;
                        let fill = if sel {
                            HEADER_RED
                        } else {
                            Color32::from_rgb(155, 162, 172)
                        };
                        let txt = if sel { Color32::WHITE } else { INK_DARK };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(PATTERN_NAMES[i]).strong().size(9.5).color(txt),
                                )
                                .min_size(Vec2::new(22.0, 22.0))
                                .fill(fill),
                            )
                            .clicked()
                        {
                            clicked = Some(i);
                        }
                    }
                });

                ui.add_space(4.0);

                // Bank A / B indicator
                ui.horizontal(|ui| {
                    let is_a = active_pat < 4;
                    let a_col = if is_a { HEADER_RED } else { Color32::from_rgb(100, 108, 118) };
                    let b_col = if !is_a { HEADER_RED } else { Color32::from_rgb(100, 108, 118) };
                    if ui
                        .add(
                            egui::Button::new(RichText::new("A").strong().size(10.0).color(Color32::WHITE))
                                .min_size(Vec2::new(43.0, 18.0))
                                .fill(a_col),
                        )
                        .clicked()
                    {
                        clicked = Some(active_pat % 4);
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("B").strong().size(10.0).color(Color32::WHITE))
                                .min_size(Vec2::new(43.0, 18.0))
                                .fill(b_col),
                        )
                        .clicked()
                    {
                        clicked = Some(4 + (active_pat % 4));
                    }
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("STEPS").size(8.5).color(Color32::from_rgb(205, 212, 222)));
                    led_display(ui, "16", 34.0, 18.0);
                });
            });
        });
    clicked
}

/// Right-hand MIX strip attached to every hardware unit
fn draw_unit_mix_strip(
    ui: &mut Ui,
    volume: &mut f32,
    mute: &mut bool,
    solo: &mut bool,
    dist_send: &mut bool,
    pcf_send: &mut bool,
    delay_send: &mut bool,
) {
    Frame::none()
        .fill(STEEL_MIX)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 50, 58)))
        .inner_margin(Margin::same(5.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(MIX_COL_W - 10.0);
                section_header(ui, "MIX", HEADER_GREEN, false);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    vertical_fader(ui, volume, 0.0..=1.2, 0.8, "VOL", 104.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let m_col = if *mute {
                                HEADER_RED
                            } else {
                                Color32::from_rgb(52, 58, 66)
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("M").size(10.0).color(Color32::WHITE),
                                    )
                                    .min_size(Vec2::new(28.0, 20.0))
                                    .fill(m_col),
                                )
                                .clicked()
                            {
                                *mute = !*mute;
                            }
                            let s_col = if *solo {
                                Color32::from_rgb(225, 185, 40)
                            } else {
                                Color32::from_rgb(52, 58, 66)
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("S").size(10.0).color(if *solo {
                                            INK_DARK
                                        } else {
                                            Color32::WHITE
                                        }),
                                    )
                                    .min_size(Vec2::new(28.0, 20.0))
                                    .fill(s_col),
                                )
                                .clicked()
                            {
                                *solo = !*solo;
                            }
                        });
                        ui.add_space(4.0);
                        for (label, flag) in
                            [("DIST", dist_send), ("PCF", pcf_send), ("DELAY", delay_send)]
                        {
                            let col = if *flag {
                                Color32::from_rgb(225, 232, 240)
                            } else {
                                Color32::from_rgb(62, 68, 78)
                            };
                            let txt = if *flag {
                                INK_DARK
                            } else {
                                Color32::from_rgb(205, 212, 220)
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(label).strong().size(9.5).color(txt),
                                    )
                                    .min_size(Vec2::new(58.0, 21.0))
                                    .fill(col),
                                )
                                .clicked()
                            {
                                *flag = !*flag;
                            }
                        }
                    });
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn draw_tb303_rack_unit(
    ui: &mut Ui,
    slot_id: &str,
    faceplate_w: f32,
    active_pat: usize,
    params: &mut Tb303Params,
    steps: &mut [Tb303Step; NUM_STEPS],
    clipboard: &mut Option<[Tb303Step; NUM_STEPS]>,
    status_text: &mut Option<(String, bool)>,
    current_step: usize,
    playing: bool,
) -> Option<usize> {
    let mut clicked_pat = None;
    let step_w = ((faceplate_w - 15.0 * 3.0 - 4.0) / 16.0).clamp(36.0, 76.0);

    // Authentic hardware faceplate theme per synth model
    let (bg_col, border_col, ink_col, sub_ink, knob_cap) = match params.model {
        SynthModel::Tb303 => (
            SILVER_303,
            Color32::from_rgb(70, 74, 82),
            INK_DARK,
            Color32::from_rgb(60, 64, 70),
            KNOB_DARK,
        ),
        SynthModel::Sh101 => (
            Color32::from_rgb(174, 184, 198),
            Color32::from_rgb(56, 76, 104),
            INK_DARK,
            Color32::from_rgb(45, 58, 76),
            Color32::from_rgb(38, 46, 58),
        ),
        SynthModel::Minimoog => (
            Color32::from_rgb(48, 38, 32),
            Color32::from_rgb(122, 86, 56),
            INK_CREAM,
            Color32::from_rgb(200, 175, 145),
            Color32::from_rgb(26, 26, 30),
        ),
        SynthModel::Juno106 => (
            Color32::from_rgb(50, 58, 72),
            Color32::from_rgb(66, 118, 178),
            Color32::from_rgb(235, 240, 248),
            Color32::from_rgb(165, 190, 220),
            Color32::from_rgb(34, 40, 50),
        ),
        SynthModel::FmDx => (
            Color32::from_rgb(38, 46, 48),
            Color32::from_rgb(56, 152, 138),
            Color32::from_rgb(210, 242, 232),
            Color32::from_rgb(130, 195, 180),
            Color32::from_rgb(30, 42, 44),
        ),
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        clicked_pat = draw_unit_pattern_strip(ui, active_pat);

        Frame::none()
            .fill(bg_col)
            .stroke(Stroke::new(1.5_f32, border_col))
            .inner_margin(Margin::symmetric(8.0, 6.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(faceplate_w);

                    // Top Row: Model Selector Dropdown, Waveform, 6 knobs evenly spaced, Copy/Paste
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            egui::ComboBox::from_id_salt(format!("{slot_id}_model"))
                                .selected_text(RichText::new(params.model.name()).strong().size(11.0))
                                .width(88.0)
                                .show_ui(ui, |ui| {
                                    for m in SynthModel::ALL {
                                        ui.selectable_value(&mut params.model, m, m.name());
                                    }
                                });
                            ui.label(RichText::new("WAVEFORM").size(8.5).color(sub_ink));
                            ui.horizontal(|ui| {
                                let saw_on = params.waveform == Waveform::Saw;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("SAW").size(9.5).color(Color32::WHITE),
                                        )
                                        .fill(if saw_on {
                                            HEADER_RED
                                        } else {
                                            Color32::from_rgb(75, 80, 88)
                                        }),
                                    )
                                    .clicked()
                                {
                                    params.waveform = Waveform::Saw;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("SQR").size(9.5).color(Color32::WHITE),
                                        )
                                        .fill(if !saw_on {
                                            HEADER_RED
                                        } else {
                                            Color32::from_rgb(75, 80, 88)
                                        }),
                                    )
                                    .clicked()
                                {
                                    params.waveform = Waveform::Square;
                                }
                            });
                        });

                        let knob_gap = ((faceplate_w - 510.0) / 7.0).clamp(6.0, 36.0);
                        ui.add_space(knob_gap);
                        rotary_knob(ui, &mut params.tuning, -12.0..=12.0, 0.0, "TUNE", knob_cap, ink_col, 30.0);
                        ui.add_space(knob_gap);
                        rotary_knob(ui, &mut params.cutoff, 0.0..=1.0, 0.38, "CUTOFF", knob_cap, ink_col, 30.0);
                        ui.add_space(knob_gap);
                        rotary_knob(ui, &mut params.resonance, 0.0..=1.0, 0.65, "RESO", knob_cap, ink_col, 30.0);
                        ui.add_space(knob_gap);
                        rotary_knob(ui, &mut params.env_mod, 0.0..=1.0, 0.62, "ENV.MOD", knob_cap, ink_col, 30.0);
                        ui.add_space(knob_gap);
                        rotary_knob(ui, &mut params.decay, 0.0..=1.0, 0.45, "DECAY", knob_cap, ink_col, 30.0);
                        ui.add_space(knob_gap);
                        rotary_knob(ui, &mut params.accent, 0.0..=1.0, 0.70, "ACCENT", knob_cap, ink_col, 30.0);

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            if ui
                                .add_enabled(clipboard.is_some(), egui::Button::new("Paste").small())
                                .clicked()
                            {
                                if let Some(c) = clipboard {
                                    *steps = *c;
                                    *status_text = Some((format!("Klistrade in i {}", params.model.name()), false));
                                }
                            }
                            if ui.small_button("Copy").clicked() {
                                *clipboard = Some(*steps);
                                *status_text = Some((format!("Kopierade {}", params.model.name()), false));
                            }
                        });
                    });

                    ui.add_space(5.0);

                    // Bottom Row: 16-step TB-303 sequencer stretched cleanly across full faceplate width
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let half_w = (step_w - 1.0) * 0.5;
                        for i in 0..NUM_STEPS {
                            let is_now = playing && i == current_step;
                            let step = &mut steps[i];
                            ui.push_id(i, |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;

                                    let (led_r, _) = ui.allocate_exact_size(
                                        Vec2::new(step_w, 6.0),
                                        egui::Sense::hover(),
                                    );
                                    let led_col = if is_now {
                                        Color32::from_rgb(255, 235, 70)
                                    } else if step.gate {
                                        Color32::from_rgb(245, 42, 32)
                                    } else {
                                        Color32::from_rgb(90, 50, 48)
                                    };
                                    ui.painter().circle_filled(led_r.center(), 2.8, led_col);

                                    let gate_col = if is_now {
                                        Color32::from_rgb(255, 65, 45)
                                    } else if step.gate {
                                        Color32::from_rgb(242, 244, 248)
                                    } else {
                                        Color32::from_rgb(142, 148, 156)
                                    };
                                    let gate_txt = if is_now { Color32::WHITE } else { INK_DARK };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!("{:02}", i + 1))
                                                    .size(10.0)
                                                    .color(gate_txt),
                                            )
                                            .min_size(Vec2::new(step_w, 17.0))
                                            .fill(gate_col),
                                        )
                                        .on_hover_text("Klicka för att slå på/av steg (Gate)")
                                        .clicked()
                                    {
                                        step.gate = !step.gate;
                                    }

                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 1.0;
                                        let note_resp = ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(NOTE_NAMES[step.note as usize])
                                                        .size(9.5)
                                                        .color(Color32::WHITE),
                                                )
                                                .min_size(Vec2::new(half_w + 2.0, 16.0))
                                                .fill(Color32::from_rgb(48, 52, 58)),
                                            )
                                            .on_hover_text("Vänsterklick: +1 halvton | Högerklick: -1 halvton");
                                        if note_resp.clicked() {
                                            step.note = (step.note + 1) % 12;
                                        }
                                        if note_resp.secondary_clicked() {
                                            step.note = (step.note + 11) % 12;
                                        }
                                        let oct_str = match step.octave {
                                            -1 => "-",
                                            1 => "+",
                                            _ => "0",
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(oct_str).size(9.5).color(INK_DARK),
                                                )
                                                .min_size(Vec2::new(half_w - 2.0, 16.0))
                                                .fill(Color32::from_rgb(175, 180, 188)),
                                            )
                                            .on_hover_text("Oktav (-1 / 0 / +1)")
                                            .clicked()
                                        {
                                            step.octave = match step.octave {
                                                -1 => 0,
                                                0 => 1,
                                                _ => -1,
                                            };
                                        }
                                    });

                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 1.0;
                                        let acc_col = if step.accent {
                                            Color32::from_rgb(235, 130, 30)
                                        } else {
                                            Color32::from_rgb(112, 118, 126)
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("A").size(9.0).color(Color32::WHITE),
                                                )
                                                .min_size(Vec2::new(half_w, 14.0))
                                                .fill(acc_col),
                                            )
                                            .on_hover_text("Accent")
                                            .clicked()
                                        {
                                            step.accent = !step.accent;
                                        }
                                        let sld_col = if step.slide {
                                            Color32::from_rgb(48, 135, 210)
                                        } else {
                                            Color32::from_rgb(112, 118, 126)
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("S").size(9.0).color(Color32::WHITE),
                                                )
                                                .min_size(Vec2::new(half_w, 14.0))
                                                .fill(sld_col),
                                            )
                                            .on_hover_text("Slide (portamento)")
                                            .clicked()
                                        {
                                            step.slide = !step.slide;
                                        }
                                    });
                                });
                            });
                        }
                    });
                });
            });

        draw_unit_mix_strip(
            ui,
            &mut params.volume,
            &mut params.mute,
            &mut params.solo,
            &mut params.dist_send,
            &mut params.pcf_send,
            &mut params.delay_send,
        );
    });

    clicked_pat
}

#[allow(clippy::too_many_arguments)]
fn draw_drum_rack_unit(
    ui: &mut Ui,
    slot_id: &str,
    faceplate_w: f32,
    active_pat: usize,
    params: &mut DrumParams,
    pattern: &mut DrumPattern,
    selected_voice: &mut usize,
    clipboard: &mut Option<DrumPattern>,
    status_text: &mut Option<(String, bool)>,
    current_step: usize,
    playing: bool,
) -> Option<usize> {
    let mut clicked_pat = None;
    let step_w = ((faceplate_w - 15.0 * 3.0 - 4.0) / 16.0).clamp(36.0, 76.0);

    // Authentic hardware theme per selected drum model
    let (bg_col, border_col, ink_col, knob_cap, is_808_colors) = match params.model {
        DrumModel::Tr808 => (
            CHARCOAL_808,
            Color32::from_rgb(78, 70, 62),
            INK_CREAM,
            KNOB_RED_808,
            true,
        ),
        DrumModel::Tr909 => (
            GREY_909,
            Color32::from_rgb(90, 88, 82),
            INK_DARK,
            KNOB_DARK,
            false,
        ),
        DrumModel::Tr606 => (
            Color32::from_rgb(84, 88, 96),
            Color32::from_rgb(160, 166, 176),
            Color32::from_rgb(235, 238, 244),
            Color32::from_rgb(220, 110, 35),
            false,
        ),
        DrumModel::Tr707 => (
            Color32::from_rgb(208, 214, 222),
            Color32::from_rgb(66, 98, 138),
            INK_DARK,
            Color32::from_rgb(40, 64, 96),
            false,
        ),
        DrumModel::Cr78 => (
            Color32::from_rgb(72, 54, 42),
            Color32::from_rgb(155, 118, 82),
            INK_CREAM,
            Color32::from_rgb(175, 138, 88),
            false,
        ),
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        clicked_pat = draw_unit_pattern_strip(ui, active_pat);

        Frame::none()
            .fill(bg_col)
            .stroke(Stroke::new(1.5_f32, border_col))
            .inner_margin(Margin::symmetric(8.0, 6.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(faceplate_w);

                    // Top Row: Drum Model Selector Dropdown + 8 level knobs + Copy/Paste
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            egui::ComboBox::from_id_salt(format!("{slot_id}_model"))
                                .selected_text(RichText::new(params.model.name()).strong().size(11.0))
                                .width(84.0)
                                .show_ui(ui, |ui| {
                                    for m in DrumModel::ALL {
                                        ui.selectable_value(&mut params.model, m, m.name());
                                    }
                                });
                            ui.label(
                                RichText::new("RHYTHM\nCOMPOSER")
                                    .size(8.0)
                                    .color(ink_col),
                            );
                        });
                        let knob_gap = ((faceplate_w - 520.0) / 9.0).clamp(4.0, 26.0);
                        for v in 0..NUM_DRUM_VOICES {
                            ui.add_space(knob_gap);
                            rotary_knob(
                                ui,
                                &mut params.voice_levels[v],
                                0.0..=1.2,
                                0.8,
                                DRUM_NAMES[v],
                                knob_cap,
                                ink_col,
                                26.0,
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            if ui
                                .add_enabled(clipboard.is_some(), egui::Button::new("Paste").small())
                                .clicked()
                            {
                                if let Some(c) = clipboard {
                                    *pattern = c.clone();
                                    *status_text = Some((
                                        format!("Klistrade in i {}", params.model.name()),
                                        false,
                                    ));
                                }
                            }
                            if ui.small_button("Copy").clicked() {
                                *clipboard = Some(pattern.clone());
                                *status_text =
                                    Some((format!("Kopierade {}", params.model.name()), false));
                            }
                        });
                    });

                    ui.add_space(4.0);

                    // Voice selector row
                    let voice_w = ((faceplate_w - 8.0 * 4.0) / 9.0).clamp(48.0, 96.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for v in 0..NUM_DRUM_VOICES {
                            let is_sel = *selected_voice == v;
                            let has_hits = pattern.steps[v].iter().any(|&b| b);
                            let (bg, txt) = if is_808_colors {
                                let b = if is_sel {
                                    Color32::from_rgb(245, 195, 55)
                                } else if has_hits {
                                    Color32::from_rgb(225, 218, 196)
                                } else {
                                    Color32::from_rgb(150, 145, 134)
                                };
                                (b, INK_DARK)
                            } else {
                                let b = if is_sel {
                                    Color32::from_rgb(215, 92, 35)
                                } else if has_hits {
                                    Color32::from_rgb(76, 80, 88)
                                } else {
                                    Color32::from_rgb(116, 120, 126)
                                };
                                (b, Color32::WHITE)
                            };
                            let label = if has_hits {
                                format!("* {}", DRUM_NAMES[v])
                            } else {
                                DRUM_NAMES[v].to_string()
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(label).strong().size(10.0).color(txt),
                                    )
                                    .min_size(Vec2::new(voice_w, 18.0))
                                    .fill(bg),
                                )
                                .clicked()
                            {
                                *selected_voice = v;
                            }
                        }
                        let acc_sel = *selected_voice == NUM_DRUM_VOICES;
                        let acc_hits = pattern.accent.iter().any(|&b| b);
                        let (acc_bg, acc_txt) = if is_808_colors {
                            (
                                if acc_sel {
                                    Color32::from_rgb(245, 195, 55)
                                } else {
                                    Color32::from_rgb(175, 170, 158)
                                },
                                INK_DARK,
                            )
                        } else {
                            (
                                if acc_sel {
                                    Color32::from_rgb(215, 92, 35)
                                } else {
                                    Color32::from_rgb(96, 98, 104)
                                },
                                Color32::WHITE,
                            )
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if acc_hits { "* ACC" } else { "ACC" })
                                        .strong()
                                        .size(10.0)
                                        .color(acc_txt),
                                )
                                .min_size(Vec2::new(voice_w, 18.0))
                                .fill(acc_bg),
                            )
                            .clicked()
                        {
                            *selected_voice = NUM_DRUM_VOICES;
                        }
                    });

                    ui.add_space(4.0);

                    // 16-step trigger buttons
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for s in 0..NUM_STEPS {
                            let active = if *selected_voice < NUM_DRUM_VOICES {
                                pattern.steps[*selected_voice][s]
                            } else {
                                pattern.accent[s]
                            };
                            let is_now = playing && s == current_step;

                            ui.push_id(s, |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    let (led_r, _) = ui.allocate_exact_size(
                                        Vec2::new(step_w, 7.0),
                                        egui::Sense::hover(),
                                    );
                                    let led_col = if is_now {
                                        Color32::from_rgb(255, 240, 80)
                                    } else if active {
                                        Color32::from_rgb(255, 42, 32)
                                    } else {
                                        Color32::from_rgb(70, 32, 30)
                                    };
                                    ui.painter().circle_filled(led_r.center(), 3.0, led_col);

                                    let btn_col = if is_808_colors {
                                        let base = match s / 4 {
                                            0 => Color32::from_rgb(228, 68, 36),
                                            1 => Color32::from_rgb(238, 138, 36),
                                            2 => Color32::from_rgb(240, 208, 56),
                                            _ => Color32::from_rgb(236, 232, 220),
                                        };
                                        if active {
                                            base
                                        } else {
                                            Color32::from_rgb(
                                                base.r() / 2 + 25,
                                                base.g() / 2 + 25,
                                                base.b() / 2 + 25,
                                            )
                                        }
                                    } else if active {
                                        Color32::from_rgb(240, 238, 230)
                                    } else if s % 4 == 0 {
                                        Color32::from_rgb(162, 158, 150)
                                    } else {
                                        Color32::from_rgb(142, 138, 130)
                                    };

                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!("{:02}", s + 1))
                                                    .size(9.5)
                                                    .color(INK_DARK),
                                            )
                                            .min_size(Vec2::new(step_w, 26.0))
                                            .fill(btn_col),
                                        )
                                        .clicked()
                                    {
                                        if *selected_voice < NUM_DRUM_VOICES {
                                            pattern.steps[*selected_voice][s] = !active;
                                        } else {
                                            pattern.accent[s] = !active;
                                        }
                                    }
                                });
                            });
                        }
                    });
                });
            });

        draw_unit_mix_strip(
            ui,
            &mut params.volume,
            &mut params.mute,
            &mut params.solo,
            &mut params.dist_send,
            &mut params.pcf_send,
            &mut params.delay_send,
        );
    });

    clicked_pat
}
