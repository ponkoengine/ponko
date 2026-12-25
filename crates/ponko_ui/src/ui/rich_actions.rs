//! `[action=jump]` in rich text: the pictures of the buttons an action is
//! bound to, on the device that the player uses now. The markup asks for an
//! action by name ([`RichText::asks`](super::rich::RichText)); before each
//! frame the engine looks up what it is bound to, and nodes that show one
//! that changed are parsed again.

use std::sync::Arc;

use super::rich::RichAssets;
use super::{Ui, UiDevice, UiId};
use crate::actions::ActionMap;
use crate::binding_names::BindingNames;
use crate::input::{Glyph, Glyphs, Input, InputDevice, KeyLabels};
use crate::texture::Texture;

/// How many actions can be asked for. A text that somebody typed can name any
/// number of them; those beyond show their name.
const MOST: usize = 512;

/// Where the pictures of keys and buttons come from: a game's
/// [`Graphics`](https://docs.rs/ponko/latest/ponko/gfx/struct.Graphics.html)
/// (`ctx.gfx`), for [`Ui::follow_input`].
/// ```
/// use ponko::prelude::*;
/// use ponko::input::{Glyph, KeyLabels};
/// use ponko::ui::GlyphPictures;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let picture = ctx.gfx.glyph_picture(Glyph::Key(Key::Space), &KeyLabels::default());
///     assert!(picture.width() > 0);
/// });
/// ```
pub trait GlyphPictures {
    /// The picture of `glyph`, with the letters that `labels` have on keys.
    fn glyph_picture(&mut self, glyph: Glyph, labels: &KeyLabels) -> Texture;
}

/// What rich text shows for an action.
#[derive(Debug)]
pub(crate) struct ActionShown {
    pub name: String,
    /// The player it is for ([`Ui::set_screen_player`]).
    pub player: Option<usize>,
    glyphs: Glyphs,
    /// Its buttons, each with what a screen reader reads. With none, its
    /// name shows.
    pub parts: Vec<(Texture, String)>,
    /// There is no such action: the one that was probably meant, as
    /// `; did you mean "jump"?`.
    pub wrong: Option<String>,
}

/// The actions that rich text has asked for.
#[derive(Debug, Default)]
pub(crate) struct ActionsShown {
    all: Vec<ActionShown>,
    /// What the buttons were called.
    names: Option<Arc<BindingNames>>,
}

impl ActionsShown {
    #[doc(hidden)]
    pub fn find(&self, name: &str, player: Option<usize>) -> Option<&ActionShown> {
        self.all
            .iter()
            .find(|shown| shown.player == player && shown.name == name)
    }

    /// Adds what markup asked for.
    pub(super) fn ask(&mut self, asked: Vec<(String, Option<usize>)>) {
        for (name, player) in asked {
            if self.all.len() < MOST && self.find(&name, player).is_none() {
                self.all.push(ActionShown {
                    name,
                    player,
                    glyphs: Glyphs::default(),
                    parts: Vec::new(),
                    wrong: None,
                });
            }
        }
    }
}

/// The action that `name`, which isn't there, was probably meant to be.
fn meant(name: &str, actions: &ActionMap) -> String {
    let words: Vec<&str> = actions.iter().map(|(name, _)| name).collect();
    super::file::near(name, &words)
}

/// What `action` is bound to on the device `player` uses, else on another one.
fn glyphs(input: &Input, action: &str, player: Option<usize>, said: Option<UiDevice>) -> Glyphs {
    let used = player.and_then(|p| input.player_device(p));
    let used = used.unwrap_or(input.last_device());
    let pad = || {
        let pad = used.gamepad().or_else(|| input.gamepads().first().copied());
        InputDevice::Gamepad(pad.or(crate::input::Gamepad::from_slot(0)).expect("slot 0 is one"))
    };
    let with_pad = matches!(used, InputDevice::Gamepad(_));
    let device = match said {
        Some(UiDevice::Controller) => pad(),
        Some(UiDevice::Pointer) if with_pad => InputDevice::KeyboardMouse,
        // A finger presses no key: the action's name says more.
        Some(UiDevice::Touch) => return Glyphs::default(),
        None if input.touch_device() && !with_pad => return Glyphs::default(),
        _ => used,
    };
    let shown = input.glyphs_on(action, device, player);
    if !shown.is_empty() {
        return shown;
    }
    let other = match device {
        InputDevice::Gamepad(_) => InputDevice::KeyboardMouse,
        _ => pad(),
    };
    input.glyphs_on(action, other, player)
}

