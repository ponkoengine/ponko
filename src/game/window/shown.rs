//! The loop of a game that another program shows in its window
//! (`ponko::shown`): no window, no event loop of the system. The host says
//! when there is room for a picture, and what the person does.

use std::cell::RefCell;
use std::io::BufReader;
use std::net::{SocketAddr, TcpStream};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::*;
use crate::input::{DeviceKey, GamepadAxis, GamepadBackend, GamepadButton, GamepadCapabilities, GamepadEvents};
use crate::input::{GamepadInfo, MotorLevels};
use crate::render::Gpu;
use crate::shown::pictures::{Canvas, Copying};
use crate::shown::{Fed, Pad, SLOTS, Screen, ToGame, ToHost, Wishes, read, write};
use crate::window::{Cursor, CursorGrab, Monitor, WindowBackend, WindowEvent, WindowMode, WindowRequest, WindowState};

/// The host shows no pictures any more once it hasn't asked for one this long:
/// its window or its tab is hidden.
const HIDDEN: Duration = Duration::from_millis(100);
/// How long a frame takes then, without being drawn.
const HIDDEN_FRAME: Duration = Duration::from_micros(16_667);
/// How long the host may take to say which screen there is.
const PATIENCE: Duration = Duration::from_secs(5);

/// Runs `game` for the host at `by`, an address and its token.
#[inline(never)]
pub(in crate::game) fn run(game: Game, by: &str) -> Result<(), Error> {
    connect_hotpatch();
    let host = Host::find(by).map_err(|e| {
        let what = format!("nobody shows the game at {by:?}, which PONKO_SHOWN_BY says: {e}");
        Error::new(ErrorKind::Unsupported, what)
    })?;
    let gpu = Gpu::open().map_err(|e| Error::new(ErrorKind::Unsupported, format!("could not open the GPU: {e}")))?;
    let mut app = App::new(game);
    let mut shown = Loop::new(host, gpu, &app);
    let came = shown.start(&mut app);
    while came && app.error.is_none() && shown.turn(&mut app) {}
    // What the host asked for is answered, and nothing more is asked of it.
    drop(shown);
    app.ctx.before_leaving();
    if let Some(error) = &app.error {
        crate::crash::report_error(error);
    }
    app.error.map_or(Ok(()), Err)
}

/// The connection to the program that shows the game.
struct Host {
    says: Receiver<ToGame>,
    stream: TcpStream,
}

