//! What the editor's Play asks of the game it starts, in environment
//! variables: which level to begin in, the levels that aren't saved yet,
//! where the windows of several players go, keys that work while the game has
//! the keyboard, and that it ends when the editor is gone. Only builds that open the control endpoint for
//! `PONKO_CONTROL` listen to them, so a shipped game never does.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::control::ENV_CONTROL_HONORED;
#[cfg(feature = "window")]
use crate::ctx::Ctx;
#[cfg(feature = "window")]
use crate::input::{Key, MouseButton};
use crate::window::{Monitor, WindowMode, WindowSettings};

/// The level that [`load_scene`](crate::ctx::Ctx::load_scene) loads while the
/// game starts, instead of the one it names.
pub(crate) const LEVEL: &str = "PONKO_LEVEL";
/// A folder that is looked through before `assets/`.
pub(crate) const EDITS: &str = "PONKO_EDITS";
/// `2/3`: the second of three windows side by side.
const PLACE: &str = "PONKO_WINDOW_PLACE";
/// `1`: F8 ends the game, F7 pauses it, F10 goes one tick on, and a click
/// with Alt picks something for the editor to show.
const KEYS: &str = "PONKO_PLAY_KEYS";
/// `1`: the game ends once its standard input does. Whoever started it holds
/// the other end, and the system closes that when they are gone, killed too.
const ENDS_WITH_INPUT: &str = "PONKO_END_WITH_STDIN";

/// How long a game may take to end once nobody is there any more. One that
/// hangs would go on for good, where nobody sees it.
const PATIENCE: Duration = Duration::from_secs(3);

static ALONE: AtomicBool = AtomicBool::new(false);

/// Whether whoever started the game is gone, and asked that it goes too.
pub(crate) fn alone() -> bool {
    ALONE.load(Ordering::Relaxed)
}

/// Watches for the end of standard input, if that was asked for.
pub(crate) fn end_with_input() {
    static ONCE: Once = Once::new();
    if asked(ENDS_WITH_INPUT).is_none() {
        return;
    }
    ONCE.call_once(|| {
        let watch = || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            ALONE.store(true, Ordering::Relaxed);
            std::thread::sleep(PATIENCE);
            std::process::exit(0);
        };
        let started = std::thread::Builder::new().name("ponko-played".into()).spawn(watch);
        if let Err(e) = started {
            ponko_base::say!(Warn, "the game won't end with its standard input: {e}");
        }
    });
}

/// Whether the editor says where this game's window goes.
pub(crate) fn places_window() -> bool {
    asked(PLACE).is_some()
}

pub(crate) fn asked(name: &str) -> Option<String> {
    let value = if ENV_CONTROL_HONORED {
        std::env::var(name).ok()
    } else {
        None
    };
    value.filter(|value| !value.is_empty())
}

/// The level to load for `path`, where `starting` says that the game still
/// starts: no level was loaded, or no tick is over. A game with a level
/// behind its title loads that, and in the same tick the one to play.
pub(crate) fn level(starting: bool, path: &str) -> std::borrow::Cow<'_, str> {
    let other = if starting { asked(LEVEL) } else { None };
    other.map_or(path.into(), Into::into)
}

/// `settings` for a window among those of several players.
pub(crate) fn window(settings: WindowSettings, monitors: &[Monitor]) -> WindowSettings {
    let place = asked(PLACE).and_then(|text| {
        let (n, of) = text.split_once('/')?;
        Some((n.parse().ok()?, of.parse().ok()?))
    });
    let monitor = monitors.iter().find(|m| m.primary).or(monitors.first());
    match (place, monitor) {
        (Some((n, of)), Some(monitor)) => side_by_side(settings, monitor, n, of),
        _ => settings,
    }
}

/// The room a title bar and a dock or a task bar take, in points.
const BARS: f32 = 90.0;