impl Ui {
    /// Has `[action=jump]` in [rich text](Self::set_rich) and the
    /// [key-binding fields](Self::key_binding) show what `input` has bound,
    /// on the device it was used with last. The engine does it before each
    /// frame for `ctx.ui` and for panels in the world; a `Ui` that you drive
    /// yourself needs the call when something may have changed. Free while
    /// nothing did.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout, UiWidget};
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let mut map = ActionMap::default();
    ///     map.button("jump", Key::Space);
    ///     ctx.input.set_actions(map);
    ///     let mut ui = Ui::default();
    ///     let hint = ui.add(UiWidget::Label, UiLayout::auto());
    ///     ui.set_text(hint, "Press [action=jump] to jump");
    ///     ui.set_rich(hint, true);
    ///     ui.follow_input(&ctx.input, &mut ctx.gfx);
    ///     assert_eq!(ui.accessible_name(hint), Some("Press Space to jump"));
    /// });
    /// ```
    pub fn follow_input(&mut self, input: &Input, gfx: &mut impl GlyphPictures) {
        if let Some(names) = self.widgets.names.follow(input, None) {
            self.set_binding_names(&Arc::new(names));
        }
        self.show_actions(input, gfx);
    }

    /// [`follow_input`](Self::follow_input) with the names it has.
    #[doc(hidden)]
    pub fn show_actions(&mut self, input: &Input, gfx: &mut impl GlyphPictures) {
        self.parse_rich();
        if self.rich_assets.actions.all.is_empty() {
            return;
        }
        let (names, said) = (self.widgets.names.clone(), self.devices.said);
        let RichAssets { actions, revision, .. } = self.rich_assets.quiet();
        let renamed = actions.names.as_ref().is_none_or(|had| !Arc::ptr_eq(had, &names));
        let before = *revision;
        for shown in &mut actions.all {
            let map = input.actions();
            if map.slot_of(&shown.name).is_none() {
                // None at all: the game hasn't set them yet.
                if shown.wrong.is_none() && map.iter().len() > 0 {
                    let (name, near) = (&shown.name, meant(&shown.name, map));
                    ponko_base::say!(Warn, "[action={name}] in a text: no action is called \"{name}\"{near}");
                    shown.wrong = Some(near);
                }
            } else {
                shown.wrong = None;
            }
            let now = glyphs(input, &shown.name, shown.player, said);
            if now == shown.glyphs && !renamed {
                continue;
            }
            shown.glyphs = now;
            shown.parts.clear();
            for glyph in now.iter() {
                let picture = gfx.glyph_picture(glyph, names.keys());
                shown.parts.push((picture, names.glyph(glyph)));
            }
            *revision += 1;
        }
        actions.names = Some(names);
        if self.rich_assets.revision != before {
            self.rich_assets.mark();
            self.parse_rich();
        }
    }

    /// What rich text `text` asks for that isn't an action, and what was
    /// probably meant.
    pub(super) fn wrong_action(&self, text: &str) -> Option<(&str, &str)> {
        let all = self.rich_assets.actions.all.iter();
        let mut wrong = all.filter_map(|shown| Some((shown.name.as_str(), shown.wrong.as_deref()?)));
        wrong.find(|(name, _)| {
            let mut tags = text.split("[action=").skip(1);
            tags.any(|rest| {
                rest.trim_start_matches('"')
                    .strip_prefix(name)
                    .is_some_and(|r| r.starts_with(['"', ']']))
            })
        })
    }

    /// Whose screen node `id` is on.
    pub(super) fn player_of(&self, id: UiId) -> Option<usize> {
        if self.screen_players.is_empty() {
            return None;
        }
        let mut at = id;
        while let Some(up) = self.parent(at) {
            at = up;
        }
        self.screen_player(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Key;

    #[test]
    fn the_action_that_was_meant_is_found() {
        let mut map = ActionMap::default();
        map.button("jump", Key::Space);
        map.button("dash", Key::X);
        assert_eq!(meant("jmp", &map), "; did you mean \"jump\"?");
    }
}
