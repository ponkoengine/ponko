//! The program that shows the game.

use std::collections::VecDeque;
use std::io::{BufReader, Write as _};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glam::Vec2;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::keyboard::PhysicalKey;

use super::pictures::Gallery;
use super::{Fed, Pad, Screen, ToGame, ToHost, Wishes, read, write};
use crate::input::backend::GamepadDriver;
use crate::input::{Gamepad, GamepadAxis, GamepadButton, Gesture, ImeEvent, Input, Key, MotorLevels, MouseButton};
use crate::render::Gpu;

/// How much may wait for a game that doesn't listen. What comes then is lost,
/// so that it can't hold the host up.
const WAITING: usize = 4096;
/// How long somebody who connects may take to say who they are.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long after pictures that can't be found the next may still come.
const OTHERS_COME: Duration = Duration::from_secs(2);

/// A game that is shown here; see the [module](super).
pub struct Shown {
    link: Arc<Link>,
    address: String,
    out: SyncSender<ToGame>,
}

struct Link {
    gpu: Gpu,
    wake: Box<dyn Fn() + Send + Sync>,
    closed: AtomicBool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The connection to the game, once it has said who it is.
    game: Option<TcpStream>,
    ended: bool,
    /// Since when there are no pictures, and why.
    problem: Option<(Instant, String)>,
    screen: Option<Screen>,
    focus: bool,
    quiet: bool,
    pads: Vec<Pad>,
    wishes: Wishes,
    gallery: Option<Arc<Gallery>>,
    /// The newest finished picture, and the one that is shown.
    newest: Option<Finished>,
    shown: Option<Finished>,
    /// The numbers of the pictures shown at the last two calls of `next`.
    held: [u64; 2],
    /// When something was done, by its number, until it is seen.
    done: VecDeque<(u64, Instant)>,
    fed: u64,
    /// Something was lost on its way to a game that didn't listen.
    lost: bool,
    heard_of: Option<Instant>,
    timing: Timing,
    /// When the last pictures came, for how many there are in a second.
    arrivals: VecDeque<Instant>,
}

#[derive(Clone)]
struct Finished {
    texture: wgpu::Texture,
    number: u64,
    heard: u64,
}

/// How fast a game's pictures come.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct Timing {
    /// Pictures in the last second.
    pub fps: f32,
    /// From the start of a frame until its picture is there, in milliseconds.
    pub frame_ms: f32,
    /// From something a person does until the picture that has it is taken
    /// to be shown, in milliseconds. 0 as long as nobody did anything.
    pub delay_ms: f32,
}

/// Where the picture is in the host's window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// Its top left corner, in pixels of the window.
    pub corner: Vec2,
    /// Pixels of the window to a point of the game.
    pub per_point: f32,
    /// The window's scale factor.
    pub scale: f32,
}

impl Placed {
    fn point(&self, at: winit::dpi::PhysicalPosition<f64>) -> Vec2 {
        (Vec2::new(at.x as f32, at.y as f32) - self.corner) / self.per_point.max(0.001)
    }
}

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shown")
            .field("connected", &self.connected())
            .finish_non_exhaustive()
    }
}

impl Shown {
    /// Waits for a game to show on `gpu`, the device the host draws with.
    /// `wake` is called, on another thread, when there is a new picture or
    /// the game wants something else of the window.
    ///
    /// # Errors
    /// If this computer lets nobody listen.
    pub fn listen(gpu: &Gpu, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let token = crate::control::random_token()?;
        let address = format!("{}/{token}", listener.local_addr()?);
        let link = Arc::new(Link {
            gpu: gpu.clone(),
            wake: Box::new(wake),
            closed: AtomicBool::new(false),
            state: Mutex::default(),
        });
        let (out, waiting) = sync_channel(WAITING);
        let theirs = link.clone();
        std::thread::Builder::new()
            .name("ponko-shown".into())
            .spawn(move || theirs.serve(&listener, &token, waiting))?;
        Ok(Self { link, address, out })
    }

    /// What [`BY`](super::BY) has to be for the game to find this.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Whether the game is there. It isn't before its start, nor after its end.
    #[must_use]
    pub fn connected(&self) -> bool {
        let state = self.link.state();
        state.game.is_some() && !state.ended
    }

