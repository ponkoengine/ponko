//! Adapter for an already-created winit window. Never creates an event loop.
#![deny(missing_docs)]
use crate::error::{Error, ErrorKind};
use crate::window::*;
use crate::window::{unsupported, validate_web};
use glam::{IVec2, UVec2};
use std::sync::atomic::Ordering;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use winit::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    monitor::MonitorHandle,
    window::{CursorGrabMode, Fullscreen, Window, WindowLevel},
};

pub(super) type CursorQueue = Rc<RefCell<Option<winit::window::CustomCursorSource>>>;

/// How the game wants the cursor, and whether the mouse is captured
/// (`Input::capture_mouse`), which goes first.
#[derive(Clone, Copy)]
pub(super) struct CursorState {
    pub(super) hidden: bool,
    pub(super) confined: bool,
    pub(super) captured: bool,
}

impl CursorState {
    pub(super) const FREE: Self = Self {
        hidden: false,
        confined: false,
        captured: false,
    };

    /// Gives the cursor to the window as it is wanted now. The error says
    /// that the system refused to hold it.
    pub(super) fn apply(self, window: &Window) -> Result<(), winit::error::ExternalError> {
        // A browser hides a captured cursor by itself, once it has it.
        window.set_cursor_visible(!self.hidden && !(self.captured && cfg!(not(target_arch = "wasm32"))));
        if self.captured {
            window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
        } else if self.confined {
            window.set_cursor_grab(CursorGrabMode::Confined)
        } else {
            window.set_cursor_grab(CursorGrabMode::None)
        }
    }
}
pub(super) struct Backend {
    pub(super) window: Arc<Window>,
    pub(super) cursor: CursorQueue,
    pub(super) cursor_state: Rc<Cell<CursorState>>,
    render_monitor: RefCell<Option<RenderMonitor>>,
    /// Bumped by the event loop when the window changes (see `state`).
    epoch: StateEpoch,
    /// The last state read, with the epoch and time it was read at.
    state_cache: std::sync::Mutex<Option<(u64, web_time::Instant, WindowState)>>,
    #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
    clipboard: Option<arboard::Clipboard>,
    #[cfg(target_arch = "wasm32")]
    clipboard: Rc<RefCell<Option<Result<String, Error>>>>,
    #[cfg(target_arch = "wasm32")]
    pending: bool,
}
/// Counts the window's changes (resized, moved, rescaled, focused,
/// occluded, or asked to change): the event loop bumps it, and the window
/// service reads its state from the system again when it moved on.
pub(super) type StateEpoch = Arc<std::sync::atomic::AtomicU64>;

/// The longest a window state is kept without a change seen: a change
/// the system announces with no event (another display plugged in) is
/// picked up within it.
const STATE_REFRESH: std::time::Duration = std::time::Duration::from_secs(5);

/// The state kept in `cache` while the epoch it was read at is `epoch`
/// and it is younger than [`STATE_REFRESH`]; else `read`'s, kept.
fn cached_state(
    cache: &mut Option<(u64, web_time::Instant, WindowState)>,
    epoch: u64,
    now: web_time::Instant,
    read: impl FnOnce() -> WindowState,
) -> WindowState {
    if let Some((seen, at, state)) = cache.as_ref()
        && *seen == epoch
        && now.saturating_duration_since(*at) < STATE_REFRESH
    {
        return state.clone();
    }
    let state = read();
    *cache = Some((epoch, now, state.clone()));
    state
}

struct RenderMonitor {
    handle: MonitorHandle,
    display_size: PhysicalSize<u32>,
    panel_size: Option<UVec2>,
}

