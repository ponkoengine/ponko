//! What a player calls their keys and buttons.

use crate::actions::PressedInput;
use crate::locale::Strings;
pub(crate) use ponko_ui::binding_names::*;

/// # Names of keys and buttons
impl crate::ctx::Ctx {
    /// What a player calls a key, a button or a stick: the letter their
    /// keyboard has on it, the button's name on their controller, in their
    /// language. It is what a [key-binding field](crate::ui::Ui::key_binding)
    /// shows, for text of your own ("Press Z to jump").
    ///
    /// A [string table](crate::locale::Strings) translates the names with
    /// `input.` and the [name of its glyph](crate::input::Glyph::name):
    /// `input.key.space`, `input.mouse.left`,
    /// `input.pad.playstation.south`.
    /// ```
    /// use ponko::input::KeyLabels;
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.binding_label(Key::W), "W");
    ///     // On a French keyboard.
    ///     ctx.input.set_key_labels(KeyLabels::from_layout(|k| (k == Key::W).then_some('z')));
    ///     assert_eq!(ctx.binding_label(Key::W), "Z");
    ///     assert_eq!(ctx.binding_label(MouseButton::Right), "Right Mouse");
    /// });
    /// ```
    #[must_use]
    pub fn binding_label(&self, input: impl Into<PressedInput>) -> String {
        let strings = self.world.get_resource::<Strings>();
        let input = input.into();
        match self.ui_state.names.follow(&self.input, strings) {
            Some(names) => names.input(&input),
            None => self.ui_state.names.input(&input),
        }
    }

    /// [`binding_label`](Self::binding_label), but a stick as a whole and not
    /// one axis of it.
    pub(crate) fn stick_label(&self, input: PressedInput) -> String {
        let strings = self.world.get_resource::<Strings>();
        let now = self.ui_state.names.follow(&self.input, strings);
        let stick = now.as_ref().unwrap_or(&self.ui_state.names).stick(&input);
        stick.unwrap_or_else(|| self.binding_label(input))
    }
}
