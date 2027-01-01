//! Opens the windows, feeds them input and shows the painted frames.
//!
//! The program describes the windows it wants, see [`Shell::windows`]. The host makes
//! the operating system match that list.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Pos2, Vec2, ViewportId, ViewportInfo};
use egui_winit::ActionRequested;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::keyboard::ModifiersState;
use winit::window::{CursorIcon, Icon, Window, WindowId, WindowLevel};

use super::raster::{Backdrop, Canvas, Renderer};
use super::recorder::KeyInput;
use super::widgets::motion::{Motion, set_motion};
use super::window::{Placement, WindowKey, WindowNews, WindowRequest, WindowSpec};
use crate::platform::screen;
use crate::say;

/// The program behind the windows.
pub trait Shell {
    /// Every window that should be open now, owners before the windows they own.
    fn windows(&mut self, ctx: &egui::Context) -> Vec<WindowSpec>;

    /// Draws one window.
    fn show(&mut self, key: WindowKey, ui: &mut egui::Ui);

    /// What is behind the interface, for a window of `size` pixels.
    fn backdrop(&mut self, key: WindowKey, size: [usize; 2]) -> Backdrop<'_>;

    fn news(&mut self, key: WindowKey, news: WindowNews);

    /// Runs finished background work and due timers. Returns when to call again.
    fn tick(&mut self, now: Instant) -> Option<Instant>;

    /// When [`Self::tick`] has to be called next. A click or a key can have started a new timer.
    fn next_tick(&self) -> Option<Instant>;

    /// Whether something has happened in [`Self::tick`] since the last question, so the windows are drawn again.
    fn has_news(&mut self) -> bool;

    /// A key before the interface gets it. Returns whether the interface should not.
    fn key(&mut self, window: WindowKey, input: &KeyInput) -> bool;

    /// What single windows should do now.
    fn requests(&mut self) -> Vec<(WindowKey, WindowRequest)>;

    /// The program wants to end.
    fn finished(&self) -> bool;
}

/// Messages from other threads.
#[derive(Debug)]
pub enum Wake {
    /// Background work finished, call [`Shell::tick`].
    Tick,
    Repaint(ViewportId, Instant),
}

/// Lets other threads wake the interface.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)();
    }
}

type Surface = softbuffer::Surface<OwnedDisplayHandle, Arc<Window>>;

struct OpenWindow {
    window: Arc<Window>,
    surface: Surface,
    input: egui_winit::State,
    info: ViewportInfo,
    spec: WindowSpec,
    repaint_at: Option<Instant>,
    painted_at: Instant,
    shown: bool,
    enabled: bool,
}

/// Repainting more often than this helps nobody.
const FRAME: Duration = Duration::from_millis(7);
/// How often a window next to the mouse follows it.
const FOLLOW: Duration = Duration::from_millis(150);

pub struct Host<S> {
    ctx: egui::Context,
    renderer: Renderer,
    open: HashMap<WindowKey, OpenWindow>,
    keys: HashMap<WindowId, WindowKey>,
    /// Shift, Ctrl and so on that are held down.
    modifiers: ModifiersState,
    display: Option<softbuffer::Context<OwnedDisplayHandle>>,
    icon: Option<Icon>,
    shell: S,
    wake_at: Option<Instant>,
    failure: Option<String>,
}

pub fn event_loop(
    hook: impl FnMut(*const std::ffi::c_void) -> bool + 'static,
) -> Result<EventLoop<Wake>, String> {
    let mut builder = EventLoop::<Wake>::with_user_event();
    #[cfg(windows)]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_msg_hook(hook);
    }
    #[cfg(not(windows))]
    let _ = hook;
    builder.build().map_err(|error| error.to_string())
}

pub fn waker(event_loop: &EventLoop<Wake>) -> Waker {
    let proxy: EventLoopProxy<Wake> = event_loop.create_proxy();
    Waker::new(move || {
        // Fails only when the event loop is gone.
        let _ = proxy.send_event(Wake::Tick);
    })
}

