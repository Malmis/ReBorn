mod audio;
mod dsp;
mod flp;
mod gui;
mod knob;
mod midi;
mod midi_file;
mod rbs;
mod rns;
mod sequencer;
mod sid_player;
mod tracker;
mod visualizer;
mod vst_host;
mod wav_export;
mod xrns;

use audio::{start_audio_stream, SharedAudio};
use gui::RebornApp;
use tracker::SharedTracker;
use vst_host::SharedVst;

fn main() -> eframe::Result<()> {
    let shared = SharedAudio::new();
    let shared_tracker = SharedTracker::new();
    let shared_vst = SharedVst::new();
    let (_stream, audio_error) = match start_audio_stream(
        shared.clone(),
        shared_tracker.clone(),
        shared_vst.clone(),
    ) {
        Ok(s) => (Some(s), None),
        Err(e) => (None, Some(e)),
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1340.0, 840.0])
            .with_title("ReBorn-338"),
        ..Default::default()
    };

    eframe::run_native(
        "ReBorn RB-338",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(RebornApp::new(
                shared,
                shared_tracker,
                shared_vst,
                audio_error,
            )))
        }),
    )
}
