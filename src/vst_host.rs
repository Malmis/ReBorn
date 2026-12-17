use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use vst::api::{Events, MidiEvent as VstMidiEvent, Supported};
use vst::buffer::AudioBuffer;
use vst::editor::Editor;
use vst::host::{Host, PluginInstance, PluginLoader};
use vst::plugin::{Category, Plugin};

struct RebornVstHost;

impl Host for RebornVstHost {
    fn automate(&self, _index: i32, _value: f32) {}

    fn get_plugin_id(&self) -> i32 {
        0x5242_3338 // 'RB38'
    }
}

pub struct VstParamInfo {
    pub index: i32,
    pub name: String,
    pub value: f32,
    pub text: String,
}

pub struct VstInfoSummary {
    pub name: String,
    #[allow(dead_code)]
    pub vendor: String,
    #[allow(dead_code)]
    pub is_synth: bool,
    pub num_params: i32,
    pub has_editor: bool,
    pub editor_open: bool,
}

struct LoadedVst {
    instance: PluginInstance,
    editor: Option<Box<dyn Editor>>,
    name: String,
    vendor: String,
    is_synth: bool,
    num_params: i32,
    has_editor: bool,
    editor_hwnd: isize,
    // Pre-allocated scratch buffers so real-time audio never allocates
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
}

// PluginInstance & Editor are only ever accessed while holding the Mutex
unsafe impl Send for LoadedVst {}

impl Drop for LoadedVst {
    fn drop(&mut self) {
        self.close_editor_window();
        self.instance.suspend();
    }
}

impl LoadedVst {
    fn close_editor_window(&mut self) {
        if let Some(ed) = self.editor.as_mut() {
            if ed.is_open() {
                ed.close();
            }
        }
        #[cfg(windows)]
        if self.editor_hwnd != 0 {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(
                    self.editor_hwnd as *mut c_void,
                );
            }
            self.editor_hwnd = 0;
        }
    }
}

pub struct SharedVst {
    pub enabled: AtomicBool,
    pub mix_bits: AtomicU32,
    slot: Mutex<Option<LoadedVst>>,
}

