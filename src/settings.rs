//! What the player chose: volume, language, text size, window, graphics and
//! keys, remembered from one start to the next. [`Ctx::settings`](crate::ctx::Ctx::settings).
//!
//! One line keeps them, with the game's own beside them:
//!
//! ```
//! use ponko::prelude::*;
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Default, Serialize, Deserialize)]
//! struct MySettings { screen_shake: bool }
//!
//! let game = Game::new("Crab Quest", 1280, 720)
//!     .app_id("crab-quest")
//!     .player_settings::<MySettings>();
//! # fn system(ctx: &mut Ctx) {
//! ctx.settings.set_volume("music", 0.6); // heard at once, saved a moment later
//! ctx.settings.set_language("hr");
//! ctx.settings.get_mut::<MySettings>().screen_shake = false;
//! # }
//! ```
//!
//! See [Player settings](https://ponko.dev/guide/player-settings.html) in the guide.
//!
//! **Maturity: experimental**, from the guide chapter `player-settings.md`. Game: Coin Dash uses
//! them. Tests: `tests/player_settings.rs`. Platforms: macOS, headless. Graphics: not involved.
//! Missing: a recorded run in a window and in a browser. Rust only.

#![deny(missing_docs)]

mod bindings;
pub use bindings::{BindingDevice, BindingPart, RebindError};

use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::input::LookSettings;
use crate::locale::Strings;
use crate::storage::Storage;
use crate::window::{WindowMode, WindowRequest, WindowSettings};
use bindings::Bindings;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};

/// What belongs to the player, and may go with them to another computer.
pub(crate) const PLAYER_FILE: &str = "settings.json";
/// What belongs to this computer: its window and its graphics.
pub(crate) const DEVICE_FILE: &str = "device.json";
/// How long after the last change the files are written, in seconds: a slider
/// being dragged is one write.
const SAVE_AFTER: f64 = 0.8;
/// The volume of everything, beside those of the buses.
const MASTER: &str = "master";

/// The player's choices: `ctx.settings`. Each `set_` takes effect as soon as
/// the system that called it is done.
///
/// With [`Game::player_settings`](crate::game::Game::player_settings) they
/// are applied before the first frame and saved: what belongs to the player
/// in `settings.json`, and what belongs to their computer (window, V-sync,
/// frame rate and graphics quality) in `device.json`, both in
/// [`ctx.storage`](crate::ctx::Ctx::storage). Without it they work the same,
/// but are forgotten.
///
/// A choice that was never made leaves the game's own value alone.
/// ```
/// use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(1, |ctx| {
///     let music = ctx.audio.bus("music");
///     ctx.audio.set_bus_volume(music, 0.5); // the game's mix
///     ctx.settings.set_volume("music", 0.5); // the player's slider
/// });
/// ```
#[derive(Default)]
pub struct Settings {
    player: Player,
    device: Device,
    pub(in crate::settings) bindings: Bindings,
    own: Option<Box<dyn Own>>,
    /// The files are read and written.
    kept: bool,
    /// What the two files hold: the player's, the device's.
    written: [Map<String, Value>; 2],
    /// The player's file couldn't be written, said once.
    said_unsaved: bool,
    /// Something changed that the engine hasn't followed yet.
    changed: bool,
    /// When the last unsaved change was made.
    unsaved: Option<f64>,
    now: f64,
    /// The game's own values, under those of the player.
    under: Under,
    /// The language that is set in the string tables.
    language_set: Option<String>,
}

/// `settings.json`, without the game's own part and the bindings.
#[derive(Debug, Clone, Default, PartialEq)]
struct Player {
    volume: BTreeMap<String, f32>,
    language: Option<String>,
    text_size: Option<f32>,
    reduced_motion: Option<bool>,
    captions: Option<bool>,
    /// Actions that a press starts and the next one stops.
    press_once: BTreeSet<String>,
    look: Option<LookSettings>,
}

/// `device.json`.
#[derive(Debug, Clone, Default, PartialEq)]
struct Device {
    window: Option<WindowSettings>,
    vsync: Option<bool>,
    /// `Some(None)`: no limit.
    frame_limit: Option<Option<f32>>,
    #[cfg(feature = "3d")]
    quality: Option<crate::render::GraphicsQuality>,
}

