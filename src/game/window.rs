//! The windowed game loop (winit + wgpu), behind the `window` feature.

use std::sync::Arc;
use web_time::Instant;

use glam::Vec2;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

use super::window_service::CursorState;
use super::*;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod shown;

use crate::error::{Error, ErrorKind};
use crate::input::{Key, MouseButton};
use crate::render::{FrameStatus, Renderer};

/// `Game::run`: opens the window and runs until it closes. Not generic, so
/// the windowed loop is compiled with the engine (at its opt-level) rather
/// than in the game's crate, and the stack it takes doesn't depend on the
/// game's build settings. Windows gives a program's main thread 1 MB of stack.
#[inline(never)]
pub(super) fn run(game: Game) -> Result<(), Error> {
    #[cfg(feature = "profiling")]
    let _puffin_server = start_profiler();

    #[cfg(target_arch = "wasm32")]
    crate::web::show_panics_in_console();
    connect_hotpatch();
    #[cfg_attr(not(any(target_os = "android", all(test, windows))), allow(unused_mut))]
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    // Tests run startup on a thread with a small stack (`startup_stack_tests`).
    #[cfg(all(test, windows))]
    winit::platform::windows::EventLoopBuilderExtWindows::with_any_thread(&mut builder, true);
    // Android: the app android-activity started the game with.
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        let Some(app) = crate::platform::android::app() else {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "no Android app to run in: package the game with `ponko package --target android`",
            ));
        };
        builder.with_android_app(app.clone());
    }
    let event_loop = builder.build().map_err(|e| {
        let error = Error::new(ErrorKind::Unsupported, format!("could not start the event loop: {e}"));
        #[cfg(target_arch = "wasm32")]
        crate::web::finish_startup(Err(error.clone()));
        error
    })?;

    let mut app = App::new(game);
    #[cfg(target_arch = "wasm32")]
    {
        app.proxy = Some(event_loop.create_proxy());
    }
    #[cfg(target_arch = "wasm32")]
    {
        let proxy = event_loop.create_proxy();
        crate::web::watch_page_visibility(move |shown| {
            let _ = proxy.send_event(UserEvent::PageShown(shown));
        });
    }
    let mut guarded = Guarded {
        app: &mut app,
        panic: CaughtPanic::default(),
    };
    let ran = event_loop.run_app(&mut guarded);
    // Not after a panic: who knows what is in them.
    if guarded.panic.0.is_none() {
        guarded.app.ctx.before_leaving();
    }
    // A panic in a callback (a `load_*` in setup that found no file) goes
    // on from here, where it can unwind: the hook printed its message once.
    guarded.panic.resume();
    ran.map_err(|e| {
        Error::new(
            ErrorKind::Unsupported,
            format!("the event loop stopped with an error: {e}"),
        )
    })?;
    // While the run's crash reports are still on (they end with `app`).
    if let Some(error) = &app.error {
        crate::crash::report_error(error);
    }
    app.error.map_or(Ok(()), Err)
}

/// Starts the puffin server; the returned handle keeps it running.
#[cfg(feature = "profiling")]
fn start_profiler() -> Option<puffin_http::Server> {
    const ADDR: &str = "127.0.0.1:8585";
    puffin::set_scopes_on(true);
    match puffin_http::Server::new(ADDR) {
        Ok(server) => {
            ponko_base::say!(Info, "profiler running; view it with `puffin_viewer --url {ADDR}`");
            Some(server)
        }
        Err(e) => {
            ponko_base::say!(Warn, "could not start the profiler on {ADDR}: {e}");
            None
        }
    }
}

/// The end of a benchmark report: the meshes that cost the most triangles.
#[cfg(feature = "3d")]
pub(super) fn print_mesh_costs(ctx: &Ctx) {
    let costs = ctx.gfx.mesh_costs();
    if costs.is_empty() {
        return;
    }
    eprintln!("-- heaviest meshes (camera models / triangles, shadow models / triangles) --");
    for c in costs.iter().take(15) {
        eprintln!(
            "{:>7} {:>7.2}M  {:>7} {:>7.2}M  {}",
            c.models,
            c.triangles as f64 / 1e6,
            c.shadow_models,
            c.shadow_triangles as f64 / 1e6,
            c.name.as_deref().unwrap_or("(made in code)")
        );
    }
    // Every mesh, for sorting and grouping elsewhere.
    if let Some(path) = std::env::var_os("PONKO_BENCH_MESHES") {
        let mut csv = String::from("models,triangles,shadow_models,shadow_triangles,name\n");
        for c in &costs {
            csv.push_str(&format!(
                "{},{},{},{},{}\n",
                c.models,
                c.triangles,
                c.shadow_models,
                c.shadow_triangles,
                c.name.as_deref().unwrap_or("")
            ));
        }
        if let Err(e) = std::fs::write(&path, csv) {
            ponko_base::say!(Warn, "could not write {}: {e}", path.to_string_lossy());
        }
    }
}

/// What reaches the event loop from outside winit (web builds).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum UserEvent {
    /// The GPU is open (and the assets fetched): setup can run.
    Ready(Box<Result<Renderer, Error>>),
    /// The page was shown (`true`) or hidden.
    #[cfg(target_arch = "wasm32")]
    PageShown(bool),
}

/// What the window loop follows on Android between frames.
#[cfg(target_os = "android")]
#[derive(Default)]
struct AndroidFollow {
    /// Frames run, to space out the JNI reads.
    frames: u32,
    /// A call rings or is on: the game's sound waits.
    in_call: bool,
}

struct App {
    /// Delivers [`UserEvent::Ready`] from the task that opens the GPU (web builds).
    #[cfg(target_arch = "wasm32")]
    proxy: Option<winit::event_loop::EventLoopProxy<UserEvent>>,
    /// Startup's lost-context listener (which stops startup), then the
    /// running game's (which reports a failure to the page).
    #[cfg(target_arch = "wasm32")]
    startup_context: Option<crate::web::ContextLostListener>,
    config: Game,
    /// Setup has run; frames may run.
    started: bool,
    error: Option<Error>,
    window: Option<Arc<Window>>,
    cursor_sources: super::window_service::CursorQueue,
    cursor_state: std::rc::Rc<std::cell::Cell<CursorState>>,
    /// Bumped as the window changes: the window service reads its state
    /// again then (see `window_service::StateEpoch`).
    window_epoch: super::window_service::StateEpoch,
    /// Follows the player's keyboard layout, for key labels.
    layout: Option<crate::input::key_labels::watch::LayoutWatch>,
    /// Boxed: tens of kilobytes, kept off the stack.
    ctx: Box<Ctx>,
    clock: Clock,
    last_frame: Instant,
    /// With a frame rate limit (`Graphics::set_frame_limit`): when the next
    /// frame may start.
    next_frame: Option<Instant>,
    #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
    bench_restore_at: Option<Instant>,
    /// Window hidden/minimized: stop drawing, poll slowly instead of spinning.
    occluded: bool,
    /// What is wrong, over the game's picture.
    messages: crate::messages::show::Shown,
    /// inspector overlay, when the game has it on.
    #[cfg(feature = "inspector")]
    inspector: Option<crate::inspector::Inspector>,
    /// Gives `ctx.ui` to the system's accessibility API (screen readers).
    #[cfg(feature = "accessibility")]
    access: Option<crate::ui::UiAccessAdapter>,
    /// While assistive technology is reading the window: when the next
    /// frame may start (see [`ACCESS_GAP`]).
    #[cfg(feature = "accessibility")]
    access_gap_until: Option<Instant>,
    /// What the engine follows on Android between frames.
    #[cfg(target_os = "android")]
    android: AndroidFollow,
    /// Kept for the whole run: dropping it closes the endpoint. The last
    /// field, so it is dropped after `ctx`: a reply `ctx` still holds (a
    /// screenshot waiting for its frame) is let go first, its client is told
    /// the game is shutting down, and the endpoint's exit doesn't wait for
    /// an answer that can no longer come.
    control: Option<Control>,
    #[cfg(all(target_arch = "wasm32", feature = "web-control"))]
    browser_control: Option<crate::control::web::BrowserControl>,
}