/// Runs until the program is finished. Returns the program for its last clean-up.
pub fn run<S: Shell>(
    event_loop: EventLoop<Wake>,
    icon: Option<image::RgbaImage>,
    motion: Motion,
    shell: S,
) -> (S, Result<(), String>) {
    let (ctx, renderer) = super::new_context();
    set_motion(&ctx, motion);
    let proxy = event_loop.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(Wake::Repaint(info.viewport_id, Instant::now() + info.delay));
    });
    let icon = icon.and_then(|image| {
        let (width, height) = image.dimensions();
        Icon::from_rgba(image.into_raw(), width, height).ok()
    });
    let mut host = Host {
        ctx,
        renderer,
        open: HashMap::new(),
        keys: HashMap::new(),
        display: None,
        icon,
        shell,
        wake_at: None,
        modifiers: ModifiersState::empty(),
        failure: None,
    };
    let result = event_loop.run_app(&mut host).map_err(|error| error.to_string());
    // Windows have to be gone before the display connection.
    host.open.clear();
    host.display = None;
    let result = host.failure.map_or(result, Err);
    (host.shell, result)
}

/// The open windows that are closed, those they own first. Windows destroys a window together with its owner. One that is
/// still wanted is opened again with another owner, otherwise it would block the program without being there.
fn closing(open: &[(WindowKey, Option<WindowKey>)], is_wanted: impl Fn(WindowKey) -> bool) -> Vec<WindowKey> {
    let mut gone: Vec<WindowKey> = open.iter().map(|(key, _)| *key).filter(|key| !is_wanted(*key)).collect();
    let mut index = 0;
    while let Some(owner) = gone.get(index).copied() {
        let owned = open.iter().filter(|(_, other)| *other == Some(owner)).map(|(key, _)| *key);
        let more: Vec<WindowKey> = owned.filter(|key| !gone.contains(key)).collect();
        gone.extend(more);
        index += 1;
    }
    gone.reverse();
    gone
}

fn viewport_id(key: WindowKey) -> ViewportId {
    ViewportId::from_hash_of(key)
}

impl<S: Shell> Host<S> {
    /// Opens, closes and changes windows until they match the program.
    fn arrange(&mut self, event_loop: &ActiveEventLoop) {
        if self.shell.finished() {
            event_loop.exit();
            return;
        }
        let wanted = self.shell.windows(&self.ctx);
        // The password window can have been left just now. Without windows nothing would ask again.
        if self.shell.finished() {
            event_loop.exit();
            return;
        }
        let owners: Vec<_> = self.open.iter().map(|(key, open)| (*key, open.spec.owner)).collect();
        let gone = closing(&owners, |key| wanted.iter().any(|spec| spec.key == key));

        // Give the input back before the dialog goes away, otherwise another program
        // is brought to the front.
        let blocker = wanted.iter().rev().find(|spec| spec.modal && spec.visible).map(|spec| spec.key);
        for (key, open) in &mut self.open {
            let enabled = blocker.is_none_or(|blocker| blocker == *key);
            if open.enabled != enabled {
                open.enabled = enabled;
                #[cfg(windows)]
                {
                    use winit::platform::windows::WindowExtWindows;
                    open.window.set_enable(enabled);
                }
            }
        }
        let mut refocus = None;
        for key in gone {
            if let Some(open) = self.open.remove(&key) {
                self.keys.remove(&open.window.id());
                if open.window.has_focus() {
                    refocus = open.spec.owner;
                }
            }
        }
        if let Some(owner) = refocus.and_then(|key| self.open.get(&key))
            && owner.spec.visible
        {
            owner.window.focus_window();
        }

        for spec in wanted {
            let key = spec.key;
            if let Some(open) = self.open.get_mut(&key) {
                if open.spec != spec {
                    apply(open, spec);
                }
            } else {
                match self.create(event_loop, spec) {
                    Ok(open) => {
                        self.keys.insert(open.window.id(), key);
                        self.open.insert(key, open);
                        self.paint(event_loop, key);
                    }
                    Err(error) => {
                        self.failure = Some(format!("A window could not be opened: {error}"));
                        event_loop.exit();
                        return;
                    }
                }
            }
        }
        for (key, request) in self.shell.requests() {
            let Some(open) = self.open.get_mut(&key) else { continue };
            match request {
                WindowRequest::Focus => {
                    open.window.set_minimized(false);
                    // A window that waits for a dialog would cover it and take no clicks.
                    let front = blocker.filter(|blocker| self.open.contains_key(blocker)).unwrap_or(key);
                    if let Some(front) = self.open.get(&front) {
                        front.window.focus_window();
                    }
                }
                WindowRequest::Minimize => open.window.set_minimized(true),
                WindowRequest::ToggleMaximized => open.window.set_maximized(!open.window.is_maximized()),
                WindowRequest::Copy(text) => open.input.set_clipboard_text(text),
                WindowRequest::CopySecret(text) => {
                    if let Err(error) = crate::platform::copy_secret(text) {
                        say!("[ERROR] Could not copy to the clipboard: {error}");
                    }
                }
            }
        }
    }

