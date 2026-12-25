//! Builds the project and runs its game, as a process of its own: a crash
//! of the game never takes the editor with it, and the game is exactly the
//! one players get.
//!
//! Building and playing are apart. The project is built in the background
//! whenever its code changes, so that Play mostly starts at once, and the
//! games that run go on until the new ones can start. A thread for the
//! build and one for each game do the waiting; the editor picks up what
//! they report once a frame ([`Runner::poll`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use ponko_cli::hot::{self, Hot, Ready};
use serde_json::{Value, json};

use crate::cargo::{self, About, Built, Handle, Missing, Outcome, Program, Said, Unknown};
use crate::manifest;
use crate::problems::{Panics, Problem};
use crate::remote::{PATIENCE, Remote, Silence};
use crate::running::Sight;

/// How a game is started.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// The level to start in; the game's own beginning without one.
    pub level: Option<String>,
    /// The folder with the levels that aren't saved.
    pub edits: Option<PathBuf>,
    /// How bad the connection between the players is, as `PONKO_NET_LINK`
    /// says it.
    pub link: Option<String>,
    /// The arguments of each player's game.
    pub players: Vec<String>,
    /// Where each of them is shown; windows of their own if it is empty.
    pub shown: Vec<String>,
}

/// A running game, as it last told us.
#[derive(Debug, Clone, Default)]
pub struct Game {
    /// Counted from 0.
    pub player: usize,
    pub connected: bool,
    pub paused: bool,
    pub fps: Option<f64>,
    pub entities: u64,
    /// How long it has played, in the game's own seconds.
    pub time: f64,
    /// It hasn't answered since.
    pub silent: Option<Instant>,
    /// The seconds it can go back to; none for one built with an older engine.
    pub past: Option<Past>,
}

/// The ticks a game keeps to go back to.
#[derive(Debug, Clone, PartialEq)]
pub struct Past {
    pub oldest: u64,
    /// What was reached before going back.
    pub newest: u64,
    pub now: u64,
    /// How long a tick is.
    pub seconds: f64,
    /// Why there are none.
    pub problem: Option<String>,
    /// The game's resources that keep their values.
    pub left_out: Vec<String>,
}

impl Past {
    fn of(info: &Value) -> Option<Self> {
        let (now, past) = (info["tick"].as_u64()?, &info["rewind"]);
        past.is_object().then(|| Self {
            oldest: past["oldest"].as_u64().unwrap_or(now),
            newest: past["newest"].as_u64().unwrap_or(now),
            now,
            seconds: info["fixed_dt"].as_f64().unwrap_or(1.0 / 60.0),
            problem: past["problem"].as_str().map(str::to_string),
            left_out: past["left_out"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| Some(name.as_str()?.to_string()))
                .collect(),
        })
    }
}

/// How many seconds a game keeps for the editor.
const PAST_SECONDS: f32 = 10.0;

/// Cargo at work.
#[derive(Debug, Clone)]
pub struct Building {
    pub since: Instant,
    /// Parts done of all, once cargo knows.
    pub parts: Option<(usize, usize)>,
    /// What is being compiled.
    pub now: String,
    /// Another cargo builds in the same folder.
    pub waiting: bool,
}

impl Building {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            parts: None,
            now: String::new(),
            waiting: false,
        }
    }
}

/// What the runner reports.
pub enum Event {
    BuildStarted,
    BuildLine(String),
    Problem(Problem),
    BuildFailed {
        wanted: bool,
    },
    Built,
    Missing(Missing),
    /// The list of `ponko::reflect::component_list`.
    Components(Value),
    GameStarted,
    /// A game that somebody else started can be looked into; its name.
    Attached(String),
    GameLine(usize, String),
    /// What `live.look` answered to a player's [`Sight`].
    Looked(usize, Value),
    /// The game's systems with their times in ms.
    Times(usize, Value),
    /// What its menus were given, as `ui.values` says it.
    MenuValues(Value),
    /// A change of the running game that it refused, and why.
    Refused(String),
    /// A game is over; why, unless it went well.
    Ended(Option<Crash>),
    /// Something the editor needed couldn't be done.
    Trouble(String),
    /// The project's code or its manifest has changed on disk.
    CodeChanged,
    /// Changing code needs a helper that isn't there: [`hot::install`].
    WantsHelper,
    /// New code runs in the game; the milliseconds since it was saved, and
    /// the functions that ran at its start and won't again.
    Patched(u128, Vec<String>),
    /// A change can't go into the running game, and why; it is built anew.
    NeedsRestart(String),
    /// What was built for that is there: the game can start again.
    CanRestart,
}

/// A game that didn't end well.
#[derive(Debug, Clone)]
pub struct Crash {
    pub player: usize,
    /// What happened, in a sentence.
    pub text: String,
    pub panic: Option<Problem>,
}

enum Report {
    About(Result<About, Unknown>),
    Said(u64, Said),
    Done(u64, Result<Outcome, String>),
    Components(Value),
    Line(u64, String),
    Info(u64, Game),
    Looked(u64, Value),
    Times(u64, Value),
    MenuValues(u64, Value),
    Refused(u64, String),
    Ended(u64, Option<Crash>),
    CodeChanged,
    /// What [`Hot`] says, by the id of the [`Changing`].
    Hot(u64, hot::Said),
}

