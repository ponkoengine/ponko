//! Builds the project and runs its game, as a process of its own: a crash
//! of the game never takes the editor with it, and the game is exactly the
//! one players get. A thread per run does the waiting; the editor picks up
//! what it reports once a frame.
//!
//! The running game is reached through the engine's control endpoint
//! (`ponko::control`, the one `ponko-mcp` uses): JSON lines over a local
//! socket, whose address and token the game leaves in a folder only this
//! run knows.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};

use crate::log::Source;

/// What a build is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    /// Run the game, starting in this level.
    Play { level: Option<String> },
    /// Only ask it for its components.
    Components,
}

/// The running game, as it last told us.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Game {
    pub connected: bool,
    pub paused: bool,
    pub fps: Option<f64>,
    pub entities: u64,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Idle,
    /// Cargo is at work; the crate it finished last and how many so far.
    Building {
        purpose: Purpose,
        crates: usize,
        last: String,
    },
    Running(Game),
}

/// What a run reports.
pub enum Event {
    Line(Source, String),
    Crate(String),
    /// The build failed; the lines say why.
    BuildFailed,
    Started,
    Info(Game),
    /// The list of `ponko::reflect::component_list`.
    Components(Value),
    /// The game is over; how, unless it went well.
    Ended(Option<String>),
    /// Something the editor needed couldn't be done.
    Problem(String),
}

enum Order {
    Call(&'static str, Value),
}

/// The process to end when the run is stopped.
type Current = Arc<Mutex<Slot>>;

#[derive(Default)]
struct Slot {
    child: Option<Child>,
    stopped: bool,
}

struct Run {
    events: Receiver<Event>,
    orders: Sender<Order>,
    current: Current,
}

pub struct Runner {
    pub state: State,
    run: Option<Run>,
    started: Instant,
    /// Set for the game's process, on top of the editor's own.
    pub extra_env: Vec<(String, String)>,
}

impl Default for Runner {
    fn default() -> Self {
        Self {
            state: State::Idle,
            run: None,
            started: Instant::now(),
            extra_env: Vec::new(),
        }
    }
}

impl Runner {
    pub fn is_busy(&self) -> bool {
        self.state != State::Idle
    }

    pub fn game(&self) -> Option<&Game> {
        match &self.state {
            State::Running(game) => Some(game),
            _ => None,
        }
    }

    /// How long the current state has lasted.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Builds the project in `root` for `purpose`; stops what runs.
    pub fn start(&mut self, ctx: &egui::Context, root: &Path, purpose: Purpose) {
        self.stop();
        let (send, events) = channel();
        let (orders, inbox) = channel();
        let current = Current::default();
        let worker = Worker {
            root: root.to_path_buf(),
            send,
            ctx: ctx.clone(),
            current: current.clone(),
            env: self.extra_env.clone(),
        };
        self.state = State::Building {
            purpose: purpose.clone(),
            crates: 0,
            last: String::new(),
        };
        self.started = Instant::now();
        let work = move || worker.work(purpose, &inbox);
        if let Err(error) = std::thread::Builder::new().name("run".into()).spawn(work) {
            self.state = State::Idle;
            eprintln!("ponko editor: can't start a thread: {error}");
            return;
        }
        self.run = Some(Run {
            events,
            orders,
            current,
        });
    }

    /// Ends the build or the game.
    pub fn stop(&mut self) {
        if let Some(run) = self.run.take() {
            let mut slot = run.current.lock().unwrap_or_else(PoisonError::into_inner);
            slot.stopped = true;
            if let Some(child) = &mut slot.child {
                // It may have ended by itself already.
                let _ = child.kill();
            }
        }
        self.state = State::Idle;
    }

    pub fn toggle_pause(&mut self) {
        if let State::Running(game) = &mut self.state {
            game.paused = !game.paused;
            let method = if game.paused { "sim.pause" } else { "sim.resume" };
            self.order(method, json!({}));
        }
    }

    pub fn step(&mut self) {
        self.order("sim.step", json!({ "ticks": 1 }));
    }

    fn order(&self, method: &'static str, params: Value) {
        if let Some(run) = &self.run {
            // The game may have ended this moment.
            let _ = run.orders.send(Order::Call(method, params));
        }
    }