/// A value of the game's that the player's lies on.
#[derive(Debug, Clone, Copy)]
struct Laid<T>(Option<(T, T)>);

impl<T> Default for Laid<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Copy + PartialEq> Laid<T> {
    /// What to set where the value is `now` and the player wants `wish`; the
    /// game's own again when they no longer want anything.
    fn over(&mut self, now: T, wish: Option<T>) -> Option<T> {
        let game = match self.0 {
            Some((game, laid)) if laid == now => game,
            // The game set it since.
            _ => now,
        };
        self.0 = wish.map(|wish| (game, wish));
        let next = wish.unwrap_or(game);
        (next != now).then_some(next)
    }
}

/// What the game has where the player chose something else.
#[derive(Default)]
struct Under {
    look: Laid<LookSettings>,
    vsync: Laid<bool>,
    frame_limit: Laid<Option<f32>>,
    /// The preset that was set for the player.
    #[cfg(feature = "3d")]
    quality: Option<crate::render::GraphicsQuality>,
}

/// A game's own settings, of a type only the game knows.
trait Own: Any + Send + Sync {
    fn read(&mut self, saved: &Value);
    fn write(&self) -> Value;
    fn reset(&mut self);
    fn any(&self) -> &dyn Any;
    fn any_mut(&mut self) -> &mut dyn Any;
    fn name(&self) -> &'static str;
}

struct OwnSettings<T>(T);

impl<T: Default + Serialize + DeserializeOwned + Send + Sync + 'static> Own for OwnSettings<T> {
    /// Lays what was saved over the defaults, field by field: one that is
    /// missing or can't be read keeps its default.
    fn read(&mut self, saved: &Value) {
        let Value::Object(saved) = saved else {
            if let Ok(own) = serde_json::from_value(saved.clone()) {
                self.0 = own;
            }
            return;
        };
        let Ok(Value::Object(mut fields)) = serde_json::to_value(T::default()) else {
            // No fields to go through (a map in the game's own format).
            if let Ok(own) = serde_json::from_value(Value::Object(saved.clone())) {
                self.0 = own;
            }
            return;
        };
        for (name, value) in saved {
            // A field the game no longer has.
            if !fields.contains_key(name) {
                continue;
            }
            let default = fields.insert(name.clone(), value.clone());
            if let Err(e) = serde_json::from_value::<T>(Value::Object(fields.clone())) {
                say_default(&format!("game.{name}"), &e);
                fields.insert(name.clone(), default.unwrap_or_default());
            }
        }
        if let Ok(own) = serde_json::from_value(Value::Object(fields)) {
            self.0 = own;
        }
    }
    fn write(&self) -> Value {
        serde_json::to_value(&self.0).unwrap_or_default()
    }
    fn reset(&mut self) {
        self.0 = T::default();
    }
    fn any(&self) -> &dyn Any {
        &self.0
    }
    fn any_mut(&mut self) -> &mut dyn Any {
        &mut self.0
    }
    fn name(&self) -> &'static str {
        std::any::type_name::<T>()
    }
}

/// The game's own settings, for [`Game`](crate::game::Game) to hold until it starts.
pub(crate) struct OwnPart(Box<dyn Own>);

impl OwnPart {
    pub(crate) fn new<T: Default + Serialize + DeserializeOwned + Send + Sync + 'static>() -> Self {
        Self(Box::new(OwnSettings(T::default())))
    }
}

fn say_default(what: &str, why: &dyn std::fmt::Display) {
    ponko_base::say!(
        Warn,
        "the saved setting `{what}` can't be used, so it is the default again: {why}"
    );
}

/// A file as JSON, or its backup; nothing for a first run or two broken files.
fn read_file(storage: &Storage, name: &str) -> Map<String, Value> {
    let error = match storage.read_json::<Map<String, Value>>(name) {
        Ok(fields) => return fields,
        Err(e) => e,
    };
    if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::Unsupported) {
        return Map::new();
    }
    let backup = storage.read_backup(name).ok();
    let backup = backup.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let instead = if backup.is_some() {
        "the copy before it"
    } else {
        "the defaults"
    };
    ponko_base::say!(Warn, "{name} can't be read, using {instead}: {error}");
    backup.unwrap_or_default()
}

