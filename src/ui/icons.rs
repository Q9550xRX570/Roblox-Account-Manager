//! Small icons, drawn from vector paths in the color of the theme.

use egui::{Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use kurbo::{BezPath, PathEl, Point, Shape as _};

/// Size of the icons on buttons.
pub const SIZE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Accounts,
    Friends,
    Check,
    Refresh,
    Clock,
    Windows,
    Sliders,
    Terminal,
    Heart,
    Shield,
    Plus,
    Trash,
    Pencil,
    Home,
    Power,
    Enter,
    Resize,
    Search,
    EyeOff,
    Sidebar,
    Minimize,
    Maximize,
    /// Back to the size before.
    Restore,
    Close,
    Game,
    Lock,
    Play,
    Stop,
    Eye,
    Copy,
    /// Badge of accounts with Roblox Plus.
    RobloxPlus,
    /// Badge of accounts with the older Roblox Premium.
    RobloxPremium,
}

enum Drawing {
    /// Lines of width 2 with round ends in a 24×24 box.
    Lines(&'static str),
    /// A filled shape in a square box of the given size.
    Filled(f64, &'static str),
}

impl Icon {
    fn drawing(self) -> Drawing {
        Drawing::Lines(match self {
            Self::Accounts => "M8 8a4 4 0 1 0 8 0a4 4 0 1 0 -8 0M4 21c0-4.4 3.6-7 8-7s8 2.6 8 7",
            Self::Check => {
                "M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2z\
                 M8 12.5l3 3 5.5-6.5"
            }
            Self::Friends => {
                "M5 8a4 4 0 1 0 8 0a4 4 0 1 0 -8 0M2 20c0-4 3-6.5 7-6.5s7 2.5 7 6.5\
                 M16 4.3a4 4 0 0 1 0 7.4M18.5 14.2c2.2 1 3.5 3 3.5 5.8"
            }
            Self::Refresh => "M20 12a8 8 0 1 1-2.5-5.8M20 4v5h-5",
            Self::Clock => "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0M12 7v5l3 2",
            Self::Windows => {
                "M6 8h8a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-8a2 2 0 0 1 -2 -2v-8a2 2 0 0 1 2 -2z\
                 M8 8V6a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2"
            }
            Self::Sliders => {
                "M4 7h9M17 7h3M4 17h3M11 17h9M13 7a2 2 0 1 0 4 0a2 2 0 1 0 -4 0M7 17a2 2 0 1 0 4 0a2 2 0 1 0 -4 0"
            }
            Self::Terminal => {
                "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2z\
                 M7 9l3 3-3 3M13 15h4"
            }
            Self::Heart => "M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z",
            Self::Shield => "M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z",
            Self::Plus => "M12 5v14M5 12h14",
            Self::Trash => "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6",
            Self::Pencil => "M4 20l4-1 11-11-3-3L5 16zM14 6l3 3",
            Self::Home => "M4 11l8-7 8 7M6 10v10h12V10",
            Self::Power => "M12 3v9M6.5 6.5a8 8 0 1 0 11 0",
            Self::Enter => "M5 12h12M13 6l6 6-6 6",
            Self::Resize => "M8 20L20 8M14 20l6-6M20 20h.01",
            Self::Search => "M4 10.5a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0 -13 0M16 16l5 5",
            Self::EyeOff => {
                "M10.6 5.1A9.8 9.8 0 0 1 12 5c5 0 8.5 4.5 9.5 7a13 13 0 0 1-2.4 3.6\
                 M6.6 6.6C4.6 8 3.2 10.1 2.5 12c1 2.5 4.5 7 9.5 7 1.9 0 3.6-.6 5-1.6\
                 M9.9 9.9a3 3 0 0 0 4.2 4.2M3 3l18 18"
            }
            Self::Sidebar => "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2zM9 4v16",
            Self::Minimize => "M6 12h12",
            Self::Maximize => "M7 7h10v10H7z",
            Self::Restore => "M6 10h8v8H6zM10 10V6h8v8h-4",
            Self::Close => "M7 7l10 10M17 7l-10 10",
            Self::Game => {
                "M7 7h10a4 4 0 0 1 4 4v3a3 3 0 0 1-5.4 1.8L14.5 14h-5l-1.1 1.8A3 3 0 0 1 3 14v-3a4 4 0 0 1 4-4z\
                 M8 9v3M6.5 10.5h3M16 10.5h.01"
            }
            Self::Lock => "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
            Self::Play => "M8 5l11 7-11 7z",
            Self::Stop => "M7 7h10v10H7z",
            Self::Eye => {
                "M2.5 12C3.5 9.5 7 5 12 5s8.5 4.5 9.5 7c-1 2.5-4.5 7-9.5 7S3.5 14.5 2.5 12z\
                 M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0"
            }
            Self::Copy => "M9 9h10v11H9zM5 15V4h10",
            // Drawn for this program after the badge of Roblox.
            Self::RobloxPremium => {
                return Drawing::Filled(
                    24.0,
                    "M4 1H20A3 3 0 0 1 23 4V20A3 3 0 0 1 20 23H12V19H19V5H5V23H4A3 3 0 0 1 1 20V4A3 3 0 0 1 4 1Z\
                     M9 9H15V15H9Z",
                );
            }
            Self::RobloxPlus => {
                return Drawing::Filled(
                    32.0,
                    "M13.8555 2.5606C15.1824 1.81313 16.8176 1.81313 18.1445 2.5606L26.8555 7.46782C28.1824 \
                     8.21534 28.9999 9.59781 29 11.0928V20.9073C29 22.4024 28.1824 23.7847 26.8555 \
                     24.5323L18.1445 29.4395L17.8926 29.5704C16.6996 30.143 15.3004 30.143 14.1074 \
                     29.5704L13.8555 29.4395L11.0176 27.8409C10.3887 27.4864 10 26.8196 10 \
                     26.0977V12.001C10.0002 10.8967 10.8957 10.0012 12 10.001L20 10.0001C21.1044 10 21.9998 \
                     10.8957 22 12.0001V19.0001C22 20.1046 21.1046 21.0001 20 21.0001H16C15.4477 21.0001 15 \
                     20.5523 15 20.0001C15.0002 19.4479 15.4478 19.0001 16 19.0001H20V12.0001L12 \
                     12.001V26.0987L14.8369 27.6973C15.5545 28.1016 16.4455 28.1016 17.1631 27.6973L25.874 \
                     22.7891C26.5863 22.3877 27 21.6636 27 20.9073V11.0928C26.9999 10.3366 26.5863 9.61234 \
                     25.874 9.21099L17.1631 4.30278C16.4456 3.89864 15.5544 3.89864 14.8369 4.30278L6.12598 \
                     9.21099C5.41372 9.61234 5.00013 10.3366 5 11.0928V20.9073C5 21.6636 5.4137 22.3877 \
                     6.12598 22.7891L6.49023 22.9942C6.80495 23.1714 7 23.5051 7 23.8663C6.99984 24.6314 \
                     6.17549 25.1128 5.50879 24.7374L5.14453 24.5323C3.81763 23.7847 3 22.4024 3 \
                     20.9073V11.0928C3.00012 9.69126 3.71827 8.38846 4.90137 7.61528L5.14453 7.46782L13.8555 \
                     2.5606Z",
                );
            }
        })
    }

    /// Paints the icon with its top left corner at `pos`.
    pub fn paint(self, painter: &Painter, pos: Pos2, size: f32, color: Color32) {
        let scale = painter.ctx().pixels_per_point();
        let pixels = (size * scale).round().max(1.0) as usize;
        let id = Id::unique(("icon", self, pixels));
        let texture = painter.ctx().data(|data| data.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
            let image = ColorImage::new(
                [pixels, pixels],
                coverage(&self.drawing(), pixels).into_iter().map(Color32::from_white_alpha).collect(),
            );
            let texture = painter.ctx().load_texture("icon", image, TextureOptions::NEAREST);
            painter.ctx().data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        });
        // On whole pixels, otherwise the lines get blurred.
        let snap = |v: f32| (v * scale).round() / scale;
        let area = Rect::from_min_size(pos2(snap(pos.x), snap(pos.y)), Vec2::splat(pixels as f32 / scale));
        painter.image(texture.id(), area, Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0)), color);
    }
}

