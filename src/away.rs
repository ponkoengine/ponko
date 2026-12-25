//! Pausing by itself when the player is away: the window lost the focus, the
//! controller they played with is gone, an overlay is open, the phone rang.

use std::rc::Rc;

use crate::ctx::Ctx;
use crate::game::Game;
use crate::input::{Gamepad, InputDevice, MAX_PLAYERS};
use crate::net::NetStatus;
use crate::state::States;
use crate::window::WindowEvent;

/// Why the player is away: an event, sent when the game
/// [paused by itself](Game::pause_when_away) because of it.
///
/// ```
/// use ponko::prelude::*;
///
/// fn log(ctx: &mut Ctx) {
///     for away in ctx.events.read::<PlayerAway>() {
///         println!("paused: {away:?}");
///     }
/// }
/// # Game::new("t", 1, 1).system(log).run_headless(1);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PlayerAway {
    /// Another window has the focus.
    Focus,
    /// This controller, the one they played with, was unplugged or its
    /// battery is empty.
    Controller(Gamepad),
    /// The Steam overlay is open.
    Overlay,
    /// The app is in the background (a phone call, another app), or the
    /// browser's tab is hidden.
    Suspended,
}

/// How [`Game::pause_when_away`] pauses.
///
/// ```
/// use ponko::prelude::*;
/// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
/// # enum Screen { Title, Playing, Paused }
/// // With the game's own pause screen, and only while it is played.
/// let game = Game::new("Crab Quest", 1280, 720)
///     .state(Screen::Title)
///     .pause_when_away(PauseWhenAway::default().state(Screen::Playing, Screen::Paused));
/// # game.run_headless(1);
/// ```
#[derive(Clone)]
pub struct PauseWhenAway {
    how: Rc<dyn How>,
    ignores_focus: bool,
    holds_music: bool,
    goes_on: bool,
    online: bool,
}

impl Default for PauseWhenAway {
    /// Pauses the simulation ([`Time::pause`](crate::time::Time::pause)).
    fn default() -> Self {
        Self {
            how: Rc::new(TheClock),
            ignores_focus: false,
            holds_music: false,
            goes_on: false,
            online: false,
        }
    }
}

impl std::fmt::Debug for PauseWhenAway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PauseWhenAway")
            .field("ignores_focus", &self.ignores_focus)
            .field("holds_music", &self.holds_music)
            .field("goes_on", &self.goes_on)
            .field("online", &self.online)
            .finish_non_exhaustive()
    }
}

impl PauseWhenAway {
    /// Pauses by pushing `paused`, the game's own pause screen, over
    /// `playing` ([`Ctx::push_state`]). In any other state, a menu or the
    /// pause screen itself, nothing happens.
    #[must_use]
    pub fn state<S: States>(mut self, playing: S, paused: S) -> Self {
        self.how = Rc::new(ByState { playing, paused });
        self
    }

    /// Goes on playing without the focus: for a game one watches beside
    /// other work. The other reasons still pause it.
    #[must_use]
    pub fn ignore_focus(mut self) -> Self {
        self.ignores_focus = true;
        self
    }

    /// Holds the music too, until the game goes on. Otherwise it plays
    /// under the pause; the other sounds wait as in any pause.
    #[must_use]
    pub fn hold_music(mut self) -> Self {
        self.holds_music = true;
        self
    }

    /// Goes on by itself when the player is back. Without this the player
    /// does it, when their hands are on the controls again.
    #[must_use]
    pub fn go_on_by_itself(mut self) -> Self {
        self.goes_on = true;
        self
    }

    /// Pauses in a network session too. Without this it doesn't: the other
    /// players go on.
    #[must_use]
    pub fn also_online(mut self) -> Self {
        self.online = true;
        self
    }
}

/// What pausing is.
trait How {
    /// Whether the game is played, not paused and not in a menu.
    fn plays(&self, ctx: &Ctx) -> bool;
    fn pause(&self, ctx: &mut Ctx);
    /// Undoes `pause`.
    fn go_on(&self, ctx: &mut Ctx);
    /// Whether the player has no other way to go on.
    fn needs_a_key(&self) -> bool;
}

struct TheClock;

impl How for TheClock {
    fn plays(&self, ctx: &Ctx) -> bool {
        !ctx.time.is_paused()
    }
    fn pause(&self, ctx: &mut Ctx) {
        ctx.time.pause();
    }
    fn go_on(&self, ctx: &mut Ctx) {
        ctx.time.resume();
    }
    fn needs_a_key(&self) -> bool {
        true
    }
}

struct ByState<S> {
    playing: S,
    paused: S,
}

impl<S: States> How for ByState<S> {
    fn plays(&self, ctx: &Ctx) -> bool {
        *ctx.state::<S>() == self.playing
    }
    fn pause(&self, ctx: &mut Ctx) {
        ctx.push_state(self.paused.clone());
    }
    fn go_on(&self, ctx: &mut Ctx) {
        if *ctx.state::<S>() == self.paused {
            ctx.pop_state::<S>();
        }
    }
    fn needs_a_key(&self) -> bool {
        false
    }
}

