//! The interface.

mod account_row;
mod actions;
pub mod app;
pub mod appearance;
pub mod background;
pub mod dialogs;
pub mod fonts;
pub mod glyphs;
pub mod headless;
pub mod host;
pub mod icons;
pub mod main_window;
mod mouse_note;
pub mod pages;
pub mod pictures;
pub mod program;
pub mod raster;
pub mod recorder;
mod splash;
pub mod style;
pub mod text;
pub mod unlock;
pub mod widgets;
pub mod window;

use std::sync::Arc;

use glyphs::GlyphPainter;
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
        // A click is a click, no matter how long it takes.
        options.input_options.max_click_duration = f64::INFINITY;
        options.input_options.max_click_dist = f32::INFINITY;
        options.input_options.max_double_click_delay = 0.5;
    });
    // Creates the fonts, so text can be measured before the first window opens.
    let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
    let mut renderer = Renderer::new(GlyphPainter::new(painted, crate::platform::text_smoothing(), 1.4));
    renderer.update_textures(std::mem::take(&mut output.textures_delta));
    (ctx, renderer)
}
