//! A ready-made options page: sound, video, controls, language and
//! accessibility, with rows of the game's own. One call opens it:
//! [`Ctx::open_options`].
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::options::{OptionsPage, OptionsTab};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Default, Serialize, Deserialize)]
//! struct MySettings { screen_shake: bool }
//!
//! fn menu(ctx: &mut Ctx) {
//!     ctx.open_options(
//!         OptionsPage::default()
//!             .without(OptionsTab::Video)
//!             .toggle("Game", "Screen shake", |s: &mut MySettings| &mut s.screen_shake),
//!     );
//! }
//! # Game::new("t", 640, 480).player_settings::<MySettings>().headless_frames(true).run_headless_with(2, menu);
//! ```
//!
//! What the player changes is in [`ctx.settings`](crate::settings::Settings),
//! at once, and saved from there. The page is made of
//! [menu files](https://ponko.dev/guide/ui-files.html), `ponko/options/*.json`:
//! it has the game's theme, and a game that has a file of the same name in its
//! assets gets that one instead.
//!
//! See [Options page](https://ponko.dev/guide/options-page.html) in the guide.
//!
//! **Maturity: experimental**, from the guide chapter `options-page.md`. Game: Coin Dash uses it.
//! Tests: `tests/options_page.rs`, `tests/coin_dash.rs`. Platforms: macOS, headless. Graphics:
//! drawn in Coin Dash. Missing: a recorded run with a controller, a phone and a screen reader. Rust
//! only.

#![deny(missing_docs)]

mod page;
pub(crate) use page::Open;

use crate::ctx::Ctx;
use crate::settings::Settings;
use std::ops::RangeInclusive;
use std::sync::Arc;

/// The files of the page that every game has.
const READY: [(&str, &str); 9] = [
    (page::PAGE, include_str!("../assets/ponko/options/page.json")),
    (page::TAB, include_str!("../assets/ponko/options/tab.json")),
    (page::HEADING, include_str!("../assets/ponko/options/heading.json")),
    (page::SLIDER, include_str!("../assets/ponko/options/slider.json")),
    (page::TOGGLE, include_str!("../assets/ponko/options/toggle.json")),
    (page::CHOICE, include_str!("../assets/ponko/options/choice.json")),
    (page::BUTTON, include_str!("../assets/ponko/options/button.json")),
    (page::KEYS, include_str!("../assets/ponko/options/keys.json")),
    (page::ASK, include_str!("../assets/ponko/options/ask.json")),
];

/// The text of a UI file that the engine has and the game doesn't.
pub(crate) fn ready_file(path: &str) -> Option<&'static str> {
    let mut ready = READY.iter().chain(&crate::captions::READY);
    ready.find(|(name, _)| *name == path).map(|(_, text)| *text)
}

/// A part of the [options page](OptionsPage).
///
/// A word for one makes a part of the game's own: `"Game"`.
/// ```
/// use ponko::options::OptionsTab;
/// assert_eq!(OptionsTab::from("Game"), OptionsTab::Own("Game".into()));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OptionsTab {
    /// How loud everything is, and each [bus](crate::audio::Audio::bus).
    Sound,
    /// Full screen, V-sync, the frame rate and, in a 3D game, the graphics.
    Video,
    /// Keys, controller buttons, and how fast the view turns.
    Controls,
    /// The language and the size of the text.
    Language,
    /// Captions and less movement on the screen.
    Accessibility,
    /// One of the game's own, by its name or the name's key in the
    /// [string tables](crate::locale::Strings).
    Own(String),
}

impl From<&str> for OptionsTab {
    fn from(name: &str) -> Self {
        Self::Own(name.to_string())
    }
}

/// How a row of the game's own gets to its value.
struct OwnRow {
    tab: OptionsTab,
    label: String,
    control: Control,
}

enum Control {
    Toggle(Field),
    Slider(RangeInclusive<f32>, Field),
    Choice(Vec<String>, Field),
    Button(Arc<dyn Fn(&mut Ctx) + Send + Sync>),
}

/// Puts a number into a field of the game's own settings.
type SetField = Box<dyn Fn(&mut Settings, f32) + Send + Sync>;

/// A field of the game's own settings, as a number.
struct Field {
    get: Box<dyn Fn(&mut Settings) -> f32 + Send + Sync>,
    set: SetField,
    reset: Box<dyn Fn(&mut Settings) + Send + Sync>,
}

impl Field {
    fn new<T, V, F>(field: F, to: fn(&V) -> f32, from: fn(f32) -> V) -> Self
    where
        T: Default + 'static,
        V: 'static,
        F: Fn(&mut T) -> &mut V + Send + Sync + 'static,
    {
        let field = Arc::new(field);
        let (get, set) = (field.clone(), field.clone());
        Self {
            get: Box::new(move |s| to(get(s.look_at::<T>()))),
            set: Box::new(move |s, value| *set(s.get_mut::<T>()) = from(value)),
            reset: Box::new(move |s| {
                std::mem::swap(field(s.get_mut::<T>()), field(&mut T::default()));
            }),
        }
    }
}

