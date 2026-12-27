//! ClearType style text.
//!
//! egui lays text out and draws it with one coverage value per pixel. Windows draws
//! interface text with one value per red, green and blue stripe, which looks sharper
//! at the small sizes used here. This module takes the finished layout and paints
//! the letters the way Windows does: vertical hinting, three samples per pixel, the
//! ClearType filter and gamma corrected blending. Characters the interface fonts do
//! not have (emoji, CJK and so on) are left to egui.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, FontFamily};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{
    DrawSettings, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target,
};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use super::fonts::PaintedFont;

/// How the display wants text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Smoothing {
    /// Stripes ordered red, green, blue.
    Rgb,
    /// Stripes ordered blue, green, red.
    Bgr,
    /// One value for the whole pixel (ClearType is off).
    Gray,
}

/// Coverage of one letter, per color stripe.
pub struct Bitmap {
    /// Offset of the first column from the pen position.
    pub left: i32,
    /// Offset of the first row from the baseline, up is negative.
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<[u8; 3]>,
}

struct Face {
    data: egui::FontData,
    /// How far the letters lean to the right, per pixel of height.
    slant: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    face: u16,
    glyph: u32,
    size: u32,
    bin: u8,
}

pub struct GlyphPainter {
    faces: Vec<Face>,
    families: HashMap<FontFamily, u16>,
    hinters: HashMap<(u16, u32), Option<HintingInstance>>,
    letters: HashMap<(u16, char, u32), Option<(GlyphId, f32)>>,
    cache: HashMap<Key, Arc<Bitmap>>,
    smoothing: Smoothing,
    to_linear: [f32; 256],
    from_linear: Vec<u8>,
}

/// Enough for every size used by the interface, reset when a user types a lot of
/// different characters.
const MAX_CACHED: usize = 6000;

impl GlyphPainter {
    pub fn new(fonts: Vec<PaintedFont>, smoothing: Smoothing, gamma: f32) -> Self {
        let mut faces = Vec::new();
        let mut families = HashMap::new();
        for font in fonts {
            families.insert(font.family, faces.len() as u16);
            faces.push(Face {
                data: font.data,
                slant: if font.slanted { 0.2 } else { 0.0 },
            });
        }
        let to_linear = std::array::from_fn(|n| (n as f32 / 255.0).powf(gamma));
        let from_linear = (0..=4096u32)
            .map(|n| ((n as f32 / 4096.0).powf(1.0 / gamma) * 255.0).round() as u8)
            .collect();
        Self {
            faces,
            families,
            hinters: HashMap::new(),
            letters: HashMap::new(),
            cache: HashMap::new(),
            smoothing,
            to_linear,
            from_linear,
        }
    }

    pub fn face_of(&self, family: &FontFamily) -> Option<u16> {
        self.families.get(family).copied()
    }

    /// Glyph and advance (in pixels) of a character, if the face has it.
    pub fn letter(&mut self, face: u16, chr: char, size: f32) -> Option<(GlyphId, f32)> {
        let data = &self.faces[face as usize].data;
        *self
            .letters
            .entry((face, chr, size.to_bits()))
            .or_insert_with(|| {
                let font = FontRef::from_index(data.bytes(), data.index).ok()?;
                let glyph = font.charmap().map(chr)?;
                let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
                Some((glyph, metrics.advance_width(glyph)?))
            })
    }

    /// The letter at a fractional pen position. Returns the bitmap and the whole pixel.
    pub fn bitmap(&mut self, face: u16, glyph: GlyphId, size: f32, x: f32) -> (Arc<Bitmap>, i32) {
        let quarter = (x * 4.0).round() as i32;
        let (whole, bin) = (quarter.div_euclid(4), quarter.rem_euclid(4) as u8);
        let key = Key {
            face,
            glyph: glyph.to_u32(),
            size: size.to_bits(),
            bin,
        };
        if let Some(bitmap) = self.cache.get(&key) {
            return (bitmap.clone(), whole);
        }
        if self.cache.len() > MAX_CACHED {
            self.cache.clear();
        }
        let bitmap = Arc::new(self.rasterize(face, glyph, size, f32::from(bin) / 4.0));
        self.cache.insert(key, bitmap.clone());
        (bitmap, whole)
    }

