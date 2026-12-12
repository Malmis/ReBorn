use eframe::egui::{Align2, Color32, FontId, Pos2, Rect, Response, Rounding, Sense, Stroke, Ui, Vec2};
use std::f32::consts::PI;

/// Classic ReBirth RB-338 rotary knob with surrounding tick marks, metallic rim,
/// customizable cap color (dark charcoal for 303/909/FX, red for 808), and pointer notch.
pub fn rotary_knob(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    label: &str,
    cap_color: Color32,
    label_color: Color32,
    diameter: f32,
) -> Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);

    let label_height = 13.0_f32;
    let total_w = (diameter + 14.0).max(40.0);
    let total_h = diameter + 8.0 + label_height;

    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::click_and_drag());

    if response.dragged() {
        let delta = -response.drag_delta().y;
        let speed = if ui.input(|i| i.modifiers.shift) {
            0.0015
        } else {
            0.0055
        };
        let norm = ((*value - min) / span + delta * speed).clamp(0.0, 1.0);
        *value = min + norm * span;
        response.mark_changed();
    }

    if response.double_clicked() {
        *value = default_val.clamp(min, max);
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = diameter * 0.5;
        let center = Pos2::new(rect.center().x, rect.top() + radius + 5.0);
        let norm = ((*value - min) / span).clamp(0.0, 1.0);

        let start_angle = 0.75 * PI;
        let sweep = 1.5 * PI;
        let current_angle = start_angle + norm * sweep;

        // Hardware tick marks around the potentiometer
        for t in 0..=10 {
            let a = start_angle + (t as f32 / 10.0) * sweep;
            let r0 = radius + 2.0;
            let r1 = radius + if t == 0 || t == 5 || t == 10 { 4.8 } else { 3.5 };
            let p0 = Pos2::new(center.x + a.cos() * r0, center.y + a.sin() * r0);
            let p1 = Pos2::new(center.x + a.cos() * r1, center.y + a.sin() * r1);
            painter.line_segment([p0, p1], Stroke::new(1.0_f32, Color32::from_rgb(55, 58, 64)));
        }

        // Drop shadow
        painter.circle_filled(
            center + Vec2::new(1.5, 2.0),
            radius,
            Color32::from_rgba_unmultiplied(0, 0, 0, 95),
        );

        // Outer metallic collar
        painter.circle_filled(center, radius, Color32::from_rgb(32, 35, 40));
        painter.circle_stroke(
            center,
            radius,
            Stroke::new(1.2_f32, Color32::from_rgb(130, 136, 146)),
        );

        // Inner knob cap
        let actual_cap = if response.hovered() || response.dragged() {
            lighten(cap_color, 24)
        } else {
            cap_color
        };
        painter.circle_filled(center, radius * 0.78, actual_cap);
        painter.circle_stroke(
            center,
            radius * 0.78,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
        );

        // White pointer notch
        let p_inner = Pos2::new(
            center.x + current_angle.cos() * (radius * 0.18),
            center.y + current_angle.sin() * (radius * 0.18),
        );
        let p_outer = Pos2::new(
            center.x + current_angle.cos() * (radius * 0.75),
            center.y + current_angle.sin() * (radius * 0.75),
        );
        painter.line_segment([p_inner, p_outer], Stroke::new(2.2_f32, Color32::WHITE));

        // Centered label
        if !label.is_empty() {
            let label_pos = Pos2::new(rect.center().x, rect.bottom() - 1.0);
            painter.text(
                label_pos,
                Align2::CENTER_BOTTOM,
                label,
                FontId::proportional(9.5),
                label_color,
            );
        }
    }

    response.on_hover_text(format!("{label}: {:.2} (dubbelklick = återställ)", *value))
}

/// Classic ReBirth RB-338 vertical mixer fader with recessed track and grooved metallic cap.
pub fn vertical_fader(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    label: &str,
    height: f32,
) -> Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);

    let width = 28.0_f32;
    let label_h = if label.is_empty() { 0.0 } else { 12.0 };
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(width, height + label_h), Sense::click_and_drag());

    let track_top = rect.top() + 6.0;
    let track_bottom = rect.top() + height - 6.0;
    let track_h = (track_bottom - track_top).max(10.0);

    if response.dragged() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let norm = ((track_bottom - pointer.y) / track_h).clamp(0.0, 1.0);
            *value = min + norm * span;
            response.mark_changed();
        }
    }
    if response.double_clicked() {
        *value = default_val.clamp(min, max);
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cx = rect.center().x;

        // Tick marks on left & right of track
        for i in 0..=8 {
            let y = track_top + (i as f32 / 8.0) * track_h;
            painter.line_segment(
                [Pos2::new(cx - 10.0, y), Pos2::new(cx - 5.0, y)],
                Stroke::new(1.0_f32, Color32::from_rgb(35, 40, 46)),
            );
            painter.line_segment(
                [Pos2::new(cx + 5.0, y), Pos2::new(cx + 10.0, y)],
                Stroke::new(1.0_f32, Color32::from_rgb(35, 40, 46)),
            );
        }

        // Recessed dark slot
        let slot = Rect::from_min_max(
            Pos2::new(cx - 2.5, track_top),
            Pos2::new(cx + 2.5, track_bottom),
        );
        painter.rect_filled(slot, Rounding::same(1.5), Color32::from_rgb(16, 18, 22));

        // Fader thumb cap
        let norm = ((*value - min) / span).clamp(0.0, 1.0);
        let thumb_y = track_bottom - norm * track_h;
        let thumb = Rect::from_center_size(Pos2::new(cx, thumb_y), Vec2::new(22.0, 11.0));
        let cap_col = if response.hovered() || response.dragged() {
            Color32::from_rgb(215, 220, 228)
        } else {
            Color32::from_rgb(185, 192, 202)
        };
        painter.rect_filled(thumb, Rounding::same(2.0), cap_col);
        painter.rect_stroke(thumb, Rounding::same(2.0), Stroke::new(1.0_f32, Color32::from_rgb(45, 50, 58)));
        // Center groove line on fader cap
        painter.line_segment(
            [Pos2::new(thumb.left() + 2.0, thumb_y), Pos2::new(thumb.right() - 2.0, thumb_y)],
            Stroke::new(1.5_f32, Color32::from_rgb(30, 34, 40)),
        );

        if !label.is_empty() {
            painter.text(
                Pos2::new(cx, rect.bottom() - 1.0),
                Align2::CENTER_BOTTOM,
                label,
                FontId::proportional(9.0),
                Color32::from_rgb(220, 225, 232),
            );
        }
    }

    response.on_hover_text(format!("{label}: {:.2} (dubbelklick = återställ)", *value))
}

/// Recessed black bezel with classic bright-red ReBirth LED digits
pub fn led_display(ui: &mut Ui, text: &str, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(2.0), Color32::from_rgb(14, 10, 10));
        painter.rect_stroke(
            rect,
            Rounding::same(2.0),
            Stroke::new(1.0_f32, Color32::from_rgb(55, 60, 68)),
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::monospace(14.0),
            Color32::from_rgb(255, 42, 32),
        );
    }
}

fn lighten(c: Color32, amt: u8) -> Color32 {
    Color32::from_rgb(
        c.r().saturating_add(amt),
        c.g().saturating_add(amt),
        c.b().saturating_add(amt),
    )
}
