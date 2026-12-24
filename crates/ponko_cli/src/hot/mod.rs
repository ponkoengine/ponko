//! Changes the code of a running game: what `ponko run --hot` and the
//! editor's switch beside Play have in common.
//!
//! `dx` ([`dx`]) builds the game once so that it can be patched, and on every
//! save makes a small library with the new functions. This module decides
//! about each change ([`change`]): it goes into the running game, or the
//! game has to start again, which is said with the reason. Whoever uses it
//! starts the game's program ([`Said::Ready`]), in the way they want to.
//!
//! ```text
//!  dx ── its program ──▶ Ready ──▶ the game (PONKO_HOT) ── where main is ─┐
//!   ▲                                 ▲                                   │
//!   └── files saved ── patch ──▶ [checked here] ◀────────────────────────-┘
//! ```

mod change;
mod dx;
mod link;
mod rustc;

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use change::{Change, Code};
pub use dx::{QUESTION, find, install};
use rustc::StandIn;
pub use rustc::stands_in;

/// The game to build so that its code can change while it runs.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    /// The folder with its `Cargo.toml`.
    pub root: PathBuf,
    pub package: Option<String>,
    /// The name of its program, or of an example.
    pub program: Option<String>,
    pub example: bool,
    pub features: Vec<String>,
    /// The program that makes the patches ([`find`]).
    pub dx: PathBuf,
    /// Where programs are looked for, if not where this one looks.
    pub path: Option<OsString>,
}

/// The game's program, ready to be started.
#[derive(Debug, Clone)]
pub struct Ready {
    pub file: PathBuf,
    /// What has to be in its environment.
    pub envs: Vec<(String, String)>,
}

/// What goes on.
#[derive(Debug, Clone)]
pub enum Said {
    /// The build is at this part of that many, and what it is.
    Progress(usize, usize, String),
    /// A line of the compiler or of `dx`.
    Line(String),
    /// The game can start. After a [`Restart`](Self::Restart) it comes again.
    Ready(Ready),
    /// New code runs in the game; how long that took since it was saved, and
    /// the functions that ran at the start and won't run again.
    Patched(Duration, Vec<String>),
    /// This change can't go into the running game, and why. It is being
    /// built again.
    Restart(String),
    /// The code doesn't compile. The game goes on as it was.
    Failed,
    /// Nothing comes any more, and why.
    Over(String),
}

/// A game whose code can change; ends the building when it is dropped, not
/// the game.
pub struct Hot {
    orders: Sender<News>,
    stopped: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Builder>>>,
}

impl Hot {
    /// Starts building; `say` hears what goes on, from other threads.
    ///
    /// # Errors
    /// If this computer can't be listened on.
    pub fn start(wanted: Wanted, say: impl Fn(Said) + Send + Sync + 'static) -> std::io::Result<Self> {
        let (send, news) = channel();
        let door = Door::open(&send)?;
        let hot = Self {
            orders: send.clone(),
            stopped: Arc::default(),
            child: Arc::default(),
        };
        let session = Session {
            wanted,
            say: Arc::new(say),
            send,
            news,
            door,
            stopped: Arc::clone(&hot.stopped),
            child: Arc::clone(&hot.child),
        };
        std::thread::Builder::new()
            .name("hot".into())
            .spawn(move || session.run())?;
        Ok(hot)
    }

    /// Makes the program anew, for a game that starts once more: the one
    /// there is has none of the patches.
    pub fn again(&self) {
        // The session has ended and said why.
        let _ = self.orders.send(News::Again);
    }
}

impl Drop for Hot {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.child.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

/// What the threads tell the session. `u32` is the round it belongs to: a
/// `dx` that was ended may still have had something to say.
enum News {
    Dx(u32, String),
    DxOver(u32),
    /// The copy that `dx` started, or the game: its first line.
    Hello(Value, TcpStream),
    Patch(u32, Value),
    Answer(u32, Value),
    Again,
}

struct Session {
    wanted: Wanted,
    say: Arc<dyn Fn(Said) + Send + Sync>,
    send: Sender<News>,
    news: Receiver<News>,
    door: Door,
    stopped: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Builder>>>,
}

/// Why a round ended.
enum End {
    /// The next one, with the program built anew.
    Next,
    Over(String),
}

/// How often files are looked at.
const LOOK: Duration = Duration::from_millis(200);

impl Session {
    fn say(&self, said: Said) {
        if !self.stopped.load(Ordering::Relaxed) {
            (self.say)(said);
        }
    }