impl Backend {
    pub(super) fn new(
        window: Arc<Window>,
        cursor: CursorQueue,
        cursor_state: Rc<Cell<CursorState>>,
        epoch: StateEpoch,
    ) -> Self {
        Self {
            window,
            cursor,
            cursor_state,
            render_monitor: RefCell::default(),
            epoch,
            state_cache: std::sync::Mutex::new(None),
            #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
            clipboard: None,
            #[cfg(target_arch = "wasm32")]
            clipboard: Rc::default(),
            #[cfg(target_arch = "wasm32")]
            pending: false,
        }
    }
    fn fullscreen(&self, mode: &WindowMode) -> Result<Option<Fullscreen>, Error> {
        let monitors: Vec<_> = self.window.available_monitors().collect();
        fullscreen_on(&monitors, mode)
    }
    /// The window's state as the system reports it now.
    fn read_state(&self) -> WindowState {
        let mode = match self.window.fullscreen() {
            None => WindowMode::Windowed,
            Some(Fullscreen::Borderless(m)) => {
                WindowMode::Borderless(m.and_then(|m| self.window.available_monitors().position(|x| x == m)))
            }
            Some(Fullscreen::Exclusive(v)) => WindowMode::Exclusive(
                self.window
                    .available_monitors()
                    .position(|m| m == v.monitor())
                    .unwrap_or(0),
                video(&v),
            ),
        };
        WindowState {
            physical_size: {
                let size = crate::render::surface_size(&self.window);
                UVec2::new(size.width, size.height)
            },
            scale_factor: self.window.scale_factor() as f32,
            focused: self.window.has_focus(),
            minimized: self.window.is_minimized().unwrap_or(false),
            mode,
            monitor: self
                .window
                .current_monitor()
                .and_then(|m| self.window.available_monitors().position(|v| v == m)),
            physical_position: self.window.outer_position().ok().map(|p| IVec2::new(p.x, p.y)),
            maximized: self.window.is_maximized(),
        }
    }
}
/// The winit fullscreen state for `mode` on these monitors.
pub(super) fn fullscreen_on(monitors: &[MonitorHandle], mode: &WindowMode) -> Result<Option<Fullscreen>, Error> {
    Ok(match mode {
        WindowMode::Windowed => None,
        WindowMode::Borderless(None) => Some(Fullscreen::Borderless(None)),
        WindowMode::Borderless(Some(i)) => Some(Fullscreen::Borderless(Some(
            monitors.get(*i).ok_or_else(|| Error::new(ErrorKind::NotFound,"cannot switch fullscreen: monitor disconnected; refresh monitors and select a connected display"))?.clone(),
        ))),
        WindowMode::Exclusive(i, m) => {
            if cfg!(target_arch = "wasm32") {
                return Err(unsupported("cannot switch exclusive fullscreen on web; choose borderless from a user gesture"));
            }
            let monitor = monitors.get(*i).ok_or_else(|| Error::new(ErrorKind::NotFound,"cannot switch fullscreen: monitor disconnected; refresh monitors and select a connected display"))?;
            let found = monitor
                .video_modes()
                .find(|v| video(v) == *m)
                .ok_or_else(|| Error::new(ErrorKind::NotFound,"cannot switch exclusive mode: mode is gone; refresh the video mode list and select an advertised mode"))?;
            Some(Fullscreen::Exclusive(found))
        }
    })
}
/// The icon in the program itself, where `ponko package` puts it.
#[cfg(target_os = "windows")]
pub(super) fn program_icon() -> Option<winit::window::Icon> {
    use winit::platform::windows::IconExtWindows;
    winit::window::Icon::from_resource(1, None).ok()
}

