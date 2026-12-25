//! Clips: the last seconds of the game as a GIF with one key, and videos with
//! every frame in them, however slow the machine is.
//!
//! ```
//! # use ponko::prelude::*;
//! // While the game is made, F10 saves the last ten seconds.
//! let game = Game::new("Crab Quest", 1280, 720).clip_key(Key::F10);
//! ```
//!
//! See [Clips](https://ponko.dev/guide/clips.html) in the guide.
//!
//! **Maturity: experimental**, from the guide chapter `clips.md`. Game: none yet. Tests:
//! `tests/clips.rs`. Platforms: macOS, drawn without a window. Graphics: Metal. Missing: runs on
//! Windows and Linux; browsers can't make them. Rust only.
//!
//! A frame is drawn once, shrunk on the GPU, and read back a few frames
//! later; packing and saving are a thread's work.

#![deny(missing_docs)]

#[cfg(not(target_arch = "wasm32"))]
mod recorder;
#[cfg(target_arch = "wasm32")]
#[path = "clips/nowhere.rs"]
mod recorder;

use std::path::PathBuf;

pub use recorder::Clips;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use recorder::{
    ClipRun, Sheet, after_drawing, asked, before_drawing, before_leaving, begin_frame, input_file,
};

/// A recording to make with [`Clips::start`]: what file, how big, how smooth.
///
/// ```
/// use ponko::clips::Clip;
/// let trailer = Clip::new("trailer.mp4").height(1080).fps(60).without_ui();
/// ```
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub struct Clip {
    path: PathBuf,
    fps: Option<u32>,
    height: Option<u32>,
    ui: bool,
}

impl Clip {
    /// A recording into `path`, whose ending says what it is:
    ///
    /// - `.gif`: 20 frames a second and 360 pixels high (pixel art up to
    ///   540, so that all its pixels stay the same size);
    /// - `.mp4`, `.webm`, `.mov` or `.mkv`: 60 frames a second, as big as the
    ///   window. This needs the program `ffmpeg`; without it the frames
    ///   become PNG files, and a message says how to make the video;
    /// - no ending: a folder with a PNG file for every frame.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            fps: None,
            height: None,
            ui: true,
        }
    }

    /// `fps` frames for every second of the game (1 to 240; a GIF at most 50).
    pub fn fps(mut self, fps: u32) -> Self {
        self.fps = Some(fps.clamp(1, 240));
        self
    }

    /// At most `pixels` high, the width as the window's shape has it. Never
    /// bigger than the window.
    pub fn height(mut self, pixels: u32) -> Self {
        self.height = Some(pixels.max(1));
        self
    }

    /// Only the world, without the UI.
    pub fn without_ui(mut self) -> Self {
        self.ui = false;
        self
    }
}

/// Sent when a clip is saved, or couldn't be: saving takes a few seconds, and
/// the game goes on.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::clips::ClipSaved;
/// fn tell(ctx: &mut Ctx) {
///     for saved in ctx.events.read::<ClipSaved>() {
///         if saved.error.is_none() {
///             println!("look at {}", saved.path.display());
///         }
///     }
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipSaved {
    /// The file, or the folder with the frames.
    pub path: PathBuf,
    /// Why there is none.
    pub error: Option<String>,
}