/// Takes field `name` out of `fields`; `None` when it isn't there or can't be read.
fn field<T: DeserializeOwned>(fields: &mut Map<String, Value>, name: &str) -> Option<T> {
    let value = fields.remove(name).filter(|v| !v.is_null())?;
    match serde_json::from_value(value) {
        Ok(value) => Some(value),
        Err(e) => {
            say_default(name, &e);
            None
        }
    }
}

fn put(fields: &mut Map<String, Value>, name: &str, value: &impl Serialize) {
    if let Ok(value) = serde_json::to_value(value)
        && !value.is_null()
    {
        fields.insert(name.to_string(), value);
    }
}

impl Player {
    fn read(fields: &mut Map<String, Value>) -> Self {
        let mut volume: BTreeMap<String, f32> = field(fields, "volume").unwrap_or_default();
        volume.values_mut().for_each(|v| *v = loudness(*v));
        Self {
            volume,
            language: field(fields, "language"),
            text_size: field(fields, "text_size").map(text_size),
            reduced_motion: field(fields, "reduced_motion"),
            captions: field(fields, "captions"),
            press_once: field(fields, "press_once").unwrap_or_default(),
            look: field(fields, "look"),
        }
    }
    fn write(&self, fields: &mut Map<String, Value>) {
        if !self.volume.is_empty() {
            put(fields, "volume", &self.volume);
        }
        put(fields, "language", &self.language);
        put(fields, "text_size", &self.text_size);
        put(fields, "reduced_motion", &self.reduced_motion);
        put(fields, "captions", &self.captions);
        if !self.press_once.is_empty() {
            put(fields, "press_once", &self.press_once);
        }
        put(fields, "look", &self.look);
    }
}

impl Device {
    fn read(fields: &mut Map<String, Value>) -> Self {
        Self {
            window: field(fields, "window"),
            vsync: field(fields, "vsync"),
            // 0: the player wants no limit.
            frame_limit: field(fields, "frame_limit").map(|rate: f32| Some(rate).filter(|r| r.is_finite() && *r > 0.0)),
            #[cfg(feature = "3d")]
            quality: field(fields, "quality").and_then(|name: String| {
                let quality = crate::render::GraphicsQuality::from_name(&name);
                if quality.is_none() {
                    say_default("quality", &format!("there is no {name:?}"));
                }
                quality
            }),
        }
    }
    fn write(&self) -> Map<String, Value> {
        let mut fields = Map::new();
        put(&mut fields, "window", &self.window);
        put(&mut fields, "vsync", &self.vsync);
        put(
            &mut fields,
            "frame_limit",
            &self.frame_limit.map(Option::unwrap_or_default),
        );
        #[cfg(feature = "3d")]
        put(&mut fields, "quality", &self.quality.map(|q| q.name()));
        fields
    }
}

fn loudness(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn text_size(size: f32) -> f32 {
    if size.is_finite() { size.clamp(0.5, 3.0) } else { 1.0 }
}

/// The game's own settings.
impl Settings {
    /// What the game bound, without the player's changes.
    pub(crate) fn game_bindings(&self) -> &crate::actions::ActionMap {
        self.bindings.defaults()
    }

    /// The game's own settings, of the type given to
    /// [`Game::player_settings`](crate::game::Game::player_settings).
    /// ```
    /// use ponko::prelude::*;
    /// #[derive(Default, serde::Serialize, serde::Deserialize)]
    /// struct MySettings { hard: bool }
    /// Game::new("t", 1, 1).player_settings::<MySettings>().run_headless_with(0, |ctx| {
    ///     ctx.settings.get_mut::<MySettings>().hard = true;
    ///     assert!(ctx.settings.get::<MySettings>().hard);
    /// });
    /// ```
    ///
    /// # Panics
    /// If the game has no settings of this type.
    #[track_caller]
    pub fn get<T: 'static>(&self) -> &T {
        let own = self.own.as_ref();
        match own.and_then(|own| own.any().downcast_ref()) {
            Some(settings) => settings,
            None => no_such_settings::<T>(own.map(|own| own.name())),
        }
    }

    /// The same to change. What changed is saved a moment later.
    ///
    /// # Panics
    /// If the game has no settings of this type.
    #[track_caller]
    pub fn get_mut<T: 'static>(&mut self) -> &mut T {
        // Not later with every call: a system may ask in each frame.
        self.unsaved.get_or_insert(self.now);
        let name = self.own.as_ref().map(|own| own.name());
        match self.own.as_mut().and_then(|own| own.any_mut().downcast_mut()) {
            Some(settings) => settings,
            None => no_such_settings::<T>(name),
        }
    }
}

