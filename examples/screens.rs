//! Draws the windows of the program without a screen and saves them as pictures.
//!
//! ```text
//! cargo run --release --example screens -- <output folder> [data folder] [scale]
//! ```
//!
//! Without a data folder a profile with made-up accounts is used.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use ram::accounts::store::AccountStore;
use ram::ui::app::App;
use ram::ui::headless::Headless;
use ram::ui::host::Shell;
use ram::ui::raster::Backdrop;
use ram::ui::window::WindowKey;

struct Stage {
    app: App,
    windows: HashMap<WindowKey, Headless>,
    scale: f32,
    folder: PathBuf,
}

impl Stage {
    fn new(data_dir: &Path, folder: &Path, scale: f32) -> Self {
        let store = AccountStore::open(data_dir, None).expect("the data folder can be opened");
        let app = App::new(data_dir, store, || {});
        Self { app, windows: HashMap::new(), scale, folder: folder.to_owned() }
    }

    /// Draws every window once. The events go to one of them.
    fn frame(&mut self, target: Option<WindowKey>, events: &[Event]) {
        self.app.tick(Instant::now());
        let (ctx, _) = ram::ui::new_context();
        let specs = self.app.windows(&ctx);
        self.windows.retain(|key, _| specs.iter().any(|spec| spec.key == *key));
        for spec in specs {
            let window = self.windows.entry(spec.key).or_insert_with(|| Headless::new(spec.size, self.scale));
            window.resize(spec.size);
            let [width, height] = window.resolution();
            let color = match self.app.backdrop(spec.key, [width, height]) {
                Backdrop::Color(color) => color,
                _ => egui::Color32::BLACK,
            };
            let events = if target == Some(spec.key) { events.to_vec() } else { Vec::new() };
            window.frame(events, color, |ui| self.app.show(spec.key, ui));
        }
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(None, &[]);
            for window in self.windows.values_mut() {
                window.skip_time(1.0);
            }
        }
        self.frame(None, &[]);
    }

    fn press(&mut self, window: WindowKey, at: Pos2, button: PointerButton) {
        self.frame(Some(window), &[Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let event = Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
            self.frame(Some(window), &[event]);
        }
        self.settle();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.press(WindowKey::Main, pos2(x, y), PointerButton::Primary);
    }

    fn leave(&mut self, window: WindowKey) {
        self.frame(Some(window), &[Event::PointerGone]);
        self.settle();
    }

    /// The newest dialog.
    fn dialog(&self) -> WindowKey {
        let dialogs = self.windows.keys().filter_map(|key| match key {
            WindowKey::Dialog(id) => Some(*id),
            _ => None,
        });
        dialogs.max().map_or(WindowKey::Main, WindowKey::Dialog)
    }

    fn save(&self, window: WindowKey, name: &str) {
        let path = self.folder.join(format!("{name}.png"));
        match self.windows.get(&window) {
            Some(window) => window.image().save(path).expect("the picture can be saved"),
            None => eprintln!("{name}: the window is not open"),
        }
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let folder = PathBuf::from(arguments.next().expect("an output folder"));
    std::fs::create_dir_all(&folder).unwrap();
    let data_dir = PathBuf::from(arguments.next().expect("a data folder"));
    let scale = arguments.next().and_then(|scale| scale.parse().ok()).unwrap_or(1.0);
    let mut stage = Stage::new(&data_dir, &folder, scale);
    stage.settle();
    stage.save(WindowKey::Main, "accounts");

    stage.click(610.0, 292.0);
    let _ = stage.dialog();
    stage.leave(WindowKey::Main);
}
