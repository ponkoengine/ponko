//! Looking around: what the mouse, a stick, a finger and a controller's
//! gyro turn a view by, and catching the mouse while the game is played.
//!
//! The camera rigs read it with
//! [`FirstPersonCamera::look_input`](https://ponko.dev/guide/3d-camera.html#camera-rigs).

use glam::Vec2;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::since::Reader;
use super::{GamepadAxis, Input, InputDevice, PadState};

/// A stick this close to its middle is at rest (as a part of its way out).
const STICK_DEADZONE: f32 = 0.12;

/// A stick past this counts as held at the edge.
const STICK_EDGE: f32 = 0.95;

/// A finger's drag turns this much more than the mouse moved as far: a
/// thumb has less room.
const TOUCH_GAIN: f32 = 2.0;

/// The name of the action that turns the view, if the game has one.
const LOOK_ACTION: &str = "look";

/// How the player likes to look around, for every camera rig:
/// `ctx.input.look`. The sliders and switches of an options page.
///
/// The speeds are factors: 1 is the rig's own.
///
/// ```
/// use ponko::input::LookSettings;
/// use ponko::prelude::*;
/// # fn options(ctx: &mut Ctx) {
/// ctx.input.look = LookSettings { mouse: 1.4, invert_stick_y: true, ..Default::default() };
/// ctx.storage.write_json("look.json", &ctx.input.look).ok(); // and read_json at the start
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LookSettings {
    /// How fast the mouse turns the view. Default 1.
    pub mouse: f32,
    /// How fast a stick turns it. Default 1.
    pub stick: f32,
    /// How fast a finger dragged over the screen turns it. Default 1.
    pub touch: f32,
    /// How much of the controller's own turning turns it: at 1, the view
    /// turns as far as the controller. Default 0: off.
    pub gyro: f32,
    /// The mouse moved away from the player looks down. Default false.
    pub invert_mouse_y: bool,
    /// The stick pushed forward looks down. Default false.
    pub invert_stick_y: bool,
}

impl Default for LookSettings {
    fn default() -> Self {
        Self {
            mouse: 1.0,
            stick: 1.0,
            touch: 1.0,
            gyro: 0.0,
            invert_mouse_y: false,
            invert_stick_y: false,
        }
    }
}

/// What a player's devices ask of the view since the last frame or tick:
/// right and down positive.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc(hidden)]
pub struct Looked {
    /// Mouse units (and a finger's), for the rig's sensitivity.
    #[doc(hidden)]
    pub mouse: Vec2,
    /// How fast the stick turns, up to 1 long: for the rig's stick speed.
    #[doc(hidden)]
    pub stick: Vec2,
    /// The stick is held at its edge.
    #[doc(hidden)]
    pub edge: bool,
    /// Radians.
    #[doc(hidden)]
    pub gyro: Vec2,
    /// Seconds.
    #[doc(hidden)]
    pub dt: f32,
}

/// Whether the game has ever asked how far the player looked, so an options
/// page knows if there is something to set.
#[derive(Debug, Default)]
pub(crate) struct Asked(AtomicBool);

impl Clone for Asked {
    fn clone(&self) -> Self {
        Self(AtomicBool::new(self.0.load(Relaxed)))
    }
}

/// Whether the mouse is the game's.
#[derive(Debug, Clone, Copy, Default)]
#[doc(hidden)]
pub struct Capture {
    /// What the game asked for, `None` before it did.
    wish: Option<bool>,
    /// Something on the screen is to be used with the mouse: a menu, the
    /// console, the inspector.
    #[doc(hidden)]
    pub menu: bool,
    /// The window doesn't have the focus.
    away: bool,
    /// The browser has given the mouse back; a click catches it again.
    #[doc(hidden)]
    pub refused: bool,
    /// What the window last did.
    #[doc(hidden)]
    pub applied: bool,
}

/// `stick` with its middle at rest, and finer near it than at the edge.
fn curve(stick: Vec2, deadzone: f32) -> Vec2 {
    let len = stick.length();
    if !len.is_finite() || len <= deadzone {
        return Vec2::ZERO;
    }
    let out = ((len.min(1.0) - deadzone) / (1.0 - deadzone)).powi(2);
    stick / len * out
}

fn right_stick(pad: &PadState) -> Vec2 {
    Vec2::new(
        pad.axes[GamepadAxis::RightStickX as usize],
        pad.axes[GamepadAxis::RightStickY as usize],
    )
}

impl Input {
    /// Asks for the mouse while the game is played, for looking around:
    /// the cursor is hidden and held, and
    /// [`mouse_motion`](Self::mouse_motion) goes on. Call it once, in setup.
    ///
    /// It is a wish. While a screen of the UI is open (a menu, an
    /// inventory, not a HUD), and while the window is in the background,
    /// the cursor is free; when the last one closes it is caught again.
    /// [`mouse_captured`](Self::mouse_captured) says which. The developer
    /// console and the inspector free it too. In a browser the first click
    /// on the game catches it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 640, 360).run_headless_with(1, |ctx| {
    ///     ctx.input.capture_mouse(true);
    ///     assert!(ctx.input.mouse_captured());
    /// });
    /// ```
    pub fn capture_mouse(&mut self, capture: bool) {
        self.capture.wish = Some(capture);
    }