impl SharedVst {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            enabled: AtomicBool::new(true),
            mix_bits: AtomicU32::new(1.0_f32.to_bits()),
            slot: Mutex::new(None),
        })
    }

    pub fn mix(&self) -> f32 {
        f32::from_bits(self.mix_bits.load(Ordering::Relaxed))
    }

    pub fn set_mix(&self, m: f32) {
        self.mix_bits
            .store(m.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn load_plugin(&self, path: &Path, sample_rate: f32) -> Result<String, String> {
        let host = Arc::new(Mutex::new(RebornVstHost));
        let mut loader = PluginLoader::load(path, host)
            .map_err(|e| format!("Kunde inte ladda VST2 .dll (måste vara 64-bit): {e:?}"))?;

        let mut instance = loader
            .instance()
            .map_err(|e| format!("Kunde inte skapa VST2-instans: {e:?}"))?;

        let info = instance.get_info();
        let name = if info.name.trim().is_empty() {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("VST2 Plugin")
                .to_string()
        } else {
            info.name.trim().to_string()
        };
        let vendor = info.vendor.trim().to_string();
        let is_synth = matches!(info.category, Category::Synth);
        let num_params = info.parameters;

        instance.init();
        instance.set_sample_rate(sample_rate);
        instance.set_block_size(2048);
        instance.resume();

        let editor = instance.get_editor();
        let has_editor = editor.is_some();

        let loaded = LoadedVst {
            instance,
            editor,
            name: name.clone(),
            vendor,
            is_synth,
            num_params,
            has_editor,
            editor_hwnd: 0,
            in_l: vec![0.0; 4096],
            in_r: vec![0.0; 4096],
            out_l: vec![0.0; 4096],
            out_r: vec![0.0; 4096],
        };

        if let Ok(mut guard) = self.slot.lock() {
            *guard = Some(loaded);
        }
        self.enabled.store(true, Ordering::Relaxed);

        let kind = if is_synth { "Instrument" } else { "Effekt" };
        Ok(format!("Laddade VST2 {kind}: \"{name}\" ({num_params} parametrar)"))
    }

    pub fn unload(&self) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = None;
        }
    }

    pub fn summary(&self) -> Option<VstInfoSummary> {
        let guard = self.slot.try_lock().ok()?;
        let vst = guard.as_ref()?;
        Some(VstInfoSummary {
            name: vst.name.clone(),
            vendor: vst.vendor.clone(),
            is_synth: vst.is_synth,
            num_params: vst.num_params,
            has_editor: vst.has_editor,
            editor_open: vst.editor_hwnd != 0,
        })
    }

    pub fn get_params(&self) -> Vec<VstParamInfo> {
        let Ok(mut guard) = self.slot.try_lock() else {
            return Vec::new();
        };
        let Some(vst) = guard.as_mut() else {
            return Vec::new();
        };
        let pobj = vst.instance.get_parameter_object();
        let count = vst.num_params.clamp(0, 64);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            out.push(VstParamInfo {
                index: i,
                name: pobj.get_parameter_name(i),
                value: pobj.get_parameter(i),
                text: pobj.get_parameter_text(i),
            });
        }
        out
    }

    pub fn set_param(&self, index: i32, value: f32) {
        if let Ok(mut guard) = self.slot.try_lock() {
            if let Some(vst) = guard.as_mut() {
                vst.instance
                    .get_parameter_object()
                    .set_parameter(index, value.clamp(0.0, 1.0));
            }
        }
    }

    /// Sends a single MIDI message to the loaded VST2 plugin (useful for VST2 synths)
    pub fn send_midi(&self, status: u8, d1: u8, d2: u8) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut guard) = self.slot.try_lock() {
            if let Some(vst) = guard.as_mut() {
                if vst.instance.can_do(vst::plugin::CanDo::ReceiveMidiEvent) != Supported::No {
                    let mut midi_ev = VstMidiEvent {
                        event_type: vst::api::EventType::Midi,
                        byte_size: std::mem::size_of::<VstMidiEvent>() as i32,
                        delta_frames: 0,
                        flags: 0,
                        note_length: 0,
                        note_offset: 0,
                        midi_data: [status, d1, d2],
                        _midi_reserved: 0,
                        detune: 0,
                        note_off_velocity: 0,
                        _reserved1: 0,
                        _reserved2: 0,
                    };
                    let events = Events {
                        num_events: 1,
                        _reserved: 0,
                        events: [(&mut midi_ev as *mut VstMidiEvent) as *mut vst::api::Event, std::ptr::null_mut()],
                    };
                    vst.instance.process_events(&events);
                }
            }
        }
    }

    /// Real-time stereo block processing (lock-free try_lock, zero allocations)
    pub fn process_block(&self, buf_l: &mut [f32], buf_r: &mut [f32]) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let n = buf_l.len().min(buf_r.len());
        if n == 0 {
            return;
        }
        let Ok(mut guard) = self.slot.try_lock() else {
            return;
        };
        let Some(vst) = guard.as_mut() else {
            return;
        };

        let n = n.min(vst.in_l.len());
        vst.in_l[..n].copy_from_slice(&buf_l[..n]);
        vst.in_r[..n].copy_from_slice(&buf_r[..n]);
        vst.out_l[..n].fill(0.0);
        vst.out_r[..n].fill(0.0);

        let inputs: [*const f32; 2] = [vst.in_l.as_ptr(), vst.in_r.as_ptr()];
        let mut outputs: [*mut f32; 2] = [vst.out_l.as_mut_ptr(), vst.out_r.as_mut_ptr()];

        unsafe {
            let mut audio_buf = AudioBuffer::from_raw(2, 2, inputs.as_ptr(), outputs.as_mut_ptr(), n);
            vst.instance.process(&mut audio_buf);
        }

        let mix = self.mix();
        let is_synth = vst.is_synth;
        for i in 0..n {
            if is_synth {
                // Mix VST synth output on top of ReBorn's own audio
                buf_l[i] += vst.out_l[i] * mix;
                buf_r[i] += vst.out_r[i] * mix;
            } else {
                // Wet/Dry insert FX blend
                buf_l[i] = buf_l[i] * (1.0 - mix) + vst.out_l[i] * mix;
                buf_r[i] = buf_r[i] * (1.0 - mix) + vst.out_r[i] * mix;
            }
        }
    }

    /// Opens the plugin's native Win32 GUI editor in a dedicated popup window
    pub fn open_editor(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows_sys::Win32::UI::WindowsAndMessaging::*;

            let mut guard = self
                .slot
                .lock()
                .map_err(|_| "Kunde inte låsa VST-slot".to_string())?;
            let vst = guard
                .as_mut()
                .ok_or_else(|| "Ingen VST-plugin laddad".to_string())?;

            if vst.editor_hwnd != 0 {
                unsafe {
                    ShowWindow(vst.editor_hwnd as *mut c_void, SW_SHOW);
                    SetForegroundWindow(vst.editor_hwnd as *mut c_void);
                }
                return Ok(());
            }

            let ed = vst
                .editor
                .as_mut()
                .ok_or_else(|| "Denna VST2-plugin har inget eget GUI".to_string())?;

            let (w, h) = ed.size();
            let win_w = w.max(320) + 16;
            let win_h = h.max(200) + 39;

            let class_name: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title: Vec<u16> = format!("VST2 - {}\0", vst.name).encode_utf16().collect();

            unsafe {
                let hinstance = GetModuleHandleW(std::ptr::null());
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    win_w,
                    win_h,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinstance,
                    std::ptr::null(),
                );

                if hwnd.is_null() {
                    return Err("Kunde inte skapa Win32-fönster för VST-GUI".to_string());
                }

                if !ed.open(hwnd as *mut c_void) {
                    DestroyWindow(hwnd);
                    return Err("VST-pluginen vägrade öppna sitt GUI".to_string());
                }

                // Resize window to exact size reported after open()
                let (aw, ah) = ed.size();
                if aw > 0 && ah > 0 {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        aw + 16,
                        ah + 39,
                        SWP_NOMOVE | SWP_NOZORDER,
                    );
                }

                ShowWindow(hwnd, SW_SHOW);
                vst.editor_hwnd = hwnd as isize;
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Err("VST-GUI-fönster stöds endast på Windows".to_string())
        }
    }

    pub fn close_editor(&self) {
        if let Ok(mut guard) = self.slot.lock() {
            if let Some(vst) = guard.as_mut() {
                vst.close_editor_window();
            }
        }
    }

    /// Pumps Win32 messages & calls `editor.idle()` each GUI frame
    pub fn poll_editor(&self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            if let Ok(mut guard) = self.slot.try_lock() {
                if let Some(vst) = guard.as_mut() {
                    if vst.editor_hwnd != 0 {
                        let hwnd = vst.editor_hwnd as *mut c_void;
                        unsafe {
                            if IsWindow(hwnd) == 0 {
                                if let Some(ed) = vst.editor.as_mut() {
                                    if ed.is_open() {
                                        ed.close();
                                    }
                                }
                                vst.editor_hwnd = 0;
                                return;
                            }
                            let mut msg: MSG = std::mem::zeroed();
                            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                                TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                        if let Some(ed) = vst.editor.as_mut() {
                            ed.idle();
                        }
                    }
                }
            }
        }
    }
}
