//! CPU painter for egui output.
//!
//! The app draws its own windows without a GPU. Account managers usually run next
//! to many game clients (or on a VPS without a graphics card), so the interface must
//! never depend on a driver, lose its context, or take video memory from the games.
//!
//! Shapes that make up most of the interface (flat rectangles, one pixel borders,
//! text and pre-scaled images) have direct paths. Everything else is tessellated by
//! egui and drawn by a small triangle filler.

use std::collections::HashMap;

use egui::epaint::{
    ClippedShape, Primitive, StrokeKind, TextShape, Vertex, textures::TextureFilter,
};
use egui::{Color32, Context, Mesh, Rect, Shape, TextureId, TexturesDelta};

use super::glyphs::GlyphPainter;

/// A window's pixels, `0x00RRGGBB`, top row first.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

/// What a frame is painted on.
#[derive(Clone, Copy)]
pub enum Backdrop<'a> {
    Color(Color32),
    /// A finished picture of the same size as the window.
    Picture(&'a [u32]),
}

/// Pixel bounds, `max` is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clip {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Clip {
    fn from_rect(rect: Rect, scale: f32, width: usize, height: usize) -> Self {
        let px = |v: f32| {
            // Clip rectangles can be infinite.
            (v * scale).round().clamp(-1.0e6, 1.0e6) as i32
        };
        Self {
            x0: px(rect.min.x).max(0),
            y0: px(rect.min.y).max(0),
            x1: px(rect.max.x).min(width as i32),
            y1: px(rect.max.y).min(height as i32),
        }
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }

    fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

struct Texture {
    size: [usize; 2],
    pixels: Vec<Color32>,
    smooth: bool,
}

/// Holds the textures shared by every window and draws finished frames.
pub struct Renderer {
    textures: HashMap<TextureId, Texture>,
    pending_free: Vec<TextureId>,
    glyphs: GlyphPainter,
}

impl Renderer {
    pub fn new(glyphs: GlyphPainter) -> Self {
        Self {
            textures: HashMap::new(),
            pending_free: Vec::new(),
            glyphs,
        }
    }

    /// Takes over new and changed textures. Call before [`Self::paint`].
    pub fn update_textures(&mut self, mut delta: TexturesDelta) {
        for id in self.pending_free.drain(..) {
            self.textures.remove(&id);
        }
        for (id, changes) in &delta.set {
            for change in changes {
                let egui::ImageData::Color(image) = &change.image;
                let [w, h] = image.resolution();
                let smooth = change.options.magnification == TextureFilter::Linear;
                match change.pos {
                    None => {
                        self.textures.insert(
                            *id,
                            Texture {
                                size: [w, h],
                                pixels: image.pixels().to_vec(),
                                smooth,
                            },
                        );
                    }
                    Some([x, y]) => {
                        let Some(texture) = self.textures.get_mut(id) else {
                            continue;
                        };
                        let stride = texture.size[0];
                        if x + w > stride || y + h > texture.size[1] {
                            continue;
                        }
                        for row in 0..h {
                            let to = (y + row) * stride + x;
                            texture.pixels[to..to + w]
                                .copy_from_slice(&image.pixels()[row * w..(row + 1) * w]);
                        }
                    }
                }
            }
        }
        self.pending_free.extend(delta.free.iter().copied());
        delta.clear();
    }