#[cold]
#[track_caller]
fn no_such_settings<T>(there: Option<&str>) -> ! {
    let asked = std::any::type_name::<T>();
    match there {
        Some(there) => panic!("ponko: ctx.settings holds a `{there}`, not a `{asked}`"),
        None => panic!("ponko: ctx.settings holds no `{asked}`: add `.player_settings::<{asked}>()` to the game"),
    }
}

/// Sound, language and what helps a player see and follow.
impl Settings {
    /// How loud the player has bus `name`: 1 unless they changed it.
    pub fn volume(&self, name: &str) -> f32 {
        self.player.volume.get(name).copied().unwrap_or(1.0)
    }

    /// How loud the player wants [bus](crate::audio::Audio::bus) `name`, 0
    /// to 1; `"master"` is everything. The game's own mix stays under it: a
    /// bus the game has at 0.5 is heard at 0.25 when the player halves it.
    ///
    /// A bus that doesn't exist yet gets it when it is made.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.settings.set_volume("music", 0.6);
    ///     assert_eq!(ctx.settings.volume("music"), 0.6);
    ///     assert_eq!(ctx.settings.volume("sfx"), 1.0);
    /// });
    /// ```
    pub fn set_volume(&mut self, name: &str, volume: f32) {
        self.player.volume.insert(name.to_string(), loudness(volume));
        self.touched();
    }

    /// The language the player chose, by its code; `None` while they have
    /// the game's own.
    pub fn language(&self) -> Option<&str> {
        self.player.language.as_deref()
    }

    /// The player reads and hears this language: the code of a
    /// [string table](crate::locale::Strings). It is set as soon as the game
    /// has the table.
    pub fn set_language(&mut self, code: impl Into<String>) {
        self.player.language = Some(code.into());
        self.language_set = None;
        self.touched();
    }

    /// How large the player has the UI: 1 unless they changed it.
    pub fn text_size(&self) -> f32 {
        self.player.text_size.unwrap_or(1.0)
    }

    /// How large the player wants texts, 0.5 to 3. All of the UI grows with
    /// them, so a button still has room for its words. It multiplies the
    /// game's own [`Ui::set_scale`](crate::ui::Ui::set_scale).
    pub fn set_text_size(&mut self, size: f32) {
        self.player.text_size = Some(text_size(size));
        self.touched();
    }

    /// Whether the player asked for less movement; `None` while they haven't said.
    pub fn reduced_motion(&self) -> Option<bool> {
        self.player.reduced_motion
    }

    /// The player wants less movement in menus and wipes, or all of it
    /// ([`Ui::set_reduced_motion`](crate::ui::Ui::set_reduced_motion)).
    /// `None` leaves it to the game, and else to what they told their system.
    pub fn set_reduced_motion(&mut self, reduced: Option<bool>) {
        self.player.reduced_motion = reduced;
        self.touched();
    }

    /// Whether the player has [captions](crate::captions): yes, until they
    /// turn them off.
    pub fn captions(&self) -> bool {
        self.player.captions.unwrap_or(true)
    }

    /// The player wants to read what a sound says, or not to.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(ctx.settings.captions());
    ///     ctx.settings.set_captions(false);
    ///     assert!(!ctx.settings.captions());
    /// });
    /// ```
    pub fn set_captions(&mut self, on: bool) {
        self.player.captions = Some(on).filter(|on| !on);
        self.touched();
    }

    /// Whether a press of `action` starts it and the next one stops it.
    pub fn press_once(&self, action: &str) -> bool {
        self.player.press_once.contains(action)
    }

