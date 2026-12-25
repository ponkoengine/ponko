//! `ctx.clips`: which frames go into a clip, and what becomes of them.

mod film;
mod gif;
mod run;
mod sheet;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use super::{Clip, ClipSaved};
use crate::ctx::Ctx;
use crate::input::Key;
use crate::render::{ClipFrame, Renderer};
use film::{Film, Saver};
pub(crate) use run::{ClipRun, asked, input_file};
pub(crate) use sheet::Sheet;

/// How many frames a second the last seconds are kept with: a GIF's frames
/// last whole hundredths of a second, and every third frame of a display at
/// 60 is one of these.
const LAST_FPS: f64 = 20.0;
/// What the key of [`Game::clip_key`](crate::game::Game::clip_key) saves.
const KEY_SECONDS: f32 = 10.0;
/// The height of a GIF, in pixels, unless something else is asked for.
const GIF_HEIGHT: u32 = 360;
/// Pixel art has few colors, so its GIF may be bigger.
const PIXEL_ART_HEIGHT: u32 = 540;
/// Fastest GIF there is: programs show quicker ones slowly.
const GIF_FPS: u32 = 50;

impl Clip {
    fn is_gif(&self) -> bool {
        ending(&self.path) == "gif"
    }

    fn rate(&self) -> u32 {
        match (self.fps, self.is_gif()) {
            (fps, true) => fps.unwrap_or(LAST_FPS as u32).min(GIF_FPS),
            (fps, false) => fps.unwrap_or(60),
        }
    }

    /// How high its pictures may be, and those of pixel art.
    fn limits(&self) -> [u32; 2] {
        match (self.height, self.is_gif()) {
            (Some(height), _) => [height; 2],
            (None, true) => [GIF_HEIGHT, PIXEL_ART_HEIGHT],
            (None, false) => [u32::MAX; 2],
        }
    }
}

