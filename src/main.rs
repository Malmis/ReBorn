mod audio;
mod dsp;
mod gui;
mod knob;
mod midi;
mod rbs;
mod sequencer;
mod wav_export;

use audio::{start_audio_stream, SharedAudio};
use gui::RebornApp;

fn main() -> eframe::Result<()> {
    let shared = SharedAudio::new();
    let (_stream, audio_error) = match start_audio_stream(shared.clone()) {
        Ok(s) => (Some(s), None),
        Err(e) => (None, Some(e)),
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1160.0, 880.0])
            .with_title("ReBorn RB-338"),
        ..Default::default()
    };

    eframe::run_native(
        "Reborn RB-338",
        options,
        Box::new(move |_cc| Ok(Box::new(RebornApp::new(shared, audio_error)))),
    )
}
