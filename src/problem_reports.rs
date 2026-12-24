//! Problem reports: a player presses a key when something is wrong in the
//! game, writes a sentence about it, and gets one file that shows the
//! developer the moment: a picture, the world, the input before it, what the
//! game printed, and the machine.
//!
//! See [Problem reports](https://ponko.dev/guide/problem-reports.html) in the guide.
//!
//! **Maturity: experimental**, from the guide chapter `problem-reports.md`. Game: `ember_hop` (F8).
//! Tests: `tests/problem_reports.rs`. Platforms: macOS, headless and drawn without a window, and
//! Chromium (runs by hand). Graphics: Metal, WebGL2. Missing: runs on Windows and Linux, and in
//! other browsers.
//!
//! The engine sends nothing. The player sees what is in the file and leaves
//! out what they like; [`ProblemReports::send_button`] adds a button that
//! gives the file to the game's own code, when the player presses it.
//!
//! `ponko open-report <file>` starts the game where the report was made.

mod ask;
mod zip;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use web_time::{Instant, SystemTime, UNIX_EPOCH};

use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::input::Key;
use crate::render::Screenshot;

/// The folder of [`ctx.storage`](crate::ctx::Ctx::storage) the files go to.
pub const FOLDER: &str = "problem-reports";

/// The environment variable that opens a report when the game starts, which
/// `ponko open-report` sets. Debug builds only.
pub const ENV_OPEN: &str = "PONKO_OPEN_REPORT";

/// How much input is kept, in seconds: this much at least, up to twice as much.
pub const INPUT_SECONDS: u32 = 30;

/// How many of the lines the game printed last go into a file.
const LOG_LINES: usize = 1000;
/// The longer side of the picture, in pixels.
const PICTURE: u32 = 1280;
/// The engine can't read a frame back in a browser.
const PICTURES: bool = cfg!(not(target_arch = "wasm32"));
/// How many frames the picture may take.
const PICTURE_FRAMES: u32 = 10;
/// The most characters of the player's words.
const WORDS: usize = 2000;
const VERSION: u64 = 1;

type Opened = Arc<dyn Fn(&mut Ctx) + std::marker::Send + Sync>;
type Send = Arc<dyn Fn(&mut Ctx, &ProblemReport) + std::marker::Send + Sync>;

/// How the player reports a problem: the setting of
/// [`Game::problem_reports`](crate::game::Game::problem_reports).
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::problem_reports::ProblemReports;
/// let game = Game::new("Crab Quest", 1280, 720)
///     .app_id("crab-quest")
///     .problem_reports(ProblemReports::on_key(Key::F8));
/// ```
#[derive(Clone, Default)]
#[must_use]
pub struct ProblemReports {
    key: Option<Key>,
    game_version: Option<String>,
    send: Option<(String, Send)>,
    opened: Option<Opened>,
}

impl std::fmt::Debug for ProblemReports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProblemReports")
            .field("key", &self.key)
            .field("game_version", &self.game_version)
            .field("send_button", &self.send.as_ref().map(|s| &s.0))
            .field("when_opened", &self.opened.is_some())
            .finish()
    }
}

impl ProblemReports {
    /// The player reports a problem with `key`.
    pub fn on_key(key: Key) -> Self {
        Self {
            key: Some(key),
            ..Self::default()
        }
    }

    /// No key: only [`Ctx::report_problem`] opens it, for a button in the
    /// pause menu, which a controller and a finger can press too.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::problem_reports::ProblemReports;
    /// let game = Game::new("Crab Quest", 1280, 720).problem_reports(ProblemReports::from_the_menu());
    /// ```
    pub fn from_the_menu() -> Self {
        Self::default()
    }

    /// The game's version, usually `env!("CARGO_PKG_VERSION")`. Without it
    /// the file has the one of
    /// [`CrashReports::game_version`](crate::crash::CrashReports::game_version).
    pub fn game_version(mut self, version: impl Into<String>) -> Self {
        self.game_version = Some(version.into());
        self
    }