/// What a file is called after its last dot, in small letters.
fn ending(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Records the game: `ctx.clips`.
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::clips::Clip;
/// fn trailer(ctx: &mut Ctx) {
///     if ctx.input.key_pressed(Key::F9) {
///         if ctx.clips.is_recording() {
///             ctx.clips.stop();
///         } else {
///             ctx.clips.start(Clip::new("trailer.mp4").without_ui());
///         }
///     }
/// }
/// ```
#[derive(Default)]
pub struct Clips {
    /// Saves the last seconds, while the game is made.
    key: Option<Key>,
    /// What its files are called.
    name: String,
    /// How many of the last seconds are kept.
    last: Option<f32>,
    /// When the next of their frames is due.
    next: f64,
    film: Option<Film>,
    /// The recording that begins when that one is over.
    then: Option<Clip>,
    sheet: Option<Sheet>,
    /// What the next frame is for.
    asked: Option<For>,
    /// What the frames the GPU has are for, oldest first.
    coming: VecDeque<For>,
    saver: Option<Saver>,
    /// A run for a clip: its sound is made here instead of played.
    #[cfg(feature = "audio")]
    sound: Option<Sound>,
    /// Where the input of this run is written, and how big the window is.
    input: Option<(PathBuf, Option<[f32; 2]>)>,
}

/// The mix of a run nobody listens to.
#[cfg(feature = "audio")]
struct Sound {
    output: ponko_audio::dsp::buffer::Output,
    /// How many samples of it there were.
    samples: u64,
}

#[cfg(feature = "audio")]
impl Sound {
    /// What is heard until the run is `seconds` old.
    fn until(&mut self, seconds: f64) -> Vec<[f32; 2]> {
        let until = (seconds * f64::from(film::SAMPLE_RATE)).round() as u64;
        let samples = until.saturating_sub(self.samples);
        self.samples += samples;
        self.output.samples(samples as usize)
    }
}

#[derive(Clone, Copy)]
enum For {
    Last(f64),
    Film,
    Sheet(f64),
}

impl Clips {
    /// Keeps the last `seconds` (at most 60) for [`save_last`](Self::save_last),
    /// 0 for none.
    ///
    /// They are kept packed, with 20 pictures a second. That takes some
    /// memory (160 MB at most, and then fewer seconds) and a little time, so
    /// a shipped game does it only if its players are to have it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.clips.keep_last(10.0);
    /// # }
    /// ```
    pub fn keep_last(&mut self, seconds: f32) {
        self.last = (seconds > 0.0).then(|| seconds.min(60.0));
        if let Some(saver) = &self.saver {
            saver.limit(self.last.unwrap_or(0.0).into());
        }
    }

    /// Saves what [`keep_last`](Self::keep_last) kept as a GIF. The game goes
    /// on meanwhile; [`ClipSaved`] says when it is there.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if ctx.input.key_pressed(Key::P) {
    ///     ctx.clips.save_last("what-a-jump.gif");
    /// }
    /// # }
    /// ```
    pub fn save_last(&mut self, path: impl Into<PathBuf>) {
        let saver = self.saver.get_or_insert_with(Saver::start);
        saver.save_last(path.into());
    }

    /// Records from the next frame on, until [`stop`](Self::stop) or the end
    /// of the game.
    ///
    /// Meanwhile the game's clock goes on by the same step with every frame,
    /// so the clip has all of them, evenly timed. On a machine that is too
    /// slow for that the game runs in slow motion while it records, and the
    /// clip is smooth all the same. Don't record a game that plays with
    /// others over the network like this: they don't wait.
    ///
    /// A clip that is started here has no sound. `ponko clip` makes one with
    /// sound, from a run without a window.
    pub fn start(&mut self, clip: Clip) {
        self.stop();
        match self.film {
            Some(_) => self.then = Some(clip),
            None => self.film = Some(self.begin(clip)),
        }
    }

    fn begin(&mut self, clip: Clip) -> Film {
        self.saver.get_or_insert_with(Saver::start).begin(clip.clone());
        Film::new(clip)
    }

    /// Ends the recording and saves it; [`ClipSaved`] says when it is there.
    pub fn stop(&mut self) {
        self.then = None;
        if let Some(film) = &mut self.film {
            film.ending = true;
        }
    }

    /// Whether a recording runs ([`start`](Self::start)).
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.then.is_some() || self.film.as_ref().is_some_and(|f| !f.ending)
    }

    /// Has a few frames of the next seconds put into one picture.
    pub(crate) fn make_sheet(&mut self, sheet: Sheet) {
        self.sheet = Some(sheet);
    }

    /// Whether a tool waits for such a picture.
    pub(crate) fn makes_sheet(&self) -> bool {
        self.sheet.is_some()
    }

    /// How long each frame lasts while something is recorded, in seconds.
    pub(crate) fn frame_step(&self, fixed_hz: f64) -> Option<f64> {
        let film = self.film.as_ref().filter(|f| !f.ending)?;
        Some(1.0 / film.frame_rate(fixed_hz))
    }

    /// What the next frame, drawn at `now` in a window of `size` pixels, is
    /// to be for a clip. `art` is how many of those an art pixel has.
    fn wanted(&mut self, now: f64, fixed_hz: f64, size: [u32; 2], art: Option<f32>) -> Option<ClipFrame> {
        self.asked = None;
        if let Some(film) = &mut self.film {
            if !film.is_due(fixed_hz) {
                return None;
            }
            self.asked = Some(For::Film);
            let (fits, pick) = fitted(size, film.clip().limits(), art);
            return Some(ClipFrame {
                size: *film.size.get_or_insert(fits),
                pick,
                world_only: !film.clip().ui,
                must: true,
            });
        }
        if let Some(sheet) = &mut self.sheet
            && sheet.is_due(now)
        {
            self.asked = Some(For::Sheet(now));
            return Some(ClipFrame {
                size: sheet.frame_size(size),
                pick: false,
                world_only: false,
                must: true,
            });
        }
        self.last?;
        let step = 1.0 / LAST_FPS;
        // A display's frames come a little early or late.
        if now < self.next - step * 0.1 {
            return None;
        }
        // After a pause it goes on from now.
        self.next = if self.next + step < now { now } else { self.next } + step;
        self.asked = Some(For::Last(now));
        let (size, pick) = fitted(size, [GIF_HEIGHT, PIXEL_ART_HEIGHT], art);
        Some(ClipFrame {
            size,
            pick,
            world_only: false,
            must: false,
        })
    }

    /// A frame was drawn, `now` seconds after the start.
    fn drawn(&mut self, renderer: &mut Renderer, now: f64) {
        #[cfg(feature = "audio")]
        if let Some(sound) = &mut self.sound {
            let samples = sound.until(now);
            if let (Some(_), Some(saver)) = (self.film.as_ref().filter(|f| !f.ending), &self.saver) {
                saver.sound(samples);
            }
        }
        let recorded = renderer.clip_frame_recorded();
        if let Some(what) = self.asked.take().filter(|_| recorded) {
            if let (For::Sheet(now), Some(sheet)) = (what, &mut self.sheet) {
                sheet.took(now);
            }
            self.coming.push_back(what);
        }
        if let Some(film) = &mut self.film {
            film.went_on();
        }
        // A recording waits for its frames; the others come when they come.
        let wait = self.film.is_some() && self.coming.len() >= 3;
        self.collect(renderer, wait);
        self.end_film();
    }

    /// Takes the frames that are there; with `wait`, all of them.
    fn collect(&mut self, renderer: &mut Renderer, wait: bool) {
        while let (Some(shot), _) = renderer.take_clip_frame(wait) {
            match (self.coming.pop_front(), &mut self.saver) {
                (Some(For::Film), Some(saver)) => saver.frame(shot),
                (Some(For::Last(time)), saver) => {
                    let seconds = f64::from(self.last.unwrap_or(0.0));
                    let saver = saver.get_or_insert_with(|| {
                        let saver = Saver::start();
                        saver.limit(seconds);
                        saver
                    });
                    saver.keep(shot, time);
                }
                (Some(For::Sheet(time)), _) => {
                    self.sheet.take_if(|sheet| sheet.add(time, shot));
                }
                _ => {}
            }
        }
    }

    /// Once the last frame of a recording that ends is there.
    fn end_film(&mut self) {
        let coming = self.coming.iter().any(|c| matches!(c, For::Film));
        if coming || self.film.as_ref().is_none_or(|f| !f.ending) {
            return;
        }
        self.film = None;
        if let Some(saver) = &self.saver {
            saver.end();
        }
        if let Some(clip) = self.then.take() {
            self.film = Some(self.begin(clip));
        }
    }

    /// Saves the last seconds of `game` with `key`.
    pub(crate) fn use_key(&mut self, key: Key, game: &str) {
        self.key = Some(key);
        self.name = game.to_string();
        self.keep_last(KEY_SECONDS);
    }

    /// Writes this run's input into `file` when it ends.
    pub(crate) fn record_input(&mut self, file: PathBuf) {
        self.input = Some((file, None));
    }

    /// Mixes the sound of the run for its clip, into which it goes, instead
    /// of playing it.
    #[cfg(feature = "audio")]
    fn hear(&mut self, audio: &mut crate::audio::Audio) {
        let (backend, output) = ponko_audio::backend::Audio::with_buffer_output(film::SAMPLE_RATE);
        audio.backend = backend;
        self.sound = Some(Sound { output, samples: 0 });
    }
}

