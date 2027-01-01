//! Why a frame took far longer than the ones before it: a file that was read
//! in the middle of play, a system that did much more than usual, a shader's
//! first use. [`Perf::slow_frames`](crate::perf::Perf::slow_frames) has the
//! last ones, and debug builds say them as they happen.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;

use serde::Serialize;

use crate::perf::{GpuPass, Instant, SystemTiming};
use crate::profiler::FrameSample;
use crate::render::pipeline_stats::take_shader_built;

/// Frames the usual time is the median of.
const USUAL: usize = 120;
/// Before this many, there is no usual time.
const FEWEST: usize = 30;
/// A slow frame takes more than this over the usual time.
const OVER_MS: f32 = 8.0;
/// Loading and the first pictures of a game aren't slow frames.
const START_MS: f64 = 2000.0;
/// After the window changed its size or was covered.
const REST_MS: f64 = 1000.0;
/// Longer than this isn't the game: a debugger, a machine that slept.
const LONGEST_MS: f32 = 10_000.0;
/// A computer that was too busy for a frame is so for this long.
const BUSY_MS: f64 = 2000.0;
/// So long it may take one from any system without the game being at fault.
const BUSY_TAKES_MS: f32 = 20.0;
/// The same cause is said once in this time.
const SAY_AGAIN_MS: f64 = 10_000.0;
/// How many are kept.
const KEEP: usize = 32;
/// Below 30 pictures a second for ten seconds, the game says what takes the
/// time on average.
const LOW_MS: f32 = 1000.0 / 30.0;
const LOW_FOR_MS: f64 = 10_000.0;
/// A file that loads faster isn't named.
const NAMED_MS: f32 = 1.0;

/// What made a frame slow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SlowCauseKind {
    /// Files were read while the game ran.
    Loading,
    /// The world was saved, and the game waited for it.
    Saving,
    /// A system did more than usual.
    System,
    /// Shaders were built for the graphics card.
    Shaders,
    /// Drawing took the processor longer than usual.
    Drawing,
    /// The engine's own work between the systems.
    Engine,
    /// The graphics card wasn't done.
    Gpu,
    /// The screen, or the computer was busy with something else.
    Waiting,
}

/// One cause of a [`SlowFrame`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct SlowCause {
    /// What kind.
    pub kind: SlowCauseKind,
    /// The file, the system, the shader or the pass, if there is one.
    pub name: String,
    /// Its time in this frame, in ms.
    pub ms: f32,
    /// Its time in a usual frame, in ms.
    pub usual_ms: f32,
    /// All of it in words: ``49 ms in `find_paths`, usually 0.4 ms``.
    pub text: String,
}

/// A frame that took more than twice as long as the frames before it, and
/// what it was. Its text is what debug builds say:
///
/// ```text
/// slow frame 4812: 43 ms (usually 6 ms)
///        31 ms loading "models/boss.glb" (load_mesh, called in `spawn_boss`)
///        Load it before it is needed: ...
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct SlowFrame {
    /// Which frame since the game started.
    pub frame: u64,
    /// How long it took, in ms.
    pub ms: f32,
    /// The median of the frames before it, in ms.
    pub usual_ms: f32,
    /// The one cause that explains at least half of the extra time, else the
    /// three largest, largest first. A file whose first drawing took longest
    /// comes before that drawing.
    pub causes: Vec<SlowCause>,
    /// What to do about the first cause.
    pub advice: &'static str,
}

impl std::fmt::Display for SlowFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "slow frame {}: {} ms (usually {} ms)",
            self.frame,
            Ms(self.ms),
            Ms(self.usual_ms)
        )?;
        for cause in &self.causes {
            write!(f, "\n       {}", cause.text)?;
        }
        if !self.advice.is_empty() {
            write!(f, "\n       {}", self.advice)?;
        }
        Ok(())
    }
}

/// A time as a person says it: `43`, `0.4`.
struct Ms(f32);

impl std::fmt::Display for Ms {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 < 9.95 && self.0 >= 0.05 {
            let tenths = (self.0 * 10.0).round() / 10.0;
            write!(f, "{tenths}")
        } else {
            write!(f, "{:.0}", self.0)
        }
    }
}

// ------------------------------------------------------------------ loading