impl App {
    /// `game`, not started yet.
    fn new(mut game: Game) -> Self {
        let clock = Clock::new(game.fixed_hz);
        let mut ctx = game.build_ctx(false);
        let control = game.start_control(&mut ctx, false);
        ctx.perf.profiler = crate::profiler::Profiler::from_env();
        let benchmarking = ctx.perf.profiler.benchmarking();
        ctx.perf.slow.watch(game.report_slow_frames && !benchmarking);
        // A benchmark measures how fast the game can run, not the display.
        if ctx.perf.profiler.benchmarking() {
            game.vsync = false;
        }
        match std::env::var("PONKO_VSYNC").as_deref() {
            Ok("0") => game.vsync = false,
            Ok("1") => game.vsync = true,
            _ => {}
        }
        ctx.gfx.vsync = game.vsync;
        let messages = crate::messages::show::Shown::new(game.on_screen_messages);
        Self {
            #[cfg(target_arch = "wasm32")]
            proxy: None,
            #[cfg(target_arch = "wasm32")]
            startup_context: None,
            control,
            #[cfg(all(target_arch = "wasm32", feature = "web-control"))]
            browser_control: None,
            config: game,
            started: false,
            error: None,
            window: None,
            cursor_sources: Default::default(),
            cursor_state: std::rc::Rc::new(std::cell::Cell::new(CursorState::FREE)),
            window_epoch: Default::default(),
            layout: None,
            ctx,
            clock,
            last_frame: Instant::now(),
            next_frame: None,
            #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
            bench_restore_at: None,
            occluded: false,
            #[cfg(feature = "inspector")]
            inspector: None,
            messages,
            #[cfg(feature = "accessibility")]
            access: None,
            #[cfg(feature = "accessibility")]
            access_gap_until: None,
            #[cfg(target_os = "android")]
            android: AndroidFollow::default(),
        }
    }

    fn logical_window_size(window: &Window) -> Vec2 {
        let size: LogicalSize<f32> = crate::render::surface_size(window).to_logical(window.scale_factor());
        Vec2::new(size.width, size.height)
    }

    /// Vsync off on a desktop: frames run back to back from `about_to_wait`,
    /// because some systems (macOS) deliver redraw requests only at the
    /// display's refresh rate, which would cap the game there anyway.
    fn unpaced(&self) -> bool {
        !self.ctx.gfx.vsync && cfg!(not(target_arch = "wasm32"))
    }

    /// Catches the mouse or lets it go, as the game, its menus and the
    /// window's focus have it. A browser gives it only for a `click`.
    fn follow_capture(&mut self, click: bool) {
        let Some(window) = &self.window else { return };
        let input = &mut self.ctx.input;
        #[cfg(target_arch = "wasm32")]
        {
            let refused = input.capture.applied && !crate::web::has_pointer_lock();
            if refused && !input.capture.refused && !click {
                crate::web::say_click_captures();
            }
            input.capture.refused = refused;
        }
        let wants = input.wants_capture();
        if wants != input.capture.applied || (click && input.capture.refused) {
            input.capture.applied = wants;
            let state = CursorState {
                captured: wants,
                ..self.cursor_state.get()
            };
            self.cursor_state.set(state);
            // Where the system can't hold it, the mouse still turns the view.
            let _ = state.apply(window);
        }
    }

