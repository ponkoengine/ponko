//! Named, rebindable input. Configuration allocates; evaluating input does not.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     let mut map = ActionMap::default();
//!     map.move2d("move"); // WASD, arrow keys, left stick and d-pad
//!     map.button("jump", (Key::Space, GamepadButton::South));
//!     ctx.input.set_actions(map);
//! }
//!
//! fn walk(ctx: &mut Ctx) {
//!     let direction = ctx.input.action_axis2("move");
//!     if ctx.input.action_pressed("jump") { /* ... */ }
//! }
//! ```
//!
//! See [Actions](https://ponko.dev/guide/actions.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).

#![deny(missing_docs)]

pub use ponko_input::actions::*;

/// Declares a set of actions once: a `Copy` struct with one [`ActionId`] per
/// field, resolved in one call, and the names as a constant. A mistyped field
/// is a compile error instead of a silent `false`. Put it in the world as a
/// resource: saves leave it out.
/// ```
/// # use ponko::prelude::*;
/// actions! {
///     /// The game's actions.
///     pub struct Act { jump = "jump", steer = "steer" }
/// }
/// Game::new("act", 1, 1).run_headless_with(0, |ctx| {
///     let mut map = ActionMap::default();
///     for name in Act::NAMES {
///         map.set(*name, Action::Button(vec![]));
///     }
///     ctx.input.set_actions(map);
///     let act = Act::resolve(ctx);
///     assert!(!ctx.input.action_down(act.jump));
/// });
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! actions {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident { $($field:ident = $text:literal),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, $crate::reflect::Resource)]
        #[resource(no_reflect, no_snapshot)]
        $vis struct $name {
            $(
                #[doc = concat!("The action `", $text, "`.")]
                $vis $field: $crate::actions::ActionId,
            )+
        }
        impl $name {
            /// The action names, in declaration order.
            $vis const NAMES: &'static [&'static str] = &[$($text),+];
            /// Resolves every action once; each unknown name logs an error
            /// and reads false/zero.
            $vis fn resolve(ctx: &$crate::prelude::Ctx) -> Self {
                Self { $($field: ctx.input.action_id($text)),+ }
            }
        }
    };
}