enum Order {
    Call(&'static str, Value),
    Quit,
}

struct Job {
    id: u64,
    handle: Handle,
    state: Building,
}

struct Running {
    id: u64,
    game: Game,
    orders: Sender<Order>,
    sight: Arc<Mutex<Option<Sight>>>,
    handle: Handle,
    /// It was asked to end.
    leaving: bool,
    /// Its name, if somebody else started it.
    elsewhere: Option<String>,
}

/// The building of a game whose code can change while it runs.
struct Changing {
    id: u64,
    hot: Hot,
    program: Program,
    state: Building,
    /// The program, until a game was started from it: one that starts later
    /// would lack what was changed since.
    ready: Option<Ready>,
}

/// What belongs to the open project.
struct Open {
    root: PathBuf,
    about: Option<About>,
    asking: Handle,
    /// Lives as long as the project is open; ends the watching thread.
    _alive: Arc<()>,
}

pub struct Runner {
    ctx: egui::Context,
    send: Sender<Report>,
    reports: Receiver<Report>,
    open: Option<Open>,
    job: Option<Job>,
    games: Vec<Running>,
    /// The program as last built, per name.
    built: HashMap<String, Built>,
    /// For the next [`poll`](Self::poll).
    events: Vec<Event>,
    /// To start as soon as it can be.
    next: Option<Plan>,
    /// To build as soon as cargo has said what there is.
    asked: bool,
    /// When the last build was done.
    ended: Option<SystemTime>,
    /// The code changed during the last build, which was done again for it.
    repeated: bool,
    /// The last build didn't work, so what is built is old.
    failed: bool,
    missing: Option<Missing>,
    /// The program whose components were read last, by the time it was made.
    read: Option<SystemTime>,
    /// Its name, if the person chose one.
    pub program: Option<String>,
    /// How long building everything took last, and how many parts it had.
    pub last_build: Option<Duration>,
    /// Set for the games' processes, on top of the editor's own.
    pub extra_env: Vec<(String, String)>,
    /// Whether changed code goes into the running game.
    pub changes_code: bool,
    changing: Option<Changing>,
}

fn id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Runner {
    pub fn new(ctx: &egui::Context) -> Self {
        let (send, reports) = channel();
        Self {
            ctx: ctx.clone(),
            send,
            reports,
            open: None,
            job: None,
            games: Vec::new(),
            built: HashMap::new(),
            events: Vec::new(),
            next: None,
            asked: false,
            ended: None,
            repeated: false,
            failed: false,
            missing: None,
            read: None,
            program: None,
            last_build: None,
            extra_env: Vec::new(),
            changes_code: false,
            changing: None,
        }
    }

    // What goes on -----------------------------------------------------

    /// Whether a game runs, or one is about to.
    pub fn is_playing(&self) -> bool {
        !self.games.is_empty() || self.next.is_some()
    }

    pub fn building(&self) -> Option<&Building> {
        let hot = self
            .changing
            .as_ref()
            .filter(|c| c.ready.is_none() && self.next.is_some());
        hot.map(|c| &c.state).or(self.job.as_ref().map(|job| &job.state))
    }

    /// Whether the running game takes changed code.
    pub fn takes_code(&self) -> bool {
        self.changing.is_some() && !self.games.is_empty()
    }

    /// Whether Play was asked for and waits for the build.
    pub fn is_waiting(&self) -> bool {
        self.next.is_some()
    }

    /// The games that run, those that are ending left out.
    pub fn games(&self) -> impl Iterator<Item = &Game> {
        self.games.iter().filter(|r| !r.leaving).map(|r| &r.game)
    }

    /// The first player's game.
    pub fn game(&self) -> Option<&Game> {
        self.games().next()
    }

    /// Whether the code as it is doesn't build, but did before.
    pub fn has_old(&self) -> bool {
        self.failed
            && self
                .chosen()
                .is_some_and(|p| self.built.get(&p.name).is_some_and(|b| b.file.is_file()))
    }

    pub fn programs(&self) -> &[Program] {
        self.open
            .as_ref()
            .and_then(|o| o.about.as_ref())
            .map_or(&[], |a| &a.programs)
    }

    /// The program Play starts.
    pub fn chosen(&self) -> Option<&Program> {
        let programs = self.programs();
        let named = programs.iter().find(|p| Some(&p.name) == self.program.as_ref());
        named.or(programs.first())
    }

    // What to do -------------------------------------------------------

    /// Turns to the project in `root`; `watch` tells when its code changes.
    pub fn open(&mut self, root: &Path, watch: bool) {
        self.close();
        let alive = Arc::new(());
        if watch {
            self.watch(root, Arc::downgrade(&alive));
        }
        self.open = Some(Open {
            root: root.to_path_buf(),
            about: None,
            asking: Handle::default(),
            _alive: alive,
        });
        self.ask();
    }

    /// Asks cargo again which programs there are.
    fn ask(&mut self) {
        let Some(open) = &mut self.open else { return };
        open.asking.stop();
        open.asking = Handle::default();
        let (root, handle, send, ctx) = (
            open.root.clone(),
            open.asking.clone(),
            self.send.clone(),
            self.ctx.clone(),
        );
        spawn("cargo metadata", move || {
            let about = cargo::about(&root, &handle);
            if !handle.is_stopped() {
                let _ = send.send(Report::About(about));
                ctx.request_repaint();
            }
        });
    }

    /// Ends everything of the open project.
    pub fn close(&mut self) {
        self.stop_build();
        self.changing = None;
        if let Some(open) = self.open.take() {
            open.asking.stop();
        }
        for running in self.games.drain(..) {
            running.handle.stop();
        }
        self.built.clear();
        self.next = None;
        self.asked = false;
        self.failed = false;
        self.missing = None;
        self.read = None;
        self.program = None;
        self.last_build = None;
        // What the old threads still say is about nothing here.
        let (send, reports) = channel();
        (self.send, self.reports) = (send, reports);
    }

    /// Starts the game, after a build if anything changed since the last.
    /// Games that run end when the new ones can start.
    pub fn play(&mut self, plan: Plan) {
        self.repeated = false;
        self.next = Some(plan);
        if self.changes_code {
            self.play_changing();
            return;
        }
        self.changing = None;
        if self.job.is_none() {
            self.go_on();
        }
    }

    /// [`play`](Self::play), with a program that can be changed while it
    /// runs.
    fn play_changing(&mut self) {
        // Known as soon as cargo has said what there is.
        let Some((program, open)) = self.chosen().cloned().zip(self.open.as_ref()) else {
            return;
        };
        if let Some(changing) = self.changing.as_mut().filter(|c| c.program == program) {
            if changing.ready.is_some() {
                self.start_changing();
            } else if !self.games.is_empty() {
                changing.state = Building::new();
                changing.hot.again();
            }
            return;
        }
        self.changing = None;
        let path = cargo::search_path();
        let Some(dx) = hot::find(path) else {
            self.next = None;
            self.events.push(Event::WantsHelper);
            return;
        };
        let wanted = hot::Wanted {
            root: open.root.clone(),
            package: Some(program.package.clone()),
            program: Some(program.name.clone()),
            example: program.example,
            features: program.features.clone(),
            dx,
            path: std::env::join_paths(path).ok(),
        };
        let (id, send, ctx) = (id(), self.send.clone(), self.ctx.clone());
        let started = Hot::start(wanted, move |said| {
            // Nobody listens any more once the project is closed.
            if send.send(Report::Hot(id, said)).is_ok() {
                ctx.request_repaint();
            }
        });
        match started {
            Ok(hot) => {
                self.changing = Some(Changing {
                    id,
                    hot,
                    program,
                    state: Building::new(),
                    ready: None,
                });
            }
            Err(e) => {
                self.next = None;
                self.events
                    .push(Event::Trouble(format!("Changed code can't go into the game: {e}")));
            }
        }
    }

    fn start_changing(&mut self) {
        self.failed = false;
        self.quit();
        self.start_games();
    }

    fn take_changing(&mut self, said: hot::Said) {
        let Some(changing) = &mut self.changing else { return };
        match said {
            hot::Said::Progress(done, all, now) => {
                changing.state.parts = Some((done, all));
                changing.state.now = now;
            }
            hot::Said::Line(line) => self.events.push(Event::BuildLine(line)),
            hot::Said::Ready(ready) => {
                changing.ready = Some(ready);
                if self.next.is_some() {
                    self.start_changing();
                } else if !self.games.is_empty() {
                    self.events.push(Event::CanRestart);
                }
            }
            hot::Said::Patched(took, ran_already) => {
                self.events.push(Event::Patched(took.as_millis(), ran_already));
            }
            hot::Said::Restart(why) => {
                changing.state = Building::new();
                self.events.push(Event::NeedsRestart(why));
            }
            // An ordinary build says what is wrong, with the places.
            hot::Said::Failed => {
                self.next = None;
                self.build();
            }
            hot::Said::Over(why) => {
                self.changing = None;
                self.next = None;
                self.events
                    .push(Event::Trouble(format!("Changed code can't go into the game: {why}")));
            }
        }
    }

    /// Starts the last program that was built although the code has changed.
    pub fn play_old(&mut self, plan: Plan) {
        self.stop_build();
        self.next = Some(plan);
        self.quit();
        self.start_games();
    }

    /// Builds in the background, if there is anything to build.
    pub fn build(&mut self) {
        if self.job.is_none() && !self.current().is_some_and(Built::is_current) {
            self.start_build();
        }
    }

    /// [`build`](Self::build) before anybody asks: not on battery, and not
    /// while something is missing for it.
    pub fn build_ahead(&mut self) {
        // What the last build wrote itself is no reason for another.
        let own = |end: SystemTime| self.current().and_then(Built::newest).is_some_and(|t| t <= end);
        if self.repeated && self.ended.is_some_and(own) {
            return;
        }
        // The change goes into the game; both at once would only take longer.
        if self.takes_code() {
            return;
        }
        let about = self.open.as_ref().and_then(|o| o.about.as_ref());
        if about.is_some_and(|about| !about.on_battery) {
            self.build();
        }
    }

    /// Looks into the game that says in `file` how it is reached. Whether it
    /// could: not while another one runs.
    pub fn attach(&mut self, file: &Path, name: &str) -> bool {
        if self.is_playing() {
            return false;
        }
        let (id, handle) = (id(), Handle::default());
        let (orders, inbox) = channel();
        let sight = Arc::default();
        let worker = Worker {
            sight: Arc::clone(&sight),
            id,
            player: 0,
            root: PathBuf::new(),
            run: PathBuf::new(),
            send: self.send.clone(),
            ctx: self.ctx.clone(),
            handle: handle.clone(),
            elsewhere: Some(file.to_path_buf()),
        };
        spawn("game", move || {
            worker.stay(&inbox);
            worker.tell(Report::Ended(worker.id, None));
        });
        self.games.push(Running {
            id,
            game: Game::default(),
            orders,
            sight,
            handle,
            leaving: false,
            elsewhere: Some(name.to_string()),
        });
        self.events.push(Event::Attached(name.to_string()));
        true
    }

    /// The name of the game that is looked into, if somebody else started it.
    pub fn attached(&self) -> Option<&str> {
        let mut games = self.games.iter().filter(|r| !r.leaving);
        games.find_map(|r| r.elsewhere.as_deref())
    }

    /// Ends the games, and the wait for a new one. One that somebody else
    /// started goes on by itself.
    pub fn stop(&mut self) {
        // A build that only Play asked for goes on: it is needed next time.
        self.next = None;
        self.changing = None;
        self.quit();
    }

    pub fn stop_build(&mut self) {
        if let Some(job) = self.job.take() {
            job.handle.stop();
        }
    }

    pub fn toggle_pause(&mut self) {
        self.pause(!self.game().is_some_and(|g| g.paused));
    }

    pub fn pause(&mut self, pause: bool) {
        for running in &mut self.games {
            running.game.paused = pause;
            let method = if pause { "sim.pause" } else { "sim.resume" };
            let _ = running.orders.send(Order::Call(method, json!({})));
        }
    }

    pub fn step(&self) {
        for running in &self.games {
            // The game may have ended this moment.
            let _ = running.orders.send(Order::Call("sim.step", json!({ "ticks": 1 })));
        }
    }

    /// Takes the games to the state before `tick`, back or forth.
    pub fn go_to(&mut self, tick: u64) {
        for running in &mut self.games {
            if let Some(past) = &mut running.game.past {
                past.now = tick.clamp(past.oldest, past.newest);
            }
            let _ = running.orders.send(Order::Call("sim.rewind", json!({ "tick": tick })));
        }
    }

    pub fn step_back(&mut self) {
        let now = self.game().and_then(|g| g.past.as_ref()).map(|past| past.now);
        if let Some(now) = now {
            self.go_to(now.saturating_sub(1));
        }
    }

    /// Has the game of `player` say what `sight` is for, over and over, and
    /// that of nobody else.
    pub fn watch_game(&self, player: usize, sight: &Sight) {
        for running in &self.games {
            let wanted = (running.game.player == player).then_some(sight);
            let mut now = running.sight.lock().unwrap_or_else(PoisonError::into_inner);
            if now.as_ref() != wanted {
                *now = wanted.cloned();
            }
        }
    }

    /// Asks something of the game of `player`; what it refuses comes back as
    /// an [`Event`].
    pub fn call(&self, player: usize, method: &'static str, params: Value) {
        if let Some(running) = self.games.iter().find(|r| r.game.player == player) {
            // The game may have ended this moment.
            let _ = running.orders.send(Order::Call(method, params));
        }
    }

    // How --------------------------------------------------------------

    fn current(&self) -> Option<&Built> {
        self.built.get(&self.chosen()?.name)
    }

    /// Brings the wait for Play one step on: build, or start.
    fn go_on(&mut self) {
        if self.next.is_none() {
            return;
        }
        if self.current().is_some_and(Built::is_current) {
            self.failed = false;
            self.quit();
            self.start_games();
        } else {
            self.start_build();
        }
    }

    fn start_build(&mut self) {
        let Some(open) = &self.open else { return };
        // Without the list of programs it starts when that comes.
        let Some((base, program)) = open
            .about
            .as_ref()
            .and_then(|a| Some((a.base.clone(), self.chosen()?.clone())))
        else {
            self.asked = true;
            if self.missing.is_some() {
                self.ask();
            }
            return;
        };
        self.events.push(Event::BuildStarted);
        let (id, handle) = (id(), Handle::default());
        let (root, send, ctx, mine) = (open.root.clone(), self.send.clone(), self.ctx.clone(), handle.clone());
        self.job = Some(Job {
            id,
            handle,
            state: Building::new(),
        });
        let read = self.read;
        spawn("build", move || {
            let tell = |report| {
                let _ = send.send(report);
                ctx.request_repaint();
            };
            let outcome = cargo::build(&root, &base, &program, &mine, &|said| tell(Report::Said(id, said)));
            let file = match &outcome {
                Ok(Outcome::Built(built)) => Some((built.file.clone(), built.libraries.clone())),
                _ => None,
            };
            tell(Report::Done(id, outcome));
            // After the game may have started: nobody waits for this.
            if let Some((file, libraries)) = file
                && (read.is_none() || made(&file) != read)
                && let Some(list) = components(&root, &file, &libraries)
            {
                tell(Report::Components(list));
            }
        });
    }

    /// Writes down which programs there are, so that the last one that could
    /// be built is still known when the editor starts again.
    fn remember(&self) {
        let Some(open) = &self.open else { return };
        let programs = self.built.iter().map(|(name, b)| (name, (&b.file, &b.libraries)));
        let files: HashMap<_, _> = programs.collect();
        // Without it only that is lost.
        let _ = crate::settings::write_file(&open.root.join(PROGRAMS), &json!(files).to_string());
    }

    fn quit(&mut self) {
        for running in &mut self.games {
            if !running.leaving {
                running.leaving = true;
                let _ = running.orders.send(Order::Quit);
            }
        }
    }

    /// Starts the games that wait, once the old ones are gone: two at a
    /// time would fight over a server's port or a saved game.
    fn start_games(&mut self) {
        if !self.games.is_empty() {
            return;
        }
        let Some(open) = &self.open else { return };
        let root = open.root.clone();
        let built = self.current().map(|b| (b.file.clone(), b.libraries.clone()));
        let (file, libraries, envs) = if let Some(changing) = &mut self.changing {
            let Some(ready) = changing.ready.take() else { return };
            (ready.file, built.map(|b| b.1).unwrap_or_default(), ready.envs)
        } else if let Some((file, libraries)) = built {
            (file, libraries, Vec::new())
        } else {
            return;
        };
        let Some(plan) = self.next.take() else { return };
        self.events.push(Event::GameStarted);
        for (player, args) in plan.players.iter().enumerate() {
            let folder = root.join(format!("target/ponko-editor/player-{}", player + 1));
            let mut command = game(&root, &file, &libraries);
            command.args(words(args)).envs(envs.iter().cloned());
            command
                .env("PONKO_CONTROL", "1")
                .env("PONKO_INSTANCES_DIR", folder.join("run"));
            // How the editor itself was started is not about the game.
            command.env_remove("PONKO_LAUNCH_ID");
            command.env("PONKO_PLAY_KEYS", "1").env("PONKO_END_WITH_STDIN", "1");
            // The Log sorts what the engine says by how bad it is.
            command.env("PONKO_MESSAGE_LEVELS", "1");
            if let Some(link) = &plan.link {
                command.env("PONKO_NET_LINK", link);
            }
            if let Some(level) = &plan.level {
                command.env("PONKO_LEVEL", level);
            }
            if let Some(edits) = &plan.edits {
                command.env("PONKO_EDITS", edits);
            }
            if let Some(by) = plan.shown.get(player) {
                command.env(crate::game_view::BY, by);
            } else if plan.players.len() > 1 {
                command.env("PONKO_WINDOW_PLACE", format!("{}/{}", player + 1, plan.players.len()));
            }
            // Each has its own settings and saved games.
            if player > 0 {
                command.env("PONKO_DATA_DIR", folder.join("data"));
            }
            command.envs(self.extra_env.iter().map(|(k, v)| (k, v)));
            let (id, handle) = (id(), Handle::default());
            let (orders, inbox) = channel();
            let sight = Arc::default();
            let worker = Worker {
                sight: Arc::clone(&sight),
                id,
                player,
                root: root.clone(),
                run: folder.join("run"),
                send: self.send.clone(),
                ctx: self.ctx.clone(),
                handle: handle.clone(),
                elsewhere: None,
            };
            spawn("game", move || worker.play(command, &inbox));
            self.games.push(Running {
                id,
                game: Game {
                    player,
                    ..Game::default()
                },
                orders,
                sight,
                handle,
                leaving: false,
                elsewhere: None,
            });
        }
    }

    /// Looks for changes of the code until the project is closed.
    fn watch(&self, root: &Path, alive: Weak<()>) {
        let (root, send, ctx) = (root.to_path_buf(), self.send.clone(), self.ctx.clone());
        spawn("code", move || {
            let look = || {
                let mut files = manifest::sources(&root);
                files.extend(["Cargo.toml", "Cargo.lock", "build.rs", ".cargo/config.toml"].map(|f| root.join(f)));
                let times: Vec<_> = files.into_iter().filter_map(|f| Some((made(&f)?, f))).collect();
                times
            };
            let mut known = look();
            let mut changed = false;
            while alive.strong_count() > 0 {
                std::thread::sleep(Duration::from_millis(700));
                let now = look();
                // Told once things are still again: a save of many files is
                // one change.
                if now != known {
                    known = now;
                    changed = true;
                } else if std::mem::take(&mut changed) {
                    if send.send(Report::CodeChanged).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
    }

    /// The reports since the last call, with the state brought up to date.
    pub fn poll(&mut self) -> Vec<Event> {
        let reports: Vec<Report> = self.reports.try_iter().collect();
        for report in reports {
            self.take(report);
        }
        std::mem::take(&mut self.events)
    }

    fn take(&mut self, report: Report) {
        match report {
            Report::About(Ok(about)) => {
                self.missing = None;
                if about.programs.is_empty() {
                    self.next = None;
                    self.events.push(Event::Trouble(
                        "The project has no program to run: it needs a src/main.rs.".into(),
                    ));
                }
                if let Some(open) = &mut self.open {
                    for (name, (file, libraries)) in programs_before(&open.root) {
                        let old = || Built::old(file, libraries);
                        self.built.entry(name).or_insert_with(old);
                    }
                    open.about = Some(about);
                }
                if self.next.is_some() && self.changes_code {
                    if self.changing.is_none() {
                        self.play_changing();
                    }
                } else if self.job.is_none() {
                    if self.next.is_some() {
                        self.go_on();
                    } else if std::mem::take(&mut self.asked) {
                        self.start_build();
                    }
                }
                self.events.push(Event::CodeChanged);
            }
            Report::About(Err(why)) => {
                match why {
                    Unknown::Missing(missing) => {
                        self.missing = Some(missing);
                        self.events.push(Event::Missing(missing));
                    }
                    Unknown::Problem(problem) => {
                        self.events.push(Event::BuildStarted);
                        self.events.push(Event::Problem(problem));
                        self.events.push(Event::BuildFailed {
                            wanted: self.next.is_some(),
                        });
                    }
                    Unknown::Stopped => {}
                }
                self.next = None;
            }
            Report::Said(id, said) => {
                let Some(job) = self.job.as_mut().filter(|job| job.id == id) else {
                    return;
                };
                match said {
                    Said::Line(line) => self.events.push(Event::BuildLine(line)),
                    Said::Problem(problem) => self.events.push(Event::Problem(problem)),
                    Said::Waiting => job.state.waiting = true,
                    Said::Progress(done, all, now) => {
                        job.state.waiting = false;
                        job.state.parts = Some((done, all));
                        job.state.now = now;
                    }
                }
            }
            Report::Done(id, outcome) => {
                let Some(job) = self.job.take_if(|job| job.id == id) else {
                    return;
                };
                self.done(outcome, job.state.since.elapsed());
            }
            Report::Components(list) => {
                self.read = self.current().and_then(|b| made(&b.file));
                self.events.push(Event::Components(list));
            }
            Report::Line(id, line) => {
                if let Some(running) = self.games.iter().find(|r| r.id == id) {
                    self.events.push(Event::GameLine(running.game.player, line));
                }
            }
            Report::Info(id, game) => {
                if let Some(running) = self.games.iter_mut().find(|r| r.id == id) {
                    running.game = game;
                }
            }
            Report::Looked(id, answer) => {
                self.events
                    .extend(self.player_of(id).map(|player| Event::Looked(player, answer)));
            }
            Report::Times(id, times) => {
                self.events
                    .extend(self.player_of(id).map(|player| Event::Times(player, times)));
            }
            Report::MenuValues(id, answer) => {
                self.events
                    .extend(self.player_of(id).map(|_| Event::MenuValues(answer)));
            }
            Report::Refused(id, why) => {
                self.events.extend(self.player_of(id).map(|_| Event::Refused(why)));
            }
            Report::Ended(id, crash) => {
                let Some(i) = self.games.iter().position(|r| r.id == id) else {
                    return;
                };
                let running = self.games.remove(i);
                let crash = crash.filter(|_| !running.leaving);
                self.events.push(Event::Ended(crash));
                let can = self.job.is_none() || self.changing.is_some();
                if self.games.is_empty() && self.next.is_some() && can {
                    self.start_games();
                } else if self.games.is_empty() && self.next.is_none() {
                    // Nothing is left to change.
                    self.changing = None;
                }
            }
            Report::Hot(id, said) => {
                if self.changing.as_ref().is_some_and(|c| c.id == id) {
                    self.take_changing(said);
                }
            }
            Report::CodeChanged => {
                let after = |end: SystemTime| self.current().and_then(Built::newest).is_none_or(|t| t > end);
                if self.job.is_none() && self.ended.is_none_or(after) {
                    self.repeated = false;
                }
                // There may be other programs now.
                self.ask();
            }
        }
    }

    fn player_of(&self, id: u64) -> Option<usize> {
        let running = self.games.iter().find(|r| r.id == id && !r.leaving);
        running.map(|r| r.game.player)
    }

    fn done(&mut self, outcome: Result<Outcome, String>, took: Duration) {
        // One that goes on beside a game that takes changed code is only for
        // what the compiler says.
        let wanted = self.next.is_some() && self.changing.is_none();
        self.failed = false;
        self.ended = Some(SystemTime::now());
        match outcome {
            Ok(Outcome::Built(built)) => {
                self.last_build = Some(took);
                let current = built.is_current();
                if let Some(name) = self.chosen().map(|p| p.name.clone()) {
                    self.built.insert(name, built);
                }
                self.remember();
                self.events.push(Event::Built);
                // Changed while it was built: once more, now with that. Only
                // once: the build itself may write one of its files.
                if !current && !std::mem::replace(&mut self.repeated, true) {
                    if wanted {
                        self.start_build();
                    } else {
                        self.build_ahead();
                    }
                } else if wanted {
                    self.quit();
                    self.start_games();
                }
            }
            Ok(Outcome::Failed) => {
                self.failed = true;
                self.next = None;
                self.events.push(Event::BuildFailed { wanted });
            }
            Ok(Outcome::Missing(missing)) => {
                self.missing = Some(missing);
                self.next = None;
                self.events.push(Event::Missing(missing));
            }
            Ok(Outcome::Stopped) => self.next = None,
            Err(problem) => {
                self.next = None;
                self.events.push(Event::Trouble(problem));
            }
        }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(work) {
        eprintln!("ponko editor: can't start a thread: {error}");
    }
}

/// Where [`Runner::remember`] writes.
const PROGRAMS: &str = "target/ponko-editor/programs.json";

fn programs_before(root: &Path) -> HashMap<String, (PathBuf, Vec<PathBuf>)> {
    let text = std::fs::read(root.join(PROGRAMS)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn made(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).ok()?.modified().ok()
}

/// The arguments in a line, as a shell splits it: `--name "Big Crab"`.
pub fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

fn game(root: &Path, program: &Path, libraries: &[PathBuf]) -> Command {
    let mut command = Command::new(program);
    cargo::cleaned(&mut command)
        .current_dir(root)
        // The engine finds the assets folder by it, as under `cargo run`.
        .env("CARGO_MANIFEST_DIR", root)
        // For the line of the game that a panic began in.
        .env("RUST_BACKTRACE", "1")
        .env_remove("PONKO_SMOKE");
    cargo::with_libraries(&mut command, libraries);
    command
}

/// Runs `program` just for the list of its components.
fn components(root: &Path, program: &Path, libraries: &[PathBuf]) -> Option<Value> {
    let file = root.join("target/ponko-editor/components.json");
    std::fs::create_dir_all(file.parent()?).ok()?;
    let _ = std::fs::remove_file(&file);
    let mut command = game(root, program, libraries);
    // An engine that doesn't know the first variable does a short run
    // without a window for the second.
    command
        .env("PONKO_COMPONENTS", &file)
        .env("PONKO_SMOKE", "1")
        .env("PONKO_MUTE", "1");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let start = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if start.elapsed() > Duration::from_secs(20) {
            // A setup that waits for something won't get it here.
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    serde_json::from_slice(&std::fs::read(&file).ok()?).ok()
}

/// How long a game may take to start before that is worth a word.
const SLOW: Duration = Duration::from_secs(8);

/// The thread that stays with a running game.
struct Worker {
    id: u64,
    player: usize,
    root: PathBuf,
    /// Where the game says how it is reached.
    run: PathBuf,
    send: Sender<Report>,
    ctx: egui::Context,
    handle: Handle,
    sight: Arc<Mutex<Option<Sight>>>,
    /// The file of a game that somebody else started.
    elsewhere: Option<PathBuf>,
}

impl Worker {
    fn tell(&self, report: Report) {
        // Nobody listens any more once the project is closed.
        if self.send.send(report).is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn play(&self, command: Command, inbox: &Receiver<Order>) {
        let crash = self.run(command, inbox).unwrap_or_else(|text| {
            Some(Crash {
                player: self.player,
                text,
                panic: None,
            })
        });
        self.tell(Report::Ended(self.id, crash));
    }

    fn run(&self, mut command: Command, inbox: &Receiver<Order>) -> Result<Option<Crash>, String> {
        let _ = std::fs::remove_dir_all(&self.run);
        std::fs::create_dir_all(&self.run).map_err(|e| format!("{}: {e}", self.run.display()))?;
        let pipes = self
            .handle
            .start(&mut command, Stdio::piped())
            .map_err(|e| format!("Can't start the game: {e}"))?;
        let Some((out, err)) = pipes else { return Ok(None) };
        let status = std::thread::scope(|scope| {
            scope.spawn(|| self.listen(out, |_| false));
            let mut panics = Panics::default();
            let panics = scope.spawn(move || {
                self.listen(err, |line| panics.read(line));
                panics
            });
            let status = self.stay(inbox);
            let panic = panics.join().ok().and_then(|mut p| p.take(&self.root));
            (status, panic)
        });
        let (status, panic) = status;
        if self.handle.is_stopped() || status == Some(0) {
            return Ok(None);
        }
        let text = match (&panic, status) {
            (Some(panic), _) => format!("The game panicked: {}", panic.title),
            (None, Some(code)) => format!("The game stopped with an error (code {code})."),
            (None, None) => "The game crashed without a message (it was killed, or a native library failed).".into(),
        };
        Ok(Some(Crash {
            player: self.player,
            text,
            panic,
        }))
    }

    /// Hands on every line of `pipe` that `kept` doesn't keep.
    fn listen(&self, pipe: impl std::io::Read, mut kept: impl FnMut(&str) -> bool) {
        use std::io::{BufRead, BufReader};
        for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches('\r');
            // Said because the editor asked for it, and only of use to it.
            let ours = line.starts_with("ponko: control endpoint on");
            if !kept(line) && !ours {
                self.tell(Report::Line(self.id, line.to_string()));
            }
        }
    }

    /// Asks how the game is and passes orders on, until it has ended.
    fn stay(&self, inbox: &Receiver<Order>) -> Option<i32> {
        let mut remote: Option<Remote> = None;
        let mut last = Game {
            player: self.player,
            ..Game::default()
        };
        let started = Instant::now();
        let mut leave: Option<Instant> = None;
        let mut asked = Asked::default();
        // Whether a game that isn't ours was paused before.
        let mut was_paused = None;
        // Whether it keeps its past for us alone.
        let mut keeps_past = None;
        loop {
            if self.elsewhere.is_none()
                && let Some(status) = self.handle.ended()
            {
                return status;
            }
            if leave.is_some_and(|since| since.elapsed() > PATIENCE) {
                self.handle.stop();
                return None;
            }
            if remote.is_none() {
                remote = match &self.elsewhere {
                    Some(file) => Remote::open(file),
                    None => Remote::find(&self.run),
                };
                if remote.is_none() && self.elsewhere.is_some() {
                    return Some(0);
                }
            }
            let ready = remote.is_some() && leave.is_none();
            let sight = self.sight.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let pause = match (&sight, ready) {
                (_, false) => 20,
                (Some(_), true) => 100,
                (None, true) => 250,
            };
            match inbox.recv_timeout(Duration::from_millis(pause)) {
                Ok(Order::Call(method, params)) => {
                    // All that has come, so that a drag doesn't lag behind.
                    self.order(&mut remote, method, &params);
                    let mut quit = false;
                    let orders: Vec<Order> = inbox.try_iter().collect();
                    let goes_to = |order: &Order| matches!(order, Order::Call("sim.rewind", _));
                    for (i, order) in orders.iter().enumerate() {
                        // Only where a drag through time has come to by now.
                        if goes_to(order) && orders.get(i + 1).is_some_and(goes_to) {
                            continue;
                        }
                        match order {
                            Order::Call(method, params) => self.order(&mut remote, method, params),
                            Order::Quit => quit = true,
                        }
                    }
                    asked = Asked::default();
                    if quit {
                        if self.elsewhere.is_some() {
                            self.let_go(remote, was_paused, keeps_past);
                            return Some(0);
                        }
                        leave = Some(Instant::now());
                        self.ask_to_quit(&mut remote);
                        continue;
                    }
                }
                Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) if self.elsewhere.is_some() => {
                    self.let_go(remote, was_paused, keeps_past);
                    return Some(0);
                }
                Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) if leave.is_none() => {
                    leave = Some(Instant::now());
                    self.ask_to_quit(&mut remote);
                    continue;
                }
                // Nothing waits then, and this loop mustn't spin.
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(20)),
                Ok(Order::Quit) | Err(RecvTimeoutError::Timeout) => {}
            }
            if leave.is_some() {
                continue;
            }
            if let (Some(sight), Some(remote)) = (&sight, &mut remote) {
                if let Ok(answer) = remote.call("live.look", &sight.look) {
                    self.tell(Report::Looked(self.id, answer));
                }
                if sight.times
                    && asked.is_due(1, 1000)
                    && let Ok(times) = remote.call("systems.timings", &json!({}))
                {
                    self.tell(Report::Times(self.id, times));
                }
            }
            if !asked.is_due(0, 240) {
                continue;
            }
            match remote.as_mut().map(|remote| remote.call("info", &json!({}))) {
                Some(Ok(info)) => {
                    last = Game {
                        player: self.player,
                        connected: true,
                        paused: info["paused"] == true,
                        fps: info["fps"].as_f64(),
                        entities: info["entities"].as_u64().unwrap_or(0),
                        time: info["sim_time"].as_f64().unwrap_or(0.0),
                        silent: None,
                        past: Past::of(&info),
                    };
                    if let (None, Some(remote)) = (keeps_past, &mut remote) {
                        let keep = info["rewind"].is_null();
                        keeps_past = Some(keep);
                        if keep {
                            // One of an older engine can't.
                            let _ = remote.call("sim.rewind", &json!({ "keep_seconds": PAST_SECONDS }));
                        }
                    }
                    was_paused.get_or_insert(last.paused);
                    self.tell(Report::Info(self.id, last.clone()));
                }
                Some(Err(Silence::Late)) => {
                    last.silent.get_or_insert_with(Instant::now);
                    self.tell(Report::Info(self.id, last.clone()));
                }
                Some(Err(Silence::Gone)) => remote = None,
                // It never got as far as its first frame.
                None if last.silent.is_none() && started.elapsed() > SLOW => {
                    last.silent = Some(started);
                    self.tell(Report::Info(self.id, last.clone()));
                }
                Some(Err(Silence::Refused(_))) | None => {}
            }
        }
    }

    fn order(&self, remote: &mut Option<Remote>, method: &str, params: &Value) {
        // A game that is ending answers no more.
        match remote.as_mut().map(|remote| remote.call(method, params)) {
            // What is gone from the game is seen there.
            Some(Err(Silence::Refused(why))) if !why.contains("does not exist") => {
                self.tell(Report::Refused(self.id, why));
            }
            Some(Ok(answer)) if method == "ui.values" => self.tell(Report::MenuValues(self.id, answer)),
            _ => {}
        }
    }

    /// Leaves a game as it was found: whoever plays it can't resume it.
    fn let_go(&self, remote: Option<Remote>, was_paused: Option<bool>, keeps_past: Option<bool>) {
        let Some(mut remote) = remote else { return };
        if keeps_past == Some(true) {
            let _ = remote.call("sim.rewind", &json!({ "keep_seconds": 0 }));
        }
        let _ = remote.call("live.look", &json!({ "pick": false }));
        if was_paused == Some(false) {
            let _ = remote.call("sim.resume", &json!({}));
        }
    }

    fn ask_to_quit(&self, remote: &mut Option<Remote>) {
        match remote {
            Some(remote) => {
                let _ = remote.call("game.quit", &json!({}));
            }
            // It can't be asked yet.
            None => self.handle.stop(),
        }
    }
}

/// When questions that come back were asked last.
#[derive(Default)]
struct Asked([Option<Instant>; 2]);

impl Asked {
    /// Whether question `i` is to be asked again after `ms`; from now on it
    /// counts as asked.
    fn is_due(&mut self, i: usize, ms: u64) -> bool {
        let due = self.0[i].is_none_or(|at| at.elapsed() >= Duration::from_millis(ms));
        if due {
            self.0[i] = Some(Instant::now());
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_split_as_in_a_shell() {
        assert_eq!(
            words(r#" --join  --name "Big Crab" '' "#),
            ["--join", "--name", "Big Crab", ""]
        );
    }
}