    /// The player needs not hold the button of `action` (run, crouch, aim):
    /// one press starts it and the next one stops it. The game reads
    /// [`action_down`](crate::input::Input::action_down) as before.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.input.set_action("run", Action::button(Key::LeftShift));
    ///     ctx.settings.set_press_once("run", true);
    ///     assert!(ctx.settings.press_once("run"));
    /// });
    /// ```
    pub fn set_press_once(&mut self, action: &str, on: bool) {
        if on {
            self.player.press_once.insert(action.to_string());
        } else {
            self.player.press_once.remove(action);
        }
        self.touched();
    }

    /// How the player looks around: speeds and inversion, for the mouse, a
    /// stick and a finger. `None` while they have the game's.
    pub fn look(&self) -> Option<LookSettings> {
        self.player.look
    }

    /// How the player looks around ([`Input::look`](crate::input::Input::look)).
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::LookSettings;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.settings.set_look(LookSettings { mouse: 1.4, invert_stick_y: true, ..ctx.input.look });
    /// });
    /// ```
    pub fn set_look(&mut self, look: LookSettings) {
        self.player.look = Some(look);
        self.touched();
    }
}

/// The window and the graphics, which stay on this computer.
impl Settings {
    /// Windowed or full screen, as the player chose it.
    pub fn window_mode(&self) -> Option<&WindowMode> {
        self.device.window.as_ref().map(|w| &w.mode)
    }

    /// Whether the player wants V-sync; `None` while they have the game's.
    pub fn vsync(&self) -> Option<bool> {
        self.device.vsync
    }

    /// V-sync on or off ([`Graphics::set_vsync`](crate::gfx::Graphics::set_vsync)).
    pub fn set_vsync(&mut self, on: bool) {
        self.device.vsync = Some(on);
        self.touched();
    }

    /// The most frames a second the player wants: `None` while they have the
    /// game's, `Some(None)` for no limit.
    pub fn frame_limit(&self) -> Option<Option<f32>> {
        self.device.frame_limit
    }

    /// The most frames a second, `None` for no limit
    /// ([`Graphics::set_frame_limit`](crate::gfx::Graphics::set_frame_limit)).
    pub fn set_frame_limit(&mut self, rate: Option<f32>) {
        self.device.frame_limit = Some(rate.filter(|r| r.is_finite() && *r > 0.0));
        self.touched();
    }

    /// The graphics quality the player chose; `None` leaves it to the engine.
    #[cfg(feature = "3d")]
    pub fn quality(&self) -> Option<crate::render::GraphicsQuality> {
        self.device.quality
    }

    /// The [graphics quality preset](crate::render::GraphicsQuality) of the
    /// 3D picture. `None` lets the engine pick one for the computer
    /// ([`set_auto_quality`](crate::render::SceneSettings::set_auto_quality));
    /// a game that sets one itself has it again from the next start.
    #[cfg(feature = "3d")]
    pub fn set_quality(&mut self, quality: Option<crate::render::GraphicsQuality>) {
        self.device.quality = quality;
        self.touched();
    }
}