    /// Draws one frame.
    pub fn paint(
        &mut self,
        ctx: &Context,
        canvas: &mut Canvas<'_>,
        backdrop: Backdrop<'_>,
        shapes: Vec<ClippedShape>,
        scale: f32,
    ) {
        match backdrop {
            Backdrop::Picture(picture) if picture.len() == canvas.pixels.len() => {
                canvas.pixels.copy_from_slice(picture);
            }
            Backdrop::Picture(_) => canvas.pixels.fill(0),
            Backdrop::Color(color) => canvas.pixels.fill(pack(color)),
        }
        let mut waiting: Vec<ClippedShape> = Vec::new();
        for clipped in shapes {
            let clip = Clip::from_rect(clipped.clip_rect, scale, canvas.width, canvas.height);
            if clip.is_empty() {
                continue;
            }
            match &clipped.shape {
                Shape::Noop => {}
                Shape::Rect(rect) if is_plain(rect) => {
                    self.flush(ctx, canvas, &mut waiting, scale);
                    draw_plain_rect(canvas, clip, rect, scale);
                }
                Shape::Text(text) if text.angle == 0.0 && text.underline.is_empty() => {
                    self.flush(ctx, canvas, &mut waiting, scale);
                    self.draw_text(canvas, clip, text, scale);
                }
                _ => waiting.push(clipped),
            }
        }
        self.flush(ctx, canvas, &mut waiting, scale);
    }

    fn flush(
        &self,
        ctx: &Context,
        canvas: &mut Canvas<'_>,
        waiting: &mut Vec<ClippedShape>,
        scale: f32,
    ) {
        if waiting.is_empty() {
            return;
        }
        for primitive in ctx.tessellate(std::mem::take(waiting), scale) {
            let clip = Clip::from_rect(primitive.clip_rect, scale, canvas.width, canvas.height);
            if clip.is_empty() {
                continue;
            }
            match primitive.primitive {
                Primitive::Mesh(mesh) => self.draw_mesh(canvas, clip, &mesh, scale),
                Primitive::Clear(rect) => {
                    let area =
                        Clip::from_rect(rect, scale, canvas.width, canvas.height).intersect(clip);
                    fill(canvas, area, Color32::BLACK);
                }
                Primitive::Callback(_) => {}
            }
        }
    }

