//! A game in a process of its own whose pictures another program shows.
//! Skipped where there is no GPU.
#![cfg(feature = "embed")]

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use ponko::actions::InputEvent;
use ponko::embed::wgpu;
use ponko::input::{DeviceKey, FakeGamepads, GamepadCapabilities, GamepadInfo, Rumble};
use ponko::prelude::*;
use ponko::shown::{BY, Pads, Screen, Shown};
use ponko::window::SafeInsets;

#[path = "common/picture.rs"]
mod picture;
use picture::{Picture, gpu, read};

/// What the picture says: a color for the last thing that happened.
fn react(ctx: &mut Ctx) {
    let input = &ctx.input;
    let mut color = Color::BLUE;
    if input.key_down(Key::Space) {
        color = Color::RED;
    }
    if input.mouse_down(MouseButton::Left) && input.mouse_pos() == vec2(30.0, 20.0) {
        color = Color::WHITE;
    }
    if input
        .gamepads()
        .first()
        .is_some_and(|&pad| input.gamepad_down(pad, GamepadButton::South))
    {
        color = Color::GREEN;
        let pad = input.gamepads()[0];
        ctx.input.rumble(pad, Rumble::new(0.5, 0.25).seconds(5.0));
    }
    if ctx.input.key_pressed(Key::C) {
        ctx.input.capture_mouse(true);
    }
    if ctx.input.key_pressed(Key::T) {
        ctx.input.set_ime_allowed(true);
        ctx.window.set_title("typing").unwrap();
    }
    if ctx.input.key_pressed(Key::Q) {
        ctx.quit();
    }
    assert!(!ctx.input.key_pressed(Key::P), "asked to crash");
    if ctx.window.safe_insets().top == 10.0 {
        color = Color::BLACK;
    }
    ctx.gfx.clear(color);
}

/// The process of the game; ends with the test, whatever happens.
struct Played(Child);