    /// A button beside the finished file with the text `label`, which hands
    /// the file to the game's code to send it: "Send to Crab Studio". The
    /// code runs when the player presses it and never otherwise, so the
    /// player was asked. The engine has no HTTP client; bring your own, and
    /// send from a thread.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::problem_reports::ProblemReports;
    /// let reports = ProblemReports::on_key(Key::F8).send_button("Send to Crab Studio", |_ctx, report| {
    ///     let file = report.bytes().to_vec();
    ///     std::thread::spawn(move || {
    ///         // Post `file` to your own server.
    /// #       let _ = file;
    ///     });
    /// });
    /// ```
    pub fn send_button(
        mut self,
        label: impl Into<String>,
        send: impl Fn(&mut Ctx, &ProblemReport) + std::marker::Send + Sync + 'static,
    ) -> Self {
        self.send = Some((label.into(), Arc::new(send)));
        self
    }

    /// What the game does after a [`load_world`](Ctx::load_world) of its own,
    /// such as making the level that its saves leave out: `ponko open-report`
    /// needs it too, when the world of the report is there.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::problem_reports::ProblemReports;
    /// fn put_the_level_around_it(ctx: &mut Ctx) {
    ///     // ctx.spawn_level(...), as after the game's own ctx.load_world(...)
    /// #   let _ = ctx;
    /// }
    /// let reports = ProblemReports::on_key(Key::F8).when_opened(put_the_level_around_it);
    /// ```
    pub fn when_opened(mut self, then: impl Fn(&mut Ctx) + std::marker::Send + Sync + 'static) -> Self {
        self.opened = Some(Arc::new(then));
        self
    }
}

/// A finished report: one zip file.
#[derive(Debug, Clone)]
pub struct ProblemReport {
    name: String,
    words: String,
    bytes: Vec<u8>,
    path: Option<PathBuf>,
}

impl ProblemReport {
    /// The file's name: `crab-quest-report-2026-12-23_14-03-07.zip`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the player wrote.
    #[must_use]
    pub fn words(&self) -> &str {
        &self.words
    }

    /// The zip file.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Where it was saved: `None` in a browser, which downloads it, and in a
    /// game without an [app id](crate::game::Game::app_id).
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
}

/// The moment a report is about, taken before the player is asked.
struct Moment {
    facts: Value,
    world: Result<Value, String>,
    input: Option<Value>,
    log: Option<Vec<String>>,
    /// The picture as a PNG.
    picture: Option<Vec<u8>>,
    /// The game ran, and the question paused it.
    paused: bool,
}

/// What of a moment the player lets into the file.
#[derive(Clone, Copy)]
struct Parts {
    picture: bool,
    world: bool,
    input: bool,
    log: bool,
}

enum Stage {
    Quiet,
    /// The next frame drawn is the picture; the number of frames waited.
    Picture(Box<Moment>, u32),
    Asking(Box<Moment>, ask::Question),
    Done(Box<ProblemReport>, bool, ask::Finished),
}

/// Reports for one run.
pub(crate) struct Running {
    config: Option<ProblemReports>,
    game: String,
    stage: Stage,
    asked: bool,
    /// A report to open, before the first frame.
    open: Option<PathBuf>,
    started: Instant,
    _logs: Option<crate::logs::Capture>,
}

pub(crate) fn start(config: Option<&ProblemReports>, version: Option<&str>, game: &str) -> Option<Box<Running>> {
    let open = if cfg!(debug_assertions) {
        std::env::var_os(ENV_OPEN).filter(|p| !p.is_empty()).map(PathBuf::from)
    } else {
        None
    };
    if config.is_none() && open.is_none() {
        return None;
    }
    let config = config.cloned().map(|mut config| {
        config.game_version = config.game_version.or_else(|| version.map(str::to_string));
        config
    });
    Some(Box::new(Running {
        _logs: config.as_ref().and_then(|_| crate::logs::Capture::start()),
        config,
        game: game.to_string(),
        stage: Stage::Quiet,
        asked: false,
        open,
        started: Instant::now(),
    }))
}