fn side_by_side(settings: WindowSettings, monitor: &Monitor, n: u32, of: u32) -> WindowSettings {
    let columns = if of > 1 { 2 } else { 1 };
    let rows = of.div_ceil(columns).max(1);
    let n = n.clamp(1, of.max(1)) - 1;
    let scale = monitor.scale_factor.max(0.1);
    let screen = monitor.size.as_vec2() / scale;
    let cell = glam::vec2(screen.x / columns as f32, (screen.y - BARS) / rows as f32 - BARS / 3.0);
    // As large as it fits, in the shape the game asked for.
    let fits = (cell / settings.size).min_element().min(1.0);
    let size = (settings.size * fits).floor();
    let corner = glam::vec2(
        (n % columns) as f32 * cell.x,
        (n / columns) as f32 * (cell.y + BARS / 3.0) + BARS / 3.0,
    );
    let at = corner + glam::vec2((cell.x - size.x) / 2.0, 0.0);
    WindowSettings {
        mode: WindowMode::Windowed,
        maximized: false,
        size,
        min_size: None,
        physical_position: Some(monitor.position + (at * scale).as_ivec2()),
        ..settings
    }
}

/// Does what a key or a click asks for that is the editor's. Whether it was one.
#[cfg(feature = "window")]
pub(crate) fn key(ctx: &mut Ctx, event: &winit::event::WindowEvent) -> bool {
    use winit::event::WindowEvent;
    use winit::keyboard::PhysicalKey;
    match event {
        WindowEvent::MouseInput { state, button, .. } => {
            MouseButton::from_winit(*button).is_some_and(|button| clicked(ctx, button, state.is_pressed()))
        }
        WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
            let PhysicalKey::Code(code) = event.physical_key else {
                return false;
            };
            Key::from_winit(code).is_some_and(|key| pressed(ctx, key, event.repeat))
        }
        _ => false,
    }
}

/// Picks what is under the mouse, if this click is for that.
#[cfg(feature = "window")]
pub(crate) fn clicked(ctx: &mut Ctx, button: MouseButton, down: bool) -> bool {
    if button != MouseButton::Left || !down {
        return false;
    }
    let alt = ctx.input.key_down(Key::LeftAlt) || ctx.input.key_down(Key::RightAlt);
    let picks = ctx.live.picking || (alt && asked(KEYS).is_some());
    if picks {
        crate::control::live::Live::pick(ctx, ctx.input.mouse_pos());
    }
    picks
}

/// Ends the game, pauses it or lets it go one tick on, if `key` is for that.
#[cfg(feature = "window")]
pub(crate) fn pressed(ctx: &mut Ctx, key: Key, again: bool) -> bool {
    // With Shift they are the game's: F8 opens its console.
    let shift = ctx.input.key_down(Key::LeftShift) || ctx.input.key_down(Key::RightShift);
    if shift || !matches!(key, Key::F7 | Key::F8 | Key::F10) || asked(KEYS).is_none() {
        return false;
    }
    match key {
        Key::F8 => ctx.quit(),
        Key::F10 => {
            ctx.time.pause();
            ctx.time.step_by(1);
        }
        _ if again => {}
        _ if ctx.time.is_paused() => ctx.time.resume(),
        _ => ctx.time.pause(),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_of_several_players_dont_cover_each_other() {
        let monitor = Monitor {
            size: glam::uvec2(3000, 2000),
            scale_factor: 2.0,
            ..Monitor::default()
        };
        let settings = WindowSettings {
            size: glam::vec2(1280.0, 720.0),
            ..WindowSettings::default()
        };
        for of in 1..=4 {
            let places: Vec<_> = (1..=of)
                .map(|n| {
                    let window = side_by_side(settings.clone(), &monitor, n, of);
                    let from = window.physical_position.unwrap().as_vec2() / 2.0;
                    (from, from + window.size)
                })
                .collect();
            for (i, a) in places.iter().enumerate() {
                assert!(
                    a.0.min_element() >= 0.0 && a.1.x <= 1500.0 && a.1.y <= 1000.0,
                    "{a:?} of {of}"
                );
                for b in &places[..i] {
                    let apart = a.0.x >= b.1.x || b.0.x >= a.1.x || a.0.y >= b.1.y || b.0.y >= a.1.y;
                    assert!(apart, "{a:?} and {b:?} of {of}");
                }
            }
        }
    }
}