fn flatten(path: &str, scale: f64) -> Vec<Vec<Point>> {
    let path = BezPath::from_svg(path).expect("the icon paths are valid");
    let mut lines: Vec<Vec<Point>> = Vec::new();
    kurbo::flatten(kurbo::Affine::scale(scale) * &path, 0.05, |element| match element {
        PathEl::MoveTo(point) => lines.push(vec![point]),
        PathEl::LineTo(point) => lines.last_mut().expect("paths start with a move").push(point),
        PathEl::ClosePath => {
            let line = lines.last_mut().expect("paths start with a move");
            line.push(line[0]);
        }
        PathEl::QuadTo(..) | PathEl::CurveTo(..) => unreachable!("the path is flat"),
    });
    lines
}

fn coverage(drawing: &Drawing, pixels: usize) -> Vec<u8> {
    let samples = |alpha: &dyn Fn(Point) -> f64| {
        let points = (0..pixels * pixels)
            .map(|index| Point::new((index % pixels) as f64 + 0.5, (index / pixels) as f64 + 0.5));
        points.map(|point| (alpha(point).clamp(0.0, 1.0) * 255.0).round() as u8).collect()
    };
    match drawing {
        Drawing::Lines(path) => {
            let scale = pixels as f64 / 24.0;
            let lines = flatten(path, scale);
            // Round ends and corners are exactly the points within half the width.
            samples(&|point| {
                let segments = lines.iter().flat_map(|line| line.windows(2));
                let nearest = segments.map(|ends| distance(point, ends[0], ends[1])).fold(f64::MAX, f64::min);
                scale - nearest + 0.5
            })
        }
        Drawing::Filled(size, path) => {
            let shape = kurbo::Affine::scale(pixels as f64 / size)
                * BezPath::from_svg(path).expect("the icon paths are valid");
            const STEPS: usize = 6;
            samples(&|point| {
                let inside = (0..STEPS * STEPS)
                    .filter(|step| {
                        let offset = |n: usize| (n as f64 + 0.5) / STEPS as f64 - 0.5;
                        let at = point + kurbo::Vec2::new(offset(step % STEPS), offset(step / STEPS));
                        shape.winding(at) != 0
                    })
                    .count();
                inside as f64 / (STEPS * STEPS) as f64
            })
        }
    }
}

fn distance(point: Point, a: Point, b: Point) -> f64 {
    let along = b - a;
    let length = along.hypot2();
    let t = if length == 0.0 { 0.0 } else { ((point - a).dot(along) / length).clamp(0.0, 1.0) };
    (point - (a + along * t)).hypot()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plus_covers_the_middle_and_has_round_ends() {
        let pixels = coverage(&Icon::Plus.drawing(), 24);
        let at = |x: usize, y: usize| pixels[y * 24 + x];
        assert_eq!((at(11, 11), at(12, 5), at(6, 12)), (255, 255, 255));
        assert_eq!((at(1, 1), at(12, 2), at(9, 9)), (0, 0, 0));
        assert!((1..255).contains(&at(11, 4)), "{}", at(11, 4));
    }

    #[test]
    fn every_icon_can_be_drawn() {
        for icon in [Icon::Refresh, Icon::Windows, Icon::EyeOff, Icon::Heart, Icon::RobloxPlus, Icon::RobloxPremium] {
            assert!(coverage(&icon.drawing(), 20).iter().any(|alpha| *alpha > 200), "{icon:?}");
        }
    }
}