    fn rasterize(&mut self, face: u16, glyph: GlyphId, size: f32, shift: f32) -> Bitmap {
        let empty = Bitmap {
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            coverage: Vec::new(),
        };
        let Face { data, slant } = &self.faces[face as usize];
        let Ok(font) = FontRef::from_index(data.bytes(), data.index) else {
            return empty;
        };
        let outlines = font.outline_glyphs();
        let Some(outline) = outlines.get(glyph) else {
            return empty;
        };

        let hinter = self
            .hinters
            .entry((face, size.to_bits()))
            .or_insert_with(|| {
                HintingInstance::new(
                    &outlines,
                    Size::new(size),
                    LocationRef::default(),
                    HintingOptions {
                        engine: Default::default(),
                        target: Target::Smooth {
                            mode: SmoothMode::Lcd,
                            symmetric_rendering: false,
                            preserve_linear_metrics: true,
                        },
                    },
                )
                .ok()
            });
        let mut path = Path::default();
        let hinted = hinter.as_ref().is_some_and(|h| {
            outline
                .draw(DrawSettings::hinted(h, false), &mut path)
                .is_ok()
        });
        if !hinted {
            path = Path::default();
            let settings = DrawSettings::unhinted(Size::new(size), LocationRef::default());
            if outline.draw(settings, &mut path).is_err() {
                return empty;
            }
        }
        path.lean(*slant);
        path.rasterize(shift, self.smoothing)
    }

    /// Blends one stripe value. `alpha` is the coverage times the text opacity.
    #[inline(always)]
    fn channel(&self, below: u32, text: u8, alpha: f32) -> u32 {
        let below = self.to_linear[below as usize];
        let text = self.to_linear[text as usize];
        let mixed = below + (text - below) * alpha;
        u32::from(self.from_linear[(mixed * 4096.0 + 0.5) as usize])
    }

    #[inline(always)]
    pub fn blend(&self, below: u32, color: Color32, opacity: f32, coverage: [u8; 3]) -> u32 {
        let [r, g, b, _] = color.to_array();
        let a = |n: usize| f32::from(coverage[n]) * opacity;
        (self.channel((below >> 16) & 255, r, a(0)) << 16)
            | (self.channel((below >> 8) & 255, g, a(1)) << 8)
            | self.channel(below & 255, b, a(2))
    }
}

/// An outline flattened to lines, in pixels with y pointing down.
#[derive(Default)]
struct Path {
    lines: Vec<([f32; 2], [f32; 2])>,
    start: [f32; 2],
    at: [f32; 2],
}

impl Path {
    fn line(&mut self, to: [f32; 2]) {
        if self.at != to {
            self.lines.push((self.at, to));
        }
        self.at = to;
    }
}

impl OutlinePen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = [x, -y];
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line([x, -y]);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (a, c, b) = (self.at, [cx, -cy], [x, -y]);
        for step in 1..=8 {
            let t = step as f32 / 8.0;
            let s = 1.0 - t;
            let mix = |n: usize| s * s * a[n] + 2.0 * s * t * c[n] + t * t * b[n];
            self.line([mix(0), mix(1)]);
        }
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, c, d, b) = (self.at, [ax, -ay], [bx, -by], [x, -y]);
        for step in 1..=12 {
            let t = step as f32 / 12.0;
            let s = 1.0 - t;
            let mix = |n: usize| {
                s * s * s * a[n]
                    + 3.0 * s * s * t * c[n]
                    + 3.0 * s * t * t * d[n]
                    + t * t * t * b[n]
            };
            self.line([mix(0), mix(1)]);
        }
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

impl Path {
    fn lean(&mut self, slant: f32) {
        self.close();
        for (a, b) in &mut self.lines {
            a[0] -= a[1] * slant;
            b[0] -= b[1] * slant;
        }
        self.start = [0.0; 2];
        self.at = [0.0; 2];
    }

    fn rasterize(mut self, shift: f32, smoothing: Smoothing) -> Bitmap {
        self.close();
        let mut min = [f32::MAX; 2];
        let mut max = [f32::MIN; 2];
        for (a, b) in &self.lines {
            for point in [a, b] {
                for n in 0..2 {
                    min[n] = min[n].min(point[n]);
                    max[n] = max[n].max(point[n]);
                }
            }
        }
        if self.lines.is_empty() || min[0] > max[0] {
            return Bitmap {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                coverage: Vec::new(),
            };
        }
        // One extra pixel on both sides for the filter.
        let left = (min[0] + shift).floor() as i32 - 1;
        let right = (max[0] + shift).ceil() as i32 + 1;
        let top = min[1].floor() as i32;
        let bottom = max[1].ceil() as i32;
        let (width, height) = ((right - left) as usize, (bottom - top).max(1) as usize);

        let mut area = Coverage::new(width * 3, height);
        for (a, b) in &self.lines {
            let map = |p: &[f32; 2]| [(p[0] + shift - left as f32) * 3.0, p[1] - top as f32];
            area.line(map(a), map(b));
        }
        let samples = area.finish();

        let stride = width * 3;
        let mut coverage = vec![[0u8; 3]; width * height];
        for y in 0..height {
            let line = &samples[y * stride..(y + 1) * stride];
            let at = |n: i32| {
                if n < 0 || n as usize >= stride {
                    0.0
                } else {
                    line[n as usize]
                }
            };
            for x in 0..width {
                let stripe = |n: i32| {
                    let c = x as i32 * 3 + n;
                    (at(c - 2) + 2.0 * at(c - 1) + 3.0 * at(c) + 2.0 * at(c + 1) + at(c + 2)) / 9.0
                };
                let byte = |v: f32| (v * 255.0 + 0.5) as u8;
                coverage[y * width + x] = match smoothing {
                    Smoothing::Rgb => [byte(stripe(0)), byte(stripe(1)), byte(stripe(2))],
                    Smoothing::Bgr => [byte(stripe(2)), byte(stripe(1)), byte(stripe(0))],
                    Smoothing::Gray => {
                        let c = x as i32 * 3;
                        [byte((at(c) + at(c + 1) + at(c + 2)) / 3.0); 3]
                    }
                };
            }
        }
        Bitmap {
            left,
            top,
            width,
            height,
            coverage,
        }
    }
}