/// What this thread's frame has loaded so far. Only the game's thread has it
/// on: files a loading screen reads on other threads slow no frame.
struct Loads {
    on: Cell<bool>,
    /// Inside a load: a model reads its textures.
    depth: Cell<u32>,
    /// The system that runs, and its place in the timings.
    system: Cell<Option<(usize, &'static str)>>,
    /// A changed file was read again: the person who saved it knows.
    reloaded: Cell<bool>,
    list: RefCell<Loaded>,
}

/// The loads of one frame.
#[derive(Default)]
struct Loaded {
    count: u32,
    ms: f32,
    /// The part that compiled shaders.
    shaders_ms: f32,
    longest_ms: f32,
    /// The longest one's file, the function that read it and the system.
    path: String,
    call: &'static str,
    system: Option<&'static str>,
    /// The loads' part of each system's time.
    by_system: Vec<f32>,
}

impl Loaded {
    fn clear(&mut self, systems: usize) {
        (self.count, self.ms, self.shaders_ms, self.longest_ms) = (0, 0.0, 0.0, 0.0);
        self.path.clear();
        self.by_system.clear();
        self.by_system.resize(systems, 0.0);
    }
}

thread_local! {
    static LOADS: Loads = const {
        Loads {
            on: Cell::new(false),
            depth: Cell::new(0),
            system: Cell::new(None),
            reloaded: Cell::new(false),
            list: RefCell::new(Loaded {
                count: 0,
                ms: 0.0,
                shaders_ms: 0.0,
                longest_ms: 0.0,
                path: String::new(),
                call: "",
                system: None,
                by_system: Vec::new(),
            }),
        }
    };
}

/// System `index` of the timings runs from here on, or none.
#[inline]
pub(crate) fn in_system(system: Option<(usize, &'static str)>) {
    LOADS.with(|l| l.system.set(system));
}

/// This frame read changed files again.
pub(crate) fn reloaded() {
    LOADS.with(|l| l.reloaded.set(true));
}

/// Times the file `path` being read by `call`, until it is dropped.
#[must_use = "it times until it is dropped"]
pub(crate) struct Loading<'a> {
    call: &'static str,
    path: &'a str,
    start: Option<Instant>,
    counted: bool,
}

/// `call` reads `path` from here on. A file that is there already costs two
/// looks at the clock.
#[inline]
pub(crate) fn loading<'a>(call: &'static str, path: &'a str) -> Loading<'a> {
    let (counted, outermost) = LOADS.with(|l| {
        let on = l.on.get();
        let depth = l.depth.get();
        if on {
            l.depth.set(depth + 1);
        }
        (on, on && depth == 0)
    });
    Loading {
        call,
        path,
        start: outermost.then(Instant::now),
        counted,
    }
}

impl Drop for Loading<'_> {
    fn drop(&mut self) {
        if !self.counted {
            return;
        }
        LOADS.with(|l| {
            l.depth.set(l.depth.get().saturating_sub(1));
            let Some(start) = self.start else { return };
            let ms = start.elapsed().as_secs_f32() * 1000.0;
            let Ok(mut list) = l.list.try_borrow_mut() else { return };
            let system = l.system.get();
            list.ms += ms;
            if builds_shaders(self.call) {
                list.shaders_ms += ms;
            }
            if let Some(slot) = system.and_then(|(at, _)| list.by_system.get_mut(at)) {
                *slot += ms;
            }
            if ms < NAMED_MS {
                return;
            }
            list.count += 1;
            if ms > list.longest_ms {
                list.longest_ms = ms;
                list.path.clear();
                list.path.push_str(self.path);
                list.call = self.call;
                list.system = system.map(|(_, name)| name);
            }
        });
    }
}

/// Whether `call` is one that compiles a shader.
fn builds_shaders(call: &str) -> bool {
    ["shader", "effect", "compute"].iter().any(|s| call.contains(s))
}

// ------------------------------------------------------------------- frames

/// What was measured in one frame. How long it took is known when the next
/// one starts.
#[derive(Default)]
struct Measured {
    any: bool,
    systems: Vec<Usual>,
    loaded: Loaded,
    reloaded: bool,
    ticks: u32,
    pipelines: usize,
    pipelines_ms: f32,
    shader: String,
    engine: Usual,
    drawing: Usual,
    waiting: Usual,
    before_drawing_ms: f32,
    drawing_ms: f32,
    drawn: Drawn,
    /// How much a usual frame draws.
    usually_drawn: f32,
}

/// What the renderer had to do for a frame.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Drawn {
    /// Pipelines it built, or waited for.
    pub built: usize,
    /// Draw calls, sprites and models.
    pub things: usize,
    /// Bytes of new textures and meshes.
    pub new_bytes: u64,
}

