//! Crisp, zero-asset vector line icons drawn with `egui::Painter`.
//!
//! Avoids bundling custom icon fonts or PNG sheets, keeping the binary small and
//! rendering razor-sharp at every Windows DPI scale.

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

/// Available UI icons matching the 3-column dashboard design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    User,
    MultiWindow,
    Grid,
    Sliders,
    Console,
    Lock,
    Plus,
    Trash,
    ArrowRight,
    Pencil,
    Refresh,
    Home,
    Search,
    ChevronDown,
}

/// Paint `icon` centered inside `rect` with stroke `color`.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let w = (s * 0.09).clamp(1.1, 1.7);
    let stroke = Stroke::new(w, color);

    // Normalized point helper in [-0.5, 0.5]
    let pt = |x: f32, y: f32| Pos2::new(c.x + x * s, c.y + y * s);

    match icon {
        Icon::User => {
            painter.circle_stroke(pt(0.0, -0.18), s * 0.17, stroke);
            // Smooth shoulders arc via polyline
            let pts = [
                pt(-0.32, 0.36),
                pt(-0.28, 0.18),
                pt(-0.16, 0.08),
                pt(0.0, 0.05),
                pt(0.16, 0.08),
                pt(0.28, 0.18),
                pt(0.32, 0.36),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), stroke));
        }
        Icon::MultiWindow => {
            let back = Rect::from_min_max(pt(-0.34, -0.34), pt(0.12, 0.12));
            painter.rect_stroke(back, 2.0, stroke, egui::StrokeKind::Inside);
            let front = Rect::from_min_max(pt(-0.10, -0.10), pt(0.36, 0.36));
            painter.rect_stroke(front, 2.0, stroke, egui::StrokeKind::Inside);
        }
        Icon::Grid => {
            let r1 = Rect::from_min_max(pt(-0.34, -0.34), pt(-0.05, -0.05));
            let r2 = Rect::from_min_max(pt(0.05, -0.34), pt(0.34, -0.05));
            let r3 = Rect::from_min_max(pt(-0.34, 0.05), pt(-0.05, 0.34));
            let r4 = Rect::from_min_max(pt(0.05, 0.05), pt(0.34, 0.34));
            for r in [r1, r2, r3, r4] {
                painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Inside);
            }
        }
        Icon::Sliders => {
            painter.line_segment([pt(-0.36, -0.18), pt(-0.02, -0.18)], stroke);
            painter.line_segment([pt(0.16, -0.18), pt(0.36, -0.18)], stroke);
            painter.circle_stroke(pt(0.07, -0.18), s * 0.09, stroke);

            painter.line_segment([pt(-0.36, 0.18), pt(-0.18, 0.18)], stroke);
            painter.line_segment([pt(0.0, 0.18), pt(0.36, 0.18)], stroke);
            painter.circle_stroke(pt(-0.09, 0.18), s * 0.09, stroke);
        }
        Icon::Console => {
            let box_r = Rect::from_min_max(pt(-0.36, -0.28), pt(0.36, 0.28));
            painter.rect_stroke(box_r, 2.0, stroke, egui::StrokeKind::Inside);
            painter.line_segment([pt(-0.20, -0.08), pt(-0.06, 0.03)], stroke);
            painter.line_segment([pt(-0.20, 0.14), pt(-0.06, 0.03)], stroke);
            painter.line_segment([pt(0.02, 0.14), pt(0.20, 0.14)], stroke);
        }
        Icon::Lock => {
            let body = Rect::from_min_max(pt(-0.28, -0.04), pt(0.28, 0.34));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Inside);
            let shackle = [
                pt(-0.16, -0.04),
                pt(-0.16, -0.22),
                pt(-0.08, -0.32),
                pt(0.08, -0.32),
                pt(0.16, -0.22),
                pt(0.16, -0.04),
            ];
            painter.add(egui::Shape::line(shackle.to_vec(), stroke));
        }
        Icon::Plus => {
            painter.line_segment([pt(0.0, -0.32), pt(0.0, 0.32)], stroke);
            painter.line_segment([pt(-0.32, 0.0), pt(0.32, 0.0)], stroke);
        }
        Icon::Trash => {
            painter.line_segment([pt(-0.32, -0.22), pt(0.32, -0.22)], stroke);
            painter.line_segment([pt(-0.12, -0.32), pt(0.12, -0.32)], stroke);
            let body = [
                pt(-0.22, -0.22),
                pt(-0.18, 0.32),
                pt(0.18, 0.32),
                pt(0.22, -0.22),
            ];
            painter.add(egui::Shape::line(body.to_vec(), stroke));
            painter.line_segment([pt(-0.06, -0.08), pt(-0.05, 0.20)], stroke);
            painter.line_segment([pt(0.06, -0.08), pt(0.05, 0.20)], stroke);
        }
        Icon::ArrowRight => {
            painter.line_segment([pt(-0.32, 0.0), pt(0.28, 0.0)], stroke);
            painter.line_segment([pt(0.08, -0.22), pt(0.30, 0.0)], stroke);
            painter.line_segment([pt(0.08, 0.22), pt(0.30, 0.0)], stroke);
        }
        Icon::Pencil => {
            let body = [
                pt(-0.28, 0.28),
                pt(-0.24, 0.08),
                pt(0.14, -0.30),
                pt(0.30, -0.14),
                pt(-0.08, 0.24),
                pt(-0.28, 0.28),
            ];
            painter.add(egui::Shape::line(body.to_vec(), stroke));
            painter.line_segment([pt(0.04, -0.20), pt(0.20, -0.04)], stroke);
        }
        Icon::Refresh => {
            let r = s * 0.29;
            let mut pts = Vec::with_capacity(18);
            for i in 0..=15 {
                let angle = -0.3 + (i as f32 / 15.0) * std::f32::consts::PI * 1.65;
                pts.push(Pos2::new(c.x + angle.cos() * r, c.y + angle.sin() * r));
            }
            painter.add(egui::Shape::line(pts, stroke));
            // Arrow head
            let tip = Pos2::new(c.x + (-0.3_f32).cos() * r, c.y + (-0.3_f32).sin() * r);
            painter.line_segment([tip, tip + Vec2::new(-s * 0.16, -s * 0.04)], stroke);
            painter.line_segment([tip, tip + Vec2::new(s * 0.03, -s * 0.16)], stroke);
        }
        Icon::Home => {
            let roof = [pt(-0.36, 0.02), pt(0.0, -0.32), pt(0.36, 0.02)];
            painter.add(egui::Shape::line(roof.to_vec(), stroke));
            let walls = [
                pt(-0.24, -0.06),
                pt(-0.24, 0.32),
                pt(0.24, 0.32),
                pt(0.24, -0.06),
            ];
            painter.add(egui::Shape::line(walls.to_vec(), stroke));
            let door = [
                pt(-0.08, 0.32),
                pt(-0.08, 0.12),
                pt(0.08, 0.12),
                pt(0.08, 0.32),
            ];
            painter.add(egui::Shape::line(door.to_vec(), stroke));
        }
        Icon::Search => {
            painter.circle_stroke(pt(-0.08, -0.08), s * 0.23, stroke);
            painter.line_segment([pt(0.10, 0.10), pt(0.34, 0.34)], stroke);
        }
        Icon::ChevronDown => {
            let pts = [pt(-0.24, -0.10), pt(0.0, 0.14), pt(0.24, -0.10)];
            painter.add(egui::Shape::line(pts.to_vec(), stroke));
        }
    }
}