    fn create(&self, event_loop: &ActiveEventLoop, spec: WindowSpec) -> Result<OpenWindow, String> {
        let owner = spec.owner.and_then(|key| self.open.get(&key));
        let monitor = owner
            .and_then(|owner| owner.window.current_monitor())
            .or_else(|| event_loop.primary_monitor())
            .or_else(|| event_loop.available_monitors().next());
        let scale = monitor.as_ref().map_or(1.0, |monitor| monitor.scale_factor());

        let mut attributes = Window::default_attributes()
            .with_title(spec.title.clone())
            .with_inner_size(LogicalSize::new(spec.size.x, spec.size.y))
            .with_resizable(spec.resizable)
            .with_decorations(spec.framed)
            .with_visible(false)
            .with_window_icon(self.icon.clone())
            .with_window_level(level(&spec));
        if let Some(min) = spec.min_size {
            attributes = attributes.with_min_inner_size(LogicalSize::new(min.x, min.y));
        }
        if spec.framed && spec.modal {
            attributes = attributes.with_enabled_buttons(winit::window::WindowButtons::CLOSE);
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
            attributes = attributes
                .with_skip_taskbar(!spec.taskbar)
                .with_drag_and_drop(false)
                .with_class_name("RobloxAccountManager")
                .with_undecorated_shadow(false)
                .with_taskbar_icon(self.icon.clone());
            if spec.passive {
                attributes = attributes.with_corner_preference(CornerPreference::RoundSmall).with_border_color(None);
            } else if !spec.framed {
                attributes = attributes.with_corner_preference(corners(&spec));
            }
            if let Some(owner) = owner.and_then(|owner| hwnd(&owner.window)) {
                attributes = attributes.with_owner_window(owner);
            }
        }

        let size: PhysicalSize<u32> = LogicalSize::new(spec.size.x, spec.size.y).to_physical(scale);
        let position = match spec.placement {
            Placement::At(at) => Some(PhysicalPosition::new(at.x.round() as i32, at.y.round() as i32)),
            Placement::Over(key) => self.open.get(&key).and_then(|other| {
                let at = other.window.outer_position().ok()?;
                let around = other.window.outer_size();
                Some(PhysicalPosition::new(
                    at.x + (around.width as i32 - size.width as i32) / 2,
                    at.y + (around.height as i32 - size.height as i32) / 2,
                ))
            }),
            Placement::Mouse => Some(beside_mouse(size)),
            Placement::ScreenCenter => None,
        };
        let position = position.or_else(|| {
            let monitor = monitor.as_ref()?;
            let (at, around) = (monitor.position(), monitor.size());
            Some(PhysicalPosition::new(
                at.x + (around.width as i32 - size.width as i32) / 2,
                at.y + (around.height as i32 - size.height as i32) / 2,
            ))
        });
        if let Some(mut position) = position {
            // Keep the title bar of dialogs reachable.
            if let Some(monitor) = &monitor
                && (spec.framed || spec.owner.is_some())
            {
                position.x = position.x.max(monitor.position().x);
                position.y = position.y.max(monitor.position().y);
            }
            attributes = attributes.with_position(position);
        }

        let window = Arc::new(event_loop.create_window(attributes).map_err(|e| e.to_string())?);
        if spec.passive {
            let _ = window.set_cursor_hittest(false);
        }
        let display = self.display.as_ref().ok_or("the display is not ready")?;
        let surface = softbuffer::Surface::new(display, window.clone()).map_err(|e| e.to_string())?;
        let input = egui_winit::State::new(
            self.ctx.clone(),
            viewport_id(spec.key),
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(4096),
        );
        Ok(OpenWindow {
            window,
            surface,
            input,
            info: ViewportInfo::default(),
            spec,
            repaint_at: None,
            painted_at: Instant::now() - FRAME,
            shown: false,
            enabled: true,
        })
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop, key: WindowKey) {
        let Some(open) = self.open.get_mut(&key) else { return };
        let size = open.window.inner_size();
        let sides = (NonZeroU32::new(size.width), NonZeroU32::new(size.height));
        let (Some(width), Some(height), false) = (sides.0, sides.1, is_minimized(&open.window)) else {
            open.repaint_at = None;
            return;
        };
        let id = viewport_id(key);
        egui_winit::update_viewport_info(&mut open.info, &self.ctx, &open.window, !open.shown);
        let mut input = open.input.take_egui_input(&open.window);
        input.viewports = std::iter::once((id, open.info.clone())).collect();
        input.events.extend(super::widgets::take_injected(&self.ctx));
        open.info.events.clear();

        let shell = &mut self.shell;
        let output = self.ctx.run_ui(input, |ui| shell.show(key, ui));
        let scale = output.pixels_per_point;
        self.renderer.update_textures(output.textures_delta);
        open.input.handle_platform_output(&open.window, output.platform_output);
        open.repaint_at = None;
        open.painted_at = Instant::now();

        let pixels = [width.get() as usize, height.get() as usize];
        let drawn = open.surface.resize(width, height).and_then(|()| {
            let mut buffer = open.surface.buffer_mut()?;
            self.renderer.paint(
                &self.ctx,
                &mut Canvas { pixels: &mut buffer, width: pixels[0], height: pixels[1] },
                shell.backdrop(key, pixels),
                output.shapes,
                scale,
            );
            open.window.pre_present_notify();
            buffer.present()
        });
        if let Err(error) = drawn {
            // The window can disappear between two events, the next paint will work.
            log::warn!("Painting failed: {error}");
        }
        if !open.shown {
            open.shown = true;
            if open.spec.visible {
                open.window.set_visible(true);
                // Windows forgets what was painted while the window was hidden.
                show_again(&mut open.surface);
                if !open.spec.passive {
                    open.window.focus_window();
                }
            }
        }

        let mut close = false;
        for (target, viewport) in output.viewport_output {
            if target != id {
                continue;
            }
            if viewport.repaint_delay < Duration::from_secs(3600) {
                open.repaint_at = Some(Instant::now() + viewport.repaint_delay);
            }
            let mut requests = Vec::new();
            let mut events = Vec::new();
            for command in viewport.commands {
                if matches!(command, egui::ViewportCommand::Close) {
                    close = true;
                    continue;
                }
                egui_winit::process_viewport_commands(
                    &self.ctx,
                    &mut open.info,
                    [command],
                    &open.window,
                    &mut requests,
                );
            }
            for request in requests {
                match request {
                    ActionRequested::Cut => events.push(egui::Event::Cut),
                    ActionRequested::Copy => events.push(egui::Event::Copy),
                    ActionRequested::Paste => {
                        events.extend(open.input.clipboard_text().map(egui::Event::Paste));
                    }
                    _ => {}
                }
            }
            if !events.is_empty() {
                open.input.egui_input_mut().events.extend(events);
                open.repaint_at = Some(Instant::now());
            }
        }
        if close {
            self.shell.news(key, WindowNews::CloseRequested);
        }
        self.arrange(event_loop);
    }

