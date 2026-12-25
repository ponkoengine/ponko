//! A game that runs in a process of its own and is shown in the window of
//! another program: how the editor plays a game inside its own window, and a
//! crash of the game leaves the editor alone (feature `embed`).
//!
//! **Maturity: experimental**, no guide chapter. Game: none. Tests: `tests/shown.rs`. Platforms:
//! macOS; the others by their compilers only. Graphics: Metal shares the GPU's memory, everything
//! else copies through the computer's. Missing: shared GPU memory on Windows and Linux.
//!
//! 1. The program that shows it, the host, makes a [`Shown`] and starts the
//!    game with [`Shown::address`] in the environment variable [`BY`].
//!    [`Game::run`](crate::game::Game::run) then opens no window. Development
//!    builds listen to it, and release builds with the feature `control-env`.
//! 2. Each time the host draws its window it calls [`Shown::next`], which lets
//!    the game draw one more picture, and shows [`Shown::picture`], the newest
//!    that is finished. So the game goes at the pace of the host's display.
//! 3. What the person does goes to the game with [`Shown::window_event`],
//!    [`Shown::mouse_motion`] and [`Shown::pads`]; what the game wants of the
//!    window it hasn't got is in [`Shown::wishes`].
//!
#![cfg_attr(feature = "embed", doc = "```no_run")]
#![cfg_attr(not(feature = "embed"), doc = "```ignore")]
//! use ponko::embed::Gpu;
//! use ponko::shown::{BY, Screen, Shown};
//!
//! fn start(gpu: &Gpu, mut game: std::process::Command) -> std::io::Result<Shown> {
//!     let shown = Shown::listen(gpu, || { /* wake the window up */ })?;
//!     shown.set_screen(Screen::new(1280, 720, 1.0));
//!     shown.set_focus(true);
//!     game.env(BY, shown.address()).spawn()?;
//!     Ok(shown)
//! }
//! ```
//!
//! The pictures lie in memory that both processes see, and only their numbers
//! go through a socket on this computer, as lines of JSON. The game draws into
//! one of [`SLOTS`] and says so once the GPU is done with it. The host moves
//! on to newer pictures only, and says with each [`Shown::next`] which one it
//! has, so the game knows the ones that nobody will look at any more.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::camera::Rect;
use crate::input::{ControllerFamily, Gesture, ImeEvent, Key, MouseButton, TouchPhase};
use crate::window::{Cursor, CursorIcon, SafeInsets};

#[cfg(feature = "embed")]
mod host;
pub(crate) mod pictures;

#[cfg(feature = "embed")]
pub use host::{Pads, Placed, Shown, Timing};
/// The version of winit whose events [`Shown::window_event`] takes.
#[cfg(feature = "embed")]
pub use winit;

/// The environment variable that says who shows the game:
/// [`Shown::address`].
pub const BY: &str = "PONKO_SHOWN_BY";

/// How many pictures there are: one is shown, one waits, one is still on the
/// GPU and one is being drawn.
pub(crate) const SLOTS: usize = 4;

/// The screen a game has while it is shown by another program.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Pixels to a point, as a window's scale factor.
    pub scale: f32,
    /// What a phone's notch and bars cover of it, in points.
    pub insets: SafeInsets,
}

impl Screen {
    /// One of `width` by `height` pixels that nothing covers.
    #[must_use]
    pub fn new(width: u32, height: u32, scale: f32) -> Self {
        Self {
            width,
            height,
            scale,
            insets: SafeInsets::NONE,
        }
    }

    /// Its size in points: what the game calls the size of its window.
    #[must_use]
    pub fn points(&self) -> Vec2 {
        Vec2::new(self.width as f32, self.height as f32) / self.scale.max(0.01)
    }

    pub(crate) fn sane(self) -> Self {
        let scale = if self.scale.is_finite() { self.scale } else { 1.0 };
        Self {
            width: self.width.clamp(1, 16384),
            height: self.height.clamp(1, 16384),
            scale: scale.clamp(0.1, 16.0),
            insets: self.insets.sanitized(),
        }
    }
}

/// What a game wants of the window it is shown in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Wishes {
    /// The mouse is caught ([`Input::capture_mouse`](crate::input::Input::capture_mouse)).
    pub captured: bool,
    /// The cursor stays inside the picture.
    pub confined: bool,
    /// No cursor is seen.
    pub cursor_hidden: bool,
    /// What the cursor looks like.
    pub cursor: Cursor,
    /// Text is typed at this place, in points: an input method may be used.
    pub text: Option<Rect>,
    /// The game would fill the whole screen.
    pub fullscreen: bool,
    /// The title of its window.
    pub title: String,
    pub(crate) rumble: Vec<(u8, [f32; 4])>,
}

impl Default for Wishes {
    fn default() -> Self {
        Self {
            captured: false,
            confined: false,
            cursor_hidden: false,
            cursor: Cursor::System(CursorIcon::Default),
            text: None,
            fullscreen: false,
            title: String::new(),
            rumble: Vec::new(),
        }
    }
}

/// From the host to the game.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum ToGame {
    /// It may draw one more picture. The host has the picture `held`, and will
    /// only ever turn to newer ones.
    Next {
        held: u64,
    },
    Screen(Screen),
    Focus(bool),
    /// Nothing of it is heard; it goes on as if.
    Quiet(bool),
    Fed(Fed),
    Pads(Vec<Pad>),
}

/// Something a person did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Fed {
    /// With what the key types, to label it.
    Key(Key, bool, Option<char>),
    /// A key that is still held.
    Again(Key),
    Text(String),
    Button(MouseButton, bool),
    /// In points of the picture.
    Move(Vec2),
    Motion(Vec2),
    /// In lines, by a wheel with notches or without.
    Wheel(Vec2, bool),
    Left,
    Ime(ImeEvent),
    Trackpad(Gesture, TouchPhase, f32),
    Touch(u64, TouchPhase, Vec2),
    File(PathBuf),
    Close,
}

/// A controller as it is now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Pad {
    pub slot: u8,
    pub name: String,
    pub family: ControllerFamily,
    pub ids: Option<(u16, u16)>,
    pub rumbles: bool,
    /// A bit for each of `GamepadButton::ALL`.
    pub buttons: u32,
    pub axes: [f32; 6],
}

/// From the game to the host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum ToHost {
    /// The first line: that it is the game the host started.
    Hello {
        token: String,
    },
    /// Where the pictures from now on are.
    Pictures {
        width: u32,
        height: u32,
        place: Place,
    },
    /// Picture `number` is finished, in `slot`. The first `heard` things a
    /// person did are in it, and it took `ms` from the start of its frame.
    Drawn {
        number: u64,
        slot: usize,
        heard: u64,
        ms: f32,
    },
    Wishes(Wishes),
}

/// Memory that both processes see.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Place {
    /// macOS: an `IOSurface` for each slot, by its id.
    Surfaces(Vec<u32>),
    /// A file with the pictures one after the other, `row` bytes to a line.
    File { path: PathBuf, row: u32 },
}

pub(crate) fn write(to: &mut impl Write, message: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line)
}

/// The next message, or `None` once the other side is gone. One that this
/// version doesn't know is passed over.
pub(crate) fn read<T: for<'a> Deserialize<'a>>(from: &mut impl BufRead, line: &mut Vec<u8>) -> Option<T> {
    loop {
        line.clear();
        if from.read_until(b'\n', line).ok()? == 0 {
            return None;
        }
        if let Ok(message) = serde_json::from_slice(line) {
            return Some(message);
        }
    }
}