    /// Draws laid out text with [`GlyphPainter`], see there for the reason.
    fn draw_text(&mut self, canvas: &mut Canvas<'_>, clip: Clip, text: &TextShape, scale: f32) {
        let galley = &text.galley;
        let atlas_size = self
            .textures
            .get(&TextureId::default())
            .map_or([1, 1], |t| t.size);
        let origin = [(text.pos.x * scale).round(), (text.pos.y * scale).round()];
        let recolor = |color: Color32, letter: bool| {
            let color = match text.override_text_color {
                Some(replacement) if letter => replacement,
                _ if color == Color32::PLACEHOLDER => text.fallback_color,
                _ => color,
            };
            if text.opacity_factor < 1.0 {
                color.gamma_multiply(text.opacity_factor)
            } else {
                color
            }
        };
        let job = &galley.job;
        let mut chars = job.text.char_indices();
        for row in &galley.rows {
            let row_pos = [origin[0] + row.pos.x * scale, origin[1] + row.pos.y * scale];
            let visuals = &row.row.visuals;
            let visible =
                row_pos[1] < clip.y1 as f32 && row_pos[1] + row.size.y * scale > clip.y0 as f32;
            let moved = |vertex: &Vertex, letter: bool| Vertex {
                pos: egui::pos2(
                    row_pos[0] + vertex.pos.x * scale,
                    row_pos[1] + vertex.pos.y * scale,
                ),
                uv: egui::pos2(
                    vertex.uv.x / atlas_size[0] as f32,
                    vertex.uv.y / atlas_size[1] as f32,
                ),
                color: recolor(vertex.color, letter),
            };

            // Selection, background and underline. They surround the letters in the mesh.
            let letters = visuals.glyph_vertex_range.clone();
            let decoration = |after: bool| Mesh {
                indices: visuals
                    .mesh
                    .indices
                    .chunks_exact(3)
                    .filter(|triangle| {
                        let first = triangle[0] as usize;
                        !letters.contains(&first) && (first >= letters.end) == after
                    })
                    .flatten()
                    .copied()
                    .collect(),
                vertices: visuals
                    .mesh
                    .vertices
                    .iter()
                    .map(|v| moved(v, false))
                    .collect(),
                texture_id: TextureId::default(),
            };
            let decorated = visible && visuals.mesh.vertices.len() > letters.len();
            if decorated {
                self.draw_mesh(canvas, clip, &decoration(false), 1.0);
            }

            for glyph in &row.glyphs {
                let section = chars.next().map(|(at, _)| at).unwrap_or(job.text.len());
                if !visible || glyph.uv_rect.is_nothing() {
                    continue;
                }
                let format = job
                    .sections
                    .iter()
                    .find(|s| s.byte_range.start.0 <= section && section < s.byte_range.end.0)
                    .or(job.sections.last())
                    .map(|s| &s.format);
                let first = glyph.first_vertex as usize;
                let Some(corners) = visuals.mesh.vertices.get(first..first + 4) else {
                    continue;
                };
                let color = recolor(corners[0].color, true);
                let x = row_pos[0] + glyph.pos.x * scale;
                let y = (row_pos[1] + glyph.pos.y * scale).round() as i32;
                let drawn = !glyph.is_color
                    && format.is_some_and(|format| {
                        let size = format.font_id.size * scale;
                        let Some(face) = self.glyphs.face_of(&format.font_id.family) else {
                            return false;
                        };
                        let Some((id, advance)) = self.glyphs.letter(face, glyph.chr, size) else {
                            return false;
                        };
                        // A joined letter pair is wider than the letter itself.
                        if (glyph.advance_width * scale - advance).abs() > 0.35 * size {
                            return false;
                        }
                        let (bitmap, column) = self.glyphs.bitmap(face, id, size, x);
                        draw_letter(canvas, clip, &self.glyphs, &bitmap, column, y, color);
                        true
                    });
                if !drawn {
                    let (a, b) = (moved(&corners[0], true), moved(&corners[3], true));
                    let quad = Quad {
                        x0: a.pos.x.round(),
                        y0: a.pos.y.round(),
                        x1: a.pos.x.round() + (b.pos.x - a.pos.x).round(),
                        y1: a.pos.y.round() + (b.pos.y - a.pos.y).round(),
                        u0: a.uv.x,
                        v0: a.uv.y,
                        u1: b.uv.x,
                        v1: b.uv.y,
                        color: if glyph.is_color {
                            Color32::WHITE
                        } else {
                            color
                        },
                    };
                    draw_quad(
                        canvas,
                        clip,
                        &quad,
                        self.textures.get(&TextureId::default()),
                    );
                }
            }
            if row.ends_with_newline {
                chars.next();
            }
            if decorated {
                self.draw_mesh(canvas, clip, &decoration(true), 1.0);
            }
        }
    }

    fn draw_mesh(&self, canvas: &mut Canvas<'_>, clip: Clip, mesh: &Mesh, scale: f32) {
        let texture = self.textures.get(&mesh.texture_id);
        let vertices = &mesh.vertices;
        let indices = &mesh.indices;
        let mut i = 0;
        while i + 3 <= indices.len() {
            if i + 6 <= indices.len()
                && let Some(quad) = Quad::detect(vertices, &indices[i..i + 6], scale)
            {
                draw_quad(canvas, clip, &quad, texture);
                i += 6;
                continue;
            }
            let corner = |n: usize| {
                let vertex = &vertices[indices[i + n] as usize];
                Corner {
                    x: vertex.pos.x * scale,
                    y: vertex.pos.y * scale,
                    u: vertex.uv.x,
                    v: vertex.uv.y,
                    color: vertex.color,
                }
            };
            draw_triangle(canvas, clip, [corner(0), corner(1), corner(2)], texture);
            i += 3;
        }
    }
}