impl Drop for Played {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Host {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shown: Shown,
    game: Played,
}

/// Starts this program again to run the test `name`, which is the game then.
fn play(name: &str, copies: bool) -> Option<Host> {
    play_with(name, copies, || {})
}

/// [`play`] for a host that does `wake` for each thing the game says.
fn play_with(name: &str, copies: bool, wake: impl Fn() + Send + Sync + 'static) -> Option<Host> {
    let (device, queue, gpu) = gpu()?;
    let shown = Shown::listen(&gpu, wake).unwrap();
    shown.set_screen(Screen::new(120, 80, 2.0));
    shown.set_focus(true);
    let game = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(BY, shown.address())
        .env("PONKO_SHOWN_COPY", if copies { "1" } else { "0" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Some(Host {
        device,
        queue,
        shown,
        game: Played(game),
    })
}

impl Host {
    /// Shows frames until a picture is as it should be.
    fn until(&self, what: &str, mut right: impl FnMut(&Picture) -> bool) -> Picture {
        let since = Instant::now();
        let mut last = None;
        while since.elapsed() < Duration::from_secs(20) {
            self.shown.next();
            std::thread::sleep(Duration::from_millis(5));
            let Some(texture) = self.shown.picture() else {
                continue;
            };
            let picture = read(&texture, &self.device, &self.queue);
            if right(&picture) {
                return picture;
            }
            last = Some(picture.middle());
        }
        panic!("{what}: {last:?}, {:?}", self.shown);
    }

    fn color(&self, what: &str, is: [u8; 3]) -> Picture {
        self.until(what, |picture| picture.middle()[..3] == is)
    }

    fn key(&self, key: Key, down: bool) {
        self.shown.input_event(&InputEvent::Key(key, down));
    }
}

const BLUE: [u8; 3] = [0, 0, 255];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

fn is_the_game() -> bool {
    let is = std::env::var_os(BY).is_some();
    if is {
        Game::new("Shown", 50, 50).add(Phase::Frame, react).run();
    }
    is
}

fn plays(name: &str, copies: bool) {
    if is_the_game() {
        return;
    }
    let Some(host) = play(name, copies) else {
        return;
    };
    let first = host.color("the first picture", BLUE);
    assert_eq!(first.size, uvec2(120, 80), "the screen it was given");

    host.key(Key::Space, true);
    host.color("a key", RED);
    assert!(host.shown.timing().delay_ms > 0.0);
    host.shown.set_focus(false);
    host.color("without the focus it lets go of its keys", BLUE);
    host.shown.set_focus(true);
    host.shown.input_event(&InputEvent::MouseMove(vec2(30.0, 20.0)));
    host.shown.input_event(&InputEvent::Mouse(MouseButton::Left, true));
    host.color("a click, in points", WHITE);
    host.shown.input_event(&InputEvent::Mouse(MouseButton::Left, false));

    host.shown.set_screen(Screen {
        insets: SafeInsets::new(10.0, 0.0, 0.0, 0.0),
        ..Screen::new(200, 300, 1.0)
    });
    let large = host.color("another screen, with a notch", BLACK);
    assert_eq!(large.size, uvec2(200, 300));
    host.shown.set_screen(Screen::new(64, 64, 1.0));
    host.color("and without", BLUE);

    host.key(Key::P, true);
    let since = Instant::now();
    while !host.shown.ended() {
        assert!(since.elapsed() < Duration::from_secs(20), "it goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
    let last = read(&host.shown.picture().unwrap(), &host.device, &host.queue);
    assert_eq!(last.middle()[..3], BLUE, "a crash leaves the last picture");
}

#[test]
fn another_program_shows_a_game_and_plays_it() {
    plays("another_program_shows_a_game_and_plays_it", false);
}

#[test]
fn it_does_so_through_the_computers_memory_too() {
    plays("it_does_so_through_the_computers_memory_too", true);
}

#[test]
fn a_host_that_hears_late_of_a_new_size_shows_the_game_all_the_same() {
    if is_the_game() {
        return;
    }
    let name = "a_host_that_hears_late_of_a_new_size_shows_the_game_all_the_same";
    let slow = || std::thread::sleep(Duration::from_millis(40));
    let Some(host) = play_with(name, false, slow) else {
        return;
    };
    host.color("the first picture", BLUE);
    // The pictures of most of these sizes are gone before the host looks.
    for size in 0..60 {
        host.shown.set_screen(Screen::new(100 + size, 80, 1.0));
        for _ in 0..4 {
            host.shown.next();
            assert_eq!(host.shown.problem(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let last = host.until("the last size", |picture| picture.size == uvec2(159, 80));
    assert_eq!((&last.middle()[..3], host.shown.problem()), (&BLUE[..], None));
}

#[test]
fn the_game_says_what_it_wants_of_the_window_it_hasnt_got() {
    if is_the_game() {
        return;
    }
    let Some(mut host) = play("the_game_says_what_it_wants_of_the_window_it_hasnt_got", false) else {
        return;
    };
    host.color("the first picture", BLUE);
    let wishes = host.shown.wishes();
    assert_eq!((wishes.captured, wishes.text), (false, None));
    assert_eq!(wishes.title, "Shown");
    host.key(Key::C, true);
    host.key(Key::T, true);
    host.until("the mouse and the title", |_| {
        let wishes = host.shown.wishes();
        wishes.captured && wishes.text.is_some() && wishes.title == "typing"
    });
    host.shown.set_focus(false);
    host.until("the mouse is free without the focus", |_| !host.shown.wishes().captured);

    let fake = FakeGamepads::new();
    let mut pads = Pads::of(fake.clone());
    let device = fake.connect(GamepadInfo::new("Pad").capabilities(GamepadCapabilities {
        rumble: true,
        ..Default::default()
    }));
    fake.press(device, GamepadButton::South);
    pads.update();
    host.shown.pads(&mut pads, false);
    host.color("a controller is still without the focus", BLUE);
    host.shown.set_focus(true);
    host.shown.pads(&mut pads, true);
    host.color("and plays with it", GREEN);
    host.until("it rumbles", |_| rumbles(&host.shown, &mut pads, &fake, device));

    // Hidden, it goes on: without a picture it still hears that it shall end.
    std::thread::sleep(Duration::from_millis(300));
    host.key(Key::Q, true);
    let since = Instant::now();
    let status = loop {
        if let Some(status) = host.game.0.try_wait().unwrap() {
            break status;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "it doesn't end");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(status.success(), "{status}");
}

fn rumbles(shown: &Shown, pads: &mut Pads, fake: &FakeGamepads, device: DeviceKey) -> bool {
    shown.pads(pads, true);
    pads.update();
    let levels = fake.rumble(device);
    levels.strong == 0.5 && levels.weak == 0.25
}
