//! Playing a game as on another device: a Steam Deck, a phone, a television.
//! `PONKO_DEVICE=steam-deck` starts any game with its screen and its input,
//! and says what a player there would stumble over.
//!
//! ```
//! use ponko::device::Device;
//! use ponko::prelude::*;
//!
//! let game = Game::new("Crab Quest", 1280, 720).device(Device::STEAM_DECK);
//! ```
//!
//! See [Ready for the Steam Deck and phones](https://ponko.dev/guide/devices.html) in the guide.
//!
//! Maturity: [experimental](https://ponko.dev/guide/maturity.html#modules).

use std::collections::HashSet;

use crate::ctx::Ctx;
use crate::ui::{UiDevice, UiFlawKind, UiLimits};
use crate::window::SafeInsets;

/// The environment variable that names the device.
const ENV: &str = "PONKO_DEVICE";
/// Seconds between two looks at the open screens. What moves in is only
/// judged once it stands.
const EVERY: f32 = 0.5;

/// What a game has to know of the device it is played on.
///
/// ```
/// use ponko::device::Device;
/// use ponko::prelude::*;
/// Game::new("Shop", 1920, 1080).device(Device::STEAM_DECK).run_headless_with(1, |ctx| {
///     assert_eq!(ctx.window_size(), vec2(1280.0, 800.0));
///     assert!(ctx.input.last_device().gamepad().is_some(), "prompts show a controller's buttons");
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Device {
    /// What `PONKO_DEVICE` calls it: `steam-deck`.
    pub name: &'static str,
    /// The screen's width, in points.
    pub width: f32,
    /// The screen's height, in points.
    pub height: f32,
    /// What its camera, its corners or its frame cover.
    pub insets: SafeInsets,
    /// What the player has in their hands.
    pub input: UiDevice,
    /// How high a capital letter is at least, in points.
    pub letters: f32,
}

impl Device {
    /// 1280 × 800, with its own controls and letters of at least 9 pixels.
    pub const STEAM_DECK: Self = Self::new("steam-deck", 1280.0, 800.0);
    /// A phone held across, with a camera at the left and a bar to swipe.
    pub const PHONE: Self = Self::new("phone", 844.0, 390.0)
        .touch()
        .insets(SafeInsets::new(0.0, 47.0, 21.0, 47.0));
    /// The same phone, upright.
    pub const PHONE_UPRIGHT: Self = Self::new("phone-upright", 390.0, 844.0)
        .touch()
        .insets(SafeInsets::new(47.0, 0.0, 34.0, 0.0));
    /// A tablet held across.
    pub const TABLET: Self = Self::new("tablet", 1180.0, 820.0)
        .touch()
        .insets(SafeInsets::new(24.0, 0.0, 20.0, 0.0));
    /// A television across the room: larger letters, and an edge of 5 % that
    /// some of them cut off.
    pub const TELEVISION: Self = Self::new("television", 1920.0, 1080.0)
        .letters(17.0)
        .insets(SafeInsets::new(54.0, 96.0, 54.0, 96.0));
    /// Every device the engine knows.
    pub const ALL: [Self; 5] = [
        Self::STEAM_DECK,
        Self::PHONE,
        Self::PHONE_UPRIGHT,
        Self::TABLET,
        Self::TELEVISION,
    ];

    /// A device of your own: a screen of `width` × `height` points, played
    /// with a controller.
    ///
    /// ```
    /// use ponko::device::Device;
    /// const HANDHELD: Device = Device::new("my-handheld", 1920.0, 1080.0).letters(12.0);
    /// assert_eq!(HANDHELD.limits().letters, 12.0);
    /// ```
    #[must_use]
    pub const fn new(name: &'static str, width: f32, height: f32) -> Self {
        Self {
            name,
            width,
            height,
            insets: SafeInsets::NONE,
            input: UiDevice::Controller,
            letters: 9.0,
        }
    }

    /// Played with fingers.
    #[must_use]
    pub const fn touch(mut self) -> Self {
        self.input = UiDevice::Touch;
        self.letters = 7.0;
        self
    }

    /// What covers the edges of its screen.
    #[must_use]
    pub const fn insets(mut self, insets: SafeInsets) -> Self {
        self.insets = insets;
        self
    }

    /// How high a capital letter is at least, in points.
    #[must_use]
    pub const fn letters(mut self, high: f32) -> Self {
        self.letters = high;
        self
    }