/// How big the pictures of a window of `size` are when they may be `limits`
/// high (the second is for pixel art), and whether to take single pixels.
fn fitted(size: [u32; 2], limits: [u32; 2], art: Option<f32>) -> ([u32; 2], bool) {
    let [width, height] = size.map(|side| side.max(1) as f32);
    let scaled = |by: f32| [width, height].map(|side| ((side * by).round() as u32).max(1));
    // Every art pixel gets the same whole number of the picture's pixels.
    if let Some(zoom) = art.filter(|z| *z >= 1.0 && (z - z.round()).abs() < 0.01) {
        let most = (limits[1] as f32 / (height / zoom)).floor().clamp(1.0, zoom.round());
        return (scaled(most / zoom), true);
    }
    match limits[0] as f32 / height {
        by if by < 1.0 => (scaled(by), false),
        _ => (size, true),
    }
}

impl Ctx {
    /// Gives a run for a clip its window, which nobody sees, and its sound.
    /// `own` is the window the game would open.
    pub(crate) fn play_for_clip(&mut self, run: &ClipRun, own: [u32; 2]) {
        let (window, scale) = run.window(own);
        self.set_window_size(window.into());
        self.set_scale_factor(scale);
        if let Some(renderer) = self.gfx.renderer.as_mut() {
            let [width, height] = window.map(|side| (side * scale).round() as u32);
            renderer.resize_embedded(width, height, scale);
        }
        #[cfg(feature = "audio")]
        self.clips.hear(&mut self.audio);
    }
}