/// Where it stands: on [`Ctx`].
#[derive(Default)]
pub(crate) struct Away {
    settings: Option<PauseWhenAway>,
    because: Option<PlayerAway>,
    /// The pause has taken hold: a change of state waits for the next tick.
    took_hold: bool,
    /// What was played with, as of the last frame.
    pads: Vec<Gamepad>,
}

/// # Pausing while the player is away
impl Ctx {
    /// Why the game paused by itself ([`Game::pause_when_away`]), until it
    /// goes on: for a line on the pause screen.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// fn why_paused(ctx: &mut Ctx) {
    ///     if let Some(PlayerAway::Controller(_)) = ctx.paused_because() {
    ///         ctx.gfx.draw_text("Controller disconnected", vec2(40.0, 40.0), 24.0, Color::WHITE);
    ///     }
    /// }
    /// # Game::new("t", 1, 1).system(why_paused).run_headless(1);
    /// ```
    #[must_use]
    pub fn paused_because(&self) -> Option<PlayerAway> {
        self.away.because
    }

    /// The player is away: pauses as [`Game::pause_when_away`] says and
    /// sends [`PlayerAway`], or does nothing if the game isn't being played
    /// or has no such setting. The engine calls it; so can a test, and a
    /// game that knows of another reason.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("t", 1, 1)
    ///     .pause_when_away(PauseWhenAway::default())
    ///     .run_headless_with(0, |ctx| {
    ///         ctx.player_left(PlayerAway::Focus);
    ///         assert!(ctx.time.is_paused());
    ///         assert_eq!(ctx.paused_because(), Some(PlayerAway::Focus));
    ///     });
    /// ```
    pub fn player_left(&mut self, why: PlayerAway) {
        let Some(settings) = self.away.settings.clone() else {
            return;
        };
        if self.away.because.is_some() || !settings.how.plays(self) {
            return;
        }
        settings.how.pause(self);
        if settings.holds_music {
            self.audio.hold_music(true);
        }
        self.away.because = Some(why);
        self.away.took_hold = false;
        self.events.send(why);
    }
}

impl Game {
    /// Pauses the game by itself when the player is away, on every platform:
    /// the window loses the focus, the controller they play with is
    /// unplugged or empty, the Steam overlay opens
    /// ([`Steam`](https://ponko.dev/guide/steam.html), while the game calls
    /// its `update()`), or the phone rings. A second controller on the shelf
    /// doesn't matter, and a game that is paused already stays as it is.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let game = Game::new("Crab Quest", 1280, 720).pause_when_away(PauseWhenAway::default());
    /// # game.run_headless(1);
    /// ```
    ///
    /// This holds the simulation until the player is back and presses
    /// something. A game with a pause screen of its own names it:
    /// [`PauseWhenAway::state`]. [`PlayerAway`] and
    /// [`Ctx::paused_because`] say why.
    ///
    /// It does nothing in headless and [scenario](crate::scenario) runs, in
    /// benchmarks, while the control endpoint is open, and in a network
    /// session. While you work on the game beside your editor,
    /// `PONKO_KEEP_RUNNING=1` turns it off.
    pub fn pause_when_away(self, settings: PauseWhenAway) -> Self {
        let off = std::env::var_os("PONKO_KEEP_RUNNING").is_some_and(|v| !v.is_empty() && v != "0");
        let mut game = self.setup(move |ctx: &mut Ctx| ctx.away.settings = Some(settings));
        game.add_last(crate::game::Phase::Late, move |ctx| watch(ctx, off));
        game
    }
}

impl Ctx {
    /// Whether there is no session with other players.
    pub(crate) fn plays_alone(&self) -> bool {
        matches!(self.net.status(), NetStatus::Offline | NetStatus::Failed(_))
    }
}

/// At the end of a frame: whether the player left, or is back. After the
/// game's systems, so a key the game itself goes on with isn't taken twice.
fn watch(ctx: &mut Ctx, off: bool) {
    let left = who_left(ctx);
    let Some(settings) = ctx.away.settings.clone() else {
        return;
    };
    if ctx.away.because.is_some() {
        go_on(ctx, &settings);
    }
    let quiet = off
        || ctx.headless
        || ctx.control_addr.is_some()
        || ctx.perf.profiler.benchmarking()
        || ctx.world.get_resource::<crate::scenario::ScenarioReport>().is_some();
    if quiet || (!ctx.plays_alone() && !settings.online) {
        return;
    }
    if let Some(why) = left.filter(|why| *why != PlayerAway::Focus || !settings.ignores_focus) {
        ctx.player_left(why);
    }
}

