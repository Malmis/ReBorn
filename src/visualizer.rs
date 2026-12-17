use eframe::egui::{self, Color32, FontId, Pos2, Rect, Rounding, Stroke, Ui, Vec2};
use std::collections::VecDeque;
use std::f32::consts::PI;

pub const FFT_SIZE: usize = 256;
pub const NUM_BANDS: usize = 32;
pub const SPECTROGRAM_COLS: usize = 96;

/// Persistent UI state for smooth spectrum peak-hold and rolling spectrogram history.
pub struct VisualizerState {
    pub bands: [f32; NUM_BANDS],
    pub peaks: [f32; NUM_BANDS],
    pub spectrogram: VecDeque<[f32; NUM_BANDS]>,
    pub source: VisualizerSource,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VisualizerSource {
    Master,
    Unit0, // 303 A
    Unit1, // 303 B
    Unit2, // 808
    Unit3, // 909
    Tracker,
}

impl VisualizerSource {
    pub const ALL: [VisualizerSource; 6] = [
        VisualizerSource::Master,
        VisualizerSource::Unit0,
        VisualizerSource::Unit1,
        VisualizerSource::Unit2,
        VisualizerSource::Unit3,
        VisualizerSource::Tracker,
    ];

    pub fn label(self) -> &'static str {
        match self {
            VisualizerSource::Master => "MASTER",
            VisualizerSource::Unit0 => "303 A",
            VisualizerSource::Unit1 => "303 B",
            VisualizerSource::Unit2 => "808",
            VisualizerSource::Unit3 => "909",
            VisualizerSource::Tracker => "MODULES",
        }
    }
}

impl Default for VisualizerState {
    fn default() -> Self {
        let mut spectrogram = VecDeque::with_capacity(SPECTROGRAM_COLS);
        for _ in 0..SPECTROGRAM_COLS {
            spectrogram.push_back([0.0; NUM_BANDS]);
        }
        Self {
            bands: [0.0; NUM_BANDS],
            peaks: [0.0; NUM_BANDS],
            spectrogram,
            source: VisualizerSource::Master,
        }
    }
}

impl VisualizerState {
    /// Compute 32 logarithmic FFT bands from `samples` (up to 256 samples) and update spectrogram.
    pub fn update_from_samples(&mut self, samples: &[f32]) {
        let raw_bands = compute_fft_bands(samples);
        for i in 0..NUM_BANDS {
            let v = raw_bands[i].clamp(0.0, 1.0);
            // Smooth attack/release
            if v > self.bands[i] {
                self.bands[i] = self.bands[i] * 0.35 + v * 0.65;
            } else {
                self.bands[i] = self.bands[i] * 0.78 + v * 0.22;
            }
            if self.bands[i] >= self.peaks[i] {
                self.peaks[i] = self.bands[i];
            } else {
                self.peaks[i] = (self.peaks[i] - 0.015).max(self.bands[i]);
            }
        }
        if self.spectrogram.len() >= SPECTROGRAM_COLS {
            self.spectrogram.pop_front();
        }
        self.spectrogram.push_back(self.bands);
    }
}

