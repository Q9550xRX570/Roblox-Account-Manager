//! Exact inline vector icon set (`viewBox="0 0 24 24"`, `stroke-width="2"`) drawn with
//! `egui::Painter`, plus sharp flat desktop utility controls (split buttons, motion overlays,
//! 13x13 checkboxes/radios, nav tabs, and uppercase section kickers).

use std::f32::consts::PI;

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::theme::{
    FONT_BODY, FONT_MICRO, FONT_TITLE_BAR, ROUNDING_CONTROL, ROUNDING_RADIO, ThemePalette,
    ease_out_cubic, with_alpha,
};

/// Inline vector icons aligned with the exact `24x24` SVG paths from the design specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Accounts,
    Refresh,
    Clock,
    Windows,
    EyeOff,
    Sliders,
    Terminal,
    Shield,
    Plus,
    Trash,
    Pencil,
    Home,
    Power,
    Enter,
    Resize,
    Search,
    Heart,
    // Auxiliary icons used by safe vault chrome
    Lock,
    Grid,
    ChevronDown,
    Minus,
    Close,
    Check,
}

/// Convert `viewBox="0 0 24 24"` coordinates into `rect`.
#[inline]
fn map_pt(rect: Rect, x: f32, y: f32) -> Pos2 {
    let s = rect.width().min(rect.height());
    let origin_x = rect.center().x - s * 0.5;
    let origin_y = rect.center().y - s * 0.5;
    Pos2::new(origin_x + (x / 24.0) * s, origin_y + (y / 24.0) * s)
}

/// Build arc points in `24x24` viewBox space.
fn arc_pts(
    rect: Rect,
    cx: f32,
    cy: f32,
    r: f32,
    start_deg: f32,
    end_deg: f32,
    steps: usize,
) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let deg = start_deg + (end_deg - start_deg) * t;
        let rad = deg * PI / 180.0;
        pts.push(map_pt(rect, cx + rad.cos() * r, cy + rad.sin() * r));
    }
    pts
}