    fn tick(&mut self, event_loop: &ActiveEventLoop, now: Instant) {
        self.wake_at = self.shell.tick(now);
        if self.shell.has_news() {
            self.repaint_all();
        }
        self.arrange(event_loop);
    }

    fn repaint_all(&mut self) {
        for open in self.open.values_mut() {
            open.repaint_at = Some(Instant::now());
        }
    }

    fn scale_of(&self, key: WindowKey) -> f32 {
        self.open.get(&key).map_or(1.0, |open| open.window.scale_factor() as f32)
    }
}

/// Puts the last frame on the screen once more, where the system still has it.
fn show_again(surface: &mut Surface) {
    let shown = surface.buffer_mut().and_then(|buffer| if buffer.age() == 1 { buffer.present() } else { Ok(()) });
    if let Err(error) = shown {
        log::warn!("Painting failed: {error}");
    }
}

/// Windows gives a minimized window without a frame a small size instead of none.
fn is_minimized(window: &Window) -> bool {
    window.is_minimized().unwrap_or(false)
}

/// Where a window of this size is next to the mouse and still on the screen.
fn beside_mouse(size: PhysicalSize<u32>) -> PhysicalPosition<i32> {
    const EDGE: i32 = 8;
    let [x, y] = screen::cursor().map(|side| side + 5);
    let Some(room) = screen::work_area() else { return PhysicalPosition::new(x, y) };
    let place = |at: i32, size: u32, first: i32, last: i32| at.min(last - size as i32 - EDGE).max(first + EDGE);
    PhysicalPosition::new(
        place(x, size.width, room.left, room.right),
        place(y, size.height, room.top, room.bottom),
    )
}