    /// A frame, unless the app is suspended (no drawing in the background)
    /// or the frame rate limit says it isn't time yet.
    fn run_frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.ctx.window.suspended() {
            return;
        }
        let now = Instant::now();
        if let Some(next) = self.next_frame {
            // A browser calls at each refresh of the display, a little early
            // or late: one that comes a moment early is the frame's.
            let early = if cfg!(target_arch = "wasm32") { 3 } else { 0 };
            if now + Duration::from_millis(early) < next {
                #[cfg(target_arch = "wasm32")]
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
                return; // elsewhere `about_to_wait` asks again in time
            }
        }
        let in_focus = self.window.as_ref().is_none_or(|w| w.has_focus());
        let limit = self.ctx.gfx.frame_limit_now(in_focus);
        self.next_frame = limit.map(|rate| next_frame(self.next_frame, now, rate));
        self.frame_in(event_loop);
    }

    fn frame_in(&mut self, event_loop: &ActiveEventLoop) {
        if !self.frame(Some(event_loop)) {
            event_loop.exit();
        }
    }

    /// Something the player must see at once, such as the window's new size:
    /// the frame rate limit doesn't hold the next frame back.
    fn redraw_now(&mut self) {
        self.next_frame = None;
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// A lifecycle event from the system ([`crate::window::WindowEvent::Suspended`],
    /// `Resumed`, `LowMemory`): recorded and sent to the game's systems.
    /// Whether it changed anything (a repeated resume doesn't).
    fn lifecycle(&mut self, event: crate::window::WindowEvent) -> bool {
        if !self.ctx.window.feed_event(&event) {
            return false;
        }
        self.ctx.events.send(event);
        #[cfg(target_os = "android")]
        self.follow_android_audio();
        #[cfg(target_os = "ios")]
        hold_audio_while_away(&mut self.ctx, false);
        true
    }

    /// The web page was shown or hidden. Hiding it runs one more frame, so
    /// the game's systems see `Suspended` (and can save), then pauses the
    /// sound; the browser runs no frames until the page is shown.
    #[cfg(target_arch = "wasm32")]
    fn page_shown(&mut self, event_loop: &ActiveEventLoop, shown: bool) {
        if !self.started {
            return;
        }
        if shown {
            // Also after a pause of the browser's own.
            self.ctx.audio.backend.pause_page(false);
            if self.lifecycle(crate::window::WindowEvent::Resumed)
                && let Some(window) = &self.window
            {
                window.request_redraw();
            }
        } else if self.lifecycle(crate::window::WindowEvent::Suspended) {
            self.frame_in(event_loop);
            self.ctx.before_leaving();
            if !self.ctx.audio.plays_while_hidden() {
                self.ctx.audio.backend.pause_page(true);
            }
        }
    }

    /// Android: the window's insets (system bars, the display cutout, the
    /// on-screen keyboard), read through JNI, as the safe area and the
    /// keyboard inset.
    #[cfg(target_os = "android")]
    fn follow_android_insets(&mut self) {
        let Some(window) = &self.window else { return };
        let Some((edges, keyboard)) = crate::platform::android::window_insets() else {
            return;
        };
        let scale = window.scale_factor() as f32;
        let [top, right, bottom, left] = edges.map(|px| px as f32 / scale);
        self.ctx
            .window
            .feed_platform_safe_insets(crate::window::SafeInsets::new(top, right, bottom, left));
        self.ctx.window.feed_keyboard_inset(keyboard as f32 / scale);
    }

    /// Android: the game's sound has the device while the app is in front
    /// and no call is on; else the output closes (no stream runs in the
    /// background). Audio focus follows the session category: every
    /// category but `Ambient` asks for it, so the player's music pauses.
    #[cfg(target_os = "android")]
    fn follow_android_audio(&mut self) {
        let away = self.ctx.window.suspended();
        hold_audio_while_away(&mut self.ctx, self.android.in_call);
        let focus = !away && self.ctx.audio.session_category() != crate::audio::AudioSessionCategory::Ambient;
        crate::platform::android::audio_focus(focus);
    }

    /// Android, once a frame: the insets (every frame while the keyboard
    /// may be open, so it is followed as it slides; else twice a second)
    /// and the phone's call state (each second).
    #[cfg(target_os = "android")]
    fn follow_android(&mut self) {
        self.android.frames = self.android.frames.wrapping_add(1);
        if self.ctx.input.ime_allowed()
            || self.ctx.window.keyboard_inset() > 0.0
            || self.android.frames.is_multiple_of(30)
        {
            self.follow_android_insets();
        }
        if self.android.frames.is_multiple_of(60) {
            let in_call = crate::platform::android::in_call();
            if in_call != self.android.in_call {
                self.android.in_call = in_call;
                ponko_base::say!(
                    Info,
                    "{}",
                    if in_call {
                        "a call has the audio"
                    } else {
                        "the call ended"
                    }
                );
            }
            self.follow_android_audio();
        }
    }

    /// iOS: the safe area for the way the phone is turned now, from a
    /// window in the game's scene (`platform::ios::safe_insets`; winit's
    /// own window keeps its upright safe area). Until the game's window is
    /// in its scene, winit's inner frame (the outer one is the screen's).
    #[cfg(target_os = "ios")]
    fn follow_ios_insets(&mut self, window: &Window) {
        if let Some([top, right, bottom, left]) = crate::platform::ios::safe_insets() {
            self.ctx
                .window
                .feed_platform_safe_insets(crate::window::SafeInsets::new(top, right, bottom, left));
            return;
        }
        let (Ok(outer), Ok(inner)) = (window.outer_position(), window.inner_position()) else {
            return;
        };
        let (outer_size, inner_size) = (window.outer_size(), window.inner_size());
        let frame = |p: PhysicalPosition<i32>, s: winit::dpi::PhysicalSize<u32>| {
            (
                Vec2::new(p.x as f32, p.y as f32),
                Vec2::new(s.width as f32, s.height as f32),
            )
        };
        let insets = crate::window::insets_of_frame(
            frame(outer, outer_size),
            frame(inner, inner_size),
            window.scale_factor() as f32,
        );
        self.ctx.window.feed_platform_safe_insets(insets);
    }

    /// How much of the window the on-screen keyboard covers, from its last
    /// frame (both in screen points).
    #[cfg(target_os = "ios")]
    fn follow_ios_keyboard(&mut self) {
        let (Some(window), Some((top, height))) = (&self.window, crate::platform::ios::keyboard_frame()) else {
            return;
        };
        let scale = window.scale_factor();
        let at = window.outer_position().unwrap_or_default().to_logical::<f32>(scale);
        let size = window.outer_size().to_logical::<f32>(scale);
        let cover = crate::window::keyboard_cover(at.y, size.height, top, height);
        self.ctx.window.feed_keyboard_inset(cover);
    }

    /// Draws the newest messages over this frame, but not into a picture that
    /// is kept, nor where frames are measured.
    fn show_messages(&mut self) {
        let ctx = &mut *self.ctx;
        if !self.messages.on || !ctx.gfx.screenshots.is_empty() || ctx.perf.profiler.benchmarking() {
            return;
        }
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        if ctx.clips.is_recording() {
            return;
        }
        let covered = ctx.window.safe_insets();
        let size = ctx.window_size() - Vec2::new(covered.left + covered.right, covered.top + covered.bottom);
        let room = crate::camera::Rect::new(covered.left, covered.top, size.x, size.y);
        self.messages.draw(&mut ctx.gfx, room);
    }

    /// Whether the mouse is on a message, which takes the click: the first
    /// opens it and copies the place it names, the next puts it away.
    fn click_message(&mut self) -> bool {
        let Some(place) = self.messages.click(self.ctx.input.mouse_pos()) else {
            return false;
        };
        if let Some(place) = place {
            // Without a clipboard there is nothing to copy to.
            let _ = self.ctx.window.clipboard_write(&place);
        }
        true
    }

    /// Runs and draws one frame. Whether there will be more: a game that has
    /// ended is left. Without the event loop there is no window either.
    fn frame(&mut self, event_loop: Option<&ActiveEventLoop>) -> bool {
        if !self.started {
            return true;
        }
        #[cfg(target_os = "ios")]
        if let Some(window) = self.window.clone() {
            // UIKit updates the safe area after the turn's resize, so it is
            // read each frame (one property read).
            self.follow_ios_insets(&window);
            self.follow_ios_keyboard();
        }
        #[cfg(target_os = "android")]
        self.follow_android();

        if let Some(control) = &self.control {
            control.poll(&mut self.ctx);
        }
        #[cfg(all(target_arch = "wasm32", feature = "web-control"))]
        if let Some(control) = &self.browser_control {
            control.poll(&mut self.ctx);
        }
        let now = Instant::now();
        let start_ns = crate::scope::now_ns();
        let frame_dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        let since_start = |t: Instant| t.duration_since(now).as_secs_f32() * 1000.0;

        #[cfg(feature = "profiling")]
        puffin::GlobalProfiler::lock().new_frame();
        // A benchmark with a fixed step plays out the same however fast it draws.
        let bench_step = self.ctx.perf.profiler.bench_step();
        let clock_dt = bench_step.unwrap_or(frame_dt);
        // Every frame of a recording is as long as the next, however long it
        // takes to draw.
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let clip_step = self.ctx.clips.frame_step(1.0 / self.ctx.time.fixed_step());
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let clock_dt = clip_step.unwrap_or(clock_dt);
        let max_sim_time = bench_step.map_or(self.config.max_sim_time, |_| Duration::MAX);
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let max_sim_time = clip_step.map_or(max_sim_time, |_| Duration::MAX);
        let timing = frame_timing(&mut self.clock, &mut self.ctx, clock_dt);
        self.ctx.begin_frame(timing);
        // While a game is made, F3 shows and hides the overlay.
        if cfg!(debug_assertions) && self.ctx.input.key_pressed(crate::input::Key::F3) {
            let on = !self.ctx.perf.hud();
            self.ctx.perf.set_hud(on);
        }
        // A layout switched or answered since the last frame relabels the keys.
        if let Some(labels) = self.layout.as_mut().and_then(|l| l.poll()) {
            self.ctx.input.set_key_labels(labels);
        }
        // In a browser, what the hidden IME text box saw since the last frame.
        #[cfg(target_arch = "wasm32")]
        crate::input::ime_web::drain(&mut self.ctx.input);
        self.ctx.frame_prepare_services(Instant::now());
        #[cfg(feature = "3d")]
        self.ctx.gfx.apply_shader_checks();
        let systems_start = Instant::now();
        self.config
            .run_systems_within(&mut self.ctx, timing.fixed_steps, max_sim_time);
        let systems_ms = systems_start.elapsed().as_secs_f32() * 1000.0;
        // What the systems left in the UI goes to the screen reader, and its
        // requests are queued for the UI's next frame.
        #[cfg(feature = "accessibility")]
        if let (Some(access), Some(window)) = (&mut self.access, &self.window) {
            access.update(&mut self.ctx.ui, window.scale_factor() as f32);
        }
        self.ctx.input.end_frame();
        #[cfg(feature = "inspector")]
        if let (Some(inspector), Some(window)) = (&mut self.inspector, &self.window) {
            inspector.frame(window, &mut self.ctx);
        }

        if let Some(source) = self.cursor_sources.borrow_mut().take()
            && let (Some(window), Some(event_loop)) = (&self.window, event_loop)
        {
            window.set_cursor(event_loop.create_custom_cursor(source));
        }
        if self.ctx.quit_requested() || self.ctx.window.close_requested() {
            // The page stays: nothing may play on, and it says so.
            #[cfg(target_arch = "wasm32")]
            crate::web::game_ended();
            return false;
        }
        // The systems had their frame to act on it: nothing can be drawn
        // from here on.
        if let Some(error) = self.ctx.gpu_loss_error() {
            self.error = Some(error);
            return false;
        }
        // Back that no system canceled: the app leaves, as Android apps do.
        #[cfg(target_os = "android")]
        if self.ctx.window.take_back() {
            crate::platform::android::leave();
        }
        self.ctx.follow_menus();
        self.follow_capture(false);
        if let Some(window) = &self.window {
            self.ctx.input.apply_ime(window);
        }

        // With vsync, presenting blocks until the display is ready, which
        // paces the loop. So we can ask for the next frame right away.
        self.ctx.draw_perf_hud();
        self.show_messages();
        // Saving a picture takes time that isn't the game's.
        #[cfg(not(target_arch = "wasm32"))]
        if self.ctx.gfx.screenshot_waits() {
            self.ctx.perf.slow.rest();
        }
        let render_start = Instant::now();
        let status = self.ctx.render_frame();
        self.ctx.notice_gpu_loss();
        let render_ms = render_start.elapsed().as_secs_f32() * 1000.0;
        #[cfg(all(target_arch = "wasm32", feature = "web-control"))]
        if let Some(control) = &self.browser_control {
            use winit::platform::web::WindowExtWebSys;
            let canvas = || self.window.as_ref().and_then(|window| window.canvas());
            control.after_frame(canvas, status == FrameStatus::Presented);
        }
        // And not faster than it is played.
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        if let Some(step) = clip_step {
            std::thread::sleep(Duration::from_secs_f64(step).saturating_sub(now.elapsed()));
        }
        match status {
            FrameStatus::Presented | FrameStatus::Skipped | FrameStatus::Offscreen => self.occluded = false,
            FrameStatus::Occluded => self.occluded = true,
        }
        let sample = crate::profiler::FrameSample {
            frame_ms: frame_dt as f32 * 1000.0,
            systems_start_ms: since_start(systems_start),
            systems_ms,
            render_start_ms: since_start(render_start),
            render_ms,
            wait_ms: self.ctx.perf.display_wait_ms(),
            gpu_ms: self.ctx.perf.last_render_stats.gpu_ms,
            presented: matches!(status, FrameStatus::Presented | FrameStatus::Offscreen),
            start_ns,
        };
        if self.ctx.record_frame(sample) {
            #[cfg(feature = "3d")]
            print_mesh_costs(&self.ctx);
            return false;
        }
        #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
        if let Some(observe) = &mut self.config.bench_after_frame {
            observe(&mut self.ctx, now.elapsed());
            if self.ctx.quit_requested() {
                return false;
            }
        }
        #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
        if let Some(duration) = self.ctx.bench_minimize.take()
            && let Some(window) = &self.window
        {
            self.bench_restore_at = Some(Instant::now() + duration);
            window.set_minimized(true);
        }
        if !self.occluded
            && !self.unpaced()
            && let Some(window) = &self.window
        {
            // A screen reader is asking: leave the event loop idle for a
            // moment before the next frame (`about_to_wait` asks for it).
            #[cfg(feature = "accessibility")]
            if let Some(until) = access_gap(
                self.access.as_ref().is_some_and(|a| a.answers_on_event_loop()),
                Instant::now(),
            ) {
                self.access_gap_until = Some(until);
                return true;
            }
            // With a limit, `about_to_wait` asks when it is time.
            if self.next_frame.is_none() || cfg!(target_arch = "wasm32") {
                window.request_redraw();
            }
        }
        true
    }
}