/// Paint `icon` crisply inside `rect` matching `viewBox="0 0 24 24"`, `stroke-width="2"`.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let w = (s * (2.0 / 24.0)).clamp(1.1, 2.2);
    let stroke = Stroke::new(w, color);
    let p = |x: f32, y: f32| map_pt(rect, x, y);

    match icon {
        // <circle cx="12" cy="8" r="4"/><path d="M4 21c0-4.4 3.6-7 8-7s8 2.6 8 7"/>
        Icon::Accounts => {
            painter.circle_stroke(p(12.0, 8.0), (4.0 / 24.0) * s, stroke);
            let pts = [
                p(4.0, 21.0),
                p(4.8, 17.6),
                p(6.8, 15.2),
                p(9.2, 14.2),
                p(12.0, 14.0),
                p(14.8, 14.2),
                p(17.2, 15.2),
                p(19.2, 17.6),
                p(20.0, 21.0),
            ];
            painter.add(Shape::line(pts.to_vec(), stroke));
        }
        // <path d="M20 12a8 8 0 1 1-2.5-5.8"/><path d="M20 4v5h-5"/>
        Icon::Refresh => {
            let pts = arc_pts(rect, 12.0, 12.0, 8.0, -45.0, -360.0, 24);
            painter.add(Shape::line(pts, stroke));
            painter.add(Shape::line(
                vec![p(20.0, 4.0), p(20.0, 9.0), p(15.0, 9.0)],
                stroke,
            ));
        }
        // <circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>
        Icon::Clock => {
            painter.circle_stroke(p(12.0, 12.0), (9.0 / 24.0) * s, stroke);
            painter.add(Shape::line(
                vec![p(12.0, 7.0), p(12.0, 12.0), p(15.0, 14.0)],
                stroke,
            ));
        }
        // <rect x="4" y="8" width="12" height="12" rx="2"/><path d="M8 8V6a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2"/>
        Icon::Windows => {
            let front = Rect::from_min_max(p(4.0, 8.0), p(16.0, 20.0));
            painter.rect_stroke(front, (2.0 / 24.0) * s, stroke, StrokeKind::Middle);
            let back = [
                p(8.0, 8.0),
                p(8.0, 5.5),
                p(9.5, 4.0),
                p(18.5, 4.0),
                p(20.0, 5.5),
                p(20.0, 14.5),
                p(18.5, 16.0),
                p(16.0, 16.0),
            ];
            painter.add(Shape::line(back.to_vec(), stroke));
        }
        // Eye-off
        Icon::EyeOff => {
            let top = [
                p(10.6, 5.1),
                p(12.0, 5.0),
                p(16.5, 6.2),
                p(20.2, 9.6),
                p(21.5, 12.0),
                p(19.1, 15.6),
            ];
            let bot = [
                p(6.6, 6.6),
                p(3.8, 9.5),
                p(2.5, 12.0),
                p(5.0, 16.2),
                p(8.6, 18.4),
                p(12.0, 19.0),
                p(15.0, 18.4),
                p(17.0, 17.4),
            ];
            painter.add(Shape::line(top.to_vec(), stroke));
            painter.add(Shape::line(bot.to_vec(), stroke));
            painter.circle_stroke(p(12.0, 12.0), (2.6 / 24.0) * s, stroke);
            painter.line_segment([p(3.0, 3.0), p(21.0, 21.0)], stroke);
        }
        // <path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>
        Icon::Sliders => {
            painter.line_segment([p(4.0, 7.0), p(13.0, 7.0)], stroke);
            painter.line_segment([p(17.0, 7.0), p(20.0, 7.0)], stroke);
            painter.circle_stroke(p(15.0, 7.0), (2.0 / 24.0) * s, stroke);
            painter.line_segment([p(4.0, 17.0), p(7.0, 17.0)], stroke);
            painter.line_segment([p(11.0, 17.0), p(20.0, 17.0)], stroke);
            painter.circle_stroke(p(9.0, 17.0), (2.0 / 24.0) * s, stroke);
        }
        // <rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9l3 3-3 3M13 15h4"/>
        Icon::Terminal => {
            let box_r = Rect::from_min_max(p(3.0, 4.0), p(21.0, 20.0));
            painter.rect_stroke(box_r, (2.0 / 24.0) * s, stroke, StrokeKind::Middle);
            painter.add(Shape::line(
                vec![p(7.0, 9.0), p(10.0, 12.0), p(7.0, 15.0)],
                stroke,
            ));
            painter.line_segment([p(13.0, 15.0), p(17.0, 15.0)], stroke);
        }
        // <path d="M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z"/>
        Icon::Shield => {
            let pts = [
                p(12.0, 3.0),
                p(19.0, 6.0),
                p(19.0, 11.0),
                p(17.8, 15.0),
                p(15.2, 18.6),
                p(12.0, 21.0),
                p(8.8, 18.6),
                p(6.2, 15.0),
                p(5.0, 11.0),
                p(5.0, 6.0),
                p(12.0, 3.0),
            ];
            painter.add(Shape::line(pts.to_vec(), stroke));
        }
        // <path d="M12 5v14M5 12h14"/>
        Icon::Plus => {
            painter.line_segment([p(12.0, 5.0), p(12.0, 19.0)], stroke);
            painter.line_segment([p(5.0, 12.0), p(19.0, 12.0)], stroke);
        }
        // <path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6"/>
        Icon::Trash => {
            painter.line_segment([p(4.0, 7.0), p(20.0, 7.0)], stroke);
            painter.add(Shape::line(
                vec![p(9.0, 7.0), p(9.0, 4.0), p(15.0, 4.0), p(15.0, 7.0)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(6.0, 7.0), p(7.0, 20.0), p(17.0, 20.0), p(18.0, 7.0)],
                stroke,
            ));
            painter.line_segment([p(10.0, 11.0), p(10.0, 17.0)], stroke);
            painter.line_segment([p(14.0, 11.0), p(14.0, 17.0)], stroke);
        }
        // <path d="M4 20l4-1 11-11-3-3L5 16z"/><path d="M14 6l3 3"/>
        Icon::Pencil => {
            let pts = [
                p(4.0, 20.0),
                p(8.0, 19.0),
                p(19.0, 8.0),
                p(16.0, 5.0),
                p(5.0, 16.0),
                p(4.0, 20.0),
            ];
            painter.add(Shape::line(pts.to_vec(), stroke));
            painter.line_segment([p(14.0, 6.0), p(17.0, 9.0)], stroke);
        }
        // <path d="M4 11l8-7 8 7"/><path d="M6 10v10h12V10"/>
        Icon::Home => {
            painter.add(Shape::line(
                vec![p(4.0, 11.0), p(12.0, 4.0), p(20.0, 11.0)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(6.0, 10.0), p(6.0, 20.0), p(18.0, 20.0), p(18.0, 10.0)],
                stroke,
            ));
        }
        // <path d="M12 3v9"/><path d="M6.5 6.5a8 8 0 1 0 11 0"/>
        Icon::Power => {
            painter.line_segment([p(12.0, 3.0), p(12.0, 12.0)], stroke);
            let pts = arc_pts(rect, 12.0, 12.0, 8.0, -45.0, 225.0, 20);
            painter.add(Shape::line(pts, stroke));
        }
        // <path d="M5 12h12M13 6l6 6-6 6"/>
        Icon::Enter => {
            painter.line_segment([p(5.0, 12.0), p(17.0, 12.0)], stroke);
            painter.add(Shape::line(
                vec![p(13.0, 6.0), p(19.0, 12.0), p(13.0, 18.0)],
                stroke,
            ));
        }
        // <path d="M8 20L20 8M14 20l6-6M20 20h.01"/>
        Icon::Resize => {
            painter.line_segment([p(8.0, 20.0), p(20.0, 8.0)], stroke);
            painter.line_segment([p(14.0, 20.0), p(20.0, 14.0)], stroke);
            painter.circle_filled(p(20.0, 20.0), w * 0.55, color);
        }
        // <circle cx="10.5" cy="10.5" r="6.5"/><path d="M16 16l5 5"/>
        Icon::Search => {
            painter.circle_stroke(p(10.5, 10.5), (6.5 / 24.0) * s, stroke);
            painter.line_segment([p(16.0, 16.0), p(21.0, 21.0)], stroke);
        }
        // <path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z"/>
        Icon::Heart => {
            let pts = vec![
                p(12.0, 20.0),
                p(7.5, 16.3),
                p(5.0, 12.5),
                p(5.0, 9.6),
                p(6.8, 7.2),
                p(9.6, 6.8),
                p(12.0, 8.5),
                p(14.4, 6.8),
                p(17.2, 7.2),
                p(19.0, 9.6),
                p(19.0, 12.5),
                p(16.5, 16.3),
                p(12.0, 20.0),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::Lock => {
            let body = Rect::from_min_max(p(5.0, 11.0), p(19.0, 21.0));
            painter.rect_stroke(body, (2.0 / 24.0) * s, stroke, StrokeKind::Middle);
            let shackle = [
                p(8.0, 11.0),
                p(8.0, 7.2),
                p(9.4, 4.6),
                p(12.0, 3.8),
                p(14.6, 4.6),
                p(16.0, 7.2),
                p(16.0, 11.0),
            ];
            painter.add(Shape::line(shackle.to_vec(), stroke));
        }
        Icon::Grid => {
            for (x0, y0, x1, y1) in [
                (4.0, 4.0, 10.5, 10.5),
                (13.5, 4.0, 20.0, 10.5),
                (4.0, 13.5, 10.5, 20.0),
                (13.5, 13.5, 20.0, 20.0),
            ] {
                painter.rect_stroke(
                    Rect::from_min_max(p(x0, y0), p(x1, y1)),
                    (1.0 / 24.0) * s,
                    stroke,
                    StrokeKind::Middle,
                );
            }
        }
        Icon::ChevronDown => {
            painter.add(Shape::line(
                vec![p(6.0, 9.5), p(12.0, 15.5), p(18.0, 9.5)],
                stroke,
            ));
        }
        Icon::Minus => {
            painter.line_segment([p(6.0, 12.0), p(18.0, 12.0)], stroke);
        }
        Icon::Close => {
            painter.line_segment([p(7.0, 7.0), p(17.0, 17.0)], stroke);
            painter.line_segment([p(17.0, 7.0), p(7.0, 17.0)], stroke);
        }
        Icon::Check => {
            painter.add(Shape::line(
                vec![p(5.0, 12.5), p(10.0, 17.5), p(19.0, 7.0)],
                stroke,
            ));
        }
    }
}

/// Paint a crisp minimal square app emblem (tilted Roblox-style block outline) without asset files.
pub fn paint_app_icon(painter: &egui::Painter, rect: Rect, accent: Color32, fg: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let outer = s * 0.44;
    let inner = s * 0.14;
    let angle = -0.26_f32;
    let rot = |dx: f32, dy: f32| {
        Pos2::new(
            c.x + dx * angle.cos() - dy * angle.sin(),
            c.y + dx * angle.sin() + dy * angle.cos(),
        )
    };
    let square = vec![
        rot(-outer, -outer),
        rot(outer, -outer),
        rot(outer, outer),
        rot(-outer, outer),
    ];
    painter.add(Shape::convex_polygon(square, accent, Stroke::NONE));
    let hole = vec![
        rot(-inner, -inner),
        rot(inner, -inner),
        rot(inner, inner),
        rot(-inner, inner),
    ];
    painter.add(Shape::convex_polygon(hole, fg, Stroke::NONE));
}

/// Apply the subtle non-interactive button motion overlay (`14/255` hover over `130ms`,
/// `22/255` press over `80ms`, `OutCubic`).
#[allow(clippy::too_many_arguments)]
pub fn paint_motion_overlay(
    ui: &Ui,
    id: Id,
    rect: Rect,
    rounding: u8,
    hovered: bool,
    pressed: bool,
    tint: Color32,
    smooth_animations: bool,
) {
    if !smooth_animations {
        if pressed {
            ui.painter()
                .rect_filled(rect, rounding, with_alpha(tint, 22));
        } else if hovered {
            ui.painter()
                .rect_filled(rect, rounding, with_alpha(tint, 14));
        }
        return;
    }

    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hov"), hovered, 0.13);
    let press_t = ui
        .ctx()
        .animate_bool_with_time(id.with("prs"), pressed, 0.08);
    let alpha = (ease_out_cubic(hover_t) * 14.0 + ease_out_cubic(press_t) * 8.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    if alpha > 0 {
        ui.painter()
            .rect_filled(rect, rounding, with_alpha(tint, alpha));
    }
}

/// Interactive flat matte button with vector icon, text label, and crisp `1px solid LINE` border.
#[allow(clippy::too_many_arguments)]
pub fn matte_button(
    ui: &mut Ui,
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
        Sense::click()
    } else {
        Sense::hover()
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
            StrokeKind::Inside,
        );
    }

    let font_id = FontId::proportional(font_size);
    let text_galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, text_color);
    let text_w = text_galley.size().x;
    let text_h = text_galley.size().y;

    let icon_sz = 16.0;
    let gap = if icon.is_some() && !label.is_empty() {
        6.0
    } else {
        0.0
    };
    let total_w = if icon.is_some() { icon_sz } else { 0.0 } + gap + text_w;

    let start_x = if left_aligned {
        rect.left() + 8.0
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

/// Split button matching the design spec: expanding left main segment (`12px` text + `16px` icon),
/// `24px`-wide right dropdown segment separated by `1px solid LINE` with a `9x9` downward arrow.
#[allow(clippy::too_many_arguments)]
pub fn split_button(
    ui: &mut Ui,
    width: f32,
    height: f32,
    palette: &ThemePalette,
    primary: bool,
    icon: Option<Icon>,
    label: &str,
    enabled: bool,
    smooth_animations: bool,
    id_salt: impl egui::AsIdSalt,
) -> (egui::Response, egui::Response) {
    let drop_w = 24.0;
    let h = height.max(28.0);
    let main_w = (width - drop_w).max(60.0);

    let (full_rect, _) = ui.allocate_exact_size(egui::vec2(main_w + drop_w, h), Sense::hover());
    let main_rect = Rect::from_min_size(full_rect.min, egui::vec2(main_w, h));
    let drop_rect = Rect::from_min_size(
        Pos2::new(full_rect.min.x + main_w, full_rect.min.y),
        egui::vec2(drop_w, h),
    );

    let base_id = ui.make_persistent_id(id_salt);
    let main_id = base_id.with("main");
    let drop_id = base_id.with("drop");

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let main_resp = ui.interact(main_rect, main_id, sense);
    let drop_resp = ui.interact(drop_rect, drop_id, Sense::click());

    let base_bg = if primary {
        palette.select
    } else {
        palette.input
    };
    let hover_bg = if primary {
        palette.hover
    } else {
        palette.select
    };
    let press_bg = palette.pressed;

    let main_bg = if !enabled {
        palette.input
    } else if main_resp.is_pointer_button_down_on() {
        press_bg
    } else if main_resp.hovered() {
        hover_bg
    } else {
        base_bg
    };

    let drop_bg = if drop_resp.is_pointer_button_down_on() {
        press_bg
    } else if drop_resp.hovered() {
        hover_bg
    } else {
        base_bg
    };

    ui.painter()
        .rect_filled(main_rect, ROUNDING_CONTROL, main_bg);
    ui.painter()
        .rect_filled(drop_rect, ROUNDING_CONTROL, drop_bg);

    paint_motion_overlay(
        ui,
        main_id,
        main_rect,
        ROUNDING_CONTROL,
        enabled && main_resp.hovered(),
        enabled && main_resp.is_pointer_button_down_on(),
        if primary {
            palette.accent
        } else {
            palette.text
        },
        smooth_animations,
    );
    paint_motion_overlay(
        ui,
        drop_id,
        drop_rect,
        ROUNDING_CONTROL,
        drop_resp.hovered(),
        drop_resp.is_pointer_button_down_on(),
        palette.text,
        smooth_animations,
    );

    // Crisp outer 1px solid LINE border + vertical separator between segments
    let border_color = if enabled && (main_resp.hovered() || drop_resp.hovered()) {
        palette.hover
    } else {
        palette.line
    };
    ui.painter().rect_stroke(
        full_rect,
        ROUNDING_CONTROL,
        Stroke::new(1.0, border_color),
        StrokeKind::Inside,
    );
    ui.painter().line_segment(
        [
            Pos2::new(drop_rect.left(), full_rect.top() + 1.0),
            Pos2::new(drop_rect.left(), full_rect.bottom() - 1.0),
        ],
        Stroke::new(1.0, palette.line),
    );

    // Focus/accent hairline on primary hover
    if primary && enabled && main_resp.hovered() {
        ui.painter().rect_stroke(
            main_rect,
            ROUNDING_CONTROL,
            Stroke::new(1.0, palette.accent),
            StrokeKind::Inside,
        );
    }

    let fg = if enabled { palette.text } else { palette.muted };
    let icon_fg = if !enabled {
        palette.line
    } else if main_resp.hovered() || primary {
        palette.text
    } else {
        palette.muted
    };

    let font = FontId::proportional(FONT_TITLE_BAR);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let icon_sz = 16.0;
    let gap = if icon.is_some() && !label.is_empty() {
        6.0
    } else {
        0.0
    };
    let content_w = if icon.is_some() { icon_sz } else { 0.0 } + gap + galley.size().x;
    let start_x = main_rect.center().x - content_w * 0.5;

    if let Some(ic) = icon {
        let ir = Rect::from_center_size(
            Pos2::new(start_x + icon_sz * 0.5, main_rect.center().y),
            Vec2::splat(icon_sz),
        );
        paint(ui.painter(), ir, ic, icon_fg);
    }
    let tx = start_x + if icon.is_some() { icon_sz + gap } else { 0.0 };
    ui.painter().galley(
        Pos2::new(tx, main_rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    // 9x9 downward triangle in right segment
    let arrow_rect = Rect::from_center_size(drop_rect.center(), Vec2::splat(9.0));
    paint(
        ui.painter(),
        arrow_rect,
        Icon::ChevronDown,
        if drop_resp.hovered() {
            palette.text
        } else {
            palette.muted
        },
    );

    (main_resp, drop_resp)
}

/// Render a `9px` bold uppercase subsection header (`WINDOW`, `THEME LIBRARY`, etc.).
pub fn section_kicker(ui: &mut Ui, label: &str, palette: &ThemePalette) {
    ui.label(
        egui::RichText::new(label.to_ascii_uppercase())
            .size(FONT_MICRO)
            .strong()
            .color(palette.muted),
    );
}

/// Sharp `13x13` square checkbox matching the exact spec (`INPUT` bg, `1px solid LINE`,
/// checked fills with `ACCENT_BRIGHT`, `6px` gap to label).
pub fn sharp_checkbox(
    ui: &mut Ui,
    checked: &mut bool,
    label: &str,
    palette: &ThemePalette,
    bold: bool,
    font_size: f32,
) -> egui::Response {
    let font = FontId::proportional(font_size);
    let text_color = palette.text;
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color);
    let h = galley.size().y.max(18.0);
    let w = 13.0 + 6.0 + galley.size().x + 2.0;

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
    if resp.clicked() {
        *checked = !*checked;
    }

    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 6.5, rect.center().y),
        Vec2::splat(13.0),
    );
    if *checked {
        ui.painter()
            .rect_filled(box_rect, ROUNDING_CONTROL, palette.accent_bright);
        ui.painter().rect_stroke(
            box_rect,
            ROUNDING_CONTROL,
            Stroke::new(1.0, palette.accent_bright),
            StrokeKind::Inside,
        );
        paint(
            ui.painter(),
            box_rect.shrink(1.5),
            Icon::Check,
            palette.on_accent_token,
        );
    } else {
        ui.painter()
            .rect_filled(box_rect, ROUNDING_CONTROL, palette.input);
        let stroke_c = if resp.hovered() {
            palette.accent
        } else {
            palette.line
        };
        ui.painter().rect_stroke(
            box_rect,
            ROUNDING_CONTROL,
            Stroke::new(1.0, stroke_c),
            StrokeKind::Inside,
        );
    }

    let text_pos = Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, text_color);
    if bold {
        let g2 = ui.painter().layout_no_wrap(
            label.to_owned(),
            FontId::proportional(font_size),
            text_color,
        );
        ui.painter()
            .galley(Pos2::new(text_pos.x + 0.45, text_pos.y), g2, text_color);
    }
    resp
}