/// Start of a frame: the key, and what was saved.
pub(crate) fn begin_frame(ctx: &mut Ctx) {
    let window = ctx.window_size();
    if let Some((_, size @ None)) = &mut ctx.clips.input {
        *size = Some(window.into());
        ctx.input.start_recording();
    }
    if let Some(key) = ctx.clips.key
        && ctx.input.key_pressed(key)
    {
        let path = film::free_name(&ctx.clips.name);
        ponko_base::say!(Info, "saving the last seconds to {}", path.display());
        ctx.clips.save_last(path);
    }
    if let Some(saver) = &ctx.clips.saver {
        for saved in saver.saved() {
            tell(ctx, saved);
        }
    }
}

fn tell(ctx: &mut Ctx, (saved, about): (ClipSaved, String)) {
    match &saved.error {
        None => ponko_base::say!(Info, "saved {} ({about})", saved.path.display()),
        Some(why) => ponko_base::say!(Warn, "could not save {}: {why}", saved.path.display()),
    }
    ctx.events.send(saved);
}

/// Before a frame is drawn: whether it goes into a clip.
pub(crate) fn before_drawing(ctx: &mut Ctx) {
    let Some(renderer) = ctx.gfx.renderer.as_mut() else {
        return;
    };
    let size = renderer.frame_size();
    let art = ctx.camera.art_pixel();
    let fixed_hz = 1.0 / ctx.time.fixed_step();
    renderer.want_clip_frame(ctx.clips.wanted(ctx.time.elapsed(), fixed_hz, size, art));
}

/// After a frame was drawn: what came back from the GPU.
pub(crate) fn after_drawing(ctx: &mut Ctx) {
    let Ctx { clips, gfx, time, .. } = ctx;
    if let Some(renderer) = gfx.renderer.as_mut() {
        clips.drawn(renderer, time.elapsed());
    }
}

/// The game ends: nothing that was recorded is lost.
pub(crate) fn before_leaving(ctx: &mut Ctx) {
    ctx.clips.stop();
    if let Some(renderer) = ctx.gfx.renderer.as_mut() {
        ctx.clips.collect(renderer, true);
    }
    ctx.clips.end_film();
    // Waits until everything is saved.
    for saved in ctx.clips.saver.take().map(Saver::finish).unwrap_or_default() {
        tell(ctx, saved);
    }
    if let Some((path, Some([width, height]))) = ctx.clips.input.take()
        && let Some(input) = ctx.input.stop_recording()
    {
        let text = input.played_in(width, height).to_json().to_string();
        match std::fs::write(&path, text) {
            Ok(()) => ponko_base::say!(Info, "wrote the input to {}", path.display()),
            Err(e) => ponko_base::say!(Error, "could not write the input to {}: {e}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_as_high_as_it_may_be() {
        assert_eq!(fitted([1280, 720], [360, 540], None), ([640, 360], false));
        assert_eq!(fitted([1280, 720], [1080, 1080], None), ([1280, 720], true));
    }

    #[test]
    fn art_pixels_stay_whole() {
        // 320x180 drawn 4, 5 and 6 times as big.
        assert_eq!(fitted([1280, 720], [360, 540], Some(4.0)), ([960, 540], true));
        assert_eq!(fitted([1600, 900], [360, 540], Some(5.0)), ([960, 540], true));
        assert_eq!(fitted([1920, 1080], [360, 400], Some(6.0)), ([640, 360], true));
        // Zoomed by a half: there is nothing to keep whole.
        assert_eq!(fitted([1280, 720], [360, 540], Some(2.5)), ([640, 360], false));
    }

    #[test]
    fn a_recording_has_as_many_frames_as_the_ticks_need() {
        let rate = |fps, hz| Film::new(Clip::new("a.mp4").fps(fps)).frame_rate(hz);
        assert_eq!(
            [rate(60, 60.0), rate(30, 60.0), rate(24, 60.0), rate(120, 60.0)],
            [60.0, 60.0, 72.0, 120.0]
        );
        assert_eq!(Clip::new("a.gif").rate(), 20);
    }
}