/// When the frame after the one that starts `now` may start, at `rate` frames
/// a second, if that one was due at `due`. Counted from when it was due, so
/// frames that start a moment late don't slow the game down; one that comes a
/// whole frame late starts the count again, so none are caught up on.
fn next_frame(due: Option<Instant>, now: Instant, rate: f32) -> Instant {
    // Below one frame an hour nothing is a frame rate any more.
    let gap = Duration::from_secs_f64((1.0 / f64::from(rate)).min(3600.0));
    match due {
        Some(due) if due <= now && now < due + gap => due + gap,
        _ => now + gap,
    }
}

/// How long before a frame is due the event loop stops sleeping: a system's
/// timer wakes it up to about a millisecond late.
const FRAME_WAKE: Duration = Duration::from_micros(1500);

/// How long the event loop is left idle between two vsync-paced frames
/// while assistive technology is reading the window.
///
/// A screen reader's questions arrive through the event loop, one per pass.
/// A paced frame spends nearly all of its time waiting for the display
/// inside the frame, so without a pause the game answers one question per
/// frame: a screen reader that asks hundreds waits seconds and reports the
/// game as not responding. During the pause every waiting question is
/// answered. The frame still ends on the display's next refresh, as long as
/// its own work fits in what is left of the refresh interval.
#[cfg(feature = "accessibility")]
const ACCESS_GAP: std::time::Duration = std::time::Duration::from_millis(4);

/// When the next paced frame may start: `None` for right away, or the end
/// of the pause that lets assistive technology be answered.
#[cfg(feature = "accessibility")]
fn access_gap(read_by_assistive_technology: bool, now: Instant) -> Option<Instant> {
    read_by_assistive_technology.then(|| now + ACCESS_GAP)
}

#[cfg(all(test, feature = "accessibility"))]
mod access_gap_tests {
    use super::*;

    #[test]
    fn a_window_nobody_reads_starts_its_next_frame_right_away() {
        assert_eq!(access_gap(false, Instant::now()), None);
    }

    #[test]
    fn a_window_a_screen_reader_reads_leaves_the_event_loop_idle_before_the_next_frame() {
        let now = Instant::now();
        let until = access_gap(true, now).expect("a pause");
        assert_eq!(until - now, ACCESS_GAP);
        // Short enough to keep a 60 Hz frame on its refresh, long enough to
        // answer many questions (each takes well under a millisecond).
        assert!(ACCESS_GAP >= std::time::Duration::from_millis(2));
        assert!(ACCESS_GAP <= std::time::Duration::from_millis(8));
    }
}

impl App {
    /// What setup finds out about the window it has.
    fn follow_window(&mut self, window: &Window) {
        // The scale first: placing the cameras for the size uses it.
        self.ctx.set_scale_factor(window.scale_factor() as f32);
        self.ctx.set_window_size(Self::logical_window_size(window));
        #[cfg(target_arch = "wasm32")]
        self.ctx
            .window
            .feed_platform_safe_insets(crate::window::web_safe_insets(window));
        #[cfg(feature = "inspector")]
        {
            let (on, open) = crate::inspector::enabled(self.config.inspector);
            if on {
                let max_side = self.ctx.gfx.renderer.as_ref().map_or(2048, Renderer::max_texture_size);
                let mut inspector = crate::inspector::Inspector::new(window, max_side as usize);
                inspector.open = open;
                self.inspector = Some(inspector);
                crate::inspector::warn_key_clash(&self.ctx.console, self.ctx.console_overlay.key);
            }
        }

        // The keys' labels on the system's layout, for prompts, followed
        // while the window is open.
        let mut layout = crate::input::key_labels::watch::LayoutWatch::new(window);
        if let Some(labels) = layout.poll() {
            self.ctx.input.set_key_labels(labels);
        }
        self.layout = Some(layout);
    }