/// Circular `13x13` (`7px` radius) radio button indicator matching the design spec.
pub fn sharp_radio(
    ui: &mut Ui,
    selected: bool,
    label: &str,
    palette: &ThemePalette,
) -> egui::Response {
    let font = FontId::proportional(FONT_BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette.text);
    let h = galley.size().y.max(18.0);
    let w = 13.0 + 6.0 + galley.size().x + 2.0;

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
    let center = Pos2::new(rect.left() + 6.5, rect.center().y);
    let r = ROUNDING_RADIO as f32 - 0.5;

    ui.painter().circle_filled(center, r, palette.input);
    let outline = if selected {
        palette.accent_bright
    } else if resp.hovered() {
        palette.accent
    } else {
        palette.line
    };
    ui.painter()
        .circle_stroke(center, r, Stroke::new(1.0, outline));
    if selected {
        ui.painter()
            .circle_filled(center, r - 3.0, palette.accent_bright);
    }

    ui.painter().galley(
        Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5),
        galley,
        palette.text,
    );
    resp
}

/// Left sidebar navigation tab (`min-height: 28px`, `padding: 2px 8px`, `12px`,
/// checked: `RAISED` bg, `1px solid HOVER`, `TEXT` bold, `ACCENT_TEXT` icon).
#[allow(clippy::too_many_arguments)]
pub fn nav_tab_button(
    ui: &mut Ui,
    width: f32,
    icon: Icon,
    label: &str,
    active: bool,
    palette: &ThemePalette,
    smooth_animations: bool,
    id: Id,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::click_and_drag());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();

    let (bg, border, text_c, icon_c) = if active {
        (
            palette.raised,
            palette.hover,
            palette.text,
            palette.accent_text,
        )
    } else if hovered {
        (palette.input, palette.line, palette.text, palette.text)
    } else {
        (
            Color32::TRANSPARENT,
            Color32::TRANSPARENT,
            palette.muted,
            palette.muted,
        )
    };

    if bg.a() > 0 {
        ui.painter().rect_filled(rect, ROUNDING_CONTROL, bg);
    }
    paint_motion_overlay(
        ui,
        id,
        rect,
        ROUNDING_CONTROL,
        hovered,
        pressed,
        palette.text,
        smooth_animations,
    );
    if border.a() > 0 {
        ui.painter().rect_stroke(
            rect,
            ROUNDING_CONTROL,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 16.0, rect.center().y),
        Vec2::splat(16.0),
    );
    paint(ui.painter(), icon_rect, icon, icon_c);

    let font = FontId::proportional(FONT_TITLE_BAR);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text_c);
    let pos = Pos2::new(rect.left() + 30.0, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(pos, galley, text_c);
    if active {
        // Subtle faux-semibold stroke offset for active nav tab readability without bundled bold fonts.
        let g2 = ui.painter().layout_no_wrap(
            label.to_owned(),
            FontId::proportional(FONT_TITLE_BAR),
            text_c,
        );
        ui.painter()
            .galley(Pos2::new(pos.x + 0.45, pos.y), g2, text_c);
    }

    resp
}

/// Group filter pill tab (`20px` height, `3px` radius, `0 8px` padding, `10px` font).
pub fn group_pill_tab(
    ui: &mut Ui,
    label: &str,
    active: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let fg = if active { palette.text } else { palette.muted };
    let font = FontId::proportional(10.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let w = (galley.size().x + 16.0).max(24.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 20.0), Sense::click());
    let hovered = resp.hovered();
    let (bg, border, text_c) = if active || hovered {
        (palette.raised, palette.hover, palette.text)
    } else {
        (Color32::TRANSPARENT, Color32::TRANSPARENT, palette.muted)
    };
    if bg.a() > 0 {
        ui.painter().rect_filled(rect, CornerRadius::same(3), bg);
    }
    if border.a() > 0 {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.0),
        text_c,
    );
    resp
}