impl Ctx {
    /// Asks the player what is wrong and makes a [`ProblemReport`], as the
    /// key of [`Game::problem_reports`](crate::game::Game::problem_reports)
    /// does: for a "Report a problem" button in the pause menu. Does nothing
    /// in a game without that setting, or while the question is open.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn pause_menu(ctx: &mut Ctx, report: ponko::ui::UiId) {
    /// if ctx.ui.clicked(report) {
    ///     ctx.report_problem();
    /// }
    /// # }
    /// ```
    pub fn report_problem(&mut self) {
        if let Some(running) = &mut self.problems {
            running.asked = true;
        }
    }
}

/// Goes to the moment of the report `ponko open-report` names, before the
/// first frame's systems.
pub(crate) fn open_wanted(ctx: &mut Ctx) {
    let Some(running) = &mut ctx.problems else { return };
    let Some(path) = running.open.take() else { return };
    let opened = running.config.as_ref().and_then(|c| c.opened.clone());
    match open(ctx, &path, opened.as_ref()) {
        Ok(about) => ponko_base::say!(Info, "{about}"),
        Err(e) => ponko_base::say!(Error, "can't open the report: {e}"),
    }
}

/// Every frame, after the game's systems and before it is drawn, so the
/// picture and the world show the same moment.
pub(crate) fn follow(ctx: &mut Ctx) {
    let Some(mut running) = ctx.problems.take() else {
        return;
    };
    if running.config.is_some() {
        running.follow(ctx);
    }
    ctx.problems = Some(running);
}

impl Running {
    /// Whether the frame drawn now is to be kept.
    pub(crate) fn wants_picture(&self) -> bool {
        PICTURES && matches!(&self.stage, Stage::Picture(moment, _) if moment.picture.is_none())
    }

    pub(crate) fn picture(&mut self, shot: &Screenshot) {
        if let Stage::Picture(moment, _) = &mut self.stage {
            match crate::ctx::png_of(shot, PICTURE) {
                Ok(png) => moment.picture = Some(png),
                Err(e) => ponko_base::say!(Warn, "the picture of a problem report: {e}"),
            }
        }
    }

    fn follow(&mut self, ctx: &mut Ctx) {
        let rate = (1.0 / ctx.time.sim_dt().max(0.001)).round() as u64;
        let typing = ctx.ui.is_typing();
        ctx.input.keep_recent(u64::from(INPUT_SECONDS) * rate, typing);
        let Some(config) = &self.config else { return };
        ctx.input.followed = config.key;
        let asked = std::mem::take(&mut self.asked) | std::mem::take(&mut ctx.input.followed_pressed);
        self.stage = match std::mem::replace(&mut self.stage, Stage::Quiet) {
            Stage::Quiet if asked => Stage::Picture(Box::new(self.moment(ctx)), 0),
            Stage::Quiet => Stage::Quiet,
            Stage::Picture(moment, frames) => {
                let drawn = PICTURES && ctx.gfx.renderer.is_some();
                if drawn && moment.picture.is_none() && frames < PICTURE_FRAMES {
                    Stage::Picture(moment, frames + 1)
                } else {
                    let question = ask::Question::open(ctx, &moment);
                    Stage::Asking(moment, question)
                }
            }
            Stage::Asking(moment, question) => match question.answer(ctx) {
                ask::Answer::NotYet => Stage::Asking(moment, question),
                ask::Answer::Never => {
                    question.close(ctx);
                    go_on(ctx, moment.paused);
                    Stage::Quiet
                }
                ask::Answer::Report(words, parts) => {
                    question.close(ctx);
                    let paused = moment.paused;
                    let report = self.write(ctx, *moment, &words, parts);
                    let label = self.config.as_ref().and_then(|c| c.send.as_ref()).map(|s| s.0.as_str());
                    let finished = ask::Finished::open(ctx, &report, label);
                    Stage::Done(Box::new(report), paused, finished)
                }
            },
            Stage::Done(report, paused, finished) => {
                if finished.send(ctx)
                    && let Some((_, send)) = self.config.as_ref().and_then(|c| c.send.clone())
                {
                    send(ctx, &report);
                }
                if finished.over(ctx, &report) {
                    finished.close(ctx);
                    go_on(ctx, paused);
                    Stage::Quiet
                } else {
                    Stage::Done(report, paused, finished)
                }
            }
        };
    }

