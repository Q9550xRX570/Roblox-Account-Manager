//! The interface.

pub mod fonts;
pub mod glyphs;
pub mod headless;
pub mod host;
pub mod pages;
pub mod raster;
pub mod style;
pub mod text;
pub mod window;

use std::sync::Arc;

use glyphs::{GlyphPainter, Smoothing};
use raster::Renderer;

/// Fonts, input behavior and the painter, the same for windows and screenshots.
pub fn new_context() -> (egui::Context, Renderer) {
    let ctx = egui::Context::default();
    let (definitions, painted) = fonts::load_all();
    ctx.set_fonts(definitions);
    ctx.add_font_provider(Arc::new(fonts::SystemFallback::new()));
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|options| {
        options.zoom_with_keyboard = false;
        options.sync_window_theme = false;
        options.quit_shortcuts.clear();
        options.tessellation_options.feathering = true;
    });
    let renderer = Renderer::new(GlyphPainter::new(painted, Smoothing::Rgb, 1.4));
    (ctx, renderer)
}