    fn run(self) {
        for round in 0.. {
            let end = self.round(round);
            self.child.lock().unwrap_or_else(PoisonError::into_inner).take();
            if self.stopped.load(Ordering::Relaxed) {
                return;
            }
            if let End::Over(why) = end {
                self.say(Said::Over(why));
                return;
            }
        }
    }

    /// One life of `dx`: until a change needs another program.
    fn round(&self, round: u32) -> End {
        let sources = match Sources::of(&self.wanted) {
            Ok(sources) => sources,
            Err(why) => return End::Over(why),
        };
        let library = sources.library.clone();
        let compiler = match StandIn::new(sources.target.join("ponko-hot")) {
            Ok(compiler) => compiler,
            Err(e) => return End::Over(format!("can't write into the target folder: {e}")),
        };
        let mut watch = Watch::new(sources);
        if let Err(why) = self.start_dx(round, &compiler, library.as_deref()) {
            return End::Over(why);
        }
        let mut address = String::new();
        let mut game: Option<TcpStream> = None;
        let mut built = false;
        let mut failed = false;
        let mut saved = Instant::now();
        let mut ran_already = Vec::new();
        let mut last = String::new();
        loop {
            match self.news.recv_timeout(LOOK) {
                Ok(News::Dx(of, line)) if of == round => {
                    let heard = hear(&line);
                    match &heard {
                        Some(Said::Failed) => failed = true,
                        Some(Said::Line(line)) if !line.trim().is_empty() => last.clone_from(line),
                        _ => {}
                    }
                    if let Some(said) = heard {
                        self.say(said);
                    }
                }
                Ok(News::DxOver(of)) if of == round => {
                    return End::Over(format!("dx, which makes the patches, has ended. {last}"));
                }
                Ok(News::Hello(hello, stream)) => {
                    if let Some(file) = hello["program"].as_str() {
                        built = true;
                        failed = false;
                        compiler.patches(true);
                        // Saved while it was built: once more, if it matters.
                        if let Some(Change::Restart(_)) = watch.look() {
                            return End::Next;
                        }
                        address = format!(
                            "{}:{}",
                            hello["address"].as_str().unwrap_or("127.0.0.1"),
                            hello["port"].as_str().unwrap_or("8080")
                        );
                        self.say(Said::Ready(self.ready(file, &hello)));
                    } else if built {
                        self.follow(round, &address, &hello, &stream);
                        game = Some(stream);
                    }
                }
                Ok(News::Patch(of, table)) if of == round => {
                    // As it is on disk now, which is what was patched or newer.
                    if let Some(Change::Restart(why)) = watch.look() {
                        self.say(Said::Restart(why));
                        return End::Next;
                    }
                    failed = false;
                    if let Some(game) = &mut game {
                        // One that has ended needs none.
                        let _ = writeln!(game, "{}", json!({ "patch": table }));
                    }
                }
                Ok(News::Answer(of, answer)) if of == round => {
                    if let Some(why) = answer["failed"].as_str() {
                        self.say(Said::Restart(format!("the new code couldn't be put in: {why}")));
                        return End::Next;
                    }
                    self.say(Said::Patched(saved.elapsed(), std::mem::take(&mut ran_already)));
                }
                Ok(News::Again) => return End::Next,
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return End::Over(String::new()),
            }
            if self.stopped.load(Ordering::Relaxed) {
                return End::Next;
            }
            match watch.look() {
                None | Some(Change::Broken) => {}
                // It never got to a program that could be patched.
                Some(_) if failed && !built => return End::Next,
                // What is built now may have it already; looked at when it is.
                Some(_) if !built => {}
                Some(Change::Restart(why)) => {
                    self.say(Said::Restart(why));
                    return End::Next;
                }
                // Nobody would take the patch, and the change would be lost.
                Some(Change::Patch { .. }) if game.is_none() => {
                    self.say(Said::Restart("this was saved before the game was ready for it".into()));
                    return End::Next;
                }
                Some(Change::Patch { ran_already: names }) => {
                    saved = Instant::now();
                    ran_already = names;
                    watch.take();
                }
                Some(Change::None) => watch.take(),
            }
        }
    }

    fn ready(&self, file: &str, hello: &Value) -> Ready {
        let package = hello["package"].as_str().map(PathBuf::from);
        let package = package.unwrap_or_else(|| self.wanted.root.clone());
        Ready {
            file: file.into(),
            envs: vec![
                ("PONKO_HOT".into(), self.door.address.clone()),
                // The engine finds the assets folder by it, as in `cargo run`.
                ("CARGO_MANIFEST_DIR".into(), package.display().to_string()),
            ],
        }
    }