    /// Whether it was there and is gone.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.link.state().ended
    }

    /// Why there are no pictures, if something is wrong with them.
    ///
    /// Pictures of a size that the game has already left, or of a game that
    /// has just ended, are gone too when a busy host looks for them: so it
    /// is only a problem once a running game has made no others for a while.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let state = self.link.state();
        let (since, why) = state.problem.as_ref()?;
        (since.elapsed() > OTHERS_COME && !state.ended).then(|| why.clone())
    }

    /// The screen the game has from now on. Each other size makes new
    /// pictures, so wait until the window has the size it will keep.
    pub fn set_screen(&self, screen: Screen) {
        let screen = screen.sane();
        if self.link.state().screen.replace(screen) != Some(screen) {
            self.send(ToGame::Screen(screen));
        }
    }

    /// Whether the keyboard, the mouse and the controllers are the game's. It
    /// lets go of all keys when they no longer are.
    pub fn set_focus(&self, focus: bool) {
        let before = std::mem::replace(&mut self.link.state().focus, focus);
        if before != focus {
            self.send(ToGame::Focus(focus));
        }
    }

    /// Whether nothing of the game is heard. It doesn't know.
    pub fn set_quiet(&self, quiet: bool) {
        let before = std::mem::replace(&mut self.link.state().quiet, quiet);
        if before != quiet {
            self.send(ToGame::Quiet(quiet));
        }
    }

    /// Lets the game draw one more picture. Call it as early as possible in
    /// each frame of a window that shows it, and not while it is hidden: the
    /// game then goes on without drawing.
    pub fn next(&self) {
        let mut state = self.link.state();
        // The GPU may still show the picture of the frame before.
        let shown = state.shown.as_ref().map_or(0, |p| p.number);
        let held = state.held[1];
        state.held = [held, shown];
        let connected = state.game.is_some() && !state.ended;
        drop(state);
        if connected {
            self.send(ToGame::Next { held });
        }
    }

    /// The newest picture, to show it now: the colors are stored as they are
    /// (`Rgba8Unorm`), for hosts that blend in gamma space, as egui does. Ask
    /// as late as possible in a frame. After the end of the game it is the
    /// last one.
    pub fn picture(&self) -> Option<wgpu::Texture> {
        let mut state = self.link.state();
        let newer = state.newest.take();
        if let Some(picture) = newer {
            let mut since = None;
            while state.done.front().is_some_and(|(number, _)| *number <= picture.heard) {
                since = since.or(state.done.pop_front());
            }
            if let Some((_, at)) = since {
                smooth(&mut state.timing.delay_ms, at.elapsed().as_secs_f32() * 1000.0);
            }
            state.shown = Some(picture);
        }
        state.shown.as_ref().map(|p| p.texture.clone())
    }

    /// The size of the picture that is shown, in pixels.
    #[must_use]
    pub fn size(&self) -> Option<(u32, u32)> {
        let state = self.link.state();
        let picture = state.newest.as_ref().or(state.shown.as_ref())?;
        Some((picture.texture.width(), picture.texture.height()))
    }

    /// What the game wants of the window.
    #[must_use]
    pub fn wishes(&self) -> Wishes {
        self.link.state().wishes.clone()
    }

    /// How fast its pictures come.
    #[must_use]
    pub fn timing(&self) -> Timing {
        let state = self.link.state();
        let now = Instant::now();
        let last_second = |t: &&Instant| now.duration_since(**t) < Duration::from_secs(1);
        let mut recent = state.arrivals.iter().filter(last_second);
        let since = recent.next().map(|first| now.duration_since(*first).as_secs_f32());
        // The first of them began the time that is counted.
        let fps = since.map_or(0.0, |since| recent.count() as f32 / since.max(0.1));
        Timing { fps, ..state.timing }
    }

    /// How long nothing came from the game. It says something with each
    /// picture, so one that is asked for them and is silent hangs.
    #[must_use]
    pub fn silent_for(&self) -> Duration {
        self.link.state().heard_of.map_or(Duration::ZERO, |at| at.elapsed())
    }

    /// Hands on what happened in the host's window, where the picture is
    /// `placed`. Whether it was something a game is told.
    pub fn window_event(&self, event: &WindowEvent, placed: &Placed) -> bool {
        let pressed = |state: &ElementState| *state == ElementState::Pressed;
        let phase = crate::input::TouchPhase::from_winit;
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if pressed(&event.state)
                    && let Some(text) = &event.text
                {
                    self.feed(Fed::Text(text.to_string()));
                }
                let key = match event.physical_key {
                    PhysicalKey::Code(code) => Key::from_winit(code),
                    PhysicalKey::Unidentified(_) => None,
                };
                if let Some(key) = key.filter(|_| event.repeat) {
                    self.feed(Fed::Again(key));
                } else if let Some(key) = key {
                    self.feed(Fed::Key(
                        key,
                        pressed(&event.state),
                        crate::input::key_labels::typed(event),
                    ));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(button) = MouseButton::from_winit(*button) {
                    self.feed(Fed::Button(button, pressed(state)));
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.feed(Fed::Move(placed.point(*position))),
            WindowEvent::CursorLeft { .. } => self.feed(Fed::Left),
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(x, y) => self.feed(Fed::Wheel(Vec2::new(*x, *y), false)),
                MouseScrollDelta::PixelDelta(p) => {
                    let points = Vec2::new(p.x as f32, p.y as f32) / placed.scale.max(0.01);
                    self.feed(Fed::Wheel(points / crate::game::PIXELS_PER_SCROLL_LINE, true));
                }
            },
            WindowEvent::Ime(ime) => self.feed(Fed::Ime(ImeEvent::from_winit(ime.clone()))),
            WindowEvent::Touch(touch) => {
                self.feed(Fed::Touch(touch.id, phase(touch.phase), placed.point(touch.location)));
            }
            WindowEvent::PinchGesture { delta, phase: p, .. } => {
                self.feed(Fed::Trackpad(Gesture::Pinch, phase(*p), *delta as f32));
            }
            WindowEvent::RotationGesture { delta, phase: p, .. } => {
                self.feed(Fed::Trackpad(Gesture::Rotate, phase(*p), -delta.to_radians()));
            }
            WindowEvent::DoubleTapGesture { .. } => {
                self.feed(Fed::Trackpad(Gesture::DoubleTap, crate::input::TouchPhase::Ended, 0.0));
            }
            WindowEvent::DroppedFile(path) => self.feed(Fed::File(path.clone())),
            _ => return false,
        }
        true
    }

    /// The mouse itself moved, by a `DeviceEvent::MouseMotion`: what turns the
    /// view of a game that has caught it.
    pub fn mouse_motion(&self, delta: Vec2) {
        self.feed(Fed::Motion(delta));
    }

    /// Hands on what the keyboard or the mouse did by `event`, which came from
    /// elsewhere than a window: a test, or a tool that plays.
    pub fn input_event(&self, event: &crate::actions::InputEvent) {
        use crate::actions::InputEvent as E;
        self.feed(match event {
            E::Key(key, down) => Fed::Key(*key, *down, None),
            E::Mouse(button, down) => Fed::Button(*button, *down),
            E::MouseMove(at) => Fed::Move(*at),
            E::MouseMotion(delta) => Fed::Motion(*delta),
            E::MouseWheel(delta) => Fed::Wheel(*delta, false),
            _ => return,
        });
    }

    /// The pointer is no longer over the picture.
    pub fn pointer_left(&self) {
        self.feed(Fed::Left);
    }

    /// Text that was typed, or pasted.
    pub fn text(&self, text: &str) {
        self.feed(Fed::Text(text.into()));
    }

    /// The window would close: as its close button does.
    pub fn close(&self) {
        self.feed(Fed::Close);
    }

    /// The controllers as they are now. Those of a game without the focus
    /// (`heard`) lie still. One that has it may make them rumble.
    pub fn pads(&self, pads: &mut Pads, heard: bool) {
        let mut now = pads.now.clone();
        if heard {
            pads.rumble = [MotorLevels::OFF; crate::input::MAX_GAMEPADS];
            for (slot, [strong, weak, left_trigger, right_trigger]) in &self.link.state().wishes.rumble {
                if let Some(rumble) = pads.rumble.get_mut(usize::from(*slot)) {
                    (rumble.strong, rumble.weak) = (*strong, *weak);
                    (rumble.left_trigger, rumble.right_trigger) = (*left_trigger, *right_trigger);
                }
            }
        } else {
            for pad in &mut now {
                (pad.buttons, pad.axes) = (0, [0.0; 6]);
            }
        }
        let mut state = self.link.state();
        if state.pads != now {
            state.pads.clone_from(&now);
            drop(state);
            self.send(ToGame::Pads(now));
        }
    }

    fn feed(&self, fed: Fed) {
        let mut state = self.link.state();
        if state.game.is_none() || state.ended {
            return;
        }
        // The game counts what it hears.
        state.fed += 1;
        let number = state.fed;
        state.done.push_back((number, Instant::now()));
        drop(state);
        if !self.send(ToGame::Fed(fed)) {
            let mut state = self.link.state();
            state.fed -= 1;
            state.done.pop_back();
        }
    }

    /// Whether it is on its way. It isn't as long as too much waits for a game
    /// that doesn't listen.
    fn send(&self, message: ToGame) -> bool {
        let state = self.link.state();
        // The first thing it hears again is how everything is by then. Keys
        // may have come up meanwhile, so it lets go of all.
        let again = state.lost.then(|| {
            let screen = state.screen.map(ToGame::Screen);
            let pads = ToGame::Pads(state.pads.clone());
            let quiet = ToGame::Quiet(state.quiet);
            let focus = [ToGame::Focus(false), ToGame::Focus(state.focus)];
            focus.into_iter().chain(screen).chain([pads, quiet])
        });
        drop(state);
        let mut all = again.into_iter().flatten().chain([message]);
        let full = all.any(|message| matches!(self.out.try_send(message), Err(TrySendError::Full(_))));
        self.link.state().lost = full;
        !full
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.link.closed.store(true, Ordering::Release);
        if let Some(game) = &self.link.state().game {
            let _ = game.shutdown(Shutdown::Both);
        } else if let Some((address, _)) = self.address.split_once('/') {
            // It still waits for somebody to come.
            let _ = TcpStream::connect(address);
        }
    }
}

