use eframe::egui::{Align2, Color32, FontId, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke, Ui, Vec2};
use std::f32::consts::PI;

/// Modern sleek dark-mode rotary knob with glowing colored 270° progress arc
/// (inspired by TerrorBirth-338). Drag vertically to adjust, Shift for fine control,
/// double-click to reset.
pub fn arc_knob(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    label: &str,
    arc_color: Color32,
    diameter: f32,
    show_numeric: bool,
) -> Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);

    let label_h = if label.is_empty() { 0.0 } else { 12.0 };
    let val_h = if show_numeric { 11.0 } else { 0.0 };
    let total_w = (diameter + 16.0).max(44.0);
    let total_h = diameter + 8.0 + label_h + val_h;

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
        let center = Pos2::new(rect.center().x, rect.top() + radius + 4.0);
        let norm = ((*value - min) / span).clamp(0.0, 1.0);

        let start_angle = 0.75 * PI;
        let sweep = 1.5 * PI;
        let current_angle = start_angle + norm * sweep;

        // Background track arc
        draw_arc(
            painter,
            center,
            radius + 2.0,
            start_angle,
            start_angle + sweep,
            Stroke::new(2.6_f32, Color32::from_rgb(38, 43, 54)),
        );

        // Glowing value arc
        if norm > 0.005 {
            draw_arc(
                painter,
                center,
                radius + 2.0,
                start_angle,
                current_angle,
                Stroke::new(2.8_f32, arc_color),
            );
        }

        // Matte dark body
        let body_col = if response.hovered() || response.dragged() {
            Color32::from_rgb(38, 43, 56)
        } else {
            Color32::from_rgb(26, 30, 39)
        };
        painter.circle_filled(center, radius - 1.0, body_col);
        painter.circle_stroke(
            center,
            radius - 1.0,
            Stroke::new(1.0_f32, Color32::from_rgb(56, 63, 78)),
        );

        // Crisp white pointer line
        let p0 = Pos2::new(
            center.x + current_angle.cos() * (radius * 0.20),
            center.y + current_angle.sin() * (radius * 0.20),
        );
        let p1 = Pos2::new(
            center.x + current_angle.cos() * (radius * 0.74),
            center.y + current_angle.sin() * (radius * 0.74),
        );
        painter.line_segment([p0, p1], Stroke::new(2.0_f32, Color32::from_rgb(238, 242, 248)));

        // Label
        let mut text_y = rect.top() + diameter + 9.0;
        if !label.is_empty() {
            painter.text(
                Pos2::new(rect.center().x, text_y),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(9.0),
                Color32::from_rgb(138, 148, 168),
            );
            text_y += label_h;
        }
        if show_numeric {
            let disp = if max > 20.0 {
                format!("{:.0}", *value)
            } else {
                format!("{:.0}", norm * 127.0)
            };
            painter.text(
                Pos2::new(rect.center().x, text_y),
                Align2::CENTER_TOP,
                disp,
                FontId::monospace(9.0),
                Color32::from_rgb(185, 195, 212),
            );
        }
    }

    response.on_hover_text(format!("{label}: {:.2} (dubbelklick = återställ)", *value))
}

/// Recessed dark digital readout box (for SHUFFLE, TEMPO, POSITION)
pub fn readout_box(ui: &mut Ui, caption: &str, value_text: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, Rounding::same(4.0), Color32::from_rgb(12, 14, 19));
        p.rect_stroke(
            rect,
            Rounding::same(4.0),
            Stroke::new(1.0_f32, Color32::from_rgb(36, 42, 54)),
        );
        p.text(
            Pos2::new(rect.center().x, rect.top() + 3.0),
            Align2::CENTER_TOP,
            caption,
            FontId::proportional(7.5),
            Color32::from_rgb(112, 122, 142),
        );
        p.text(
            Pos2::new(rect.center().x, rect.bottom() - 3.0),
            Align2::CENTER_BOTTOM,
            value_text,
            FontId::monospace(12.0),
            Color32::from_rgb(235, 240, 248),
        );
    }
}

/// Compact vertical meter bar used in the Master card
pub fn mini_vu_bar(ui: &mut Ui, level: f32, height: f32, color: Color32, label: &str) {
    let label_h = if label.is_empty() { 0.0 } else { 14.0 };
    let (total_rect, _) = ui.allocate_exact_size(Vec2::new(16.0, height + label_h), Sense::hover());
    if ui.is_rect_visible(total_rect) {
        let p = ui.painter();
        let bar_rect = Rect::from_min_size(
            Pos2::new(total_rect.left() + 1.0, total_rect.top()),
            Vec2::new(14.0, height),
        );
        p.rect_filled(bar_rect, Rounding::same(2.0), Color32::from_rgb(14, 16, 22));
        p.rect_stroke(
            bar_rect,
            Rounding::same(2.0),
            Stroke::new(0.8_f32, Color32::from_rgb(32, 37, 48)),
        );
        let fill_h = (level.clamp(0.0, 1.0) * (bar_rect.height() - 2.0)).max(0.0);
        if fill_h > 1.0 {
            let fill_rect = Rect::from_min_max(
                Pos2::new(bar_rect.left() + 2.0, bar_rect.bottom() - 1.0 - fill_h),
                Pos2::new(bar_rect.right() - 2.0, bar_rect.bottom() - 1.0),
            );
            p.rect_filled(fill_rect, Rounding::same(1.5), color);
        }
        if !label.is_empty() {
            p.text(
                Pos2::new(total_rect.center().x, bar_rect.bottom() + 3.0),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(8.5),
                color,
            );
        }
    }
}

fn draw_arc(
    painter: &eframe::egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
) {
    let segments = 24;
    let mut points = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let t = i as f32 / segments as f32;
        let a = start_angle + (end_angle - start_angle) * t;
        points.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(Shape::line(points, stroke));
}
