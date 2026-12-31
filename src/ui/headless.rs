//! Runs the interface without a window, for screenshots and tests.

use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use egui::epaint::ClippedShape;
use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase,
    Vec2, ViewportCommand, ViewportId, ViewportInfo, vec2,
};

use super::app::App;
use super::host::Shell;
use super::raster::{Backdrop, Canvas, Renderer};
use super::window::WindowKey;

pub struct Headless {
    pub ctx: egui::Context,
    renderer: Renderer,
    size: Vec2,
    scale: f32,
    time: f64,
    shapes: Vec<ClippedShape>,
    pixels: Vec<u32>,
    /// What the interface wanted from the window, for example to be moved.
    pub commands: Vec<ViewportCommand>,
}

impl Headless {
    pub fn new(size: Vec2, scale: f32) -> Self {
        let (ctx, renderer) = super::new_context();
        let (shapes, pixels, commands) = Default::default();
        Self { ctx, renderer, size, scale, time: 0.0, shapes, pixels, commands }
    }

    pub fn resize(&mut self, size: Vec2) {
        self.size = size;
    }

    /// Pixel width and height.
    pub fn resolution(&self) -> [usize; 2] {
        [(self.size.x * self.scale).round() as usize, (self.size.y * self.scale).round() as usize]
    }

    /// Runs one pass. [`Self::paint`] draws it.
    pub fn run(&mut self, events: Vec<Event>, run: impl FnMut(&mut egui::Ui)) {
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
        self.renderer.update_textures(output.textures_delta);
        self.shapes = output.shapes;
        self.commands.extend(output.viewport_output.into_values().flat_map(|viewport| viewport.commands));
    }

    pub fn paint(&mut self, backdrop: Backdrop) {
        let [width, height] = self.resolution();
        self.pixels.resize(width * height, 0);
        self.renderer.paint(
            &self.ctx,
            &mut Canvas { pixels: &mut self.pixels, width, height },
            backdrop,
            std::mem::take(&mut self.shapes),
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

/// The whole program without windows.
pub struct Stage {
    pub app: App,
    pub windows: HashMap<WindowKey, Headless>,
    /// Only for measuring text.
    ctx: egui::Context,
    scale: f32,
}

impl Stage {
    pub fn new(app: App, scale: f32) -> Self {
        let (ctx, _) = super::new_context();
        Self { app, windows: HashMap::new(), ctx, scale }
    }

    /// Draws every window once. The events go to one of them.
    pub fn frame(&mut self, target: WindowKey, events: &[Event]) {
        self.app.tick(Instant::now());
        let specs = self.app.windows(&self.ctx);
        self.windows.retain(|key, _| specs.iter().any(|spec| spec.key == *key));
        for spec in specs {
            let window = self.windows.entry(spec.key).or_insert_with(|| Headless::new(spec.size, self.scale));
            window.resize(spec.size);
            let events = if target == spec.key { events.to_vec() } else { Vec::new() };
            window.run(events, |ui| self.app.show(spec.key, ui));
            window.paint(self.app.backdrop(spec.key, window.resolution()));
        }
    }

    /// Draws until animations are finished.
    pub fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(WindowKey::Main, &[]);
            for window in self.windows.values_mut() {
                window.skip_time(1.0);
            }
        }
        self.frame(WindowKey::Main, &[]);
    }

    /// Draws until something in the background is finished. Returns whether it is.
    pub fn wait(&mut self, done: impl Fn(&App) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            self.settle();
            if done(&self.app) {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    pub fn press(&mut self, window: WindowKey, at: impl Into<Pos2>, button: PointerButton) {
        let pos = at.into();
        self.frame(window, &[Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(window, &[Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
        self.settle();
    }

    /// Clicks somewhere in the main window.
    pub fn click(&mut self, at: impl Into<Pos2>) {
        self.press(WindowKey::Main, at, PointerButton::Primary);
    }

    /// Replaces the text of a field of the main window.
    pub fn write(&mut self, at: impl Into<Pos2>, text: &str) {
        self.click(at);
        let all = Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        self.frame(WindowKey::Main, &[all]);
        self.frame(WindowKey::Main, &[Event::Text(text.into())]);
        self.settle();
    }

    /// Turns the wheel of the mouse over the main window. The contents go up when `lines` is negative.
    pub fn scroll(&mut self, at: impl Into<Pos2>, lines: f32) {
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        self.frame(WindowKey::Main, &[Event::PointerMoved(at.into()), wheel]);
        for _ in 0..30 {
            self.settle();
        }
    }

    /// The titles of the open dialogs, the newest last.
    pub fn titles(&mut self) -> Vec<String> {
        let dialogs = self.app.windows(&self.ctx).into_iter();
        dialogs.filter(|spec| matches!(spec.key, WindowKey::Dialog(_))).map(|spec| spec.title).collect()
    }

    /// The newest dialog, or the main window.
    pub fn dialog(&self) -> WindowKey {
        let dialogs = self.windows.keys().filter_map(|key| match key {
            WindowKey::Dialog(id) => Some(*id),
            _ => None,
        });
        dialogs.max().map_or(WindowKey::Main, WindowKey::Dialog)
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::accounts::store::testing::store;

    /// The program with the accounts `A`, `B` and `C`.
    pub fn stage(folder: &std::path::Path) -> Stage {
        let app = App::new(folder, store(folder), || {});
        Stage::new(app, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::pages::Page;
    use crate::ui::style::{Interface, style};

    #[test]
    fn pages_can_be_drawn_in_any_size() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        let pages = [
            Page::Accounts,
            Page::AutoRejoin,
            Page::AntiAfk,
            Page::MultiRoblox,
            Page::Headless,
            Page::Clients,
            Page::Settings,
            Page::Console,
        ];
        for (interface, page) in Interface::ALL.into_iter().flat_map(|interface| pages.map(|page| (interface, page))) {
            stage.app.set_interface(interface);
            stage.app.open_page(page);
            stage.settle();
            // Windows gives a minimized window about 160 x 31.
            for size in [vec2(160.0, 31.0), vec2(1.0, 1.0), vec2(300.0, 60.0), vec2(200.0, 110.0), vec2(640.0, 200.0)] {
                let mut window = Headless::new(size, 1.0);
                for _ in 0..2 {
                    window.run(Vec::new(), |ui| stage.app.show(WindowKey::Main, ui));
                    window.paint(stage.app.backdrop(WindowKey::Main, window.resolution()));
                }
            }
        }
    }

    #[test]
    fn the_interface_is_chosen_in_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let mut stage = testing::stage(folder.path());
        stage.app.open_page(Page::Settings);
        stage.settle();
        assert!(!style().modern);
        let classic = stage.windows[&WindowKey::Main].image().dimensions();
        // The second choice of the first section.
        stage.click((312.0, 95.0));
        assert!(style().modern);
        assert_ne!(stage.windows[&WindowKey::Main].image().dimensions(), classic);

        // Each one keeps its size, also after the next start.
        stage.app.news(WindowKey::Main, crate::ui::window::WindowNews::Resized(vec2(1100.0, 700.0)));
        assert!(stage.wait(|app| app.core.settings.get("modern_window_size").is_some()));
        let mut stage = testing::stage(folder.path());
        stage.settle();
        assert!(style().modern);
        assert_eq!(stage.windows[&WindowKey::Main].image().dimensions(), (1100, 700));
        stage.app.set_interface(Interface::Classic);
        stage.settle();
        assert_eq!(stage.windows[&WindowKey::Main].image().dimensions(), classic);
    }
}