fn smooth(value: &mut f32, now: f32) {
    *value = if *value == 0.0 { now } else { *value * 0.9 + now * 0.1 };
}

impl Link {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(self: Arc<Self>, listener: &TcpListener, token: &str, waiting: Receiver<ToGame>) {
        let mut waiting = Some(waiting);
        for stream in listener.incoming() {
            if self.closed.load(Ordering::Acquire) {
                return;
            }
            let Ok(stream) = stream else { continue };
            let Some(mut from) = greeted(&stream, token) else {
                continue;
            };
            let (Ok(ours), Ok(mut to)) = (stream.try_clone(), stream.try_clone()) else {
                continue;
            };
            let Some(waiting) = waiting.take() else { return };
            // Whatever was set before it came: said again, in one piece.
            let first = {
                let mut state = self.state();
                state.game = Some(ours);
                state.heard_of = Some(Instant::now());
                let screen = state.screen.map(ToGame::Screen);
                let pads = (!state.pads.is_empty()).then(|| ToGame::Pads(state.pads.clone()));
                [
                    screen,
                    pads,
                    Some(ToGame::Quiet(state.quiet)),
                    Some(ToGame::Focus(state.focus)),
                ]
            };
            let sends = std::thread::Builder::new()
                .name("ponko-shown-out".into())
                .spawn(move || {
                    let _ = to.set_nodelay(true);
                    let mut all = first.into_iter().flatten().chain(waiting.iter());
                    // Until the game or `Shown` is gone.
                    all.all(|message| write(&mut to, &message).is_ok());
                    let _ = to.flush();
                });
            if sends.is_ok() {
                self.listen(&mut from);
            }
            let _ = stream.shutdown(Shutdown::Both);
            self.state().ended = true;
            (self.wake)();
            return;
        }
    }