/// Whether something took the player away in this frame.
fn who_left(ctx: &mut Ctx) -> Option<PlayerAway> {
    let mut why = None;
    for event in ctx.events.read::<WindowEvent>() {
        match event {
            WindowEvent::Suspended => why = Some(PlayerAway::Suspended),
            WindowEvent::Focused(false) => why = why.or(Some(PlayerAway::Focus)),
            _ => {}
        }
    }
    #[cfg(feature = "steam")]
    if crate::steam::overlay_covers_the_game() {
        why = Some(PlayerAway::Overlay);
    }
    let connected = ctx.input.gamepads();
    let gone = ctx.away.pads.iter().find(|pad| !connected.contains(pad));
    why = why.or(gone.map(|&pad| PlayerAway::Controller(pad)));
    ctx.away.pads.clear();
    let players = (0..MAX_PLAYERS).filter_map(|p| ctx.input.player(p).device());
    let used = players.chain([ctx.input.last_device()]);
    for device in used {
        if let InputDevice::Gamepad(pad) = device
            && connected.contains(&pad)
        {
            ctx.away.pads.push(pad);
        }
    }
    why
}

/// While it is paused by itself: whether that is over.
fn go_on(ctx: &mut Ctx, settings: &PauseWhenAway) {
    let plays = settings.how.plays(ctx);
    ctx.away.took_hold |= !plays;
    if plays && ctx.away.took_hold {
        // The player went on.
        ctx.away.because = None;
        if settings.holds_music {
            ctx.audio.hold_music(false);
        }
        return;
    }
    let back = !ctx.window.suspended()
        && !ctx.input.is_away()
        && match ctx.away.because {
            Some(PlayerAway::Controller(pad)) => ctx.input.gamepads().contains(&pad),
            #[cfg(feature = "steam")]
            Some(PlayerAway::Overlay) => !crate::steam::overlay_covers_the_game(),
            _ => true,
        };
    let pressed = settings.how.needs_a_key() && ctx.input.pressed_this_frame().next().is_some();
    if !plays && ((settings.goes_on && back) || (pressed && !ctx.input.is_away())) {
        settings.how.go_on(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::InputEvent;
    use crate::input::Key;

    fn game(settings: PauseWhenAway) -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::new(800.0, 600.0));
        ctx.away.settings = Some(settings);
        ctx
    }

    /// One frame with `events`; whether the game is paused after it.
    fn frame(ctx: &mut Ctx, events: impl FnOnce(&mut Ctx)) -> bool {
        events(ctx);
        watch(ctx, false);
        ctx.input.end_frame();
        ctx.time.is_paused()
    }

    fn focus(ctx: &mut Ctx, on: bool) {
        ctx.input.set_away(!on);
        ctx.events.send(WindowEvent::Focused(on));
    }

    #[test]
    fn it_waits_for_a_key_after_the_window_has_the_focus_again() {
        let mut ctx = game(PauseWhenAway::default());
        assert!(!frame(&mut ctx, |_| {}));
        assert!(frame(&mut ctx, |ctx| focus(ctx, false)));
        assert!(frame(&mut ctx, |ctx| focus(ctx, true)), "coming back isn't enough");
        assert!(!frame(&mut ctx, |ctx| ctx.input.feed(InputEvent::Key(Key::A, true))));
        frame(&mut ctx, |_| {});
        assert_eq!(ctx.paused_because(), None);
        assert!(frame(&mut ctx, |ctx| focus(ctx, false)), "and again");
    }

    #[test]
    fn it_can_go_on_by_itself_and_ignore_the_focus() {
        let mut ctx = game(PauseWhenAway::default().go_on_by_itself());
        assert!(frame(&mut ctx, |ctx| focus(ctx, false)));
        assert!(frame(&mut ctx, |_| {}));
        assert!(!frame(&mut ctx, |ctx| focus(ctx, true)));
        let mut ctx = game(PauseWhenAway::default().ignore_focus());
        assert!(!frame(&mut ctx, |ctx| focus(ctx, false)));
        assert!(frame(&mut ctx, |ctx| ctx.events.send(WindowEvent::Suspended)));
    }

    #[test]
    fn only_the_controller_they_play_with_counts() {
        let mut ctx = game(PauseWhenAway::default());
        let (played, shelf) = (Gamepad::from_slot(0).unwrap(), Gamepad::from_slot(1).unwrap());
        for pad in [played, shelf] {
            ctx.input.feed(InputEvent::GamepadConnected(pad));
        }
        let press = InputEvent::GamepadButton(played, crate::input::GamepadButton::South, true);
        frame(&mut ctx, |ctx| ctx.input.feed(press));
        assert!(!frame(&mut ctx, |ctx| ctx
            .input
            .feed(InputEvent::GamepadDisconnected(shelf))));
        assert!(frame(&mut ctx, |ctx| ctx
            .input
            .feed(InputEvent::GamepadDisconnected(played))));
        assert_eq!(ctx.paused_because(), Some(PlayerAway::Controller(played)));
    }
}
