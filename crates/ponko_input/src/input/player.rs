//! One player's share of the input on a shared screen: [`PlayerInput`],
//! from [`Input::player`], and the halves of a keyboard two share.
//!
//! See [Local multiplayer](https://ponko.dev/guide/controllers.html#local-multiplayer-slots-and-players) in the guide.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec2;

use super::controller::InputDevice;
use super::{GamepadButton, Glyphs, Input, Key, MAX_PLAYERS, Rumble};
use crate::actions::ActionRef;

/// Half of a keyboard, for two players on one: as
/// [`InputDevice::KeyboardHalf`] in [`Input::assign_player`]. An action
/// works for a player with the keys of their half, so one map does for
/// both: `move2d` has W, A, S, D and the arrows already.
///
/// ```
/// use ponko::input::KeyboardHalf;
/// use ponko::prelude::Key;
/// assert!(KeyboardHalf::Left.has(Key::W) && KeyboardHalf::Right.has(Key::Up));
/// assert!(!KeyboardHalf::Left.has(Key::Enter));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyboardHalf {
    /// W, A, S, D, Q, E, F, the space bar and the left Shift.
    Left,
    /// The arrows, Enter, the right Shift and the right Control.
    Right,
}

impl KeyboardHalf {
    /// Whether `key` is in this half. Keys in neither (P, F1, ...) work for
    /// a player only when bound [for them](crate::actions::ActionMap::for_player).
    ///
    /// ```
    /// use ponko::input::KeyboardHalf;
    /// use ponko::prelude::Key;
    /// assert!(KeyboardHalf::Left.has(Key::Space));
    /// ```
    #[must_use]
    pub fn has(self, key: Key) -> bool {
        match self {
            Self::Left => matches!(
                key,
                Key::W | Key::A | Key::S | Key::D | Key::Q | Key::E | Key::F | Key::Space | Key::LeftShift
            ),
            Self::Right => matches!(
                key,
                Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter | Key::RightShift | Key::RightCtrl
            ),
        }
    }

    /// The other half.
    ///
    /// ```
    /// use ponko::input::KeyboardHalf;
    /// assert_eq!(KeyboardHalf::Left.other(), KeyboardHalf::Right);
    /// ```
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Says once that there is no such player.
pub(crate) fn warn_player(player: usize) {
    static WARNED: AtomicBool = AtomicBool::new(false);
    if !WARNED.swap(true, Ordering::Relaxed) {
        ponko_base::say!(
            Warn,
            "there is no player {player} on this screen: players are 0 to {}, so nothing is down for them",
            MAX_PLAYERS - 1
        );
    }
}

/// The input of one player on a shared screen, from [`Input::player`]: the
/// same actions as [`Input::action_down`] and the others, read on the
/// player's own device only.
#[derive(Debug, Clone, Copy)]
pub struct PlayerInput<'a> {
    input: &'a Input,
    player: usize,
}