/// Pure-Rust in-place 256-point Radix-2 Cooley-Tukey FFT with Hann window,
/// mapped into 32 perceptual logarithmic frequency bands (0.0 .. 1.0).
pub fn compute_fft_bands(input: &[f32]) -> [f32; NUM_BANDS] {
    let mut re = [0.0_f32; FFT_SIZE];
    let mut im = [0.0_f32; FFT_SIZE];

    let n = input.len();
    if n > 0 {
        for i in 0..FFT_SIZE {
            // Upsample/stretch if input has fewer than 256 samples (e.g. 128-sample channel buffers)
            let src_idx = (i * n) / FFT_SIZE;
            let s = input[src_idx.min(n - 1)];
            let win = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
            re[i] = s * win;
        }
    }

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..FFT_SIZE {
        let mut bit = FFT_SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Butterfly stages
    let mut len = 2usize;
    while len <= FFT_SIZE {
        let ang = -2.0 * PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len / 2;
        let mut i = 0;
        while i < FFT_SIZE {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                let next_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
                w_im = next_im;
            }
            i += len;
        }
        len <<= 1;
    }

    // Map bins 1..128 into 32 logarithmic bands
    let mut bands = [0.0_f32; NUM_BANDS];
    let min_bin = 1.0_f32;
    let max_bin = (FFT_SIZE / 2 - 1) as f32;
    for b in 0..NUM_BANDS {
        let t0 = b as f32 / NUM_BANDS as f32;
        let t1 = (b + 1) as f32 / NUM_BANDS as f32;
        let b0 = (min_bin * (max_bin / min_bin).powf(t0)).floor() as usize;
        let b1 = ((min_bin * (max_bin / min_bin).powf(t1)).ceil() as usize)
            .max(b0 + 1)
            .min(FFT_SIZE / 2);
        let mut mag = 0.0_f32;
        for bin in b0..b1 {
            let m = (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() / (FFT_SIZE as f32 * 0.25);
            if m > mag {
                mag = m;
            }
        }
        // Perceptual dB scaling (-54 dB .. 0 dB -> 0.0 .. 1.0)
        let db = 20.0 * (mag + 1e-6).log10();
        bands[b] = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
    }
    bands
}

/// Heatmap color for spectrogram intensity `0.0 .. 1.0`
fn heatmap_color(v: f32) -> Color32 {
    let x = v.clamp(0.0, 1.0);
    if x < 0.04 {
        return Color32::from_rgb(10, 12, 18);
    }
    if x < 0.30 {
        let t = (x - 0.04) / 0.26;
        Color32::from_rgb(
            (12.0 + t * 20.0) as u8,
            (18.0 + t * 110.0) as u8,
            (48.0 + t * 165.0) as u8,
        )
    } else if x < 0.60 {
        let t = (x - 0.30) / 0.30;
        Color32::from_rgb(
            (32.0 + t * 210.0) as u8,
            (128.0 + t * 105.0) as u8,
            (213.0 - t * 155.0) as u8,
        )
    } else if x < 0.85 {
        let t = (x - 0.60) / 0.25;
        Color32::from_rgb(
            (242.0 + t * 13.0) as u8,
            (233.0 - t * 115.0) as u8,
            (58.0 - t * 20.0) as u8,
        )
    } else {
        let t = (x - 0.85) / 0.15;
        Color32::from_rgb(
            255,
            (118.0 + t * 137.0) as u8,
            (38.0 + t * 210.0) as u8,
        )
    }
}

/// Draw a triggered live oscilloscope / waveform widget.
pub fn draw_oscilloscope(ui: &mut Ui, samples: &[f32], height: f32, color: Color32, title: &str) {
    let w = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(5.0), Color32::from_rgb(10, 12, 17));
    p.rect_stroke(rect, Rounding::same(5.0), Stroke::new(1.0_f32, Color32::from_rgb(32, 37, 48)));

    // Subtle grid lines
    let cy = rect.center().y;
    p.line_segment(
        [Pos2::new(rect.left() + 2.0, cy), Pos2::new(rect.right() - 2.0, cy)],
        Stroke::new(0.8_f32, Color32::from_rgb(28, 34, 46)),
    );
    for frac in [0.25_f32, 0.75] {
        let y = rect.top() + rect.height() * frac;
        p.line_segment(
            [Pos2::new(rect.left() + 2.0, y), Pos2::new(rect.right() - 2.0, y)],
            Stroke::new(0.5_f32, Color32::from_rgb(20, 24, 34)),
        );
    }

    if !title.is_empty() {
        p.text(
            Pos2::new(rect.left() + 7.0, rect.top() + 4.0),
            egui::Align2::LEFT_TOP,
            title,
            FontId::proportional(9.5),
            color,
        );
    }

    if samples.len() < 4 {
        return;
    }

    // Find rising zero-crossing trigger in the first half for a rock-steady scope
    let half = samples.len() / 2;
    let mut start = 0usize;
    for i in 1..half {
        if samples[i - 1] <= 0.0 && samples[i] > 0.0 {
            start = i;
            break;
        }
    }
    let draw_len = (samples.len() - start).min(half.max(64));
    if draw_len < 2 {
        return;
    }

    let pad_x = 4.0;
    let span_x = (rect.width() - pad_x * 2.0).max(1.0);
    let amp = (rect.height() * 0.44).max(4.0);

    let mut pts = Vec::with_capacity(draw_len);
    for i in 0..draw_len {
        let t = i as f32 / (draw_len - 1) as f32;
        let x = rect.left() + pad_x + t * span_x;
        let y = cy - samples[start + i].clamp(-1.0, 1.0) * amp;
        pts.push(Pos2::new(x, y));
    }

    // Glow pass + crisp foreground line
    let glow = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 60);
    p.add(egui::Shape::line(pts.clone(), Stroke::new(4.0_f32, glow)));
    p.add(egui::Shape::line(pts, Stroke::new(1.6_f32, color)));
}