/// A connected display as the window service reports it; `primary` is the
/// OS's primary display, if it names one.
pub(super) fn monitor_info(m: &MonitorHandle, primary: Option<&MonitorHandle>) -> Monitor {
    Monitor {
        primary: primary == Some(m),
        name: m.name(),
        position: IVec2::new(m.position().x, m.position().y),
        size: UVec2::new(m.size().width, m.size().height),
        scale_factor: m.scale_factor() as f32,
        refresh_millihertz: m.refresh_rate_millihertz(),
        modes: m.video_modes().map(|v| video(&v)).collect(),
        variable_refresh: crate::render::refresh_range::of_monitor(m),
    }
}
/// The attributes the first window is created with, so it opens with
/// `settings` (its title is set by the caller) instead of being changed after
/// it is shown. `fullscreen` is `settings.mode` resolved on the monitors.
/// Desktop only: the web's canvas is sized by the page.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn first_window_attributes(
    attributes: winit::window::WindowAttributes,
    settings: &WindowSettings,
    fullscreen: Option<Fullscreen>,
) -> winit::window::WindowAttributes {
    let logical = |v: glam::Vec2| LogicalSize::new(v.x, v.y);
    let mut attributes = attributes.with_inner_size(logical(settings.size));
    attributes.min_inner_size = settings.min_size.map(|v| logical(v).into());
    attributes.max_inner_size = settings.max_size.map(|v| logical(v).into());
    attributes.position = settings
        .physical_position
        .map(|p| PhysicalPosition::new(p.x, p.y).into());
    attributes
        .with_maximized(settings.maximized && fullscreen.is_none())
        .with_fullscreen(fullscreen)
        .with_decorations(settings.decorations)
        .with_resizable(settings.resizable)
        .with_window_level(if settings.always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        })
}
#[cfg(not(target_arch = "wasm32"))]
fn panel_size(monitor: &MonitorHandle) -> Option<UVec2> {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::MonitorHandleExtMacOS;
        if let Some(size) = macos_panel_size(monitor.native_id()) {
            return Some(size);
        }
    }
    let size = monitor.size();
    inferred_native_size(
        monitor
            .video_modes()
            .map(|mode| UVec2::new(mode.size().width, mode.size().height)),
        UVec2::new(size.width, size.height),
    )
}

#[cfg(target_os = "macos")]
fn macos_panel_size(display: u32) -> Option<UVec2> {
    use objc2_core_foundation::{CFArray, CFRetained};
    use objc2_core_graphics::{CGDisplayCopyAllDisplayModes, CGDisplayMode, CGDisplayRotation};

    // IOKit/graphics/IOGraphicsTypes.h: kDisplayModeNativeFlag.
    const NATIVE: u32 = 0x0200_0000;
    // SAFETY: null options request the default list, which CoreGraphics
    // returns as an immutable array of CGDisplayMode objects.
    let modes = unsafe {
        let modes = CGDisplayCopyAllDisplayModes(display, None)?;
        CFRetained::cast_unchecked::<CFArray<CGDisplayMode>>(modes)
    };
    let size = modes
        .iter()
        .filter(|mode| CGDisplayMode::io_flags(Some(mode)) & NATIVE != 0)
        .map(|mode| {
            let mode = Some(&*mode);
            UVec2::new(
                CGDisplayMode::pixel_width(mode) as u32,
                CGDisplayMode::pixel_height(mode) as u32,
            )
        })
        .find(|size| size.min_element() > 0)?;
    // Mode dimensions are in panel orientation, while the surface follows
    // the desktop orientation (which may be rotated by a quarter turn).
    let rotation = CGDisplayRotation(display).abs();
    Some(if rotation == 90.0 || rotation == 270.0 {
        UVec2::new(size.y, size.x)
    } else {
        size
    })
}

#[cfg(target_arch = "wasm32")]
fn panel_size(_: &MonitorHandle) -> Option<UVec2> {
    None // Browser screen dimensions describe the desktop, without panel modes.
}