/// Rectangles without rounding, blur, rotation or images can be drawn exactly.
fn is_plain(rect: &egui::epaint::RectShape) -> bool {
    rect.corner_radius == egui::CornerRadius::ZERO
        && rect.blur_width == 0.0
        && rect.brush.is_none()
        && rect.angle == 0.0
        && (rect.stroke.is_empty() || rect.stroke_kind == StrokeKind::Inside)
}

fn draw_plain_rect(
    canvas: &mut Canvas<'_>,
    clip: Clip,
    shape: &egui::epaint::RectShape,
    scale: f32,
) {
    let r = Clip::from_rect(shape.rect, scale, i32::MAX as usize, i32::MAX as usize);
    // `from_rect` clamps to the canvas origin, keep the real edges for borders.
    let px = |v: f32| (v * scale).round().clamp(-1.0e6, 1.0e6) as i32;
    let (x0, y0, x1, y1) = (px(shape.rect.min.x), px(shape.rect.min.y), r.x1, r.y1);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let part = |x0: i32, y0: i32, x1: i32, y1: i32| Clip { x0, y0, x1, y1 }.intersect(clip);
    if shape.stroke.is_empty() {
        fill(canvas, part(x0, y0, x1, y1), shape.fill);
        return;
    }
    let w = ((shape.stroke.width * scale).round() as i32).max(1);
    let color = shape.stroke.color;
    let (ix0, iy0, ix1, iy1) = (x0 + w, y0 + w, x1 - w, y1 - w);
    if ix0 >= ix1 || iy0 >= iy1 {
        fill(canvas, part(x0, y0, x1, y1), color);
        return;
    }
    fill(canvas, part(ix0, iy0, ix1, iy1), shape.fill);
    fill(canvas, part(x0, y0, x1, iy0), color);
    fill(canvas, part(x0, iy1, x1, y1), color);
    fill(canvas, part(x0, iy0, ix0, iy1), color);
    fill(canvas, part(ix1, iy0, x1, iy1), color);
}