    /// Has patches made for the game that said `hello`, and hears whether it
    /// took them.
    fn follow(&self, round: u32, address: &str, hello: &Value, game: &TcpStream) {
        let (main, pid) = (hello["main"].as_u64(), hello["pid"].as_u64());
        let (Some(main), Some(pid)) = (main, pid) else { return };
        let (send, address) = (self.send.clone(), address.to_string());
        thread("hot patches", move || {
            let mut take = |mut message: Value| {
                // Others are plain words: "HotPatchStart".
                let Some(reload) = message.get_mut("HotReload") else {
                    return;
                };
                if reload["for_pid"] == pid && !reload["jump_table"].is_null() {
                    let _ = send.send(News::Patch(round, reload["jump_table"].take()));
                }
            };
            let end = link::listen(&address, main, pid, &mut take);
            // Usually with `dx`, and then nobody listens to this any more.
            let why = end
                .err()
                .map_or("it closed the connection".to_string(), |e| e.to_string());
            let _ = send.send(News::Answer(
                round,
                json!({ "failed": format!("dx, which makes the patches: {why}") }),
            ));
        });
        let send = self.send.clone();
        let Ok(answers) = game.try_clone() else { return };
        thread("hot answers", move || {
            for line in BufReader::new(answers).lines().map_while(Result::ok) {
                let answer = serde_json::from_str(&line).unwrap_or_default();
                let _ = send.send(News::Answer(round, answer));
            }
        });
    }

    fn start_dx(&self, round: u32, compiler: &StandIn, library: Option<&str>) -> Result<(), String> {
        let wanted = &self.wanted;
        let mut command = Command::new(&wanted.dx);
        command.args(["serve", "--hot-patch", "--desktop", "--json-output"]);
        command.args(["--interactive", "false", "--open", "false", "--always-on-top", "false"]);
        if let Some(package) = &wanted.package {
            command.args(["--package", package]);
        }
        if let Some(program) = &wanted.program {
            command.args([if wanted.example { "--example" } else { "--bin" }, program]);
        }
        let mut features = vec!["ponko/hotpatch".to_string()];
        features.extend(wanted.features.iter().cloned());
        command.args(["--features", &features.join(",")]);
        compiler.put_into(&mut command, wanted.path.as_ref(), library);
        command
            .current_dir(&wanted.root)
            // It would send its makers how it is used; nobody was asked.
            .env("DX_TELEMETRY_ENABLED", "false")
            .env("PONKO_HOT_BUILT", &self.door.address);
        let mut builder = Builder::start(command).map_err(|e| format!("can't start {}: {e}", wanted.dx.display()))?;
        let pipes = [
            builder
                .child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
            builder
                .child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        ];
        *self.child.lock().unwrap_or_else(PoisonError::into_inner) = Some(builder);
        for (i, pipe) in pipes.into_iter().flatten().enumerate() {
            let send = self.send.clone();
            thread("hot output", move || {
                for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                    let line = String::from_utf8_lossy(&line).trim_end().to_string();
                    let _ = send.send(News::Dx(round, line));
                }
                if i == 0 {
                    let _ = send.send(News::DxOver(round));
                }
            });
        }
        Ok(())
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    // Without it nothing comes, which is noticed as nothing.
    let _ = std::thread::Builder::new().name(name.into()).spawn(work);
}

/// What a line of `dx` means; `None` for what is of no use to anybody.
fn hear(line: &str) -> Option<Said> {
    // Another version than this one wouldn't fit the engine, and nobody can
    // press its keys.
    if ["A new dx version", "Toggle tracing mode", "rustc --explain"]
        .iter()
        .any(|what| line.contains(what))
    {
        return None;
    }
    let Ok(said) = serde_json::from_str::<Value>(line) else {
        return Some(Said::Line(line.to_string()));
    };
    if let Some(inner) = said["json"].as_str() {
        let inner: Value = serde_json::from_str(inner).ok()?;
        let stage = &inner["BuildUpdate"]["stage"];
        if stage == "Failed" {
            return Some(Said::Failed);
        }
        let part = &stage["Compiling"];
        let number = |name: &str| Some(part[name].as_u64()? as usize);
        let what = part["krate"].as_str()?;
        return Some(Said::Progress(number("current")?, number("total")?, what.to_string()));
    }
    let text = said["message"].as_str()?;
    let chatter = said["level"] == "INFO" || said["level"] == "DEBUG";
    (!chatter).then(|| Said::Line(text.to_string()))
}

/// Where the games connect.
struct Door {
    /// With the word that says that somebody was sent here.
    address: String,
}

impl Door {
    fn open(send: &Sender<News>) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let token = token();
        let address = format!("{}/{token}", listener.local_addr()?);
        let send = send.clone();
        std::thread::Builder::new().name("hot door".into()).spawn(move || {
            for stream in listener.incoming().filter_map(Result::ok) {
                let (send, token) = (send.clone(), token.clone());
                thread("hot hello", move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut line = String::new();
                    let first = BufReader::new(std::io::Read::take(&stream, 64 << 10)).read_line(&mut line);
                    let hello: Value = serde_json::from_str(&line).unwrap_or_default();
                    if first.is_ok() && hello["token"] == token.as_str() && stream.set_read_timeout(None).is_ok() {
                        let _ = send.send(News::Hello(hello, stream));
                    }
                });
            }
        })?;
        Ok(Self { address })
    }
}

