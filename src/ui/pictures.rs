//! Pictures, scaled once to their exact size on the screen.

use egui::{Color32, ColorImage, Context, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use image::RgbaImage;
use image::imageops::{FilterType, crop_imm, resize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Square,
    Circle,
    /// Round corners with this radius, in points.
    Rounded(u8),
}

/// A picture in the sizes it was painted in, oldest first. Nothing when it could not be loaded.
type Sizes = Vec<(([usize; 2], Shape), Option<TextureHandle>)>;

/// Several windows can show a picture in their own size. While one is resized every step needs another one, and without
/// a limit all of them would stay.
const MOST_SIZES: usize = 4;

/// Paints a picture that fills `rect`. `load` is only called when it is not known yet.
/// Returns whether there is a picture.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    key: impl egui::AsIdSalt,
    shape: Shape,
    load: impl FnOnce() -> Option<RgbaImage>,
) -> bool {
    let scale = painter.ctx().pixels_per_point();
    let size = [rect.width(), rect.height()].map(|side| (side * scale).round().max(1.0) as usize);
    let id = slot(key);
    let mut known = painter.ctx().data(|data| data.get_temp::<Sizes>(id)).unwrap_or_default();
    let found = known.iter().find(|(known, _)| *known == (size, shape)).map(|(_, texture)| texture.clone());
    let texture = found.unwrap_or_else(|| {
        let texture = load().map(|image| {
            let radius = match shape {
                Shape::Square => 0.0,
                Shape::Circle => size[0].min(size[1]) as f32 / 2.0,
                Shape::Rounded(radius) => f32::from(radius) * scale,
            };
            let pixels = fit(&image, size, radius);
            painter.ctx().load_texture("picture", pixels, TextureOptions::NEAREST)
        });
        if known.len() == MOST_SIZES {
            known.remove(0);
        }
        known.push(((size, shape), texture.clone()));
        painter.ctx().data_mut(|data| data.insert_temp(id, known));
        texture
    });
    let Some(texture) = texture else { return false };
    let snap = |v: f32| (v * scale).round() / scale;
    let area = Rect::from_min_size(
        pos2(snap(rect.min.x), snap(rect.min.y)),
        egui::vec2(size[0] as f32 / scale, size[1] as f32 / scale),
    );
    painter.image(texture.id(), area, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    true
}

fn slot(key: impl egui::AsIdSalt) -> Id {
    Id::unique("picture").with(key)
}

/// Reads a picture file of any supported kind.
pub fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    image::load_from_memory(bytes).ok().map(|image| image.to_rgba8())
}

/// Scales so the whole area is covered and cuts what does not fit, and the corners.
fn fit(image: &RgbaImage, [width, height]: [usize; 2], radius: f32) -> ColorImage {
    let (w, h) = (image.width().max(1) as f32, image.height().max(1) as f32);
    let zoom = (width as f32 / w).max(height as f32 / h);
    let part = ((width as f32 / zoom).round().max(1.0) as u32, (height as f32 / zoom).round().max(1.0) as u32);
    let left = (image.width().saturating_sub(part.0)) / 2;
    let top = (image.height().saturating_sub(part.1)) / 2;
    let part = crop_imm(image, left, top, part.0, part.1).to_image();
    let scaled = resize(&premultiplied(part), width as u32, height as u32, FilterType::Triangle);
    let center = (width as f32 / 2.0, height as f32 / 2.0);
    let pixels = scaled.enumerate_pixels().map(|(x, y, pixel)| {
        let [r, g, b, a] = pixel.0;
        let color = Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a);
        if radius == 0.0 {
            return color;
        }
        // How far it is in the corner, from the middle of the circle the corner belongs to.
        let side = |at: u32, center: f32| ((at as f32 + 0.5 - center).abs() - (center - radius)).max(0.0);
        let (dx, dy) = (side(x, center.0), side(y, center.1));
        color.gamma_multiply((radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0))
    });
    ColorImage::new([width, height], pixels.collect())
}

fn premultiplied(mut image: RgbaImage) -> RgbaImage {
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel.0[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    image
}

/// The logo of the program, used for windows and the notification area.
pub fn app_icon() -> Option<RgbaImage> {
    decode(include_bytes!("../../assets/icon.png"))
}

pub fn discord_logo() -> Option<RgbaImage> {
    decode(include_bytes!("../../assets/discordlogo.png"))
}

/// Forgets every picture, for example when their files were deleted.
pub fn forget_all(ctx: &Context) {
    ctx.data_mut(|data| data.remove_by_type::<Sizes>());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_few_sizes_of_a_picture_are_kept() {
        let ctx = Context::default();
        let painter = Painter::new(ctx.clone(), egui::LayerId::background(), Rect::EVERYTHING);
        let loaded = std::cell::Cell::new(0);
        let show = |side: f32| {
            let load = || {
                loaded.set(loaded.get() + 1);
                Some(RgbaImage::new(2, 2))
            };
            assert!(paint(&painter, Rect::from_min_size(Pos2::ZERO, egui::vec2(side, side)), "a", Shape::Square, load));
        };
        for side in 1..=20 {
            show(side as f32);
        }
        let kept = ctx.data(|data| data.get_temp::<Sizes>(slot("a"))).unwrap();
        assert_eq!((loaded.get(), kept.len()), (20, MOST_SIZES));
        // The newest ones are not loaded again.
        show(20.0);
        show(17.0);
        assert_eq!(loaded.get(), 20);
    }
}