impl Host {
    fn find(by: &str) -> std::io::Result<Self> {
        let nobody = || std::io::Error::other("it isn't an address and a token");
        let (address, token) = by.split_once('/').ok_or_else(nobody)?;
        let address: SocketAddr = address.parse().map_err(|_| nobody())?;
        if !address.ip().is_loopback() {
            return Err(std::io::Error::other("it is another computer"));
        }
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        write(&mut &stream, &ToHost::Hello { token: token.into() })?;
        let mut from = BufReader::new(stream.try_clone()?);
        let (heard, says) = channel();
        std::thread::Builder::new().name("ponko-host".into()).spawn(move || {
            let mut line = Vec::new();
            while let Some(message) = read(&mut from, &mut line) {
                if heard.send(message).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { says, stream })
    }
}

/// What goes to the host, in this order.
enum Report {
    Say(ToHost),
    /// A picture, once the GPU is done with it.
    Drawn {
        after: wgpu::SubmissionIndex,
        copying: Option<Copying>,
        since: Instant,
        number: u64,
        slot: usize,
        heard: u64,
    },
}

/// Waits for the GPU, so that the game doesn't have to.
fn report(device: &wgpu::Device, to: &TcpStream, reports: &Receiver<Report>) {
    for report in reports {
        let message = match report {
            Report::Say(message) => message,
            Report::Drawn {
                after,
                copying,
                since,
                number,
                slot,
                heard,
            } => {
                let done = wgpu::PollType::Wait {
                    submission_index: Some(after),
                    timeout: Some(PATIENCE),
                };
                if !crate::render::gpu_loss::poll(device, done) {
                    continue;
                }
                if let Some(copying) = copying {
                    copying.finish();
                }
                ToHost::Drawn {
                    number,
                    slot,
                    heard,
                    ms: since.elapsed().as_secs_f32() * 1000.0,
                }
            }
        };
        if write(&mut &*to, &message).is_err() {
            return;
        }
    }
}

struct Loop {
    says: Receiver<ToGame>,
    reports: Option<Sender<Report>>,
    reporter: Option<std::thread::JoinHandle<()>>,
    gpu: Gpu,
    window: Rc<RefCell<HostWindow>>,
    /// The wishes the host knows.
    said: Wishes,
    pads: Arc<Mutex<HostPads>>,
    screen: Screen,
    canvas: Option<Canvas>,
    /// The number of the last picture in each slot, 0 for none.
    drawn: [u64; SLOTS],
    number: u64,
    /// There is room for a picture, and the host keeps the one of this number
    /// and those after it.
    asked: Option<u64>,
    /// When the next frame runs, if nobody asks for it.
    due: Instant,
    /// With a frame rate limit (`Graphics::set_frame_limit`): when the next
    /// picture may start.
    limited: Option<Instant>,
    /// How much of what the person did has come.
    heard: u64,
    /// Whether the host has said all it knew before the game came.
    introduced: bool,
}

impl Loop {
    fn new(host: Host, gpu: Gpu, app: &App) -> Self {
        let (reports, waiting) = channel();
        let device = gpu.device.clone();
        let stream = host.stream;
        let reporter = std::thread::Builder::new()
            .name("ponko-pictures".into())
            .spawn(move || report(&device, &stream, &waiting));
        Self {
            says: host.says,
            reports: Some(reports),
            reporter: reporter.ok(),
            gpu,
            window: Rc::new(RefCell::new(HostWindow {
                wishes: Wishes {
                    title: app.config.title.clone(),
                    ..Wishes::default()
                },
                focused: false,
                screen: Screen::new(app.config.width, app.config.height, 1.0),
            })),
            said: Wishes::default(),
            pads: Arc::default(),
            screen: Screen::new(app.config.width, app.config.height, 1.0),
            canvas: None,
            drawn: [0; SLOTS],
            number: 0,
            asked: None,
            due: Instant::now(),
            limited: None,
            heard: 0,
            introduced: false,
        }
    }

    fn say(&self, report: Report) {
        if let Some(reports) = &self.reports {
            let _ = reports.send(report);
        }
    }

    /// Runs the setup. Whether the host is still there.
    fn start(&mut self, app: &mut App) -> bool {
        // The setup should find the screen and the controllers there are.
        let until = Instant::now() + PATIENCE;
        while !self.introduced {
            match self.says.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(message) => self.hear(app, message),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        let settings = app.config.default_window_settings();
        app.ctx.window.attach(Backend::new(self.window.clone()), settings);
        if let Some(labels) = crate::input::key_labels::KeyLabels::system() {
            app.ctx.input.set_key_labels(labels);
        }
        if !app.ctx.has_gamepad_backend() {
            app.ctx.set_gamepad_backend(PadsOfHost {
                host: self.pads.clone(),
                known: Vec::new(),
            });
        }
        self.fit(app);
        let renderer = Renderer::embedded(&self.gpu, (self.screen.width, self.screen.height));
        app.start(renderer);
        self.canvas = None;
        self.fit(app);
        true
    }

    /// Waits for the next frame, and runs it. Whether there will be more.
    fn turn(&mut self, app: &mut App) -> bool {
        let slot = loop {
            let slot = self.asked.and_then(|held| self.free(held));
            let early = self.limited.filter(|at| *at > Instant::now());
            if let Some(slot) = slot.filter(|_| early.is_none()) {
                // All that has come, so that the picture has it.
                match self.says.try_recv() {
                    Ok(message) => self.hear(app, message),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break Some(slot),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
                }
                continue;
            }
            // The host waits for its turn then, and isn't hidden.
            let until = early.filter(|_| slot.is_some()).unwrap_or(self.due);
            match self.says.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(message) => self.hear(app, message),
                Err(RecvTimeoutError::Timeout) if slot.is_some() && early.is_some() => {}
                Err(RecvTimeoutError::Timeout) => break None,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        };
        self.fit(app);
        let since = Instant::now();
        let limit = app.ctx.gfx.frame_limit_now(self.window.borrow().focused);
        self.limited = limit.map(|rate| next_frame(self.limited, since, rate));
        let picture = slot.and_then(|slot| {
            let texture = self.canvas.as_ref()?.textures.get(slot)?;
            Some((slot, texture.clone()))
        });
        if let Some(renderer) = &mut app.ctx.gfx.renderer {
            renderer.draw_into(picture.as_ref().map(|(_, texture)| texture.clone()));
        }
        let goes_on = app.frame(None);
        if let (Some((slot, _)), Some(renderer)) = (picture, &mut app.ctx.gfx.renderer) {
            self.asked = None;
            self.due = since + HIDDEN;
            if let (Some(after), Some(canvas)) = (renderer.take_hidden(), &self.canvas) {
                self.number += 1;
                self.drawn[slot] = self.number;
                let copy = canvas.hand_over(&self.gpu.device, &self.gpu.queue, slot);
                let (after, copying) = copy.map_or((after, None), |(after, copying)| (after, Some(copying)));
                self.say(Report::Drawn {
                    after,
                    copying,
                    since,
                    number: self.number,
                    slot,
                    heard: self.heard,
                });
            }
        } else {
            self.due = since + HIDDEN_FRAME;
        }
        self.wish(app);
        goes_on
    }

    /// A slot nobody looks at any more, where the host has the picture `held`.
    fn free(&self, held: u64) -> Option<usize> {
        let (slot, number) = self.drawn.iter().copied().enumerate().min_by_key(|(_, n)| *n)?;
        (number == 0 || number < held).then_some(slot)
    }

    /// Makes the pictures for the screen there is, if they are of another.
    fn fit(&mut self, app: &mut App) {
        let screen = self.window.borrow().screen;
        let limit = self.gpu.device.limits().max_texture_dimension_2d;
        let size = (screen.width.min(limit), screen.height.min(limit));
        if self.canvas.as_ref().is_some_and(|c| c.size == size) && self.screen == screen {
            return;
        }
        let before = std::mem::replace(&mut self.screen, screen);
        if self.canvas.as_ref().is_none_or(|c| c.size != size) {
            match Canvas::new(&self.gpu.device, size) {
                Ok(canvas) => {
                    self.say(Report::Say(ToHost::Pictures {
                        width: size.0,
                        height: size.1,
                        place: canvas.place.clone(),
                    }));
                    self.canvas = Some(canvas);
                    self.drawn = [0; SLOTS];
                }
                Err(e) => {
                    let what = format!("no memory for pictures that the editor can show: {e}");
                    app.error = Some(Error::new(ErrorKind::Unsupported, what));
                    return;
                }
            }
        }
        // The scale first: placing the cameras for the size uses it.
        app.ctx.set_scale_factor(screen.scale);
        if let Some(renderer) = &mut app.ctx.gfx.renderer {
            renderer.resize_embedded(size.0, size.1, screen.scale);
            app.ctx.perf.slow.rest();
        }
        app.ctx.set_window_size(screen.points());
        app.ctx.window.feed_platform_safe_insets(screen.insets);
        if before.scale != screen.scale {
            tell(app, WindowEvent::ScaleFactorChanged(screen.scale));
        }
        #[cfg(feature = "3d")]
        app.ctx.window.refresh_render_monitor();
    }

    /// Says what the game wants of the window, if it is something new.
    fn wish(&mut self, app: &mut App) {
        let mut window = self.window.borrow_mut();
        let wishes = &mut window.wishes;
        let input = &mut app.ctx.input;
        wishes.captured = input.wants_capture();
        input.capture.applied = wishes.captured;
        wishes.text = input.wished_ime();
        let pads = self.pads.lock().unwrap_or_else(PoisonError::into_inner);
        if wishes.rumble != pads.rumble {
            wishes.rumble.clone_from(&pads.rumble);
        }
        drop(pads);
        if *wishes != self.said {
            self.said.clone_from(wishes);
            let wishes = wishes.clone();
            drop(window);
            self.say(Report::Say(ToHost::Wishes(wishes)));
        }
    }

    fn hear(&mut self, app: &mut App, message: ToGame) {
        match message {
            ToGame::Next { held } => self.asked = Some(held),
            ToGame::Screen(screen) => self.window.borrow_mut().screen = screen.sane(),
            ToGame::Focus(focus) => {
                // What the host says last of what it knew before.
                self.introduced = true;
                self.window.borrow_mut().focused = focus;
                if !focus {
                    app.ctx.input.release_all();
                }
                app.ctx.input.set_away(!focus);
                tell(app, WindowEvent::Focused(focus));
            }
            ToGame::Quiet(quiet) => app.ctx.audio.hold_output(quiet),
            ToGame::Pads(pads) => self.pads.lock().unwrap_or_else(PoisonError::into_inner).now = pads,
            ToGame::Fed(fed) => {
                self.heard += 1;
                feed(app, fed);
            }
        }
    }
}

impl Drop for Loop {
    /// The host hears everything that was said before the game is gone.
    fn drop(&mut self) {
        self.reports = None;
        if let Some(reporter) = self.reporter.take() {
            let _ = reporter.join();
        }
    }
}

fn tell(app: &mut App, event: WindowEvent) {
    if app.ctx.window.feed_event(&event) {
        app.ctx.events.send(event);
    }
}

/// As the window's events do.
fn feed(app: &mut App, fed: Fed) {
    if matches!(fed, Fed::Button(crate::input::MouseButton::Left, true)) && app.click_message() {
        return;
    }
    let ctx = &mut *app.ctx;
    match fed {
        Fed::Key(key, down, types) => {
            if down && crate::played::pressed(ctx, key, false) {
                return;
            }
            if let Some(c) = types {
                ctx.input.learn_key_label(key, c);
            }
            ctx.input.set_key(key, down);
        }
        Fed::Again(key) => {
            crate::played::pressed(ctx, key, true);
        }
        Fed::Text(text) => ctx.input.add_text(&text),
        Fed::Button(button, down) => {
            if !crate::played::clicked(ctx, button, down) {
                ctx.input.set_mouse_button(button, down);
            }
        }
        Fed::Move(at) => ctx.input.set_mouse_pos(at),
        Fed::Motion(delta) => ctx.input.add_mouse_motion(delta),
        Fed::Wheel(lines, true) => ctx.input.add_fine_wheel(lines),
        Fed::Wheel(lines, false) => ctx.input.add_mouse_wheel(lines),
        Fed::Left => ctx.input.pointer_left(),
        Fed::Ime(event) => ctx.input.feed_ime(event),
        Fed::Trackpad(gesture, phase, amount) => ctx.input.feed_trackpad(gesture, phase, amount),
        Fed::Touch(id, phase, at) => ctx.input.feed_touch(id, phase, at),
        Fed::File(path) => tell(app, WindowEvent::FileDropped(path)),
        Fed::Close => tell(app, WindowEvent::CloseRequested),
    }
}

/// The window a shown game believes it has.
struct HostWindow {
    screen: Screen,
    focused: bool,
    wishes: Wishes,
}

/// It as the window service asks it. The clipboard is the system's.
struct Backend {
    window: Rc<RefCell<HostWindow>>,
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    clipboard: Option<arboard::Clipboard>,
}

impl Backend {
    fn new(window: Rc<RefCell<HostWindow>>) -> Self {
        Self {
            window,
            #[cfg(not(any(target_os = "ios", target_os = "android")))]
            clipboard: None,
        }
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard, Error> {
        let clipboard = match self.clipboard.take() {
            Some(clipboard) => clipboard,
            None => arboard::Clipboard::new().map_err(super::super::window_service::clipboard_error)?,
        };
        Ok(self.clipboard.insert(clipboard))
    }
}

impl WindowBackend for Backend {
    /// Where its window is and how large, the host decides.
    fn request(&mut self, request: &WindowRequest) -> Result<(), Error> {
        let wishes = &mut self.window.borrow_mut().wishes;
        match request {
            WindowRequest::Mode(mode) => wishes.fullscreen = *mode != WindowMode::Windowed,
            WindowRequest::Title(title) => wishes.title.clone_from(title),
            WindowRequest::Settings(settings) => {
                wishes.fullscreen = settings.mode != WindowMode::Windowed;
                wishes.title.clone_from(&settings.title);
            }
            WindowRequest::Cursor(cursor) => wishes.cursor = Cursor::clone(cursor),
            WindowRequest::CursorVisible(visible) => wishes.cursor_hidden = !visible,
            WindowRequest::CursorGrab(grab) => wishes.confined = *grab == CursorGrab::Confined,
            _ => {}
        }
        Ok(())
    }

    fn state(&self) -> WindowState {
        let window = self.window.borrow();
        WindowState {
            physical_size: glam::UVec2::new(window.screen.width, window.screen.height),
            scale_factor: window.screen.scale,
            focused: window.focused,
            mode: if window.wishes.fullscreen {
                WindowMode::Borderless(None)
            } else {
                WindowMode::Windowed
            },
            monitor: Some(0),
            ..WindowState::default()
        }
    }

    fn monitors(&self) -> Vec<Monitor> {
        let window = self.window.borrow();
        vec![Monitor {
            primary: true,
            size: glam::UVec2::new(window.screen.width, window.screen.height),
            scale_factor: window.screen.scale,
            ..Monitor::default()
        }]
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    fn clipboard_read(&mut self) -> Result<Option<String>, Error> {
        let text = self.clipboard()?.get_text();
        text.map(Some).map_err(super::super::window_service::clipboard_error)
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    fn clipboard_write(&mut self, text: &str) -> Result<(), Error> {
        let written = self.clipboard()?.set_text(text);
        written.map_err(super::super::window_service::clipboard_error)
    }

    #[cfg(any(target_os = "ios", target_os = "android"))]
    fn clipboard_read(&mut self) -> Result<Option<String>, Error> {
        crate::window::HeadlessWindow.clipboard_read()
    }

    #[cfg(any(target_os = "ios", target_os = "android"))]
    fn clipboard_write(&mut self, text: &str) -> Result<(), Error> {
        crate::window::HeadlessWindow.clipboard_write(text)
    }
}

/// The controllers as the host has them.
#[derive(Default)]
struct HostPads {
    now: Vec<Pad>,
    /// What each of them shall do.
    rumble: Vec<(u8, [f32; 4])>,
}

struct PadsOfHost {
    host: Arc<Mutex<HostPads>>,
    known: Vec<Pad>,
}

impl GamepadBackend for PadsOfHost {
    fn poll(&mut self, events: &mut GamepadEvents<'_>) {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if self.known == host.now {
            return;
        }
        let key = |pad: &Pad| DeviceKey(u64::from(pad.slot));
        for gone in &self.known {
            if !host
                .now
                .iter()
                .any(|pad| pad.slot == gone.slot && pad.name == gone.name)
            {
                events.disconnected(key(gone));
            }
        }
        for pad in &host.now {
            let old = self
                .known
                .iter()
                .find(|old| old.slot == pad.slot && old.name == pad.name);
            if old.is_none() {
                events.connected(
                    key(pad),
                    GamepadInfo {
                        name: pad.name.clone(),
                        family: pad.family,
                        vendor_id: pad.ids.map(|ids| ids.0),
                        product_id: pad.ids.map(|ids| ids.1),
                        capabilities: GamepadCapabilities {
                            rumble: pad.rumbles,
                            ..GamepadCapabilities::default()
                        },
                    },
                );
            }
            let (buttons, axes) = old.map_or((0, [0.0; 6]), |old| (old.buttons, old.axes));
            for (i, &button) in GamepadButton::ALL.iter().enumerate() {
                let down = pad.buttons & (1 << i) != 0;
                if down != (buttons & (1 << i) != 0) {
                    events.button(key(pad), button, down);
                }
            }
            for (i, &axis) in GamepadAxis::ALL.iter().enumerate() {
                if pad.axes[i] != axes[i] {
                    events.axis(key(pad), axis, pad.axes[i]);
                }
            }
        }
        self.known.clone_from(&host.now);
    }

    fn set_rumble(&mut self, device: DeviceKey, levels: MotorLevels) {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = device.0 as u8;
        host.rumble.retain(|(of, _)| *of != slot);
        if !levels.is_off() {
            let motors = [levels.strong, levels.weak, levels.left_trigger, levels.right_trigger];
            host.rumble.push((slot, motors));
        }
    }
}