    fn moment(&self, ctx: &mut Ctx) -> Moment {
        let facts = crate::crash::facts(ctx);
        let gpu = facts
            .gpu
            .map(|g| json!({ "name": g.name, "api": g.backend, "driver": g.driver, "driver_info": g.driver_info }));
        let settings: serde_json::Map<String, Value> = facts
            .settings
            .into_iter()
            .map(|(name, value)| (name, value.into()))
            .collect();
        let version = self.config.as_ref().and_then(|c| c.game_version.clone());
        // A session goes on for the others, so it isn't paused here either.
        let paused = !ctx.time.paused_by_hand() && !ctx.session_active() && !ctx.net.replication.is_active();
        let moment = Moment {
            facts: json!({
                "format": "ponko-problem-report",
                "version": VERSION,
                "game": self.game,
                "game_version": version,
                "engine_version": env!("CARGO_PKG_VERSION"),
                "system": facts.os,
                "graphics_card": gpu,
                "settings": settings,
                "level": ctx.scene_file,
                "frames_per_second": ctx.time.fps().round(),
                "seconds_since_start": self.started.elapsed().as_secs(),
                "tick": ctx.time.sim_tick(),
            }),
            world: ctx.world_now().map_err(|e| e.to_string()),
            input: ctx.input.recent_input().map(|input| input.to_json()),
            log: crate::logs::last_lines(LOG_LINES),
            picture: None,
            paused,
        };
        if paused {
            ctx.time.pause();
        }
        moment
    }

    /// Makes the file, and saves it or lets the browser download it.
    fn write(&self, ctx: &mut Ctx, moment: Moment, words: &str, parts: Parts) -> ProblemReport {
        let paths = crate::crash::PathScrubber::for_game(ctx.storage.dir());
        let scrub = |mut value: Value| {
            scrub(&mut value, &|text| paths.scrub(text));
            pretty(&value)
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut facts = moment.facts;
        facts["words"] = words.into();
        facts["time"] = format!("{} UTC", crate::crash::utc(now, ' ', ':')).into();
        let mut files: Vec<(&str, Vec<u8>)> = Vec::new();
        let mut missing = Vec::new();
        match moment.world {
            Ok(world) if parts.world => files.push(("world.json", scrub(world))),
            Err(e) if parts.world => missing.push(format!("world.json: {e}")),
            _ => missing.push("world.json: the player left it out".into()),
        }
        for (name, bytes, wanted) in [
            ("input.json", moment.input.map(scrub), parts.input),
            ("screen.png", moment.picture, parts.picture),
            (
                "game.log",
                moment.log.map(|lines| paths.scrub(&lines.join("\n")).into_bytes()),
                parts.log,
            ),
        ] {
            match bytes {
                Some(bytes) if wanted => files.push((name, bytes)),
                Some(_) => missing.push(format!("{name}: the player left it out")),
                None => missing.push(format!("{name}: not kept here")),
            }
        }
        facts["missing"] = missing.into();
        files.insert(0, ("report.json", scrub(facts)));
        let bytes = zip::write(&files);
        let name = format!(
            "{}-report-{}.zip",
            file_name(&self.game),
            crate::crash::utc(now, '_', '-')
        );
        let mut path = None;
        if cfg!(target_arch = "wasm32") {
            download(&name, &bytes);
        } else {
            let file = format!("{FOLDER}/{name}");
            match ctx.storage.write(&file, &bytes) {
                Ok(()) => path = ctx.storage.dir().map(|dir| dir.join(&file)),
                Err(e) => ponko_base::say!(Error, "can't save the problem report: {e}"),
            }
        }
        ProblemReport {
            name,
            words: words.to_string(),
            bytes,
            path,
        }
    }
}

fn go_on(ctx: &mut Ctx, paused: bool) {
    if paused {
        ctx.time.resume();
    }
}

fn pretty(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).unwrap_or_default()
}