    /// The reports since the last call, with the state brought up to date.
    pub fn poll(&mut self) -> Vec<Event> {
        let Some(run) = &self.run else {
            return Vec::new();
        };
        let events: Vec<Event> = run.events.try_iter().collect();
        for event in &events {
            match event {
                Event::Crate(name) => {
                    if let State::Building { crates, last, .. } = &mut self.state {
                        *crates += 1;
                        last.clone_from(name);
                    }
                }
                Event::Started => {
                    self.state = State::Running(Game::default());
                    self.started = Instant::now();
                }
                Event::Info(game) => self.state = State::Running(game.clone()),
                Event::BuildFailed | Event::Ended(_) | Event::Problem(_) => self.state = State::Idle,
                Event::Line(..) | Event::Components(_) => {}
            }
        }
        if self.state == State::Idle {
            self.run = None;
        }
        events
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Worker {
    root: PathBuf,
    send: Sender<Event>,
    ctx: egui::Context,
    current: Current,
    env: Vec<(String, String)>,
}

impl Worker {
    fn tell(&self, event: Event) {
        // Nobody listens any more after a stop.
        if self.send.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn work(&self, purpose: Purpose, inbox: &Receiver<Order>) {
        let program = match self.build() {
            Ok(Some(program)) => program,
            Ok(None) => return self.tell(Event::BuildFailed),
            Err(problem) => return self.tell(Event::Problem(problem)),
        };
        match purpose {
            Purpose::Components => {
                self.components(&program);
                self.tell(Event::Ended(None));
            }
            Purpose::Play { level } => {
                if let Err(problem) = self.play(&program, level, inbox) {
                    self.tell(Event::Problem(problem));
                }
            }
        }
    }

    /// Starts `command` as the process a stop ends, its output going to
    /// the log. Returns its standard output if `piped`, else logs that too.
    fn launch(&self, command: &mut Command, source: Source, piped: bool) -> Result<Option<Pipe>, String> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut slot = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.stopped {
            return Err("stopped".into());
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let (out, err) = (child.stdout.take(), child.stderr.take());
        slot.child = Some(child);
        drop(slot);
        if let Some(err) = err {
            self.log(err, source);
        }
        let out = out.map(|out| Box::new(out) as Pipe);
        if piped {
            return Ok(out);
        }
        if let Some(out) = out {
            self.log(out, source);
        }
        Ok(None)
    }

    /// Sends every line of `pipe` to the log, from a thread.
    fn log(&self, pipe: impl std::io::Read + Send + 'static, source: Source) {
        let (send, ctx) = (self.send.clone(), self.ctx.clone());
        let read = move || {
            for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).into_owned();
                if send.send(Event::Line(source, line)).is_err() {
                    // Go on reading: a full pipe would stop the game.
                    continue;
                }
                ctx.request_repaint();
            }
        };
        let _ = std::thread::Builder::new().name("log".into()).spawn(read);
    }

    /// Waits for the process to end: its exit code, `None` for a signal.
    fn wait(&self) -> Result<Option<i32>, String> {
        loop {
            if let Some(status) = self.ended()? {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// `Some` once the process has ended.
    fn ended(&self) -> Result<Option<Option<i32>>, String> {
        let mut slot = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(child) = &mut slot.child else {
            return Ok(Some(None));
        };
        let status = child.try_wait().map_err(|e| e.to_string())?;
        if status.is_some() {
            slot.child = None;
        }
        Ok(status.map(|s| s.code()))
    }

    /// Runs cargo; the program it made, or `None` if the build failed.
    fn build(&self) -> Result<Option<PathBuf>, String> {
        let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo
            .current_dir(&self.root)
            .args(["build", "--message-format=json-render-diagnostics"])
            .env_remove("CARGO_MANIFEST_DIR");
        let out = self.launch(&mut cargo, Source::Build, true).map_err(|error| {
            format!("Can't run cargo ({error}). Install Rust from https://rustup.rs to build games.")
        })?;
        let mut programs: Vec<(String, PathBuf)> = Vec::new();
        for line in out
            .map(BufReader::new)
            .into_iter()
            .flat_map(|out| out.lines().map_while(Result::ok))
        {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message["reason"] != "compiler-artifact" {
                continue;
            }
            let name = message["target"]["name"].as_str().unwrap_or("").to_string();
            if message["target"]["kind"][0] == "bin"
                && let Some(path) = message["executable"].as_str()
            {
                programs.push((name.clone(), PathBuf::from(path)));
            }
            if message["fresh"] == false {
                self.tell(Event::Crate(name));
            }
        }
        if self.wait()? != Some(0) {
            return Ok(None);
        }
        // With several programs, the one called like the folder or package.
        let own = self.root.file_name().map(|n| n.to_string_lossy().into_owned());
        let main = programs.iter().position(|(name, _)| Some(name) == own.as_ref());
        match programs.into_iter().nth(main.unwrap_or(0)) {
            Some((_, path)) => Ok(Some(path)),
            None => Err("The project has no program to run (no src/main.rs).".into()),
        }
    }

    fn game(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        // The engine finds the assets folder by it, as under `cargo run`.
        command
            .current_dir(&self.root)
            .env("CARGO_MANIFEST_DIR", &self.root)
            .env("RUST_BACKTRACE", "0")
            .env_remove("PONKO_SMOKE");
        command
    }

    /// Runs `program` just for the list of its components.
    fn components(&self, program: &Path) {
        let file = self.root.join("target/ponko-editor/components.json");
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::remove_file(&file);
        let mut command = self.game(program);
        // An engine that doesn't know the first variable does a short run
        // without a window for the second.
        command.env("PONKO_COMPONENTS", &file).env("PONKO_SMOKE", "1");
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let Ok(mut child) = command.spawn() else { return };
        let start = Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if start.elapsed() > Duration::from_secs(20) {
                // A setup that waits for something won't get it here.
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let list = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(list) = list {
            self.tell(Event::Components(list));
        }
    }

    fn play(&self, program: &Path, level: Option<String>, inbox: &Receiver<Order>) -> Result<(), String> {
        let folder = self.root.join("target/ponko-editor/run");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let mut command = self.game(program);
        command.env("PONKO_CONTROL", "1").env("PONKO_INSTANCES_DIR", &folder);
        if let Some(level) = level {
            command.env("PONKO_LEVEL", level);
        }
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        self.launch(&mut command, Source::Game, false)
            .map_err(|e| format!("Can't start the game: {e}"))?;
        self.tell(Event::Started);
        self.components(program);
        let mut remote: Option<Remote> = None;
        let status = loop {
            if let Some(status) = self.ended()? {
                break status;
            }
            if remote.is_none() {
                remote = Remote::find(&folder);
            }
            let pause = Duration::from_millis(if remote.is_some() { 400 } else { 100 });
            match inbox.recv_timeout(pause) {
                Ok(Order::Call(method, params)) => {
                    if let Some(game) = &mut remote {
                        // A game that is ending answers no more.
                        let _ = game.call(method, params);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                // The editor dropped the run: it was stopped.
                Err(RecvTimeoutError::Disconnected) => {
                    self.wait()?;
                    return Ok(());
                }
            }
            if let Some(info) = remote.as_mut().and_then(|game| game.call("info", json!({})).ok()) {
                self.tell(Event::Info(Game {
                    connected: true,
                    paused: info["paused"] == true,
                    fps: info["fps"].as_f64(),
                    entities: info["entities"].as_u64().unwrap_or(0),
                    tick: info["tick"].as_u64().unwrap_or(0),
                }));
            }
        };
        self.tell(Event::Ended(match status {
            Some(0) => None,
            Some(code) => Some(format!("The game stopped with an error (code {code}).")),
            None => Some("The game crashed.".into()),
        }));
        Ok(())
    }
}

type Pipe = Box<dyn std::io::Read + Send>;

/// A connection to a running game's control endpoint.
struct Remote {
    stream: BufReader<TcpStream>,
    token: String,
    next: u64,
}

impl Remote {
    /// Connects to the game that registered itself in `folder`, if one has.
    fn find(folder: &Path) -> Option<Self> {
        let files = std::fs::read_dir(folder).ok()?.flatten();
        let file = files
            .map(|f| f.path())
            .find(|p| p.extension().is_some_and(|e| e == "json"))?;
        let about: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let port = u16::try_from(about["port"].as_u64()?).ok()?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1)).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        Some(Self {
            stream: BufReader::new(stream),
            token: about["token"].as_str()?.to_string(),
            next: 1,
        })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let mut line = json!({ "id": id, "token": self.token, "method": method, "params": params }).to_string();
        line.push('\n');
        let stream = self.stream.get_mut();
        stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        loop {
            let mut reply = String::new();
            if self.stream.read_line(&mut reply).map_err(|e| e.to_string())? == 0 {
                return Err("the game closed the connection".into());
            }
            let reply: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
            // An answer that came too late for its question is passed over.
            if reply["id"] == id {
                return match reply["error"].as_str() {
                    Some(error) => Err(error.to_string()),
                    None => Ok(reply["result"].clone()),
                };
            }
        }
    }
}