fn level(spec: &WindowSpec) -> WindowLevel {
    if spec.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }
}

/// Corners of a window without the frame of Windows.
#[cfg(windows)]
fn corners(spec: &WindowSpec) -> winit::platform::windows::CornerPreference {
    use winit::platform::windows::CornerPreference;
    if spec.rounded { CornerPreference::Round } else { CornerPreference::DoNotRound }
}

fn apply(open: &mut OpenWindow, spec: WindowSpec) {
    let window = &open.window;
    if open.spec.title != spec.title {
        window.set_title(&spec.title);
    }
    if open.spec.on_top != spec.on_top {
        window.set_window_level(level(&spec));
    }
    if open.spec.min_size != spec.min_size {
        window.set_min_inner_size(spec.min_size.map(|size| LogicalSize::new(size.x, size.y)));
    }
    // The user changed the interface while a dialog is open.
    if open.spec.framed != spec.framed {
        window.set_decorations(spec.framed);
    }
    #[cfg(windows)]
    if open.spec.rounded != spec.rounded || open.spec.framed != spec.framed {
        use winit::platform::windows::{CornerPreference, WindowExtWindows};
        window.set_corner_preference(if spec.framed { CornerPreference::Default } else { corners(&spec) });
    }
    if open.spec.size != spec.size || open.spec.framed != spec.framed {
        let _ = window.request_inner_size(LogicalSize::new(spec.size.x, spec.size.y));
    }
    if open.spec.placement != spec.placement
        && let Placement::At(at) = spec.placement
    {
        window.set_outer_position(PhysicalPosition::new(at.x.round() as i32, at.y.round() as i32));
    }
    if open.spec.visible != spec.visible {
        window.set_visible(spec.visible);
        if spec.visible {
            window.set_minimized(false);
            window.focus_window();
        }
        open.repaint_at = Some(Instant::now());
    }
    open.spec = spec;
}

#[cfg(windows)]
pub fn hwnd(window: &Window) -> Option<isize> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