    /// Whether the mouse is caught now: the game asked with
    /// [`capture_mouse`](Self::capture_mouse), and no menu has it.
    #[must_use]
    pub fn mouse_captured(&self) -> bool {
        let c = &self.capture;
        c.wish == Some(true) && !c.menu && !c.away && !c.refused
    }

    /// Whether the window should hold the mouse, if the system lets it.
    #[doc(hidden)]
    pub fn wants_capture(&self) -> bool {
        let c = &self.capture;
        c.wish == Some(true) && !c.menu && !c.away
    }

    /// Whether the game asked for the mouse and something else has it now.
    pub(super) fn capture_given_away(&self) -> bool {
        self.capture.wish == Some(true) && !self.mouse_captured()
    }

    /// Whether something on the screen has the mouse now.
    #[doc(hidden)]
    pub fn set_menu_open(&mut self, open: bool) {
        self.capture.menu = open;
    }

    /// Whether the window is in the background.
    #[doc(hidden)]
    pub fn is_away(&self) -> bool {
        self.capture.away
    }

    /// The window got the focus or lost it.
    #[doc(hidden)]
    pub fn set_away(&mut self, away: bool) {
        self.capture.away = away;
        // The system let go of the mouse: it is caught anew.
        self.capture.applied &= !away;
    }

    /// How long a frame and a tick take, in seconds, for what a held stick
    /// turns.
    #[doc(hidden)]
    pub fn set_steps(&mut self, frame: f32, tick: f32) {
        if self.steps != (frame, tick) {
            self.steps = (frame, tick);
            self.movement_actions();
        }
    }

    /// Whether this is a game in which the player looks around.
    #[doc(hidden)]
    pub fn looks_around(&self) -> bool {
        self.look_asked.0.load(Relaxed)
    }

    /// What `player`'s devices, or everybody's, turn the view by now.
    /// Nothing while a menu is open.
    #[doc(hidden)]
    pub fn looked(&self, player: Option<usize>) -> Looked {
        self.look_asked.0.store(true, Relaxed);
        let dt = match self.reader {
            Reader::Frame => self.steps.0,
            // A tick run again has nothing new to look at: see `mouse_motion`.
            Reader::Tick | Reader::Again => self.steps.1,
        };
        let mut l = Looked {
            dt,
            ..Looked::default()
        };
        if self.capture.menu {
            return l;
        }
        let device = player.map(|p| self.player_device(p));
        let set = &self.look;
        let y = |inverted: bool| Vec2::new(1.0, if inverted { -1.0 } else { 1.0 });
        if matches!(device, None | Some(Some(InputDevice::KeyboardMouse))) {
            // A game that never asked for the mouse looks with it all the same.
            if self.capture.wish.is_none() || self.mouse_captured() {
                // Turned as the action says, if the mouse is one of its sources.
                let own = self.actions.mouse_factor(LOOK_ACTION, player).unwrap_or(Vec2::ONE);
                l.mouse += self.mouse_motion() * own * set.mouse * y(set.invert_mouse_y);
            }
        }
        if player.is_none_or(|p| p == 0) {
            l.mouse += self.drag_delta() * set.touch * TOUCH_GAIN * y(set.invert_mouse_y);
        }
        let mine = |slot: usize| match device {
            None => true,
            Some(Some(InputDevice::Gamepad(pad))) => pad.slot() == slot,
            Some(_) => false,
        };
        let pads = || {
            let connected = self.connected.iter().filter(|p| mine(p.slot()));
            connected.map(|p| (p, &self.pads[p.slot()]))
        };
        // The action has its own deadzone.
        let (stick, deadzone) = if matches!(self.actions.get(LOOK_ACTION), Some(crate::actions::Action::Axis2(_))) {
            (self.actions.axis2_without_mouse(LOOK_ACTION, player), 0.0)
        } else {
            let farthest = pads()
                .map(|(_, pad)| right_stick(pad))
                .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
            (farthest.unwrap_or_default(), STICK_DEADZONE)
        };
        l.edge = stick.length() >= STICK_EDGE;
        l.stick = curve(stick, deadzone) * set.stick * y(set.invert_stick_y);
        if set.gyro > 0.0 {
            for (&pad, _) in pads() {
                if let Some(motion) = self.gamepad_motion(pad) {
                    l.gyro += motion.aim_delta(dt) * set.gyro;
                }
            }
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stick_is_at_rest_in_the_middle_and_fine_near_it() {
        assert_eq!(curve(Vec2::new(0.1, 0.0), STICK_DEADZONE), Vec2::ZERO);
        assert_eq!(curve(Vec2::new(0.0, -1.0), STICK_DEADZONE), Vec2::new(0.0, -1.0));
        let half = curve(Vec2::new(0.56, 0.0), STICK_DEADZONE).x;
        assert!((half - 0.25).abs() < 1e-5, "{half}");
        assert_eq!(curve(Vec2::NAN, STICK_DEADZONE), Vec2::ZERO);
    }
}