#[inline(always)]
fn pack(color: Color32) -> u32 {
    let [r, g, b, _] = color.to_array();
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// `value * factor / 255` for two 8-bit channels held in the low bytes of each half word.
#[inline(always)]
fn scale_pair(pair: u32, factor: u32) -> u32 {
    let t = pair * factor + 0x0080_0080;
    ((t + ((t >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF
}

/// Premultiplied source over opaque destination.
#[inline(always)]
fn over(dst: u32, src: u32, src_alpha: u32) -> u32 {
    let keep = 255 - src_alpha;
    let rb = scale_pair(dst & 0x00FF_00FF, keep);
    let g = scale_pair((dst >> 8) & 0x0000_00FF, keep);
    src.wrapping_add(rb | (g << 8))
}

/// Colors with more light than alpha are additive and need clamping.
#[inline(always)]
fn over_color(dst: u32, color: Color32) -> u32 {
    let [r, g, b, a] = color.to_array();
    if r <= a && g <= a && b <= a {
        return over(dst, pack(color), u32::from(a));
    }
    let keep = 255 - u32::from(a);
    let mix = |d: u32, s: u8| (u32::from(s) + (d * keep + 127) / 255).min(255);
    (mix((dst >> 16) & 255, r) << 16) | (mix((dst >> 8) & 255, g) << 8) | mix(dst & 255, b)
}

#[inline(always)]
fn tint(texel: Color32, color: Color32) -> Color32 {
    if color == Color32::WHITE {
        return texel;
    }
    let t = texel.to_array();
    let c = color.to_array();
    let m = |a: u8, b: u8| ((u32::from(a) * u32::from(b) + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(t[0], c[0]), m(t[1], c[1]), m(t[2], c[2]), m(t[3], c[3]))
}

fn row<'c>(canvas: &'c mut Canvas<'_>, y: i32, x0: i32, x1: i32) -> &'c mut [u32] {
    let start = y as usize * canvas.width;
    &mut canvas.pixels[start + x0 as usize..start + x1 as usize]
}

fn fill(canvas: &mut Canvas<'_>, area: Clip, color: Color32) {
    if area.is_empty() || color == Color32::TRANSPARENT {
        return;
    }
    for y in area.y0..area.y1 {
        fill_span(row(canvas, y, area.x0, area.x1), color);
    }
}

#[inline]
fn fill_span(span: &mut [u32], color: Color32) {
    if color.a() == 255 {
        span.fill(pack(color));
        return;
    }
    let [r, g, b, a] = color.to_array();
    if r <= a && g <= a && b <= a {
        let (src, alpha) = (pack(color), u32::from(a));
        for pixel in span {
            *pixel = over(*pixel, src, alpha);
        }
    } else {
        for pixel in span {
            *pixel = over_color(*pixel, color);
        }
    }
}

/// An axis-aligned textured rectangle in one color, how egui emits text and images.
struct Quad {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    color: Color32,
}

impl Quad {
    fn detect(vertices: &[Vertex], indices: &[u32], scale: f32) -> Option<Self> {
        let [a, b, c, d, e, f] = *indices else {
            return None;
        };
        // Two triangles sharing an edge: (0 1 2)(2 1 3) from text and images.
        if c != d || b != e {
            return None;
        }
        let (tl, tr, bl, br) = (
            &vertices[a as usize],
            &vertices[b as usize],
            &vertices[c as usize],
            &vertices[f as usize],
        );
        let same_color = tl.color == tr.color && tl.color == bl.color && tl.color == br.color;
        let aligned = tl.pos.x == bl.pos.x
            && tr.pos.x == br.pos.x
            && tl.pos.y == tr.pos.y
            && bl.pos.y == br.pos.y
            && tl.uv.x == bl.uv.x
            && tr.uv.x == br.uv.x
            && tl.uv.y == tr.uv.y
            && bl.uv.y == br.uv.y;
        if !same_color || !aligned || tl.pos.x > tr.pos.x || tl.pos.y > bl.pos.y {
            return None;
        }
        Some(Self {
            x0: tl.pos.x * scale,
            y0: tl.pos.y * scale,
            x1: br.pos.x * scale,
            y1: br.pos.y * scale,
            u0: tl.uv.x,
            v0: tl.uv.y,
            u1: br.uv.x,
            v1: br.uv.y,
            color: tl.color,
        })
    }
}

fn draw_quad(canvas: &mut Canvas<'_>, clip: Clip, quad: &Quad, texture: Option<&Texture>) {
    let (x0, y0) = (quad.x0.round() as i32, quad.y0.round() as i32);
    let (x1, y1) = (quad.x1.round() as i32, quad.y1.round() as i32);
    let area = Clip { x0, y0, x1, y1 }.intersect(clip);
    if area.is_empty() {
        return;
    }
    let Some(texture) = texture else {
        return;
    };
    let [tw, th] = [texture.size[0] as f32, texture.size[1] as f32];
    if quad.u0 == quad.u1 && quad.v0 == quad.v1 {
        let texel = sample_nearest(texture, quad.u0 * tw, quad.v0 * th);
        fill(canvas, area, tint(texel, quad.color));
        return;
    }
    let (sx0, sy0, sx1, sy1) = (quad.u0 * tw, quad.v0 * th, quad.u1 * tw, quad.v1 * th);
    let (step_x, step_y) = (
        (sx1 - sx0) / (x1 - x0) as f32,
        (sy1 - sy0) / (y1 - y0) as f32,
    );
    let whole = |v: f32| (v - v.round()).abs() < 0.01;
    if (step_x - 1.0).abs() < 1.0e-3 && (step_y - 1.0).abs() < 1.0e-3 && whole(sx0) && whole(sy0) {
        copy_quad(
            canvas,
            area,
            (x0, y0),
            (sx0.round() as i32, sy0.round() as i32),
            texture,
            quad.color,
        );
        return;
    }
    for y in area.y0..area.y1 {
        let v = sy0 + (y - y0) as f32 * step_y + 0.5 * step_y;
        let span = row(canvas, y, area.x0, area.x1);
        for (n, pixel) in span.iter_mut().enumerate() {
            let u = sx0 + (area.x0 - x0 + n as i32) as f32 * step_x + 0.5 * step_x;
            let texel = if texture.smooth {
                sample_smooth(texture, u, v)
            } else {
                sample_nearest(texture, u, v)
            };
            *pixel = over_color(*pixel, tint(texel, quad.color));
        }
    }
}

fn draw_letter(
    canvas: &mut Canvas<'_>,
    clip: Clip,
    glyphs: &GlyphPainter,
    bitmap: &super::glyphs::Bitmap,
    column: i32,
    baseline: i32,
    color: Color32,
) {
    let (x0, y0) = (column + bitmap.left, baseline + bitmap.top);
    let area = Clip {
        x0,
        y0,
        x1: x0 + bitmap.width as i32,
        y1: y0 + bitmap.height as i32,
    }
    .intersect(clip);
    if area.is_empty() || color.a() == 0 {
        return;
    }
    let opacity = f32::from(color.a()) / (255.0 * 255.0);
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let solid = Color32::from_rgb(r, g, b);
    for y in area.y0..area.y1 {
        let line = &bitmap.coverage[(y - y0) as usize * bitmap.width..];
        for (n, pixel) in row(canvas, y, area.x0, area.x1).iter_mut().enumerate() {
            let coverage = line[(area.x0 - x0) as usize + n];
            if coverage != [0; 3] {
                *pixel = glyphs.blend(*pixel, solid, opacity, coverage);
            }
        }
    }
}

/// One texel per pixel.
fn copy_quad(
    canvas: &mut Canvas<'_>,
    area: Clip,
    (x0, y0): (i32, i32),
    (sx, sy): (i32, i32),
    texture: &Texture,
    color: Color32,
) {
    let [tw, th] = [texture.size[0] as i32, texture.size[1] as i32];
    for y in area.y0..area.y1 {
        let ty = (sy + y - y0).clamp(0, th - 1) as usize;
        let from = sx + area.x0 - x0;
        let texels = &texture.pixels[ty * tw as usize..(ty + 1) * tw as usize];
        for (n, pixel) in row(canvas, y, area.x0, area.x1).iter_mut().enumerate() {
            let texel = texels[(from + n as i32).clamp(0, tw - 1) as usize];
            if texel != Color32::TRANSPARENT {
                *pixel = over_color(*pixel, tint(texel, color));
            }
        }
    }
}

#[inline(always)]
fn sample_nearest(texture: &Texture, u: f32, v: f32) -> Color32 {
    let x = (u.floor() as i32).clamp(0, texture.size[0] as i32 - 1) as usize;
    let y = (v.floor() as i32).clamp(0, texture.size[1] as i32 - 1) as usize;
    texture.pixels[y * texture.size[0] + x]
}

#[inline(always)]
fn sample_smooth(texture: &Texture, u: f32, v: f32) -> Color32 {
    let (w, h) = (texture.size[0] as i32, texture.size[1] as i32);
    let (u, v) = (u - 0.5, v - 0.5);
    let (fx, fy) = (u.floor(), v.floor());
    let (tx, ty) = (((u - fx) * 256.0) as u32, ((v - fy) * 256.0) as u32);
    let at = |x: i32, y: i32| {
        texture.pixels[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize].to_array()
    };
    let (x, y) = (fx as i32, fy as i32);
    let (a, b, c, d) = (at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1));
    let mut out = [0u8; 4];
    for (n, value) in out.iter_mut().enumerate() {
        let top = u32::from(a[n]) * (256 - tx) + u32::from(b[n]) * tx;
        let bottom = u32::from(c[n]) * (256 - tx) + u32::from(d[n]) * tx;
        *value = ((top * (256 - ty) + bottom * ty + 32768) >> 16) as u8;
    }
    Color32::from_rgba_premultiplied(out[0], out[1], out[2], out[3])
}

#[derive(Clone, Copy)]
struct Corner {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    color: Color32,
}

/// `x` where the edge crosses `y`. Always walks from the upper to the lower corner, so
/// neighbouring triangles agree on every shared edge.
#[inline(always)]
fn edge_x(a: &Corner, b: &Corner, y: f32) -> f32 {
    let (a, b) = if (a.y, a.x) <= (b.y, b.x) {
        (a, b)
    } else {
        (b, a)
    };
    a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y))
}

fn draw_triangle(
    canvas: &mut Canvas<'_>,
    clip: Clip,
    mut c: [Corner; 3],
    texture: Option<&Texture>,
) {
    let area = (c[1].x - c[0].x) * (c[2].y - c[0].y) - (c[2].x - c[0].x) * (c[1].y - c[0].y);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    let flat_uv = c[0].u == c[1].u && c[0].v == c[1].v && c[0].u == c[2].u && c[0].v == c[2].v;
    let flat_color = c[0].color == c[1].color && c[0].color == c[2].color;
    let base = c;
    c.sort_by(|a, b| {
        (a.y, a.x)
            .partial_cmp(&(b.y, b.x))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let y0 = ((c[0].y - 0.5).ceil() as i32).max(clip.y0);
    let y1 = ((c[2].y - 0.5).ceil() as i32).min(clip.y1);
    if y0 >= y1 {
        return;
    }

    // Attributes are planes over the triangle.
    let inverse = 1.0 / area;
    let plane = |a: f32, b: f32, d: f32| -> (f32, f32, f32) {
        let dx = ((b - a) * (base[2].y - base[0].y) - (d - a) * (base[1].y - base[0].y)) * inverse;
        let dy = ((d - a) * (base[1].x - base[0].x) - (b - a) * (base[2].x - base[0].x)) * inverse;
        (a - dx * base[0].x - dy * base[0].y, dx, dy)
    };
    let channel = |n: usize| {
        plane(
            f32::from(base[0].color.to_array()[n]),
            f32::from(base[1].color.to_array()[n]),
            f32::from(base[2].color.to_array()[n]),
        )
    };
    let size = texture.map_or([1.0, 1.0], |t| [t.size[0] as f32, t.size[1] as f32]);
    let solid = match (flat_uv, texture) {
        (true, Some(t)) => Some(sample_nearest(t, base[0].u * size[0], base[0].v * size[1])),
        (true, None) => Some(Color32::WHITE),
        _ => None,
    };
    let planes = [channel(0), channel(1), channel(2), channel(3)];
    let uv = [
        plane(
            base[0].u * size[0],
            base[1].u * size[0],
            base[2].u * size[0],
        ),
        plane(
            base[0].v * size[1],
            base[1].v * size[1],
            base[2].v * size[1],
        ),
    ];

    for y in y0..y1 {
        let cy = y as f32 + 0.5;
        let long = edge_x(&c[0], &c[2], cy);
        let short = if cy < c[1].y {
            edge_x(&c[0], &c[1], cy)
        } else {
            edge_x(&c[1], &c[2], cy)
        };
        let (left, right) = if long < short {
            (long, short)
        } else {
            (short, long)
        };
        let x0 = ((left - 0.5).ceil() as i32).max(clip.x0);
        let x1 = ((right - 0.5).ceil() as i32).min(clip.x1);
        if x0 >= x1 {
            continue;
        }
        let span = row(canvas, y, x0, x1);
        if flat_color && let Some(texel) = solid {
            fill_span(span, tint(texel, base[0].color));
            continue;
        }
        let at = |p: &(f32, f32, f32)| p.0 + p.1 * (x0 as f32 + 0.5) + p.2 * cy;
        let mut value = [
            at(&planes[0]),
            at(&planes[1]),
            at(&planes[2]),
            at(&planes[3]),
        ];
        let mut coords = [at(&uv[0]), at(&uv[1])];
        for pixel in span {
            let color = Color32::from_rgba_premultiplied(
                (value[0] + 0.5) as u8,
                (value[1] + 0.5) as u8,
                (value[2] + 0.5) as u8,
                (value[3] + 0.5) as u8,
            );
            let source = match (solid, texture) {
                (Some(Color32::WHITE), _) | (None, None) => color,
                (Some(texel), _) => tint(texel, color),
                (None, Some(t)) if t.smooth => tint(sample_smooth(t, coords[0], coords[1]), color),
                (None, Some(t)) => tint(sample_nearest(t, coords[0], coords[1]), color),
            };
            *pixel = over_color(*pixel, source);
            for n in 0..4 {
                value[n] += planes[n].1;
            }
            coords[0] += uv[0].1;
            coords[1] += uv[1].1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    fn canvas(pixels: &mut [u32], width: usize) -> Canvas<'_> {
        let height = pixels.len() / width;
        Canvas {
            pixels,
            width,
            height,
        }
    }

    #[test]
    fn blending_is_exact_at_the_ends() {
        assert_eq!(over(0x0012_3456, 0, 0), 0x0012_3456);
        assert_eq!(over(0x0012_3456, 0x00AB_CDEF, 255), 0x00AB_CDEF);
        assert_eq!(
            over_color(0x00FF_FFFF, Color32::from_rgba_premultiplied(20, 0, 0, 0)),
            0x00FF_FFFF
        );
    }

    #[test]
    fn shared_edges_are_painted_once() {
        let mut pixels = vec![0u32; 16 * 16];
        let mut target = canvas(&mut pixels, 16);
        let clip = Clip {
            x0: 0,
            y0: 0,
            x1: 16,
            y1: 16,
        };
        let half = Color32::from_rgba_premultiplied(100, 100, 100, 128);
        let at = |x: f32, y: f32| Corner {
            x,
            y,
            u: 0.0,
            v: 0.0,
            color: half,
        };
        draw_triangle(
            &mut target,
            clip,
            [at(1.3, 2.0), at(13.0, 1.1), at(3.7, 14.2)],
            None,
        );
        draw_triangle(
            &mut target,
            clip,
            [at(3.7, 14.2), at(13.0, 1.1), at(14.9, 13.6)],
            None,
        );
        let painted: Vec<u32> = pixels.iter().copied().filter(|p| *p != 0).collect();
        assert!(painted.len() > 100);
        assert!(
            painted.iter().all(|p| *p == pack(half)),
            "an edge was blended twice"
        );
    }

    #[test]
    fn borders_stay_one_pixel_wide_at_any_scale() {
        for scale in [1.0, 1.25, 1.5] {
            let mut pixels = vec![0u32; 64 * 64];
            let mut target = canvas(&mut pixels, 64);
            let clip = Clip {
                x0: 0,
                y0: 0,
                x1: 64,
                y1: 64,
            };
            let shape = egui::epaint::RectShape::new(
                Rect::from_min_max(pos2(4.0, 4.0), pos2(24.0, 24.0)),
                0.0,
                Color32::from_gray(10),
                egui::Stroke::new(1.0, Color32::from_gray(200)),
                StrokeKind::Inside,
            );
            draw_plain_rect(&mut target, clip, &shape, scale);
            let y = (14.0 * scale) as usize;
            let line: Vec<u32> = pixels[y * 64..(y + 1) * 64].to_vec();
            let bright = line
                .iter()
                .filter(|p| **p == pack(Color32::from_gray(200)))
                .count();
            assert_eq!(bright, 2 * (scale.round() as usize).max(1), "scale {scale}");
        }
    }
}