impl Drawn {
    /// Whether it was more work than a frame that draws `usually` things.
    fn more_than(&self, usually: f32) -> bool {
        self.new_bytes > 256 * 1024 || self.things as f32 > usually * 1.25 + 10.0
    }
}

/// A time in this frame, and in a usual one.
#[derive(Debug, Clone, Copy, Default)]
struct Usual {
    ms: f32,
    usual: f32,
}

impl Usual {
    /// Goes on to a frame in which it took `ms`: the frame before moves the
    /// average.
    fn next(&mut self, ms: f32) {
        self.usual += (self.ms - self.usual) * 0.05;
        self.ms = ms;
    }
}

struct Said {
    cause: (SlowCauseKind, String),
    at_ms: f64,
    more: u32,
}

/// What the frame loop knows of a frame besides its [`FrameSample`].
pub(crate) struct Frame<'a> {
    pub timings: &'a [SystemTiming],
    pub pipelines: (usize, f32),
    pub drawn: Drawn,
    pub gpu_passes: &'a [GpuPass],
    /// The latest picture's time on the graphics card that came back.
    pub gpu_ms: Option<f32>,
    pub ticks: u32,
}

/// Watches the frames and remembers the slow ones.
#[derive(Default)]
pub(crate) struct SlowFrames {
    on: bool,
    /// Frames that were measured.
    frame: u64,
    /// The frames' times added up.
    clock_ms: f64,
    quiet_until_ms: f64,
    recent: Vec<f32>,
    next: usize,
    sorted: Vec<f32>,
    measured: Measured,
    after_slow: bool,
    /// Something else on the computer took the time of a frame before.
    busy_until_ms: f64,
    kept: VecDeque<SlowFrame>,
    /// The last one's text and a line's end, for the overlay.
    last_text: String,
    said: Vec<Said>,
    low_since_ms: Option<f64>,
    low_said: bool,
}

impl SlowFrames {
    /// Watches from here on, or stops. On the thread the game runs on.
    pub fn watch(&mut self, on: bool) {
        self.on = on;
        self.quiet_until_ms = self.clock_ms + START_MS;
        LOADS.with(|l| {
            l.on.set(on);
            l.depth.set(0);
        });
    }

    /// The window changed: the next frames say nothing about the game.
    pub fn rest(&mut self) {
        self.quiet_until_ms = self.quiet_until_ms.max(self.clock_ms + REST_MS);
    }