/// What is on the options page: everything the engine knows how to set, until
/// the game takes parts away or adds rows of its own. Open it with
/// [`Ctx::open_options`].
///
/// Texts are words, or keys of the game's [string
/// tables](crate::locale::Strings).
/// ```
/// use ponko::prelude::*;
/// use ponko::options::{OptionsPage, OptionsTab};
/// # #[derive(Default, serde::Serialize, serde::Deserialize)]
/// # struct MySettings { hard: bool, speed: f32, crosshair: usize }
/// let page = OptionsPage::default()
///     .without(OptionsTab::Accessibility)
///     .rename_action("jump", "options.jump")
///     .toggle("Game", "Hard", |s: &mut MySettings| &mut s.hard)
///     .slider("Game", "Speed", 0.5..=2.0, |s: &mut MySettings| &mut s.speed)
///     .choice(OptionsTab::Video, "Crosshair", ["Dot", "Cross"], |s: &mut MySettings| &mut s.crosshair)
///     .button("Game", "Credits", |ctx| { ctx.ui.toast("By us"); });
/// ```
#[derive(Default)]
pub struct OptionsPage {
    without: Vec<OptionsTab>,
    rows: Vec<OwnRow>,
    /// What actions are called, in the order the page shows them.
    actions: Vec<(String, String)>,
    without_actions: Vec<String>,
    without_volumes: Vec<String>,
    captions: bool,
    /// Actions to hold, or to press once.
    held: Vec<String>,
}

impl OptionsPage {
    /// Leaves a part out.
    #[must_use]
    pub fn without(mut self, tab: impl Into<OptionsTab>) -> Self {
        self.without.push(tab.into());
        self
    }

    /// Leaves out the volume of a [bus](crate::audio::Audio::bus) that means
    /// nothing to a player, or `"master"`.
    #[must_use]
    pub fn without_volume(mut self, bus: &str) -> Self {
        self.without_volumes.push(bus.to_string());
        self
    }

    /// Leaves out an action that the player can't rebind.
    #[must_use]
    pub fn without_action(mut self, action: &str) -> Self {
        self.without_actions.push(action.to_string());
        self
    }

    /// What an action is called on the page. Those with a name come first, in
    /// the order of these calls. Another one is called by the text
    /// `action.<name>` of the string tables, or by its name: `fire_weapon` is
    /// "Fire weapon".
    #[must_use]
    pub fn rename_action(mut self, action: &str, label: &str) -> Self {
        self.actions.push((action.to_string(), label.to_string()));
        self
    }

    /// The game has [captions](crate::captions): the player can turn them off.
    #[must_use]
    pub fn captions(mut self) -> Self {
        self.captions = true;
        self
    }

    /// The player holds the button of `action` (run, crouch, aim), or presses
    /// it once to start and again to stop, as they like
    /// ([`Settings::set_press_once`]).
    #[must_use]
    pub fn hold_or_press(mut self, action: &str) -> Self {
        self.held.push(action.to_string());
        self
    }

    /// A box to tick, for a `bool` of the game's own settings
    /// ([`Game::player_settings`](crate::game::Game::player_settings)).
    #[must_use]
    pub fn toggle<T, F>(self, tab: impl Into<OptionsTab>, label: &str, field: F) -> Self
    where
        T: Default + 'static,
        F: Fn(&mut T) -> &mut bool + Send + Sync + 'static,
    {
        let field = Field::new(field, |on| f32::from(u8::from(*on)), |value| value > 0.5);
        self.row(tab.into(), label, Control::Toggle(field))
    }

    /// A handle to drag, for a number of the game's own settings.
    #[must_use]
    pub fn slider<T, F>(self, tab: impl Into<OptionsTab>, label: &str, range: RangeInclusive<f32>, field: F) -> Self
    where
        T: Default + 'static,
        F: Fn(&mut T) -> &mut f32 + Send + Sync + 'static,
    {
        let field = Field::new(field, |value| *value, |value| value);
        self.row(tab.into(), label, Control::Slider(range, field))
    }

    /// One of several, for a field that says which one, from 0.
    #[must_use]
    pub fn choice<T, F>(
        self,
        tab: impl Into<OptionsTab>,
        label: &str,
        items: impl IntoIterator<Item = impl Into<String>>,
        field: F,
    ) -> Self
    where
        T: Default + 'static,
        F: Fn(&mut T) -> &mut usize + Send + Sync + 'static,
    {
        let field = Field::new(field, |at| *at as f32, |value| value as usize);
        let items = items.into_iter().map(Into::into).collect();
        self.row(tab.into(), label, Control::Choice(items, field))
    }

    /// A button that does something of the game's.
    #[must_use]
    pub fn button(
        self,
        tab: impl Into<OptionsTab>,
        label: &str,
        pressed: impl Fn(&mut Ctx) + Send + Sync + 'static,
    ) -> Self {
        self.row(tab.into(), label, Control::Button(Arc::new(pressed)))
    }

    fn row(mut self, tab: OptionsTab, label: &str, control: Control) -> Self {
        self.rows.push(OwnRow {
            tab,
            label: label.to_string(),
            control,
        });
        self
    }
}