/// A word nobody else on this computer can guess.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    // Seeded by the system for each one.
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

/// The running `dx`, which ends with this, also if this program is killed.
struct Builder {
    child: Child,
}

impl Builder {
    fn start(command: Command) -> std::io::Result<Self> {
        let mut command = if cfg!(unix) { held(&command) } else { command };
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(Self {
            child: command.spawn()?,
        })
    }
}

/// `command` in a shell that ends it as soon as its own input ends, which
/// the system sees to when the program at the other end is gone.
fn held(command: &Command) -> Command {
    let mut shell = Command::new("sh");
    let script = "trap '' INT; \"$@\" </dev/null & cat >/dev/null; kill $! 2>/dev/null; wait";
    shell
        .args(["-c", script, "ponko"])
        .arg(command.get_program())
        .args(command.get_args());
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => shell.env(name, value),
            None => shell.env_remove(name),
        };
    }
    if let Some(folder) = command.get_current_dir() {
        shell.current_dir(folder);
    }
    shell
}

impl Drop for Builder {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        if cfg!(windows) {
            let mut end = Command::new("taskkill");
            end.args(["/T", "/F", "/PID", &self.child.id().to_string()]);
            let _ = end
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(3) {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The files that the game is made from.
#[derive(Debug, Default)]
struct Sources {
    /// Folders with the code of the project's own crates.
    code: Vec<PathBuf>,
    /// Programs in them that aren't the one that runs.
    others: Vec<PathBuf>,
    /// The library of the package that the program is in, as code names it.
    library: Option<String>,
    /// Where cargo puts what it makes.
    target: PathBuf,
    /// Files and folders of which any change means that everything is built
    /// anew, each with the reason.
    fixed: Vec<(PathBuf, String)>,
}

impl Sources {
    /// What cargo knows about them.
    fn of(wanted: &Wanted) -> Result<Self, String> {
        let mut command = Command::new("cargo");
        if let Some(path) = &wanted.path {
            command.env("PATH", path);
        }
        command
            .args(["metadata", "--format-version=1"])
            .current_dir(&wanted.root);
        let out = command
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("can't run cargo: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let list: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo's answer: {e}"))?;
        Ok(Self::read(&list, wanted))
    }

    fn read(list: &Value, wanted: &Wanted) -> Self {
        let path = |value: &Value| PathBuf::from(value.as_str().unwrap_or_default());
        let base = path(&list["workspace_root"]);
        let mut sources = Self {
            target: path(&list["target_directory"]),
            ..Self::default()
        };
        let changed = |what: &str| format!("{what} changed");
        sources
            .fixed
            .push((base.join("Cargo.lock"), changed("the versions in Cargo.lock")));
        let real = |folder: &Path| std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let here = real(&wanted.root);
        let packages = list["packages"].as_array().into_iter().flatten();
        for package in packages.filter(|p| p["source"].is_null()) {
            let manifest = path(&package["manifest_path"]);
            let folder = manifest.parent().unwrap_or(&base).to_path_buf();
            let name = package["name"].as_str().unwrap_or_default();
            if !folder.starts_with(&base) {
                sources.fixed.push((
                    folder.join("src"),
                    format!("`{name}` changed, which isn't part of the project"),
                ));
                continue;
            }
            sources.fixed.push((manifest, changed("Cargo.toml")));
            sources
                .fixed
                .push((folder.join("build.rs"), changed("the build script")));
            sources.code.push(folder.join("src"));
            let mine = wanted
                .package
                .as_deref()
                .map_or(real(&folder) == here, |wanted| wanted == name);
            for target in package["targets"].as_array().into_iter().flatten() {
                let kind = target["kind"][0].as_str().unwrap_or_default();
                let file = path(&target["src_path"]);
                if mine && matches!(kind, "lib" | "rlib") {
                    sources.library = target["name"].as_str().map(|name| name.replace('-', "_"));
                }
                let is_wanted = match &wanted.program {
                    Some(program) => target["name"] == program.as_str() && (kind == "example") == wanted.example,
                    None => kind == "bin",
                };
                if mine && is_wanted {
                    if !file.starts_with(folder.join("src")) {
                        // An example, with the modules in a folder of its own.
                        let alone = file.parent().is_some_and(|f| f.ends_with("examples"));
                        let place = if alone { Some(file.as_path()) } else { file.parent() };
                        sources.code.extend(place.map(Path::to_path_buf));
                    }
                } else if kind == "bin" {
                    sources.others.push(file);
                }
            }
        }
        sources
    }
}

/// Looks for changes of the code.
struct Watch {
    sources: Sources,
    stamps: HashMap<PathBuf, SystemTime>,
    texts: BTreeMap<PathBuf, String>,
    /// The code that runs.
    runs: Code,
    /// What was seen last, and what it means.
    seen: Option<(Code, Change)>,
}

impl Watch {
    fn new(sources: Sources) -> Self {
        let mut watch = Self {
            sources,
            stamps: HashMap::new(),
            texts: BTreeMap::new(),
            runs: Code::default(),
            seen: None,
        };
        watch.stamps = watch.stamps_now();
        watch.runs = watch.read().unwrap_or_default();
        watch
    }

