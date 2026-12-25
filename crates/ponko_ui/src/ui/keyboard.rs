//! What the UI knows of the on-screen keyboard: when it opens and for which
//! field. The keyboard itself is the engine's.
#![deny(missing_docs)]

use glam::vec2;

use super::{Ui, UiId, UiInput, UiWidget};

/// When the engine's on-screen keyboard opens ([`Ui::set_onscreen_keyboard`]).
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OnscreenKeyboard {
    /// When the player has no other keys: they confirm a text or number
    /// field with a controller, or tap one in a browser. A phone's own
    /// keyboard, and Steam's on a Steam Deck, come first. The default.
    #[default]
    Auto,
    /// Whenever the player clicks, taps or confirms a text or number field:
    /// a kiosk, a game played with the mouse alone.
    Always,
    /// Never: the game has a keyboard of its own, or wants none.
    Never,
}

/// What the UI knows of the on-screen keyboard.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct Typing {
    pub mode: OnscreenKeyboard,
    /// Confirming a field, clicking one, asks for the keyboard.
    pub confirm_asks: bool,
    pub click_asks: bool,
    /// The field it is asked for.
    pub asked: Option<UiId>,
    /// The field it types into, while it is open.
    pub field: Option<UiId>,
    /// The root that is moved up so that a field shows above the keyboard,
    /// and how far, in window units.
    pub lifted: Option<(UiId, f32)>,
}

impl Ui {
    /// Sets when the engine's on-screen keyboard opens. As it is
    /// ([`OnscreenKeyboard::Auto`]) it does when a controller confirms a
    /// text or number field, so a game that has one needs no call.
    ///
    /// The keyboard has the letters of the game's language, digits for a
    /// number field, and other letters (é, ß) on a key that is held. On a
    /// controller, West deletes, North types a space, Start is done and East
    /// closes it. The field reports [`UiEvent::Changed`](super::UiEvent::Changed) and
    /// [`UiEvent::Submitted`](super::UiEvent::Submitted) as with a real keyboard, and its screen moves
    /// up while the keyboard would cover it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::OnscreenKeyboard;
    /// Game::new("chat", 1, 1).run_headless_with(0, |ctx| {
    ///     // This game draws a keyboard of its own.
    ///     ctx.ui.set_onscreen_keyboard(OnscreenKeyboard::Never);
    /// });
    /// ```
    pub fn set_onscreen_keyboard(&mut self, when: OnscreenKeyboard) {
        self.typing.mode = when;
    }

    /// When the engine's on-screen keyboard opens.
    #[must_use]
    pub fn onscreen_keyboard(&self) -> OnscreenKeyboard {
        self.typing.mode
    }

    /// The field that the on-screen keyboard types into, while it is open.
    #[must_use]
    pub fn onscreen_keyboard_field(&self) -> Option<UiId> {
        self.typing.field
    }

    /// The field that takes what is typed: the on-screen keyboard's, else
    /// the one with the focus.
    #[doc(hidden)]
    pub fn typed_into(&self) -> Option<UiId> {
        self.typing.field.or(self.focus)
    }

    /// The player confirms (or clicks) field `id`: whether that asks for the
    /// on-screen keyboard.
    pub(super) fn asks_for_keyboard(&mut self, id: UiId, click: bool) -> bool {
        let asks = if click {
            self.typing.click_asks
        } else {
            self.typing.confirm_asks
        };
        let asks = asks && self.typing.field.is_none();
        if asks {
            self.typing.quiet().asked = Some(id);
        }
        asks
    }

    /// The root that node `id` is in.
    fn root_of(&self, mut id: UiId) -> UiId {
        while let Some(up) = self.parent(id) {
            id = up;
        }
        id
    }

    /// Moves the screen of the field that is typed into up, until the field
    /// shows above what covers the window's lower `covered` units.
    #[doc(hidden)]
    pub fn lift_field(&mut self, covered: f32) {
        let field = self.typed_into().filter(|&id| {
            covered > 0.0 && matches!(self.widget(id), Some(UiWidget::TextInput | UiWidget::NumberField))
        });
        let lifted = field.and_then(|id| {
            let (root, rect) = (self.root_of(id), self.rect(id)?);
            let now = self.typing.lifted.filter(|l| l.0 == root).map_or(0.0, |l| l.1);
            let room = self.viewport.y - covered - 12.0 * self.scale;
            // Its top stays in the window.
            let up = (rect.max.y + now - room).min(rect.min.y + now).round();
            (up > 0.0).then_some((root, up))
        });
        if self.typing.lifted != lifted {
            self.typing.lifted = lifted;
        }
    }

    /// Whether `field` is there, can be used, and is on a screen that shows.
    #[doc(hidden)]
    pub fn takes_keys(&self, field: UiId) -> bool {
        let root = self.root_of(field);
        self.node(field).is_some_and(|n| n.enabled) && (self.is_screen(root) || self.huds.contains(&root))
    }

    /// Whether the letter before the caret of `field` is a capital.
    #[doc(hidden)]
    pub fn capital_before_caret(&self, field: UiId) -> bool {
        self.node(field)
            .and_then(|n| n.text[..n.caret.min(n.text.len())].chars().next_back())
            .is_some_and(char::is_uppercase)
    }

    /// Types `text` into `field`, after taking `back` letters away.
    #[doc(hidden)]
    pub fn type_text(&mut self, field: UiId, text: &str, back: bool) {
        let steps = super::navigation::KeySteps {
            backspace: back,
            ..Default::default()
        };
        let mut input = UiInput::default();
        input.text.push_str(text);
        match self.widget(field) {
            Some(UiWidget::TextInput) => self.edit(field, &input, steps, false),
            Some(UiWidget::NumberField) => {
                self.type_number(field, &input, back);
            }
            _ => {}
        }
    }

    /// Moves the caret of `field` one letter.
    #[doc(hidden)]
    pub fn step_caret(&mut self, field: UiId, by: f32) {
        if self.widget(field) == Some(UiWidget::TextInput) {
            let steps = super::navigation::KeySteps {
                direction: vec2(by, 0.0),
                ..Default::default()
            };
            self.edit(field, &UiInput::default(), steps, false);
        }
    }
}