    /// The GPU is open: run setup and start the frames.
    fn start(&mut self, renderer: Renderer) {
        let window = self.window.clone();
        let mut renderer = renderer;
        // Benchmarks draw offscreen: a window is shown at most once per display
        // refresh, so above that rate presenting stalls now and then.
        // PONKO_BENCH_PRESENT=1 draws to the window when it can take a frame.
        let present = std::env::var("PONKO_BENCH_PRESENT").is_ok_and(|v| v == "1");
        let benchmarking = self.ctx.perf.profiler.benchmarking();
        if window.is_some() {
            renderer.set_draw_hidden(benchmarking, benchmarking && !present);
        }
        self.ctx.gfx.renderer = Some(renderer);
        #[cfg(feature = "3d")]
        self.ctx.window.refresh_render_monitor();
        // A crash report from here on (setup too) names the GPU.
        crate::crash::note_gpu(&mut self.ctx);
        if let Some(window) = &window {
            self.follow_window(window);
        }
        #[cfg(feature = "3d")]
        self.ctx.begin_auto_quality();

        // The built-in controllers, unless the game brought its own backend
        // (setup can still replace them with `set_gamepad_backend`): SDL's
        // with `gamepad-sdl` (gyro, trigger rumble, rumble on macOS), else
        // gilrs's; gilrs's too when SDL can't start and `gamepad` is on.
        #[cfg(all(feature = "gamepad-sdl", not(target_arch = "wasm32")))]
        if !self.ctx.has_gamepad_backend() {
            match ponko_input::gamepad_sdl_sys::Sdl::start() {
                Ok(sdl) => self
                    .ctx
                    .set_gamepad_backend(ponko_input::gamepad_sdl::SdlGamepads::new(sdl)),
                Err(e) => ponko_base::say!(Warn, "SDL's gamepads unavailable ({e})"),
            }
        }
        #[cfg(all(feature = "gamepad", not(target_arch = "wasm32")))]
        if !self.ctx.has_gamepad_backend() {
            self.ctx.set_gamepad_backend(ponko_input::gamepad::GilrsBackend::new());
        }
        // On the web, the browser's gamepads read on the page's thread,
        // keeping no browser object (see `gamepad_web`).
        #[cfg(all(feature = "gamepad", target_arch = "wasm32"))]
        if !self.ctx.has_gamepad_backend() {
            self.ctx.set_gamepad_backend(ponko_input::gamepad_web::WebGamepads::new(
                ponko_input::gamepad_web::BrowserPads,
            ));
        }

        // The web's storage is read now (see `resumed`); a canvas has no
        // default-sized window to show first.
        #[cfg(target_arch = "wasm32")]
        if self.config.restore_window {
            match self.ctx.window.restore_settings(&self.ctx.storage) {
                // The title belongs to the game, as on the desktop.
                Ok(()) => {
                    let _ = self.ctx.window.set_title(self.config.title.clone());
                }
                Err(e) => ponko_base::say!(Warn, "opening the window with its default settings: {e}"),
            }
        }
        if !self.started {
            self.ctx.start_settings(self.config.player_part.take(), true);
            self.ctx.ui.follow_system_motion(crate::platform::motion::less_motion());
            self.ctx.set_in_setup(true);
            let ran = run_setups(std::mem::take(&mut self.config.setups), &mut self.ctx);
            self.ctx.set_in_setup(false);
            match ran {
                Ok(frame_fns) => {
                    frame_fns.into_iter().for_each(|f| self.config.add_setup_closure(f));
                    self.ctx.apply_commands();
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            }
            self.started = true;
            // For the Blender add-on: the properties this game reads.
            #[cfg(all(feature = "3d", not(target_arch = "wasm32")))]
            if self.ctx.assets.watcher.on()
                && let Some(folder) = crate::assets::project_folder()
            {
                super::leave_schema(&self.ctx, &folder);
            }
            #[cfg(all(target_arch = "wasm32", feature = "web-control"))]
            {
                self.browser_control = crate::control::web::BrowserControl::from_page();
            }
        }

        // Don't count setup time (e.g. asset loading) as the first frame's dt.
        self.last_frame = Instant::now();
        if let Some(window) = window {
            window.request_redraw();
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.error.is_some() {
            event_loop.exit();
            return;
        }
        if let Some(window) = self.window.clone() {
            // Back in front (iOS and Android; the first resume is the
            // launch and changes nothing).
            #[cfg(not(target_arch = "wasm32"))]
            self.lifecycle(crate::window::WindowEvent::Resumed);
            #[cfg(target_os = "ios")]
            self.follow_ios_insets(&window);
            #[cfg(target_os = "android")]
            self.follow_android_insets();
            if let Some(renderer) = &mut self.ctx.gfx.renderer {
                renderer.surface_event(crate::render::surface_lifecycle::SurfaceEvent::Suspended(false));
                // Android made a new native surface for the window.
                #[cfg(target_os = "android")]
                renderer.restore_window_surface();
                let size = crate::render::surface_size(&window);
                renderer.resize(size.width, size.height);
            }
            window.request_redraw();
            return;
        }

        let attributes = Window::default_attributes().with_title(self.config.title.clone());
        // The icon `ponko package` put into the program.
        #[cfg(target_os = "windows")]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            let icon = super::window_service::program_icon();
            attributes.with_window_icon(icon.clone()).with_taskbar_icon(icon)
        };
        // A game has the whole screen: no status bar over it.
        #[cfg(target_os = "ios")]
        let attributes = {
            use winit::platform::ios::WindowAttributesExtIOS;
            attributes.with_prefers_status_bar_hidden(true)
        };
        // The first window opens with its final settings (the saved ones with
        // `restore_window_settings`), so no default-sized window shows first.
        // The web reads its storage after the canvas exists (see `start`).
        #[cfg(not(target_arch = "wasm32"))]
        let (attributes, settings) = {
            let handles: Vec<_> = event_loop.available_monitors().collect();
            let primary = event_loop.primary_monitor();
            let monitors: Vec<_> = handles
                .iter()
                .map(|m| super::window_service::monitor_info(m, primary.as_ref()))
                .collect();
            let settings = self.config.first_window_settings(&self.ctx.storage, &monitors, false);
            let mut settings = crate::played::window(settings, &monitors);
            let fullscreen = super::window_service::fullscreen_on(&handles, &settings.mode).unwrap_or_else(|e| {
                ponko_base::say!(Warn, "restoring window settings in windowed mode: {e}");
                settings.mode = crate::window::WindowMode::Windowed;
                None
            });
            (
                super::window_service::first_window_attributes(attributes, &settings, fullscreen),
                settings,
            )
        };
        #[cfg(target_arch = "wasm32")]
        let (attributes, settings) = {
            let settings = self.config.default_window_settings();
            let attributes = attributes.with_inner_size(LogicalSize::new(self.config.width, self.config.height));
            (crate::web::canvas_attributes(attributes), settings)
        };
        // The accessibility adapter has to be on the view (macOS) or the
        // window (Windows) before it is first shown, so the window starts
        // hidden and is shown right after.
        #[cfg(all(feature = "accessibility", any(target_os = "macos", target_os = "windows")))]
        let attributes = attributes.with_visible(false);
        // macOS places a new window by its content's corner, but reports
        // and moves it by its frame's (`WindowState::physical_position`): the window
        // starts hidden and is moved by its frame before it is shown, so a
        // saved position comes back where it was, not a title bar higher.
        #[cfg(target_os = "macos")]
        let outer_position = settings
            .physical_position
            .filter(|_| settings.mode == crate::window::WindowMode::Windowed);
        #[cfg(target_os = "macos")]
        let attributes = if outer_position.is_some() {
            attributes.with_visible(false)
        } else {
            attributes
        };
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(e) => {
                let error = Error::new(ErrorKind::Unsupported, format!("could not create the window: {e}"));
                #[cfg(target_arch = "wasm32")]
                crate::web::finish_startup(Err(error.clone()));
                self.error = Some(error);
                event_loop.exit();
                return;
            }
        };
        #[cfg(target_os = "macos")]
        if let Some(p) = outer_position {
            window.set_outer_position(winit::dpi::PhysicalPosition::new(p.x, p.y));
        }
        #[cfg(feature = "accessibility")]
        {
            self.access = Some(crate::ui::UiAccessAdapter::for_window(&window, &self.config.title));
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            window.set_visible(true);
        }
        #[cfg(all(target_os = "macos", not(feature = "accessibility")))]
        if outer_position.is_some() {
            window.set_visible(true);
        }
        let window = Arc::new(window);
        self.ctx.window.attach(
            super::window_service::Backend::new(
                window.clone(),
                self.cursor_sources.clone(),
                self.cursor_state.clone(),
                self.window_epoch.clone(),
            ),
            settings,
        );
        self.window = Some(window.clone());
        if self.ctx.played_as.is_none() {
            self.ctx
                .input
                .set_platform_touch(crate::input::touch::platform_has_touch());
        }
        #[cfg(target_os = "ios")]
        {
            crate::platform::ios::adopt_scene(&window);
            self.follow_ios_insets(&window);
            crate::platform::ios::watch_keyboard();
        }
        #[cfg(target_os = "android")]
        {
            self.follow_android_insets();
            self.follow_android_audio();
        }
        #[cfg(target_arch = "wasm32")]
        crate::input::touch::prepare_canvas(&window);
        let display = event_loop.owned_display_handle();
        let vsync = self.ctx.gfx.vsync;
        // The 3D frame's samples per pixel so far (setup hasn't run yet: the
        // default). A count set by a setup callback applies right after it
        // (`Ctx::follow_msaa`), before the first frame.
        #[cfg(feature = "3d")]
        let msaa = self.ctx.scene3d.post.msaa;
        #[cfg(not(feature = "3d"))]
        let msaa = 4;
        // HDR output as `Game::hdr_output` set it: the window opens for it.
        let hdr = self.ctx.gfx.hdr_output;

        // Desktop: open the GPU and start right away.
        #[cfg(not(target_arch = "wasm32"))]
        match Renderer::new(window, display, vsync, msaa, hdr) {
            Ok(renderer) => self.start(renderer),
            Err(error) => self.error = Some(error),
        }
        if self.error.is_some() {
            event_loop.exit();
        }

        // Web: the browser can't block, so fetch the assets, read the
        // player's stored files (`ctx.storage`) and open the GPU
        // in a task, which sends `UserEvent::Ready` when done.
        #[cfg(target_arch = "wasm32")]
        if let Some(proxy) = self.proxy.take() {
            let context_proxy = proxy.clone();
            let context_lost = std::rc::Rc::new(std::cell::Cell::new(false));
            let listener_lost = context_lost.clone();
            self.startup_context = crate::web::ContextLostListener::new(&window, move || {
                listener_lost.set(true);
                let _ = context_proxy.send_event(UserEvent::Ready(Box::new(Err(crate::web::context_lost()))));
            });
            #[cfg(target_feature = "atomics")]
            let threads = self.config.web_threads;
            wasm_bindgen_futures::spawn_local(async move {
                // Worker threads first: setup and every frame after it may
                // use them, and none may run before they are up (the
                // page's thread can't wait for a worker to start).
                #[cfg(target_feature = "atomics")]
                crate::web_threads::start(threads).await;
                crate::web::fetch_assets().await;
                crate::storage::preload_web().await;
                // A context-loss event can stop startup while assets are loading.
                if context_lost.get() {
                    return;
                }
                let renderer = Renderer::new_async(window, display, vsync, msaa, hdr, |reason, message| {
                    crate::web::device_lost(crate::web::DeviceLostReason::from_wgpu(reason), message);
                })
                .await
                .map_err(|error| error.context("Could not initialize WebGPU or WebGL2"));
                let _ = proxy.send_event(UserEvent::Ready(Box::new(renderer)));
            });
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        // The app is losing the screen (iOS: about to go inactive; Android:
        // its surface is going). One more frame while it still may draw,
        // so the game's systems see `Suspended` (and can save); then none
        // until it resumes. On the web, `page_shown` does it.
        #[cfg(not(target_arch = "wasm32"))]
        if self.lifecycle(crate::window::WindowEvent::Suspended) {
            self.frame_in(event_loop);
            // The system may end the app without another word.
            self.ctx.before_leaving();
        }
        #[cfg(target_arch = "wasm32")]
        let _ = event_loop;
        if let Some(renderer) = &mut self.ctx.gfx.renderer {
            renderer.surface_event(crate::render::surface_lifecycle::SurfaceEvent::Suspended(true));
            // Its native surface is destroyed once this returns.
            #[cfg(target_os = "android")]
            renderer.release_window_surface();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let renderer = match event {
            UserEvent::Ready(renderer) => *renderer,
            #[cfg(target_arch = "wasm32")]
            UserEvent::PageShown(shown) => return self.page_shown(event_loop, shown),
        };
        if self.started || self.error.is_some() {
            return;
        }
        // A WebGPU device lost since it was chosen: setup doesn't run on it.
        #[cfg(target_arch = "wasm32")]
        let renderer = match crate::web::take_device_lost_at_start() {
            Some(lost) => renderer.and(Err(lost)),
            None => renderer,
        };
        match renderer {
            Ok(renderer) => self.start(renderer),
            Err(error) => self.error = Some(error),
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.startup_context = None;
            crate::web::finish_startup(self.error.clone().map_or(Ok(()), Err));
            // While playing, a lost context stops the game for good: wgpu
            // can't draw on a restored one. The page says so.
            if self.started
                && let Some(window) = &self.window
            {
                self.startup_context = crate::web::ContextLostListener::new(window, || {
                    crate::web::report_failure(crate::web::context_lost_while_playing());
                });
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(error) = &self.error {
            eprintln!("{error}");
        }
        if self.error.is_some() {
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if matches!(
            event,
            WindowEvent::Resized(_)
                | WindowEvent::Moved(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
        ) {
            self.window_epoch.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }

        // Browsers allow sound only from the first click, tap or key press
        // on (the audio output opens then); on the desktop it does nothing.
        if is_user_gesture(&event) {
            self.ctx.audio.backend.user_gesture();
        }

        if crate::played::key(&mut self.ctx, &event) {
            return;
        }

        #[cfg(feature = "inspector")]
        if let Some(inspector) = &mut self.inspector {
            if let WindowEvent::KeyboardInput { event: key, .. } = &event
                && key.state == ElementState::Pressed
                && !key.repeat
                && let PhysicalKey::Code(code) = key.physical_key
                && Key::from_winit(code) == Some(crate::inspector::TOGGLE_KEY)
            {
                crate::inspector::warn_key_clash(&self.ctx.console, self.ctx.console_overlay.key);
                inspector.open = !inspector.open;
                // Its text fields may have changed the window's IME.
                self.ctx.input.reapply_ime();
                window.request_redraw();
                return;
            }
            if inspector.on_event(&window, &event) {
                return;
            }
        }

        #[cfg(feature = "accessibility")]
        if let Some(access) = &mut self.access {
            match &event {
                WindowEvent::Focused(focused) => access.set_window_focused(*focused),
                // AT-SPI is told where the window is (the others ask it).
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => access.follow_window(&window),
                _ => {}
            }
        }

        let engine_event = match &event {
            WindowEvent::CloseRequested => Some(crate::window::WindowEvent::CloseRequested),
            WindowEvent::Focused(v) => Some(crate::window::WindowEvent::Focused(*v)),
            WindowEvent::DroppedFile(p) => Some(crate::window::WindowEvent::FileDropped(p.clone())),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                Some(crate::window::WindowEvent::ScaleFactorChanged(*scale_factor as f32))
            }
            WindowEvent::Resized(_) => Some(crate::window::WindowEvent::Minimized(
                window.is_minimized().unwrap_or(false),
            )),
            _ => None,
        };
        if let Some(event) = engine_event
            && self.ctx.window.feed_event(&event)
        {
            self.ctx.events.send(event);
            window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => {
                window.request_redraw();
            }

            WindowEvent::RedrawRequested => self.run_frame(event_loop),

            #[cfg(feature = "3d")]
            WindowEvent::Moved(_) => {
                if self.ctx.window.refresh_render_monitor() {
                    window.request_redraw();
                }
            }

            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.ctx.perf.slow.rest();
                #[cfg(feature = "3d")]
                self.ctx.window.refresh_render_monitor();
                let size = crate::render::surface_size(&window);
                if let Some(renderer) = self.ctx.gfx.renderer.as_mut() {
                    renderer.resize(size.width, size.height);
                }
                self.ctx.set_scale_factor(window.scale_factor() as f32);
                if crate::render::surface_lifecycle::SurfaceLifecycle::nonzero_size(size.width, size.height).is_some() {
                    self.ctx.set_window_size(Self::logical_window_size(&window));
                }
                // Turning the phone moves the notch.
                #[cfg(target_arch = "wasm32")]
                self.ctx
                    .window
                    .feed_platform_safe_insets(crate::window::web_safe_insets(&window));
                #[cfg(target_os = "ios")]
                self.follow_ios_insets(&window);
                #[cfg(target_os = "android")]
                self.follow_android_insets();
                self.redraw_now();
            }

            WindowEvent::Occluded(occluded) => {
                self.ctx.perf.slow.rest();
                if let Some(renderer) = &mut self.ctx.gfx.renderer {
                    renderer.surface_event(crate::render::surface_lifecycle::SurfaceEvent::Occluded(occluded));
                }
                // A benchmark draws offscreen while hidden and keeps going.
                self.occluded = occluded && !self.ctx.perf.profiler.benchmarking();
                if !occluded {
                    window.request_redraw();
                }
            }

            WindowEvent::Focused(false) => {
                self.ctx.input.release_all();
                self.ctx.input.set_away(true);
            }

            WindowEvent::Focused(true) => {
                self.ctx.input.set_away(false);
                self.ctx.ui.follow_system_motion(crate::platform::motion::less_motion());
                // The player may have switched keyboard layouts meanwhile.
                if let Some(layout) = &mut self.layout {
                    layout.refresh();
                }
            }

            WindowEvent::Ime(ime) => self.ctx.input.feed_ime(crate::input::ImeEvent::from_winit(ime)),
            // Android's Back (button or gesture), as winit names it.
            #[cfg(target_os = "android")]
            WindowEvent::KeyboardInput { event, .. }
                if event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::BrowserBack) =>
            {
                if event.state == ElementState::Pressed && !event.repeat {
                    let back = crate::window::WindowEvent::BackRequested;
                    self.ctx.window.feed_event(&back);
                    self.ctx.events.send(back);
                    window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && let Some(text) = &event.text
                {
                    self.ctx.input.add_text(text);
                }
                if event.repeat {
                    return;
                }
                if let PhysicalKey::Code(code) = event.physical_key
                    && let Some(key) = Key::from_winit(code)
                {
                    if let Some(c) = crate::input::key_labels::typed(&event) {
                        self.ctx.input.learn_key_label(key, c);
                    }
                    self.ctx.input.set_key(key, event.state == ElementState::Pressed);
                }
            }

            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(button) = MouseButton::from_winit(button) {
                    if state == ElementState::Pressed && button == MouseButton::Left && self.click_message() {
                        return;
                    }
                    self.ctx.input.set_mouse_button(button, state == ElementState::Pressed);
                    self.follow_capture(state == ElementState::Pressed);
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                let pos = position.to_logical::<f32>(window.scale_factor());
                self.ctx.input.set_mouse_pos(Vec2::new(pos.x, pos.y));
            }

            WindowEvent::Touch(touch) => {
                let pos = touch.location.to_logical::<f32>(window.scale_factor());
                self.ctx.input.feed_touch(
                    touch.id,
                    crate::input::TouchPhase::from_winit(touch.phase),
                    Vec2::new(pos.x, pos.y),
                );
            }

            // A Mac's trackpad: its pinch and rotation are the touch
            // screen's (macOS has no touch screens; see the touch guide).
            WindowEvent::PinchGesture { delta, phase, .. } => {
                self.ctx.input.feed_trackpad(
                    crate::input::Gesture::Pinch,
                    crate::input::TouchPhase::from_winit(phase),
                    delta as f32,
                );
            }
            WindowEvent::RotationGesture { delta, phase, .. } => {
                // Degrees counterclockwise; the engine turns clockwise in radians.
                self.ctx.input.feed_trackpad(
                    crate::input::Gesture::Rotate,
                    crate::input::TouchPhase::from_winit(phase),
                    -delta.to_radians(),
                );
            }
            WindowEvent::DoubleTapGesture { .. } => {
                self.ctx
                    .input
                    .feed_trackpad(crate::input::Gesture::DoubleTap, crate::input::TouchPhase::Ended, 0.0)
            }

            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(x, y) => self.ctx.input.add_mouse_wheel(Vec2::new(x, y)),
                MouseScrollDelta::PixelDelta(p) => {
                    let p: PhysicalPosition<f64> = p;
                    let logical = p.to_logical::<f32>(window.scale_factor());
                    let lines = Vec2::new(logical.x, logical.y) / PIXELS_PER_SCROLL_LINE;
                    self.ctx.input.add_fine_wheel(lines);
                }
            },

            WindowEvent::CursorLeft { .. } => self.ctx.input.pointer_left(),

            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && self.window.as_ref().is_some_and(|w| w.has_focus())
        {
            self.ctx.input.add_mouse_motion(Vec2::new(x as f32, y as f32));
        }
    }

    /// winit 0.30's iOS loop drops a redraw asked for while it delivers
    /// redraws (each frame's own request for the next, and requests made
    /// in `about_to_wait`): ask for the frame as each pass of the polling
    /// loop starts instead, where it is kept.
    #[cfg(target_os = "ios")]
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        if self.started
            && !self.ctx.window.suspended()
            && self.next_frame.is_none_or(|next| next <= Instant::now())
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    fn memory_warning(&mut self, _event_loop: &ActiveEventLoop) {
        self.lifecycle(crate::window::WindowEvent::LowMemory);
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // iOS ignores `exit`: an app may not quit itself. A failed start
        // there ends the process instead of showing a blank screen.
        #[cfg(target_os = "ios")]
        if let Some(error) = &self.error {
            eprintln!("{error}");
            crate::crash::report_error(error);
            std::process::exit(1);
        }
        #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
        if let Some(at) = self.bench_restore_at {
            if Instant::now() < at {
                event_loop.set_control_flow(ControlFlow::WaitUntil(at));
                return;
            }
            self.bench_restore_at = None;
            if let Some(window) = &self.window {
                window.set_minimized(false);
                window.request_redraw();
            }
        }
        // Suspended: nothing to draw or simulate until the system resumes it.
        if self.ctx.window.suspended() {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        // Between two frames while a screen reader is asking: stay idle
        // (answering it) until the pause is over, then ask for the frame.
        #[cfg(feature = "accessibility")]
        if let Some(until) = self.access_gap_until {
            if Instant::now() < until {
                event_loop.set_control_flow(ControlFlow::WaitUntil(until));
                return;
            }
            self.access_gap_until = None;
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        if self.occluded {
            // Hidden: check back now and then instead of spinning a core.
            // The simulation pauses while hidden (dt is clamped on return).
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + OCCLUDED_POLL));
        } else if let Some(next) = self
            .next_frame
            .filter(|_| cfg!(not(target_arch = "wasm32")) && self.started)
        {
            // Asleep until just before the frame, then awake, so it starts in
            // time and with what the player pressed up to that moment.
            let now = Instant::now();
            if now + FRAME_WAKE < next {
                event_loop.set_control_flow(ControlFlow::WaitUntil(next - FRAME_WAKE));
            } else {
                event_loop.set_control_flow(ControlFlow::Poll);
                if now < next {
                    std::thread::yield_now();
                } else if self.unpaced() {
                    self.run_frame(event_loop);
                } else if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
        } else if self.unpaced() && self.started {
            event_loop.set_control_flow(ControlFlow::Poll);
            self.run_frame(event_loop);
        } else if cfg!(target_os = "ios") && self.started {
            // On iOS each frame is asked for as a pass of the loop starts
            // (`new_events`): poll, so passes keep coming. Presenting waits
            // for the display's next drawable, so frames stay paced by vsync.
            event_loop.set_control_flow(ControlFlow::Poll);
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

/// A panic caught at the edge of an event-loop callback, kept until the
/// event loop has returned.
///
/// The system calls some of winit's callbacks from code that cannot unwind
/// (on macOS, `resumed`, where the window opens and setup runs, comes from
/// AppKit's `applicationDidFinishLaunching`). A panic crossing one aborts
/// the process with "panic in a function that cannot unwind" and a
/// backtrace after the game's own message. Caught here, the
/// panic hook has printed that message once; the loop exits, and
/// [`resume`](Self::resume) carries the panic on from `Game::run`, so the
/// process ends as it does on other systems (exit code 101).
#[derive(Default)]
struct CaughtPanic(Option<Box<dyn std::any::Any + Send>>);

impl CaughtPanic {
    /// Runs `callback` unless an earlier one panicked, and keeps its panic.
    /// Returns whether the event loop should stop: a callback panicked,
    /// now or before.
    fn call(&mut self, callback: impl FnOnce()) -> bool {
        if self.0.is_some() {
            return true;
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback)) {
            Ok(()) => false,
            Err(panic) => {
                self.0 = Some(panic);
                true
            }
        }
    }

    /// Goes on with the kept panic, if any, where it can unwind. The panic
    /// hook doesn't run again.
    fn resume(&mut self) {
        if let Some(panic) = self.0.take() {
            std::panic::resume_unwind(panic);
        }
    }
}

/// The [`App`] as winit sees it: each callback runs through
/// [`CaughtPanic`].
struct Guarded<'a> {
    app: &'a mut App,
    panic: CaughtPanic,
}

impl Guarded<'_> {
    fn call(&mut self, event_loop: &ActiveEventLoop, callback: impl FnOnce(&mut App)) {
        let app = &mut *self.app;
        if self.panic.call(|| callback(app)) {
            // iOS ignores `exit`: an app may not quit itself. The panic's
            // message is printed and reported, so the process ends here.
            #[cfg(target_os = "ios")]
            {
                let _ = event_loop;
                std::process::exit(101);
            }
            #[cfg(not(target_os = "ios"))]
            event_loop.exit();
        }
    }
}

impl ApplicationHandler<UserEvent> for Guarded<'_> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        self.call(event_loop, |app| app.new_events(event_loop, cause));
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.call(event_loop, |app| app.resumed(event_loop));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.call(event_loop, |app| app.user_event(event_loop, event));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.call(event_loop, |app| app.window_event(event_loop, id, event));
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.call(event_loop, |app| app.device_event(event_loop, id, event));
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.call(event_loop, |app| app.about_to_wait(event_loop));
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.call(event_loop, |app| app.suspended(event_loop));
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.call(event_loop, |app| app.exiting(event_loop));
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.call(event_loop, |app| app.memory_warning(event_loop));
    }
}

/// iOS and Android: no audio stream runs while the app is away, or (on
/// Android) while a phone call has the audio. The output closes, and opens
/// again on return with every sound and the music going on from where they
/// were.
#[cfg_attr(
    not(any(all(test, feature = "audio"), target_os = "ios", target_os = "android")),
    allow(dead_code)
)]
fn hold_audio_while_away(ctx: &mut Ctx, in_call: bool) {
    ctx.audio.hold_output(ctx.window.suspended() || in_call);
}

/// Whether `event` lets a browser page start sound (a "user activation"):
/// a mouse button or key going down (not Escape) or a touch lifting.
fn is_user_gesture(event: &WindowEvent) -> bool {
    match event {
        WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
        WindowEvent::KeyboardInput { event, .. } => {
            event.state == ElementState::Pressed
                && event.physical_key != PhysicalKey::Code(winit::keyboard::KeyCode::Escape)
        }
        WindowEvent::Touch(touch) => touch.phase == winit::event::TouchPhase::Ended,
        _ => false,
    }
}

#[cfg(all(test, feature = "audio"))]
mod audio_away_tests {
    use super::*;
    use crate::window::WindowEvent;