/// Interactive flat matte button with a leading vector icon and clean text label.
#[allow(clippy::too_many_arguments)]
pub fn matte_button(
    ui: &mut egui::Ui,
    size: Vec2,
    fill: Color32,
    hover_fill: Color32,
    border: Color32,
    hover_border: Color32,
    icon: Option<Icon>,
    icon_color: Color32,
    label: &str,
    text_color: Color32,
    font_size: f32,
    left_aligned: bool,
    enabled: bool,
    rounding: u8,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && response.hovered();
    let active = enabled && response.is_pointer_button_down_on();

    let bg = if active || hovered { hover_fill } else { fill };
    let stroke_color = if hovered { hover_border } else { border };

    if bg.a() > 0 {
        ui.painter().rect_filled(rect, rounding, bg);
    }
    if stroke_color.a() > 0 {
        ui.painter().rect_stroke(
            rect,
            rounding,
            Stroke::new(1.0, stroke_color),
            egui::StrokeKind::Inside,
        );
    }

    let font_id = egui::FontId::proportional(font_size);
    let text_galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, text_color);
    let text_w = text_galley.size().x;
    let text_h = text_galley.size().y;

    let icon_sz = 15.0;
    let gap = if icon.is_some() && !label.is_empty() {
        8.0
    } else {
        0.0
    };
    let total_w = if icon.is_some() { icon_sz } else { 0.0 } + gap + text_w;

    let start_x = if left_aligned {
        rect.left() + 12.0
    } else {
        rect.center().x - total_w * 0.5
    };

    if let Some(ic) = icon {
        let icon_rect = Rect::from_center_size(
            Pos2::new(start_x + icon_sz * 0.5, rect.center().y),
            Vec2::splat(icon_sz),
        );
        paint(ui.painter(), icon_rect, ic, icon_color);
    }

    if !label.is_empty() {
        let text_x = start_x + if icon.is_some() { icon_sz + gap } else { 0.0 };
        let text_pos = Pos2::new(text_x, rect.center().y - text_h * 0.5);
        ui.painter().galley(text_pos, text_galley, text_color);
    }

    response
}
