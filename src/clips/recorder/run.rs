//! Runs of a game for a clip: `ponko clip` starts the game with what is
//! asked for in environment variables, and it plays without a window.

use std::path::{Path, PathBuf};

use crate::clips::Clip;
use crate::error::{Error, ErrorKind};
use crate::scenario::InputScenario;

/// The file to make: the game plays for it, without a window, and ends.
const ENV_CLIP: &str = "PONKO_CLIP";
/// How long, in seconds (10, or as long as the recorded input).
const ENV_SECONDS: &str = "PONKO_CLIP_SECONDS";
/// How big the window would be, in pixels: `1920x1080`.
const ENV_SIZE: &str = "PONKO_CLIP_SIZE";
const ENV_FPS: &str = "PONKO_CLIP_FPS";
/// `0`: without the UI.
const ENV_UI: &str = "PONKO_CLIP_UI";
/// Input that was recorded, to be played.
const ENV_INPUT: &str = "PONKO_CLIP_INPUT";
/// Where to write down the input of this run, for such a clip.
const ENV_RECORD_INPUT: &str = "PONKO_RECORD_INPUT";

/// What such a run is to make.
pub(crate) struct ClipRun {
    pub(crate) clip: Clip,
    pub(crate) seconds: Option<f64>,
    pub(crate) size: Option<[u32; 2]>,
    pub(crate) input: Option<InputScenario>,
}

impl ClipRun {
    /// How many ticks it lasts.
    pub(crate) fn ticks(&self, fixed_hz: u32) -> u64 {
        match (self.seconds, &self.input) {
            (Some(seconds), _) => (seconds * f64::from(fixed_hz)).round() as u64,
            (None, Some(input)) => input.ticks(),
            (None, None) => u64::from(fixed_hz) * 10,
        }
        .max(1)
    }

    /// How many frames a second the game has meanwhile.
    pub(crate) fn frame_rate(&self, fixed_hz: u32) -> f64 {
        super::Film::new(self.clip.clone()).frame_rate(fixed_hz.into())
    }

    /// The window the game gets, in its own pixels, and how many of the
    /// clip's pixels one of those has. `own` is the one it would open.
    pub(crate) fn window(&self, own: [u32; 2]) -> ([f32; 2], f32) {
        // As high as the player had it, so that everything is as big.
        let recorded = self.input.as_ref().and_then(InputScenario::window_size);
        let [width, height] = recorded.unwrap_or(own.map(|side| side.max(1) as f32));
        match self.size {
            None => ([width, height], 1.0),
            Some([wide, high]) => {
                let scale = high as f32 / height;
                ([wide as f32 / scale, height], scale)
            }
        }
    }
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// What the environment asks for, if it is a clip.
pub(crate) fn asked() -> Result<Option<ClipRun>, Error> {
    let Some(path) = variable(ENV_CLIP) else {
        return Ok(None);
    };
    let bad = |name: &str, what: &str| Error::new(ErrorKind::Invalid, format!("{name} has to be {what}"));
    let number = |name: &str| match variable(name) {
        None => Ok(None),
        Some(text) => match text.trim().parse::<f64>() {
            Ok(n) if n > 0.0 && n.is_finite() => Ok(Some(n)),
            _ => Err(bad(name, &format!("a number above 0, not {text}"))),
        },
    };
    let mut clip = Clip::new(path).height(u32::MAX);
    if let Some(fps) = number(ENV_FPS)? {
        clip = clip.fps(fps.round() as u32);
    }
    if variable(ENV_UI).is_some_and(|v| v.trim() == "0") {
        clip = clip.without_ui();
    }
    let size = match variable(ENV_SIZE) {
        None => None,
        Some(text) => Some(size_of(&text).ok_or_else(|| bad(ENV_SIZE, &format!("like 1920x1080, not {text}")))?),
    };
    if size.is_none() {
        clip.height = None;
    }
    let input = match variable(ENV_INPUT) {
        None => None,
        Some(path) => Some(read_input(Path::new(&path))?),
    };
    Ok(Some(ClipRun {
        clip,
        seconds: number(ENV_SECONDS)?,
        size,
        input,
    }))
}

/// `1920x1080` as two numbers; no GPU draws more than 16384 pixels across.
fn size_of(text: &str) -> Option<[u32; 2]> {
    let (width, height) = text.trim().split_once(['x', 'X'])?;
    let size = [width.trim().parse().ok()?, height.trim().parse().ok()?];
    size.iter().all(|side| (16..=16384).contains(side)).then_some(size)
}

fn read_input(path: &Path) -> Result<InputScenario, Error> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::new(ErrorKind::Invalid, format!("can't read {}: {e}", path.display())))?;
    Ok(InputScenario::from_json(&text)?)
}

/// Where this run writes its input, if it does.
pub(crate) fn input_file() -> Option<PathBuf> {
    variable(ENV_RECORD_INPUT).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_two_numbers() {
        assert_eq!(size_of("1920x1080"), Some([1920, 1080]));
        assert_eq!(size_of("1920"), None);
        assert_eq!(size_of("1920x0"), None);
    }

    #[test]
    fn the_game_is_as_high_as_it_was_played() {
        let run = |size, input| ClipRun {
            clip: Clip::new("a.mp4"),
            seconds: None,
            size,
            input,
        };
        assert_eq!(run(None, None).window([1280, 720]), ([1280.0, 720.0], 1.0));
        let wide = run(Some([1920, 1080]), None);
        assert_eq!(wide.window([1280, 720]), ([1280.0, 720.0], 1.5));
        let input = InputScenario::new().played_in(400.0, 300.0).duration(90);
        let tall = run(Some([600, 1200]), Some(input));
        assert_eq!(tall.window([1280, 720]), ([150.0, 300.0], 4.0));
        assert_eq!((tall.ticks(60), wide.ticks(60)), (90, 600));
    }
}