/// `text` for every text in `value`.
fn scrub(value: &mut Value, text: &dyn Fn(&str) -> String) {
    match value {
        Value::String(s) => *s = text(s),
        Value::Array(all) => all.iter_mut().for_each(|v| scrub(v, text)),
        Value::Object(all) => all.values_mut().for_each(|v| scrub(v, text)),
        _ => {}
    }
}

/// `Crab Quest!` → `crab-quest`.
fn file_name(game: &str) -> String {
    let name: String = game
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .take(60)
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join("-").to_lowercase();
    if name.is_empty() { "game".into() } else { name }
}

/// Goes to the moment of the report `path`, which may come from anyone.
fn open(ctx: &mut Ctx, path: &Path, opened: Option<&Opened>) -> Result<String, Error> {
    let files = zip::read(path)?;
    let json = |name: &str| -> Result<Option<Value>, Error> {
        let Some((_, bytes)) = files.iter().find(|f| f.0 == name) else {
            return Ok(None);
        };
        serde_json::from_slice(bytes)
            .map(Some)
            .map_err(|e| Error::from(e).context(name))
    };
    let facts = json("report.json")?.unwrap_or_default();
    if facts["format"] != "ponko-problem-report" || facts["version"] != VERSION {
        return Err(Error::new(
            ErrorKind::Invalid,
            "this isn't a problem report of this version of ponko",
        ));
    }
    let text = |key: &str| said(facts[key].as_str().unwrap_or("not known"));
    let mut about = format!(
        "a report of {} (version {}, {}), {}: {}",
        text("game"),
        text("game_version"),
        text("system"),
        text("time"),
        text("words"),
    );
    match json("world.json")? {
        Some(mut world) => {
            // Nothing in it may reach out of the game's own files.
            scrub(&mut world, &|text| {
                if leaves_the_game(text) {
                    String::new()
                } else {
                    text.to_string()
                }
            });
            ctx.go_to(&world)?;
            if let Some(opened) = opened {
                opened(ctx);
            }
        }
        None => about.push_str(" (it has no world, so the game starts as always)"),
    }
    Ok(about)
}

/// `text` for a terminal: a stranger's text could steer it.
fn said(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(WORDS).collect()
}

/// Whether `text` could name a file or a server outside of the game.
fn leaves_the_game(text: &str) -> bool {
    let text = text.trim_start();
    let drive = text.as_bytes().get(1) == Some(&b':') && matches!(text.as_bytes().get(2), Some(b'/' | b'\\'));
    text.starts_with(['/', '\\']) || drive || text.contains("://") || text.split(['/', '\\']).any(|part| part == "..")
}

#[cfg(all(target_arch = "wasm32", feature = "window"))]
fn download(name: &str, bytes: &[u8]) {
    use wasm_bindgen::JsCast;
    let offer = || -> Result<(), wasm_bindgen::JsValue> {
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let kind = web_sys::BlobPropertyBag::new();
        kind.set_type("application/zip");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &kind)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let document = web_sys::window().and_then(|w| w.document());
        let document = document.ok_or("the game doesn't run in a page")?;
        let link: web_sys::HtmlAnchorElement = document.create_element("a")?.dyn_into()?;
        link.set_href(&url);
        link.set_download(name);
        link.click();
        web_sys::Url::revoke_object_url(&url)
    };
    if let Err(e) = offer() {
        ponko_base::say!(Error, "the browser doesn't download the problem report: {e:?}");
    }
}

#[cfg(not(all(target_arch = "wasm32", feature = "window")))]
fn download(_: &str, _: &[u8]) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_from_a_stranger_names_no_file_outside_of_the_game() {
        for outside in [
            "/etc/passwd",
            "\\\\server\\x.png",
            "C:\\x.png",
            "a/../../b.png",
            "https://x/y.png",
        ] {
            assert!(leaves_the_game(outside), "{outside}");
        }
        for inside in ["levels/beach.json", "Who goes there?..", "", "3:15", "and/or"] {
            assert!(!leaves_the_game(inside), "{inside}");
        }
        assert_eq!(said("hello\u{1b}[2J\n"), "hello[2J");
        assert_eq!(file_name("Crab Quest: Tide!"), "crab-quest-tide");
    }
}