    fn listen(&self, from: &mut BufReader<TcpStream>) {
        let mut line = Vec::new();
        while let Some(message) = read::<ToHost>(from, &mut line) {
            if self.closed.load(Ordering::Acquire) {
                return;
            }
            match message {
                ToHost::Hello { .. } => continue,
                ToHost::Pictures { width, height, place } => {
                    let opened = Gallery::open(&self.gpu.device, (width, height), &place);
                    let mut state = self.state();
                    state.heard_of = Some(Instant::now());
                    match opened {
                        Ok(gallery) => {
                            state.gallery = Some(Arc::new(gallery));
                            state.problem = None;
                        }
                        Err(problem) => {
                            state.gallery = None;
                            state.problem = Some((Instant::now(), problem));
                        }
                    }
                }
                ToHost::Drawn {
                    number,
                    slot,
                    heard,
                    ms,
                } => {
                    let gallery = self.state().gallery.clone();
                    let Some(gallery) = gallery else { continue };
                    let Some(texture) = gallery.textures.get(slot) else {
                        continue;
                    };
                    gallery.take(&self.gpu.queue, slot);
                    let now = Instant::now();
                    let mut state = self.state();
                    state.heard_of = Some(now);
                    state.newest = Some(Finished {
                        texture: texture.clone(),
                        number,
                        heard,
                    });
                    smooth(&mut state.timing.frame_ms, ms);
                    state.arrivals.push_back(now);
                    while state
                        .arrivals
                        .front()
                        .is_some_and(|t| now - *t > Duration::from_secs(1))
                    {
                        state.arrivals.pop_front();
                    }
                }
                ToHost::Wishes(wishes) => self.state().wishes = wishes,
            }
            (self.wake)();
        }
    }
}