/// Exact area coverage, accumulated from the signed area right of every line.
struct Coverage {
    width: usize,
    height: usize,
    cells: Vec<f32>,
}

impl Coverage {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec![0.0; (width + 2) * height],
        }
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2]) {
        if a[1] == b[1] {
            return;
        }
        let (direction, a, b) = if a[1] < b[1] {
            (1.0, a, b)
        } else {
            (-1.0, b, a)
        };
        let slope = (b[0] - a[0]) / (b[1] - a[1]);
        let stride = self.width + 2;
        let limit = self.width as f32;
        let mut x = a[0];
        let first = a[1].max(0.0) as usize;
        let last = (b[1].ceil() as usize).min(self.height);
        for y in first..last {
            let cells = &mut self.cells[y * stride..(y + 1) * stride];
            let dy = ((y + 1) as f32).min(b[1]) - (y as f32).max(a[1]);
            let next = x + slope * dy;
            let amount = direction * dy;
            let (x0, x1) = if x < next { (x, next) } else { (next, x) };
            let (x0, x1) = (x0.clamp(0.0, limit), x1.clamp(0.0, limit));
            let first_cell = x0.floor();
            let start = first_cell as usize;
            let end_cell = x1.ceil();
            let end = end_cell as usize;
            if end <= start + 1 {
                let middle = 0.5 * (x0 + x1) - first_cell;
                cells[start] += amount * (1.0 - middle);
                cells[start + 1] += amount * middle;
            } else {
                let s = 1.0 / (x1 - x0);
                let from = x0 - first_cell;
                let head = 0.5 * s * (1.0 - from) * (1.0 - from);
                let to = x1 - end_cell + 1.0;
                let tail = 0.5 * s * to * to;
                cells[start] += amount * head;
                if end == start + 2 {
                    cells[start + 1] += amount * (1.0 - head - tail);
                } else {
                    let second = s * (1.5 - from);
                    cells[start + 1] += amount * (second - head);
                    for cell in &mut cells[start + 2..end - 1] {
                        *cell += amount * s;
                    }
                    let before = second + (end - start - 3) as f32 * s;
                    cells[end - 1] += amount * (1.0 - before - tail);
                }
                cells[end] += amount * tail;
            }
            x = next;
        }
    }

    fn finish(self) -> Vec<f32> {
        let stride = self.width + 2;
        let mut out = Vec::with_capacity(self.width * self.height);
        for y in 0..self.height {
            let mut sum = 0.0f32;
            for cell in &self.cells[y * stride..y * stride + self.width] {
                sum += cell;
                out.push(sum.abs().min(1.0));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
        let mut path = Path::default();
        path.move_to(x0, -y0);
        path.line_to(x1, -y0);
        path.line_to(x1, -y1);
        path.line_to(x0, -y1);
        path.close();
        path
    }

    #[test]
    fn covered_area_is_exact() {
        let bitmap = square(1.25, 2.0, 4.75, 5.5).rasterize(0.0, Smoothing::Gray);
        let total: f32 = bitmap
            .coverage
            .iter()
            .map(|c| f32::from(c[1]) / 255.0)
            .sum();
        assert!((total - 3.5 * 3.5).abs() < 0.05, "{total}");
    }

    #[test]
    fn stripes_keep_the_total_weight() {
        let bitmap = square(1.0, 0.0, 2.0, 4.0).rasterize(0.0, Smoothing::Rgb);
        let total: f32 = bitmap
            .coverage
            .iter()
            .flatten()
            .map(|c| f32::from(*c) / 255.0)
            .sum();
        assert!((total - 12.0).abs() < 0.2, "{total}");
    }

    #[test]
    fn slanted_edges_do_not_leak() {
        let mut path = Path::default();
        path.move_to(0.3, -0.2);
        path.line_to(17.9, -3.3);
        path.line_to(2.1, -8.7);
        path.close();
        let bitmap = path.rasterize(0.25, Smoothing::Gray);
        for row in bitmap.coverage.chunks(bitmap.width) {
            assert!(
                row.last().is_some_and(|c| c[0] == 0),
                "coverage reaches past the shape"
            );
        }
    }
}
