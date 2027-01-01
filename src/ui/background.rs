//! The picture or animation behind the interface.
//!
//! A thread decodes the file and keeps the current picture ready. The windows cut their part
//! out of it, so nothing waits for a file.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage, imageops};

use super::window::WindowKey;
use crate::platform::Videos;
use crate::theme::media::{Kind, LONGEST_SIDE};
use crate::theme::{Background, Rgb};

const LARGEST_PICTURE: [u32; 2] = [1920, 1080];
const LARGEST_FRAME: [u32; 2] = [1280, 720];
/// Time between two pictures of an animation, at least.
const FRAME: Duration = Duration::from_millis(33);

#[derive(Default)]
struct State {
    blur: u8,
    paused: bool,
    stopped: bool,
    /// Goes up with every new picture.
    number: u64,
    /// With the colors multiplied by the opacity.
    picture: Option<Arc<RgbaImage>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state());
        self.changed.notify_all();
    }

    /// Waits until `time` while keeping the blur of `picture` up to date. `None` waits forever.
    /// Returns `false` when the background is no longer needed.
    fn wait(&self, picture: Option<&RgbaImage>, time: Option<Instant>, refresh: &dyn Fn()) -> bool {
        let mut state = self.state();
        let mut blur = state.blur;
        loop {
            if state.stopped {
                return false;
            }
            if state.blur != blur
                && let Some(picture) = picture
            {
                blur = state.blur;
                drop(state);
                self.publish(picture, refresh);
                state = self.state();
                continue;
            }
            let left = time.map(|time| time.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) && !state.paused {
                return true;
            }
            state = match left.filter(|left| !left.is_zero()) {
                Some(left) => self.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0,
                None => self.changed.wait(state).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    fn publish(&self, picture: &RgbaImage, refresh: &dyn Fn()) {
        let blur = self.state().blur;
        let picture = Arc::new(blurred(picture, blur));
        self.change(|state| {
            state.picture = Some(picture);
            state.number += 1;
        });
        refresh();
    }
}

struct Worker {
    path: String,
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}

/// A finished picture of a window.
struct Finished {
    number: u64,
    size: [usize; 2],
    colors: [Rgb; 2],
    dim: u8,
    pixels: Vec<u32>,
}

pub struct Player {
    refresh: Arc<dyn Fn() + Send + Sync>,
    failed: Arc<dyn Fn(String, String) + Send + Sync>,
    worker: Option<Worker>,
    look: Background,
    finished: HashMap<WindowKey, Finished>,
    resizer: Resizer,
}

impl Player {
    /// `refresh` is called for every new picture, `failed` with the path and an explanation.
    pub fn new(
        refresh: impl Fn() + Send + Sync + 'static,
        failed: impl Fn(String, String) + Send + Sync + 'static,
    ) -> Self {
        Self {
            refresh: Arc::new(refresh),
            failed: Arc::new(failed),
            worker: None,
            look: Background::default(),
            finished: HashMap::new(),
            resizer: Resizer::new(),
        }
    }

    pub fn show(&mut self, background: &Background) {
        self.look = background.clone();
        if !background.enabled || background.path.is_empty() {
            drop(self.stop());
            return;
        }
        if let Some(worker) = &self.worker
            && worker.path == background.path
        {
            return worker.shared.change(|state| state.blur = background.blur);
        }
        drop(self.stop());
        let shared = Arc::new(Shared::default());
        shared.state().blur = background.blur;
        let (path, refresh, failed) = (background.path.clone(), self.refresh.clone(), self.failed.clone());
        let used = shared.clone();
        let work = move || {
            let file = PathBuf::from(&path);
            if let Err(error) = play(&file, &used, &*refresh)
                && !used.state().stopped
            {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                failed(path, format!("Background \"{name}\": {error}"));
            }
        };
        match thread::Builder::new().name("background".into()).spawn(work) {
            Ok(thread) => self.worker = Some(Worker { path: background.path.clone(), shared, thread }),
            Err(error) => (self.failed)(background.path.clone(), format!("The background could not start: {error}")),
        }
    }

    /// Hides the background. The file is closed when the returned thread has ended.
    pub fn stop(&mut self) -> Option<JoinHandle<()>> {
        self.finished.clear();
        let worker = self.worker.take()?;
        worker.shared.change(|state| state.stopped = true);
        Some(worker.thread)
    }

    /// Animations stand still while nobody can see them.
    pub fn pause(&self, paused: bool) {
        if let Some(worker) = &self.worker
            && worker.shared.state().paused != paused
        {
            worker.shared.change(|state| state.paused = paused);
        }
    }

    pub fn is_showing(&self, path: &str) -> bool {
        self.worker.as_ref().is_some_and(|worker| worker.path == path)
    }

    /// Forgets windows that are closed.
    pub fn keep(&mut self, is_open: impl Fn(WindowKey) -> bool) {
        self.finished.retain(|key, _| is_open(*key));
    }

    /// What is behind a window. `below` shows through transparent pictures.
    pub fn picture(&mut self, key: WindowKey, size: [usize; 2], below: Rgb) -> Option<&[u32]> {
        let (number, picture) = {
            let state = self.worker.as_ref()?.shared.state();
            (state.number, state.picture.clone()?)
        };
        let colors = [below, self.look.tint];
        let is_current = self.finished.get(&key).is_some_and(|old| {
            old.number == number && old.size == size && old.colors == colors && old.dim == self.look.dim
        });
        if !is_current {
            let pixels = compose(&mut self.resizer, &picture, size, colors, self.look.dim)?;
            self.finished.insert(key, Finished { number, size, colors, dim: self.look.dim, pixels });
        }
        self.finished.get(&key).map(|finished| finished.pixels.as_slice())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        drop(self.stop());
    }
}

fn play(path: &Path, shared: &Shared, refresh: &dyn Fn()) -> Result<(), String> {
    if !path.is_file() {
        return Err("The file does not exist. Choose another background file.".into());
    }
    match Kind::of(path) {
        Some(Kind::Picture(format)) => {
            let picture =
                read_picture(path, format).map_err(|error| format!("The image could not be decoded: {error}"))?;
            shared.publish(&picture, refresh);
            shared.wait(Some(&picture), None, refresh);
            Ok(())
        }
        Some(Kind::Gif) => play_gif(path, shared, refresh)
            .map_err(|_| "The GIF could not be decoded. Choose another background file.".into()),
        Some(_) => {
            play_video(path, shared, refresh).map_err(|error| format!("The media could not be decoded: {error}"))
        }
        None => Err("This media format is unsupported. Choose an image, GIF, or video.".into()),
    }
}

fn read_picture(path: &Path, format: image::ImageFormat) -> Result<RgbaImage, image::ImageError> {
    let mut decoder = ImageReader::with_format(BufReader::new(File::open(path)?), format).into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(prepared(picture.into_rgba8(), LARGEST_PICTURE))
}

/// Shows pictures one after another at the right time.
struct Clock<'a> {
    shared: &'a Shared,
    refresh: &'a dyn Fn(),
    due: Instant,
    shown: Option<(Instant, RgbaImage)>,
}

impl<'a> Clock<'a> {
    fn new(shared: &'a Shared, refresh: &'a dyn Fn()) -> Self {
        Self { shared, refresh, due: Instant::now(), shown: None }
    }

    /// Shows a picture for some time. Returns `false` when the background is no longer needed.
    fn show(&mut self, picture: RgbaImage, length: Duration) -> bool {
        if !self.shared.wait(self.shown.as_ref().map(|(_, picture)| picture), Some(self.due), self.refresh) {
            return false;
        }
        if self.shown.as_ref().is_none_or(|(at, _)| self.due >= *at + FRAME) {
            let picture = prepared(picture, LARGEST_FRAME);
            self.shared.publish(&picture, self.refresh);
            self.shown = Some((self.due, picture));
        }
        // After a pause or on a slow computer it goes on from here.
        self.due = (self.due + length).max(Instant::now().checked_sub(FRAME).unwrap_or(self.due));
        true
    }
}

fn play_gif(path: &Path, shared: &Shared, refresh: &dyn Fn()) -> Result<(), image::ImageError> {
    let mut clock = Clock::new(shared, refresh);
    loop {
        let mut decoder = GifDecoder::new(BufReader::new(File::open(path)?))?;
        // Themes from before the check can have a picture that is too large for the memory.
        let mut limits = Limits::default();
        (limits.max_image_width, limits.max_image_height) = (Some(LONGEST_SIDE), Some(LONGEST_SIDE));
        decoder.set_limits(limits)?;
        let frames = decoder.into_frames();
        let mut count = 0;
        for frame in frames {
            let frame = frame?;
            count += 1;
            let mut length = Duration::from(frame.delay());
            if length < Duration::from_millis(20) {
                length = Duration::from_millis(100);
            }
            if !clock.show(frame.into_buffer(), length) {
                return Ok(());
            }
        }
        match count {
            0 => return Err(std::io::Error::other("no pictures").into()),
            1 => {
                // Nothing moves, so the file does not have to be read again.
                shared.wait(clock.shown.as_ref().map(|(_, picture)| picture), None, refresh);
                return Ok(());
            }
            _ => {}
        }
    }
}

fn play_video(path: &Path, shared: &Shared, refresh: &dyn Fn()) -> Result<(), String> {
    let videos = Videos::new()?;
    let mut clock = Clock::new(shared, refresh);
    loop {
        let mut video = videos.open(path)?;
        let mut any = false;
        while let Some((picture, length)) = video.next()? {
            any = true;
            if !clock.show(picture, length) {
                return Ok(());
            }
        }
        if !any {
            return Err("The video has no pictures.".into());
        }
    }
}

/// Multiplies the colors by the opacity and makes a picture smaller when it is too large.
fn prepared(mut picture: RgbaImage, [width, height]: [u32; 2]) -> RgbaImage {
    for pixel in picture.pixels_mut() {
        let [.., alpha] = pixel.0;
        if alpha != 255 {
            for color in &mut pixel.0[..3] {
                *color = (u16::from(*color) * u16::from(alpha) / 255) as u8;
            }
        }
    }
    let ratio = (width as f32 / picture.width() as f32).min(height as f32 / picture.height() as f32);
    if ratio < 1.0 { smaller(&picture, ratio) } else { picture }
}

fn smaller(picture: &RgbaImage, ratio: f32) -> RgbaImage {
    let size = [picture.width(), picture.height()].map(|side| (side as f32 * ratio).round().max(1.0) as usize);
    resized(&mut Resizer::new(), picture, size)
        .and_then(|pixels| RgbaImage::from_raw(size[0] as u32, size[1] as u32, pixels))
        .unwrap_or_else(|| picture.clone())
}

/// Fills `size` with the middle of a picture.
fn resized(resizer: &mut Resizer, picture: &RgbaImage, [width, height]: [usize; 2]) -> Option<Vec<u8>> {
    let source = ImageRef::new(picture.width(), picture.height(), picture.as_raw(), PixelType::U8x4).ok()?;
    let mut target = Image::new(width as u32, height as u32, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .fit_into_destination(Some((0.5, 0.5)))
        .use_alpha(false);
    resizer.resize(&source, &mut target, &options).ok()?;
    Some(target.into_vec())
}

/// `amount` is 0 to 100. A blurred picture needs fewer pixels, so it gets smaller.
fn blurred(picture: &RgbaImage, amount: u8) -> RgbaImage {
    if amount == 0 {
        return picture.clone();
    }
    // As strong as in the original.
    let sigma = f32::from(amount) * 0.087;
    let factor = (sigma / 1.5).floor().clamp(1.0, 4.0);
    let small = if factor > 1.0 { smaller(picture, 1.0 / factor) } else { picture.clone() };
    imageops::fast_blur(&small, sigma / factor)
}

fn compose(
    resizer: &mut Resizer,
    picture: &RgbaImage,
    size: [usize; 2],
    [below, tint]: [Rgb; 2],
    dim: u8,
) -> Option<Vec<u32>> {
    if size.contains(&0) {
        return None;
    }
    let pixels = resized(resizer, picture, size)?;
    let strength = (u32::from(dim) * 255 + 50) / 100;
    let mix = |color: u8, alpha: u8, below: u8, tint: u8| {
        let color = u32::from(color) + u32::from(below) * u32::from(255 - alpha) / 255;
        ((color.min(255) * (255 - strength) + u32::from(tint) * strength + 127) / 255) & 0xFF
    };
    let pixels = pixels.as_chunks::<4>().0.iter().map(|[r, g, b, a]| {
        mix(*r, *a, below.0, tint.0) << 16 | mix(*g, *a, below.1, tint.1) << 8 | mix(*b, *a, below.2, tint.2)
    });
    Some(pixels.collect())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba};

    use super::*;

    const BELOW: Rgb = Rgb(1, 2, 3);

    fn player() -> (Player, Receiver<String>) {
        let (sender, receiver) = channel();
        (Player::new(|| {}, move |_, text| sender.send(text).unwrap()), receiver)
    }

    fn look(path: &Path) -> Background {
        Background { enabled: true, path: path.to_string_lossy().into_owned(), blur: 0, dim: 0, tint: Rgb(0, 0, 0) }
    }

    fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(result) = check() {
                return result;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "nothing happened");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn pixel(player: &mut Player, size: [usize; 2], at: usize) -> u32 {
        until(|| player.picture(WindowKey::Main, size, BELOW).map(|pixels| pixels[at]))
    }

    #[test]
    fn a_picture_fills_the_window_and_is_tinted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.png");
        RgbaImage::from_fn(300, 100, |x, _| match x {
            0..100 => Rgba([255, 0, 0, 255]),
            100..200 => Rgba([0, 255, 0, 255]),
            _ => Rgba([0, 0, 255, 255]),
        })
        .save(&path)
        .unwrap();
        let (mut player, _) = player();
        player.show(&look(&path));
        assert_eq!(pixel(&mut player, [100, 100], 5050), 0x00FF00);
        assert_eq!(pixel(&mut player, [300, 100], 5), 0xFF0000);
        player.show(&Background { dim: 50, tint: Rgb(255, 255, 255), ..look(&path) });
        assert_eq!(pixel(&mut player, [300, 100], 5), 0xFF8080);
        player.show(&Background { enabled: false, ..look(&path) });
        assert!(player.picture(WindowKey::Main, [10, 10], BELOW).is_none());
    }

    #[test]
    fn a_gif_with_one_picture_is_read_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("still.gif");
        let frame = Frame::from_parts(
            RgbaImage::from_pixel(20, 20, Rgba([255, 0, 0, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(20, 1),
        );
        GifEncoder::new(File::create(&path).unwrap()).encode_frame(frame).unwrap();
        let (mut player, _) = player();
        player.show(&look(&path));
        assert_eq!(pixel(&mut player, [20, 20], 5), 0xFF0000);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(player.worker.as_ref().unwrap().shared.state().number, 1);
        player.show(&Background { blur: 50, ..look(&path) });
        until(|| (player.worker.as_ref()?.shared.state().number == 2).then_some(()));
    }

    #[test]
    fn blur_softens_edges_and_keeps_colors() {
        let picture = RgbaImage::from_fn(200, 200, |x, _| Rgba([if x < 100 { 0 } else { 255 }, 90, 90, 255]));
        let soft = compose(&mut Resizer::new(), &blurred(&picture, 100), [200, 200], [BELOW; 2], 0).unwrap();
        assert!((20..120).contains(&(soft[20_095] >> 16)), "{:06x}", soft[20_095]);
        assert_eq!(soft[20_199], 0xFF5A5A);
        assert_eq!(soft[0], 0x005A5A);
    }

    #[test]
    fn transparent_pictures_show_the_window_color() {
        let clear = RgbaImage::new(20, 20);
        assert_eq!(compose(&mut Resizer::new(), &clear, [5, 5], [BELOW; 2], 0).unwrap(), [0x010203; 25]);
    }

    #[test]
    fn animations_run_until_nobody_sees_them() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.gif");
        let mut encoder = GifEncoder::new(File::create(&path).unwrap());
        for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            let delay = Delay::from_saturating_duration(Duration::from_millis(40));
            let picture = RgbaImage::from_pixel(4, 4, Rgba(color));
            encoder.encode_frame(Frame::from_parts(picture, 0, 0, delay)).unwrap();
        }
        drop(encoder);
        let (mut player, _) = player();
        player.show(&look(&path));
        for color in [0xFF0000, 0x0000FF, 0xFF0000] {
            until(|| (pixel(&mut player, [4, 4], 0) == color).then_some(()));
        }
        player.pause(true);
        thread::sleep(Duration::from_millis(60));
        let number = player.worker.as_ref().unwrap().shared.state().number;
        thread::sleep(Duration::from_millis(120));
        assert_eq!(player.worker.as_ref().unwrap().shared.state().number, number);
        player.pause(false);
        until(|| (player.worker.as_ref().unwrap().shared.state().number > number).then_some(()));
        player.stop().unwrap().join().unwrap();
    }

    #[test]
    fn problems_are_explained() {
        // 32639 x 32639 pixels, one of them is written.
        const HUGE: &str = "GIF89a\x7F\x7F\x7F\x7F\0\0\0,\0\0\0\0\x7F\x7F\x7F\x7F\0\x02\x02D\x01\0;";
        let folder = tempfile::tempdir().unwrap();
        for (name, content, text) in [
            ("gone.png", None, "does not exist"),
            ("bad.exe", Some("MZ"), "unsupported"),
            ("broken.png", Some("broken"), "The image could not be decoded"),
            ("broken.gif", Some("broken"), "The GIF could not be decoded"),
            ("huge.gif", Some(HUGE), "The GIF could not be decoded"),
            ("broken.mp4", Some("broken"), "The media could not be decoded"),
        ] {
            let path = folder.path().join(name);
            if let Some(content) = content {
                std::fs::write(&path, content).unwrap();
            }
            let (mut player, failures) = player();
            player.show(&look(&path));
            let failure = failures.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(failure.starts_with(&format!("Background \"{name}\": ")) && failure.contains(text), "{failure}");
        }
    }
}
