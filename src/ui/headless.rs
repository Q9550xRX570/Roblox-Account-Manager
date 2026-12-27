//! Runs the interface without a window, for screenshots and tests.

use egui::{Color32, Event, RawInput, Rect, Vec2, ViewportId, ViewportInfo};

use super::raster::{Backdrop, Canvas, Renderer};

pub struct Headless {
    pub ctx: egui::Context,
    renderer: Renderer,
    size: Vec2,
    scale: f32,
    time: f64,
    pixels: Vec<u32>,
}

impl Headless {
    pub fn new(size: Vec2, scale: f32) -> Self {
        let (ctx, renderer) = super::new_context();
        Self { ctx, renderer, size, scale, time: 0.0, pixels: Vec::new() }
    }

    pub fn resize(&mut self, size: Vec2) {
        self.size = size;
    }

    /// Pixel width and height.
    pub fn resolution(&self) -> [usize; 2] {
        [(self.size.x * self.scale).round() as usize, (self.size.y * self.scale).round() as usize]
    }

    /// Runs one pass and paints it.
    pub fn frame(&mut self, events: Vec<Event>, background: Color32, run: impl FnMut(&mut egui::Ui)) {
        self.time += 1.0 / 60.0;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Default::default(), self.size)),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        input.viewports.insert(
            ViewportId::ROOT,
            ViewportInfo { native_pixels_per_point: Some(self.scale), focused: Some(true), ..Default::default() },
        );
        let output = self.ctx.run_ui(input, run);
        let [width, height] = self.resolution();
        self.pixels.resize(width * height, 0);
        self.renderer.update_textures(output.textures_delta);
        self.renderer.paint(
            &self.ctx,
            &mut Canvas { pixels: &mut self.pixels, width, height },
            Backdrop::Color(background),
            output.shapes,
            self.scale,
        );
    }

    /// Lets animations finish.
    pub fn skip_time(&mut self, seconds: f64) {
        self.time += seconds;
    }

    pub fn image(&self) -> image::RgbImage {
        let [width, height] = self.resolution();
        let bytes = self.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        image::RgbImage::from_raw(width as u32, height as u32, bytes).expect("the size matches")
    }
}