/// Draw a 32-band live FFT spectrum analyzer with peak-hold bars.
pub fn draw_spectrum_analyzer(ui: &mut Ui, vis: &VisualizerState, height: f32, accent: Color32) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(5.0), Color32::from_rgb(10, 12, 17));
    p.rect_stroke(rect, Rounding::same(5.0), Stroke::new(1.0_f32, Color32::from_rgb(32, 37, 48)));

    let pad_l = 8.0;
    let pad_r = 8.0;
    let pad_t = 18.0;
    let pad_b = 16.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + pad_l, rect.top() + pad_t),
        Pos2::new(rect.right() - pad_r, rect.bottom() - pad_b),
    );

    p.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 4.0),
        egui::Align2::LEFT_TOP,
        "SPEKTRUMANALYSATOR (32-BAND FFT)",
        FontId::proportional(9.5),
        accent,
    );

    // Horizontal dB lines
    for frac in [0.25_f32, 0.5, 0.75] {
        let y = plot.top() + plot.height() * frac;
        p.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(0.6_f32, Color32::from_rgb(24, 29, 40)),
        );
    }

    let step_w = plot.width() / NUM_BANDS as f32;
    let bar_w = (step_w - 2.5).max(2.0);
    for b in 0..NUM_BANDS {
        let x0 = plot.left() + b as f32 * step_w + 1.0;
        let val = vis.bands[b];
        let bh = val * plot.height();
        if bh > 1.0 {
            let bar_rect = Rect::from_min_max(
                Pos2::new(x0, plot.bottom() - bh),
                Pos2::new(x0 + bar_w, plot.bottom()),
            );
            let col = if val > 0.82 {
                Color32::from_rgb(255, 76, 86)
            } else if val > 0.58 {
                Color32::from_rgb(245, 197, 66)
            } else {
                accent
            };
            p.rect_filled(bar_rect, Rounding::same(1.5), col);
        }
        // Peak-hold cap
        let ph = vis.peaks[b] * plot.height();
        if ph > 2.0 {
            let py = plot.bottom() - ph;
            p.line_segment(
                [Pos2::new(x0, py), Pos2::new(x0 + bar_w, py)],
                Stroke::new(1.8_f32, Color32::from_rgb(235, 240, 248)),
            );
        }
    }

    // Frequency scale labels
    let labels = [(0.04_f32, "60Hz"), (0.26, "250Hz"), (0.50, "1kHz"), (0.74, "4kHz"), (0.94, "14kHz")];
    for (frac, lbl) in labels {
        p.text(
            Pos2::new(plot.left() + plot.width() * frac, rect.bottom() - 3.0),
            egui::Align2::CENTER_BOTTOM,
            lbl,
            FontId::monospace(8.5),
            Color32::from_rgb(112, 122, 142),
        );
    }
}

/// Draw a rolling time × frequency spectrogram heatmap.
pub fn draw_spectrogram(ui: &mut Ui, vis: &VisualizerState, height: f32) {
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(5.0), Color32::from_rgb(10, 12, 17));
    p.rect_stroke(rect, Rounding::same(5.0), Stroke::new(1.0_f32, Color32::from_rgb(32, 37, 48)));

    p.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 4.0),
        egui::Align2::LEFT_TOP,
        "SPEKTOGRAM (TID x FREKVENS)",
        FontId::proportional(9.5),
        Color32::from_rgb(66, 204, 245),
    );

    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 18.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 6.0),
    );
    let cols = vis.spectrogram.len().max(1);
    let cw = plot.width() / cols as f32;
    let ch = plot.height() / NUM_BANDS as f32;

    for (c_idx, col_bands) in vis.spectrogram.iter().enumerate() {
        let x0 = plot.left() + c_idx as f32 * cw;
        for b in 0..NUM_BANDS {
            let v = col_bands[b];
            if v < 0.04 {
                continue;
            }
            let y1 = plot.bottom() - b as f32 * ch;
            let y0 = y1 - ch;
            p.rect_filled(
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x0 + cw + 0.6, y1 + 0.5)),
                Rounding::ZERO,
                heatmap_color(v),
            );
        }
    }
}