    fn stamps_now(&self) -> HashMap<PathBuf, SystemTime> {
        let mut stamps = HashMap::new();
        let fixed = self.sources.fixed.iter().map(|(place, _)| place);
        for place in self.sources.code.iter().chain(fixed) {
            files(place, &mut |file, time| {
                stamps.insert(file, time);
            });
        }
        stamps
    }

    /// The code as it is on disk.
    fn read(&mut self) -> Option<Code> {
        let of_project = |file: &&PathBuf| self.sources.code.iter().any(|place| file.starts_with(place));
        let ours = self.stamps.keys().filter(of_project);
        let ours = ours.filter(|file| !self.sources.others.contains(file));
        // One that is just being written may be gone for a moment.
        let read = |file: &PathBuf| Some((file.clone(), std::fs::read_to_string(file).ok()?));
        self.texts = ours.map(read).collect::<Option<_>>()?;
        let named: Vec<(String, &str)> = self
            .texts
            .iter()
            .map(|(file, text)| (file.display().to_string(), text.as_str()))
            .collect();
        Code::read(named.iter().map(|(name, text)| (name.as_str(), *text)))
    }

    /// What the files as they are now mean for the code that runs; `None`
    /// if nothing was saved since that was last [taken](Self::take).
    fn look(&mut self) -> Option<Change> {
        let now = self.stamps_now();
        if now != self.stamps {
            let is_new = |place: &Path| {
                let differs = |file: &&PathBuf| file.starts_with(place) && now.get(*file) != self.stamps.get(*file);
                now.keys().chain(self.stamps.keys()).any(|file| differs(&file))
            };
            let fixed = self.sources.fixed.iter().find(|(place, _)| is_new(place));
            let fixed = fixed.map(|(_, why)| Change::Restart(why.clone()));
            self.stamps = now;
            let code = self.read();
            let change = match (&fixed, &code) {
                (Some(_), _) => fixed.unwrap_or(Change::None),
                (None, Some(code)) => self.runs.change(code),
                (None, None) => Change::Broken,
            };
            self.seen = Some((code.unwrap_or_default(), change));
        }
        self.seen.as_ref().map(|(_, change)| change.clone())
    }

    /// The change that was seen last goes into the game: from now on it is
    /// the code that runs.
    fn take(&mut self) {
        if let Some((code, _)) = self.seen.take() {
            self.runs.replace(code);
        }
    }
}

/// Every Rust file in `place` or `place` itself, with the time it was saved.
fn files(place: &Path, found: &mut impl FnMut(PathBuf, SystemTime)) {
    if let Ok(entries) = std::fs::read_dir(place) {
        for entry in entries.flatten() {
            let file = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) || file.extension().is_some_and(|e| e == "rs") {
                files(&file, found);
            }
        }
    } else if let Ok(time) = std::fs::metadata(place).and_then(|m| m.modified()) {
        found(place.to_path_buf(), time);
    }
}