    /// The device called `name`, as `PONKO_DEVICE` gives it.
    ///
    /// ```
    /// use ponko::device::Device;
    /// assert_eq!(Device::named("Steam Deck"), Some(Device::STEAM_DECK));
    /// assert_eq!(Device::named("fridge"), None);
    /// ```
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase().replace([' ', '_'], "-");
        Self::ALL.into_iter().find(|d| d.name == name)
    }

    /// What [`Ui::check`](crate::ui::Ui::check) holds a screen to for it.
    #[must_use]
    pub const fn limits(&self) -> UiLimits {
        match self.input {
            UiDevice::Touch => UiLimits::touch(),
            UiDevice::Controller => UiLimits {
                letters: 0.0,
                target: 0.0,
                controller: true,
            },
            UiDevice::Pointer => UiLimits {
                letters: 0.0,
                target: 0.0,
                controller: false,
            },
        }
        .with_letters(self.letters)
    }
}

/// What `PONKO_DEVICE` asks for.
pub(crate) fn asked() -> Option<Device> {
    let name = std::env::var(ENV).ok().filter(|name| !name.trim().is_empty())?;
    let device = Device::named(&name);
    if device.is_none() {
        let known = Device::ALL.map(|d| d.name).join(", ");
        ponko_base::say!(Warn, "{ENV}: there is no `{name}`; the devices are {known}");
    }
    device
}

/// The device a game plays as, and what was said about its screens.
pub(crate) struct PlayedAs {
    pub device: Device,
    wait: f32,
    /// What the last look found; it is said when the next one finds it too.
    before: HashSet<String>,
    said: HashSet<String>,
}

/// # The player's device
impl Ctx {
    /// The device the game is played as ([`Game::device`](crate::game::Game::device),
    /// `PONKO_DEVICE`), if it isn't this one.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 640, 480).run_headless_with(0, |ctx| assert_eq!(ctx.device(), None));
    /// ```
    #[must_use]
    pub fn device(&self) -> Option<Device> {
        self.played_as.as_ref().map(|p| p.device)
    }

    pub(crate) fn play_as(&mut self, device: Device) {
        self.window.feed_scenario_safe_insets(device.insets);
        self.input.pretend(device.input);
        self.gfx.letters.least = device.letters;
        self.played_as = Some(PlayedAs {
            device,
            // The first look only remembers: a screen still moves in.
            wait: EVERY,
            before: HashSet::new(),
            said: HashSet::new(),
        });
    }

    /// Looks at the open screens twice a second and says what a player with
    /// this device would stumble over, each thing once.
    pub(crate) fn check_device(&mut self, dt: f32) {
        let Some(played) = &mut self.played_as else { return };
        played.wait -= dt;
        if played.wait > 0.0 {
            return;
        }
        played.wait = EVERY;
        let limits = played.device.limits();
        let ui = &self.ui;
        let mut found = HashSet::new();
        let mut lines = Vec::new();
        for screen in ui.open_screens() {
            let name = ui.name(screen);
            for flaw in ui.check(screen, &limits) {
                // The arrows can't get past the screen that lies on top.
                let below = ui.top_screen() != Some(screen);
                if below && flaw.kind == UiFlawKind::Unreachable {
                    continue;
                }
                lines.push(match name {
                    Some(name) => format!("{} (screen \"{name}\")", flaw.what),
                    _ => flaw.what,
                });
            }
        }
        lines.extend(self.gfx.letters.found.drain(..).map(|(text, high)| {
            format!(
                "\u{201c}{text}\u{201d} has letters {high:.1} high, {:.0} are needed (drawn text)",
                limits.letters
            )
        }));
        let mut say = Vec::new();
        for line in lines {
            if played.before.contains(&line) && played.said.insert(line.clone()) {
                say.push(line.clone());
            }
            found.insert(line);
        }
        played.before = found;
        if !say.is_empty() {
            ponko_base::say!(Warn, "on a {}:\n       {}", played.device.name, say.join("\n       "));
        }
    }
}

/// Text that was drawn too small for the device.
#[derive(Default)]
pub(crate) struct SmallLetters {
    /// How high a capital letter has to be; 0 when nobody asked.
    pub least: f32,
    /// The start of each text, and how high its letters were.
    found: Vec<(String, f32)>,
}

impl SmallLetters {
    /// `text` is drawn with letters of `size` points.
    #[inline]
    pub fn drawn(&mut self, text: &str, size: f32) {
        // How much of a font's size a capital letter is high.
        let high = size * 0.7;
        if high < self.least - 0.05 {
            self.note(text, high);
        }
    }

    #[cold]
    fn note(&mut self, text: &str, high: f32) {
        // Numbers count up: they are the same text.
        let start = text.lines().next().unwrap_or_default().chars().take(32);
        let start: String = start.map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        let start = start.trim();
        if start.is_empty() || self.found.len() >= 32 || self.found.iter().any(|(had, _)| had == start) {
            return;
        }
        self.found.push((start.to_owned(), high));
    }
}