fn video(v: &winit::monitor::VideoModeHandle) -> VideoMode {
    VideoMode {
        width: v.size().width,
        height: v.size().height,
        refresh_millihertz: v.refresh_rate_millihertz(),
        bit_depth: v.bit_depth(),
    }
}
impl WindowBackend for Backend {
    fn request(&mut self, request: &WindowRequest) -> Result<(), Error> {
        if cfg!(target_arch = "wasm32") {
            validate_web(request)?;
        }
        let w = &self.window;
        match request {
            WindowRequest::Mode(mode) => w.set_fullscreen(self.fullscreen(mode)?),
            WindowRequest::Title(title) => w.set_title(title),
            WindowRequest::Size(v) => {
                let _ = w.request_inner_size(LogicalSize::new(v.x, v.y));
            }
            WindowRequest::Position(p) => w.set_outer_position(PhysicalPosition::new(p.x, p.y)),
            WindowRequest::ResizeLimits(min, max) => {
                w.set_min_inner_size(min.map(|v| LogicalSize::new(v.x, v.y)));
                w.set_max_inner_size(max.map(|v| LogicalSize::new(v.x, v.y)));
            }
            WindowRequest::AlwaysOnTop(v) => w.set_window_level(if *v {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            }),
            WindowRequest::Decorations(v) => w.set_decorations(*v),
            WindowRequest::Resizable(v) => w.set_resizable(*v),
            WindowRequest::Settings(s) => {
                let fullscreen = self.fullscreen(&s.mode)?;
                let windowed = fullscreen.is_none();
                w.set_fullscreen(fullscreen);
                w.set_title(&s.title);
                w.set_min_inner_size(s.min_size.map(|v| LogicalSize::new(v.x, v.y)));
                w.set_max_inner_size(s.max_size.map(|v| LogicalSize::new(v.x, v.y)));
                // A fullscreen window covers its display: the windowed size
                // and place are kept for when it is windowed again (asking
                // for them now would shrink a borderless window on Windows).
                if windowed {
                    let _ = w.request_inner_size(LogicalSize::new(s.size.x, s.size.y));
                    if let Some(p) = s.physical_position {
                        w.set_outer_position(PhysicalPosition::new(p.x, p.y));
                    }
                }
                w.set_window_level(if s.always_on_top {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                });
                w.set_decorations(s.decorations);
                w.set_resizable(s.resizable);
                if windowed {
                    w.set_maximized(s.maximized);
                }
            }
            WindowRequest::Icon(i) => {
                let icon = i
                    .as_ref()
                    .map(|i| winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height))
                    .transpose()
                    .map_err(|e| {
                        unsupported(format!(
                            "cannot set the window icon: {e}; pass width * height * 4 RGBA8 bytes, or None for the default"
                        ))
                    })?;
                // The taskbar has its own; the default is the program's.
                #[cfg(target_os = "windows")]
                let icon = {
                    use winit::platform::windows::WindowExtWindows;
                    let icon = icon.or_else(program_icon);
                    w.set_taskbar_icon(icon.clone());
                    icon
                };
                w.set_window_icon(icon);
            }
            WindowRequest::Cursor(Cursor::System(icon)) => {
                *self.cursor.borrow_mut() = None;
                w.set_cursor(icon.to_winit());
            }
            WindowRequest::Cursor(Cursor::Custom(i, h)) => {
                *self.cursor.borrow_mut() = Some(
                    winit::window::CustomCursor::from_rgba(
                        i.rgba.clone(),
                        i.width as u16,
                        i.height as u16,
                        h.x as u16,
                        h.y as u16,
                    )
                    .map_err(|e| {
                        unsupported(format!(
                            "cannot make the custom cursor: {e}; use a smaller RGBA8 image or a system CursorIcon"
                        ))
                    })?,
                );
            }
            WindowRequest::CursorVisible(v) => {
                let state = CursorState {
                    hidden: !v,
                    ..self.cursor_state.get()
                };
                self.cursor_state.set(state);
                // What the system says to holding it is known already.
                let _ = state.apply(w);
            }
            WindowRequest::CursorGrab(g) => {
                let state = CursorState {
                    confined: *g == CursorGrab::Confined,
                    ..self.cursor_state.get()
                };
                state.apply(w).map_err(|e| {
                    unsupported(format!(
                        "cannot keep the cursor in the window: {e}; the system refused it (a browser always does)"
                    ))
                })?;
                self.cursor_state.set(state);
            }
            WindowRequest::RefreshMonitors => *self.render_monitor.get_mut() = None,
        }
        // Whatever it asked for, the state is read again.
        self.epoch.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn state(&self) -> WindowState {
        // Asking the system costs a few calls into its window manager,
        // which now and then wait tens of milliseconds on other programs:
        // the state is read again only after the window changed (an event
        // or a request bumps the epoch), and at most every few seconds.
        let mut cache = self
            .state_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cached_state(
            &mut cache,
            self.epoch.load(Ordering::Relaxed),
            web_time::Instant::now(),
            || self.read_state(),
        )
    }
    fn monitors(&self) -> Vec<Monitor> {
        let primary = self.window.primary_monitor();
        self.window
            .available_monitors()
            .map(|m| monitor_info(&m, primary.as_ref()))
            .collect()
    }
    fn monitor_native_size(&self, monitor: usize) -> Option<UVec2> {
        panel_size(&self.window.available_monitors().nth(monitor)?)
    }
    fn current_monitor_native_size(&self) -> Option<UVec2> {
        let mut cached = self.render_monitor.borrow_mut();
        let Some(monitor) = self.window.current_monitor() else {
            *cached = None;
            return None;
        };
        let display_size = monitor.size();
        if let Some(previous) = cached.as_ref()
            && previous.handle == monitor
            && previous.display_size == display_size
        {
            return previous.panel_size;
        }
        let panel_size = panel_size(&monitor);
        *cached = Some(RenderMonitor {
            handle: monitor,
            display_size,
            panel_size,
        });
        panel_size
    }
    fn current_monitor_size(&self) -> Option<UVec2> {
        let size = self.window.current_monitor()?.size();
        Some(UVec2::new(size.width, size.height))
    }
    fn clipboard_read(&mut self) -> Result<Option<String>, Error> {
        #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
        {
            if self.clipboard.is_none() {
                self.clipboard = Some(arboard::Clipboard::new().map_err(clipboard_error)?);
            }
            self.clipboard
                .as_mut()
                .unwrap()
                .get_text()
                .map(Some)
                .map_err(clipboard_error)
        }
        #[cfg(target_os = "ios")]
        {
            Ok(crate::platform::ios::pasteboard_text())
        }
        #[cfg(target_os = "android")]
        {
            crate::platform::android::clipboard_text()
                .ok_or_else(|| unsupported("cannot read the clipboard: Android refused (see the log); retry"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(result) = self.clipboard.borrow_mut().take() {
                self.pending = false;
                return result.map(Some);
            }
            if !self.pending {
                let result = self.clipboard.clone();
                let clipboard = browser_clipboard()?;
                self.pending = true;
                wasm_bindgen_futures::spawn_local(async move {
                    let value = wasm_bindgen_futures::JsFuture::from(clipboard.read_text())
                        .await
                        .map(|v| v.as_string().unwrap_or_default())
                        .map_err(|e| unsupported(format!("cannot read clipboard: permission denied or browser read failed ({e:?}); allow clipboard access on HTTPS and retry from a user gesture")));
                    *result.borrow_mut() = Some(value);
                });
            }
            Ok(None)
        }
    }
    fn clipboard_write(&mut self, text: &str) -> Result<(), Error> {
        #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
        {
            if self.clipboard.is_none() {
                self.clipboard = Some(arboard::Clipboard::new().map_err(clipboard_error)?);
            }
            self.clipboard.as_mut().unwrap().set_text(text).map_err(clipboard_error)
        }
        #[cfg(target_os = "ios")]
        {
            crate::platform::ios::set_pasteboard_text(text);
            Ok(())
        }
        #[cfg(target_os = "android")]
        {
            if crate::platform::android::set_clipboard_text(text) {
                Ok(())
            } else {
                Err(unsupported(
                    "cannot write the clipboard: Android refused (see the log); retry",
                ))
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result = self.clipboard.clone();
            let clipboard = browser_clipboard()?;
            let promise = clipboard.write_text(text);
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = wasm_bindgen_futures::JsFuture::from(promise).await {
                    *result.borrow_mut() = Some(Err(unsupported(format!(
                        "cannot write clipboard: permission denied or browser write failed ({e:?}); allow clipboard access on HTTPS and retry from a user gesture"
                    ))));
                }
            });
            Ok(())
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_clipboard() -> Result<web_sys::Clipboard, Error> {
    use wasm_bindgen::JsCast;
    let navigator = web_sys::window()
        .ok_or_else(|| unsupported("cannot access clipboard without a browser window; use an HTTPS document"))?
        .navigator();
    let value = js_sys::Reflect::get(&navigator, &"clipboard".into()).map_err(|e| {
        unsupported(format!(
            "cannot access clipboard: {e:?}; allow permission on an HTTPS document"
        ))
    })?;
    if value.is_null() || value.is_undefined() {
        return Err(unsupported(
            "cannot access clipboard in this context; use HTTPS and allow clipboard permission",
        ));
    }
    Ok(value.unchecked_into())
}

#[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
pub(super) fn clipboard_error(e: arboard::Error) -> Error {
    unsupported(format!(
        "cannot access clipboard: {e}; ensure a desktop clipboard is available, allow access and retry"
    ))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use winit::dpi::{Position, Size};

    #[test]
    fn the_window_state_is_read_again_after_a_change_or_a_while() {
        let mut cache = None;
        let mut reads = 0;
        let start = web_time::Instant::now();
        let ms = std::time::Duration::from_millis;
        {
            let mut state = |epoch: u64, after: std::time::Duration, size: u32| {
                let read = || {
                    reads += 1;
                    WindowState {
                        physical_size: UVec2::splat(size),
                        ..Default::default()
                    }
                };
                cached_state(&mut cache, epoch, start + after, read).physical_size.x
            };
            assert_eq!(state(0, ms(0), 100), 100);
            // No change: what was read, however the system's answer moved on.
            assert_eq!(state(0, ms(16), 200), 100);
            // A change (an event or a request bumped the epoch): read again.
            assert_eq!(state(1, ms(32), 300), 300);
            assert_eq!(state(1, ms(48), 400), 300);
            // A while without one: read again too.
            assert_eq!(state(1, STATE_REFRESH + ms(48), 500), 500);
        }
        assert_eq!(reads, 3);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_modes_can_be_queried_without_opening_a_window() {
        let display = objc2_core_graphics::CGMainDisplayID();
        if display != 0
            && let Some(size) = macos_panel_size(display)
        {
            assert!(size.min_element() > 0);
        }
    }

    #[test]
    fn first_window_is_created_with_the_restored_settings_and_shown_as_is() {
        let s = WindowSettings {
            size: glam::Vec2::new(1280.0, 720.0),
            physical_position: Some(IVec2::new(40, -60)),
            min_size: Some(glam::Vec2::new(320.0, 240.0)),
            max_size: Some(glam::Vec2::new(2000.0, 1500.0)),
            always_on_top: true,
            decorations: false,
            maximized: true,
            ..Default::default()
        };
        let a = first_window_attributes(Window::default_attributes(), &s, Some(Fullscreen::Borderless(None)));
        // Fullscreen: not maximized underneath.
        assert!(!a.maximized);
        let windowed = first_window_attributes(Window::default_attributes(), &s, None);
        assert!(windowed.maximized, "a maximized window opens maximized");
        assert_eq!(a.inner_size, Some(Size::Logical(LogicalSize::new(1280.0, 720.0))));
        assert_eq!(a.min_inner_size, Some(Size::Logical(LogicalSize::new(320.0, 240.0))));
        assert_eq!(a.max_inner_size, Some(Size::Logical(LogicalSize::new(2000.0, 1500.0))));
        assert_eq!(a.position, Some(Position::Physical(PhysicalPosition::new(40, -60))));
        assert_eq!(a.fullscreen, Some(Fullscreen::Borderless(None)));
        assert_eq!(a.window_level, WindowLevel::AlwaysOnTop);
        assert!(!a.decorations);
        // Nothing is changed after the window appears, so it isn't hidden either.
        assert!(a.visible);
    }

    #[test]
    fn first_window_without_saved_settings_matches_the_game_defaults() {
        let s = WindowSettings::default();
        let a = first_window_attributes(Window::default_attributes(), &s, None);
        let plain = Window::default_attributes();
        assert_eq!(a.inner_size, Some(Size::Logical(LogicalSize::new(800.0, 600.0))));
        assert_eq!(a.position, plain.position);
        assert_eq!(a.min_inner_size, plain.min_inner_size);
        assert_eq!(a.max_inner_size, plain.max_inner_size);
        assert_eq!(a.fullscreen, None);
        assert_eq!(a.window_level, plain.window_level);
        assert_eq!(a.decorations, plain.decorations);
    }
}
