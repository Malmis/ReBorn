use crate::audio::{MidiEvent, SharedAudio};
use midir::{Ignore, MidiInput, MidiInputConnection};
use std::sync::Arc;

pub struct MidiManager {
    pub available_ports: Vec<String>,
    pub connected_port: Option<String>,
    connection: Option<MidiInputConnection<()>>,
}

impl MidiManager {
    pub fn new() -> Self {
        let mut mgr = Self {
            available_ports: Vec::new(),
            connected_port: None,
            connection: None,
        };
        mgr.refresh_ports();
        mgr
    }

    pub fn refresh_ports(&mut self) {
        self.available_ports.clear();
        if let Ok(midi_in) = MidiInput::new("ReBorn RB-338 Scanner") {
            for port in midi_in.ports() {
                if let Ok(name) = midi_in.port_name(&port) {
                    self.available_ports.push(name);
                }
            }
        }
    }

    pub fn disconnect(&mut self) {
        self.connection = None;
        self.connected_port = None;
    }

    pub fn connect(&mut self, port_index: usize, shared: Arc<SharedAudio>) -> Result<String, String> {
        self.disconnect();

        let mut midi_in = MidiInput::new("ReBorn RB-338 Input")
            .map_err(|e| format!("Kunde inte initiera MIDI: {e}"))?;
        midi_in.ignore(Ignore::None);

        let ports = midi_in.ports();
        let port = ports
            .get(port_index)
            .ok_or_else(|| "Vald MIDI-port hittades inte".to_string())?;
        let port_name = midi_in
            .port_name(port)
            .unwrap_or_else(|_| format!("MIDI Port {port_index}"));

        let conn = midi_in
            .connect(
                port,
                "reborn-midi-in",
                move |_stamp, message, _| {
                    if message.len() < 2 {
                        return;
                    }
                    let status = message[0] & 0xF0;
                    let channel = message[0] & 0x0F;
                    let d1 = message[1] & 0x7F;
                    let d2 = if message.len() >= 3 {
                        message[2] & 0x7F
                    } else {
                        0
                    };

                    match status {
                        // Note On
                        0x90 => {
                            shared.midi_led.store(true, std::sync::atomic::Ordering::Relaxed);
                            if let Ok(mut q) = shared.midi_notes.try_lock() {
                                if d2 > 0 {
                                    q.push(MidiEvent::NoteOn {
                                        channel,
                                        note: d1,
                                        velocity: d2,
                                    });
                                } else {
                                    q.push(MidiEvent::NoteOff { channel });
                                }
                            }
                            if d2 > 0 {
                                if let Ok(mut tq) = shared.midi_tracker_notes.try_lock() {
                                    tq.push((channel, d1));
                                }
                            }
                        }
                        // Note Off
                        0x80 => {
                            if let Ok(mut q) = shared.midi_notes.try_lock() {
                                q.push(MidiEvent::NoteOff { channel });
                            }
                        }
                        // Control Change (CC)
                        0xB0 => {
                            shared.midi_led.store(true, std::sync::atomic::Ordering::Relaxed);
                            if let Ok(mut ccs) = shared.midi_ccs.try_lock() {
                                ccs.push((d1, d2));
                            }
                        }
                        _ => {}
                    }
                },
                (),
            )
            .map_err(|e| format!("Kunde inte ansluta till MIDI-port: {e}"))?;

        self.connection = Some(conn);
        self.connected_port = Some(port_name.clone());
        Ok(format!("MIDI ansluten: {port_name}"))
    }
}