impl<S: Shell> ApplicationHandler<Wake> for Host<S> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.display.is_none() {
            match softbuffer::Context::new(event_loop.owned_display_handle()) {
                Ok(display) => self.display = Some(display),
                Err(error) => {
                    self.failure = Some(error.to_string());
                    event_loop.exit();
                    return;
                }
            }
        }
        self.wake_at = self.shell.tick(Instant::now());
        self.arrange(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Tick => {
                self.tick(event_loop, Instant::now());
            }
            Wake::Repaint(id, at) => {
                for (key, open) in &mut self.open {
                    if viewport_id(*key) == id && open.repaint_at.is_none_or(|current| at < current) {
                        open.repaint_at = Some(at);
                    }
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(key) = self.keys.get(&id).copied() else { return };
        if matches!(event, WindowEvent::RedrawRequested) {
            self.paint(event_loop, key);
            return;
        }
        let scale = self.scale_of(key);
        let Some(open) = self.open.get_mut(&key) else { return };
        let news = match &event {
            WindowEvent::CloseRequested => open.enabled.then_some(WindowNews::CloseRequested),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 && !is_minimized(&open.window) => {
                let logical = Vec2::new(size.width as f32, size.height as f32) / scale;
                open.spec.size = logical;
                open.window.request_redraw();
                Some(WindowNews::Resized(logical))
            }
            WindowEvent::Resized(_) => Some(WindowNews::Minimized(true)),
            WindowEvent::Moved(at) => Some(WindowNews::Moved(Pos2::new(at.x as f32, at.y as f32))),
            WindowEvent::Focused(focused) => Some(WindowNews::Focused(*focused)),
            _ => None,
        };
        // A dialog takes every click and key until it is closed. Windows does this by
        // itself, other systems need help.
        let blocked = !open.enabled
            && matches!(
                event,
                WindowEvent::MouseInput { .. }
                    | WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::Ime(_)
            );
        let mut taken = false;
        if let WindowEvent::ModifiersChanged(modifiers) = &event {
            self.modifiers = modifiers.state();
        }
        if let WindowEvent::KeyboardInput { event, is_synthetic: false, .. } = &event
            && !blocked
            && let Some(input) = KeyInput::new(event, self.modifiers)
        {
            taken = self.shell.key(key, &input);
        }
        if blocked {
            open.window.set_cursor(CursorIcon::Default);
        } else if !taken {
            let response = open.input.on_window_event(&open.window, &event);
            if response.repaint {
                let at = Instant::now().max(open.painted_at + FRAME);
                if open.repaint_at.is_none_or(|current| at < current) {
                    open.repaint_at = Some(at);
                }
            }
        }
        if let Some(news) = news {
            // First, the size of a window that fills the screen is not one to remember.
            if matches!(news, WindowNews::Resized(_)) {
                let maximized = open.window.is_maximized();
                self.shell.news(key, WindowNews::Maximized(maximized));
            }
            self.shell.news(key, news);
            self.arrange(event_loop);
        }
        let acted = matches!(
            event,
            WindowEvent::MouseInput { state: ElementState::Released, .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseWheel { .. }
        );
        if acted {
            // A click in one window can change what the others show.
            self.repaint_all();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        self.wake_at = self.shell.next_tick();
        if self.wake_at.is_some_and(|at| at <= now) {
            self.tick(event_loop, now);
        }
        let mut next = self.wake_at;
        for open in self.open.values_mut() {
            if open.spec.placement == Placement::Mouse {
                open.window.set_outer_position(beside_mouse(open.window.outer_size()));
                let again = now + FOLLOW;
                next = Some(next.map_or(again, |next| next.min(again)));
            }
            let Some(at) = open.repaint_at else { continue };
            if !open.spec.visible {
                open.repaint_at = None;
                continue;
            }
            if at <= now {
                open.repaint_at = None;
                open.window.request_redraw();
            } else if next.is_none_or(|next| at < next) {
                next = Some(at);
            }
        }
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_closes_with_its_owner() {
        let [first, second, third, other] = [1, 2, 3, 4].map(WindowKey::Dialog);
        let main = WindowKey::Main;
        let open =
            [(main, None), (first, Some(main)), (second, Some(first)), (third, Some(second)), (other, Some(main))];
        // The second one is a message that is still wanted when the window below it closes.
        assert_eq!(closing(&open, |key| key != first), [third, second, first]);
        assert!(closing(&open, |_| true).is_empty());
    }
}