/// `stream`, if it says first that it is the game.
fn greeted(stream: &TcpStream, token: &str) -> Option<BufReader<TcpStream>> {
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    let mut from = BufReader::new(stream.try_clone().ok()?);
    let mut first = std::io::Read::take(&mut from, 1024);
    let said = read::<ToHost>(&mut first, &mut Vec::new());
    let ToHost::Hello { token: theirs } = said? else {
        return None;
    };
    stream.set_read_timeout(None).ok()?;
    crate::control::token_matches(Some(&theirs), token).then_some(from)
}

/// The computer's controllers, read for the games shown here: the system
/// gives them to the window in front, which is the host's.
pub struct Pads {
    input: Input,
    driver: GamepadDriver,
    now: Vec<Pad>,
    rumble: [MotorLevels; crate::input::MAX_GAMEPADS],
}

impl std::fmt::Debug for Pads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pads").field("now", &self.now).finish_non_exhaustive()
    }
}

impl Pads {
    /// Those of the feature `gamepad`; none without it.
    #[must_use]
    pub fn open() -> Self {
        #[cfg_attr(not(feature = "gamepad"), allow(unused_mut))]
        let mut pads = Self::none();
        #[cfg(feature = "gamepad")]
        pads.driver
            .install(&mut pads.input, Box::new(ponko_input::gamepad::GilrsBackend::new()));
        pads
    }

    /// Those of `backend`: another library's, or made up ones for a test.
    #[must_use]
    pub fn of(backend: impl crate::input::GamepadBackend) -> Self {
        let mut pads = Self::none();
        pads.driver.install(&mut pads.input, Box::new(backend));
        pads
    }

    fn none() -> Self {
        Self {
            input: Input::new(),
            driver: GamepadDriver::default(),
            now: Vec::new(),
            rumble: [MotorLevels::OFF; crate::input::MAX_GAMEPADS],
        }
    }

    /// Reads them. Call it once in each frame, before [`Shown::pads`].
    pub fn update(&mut self) {
        for (slot, levels) in self.rumble.iter().enumerate() {
            self.input.drive_motors(slot, *levels);
        }
        self.rumble = [MotorLevels::OFF; crate::input::MAX_GAMEPADS];
        self.driver.update(&mut self.input, 0.0);
        self.now.clear();
        for slot in 0..crate::input::MAX_GAMEPADS {
            let Some(pad) = Gamepad::from_slot(slot) else {
                continue;
            };
            let Some(info) = self.input.gamepad_info(pad) else {
                continue;
            };
            let down = |b: GamepadButton| self.input.gamepad_down(pad, b);
            let bits = GamepadButton::ALL.iter().enumerate();
            self.now.push(Pad {
                slot: slot as u8,
                name: info.name.clone(),
                family: info.family,
                ids: info.vendor_id.zip(info.product_id),
                rumbles: info.capabilities.rumble,
                buttons: bits.fold(0, |all, (i, &b)| all | (u32::from(down(b)) << i)),
                axes: GamepadAxis::ALL.map(|axis| self.input.gamepad_axis(pad, axis)),
            });
        }
        self.input.end_frame();
    }
}