/// Draw a static waveform preview of a loaded `.wav` / `.flac` / `.xi` instrument sample
/// (highlighting loop points if present).
pub fn draw_static_sample_waveform(
    ui: &mut Ui,
    data: &[f32],
    loop_start: Option<usize>,
    loop_end: Option<usize>,
    height: f32,
    color: Color32,
    label: &str,
) {
    let w = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(4.0), Color32::from_rgb(10, 12, 17));
    p.rect_stroke(rect, Rounding::same(4.0), Stroke::new(1.0_f32, Color32::from_rgb(32, 37, 48)));

    let cy = rect.center().y;
    p.line_segment(
        [Pos2::new(rect.left() + 2.0, cy), Pos2::new(rect.right() - 2.0, cy)],
        Stroke::new(0.6_f32, Color32::from_rgb(28, 34, 46)),
    );

    if data.is_empty() {
        return;
    }

    // Highlight loop region if present (e.g. .xi instruments)
    if let (Some(ls), Some(le)) = (loop_start, loop_end) {
        let len = data.len() as f32;
        let x0 = rect.left() + (ls as f32 / len).clamp(0.0, 1.0) * rect.width();
        let x1 = rect.left() + (le as f32 / len).clamp(0.0, 1.0) * rect.width();
        if x1 > x0 + 1.0 {
            p.rect_filled(
                Rect::from_min_max(Pos2::new(x0, rect.top() + 1.0), Pos2::new(x1, rect.bottom() - 1.0)),
                Rounding::ZERO,
                Color32::from_rgba_unmultiplied(64, 214, 126, 26),
            );
        }
    }

    let cols = (rect.width() as usize).clamp(16, 400);
    let amp = (rect.height() * 0.44).max(3.0);
    let step = (data.len() as f32 / cols as f32).max(1.0);
    for c in 0..cols {
        let i0 = (c as f32 * step) as usize;
        let i1 = (((c + 1) as f32 * step) as usize).max(i0 + 1).min(data.len());
        let mut mn = 0.0_f32;
        let mut mx = 0.0_f32;
        for &s in &data[i0..i1] {
            if s < mn {
                mn = s;
            }
            if s > mx {
                mx = s;
            }
        }
        let x = rect.left() + (c as f32 / cols as f32) * rect.width();
        let y_top = cy - mx.clamp(-1.0, 1.0) * amp;
        let y_bot = cy - mn.clamp(-1.0, 1.0) * amp;
        p.line_segment([Pos2::new(x, y_top), Pos2::new(x, y_bot)], Stroke::new(1.2_f32, color));
    }

    if !label.is_empty() {
        p.text(
            Pos2::new(rect.left() + 6.0, rect.top() + 3.0),
            egui::Align2::LEFT_TOP,
            label,
            FontId::proportional(8.5),
            Color32::from_rgb(160, 175, 198),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MiniScopeMode {
    Wave,
    Spec,
}

impl MiniScopeMode {
    pub fn label(self) -> &'static str {
        match self {
            MiniScopeMode::Wave => "WAVE",
            MiniScopeMode::Spec => "SPEC",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            MiniScopeMode::Wave => MiniScopeMode::Spec,
            MiniScopeMode::Spec => MiniScopeMode::Wave,
        }
    }
}

/// Compact live oscilloscope or 12-band mini spectrum bar designed to sit directly above
/// each tracker channel header (`303 A`, `303 B`, `808`, `909`, or `CH01..CH16`).
pub fn draw_mini_channel_scope(
    ui: &mut Ui,
    samples: &[f32],
    width: f32,
    height: f32,
    color: Color32,
    mode: MiniScopeMode,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(3.0), Color32::from_rgb(9, 11, 16));
    p.rect_stroke(
        rect,
        Rounding::same(3.0),
        Stroke::new(0.8_f32, Color32::from_rgb(30, 36, 48)),
    );

    if samples.len() < 4 {
        return;
    }

    match mode {
        MiniScopeMode::Wave => {
            let cy = rect.center().y;
            p.line_segment(
                [Pos2::new(rect.left() + 1.0, cy), Pos2::new(rect.right() - 1.0, cy)],
                Stroke::new(0.5_f32, Color32::from_rgb(24, 30, 42)),
            );
            let n = samples.len();
            let span_x = (rect.width() - 4.0).max(1.0);
            let amp = (rect.height() * 0.44).max(2.0);
            let mut pts = Vec::with_capacity(n);
            for (i, &s) in samples.iter().enumerate() {
                let x = rect.left() + 2.0 + (i as f32 / (n - 1) as f32) * span_x;
                let y = cy - s.clamp(-1.0, 1.0) * amp;
                pts.push(Pos2::new(x, y));
            }
            let glow = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 55);
            p.add(egui::Shape::line(pts.clone(), Stroke::new(2.8_f32, glow)));
            p.add(egui::Shape::line(pts, Stroke::new(1.2_f32, color)));
        }
        MiniScopeMode::Spec => {
            let bands = compute_fft_bands(samples);
            let num_bars = 12usize;
            let inner_w = (rect.width() - 4.0).max(4.0);
            let inner_h = (rect.height() - 4.0).max(4.0);
            let step = inner_w / num_bars as f32;
            let bw = (step - 1.5).max(1.5);
            for b in 0..num_bars {
                // Average ~2-3 FFT bands per mini bar
                let i0 = (b * NUM_BANDS) / num_bars;
                let i1 = (((b + 1) * NUM_BANDS) / num_bars).max(i0 + 1).min(NUM_BANDS);
                let mut peak = 0.0_f32;
                for &v in &bands[i0..i1] {
                    if v > peak {
                        peak = v;
                    }
                }
                let bh = peak * inner_h;
                if bh > 1.0 {
                    let x0 = rect.left() + 2.0 + b as f32 * step;
                    p.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(x0, rect.bottom() - 2.0 - bh),
                            Pos2::new(x0 + bw, rect.bottom() - 2.0),
                        ),
                        Rounding::same(1.0),
                        color,
                    );
                }
            }
        }
    }
}