/// Players on a shared screen.
impl Input {
    /// What `player` (from 0) does, on the device
    /// [`assign_player`](Self::assign_player) gave them. Bind the actions
    /// once, as for one player: each player has them on their own
    /// controller, keyboard or [half of one](KeyboardHalf). A player with no
    /// device presses nothing; fingers and joysticks are player 0's.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// use ponko::input::{Gamepad, InputDevice};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut map = ActionMap::default();
    ///     map.button("jump", (Key::Space, GamepadButton::South));
    ///     ctx.input.set_actions(map);
    ///     let pad = Gamepad::from_slot(0).unwrap();
    ///     ctx.input.assign_player(0, InputDevice::KeyboardMouse);
    ///     ctx.input.assign_player(1, InputDevice::Gamepad(pad));
    ///     ctx.input.feed(InputEvent::GamepadButton(pad, GamepadButton::South, true));
    ///     assert!(ctx.input.player(1).action_pressed("jump"));
    ///     assert!(!ctx.input.player(0).action_pressed("jump"));
    ///     assert!(ctx.input.action_pressed("jump"), "anybody");
    /// });
    /// ```
    #[must_use]
    pub fn player(&self, player: usize) -> PlayerInput<'_> {
        if player >= MAX_PLAYERS {
            warn_player(player);
        }
        PlayerInput { input: self, player }
    }

    /// Someone joins: Start on a controller, the space bar for the left
    /// half of the keyboard or Enter for the right one, on a device nobody
    /// plays with. They get it, and their number (from 0) comes back; `None`
    /// while nobody does that or `most` play already. The press isn't one of
    /// their actions. For other buttons there are
    /// [`join_pressed`](Self::join_pressed) and
    /// [`assign_player`](Self::assign_player).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// fn joining(ctx: &mut Ctx) {
    ///     if let Some(player) = ctx.input.join(4) {
    ///         println!("player {} is here", player + 1); // spawn their character
    ///     }
    /// }
    /// Game::new("t", 1, 1).system(joining).run_headless_with(1, |ctx| {
    ///     ctx.input.feed(InputEvent::Key(Key::Enter, true));
    /// });
    /// ```
    pub fn join(&mut self, most: usize) -> Option<usize> {
        let half = |(key, half)| {
            let device = InputDevice::KeyboardHalf(half);
            (self.key_pressed(key) && self.player_of(device).is_none()).then_some(device)
        };
        let device = [(Key::Space, KeyboardHalf::Left), (Key::Enter, KeyboardHalf::Right)]
            .into_iter()
            .find_map(half)
            .or_else(|| self.join_pressed(GamepadButton::Start).map(InputDevice::Gamepad))?;
        let player = self.free_player().filter(|&player| player < most)?;
        self.assign_player(player, device).then_some(player)
    }

    /// Whether anyone was given a device: a shared screen.
    #[doc(hidden)]
    pub fn any_players(&self) -> bool {
        self.controllers.players.iter().any(Option::is_some)
    }

    /// [`rumble`](Self::rumble) on the controller `player` holds; nothing
    /// for a player without one.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.input.rumble_player(1, ponko::input::Rumble::new(0.8, 0.3));
    /// # }
    /// ```
    pub fn rumble_player(&mut self, player: usize, rumble: Rumble) {
        if let Some(InputDevice::Gamepad(pad)) = self.player_device(player) {
            self.rumble(pad, rumble);
        }
    }
}

impl PlayerInput<'_> {
    /// [`Input::action_down`] for this player.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> bool {
    /// ctx.input.player(1).action_down("run")
    /// # }
    /// ```
    #[must_use]
    pub fn action_down(&self, action: impl ActionRef) -> bool {
        self.input.actions.down(action, Some(self.player), self.input.reader)
    }

    /// [`Input::action_pressed`] for this player.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> bool {
    /// ctx.input.player(1).action_pressed("jump")
    /// # }
    /// ```
    #[must_use]
    pub fn action_pressed(&self, action: impl ActionRef) -> bool {
        self.input.actions.pressed(action, Some(self.player), self.input.reader)
    }

    /// [`Input::action_released`] for this player. Unplugging their
    /// controller lets go of what was held on it.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> bool {
    /// ctx.input.player(1).action_released("aim")
    /// # }
    /// ```
    #[must_use]
    pub fn action_released(&self, action: impl ActionRef) -> bool {
        self.input
            .actions
            .released(action, Some(self.player), self.input.reader)
    }

    /// [`Input::action_axis`] for this player.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> f32 {
    /// ctx.input.player(1).action_axis("steer")
    /// # }
    /// ```
    #[must_use]
    pub fn action_axis(&self, action: impl ActionRef) -> f32 {
        self.input.actions.axis_value(action, Some(self.player))
    }

    /// [`Input::action_axis2`] for this player (y is down).
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> Vec2 {
    /// ctx.input.player(1).action_axis2("move")
    /// # }
    /// ```
    #[must_use]
    pub fn action_axis2(&self, action: impl ActionRef) -> Vec2 {
        self.input.actions.axis2_value(action, Some(self.player))
    }

    /// The buttons or keys that do `action` for this player, for prompts:
    /// those of their own controller or their half of the keyboard. Before
    /// they have a device, those of the device used last.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) {
    /// let hint = ctx.input.player(1).action_glyphs("jump").to_string();
    /// # let _ = hint; }
    /// ```
    #[must_use]
    pub fn action_glyphs(&self, action: impl ActionRef) -> Glyphs {
        let device = self.device().unwrap_or(self.input.last_device());
        self.input.glyphs_on(action, device, Some(self.player))
    }

    /// The device they hold ([`Input::player_device`]).
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> bool {
    /// ctx.input.player(1).device().is_some()
    /// # }
    /// ```
    #[must_use]
    pub fn device(&self) -> Option<InputDevice> {
        self.input.player_device(self.player)
    }

    /// Whether their device is there ([`Input::player_connected`]): `false`
    /// while a controller is unplugged and for someone who hasn't joined.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &Ctx) -> bool {
    /// ctx.input.player(1).connected()
    /// # }
    /// ```
    #[must_use]
    pub fn connected(&self) -> bool {
        self.input.player_connected(self.player)
    }
}