/// Keeping them.
impl Settings {
    /// The game's own settings to look at through a function that changes them.
    #[track_caller]
    pub(crate) fn look_at<T: 'static>(&mut self) -> &mut T {
        let unsaved = self.unsaved;
        self.get_mut::<T>();
        self.unsaved = unsaved;
        let own = self.own.as_mut();
        own.and_then(|own| own.any_mut().downcast_mut())
            .expect("get_mut just found it")
    }

    /// Every volume as the game has it.
    pub fn reset_volumes(&mut self) {
        self.player.volume.clear();
        self.touched();
    }

    /// Looking around as the game has it.
    pub fn reset_look(&mut self) {
        self.player.look = None;
        self.touched();
    }

    /// Whether the settings are kept from one start to the next: the game has
    /// [`player_settings`](crate::game::Game::player_settings) and a place for
    /// its files.
    pub fn is_kept(&self) -> bool {
        self.kept
    }

    /// Everything as the game has it: volumes, language, text size, keys, the
    /// game's own settings. Window and graphics stay, a player who can't see
    /// the picture any more has [`reset_device`](Self::reset_device).
    pub fn reset(&mut self) {
        self.player = Player::default();
        self.bindings.reset(None);
        if let Some(own) = &mut self.own {
            own.reset();
        }
        self.touched();
    }

    /// V-sync, frame rate and graphics quality as the game has them.
    pub fn reset_device(&mut self) {
        self.device = Device {
            window: self.device.window.take(),
            ..Device::default()
        };
        self.touched();
    }

    pub(in crate::settings) fn touched(&mut self) {
        self.changed = true;
        self.unsaved = Some(self.now);
    }

    /// The window the player left, over the game's own: its mode, place and
    /// size. Its title and limits are the game's.
    pub(crate) fn window_over(storage: &Storage, defaults: &WindowSettings) -> Result<WindowSettings, Error> {
        let saved: Option<WindowSettings> = field(&mut read_file(storage, DEVICE_FILE), "window");
        let saved = saved.ok_or_else(|| Error::new(ErrorKind::NotFound, "no saved window"))?;
        Ok(WindowSettings {
            mode: saved.mode,
            size: saved.size,
            physical_position: saved.physical_position,
            maximized: saved.maximized,
            decorations: saved.decorations,
            ..defaults.clone()
        })
    }

    fn save(&mut self, storage: &mut Storage) {
        self.unsaved = None;
        if !self.kept {
            return;
        }
        let mut fields = Map::new();
        self.player.write(&mut fields);
        if self.bindings.changes != crate::actions::ActionMap::default() {
            put(&mut fields, "bindings", &self.bindings.changes);
        }
        if let Some(own) = &self.own {
            put(&mut fields, "game", &own.write());
        }
        let device = self.device.write();
        let files = [(PLAYER_FILE, fields), (DEVICE_FILE, device)];
        for ((name, fields), written) in files.into_iter().zip(&mut self.written) {
            // Nothing new: the file stays as it is.
            if *written == fields {
                continue;
            }
            match storage.write_json(name, &fields) {
                Ok(()) => *written = fields,
                Err(e) if !std::mem::replace(&mut self.said_unsaved, true) => {
                    ponko_base::say!(Warn, "the player's settings can't be saved: {e}");
                }
                Err(_) => {}
            }
        }
    }
}

/// # Settings
impl Ctx {
    /// Reads the player's files and applies them, before the game's setup.
    /// `own`: the game keeps settings. A headless run has the defaults and
    /// writes nothing, unless it has a folder of its own.
    pub(crate) fn start_settings(&mut self, own: Option<OwnPart>, own_folder: bool) {
        let Some(OwnPart(mut own)) = own else { return };
        if (!self.headless || own_folder) && self.storage.is_available() {
            self.settings.kept = true;
            let mut fields = read_file(&self.storage, PLAYER_FILE);
            let mut device = read_file(&self.storage, DEVICE_FILE);
            self.settings.written = [fields.clone(), device.clone()];
            self.settings.player = Player::read(&mut fields);
            self.settings.bindings.changes = saved_bindings(&mut fields);
            if let Some(saved) = fields.get("game") {
                own.read(saved);
            }
            self.settings.device = Device::read(&mut device);
        }
        self.settings.own = Some(own);
        self.settings.changed = true;
        self.follow_settings();
    }

    /// The game's setup is done: what it set lies under the player's again.
    pub(crate) fn settings_after_setup(&mut self) {
        #[cfg(feature = "3d")]
        if self.scene3d.quality() != self.settings.device.quality {
            self.settings.under.quality = None;
        }
        self.settings.changed = true;
        self.follow_settings();
    }

    /// Applies what changed: called before every system, and once a frame.
    #[inline]
    pub(crate) fn follow_settings(&mut self) {
        if self.settings.changed || self.settings.bindings.changed || self.input.game_bindings.is_set() {
            self.apply_settings();
        }
    }