    #[test]
    fn the_audio_output_closes_while_the_app_is_away_and_opens_on_its_return() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(402.0, 874.0));
        hold_audio_while_away(&mut ctx, false);
        assert!(!ctx.audio.backend.output_held(), "in front: open");
        assert!(ctx.window.feed_event(&WindowEvent::Suspended));
        hold_audio_while_away(&mut ctx, false);
        assert!(ctx.audio.backend.output_held(), "away: closed");
        assert!(ctx.window.feed_event(&WindowEvent::Resumed));
        hold_audio_while_away(&mut ctx, false);
        assert!(!ctx.audio.backend.output_held(), "back: open again");
        // Android: a call holds it in front too.
        hold_audio_while_away(&mut ctx, true);
        assert!(ctx.audio.backend.output_held(), "a call has the audio");
        hold_audio_while_away(&mut ctx, false);
        assert!(!ctx.audio.backend.output_held());
    }
}

#[cfg(test)]
mod caught_panic_tests {
    use super::*;

    /// What a game's setup does when its picture is not in `assets/`.
    fn load_a_missing_picture() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        ctx.gfx.load_texture("no-such-crab.png");
    }

    fn message(panic: &(dyn std::any::Any + Send)) -> String {
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(ToString::to_string))
            .unwrap_or_default()
    }

    #[test]
    fn a_panic_in_a_callback_stops_the_loop_and_later_callbacks_do_not_run() {
        let mut caught = CaughtPanic::default();
        assert!(!caught.call(|| {}), "no panic: the loop goes on");
        assert!(caught.call(load_a_missing_picture), "a panic stops the loop");
        let mut ran = false;
        assert!(caught.call(|| ran = true), "still stopping");
        assert!(!ran, "no callback runs after the panic");
    }

    #[test]
    fn the_kept_panic_resumes_with_the_missing_asset_message() {
        let mut caught = CaughtPanic::default();
        caught.call(load_a_missing_picture);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| caught.resume())).unwrap_err();
        let text = message(&*panic);
        assert!(
            text.starts_with("ponko: \"no-such-crab.png\" not found in assets/. Looked in:\n  "),
            "{text}"
        );
        assert!(
            text.contains("Check spelling and case, or place the file under one of these assets/ folders."),
            "{text}"
        );
        // Resumed once: nothing is kept for a second time.
        caught.resume();
    }
}

#[cfg(test)]
mod frame_limit_tests {
    use super::*;

    #[test]
    fn a_frame_rate_limit_holds_on_average_and_catches_nothing_up() {
        let start = Instant::now();
        let ms = |n: f64| start + Duration::from_secs_f64(n / 1000.0);
        let mut due = next_frame(None, start, 100.0);
        assert_eq!(due, ms(10.0));
        // Each frame starts a little late: the rate stays 100 a second.
        for frame in 1..50 {
            due = next_frame(Some(due), due + Duration::from_millis(3), 100.0);
            assert_eq!(due, ms(f64::from(frame + 1) * 10.0));
        }
        // A frame that took 95 ms is followed by one, not by nine.
        let late = due + Duration::from_millis(95);
        assert_eq!(next_frame(Some(due), late, 100.0), late + Duration::from_millis(10));
        // A new, lower limit counts from now on.
        assert_eq!(
            next_frame(None, start, 1e-30),
            start + Duration::from_secs(3600),
            "a rate next to 0 is a long wait, not an overflow"
        );
    }
}