    /// The frame that runs now.
    #[cfg(feature = "inspector")]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn kept(&self) -> &VecDeque<SlowFrame> {
        &self.kept
    }

    /// Keeps `slow`, as if it had just been.
    #[cfg(test)]
    pub fn keep(&mut self, slow: SlowFrame) {
        self.kept.push_back(slow);
    }

    pub fn last_text(&self) -> &str {
        &self.last_text
    }

    /// Ends a frame. What is to be said, if anything.
    pub fn end_frame(&mut self, sample: &FrameSample, now: &Frame<'_>) -> Option<String> {
        if !self.on {
            return None;
        }
        // The sample's time is the one of the frame before.
        let ms = sample.frame_ms;
        self.clock_ms += f64::from(ms);
        let said = if self.measured.any { self.judge(ms, now) } else { None };
        self.measure(sample, now);
        self.frame += 1;
        said
    }

    fn measure(&mut self, sample: &FrameSample, now: &Frame<'_>) {
        let m = &mut self.measured;
        m.any = true;
        m.ticks = now.ticks;
        LOADS.with(|l| {
            m.reloaded = l.reloaded.replace(false);
            if let Ok(mut list) = l.list.try_borrow_mut() {
                std::mem::swap(&mut m.loaded, &mut list);
                list.clear(now.timings.len());
            }
        });
        if m.systems.len() != now.timings.len() {
            m.systems.clear();
            m.systems.resize(now.timings.len(), Usual::default());
        }
        let mut in_systems = 0.0;
        for (usual, t) in m.systems.iter_mut().zip(now.timings) {
            usual.next(t.last_ms);
            in_systems += t.last_ms;
        }
        (m.pipelines, m.pipelines_ms) = now.pipelines;
        m.shader.clear();
        if m.pipelines > 0 {
            take_shader_built(&mut m.shader);
            // The next one starts empty: `m.shader` was cleared above.
        }
        let loaded_outside = (m.loaded.ms - m.loaded.by_system.iter().sum::<f32>()).max(0.0);
        // Systems that ran at the same time add up to more than the clock.
        m.engine
            .next((sample.render_start_ms - in_systems - loaded_outside).max(0.0));
        let built_drawing = (m.pipelines_ms - m.loaded.shaders_ms).max(0.0);
        m.drawing_ms = (sample.render_ms - sample.wait_ms).max(0.0);
        m.drawing.next((m.drawing_ms - built_drawing).max(0.0));
        m.before_drawing_ms = sample.render_start_ms;
        m.usually_drawn += (m.drawn.things as f32 - m.usually_drawn) * 0.05;
        m.drawn = now.drawn;
    }

    /// The frame that was measured last took `ms`.
    fn judge(&mut self, ms: f32, now: &Frame<'_>) -> Option<String> {
        let waited = (ms - self.measured.before_drawing_ms - self.measured.drawing_ms).max(0.0);
        self.measured.waiting.next(waited);
        let usual = self.usual();
        if self.recent.len() < USUAL {
            self.recent.push(ms);
        } else {
            self.recent[self.next] = ms;
            self.next = (self.next + 1) % USUAL;
        }
        let quiet = self.clock_ms < self.quiet_until_ms;
        let usual = usual.filter(|_| !quiet)?;
        // The ticks a long frame left behind are no second cause.
        let catches_up = std::mem::take(&mut self.after_slow) && self.measured.ticks > 1;
        if ms <= usual + OVER_MS || ms <= 2.0 * usual || ms > LONGEST_MS || self.measured.reloaded {
            return self.low(usual, now);
        }
        self.after_slow = true;
        if catches_up {
            return None;
        }
        let causes = self.causes(ms - usual, now);
        let first = causes.first()?;
        let (kind, took) = (first.kind, first.ms);
        let cause = (kind, first.name.clone());
        let slow = SlowFrame {
            // Counted up after it was measured.
            frame: self.frame.saturating_sub(1),
            ms,
            usual_ms: usual,
            advice: advice(kind),
            causes,
        };
        let text = slow.to_string();
        self.last_text.clear();
        self.last_text.push_str(&text);
        self.last_text.push('\n');
        if self.kept.len() == KEEP {
            self.kept.pop_front();
        }
        self.kept.push_back(slow);
        // Nothing in the game can be changed about it: it is kept, for who
        // asks, and not said.
        if kind == SlowCauseKind::Waiting {
            self.busy_until_ms = self.clock_ms + BUSY_MS;
            return None;
        }
        // It hits whatever runs just then: a small system isn't to blame.
        let anyone = matches!(kind, SlowCauseKind::System | SlowCauseKind::Engine | SlowCauseKind::Gpu);
        if anyone && took < BUSY_TAKES_MS && self.clock_ms < self.busy_until_ms {
            return None;
        }
        self.say(cause, text)
    }

    /// `text`, unless the same cause was said just now.
    fn say(&mut self, cause: (SlowCauseKind, String), mut text: String) -> Option<String> {
        let now = self.clock_ms;
        if let Some(said) = self.said.iter_mut().find(|s| s.cause == cause) {
            if now - said.at_ms < SAY_AGAIN_MS {
                said.more += 1;
                return None;
            }
            if said.more > 0 {
                let _ = write!(text, "\n       {} more like this since the last one", said.more);
            }
            (said.at_ms, said.more) = (now, 0);
            return Some(text);
        }
        // Not without end in a game that loads a new file every time.
        self.said.retain(|s| now - s.at_ms < SAY_AGAIN_MS || s.more > 0);
        self.said.truncate(200);
        self.said.push(Said {
            cause,
            at_ms: now,
            more: 0,
        });
        Some(text)
    }

    /// The median of the last frames.
    fn usual(&mut self) -> Option<f32> {
        if self.recent.len() < FEWEST {
            return None;
        }
        self.sorted.clear();
        self.sorted.extend_from_slice(&self.recent);
        let middle = self.sorted.len() / 2;
        let (_, median, _) = self.sorted.select_nth_unstable_by(middle, f32::total_cmp);
        Some(*median)
    }

    fn causes(&self, over: f32, now: &Frame<'_>) -> Vec<SlowCause> {
        let m = &self.measured;
        let mut found: Vec<(f32, SlowCause)> = Vec::new();
        let mut add = |kind, name: &str, time: Usual, text: String| {
            if time.ms - time.usual > 0.5 {
                let cause = SlowCause {
                    kind,
                    name: name.to_owned(),
                    ms: time.ms,
                    usual_ms: time.usual,
                    text,
                };
                found.push((time.ms - time.usual, cause));
            }
        };
        let loads = &m.loaded;
        if loads.count > 0 {
            let time = Usual {
                ms: loads.ms,
                usual: 0.0,
            };
            let kind = if builds_shaders(loads.call) {
                SlowCauseKind::Shaders
            } else if saves(loads.call) {
                SlowCauseKind::Saving
            } else {
                SlowCauseKind::Loading
            };
            add(kind, &loads.path, time, loading_text(loads));
        }
        for (i, (time, t)) in m.systems.iter().zip(now.timings).enumerate() {
            let time = Usual {
                ms: time.ms - loads.by_system.get(i).copied().unwrap_or(0.0),
                usual: time.usual,
            };
            let name = crate::diagnostics::short_name(t.name);
            let text = format!("{} ms in `{name}`, usually {} ms", Ms(time.ms), Ms(time.usual));
            add(SlowCauseKind::System, t.name, time, text);
        }
        let shaders = Usual {
            ms: m.pipelines_ms - loads.shaders_ms,
            usual: 0.0,
        };
        let mut text = format!("{} ms building ", Ms(shaders.ms));
        let _ = match m.pipelines {
            1 => write!(text, "a render pipeline"),
            n => write!(text, "{n} render pipelines"),
        };
        if !m.shader.is_empty() {
            let _ = write!(text, ", first use of \"{}\"", m.shader);
        }
        add(SlowCauseKind::Shaders, &m.shader, shaders, text);
        let plain = |time: Usual, what: &str| format!("{} ms {what}, usually {} ms", Ms(time.ms), Ms(time.usual));
        if m.drawn.built > m.pipelines {
            // Built on other threads: drawing waited for them.
            let text = format!("{} ms drawing, waiting for new render pipelines", Ms(m.drawing.ms));
            add(SlowCauseKind::Shaders, &m.shader, m.drawing, text);
        } else if m.drawn.more_than(m.usually_drawn) {
            let mut text = plain(m.drawing, "drawing");
            if m.drawn.new_bytes > 256 * 1024 {
                let new = m.drawn.new_bytes as f32 / (1024.0 * 1024.0);
                let _ = write!(text, ", with {new:.1} MB of new textures and meshes");
            }
            add(SlowCauseKind::Drawing, "", m.drawing, text);
        } else {
            // The same picture as before takes as long as before: something
            // else had the processor or the graphics card.
            let text =
                plain(m.drawing, "drawing") + ", with no more to draw: the computer was busy with something else";
            add(SlowCauseKind::Waiting, "", m.drawing, text);
        }
        let engine = plain(m.engine, "in the engine, between the systems");
        add(SlowCauseKind::Engine, "", m.engine, engine);
        // The graphics card's times come back later, and not for every frame,
        // so this is only said when it is slow enough all the time.
        match now.gpu_ms.filter(|gpu| *gpu >= m.waiting.ms / 2.0) {
            Some(gpu) => {
                let slowest = now.gpu_passes.iter().max_by(|a, b| a.ms.total_cmp(&b.ms));
                let mut text = format!("{} ms on the graphics card", Ms(gpu));
                if let Some(pass) = slowest {
                    let _ = write!(text, ", most of it in `{}`", pass.name);
                }
                add(SlowCauseKind::Gpu, slowest.map_or("", |p| p.name), m.waiting, text);
            }
            None => {
                let text = plain(m.waiting, "waiting for the screen or the system");
                add(SlowCauseKind::Waiting, "", m.waiting, text);
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let explained = found.first().is_some_and(|(most, _)| *most >= over / 2.0);
        // What a file brought is drawn for the first time in the same frame,
        // and that often takes longer than reading it.
        let drawn = |kind| matches!(kind, SlowCauseKind::Drawing | SlowCauseKind::Shaders);
        let file = found.iter().position(|(_, c)| c.kind == SlowCauseKind::Loading);
        match file.filter(|_| explained && drawn(found[0].1.kind)) {
            Some(file) => {
                found[..=file].rotate_right(1);
                found.truncate(2);
            }
            None => found.truncate(if explained { 1 } else { 3 }),
        }
        found.into_iter().map(|(_, cause)| cause).collect()
    }

    /// A game that is slow all the time has no slow frame. After ten seconds
    /// it says once what takes the time.
    fn low(&mut self, usual: f32, now: &Frame<'_>) -> Option<String> {
        if usual <= LOW_MS || self.low_said {
            self.low_since_ms = None;
            return None;
        }
        let since = *self.low_since_ms.get_or_insert(self.clock_ms);
        if self.clock_ms - since < LOW_FOR_MS {
            return None;
        }
        self.low_said = true;
        let m = &self.measured;
        let systems = m.systems.iter().zip(now.timings);
        let slowest = systems.max_by(|a, b| a.0.usual.total_cmp(&b.0.usual));
        let mut most = (m.drawing.usual, "drawing".to_owned(), SlowCauseKind::Drawing);
        if m.engine.usual > most.0 {
            most = (m.engine.usual, "in the engine".into(), SlowCauseKind::Engine);
        }
        if let Some((time, t)) = slowest
            && time.usual > most.0
        {
            let name = crate::diagnostics::short_name(t.name);
            most = (time.usual, format!("in `{name}`"), SlowCauseKind::System);
        }
        if m.waiting.usual > most.0 {
            // A frame limit, or a slow screen: nobody asked for more.
            let gpu = now.gpu_ms.filter(|gpu| *gpu >= usual / 2.0)?;
            most = (gpu, "on the graphics card".into(), SlowCauseKind::Gpu);
        }
        let mut text = format!(
            "{:.0} pictures a second: of the {} ms each one takes, {} ms are spent {}\n       {}",
            1000.0 / usual,
            Ms(usual),
            Ms(most.0),
            most.1,
            advice(most.2)
        );
        if most.2 != SlowCauseKind::Gpu && env!("PONKO_OPT_LEVEL") == "0" {
            text.push_str(
                "\n       The engine was built without optimizing. In the game's Cargo.toml:\n       \
                 [profile.dev.package.\"*\"]\n       opt-level = 3",
            );
        }
        Some(text)
    }
}

/// Whether `call` writes a save, and doesn't read anything.
fn saves(call: &str) -> bool {
    call.starts_with("save")
}

fn loading_text(loads: &Loaded) -> String {
    let doing = if saves(loads.call) {
        "saving"
    } else if builds_shaders(loads.call) {
        "building the shader"
    } else {
        "loading"
    };
    let mut text = format!("{} ms {doing} ", Ms(loads.ms));
    let _ = match loads.count {
        1 => write!(text, "\"{}\"", loads.path),
        n => write!(
            text,
            "{n} files, the longest \"{}\" with {} ms",
            loads.path,
            Ms(loads.longest_ms)
        ),
    };
    let _ = write!(text, " ({}", loads.call);
    if let Some(system) = loads.system {
        let _ = write!(text, ", called in `{}`", crate::diagnostics::short_name(system));
    }
    text.push(')');
    text
}

/// What to do about it, in a line.
pub(crate) fn advice(kind: SlowCauseKind) -> &'static str {
    match kind {
        SlowCauseKind::Loading => {
            "Load it before it is needed: an asset group, or a loading screen (guide: Loading screens)"
        }
        SlowCauseKind::Saving => {
            "ctx.save_world and ctx.save_slot only copy the world here and write in the background; save_world_now waits \
             for the disk (guide: Saves and settings)"
        }
        SlowCauseKind::System => {
            "Spread the work over frames with ctx.time.turns(n), or do it ahead of time; profile_scope! shows which \
             part it is (guide: Performance and profiling)"
        }
        SlowCauseKind::Shaders => {
            "Build it while loading: ctx.gfx.warm_render_pipelines, once what the level shows is loaded (guide: Performance \
             and profiling)"
        }
        SlowCauseKind::Drawing => {
            "Many things appeared at once? Spawn them over a few frames (guide: Performance and profiling)"
        }
        SlowCauseKind::Engine => {
            "ctx.perf.record_trace shows the frame on a timeline (guide: Performance and profiling)"
        }
        SlowCauseKind::Gpu => "Draw fewer or smaller things, or cheaper shaders (guide: Performance and profiling)",
        SlowCauseKind::Waiting => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [&str; 2] = ["game::walk", "game::find_paths"];

    const SAME: Drawn = Drawn {
        built: 0,
        things: 40,
        new_bytes: 0,
    };

    /// Plays frames of 6 ms, and one in which `find_paths` takes `spike` ms.
    struct Play {
        slow: SlowFrames,
        said: Vec<String>,
        pending: f32,
        drawn: Drawn,
        drawing_ms: f32,
    }

    impl Play {
        fn new() -> Self {
            let mut slow = SlowFrames::default();
            slow.watch(true);
            let mut play = Self {
                slow,
                said: Vec::new(),
                pending: 6.0,
                drawn: SAME,
                drawing_ms: 1.0,
            };
            play.usual(400);
            play
        }

        fn usual(&mut self, frames: usize) {
            for _ in 0..frames {
                self.frame([1.0, 0.4], (0, 0.0), 1);
            }
        }

        /// A frame with 21 ms of drawing: what was said of it, and kept.
        fn slow_drawing(&mut self, drawn: Drawn) -> (Option<String>, SlowFrame) {
            (self.drawn, self.drawing_ms) = (drawn, 21.0);
            self.usual(1);
            (self.drawn, self.drawing_ms) = (SAME, 1.0);
            self.usual(20);
            let kept = self.slow.kept().back().expect("a slow frame").clone();
            (self.said.pop(), kept)
        }

        fn frame(&mut self, ms: [f32; 2], pipelines: (usize, f32), ticks: u32) {
            let timings = [0, 1].map(|i| SystemTiming {
                name: SYSTEMS[i],
                sim: true,
                last_ms: ms[i],
                avg_ms: 0.0,
            });
            let systems_ms = ms[0] + ms[1];
            let sample = FrameSample {
                frame_ms: self.pending,
                systems_ms,
                render_start_ms: systems_ms + 0.1,
                render_ms: 3.0 + self.drawing_ms + pipelines.1,
                wait_ms: 3.0,
                ..FrameSample::default()
            };
            self.pending = systems_ms + pipelines.1 + self.drawing_ms + 3.6;
            let now = Frame {
                timings: &timings,
                pipelines,
                drawn: self.drawn,
                gpu_passes: &[],
                gpu_ms: None,
                ticks,
            };
            self.said.extend(self.slow.end_frame(&sample, &now));
        }
    }

    #[test]
    fn a_smooth_game_says_nothing_and_a_slow_system_is_named_with_its_usual_time() {
        let mut play = Play::new();
        play.usual(6000);
        assert!(play.said.is_empty(), "{:?}", play.said);
        play.frame([1.0, 49.0], (0, 0.0), 1);
        // The ticks it left behind take long too.
        play.frame([30.0, 1.0], (0, 0.0), 5);
        play.usual(3);
        assert_eq!(play.said.len(), 1, "{:?}", play.said);
        assert!(
            play.said[0].contains("ms (usually 6 ms)\n       49 ms in `find_paths`, usually 0.4 ms\n"),
            "{}",
            play.said[0]
        );
        // The same again is only counted, until ten seconds are over.
        for _ in 0..3 {
            play.frame([1.0, 49.0], (0, 0.0), 1);
            play.usual(20);
        }
        assert_eq!(play.said.len(), 1);
        play.usual(2000);
        play.frame([1.0, 49.0], (0, 0.0), 1);
        play.usual(1);
        assert!(
            play.said[1].ends_with("3 more like this since the last one"),
            "{}",
            play.said[1]
        );
        assert_eq!(play.slow.kept().len(), 5);
    }

    #[test]
    fn a_file_is_named_with_its_call_and_system_and_its_time_is_not_the_systems() {
        let mut play = Play::new();
        in_system(Some((1, SYSTEMS[1])));
        {
            let _model = loading("load_mesh", "models/boss.glb");
            let _its_texture = loading("load_texture", "models/boss.png");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        in_system(None);
        play.frame([1.0, 21.0], (0, 0.0), 1);
        play.usual(1);
        assert!(
            play.said[0].contains("ms loading \"models/boss.glb\" (load_mesh, called in `find_paths`)"),
            "{}",
            play.said[0]
        );
    }

    #[test]
    fn a_shaders_first_use_is_named() {
        let mut play = Play::new();
        crate::render::pipeline_stats::shader_built("shaders/water.wgsl");
        play.frame([1.0, 0.4], (3, 64.0), 1);
        play.usual(1);
        let said = &play.said[0];
        let wanted = "64 ms building 3 render pipelines, first use of \"shaders/water.wgsl\"";
        assert!(said.contains(wanted), "{said}");
    }

    #[test]
    fn slow_drawing_is_only_said_when_there_was_more_to_draw() {
        let mut play = Play::new();
        let (said, kept) = play.slow_drawing(SAME);
        assert_eq!((said, kept.causes[0].kind), (None, SlowCauseKind::Waiting));
        assert!(kept.causes[0].text.contains("no more to draw"), "{kept}");
        // The next moment it is a system that has to wait.
        play.frame([1.0, 15.0], (0, 0.0), 1);
        play.usual(20);
        assert!(play.said.is_empty(), "{:?}", play.said);
        let (said, _) = play.slow_drawing(Drawn {
            new_bytes: 3 << 20,
            ..SAME
        });
        let said = said.expect("new things are the game's");
        assert!(said.contains("21 ms drawing, usually "), "{said}");
        assert!(said.contains(" ms, with 3.0 MB of new textures"), "{said}");
        let (said, _) = play.slow_drawing(Drawn { built: 2, ..SAME });
        let said = said.expect("so are shaders");
        let wanted = "21 ms drawing, waiting for new render pipelines";
        assert!(said.contains(wanted), "{said}");
    }

    #[test]
    fn a_file_comes_before_its_first_drawing() {
        let mut play = Play::new();
        {
            let _model = loading("load_mesh", "models/boss.glb");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        play.drawn.new_bytes = 20 << 20;
        play.drawing_ms = 80.0;
        play.usual(1);
        (play.drawn, play.drawing_ms) = (SAME, 1.0);
        play.usual(1);
        let causes = &play.slow.kept()[0].causes;
        let kinds: Vec<_> = causes.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [SlowCauseKind::Loading, SlowCauseKind::Drawing]);
        assert!(play.said[0].contains("Load it before it is needed"), "{}", play.said[0]);
    }

    #[test]
    fn a_save_that_takes_long_is_no_loading() {
        let mut play = Play::new();
        in_system(Some((1, SYSTEMS[1])));
        {
            let _save = loading("save_world_now", "run1");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        in_system(None);
        play.frame([1.0, 21.0], (0, 0.0), 1);
        play.usual(1);
        assert_eq!(play.slow.kept()[0].causes[0].kind, SlowCauseKind::Saving);
        let said = &play.said[0];
        assert!(said.contains("ms saving \"run1\" (save_world_now"), "{said}");
        assert!(
            said.contains("write in the background") && !said.contains("Load it"),
            "{said}"
        );
    }

    #[test]
    fn a_shader_that_a_system_compiles_is_named() {
        let mut play = Play::new();
        in_system(Some((1, SYSTEMS[1])));
        {
            let _shader = loading("create_shader", "tiles");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        in_system(None);
        play.frame([1.0, 21.0], (0, 0.0), 1);
        play.usual(1);
        let said = &play.said[0];
        let wanted = "ms building the shader \"tiles\" (create_shader, called in `find_paths`)";
        assert!(said.contains(wanted), "{said}");
    }

    #[test]
    fn a_game_that_is_slow_all_the_time_says_so_once() {
        let mut play = Play::new();
        for _ in 0..1000 {
            play.frame([1.0, 45.0], (0, 0.0), 1);
        }
        assert_eq!(
            play.said.len(),
            2,
            "the first slow one, then the average: {:?}",
            play.said
        );
        assert!(play.said[1].contains("pictures a second"), "{}", play.said[1]);
        assert!(play.said[1].contains("spent in `find_paths`"), "{}", play.said[1]);
    }

    /// Far below 1 % of a frame at 60 pictures a second, which is 0.16 ms.
    #[test]
    fn watching_a_hundred_systems_costs_little() {
        let mut slow = SlowFrames::default();
        slow.watch(true);
        let timings: Vec<_> = (0..100)
            .map(|_| SystemTiming {
                name: SYSTEMS[0],
                sim: false,
                last_ms: 0.1,
                avg_ms: 0.1,
            })
            .collect();
        let sample = FrameSample {
            frame_ms: 16.0,
            ..FrameSample::default()
        };
        let frames = 5000;
        let start = Instant::now();
        for _ in 0..frames {
            for (i, t) in timings.iter().enumerate() {
                in_system(Some((i, t.name)));
            }
            in_system(None);
            let now = Frame {
                timings: &timings,
                pipelines: (0, 0.0),
                drawn: SAME,
                gpu_passes: &[],
                gpu_ms: None,
                ticks: 1,
            };
            assert!(slow.end_frame(&sample, &now).is_none(), "a smooth game says nothing");
        }
        let each_ms = start.elapsed().as_secs_f32() * 1000.0 / frames as f32;
        println!("{each_ms} ms a frame");
        assert!(each_ms < 0.16, "{each_ms} ms a frame");
    }
}