    #[cold]
    fn apply_settings(&mut self) {
        let Settings {
            player, device, under, ..
        } = &mut self.settings;
        self.audio.set_player_volumes(&player.volume, MASTER);
        self.ui.set_player_scale(player.text_size.unwrap_or(1.0));
        self.ui.motion_wish(player.reduced_motion);
        self.input.set_press_once(&player.press_once);
        if let Some(look) = under.look.over(self.input.look, player.look) {
            self.input.look = look;
        }
        if let Some(on) = under.vsync.over(self.gfx.vsync(), device.vsync) {
            self.gfx.set_vsync(on);
        }
        if let Some(rate) = under.frame_limit.over(self.gfx.frame_limit(), device.frame_limit) {
            self.gfx.set_frame_limit(rate);
        }
        #[cfg(feature = "3d")]
        if under.quality != device.quality {
            // Once: what the game changes on top of it stays.
            under.quality = device.quality;
            match device.quality {
                Some(quality) => self.scene3d.set_quality(quality),
                None => self.scene3d.set_auto_quality(),
            }
        }
        self.settings.changed = false;
        self.follow_language();
        let set = self.input.game_bindings.take();
        if let Some(names) = &set {
            let bindings = &mut self.settings.bindings;
            if let Some(now) = bindings.game_set(self.input.actions(), names.as_deref()) {
                let now = now.clone();
                self.input.install_actions(now);
            }
            self.settings.bindings.changed = false;
        } else if std::mem::take(&mut self.settings.bindings.changed) {
            let now = self.settings.bindings.now().clone();
            self.input.install_actions(now);
        }
    }

    /// The string tables speak the player's language, once they have it.
    fn follow_language(&mut self) {
        let settings = &mut self.settings;
        let Some(language) = &settings.player.language else {
            return;
        };
        if settings.language_set.as_ref() != Some(language)
            && let Some(strings) = self.world.get_resource_mut::<Strings>()
            && strings.set_language(language)
        {
            settings.language_set = Some(language.clone());
        }
    }

    /// Once a frame, after the game's systems: what came later (a string
    /// table), and saving a moment after the last change.
    pub(crate) fn settings_frame(&mut self) {
        self.follow_settings();
        self.follow_language();
        self.settings.now = self.time.elapsed();
        if !self.settings.kept {
            return;
        }
        if let Some(at) = self.settings.unsaved
            && self.settings.now - at >= SAVE_AFTER
        {
            self.save_settings();
        }
    }

    /// Writes the player's settings now, if something changed. They are
    /// saved by themselves a moment after a change and when the game ends;
    /// call it before something that may never come back.
    pub fn save_settings(&mut self) {
        if !self.settings.kept {
            return;
        }
        // The editor chose the place of the windows it starts.
        let chosen = !self.headless || self.settings.device.window.is_some();
        if chosen && !crate::played::places_window() {
            self.settings.device.window = Some(self.window_left());
        }
        self.settings.save(&mut self.storage);
    }

    /// The window as the player has it now, dragged and resized by hand too.
    fn window_left(&self) -> WindowSettings {
        let mut left = self.window.settings().clone();
        let seen = self.window.state();
        if seen.physical_size.min_element() == 0 {
            return left; // headless, or not known
        }
        left.mode = seen.mode;
        left.maximized = seen.maximized;
        // A maximized window goes back to the size it had before.
        if left.mode == WindowMode::Windowed && !seen.maximized && !seen.minimized && seen.scale_factor > 0.0 {
            left.size = seen.physical_size.as_vec2() / seen.scale_factor;
            left.physical_position = seen.physical_position.or(left.physical_position);
        }
        left
    }

    /// Windowed or full screen, for the player to choose; the window's other
    /// changes are kept too, its size and its place.
    ///
    /// # Errors
    /// If the display can't: see [`WindowService::set_mode`](crate::window::WindowService::set_mode).
    pub fn set_window_mode(&mut self, mode: WindowMode) -> Result<(), Error> {
        self.window.request(WindowRequest::Mode(mode))?;
        let window = WindowSettings {
            mode: self.window.settings().mode.clone(),
            ..self.window_left()
        };
        self.settings.device.window = Some(window);
        self.settings.touched();
        Ok(())
    }
}

/// The saved keys. One action that can't be read doesn't lose the others.
fn saved_bindings(fields: &mut Map<String, Value>) -> crate::actions::ActionMap {
    let mut map = crate::actions::ActionMap::default();
    let Some(saved) = fields.remove("bindings") else {
        return map;
    };
    if let Ok(all) = serde_json::from_value(saved.clone()) {
        return all;
    }
    let actions = saved.get("bindings").and_then(Value::as_object);
    for (name, action) in actions.into_iter().flatten() {
        match serde_json::from_value(action.clone()) {
            Ok(action) => map.set(name, action),
            Err(e) => say_default(&format!("bindings.{name}"), &e),
        }
    }
    map
}
