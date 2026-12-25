//! The games this server starts: their builds, whether they are ready, how
//! they ended, and their end with the server.

use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::calls::Call;
use crate::{CONTROL_ENV_IGNORED, Config, Connections, Instance, deadline_after, discover, random_id, tail};

/// How many of the last log lines an ended launch comes with.
const LAST_LINES: usize = 40;
/// How long a game may take to end once the server closed its input.
const QUIT_WAIT: Duration = Duration::from_secs(3);

/// How far a launch is.
#[derive(Clone, Debug)]
enum State {
    /// It builds, or runs without having opened its endpoint yet.
    Starting,
    /// The game answers: its registry entry.
    Running(Value),
    /// It never came up, and why.
    Failed(String),
    /// The game is over: its registry entry and exit status.
    Ended(Value, String),
}

/// One `launch`.
#[derive(Debug)]
pub(crate) struct Launch {
    id: String,
    /// What was started, for people.
    command: String,
    log: PathBuf,
    /// It stays when the server ends.
    keep: bool,
    begun: Instant,
    state: Mutex<State>,
    /// Somebody wants it over.
    stop: AtomicBool,
    /// The game ends when this closes, also when the server was killed.
    stdin: Mutex<Option<ChildStdin>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Launch {
    fn state(&self) -> State {
        lock(&self.state).clone()
    }

    fn is_over(&self) -> bool {
        matches!(*lock(&self.state), State::Failed(_) | State::Ended(..))
    }

    /// The newest line it printed: of a build, the crate it is at.
    fn last_line(&self) -> String {
        tail(&self.log, 1)
    }

    /// Whether `wanted` (an id, pid, port or name) means its game, which is
    /// the entry `info`.
    fn is_called(&self, info: &Value, wanted: &str) -> bool {
        let (pid, port) = (info["pid"].to_string(), info["port"].to_string());
        wanted == self.id
            || wanted == format!("{pid}-{port}")
            || wanted == pid
            || wanted == port
            || info["name"] == wanted
    }

    /// The file with what it printed.
    pub(crate) fn log(&self) -> &Path {
        &self.log
    }

    /// That its game is over, in a sentence.
    pub(crate) fn end(&self) -> Option<String> {
        let State::Ended(info, status) = self.state() else {
            return None;
        };
        let name = info["name"].as_str().unwrap_or("");
        Some(format!(
            "the game `{name}` that this session launched has ended ({status})"
        ))
    }

    /// Why nobody can call its game, which doesn't answer any more. Its
    /// process may still be about to end.
    pub(crate) fn why_gone(&self) -> Option<String> {
        let deadline = Instant::now() + Duration::from_millis(500);
        while !self.is_over() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let last = tail(&self.log, LAST_LINES);
        let end = self.end()?;
        Some(format!("{end}; start it again with `launch`. Last log lines:\n{last}"))
    }

    /// What `launch_status` says of it.
    pub(crate) fn report(&self) -> Value {
        let mut out = json!({ "launch_id": self.id, "command": self.command, "log_file": self.log });
        match self.state() {
            State::Starting => {
                out["state"] = json!("starting");
                out["seconds"] = json!(self.begun.elapsed().as_secs());
                out["last_line"] = json!(self.last_line());
            }
            State::Running(info) => {
                out["state"] = json!("running");
                out["instance"] = info;
            }
            State::Failed(why) => {
                out["state"] = json!("failed");
                out["error"] = json!(why);
            }
            State::Ended(info, status) => {
                out["state"] = json!("ended");
                out["instance"] = info;
                out["exit_status"] = json!(status);
                out["last_lines"] = json!(tail(&self.log, LAST_LINES));
            }
        }
        out
    }

    /// Follows the process from its start to its end.
    fn follow(&self, mut child: Child, dir: &Path, connections: &Connections, deadline: Instant) {
        loop {
            let running = match self.state() {
                State::Running(info) => Some(info),
                _ => None,
            };
            if running.is_none()
                && let Some(i) = discover(dir, connections)
                    .into_iter()
                    .find(|i| i.info["launch_id"] == json!(self.id))
            {
                *lock(&self.state) = State::Running(i.public());
                continue;
            }
            let last = || tail(&self.log, LAST_LINES);
            let over = if let Ok(Some(status)) = child.try_wait() {
                Some(match running {
                    Some(info) => State::Ended(info, status.to_string()),
                    None => State::Failed(format!(
                        "the game exited ({status}) before its control endpoint opened. Last log lines:\n{}",
                        last()
                    )),
                })
            } else if self.stop.load(Ordering::Relaxed) {
                Some(match running {
                    Some(info) => State::Ended(info, "stopped by the server that started it".into()),
                    None => State::Failed("the launch was cancelled".into()),
                })
            } else if running.is_some() {
                None
            } else if std::fs::read_to_string(&self.log).is_ok_and(|log| log.contains(CONTROL_ENV_IGNORED)) {
                Some(State::Failed(format!(
                    "the game is a release build that ignores PONKO_CONTROL, so its control endpoint never opens. \
                     Build it with the engine's `control-env` feature (`launch` adds it to its own release builds \
                     when the package depends on `ponko` directly; else pass `features: [\"<dependency>/control-env\"]`), \
                     as a debug build, or have it call `control_endpoint(true)`. Last log lines:\n{}",
                    last()
                )))
            } else if Instant::now() > deadline {
                Some(State::Failed(format!(
                    "timed out waiting for the game to start. Last log lines:\n{}",
                    last()
                )))
            } else {
                None
            };
            if let Some(over) = over {
                end_process(&mut child);
                lock(&self.stdin).take();
                *lock(&self.state) = over;
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Ends a process with the ones it started (a build's compilers) and reaps
/// it. Does nothing to one that is over.
fn end_process(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    let pid = child.id().to_string();
    let mut all = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &pid]);
        c
    } else {
        // Its process group: `launch` gave it one of its own.
        let mut c = Command::new("kill");
        c.args(["-KILL", "--", &format!("-{pid}")]);
        c
    };
    let _ = (all.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())).status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Every launch of a server.
#[derive(Default)]
pub(crate) struct Launches(Mutex<Vec<Arc<Launch>>>);

impl Launches {
    fn all(&self) -> Vec<Arc<Launch>> {
        lock(&self.0).clone()
    }

    /// Starts `cmd` with what a launched game needs, and follows it.
    pub(crate) fn start(
        &self,
        mut cmd: Command,
        args: &Value,
        config: &Config,
        connections: &Connections,
    ) -> Result<Arc<Launch>, String> {
        let flag = |k: &str| args[k].as_bool().unwrap_or(true);
        let keep = args["keep"].as_bool().unwrap_or(false);
        let id = random_id();
        cmd.env("PONKO_CONTROL", "1")
            .env("PONKO_START_PAUSED", if flag("paused") { "1" } else { "0" })
            .env("PONKO_INPUT_INJECTION", "1");
        if keep {
            cmd.env_remove("PONKO_END_WITH_STDIN");
        } else {
            cmd.env("PONKO_END_WITH_STDIN", "1");
        }
        if flag("headless") {
            cmd.env("HEADLESS", "1");
        }
        if args["offscreen"].as_bool().unwrap_or(false) {
            cmd.env("PONKO_OFFSCREEN", "1");
        }
        if let Some(env) = args["env"].as_object() {
            apply_env(&mut cmd, env);
        }
        self.begin(cmd, id, keep, args, config, connections)
    }

    /// Starts the editor with `cmd`. It is a person's window: it stays.
    pub(crate) fn start_editor(
        &self,
        mut cmd: Command,
        args: &Value,
        config: &Config,
        connections: &Connections,
    ) -> Result<Arc<Launch>, String> {
        cmd.env("PONKO_EDITOR_CONTROL", "1");
        // Those are for a game, and the editor starts games of its own.
        for name in ["PONKO_CONTROL", "PONKO_END_WITH_STDIN", "HEADLESS"] {
            cmd.env_remove(name);
        }
        self.begin(cmd, random_id(), true, args, config, connections)
    }

    fn begin(
        &self,
        mut cmd: Command,
        id: String,
        keep: bool,
        args: &Value,
        config: &Config,
        connections: &Connections,
    ) -> Result<Arc<Launch>, String> {
        cmd.env("PONKO_LAUNCH_ID", &id)
            .env("PONKO_INSTANCES_DIR", &config.instances_dir);
        std::fs::create_dir_all(&config.logs_dir).map_err(|e| format!("can't create the logs dir: {e}"))?;
        let log = config.logs_dir.join(format!("{id}.log"));
        let out = std::fs::File::create(&log).map_err(|e| format!("can't create the log file: {e}"))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        // So that it can be ended with everything it started, and a Ctrl+C
        // for the server leaves a kept one alone.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = cmd
            .stdin(if keep { Stdio::null() } else { Stdio::piped() })
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("could not run {}: {e}", cmd.get_program().to_string_lossy()))?;
        let words = std::iter::once(cmd.get_program()).chain(cmd.get_args());
        let launch = Arc::new(Launch {
            id,
            command: words.map(|w| w.to_string_lossy()).collect::<Vec<_>>().join(" "),
            log,
            keep,
            begun: Instant::now(),
            state: Mutex::new(State::Starting),
            stop: AtomicBool::new(false),
            stdin: Mutex::new(child.stdin.take()),
        });
        lock(&self.0).push(launch.clone());
        let deadline = deadline_after(args["timeout_secs"].as_u64().unwrap_or(600));
        let (followed, dir, connections) = (launch.clone(), config.instances_dir.clone(), connections.clone());
        std::thread::spawn(move || followed.follow(child, &dir, &connections, deadline));
        Ok(launch)
    }

    /// Waits until `launch` is ready and returns its game. A cancelled call
    /// ends it.
    pub(crate) fn ready(&self, launch: &Launch, call: &Call) -> Result<Value, String> {
        loop {
            match launch.state() {
                State::Starting => {}
                State::Running(mut info) => {
                    info["log_file"] = json!(launch.log);
                    info["launch_id"] = json!(launch.id);
                    return Ok(info);
                }
                State::Failed(why) => return Err(why),
                State::Ended(_, status) => {
                    return Err(format!(
                        "the game ended right after its start ({status}). Last log lines:\n{}",
                        tail(&launch.log, LAST_LINES)
                    ));
                }
            }
            if call.is_cancelled() {
                launch.stop.store(true, Ordering::Relaxed);
            }
            call.progress(launch.begun.elapsed().as_secs_f64(), None, || launch.last_line());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The `launch_status` tool: of one launch, or of all, newest first.
    pub(crate) fn status(&self, args: &Value, call: &Call) -> Result<Value, String> {
        let all = self.all();
        let Some(id) = args["launch_id"].as_str() else {
            return Ok(all.iter().rev().map(|l| l.report()).collect());
        };
        let launch = (all.iter().find(|l| l.id == id)).ok_or_else(|| format!("this session has no launch `{id}`"))?;
        let deadline = deadline_after(args["wait_secs"].as_u64().unwrap_or(0));
        while matches!(launch.state(), State::Starting) && Instant::now() < deadline && !call.is_cancelled() {
            call.progress(launch.begun.elapsed().as_secs_f64(), None, || launch.last_line());
            std::thread::sleep(Duration::from_millis(50));
        }
        if args["cancel"].as_bool().unwrap_or(false) && !launch.is_over() {
            launch.stop.store(true, Ordering::Relaxed);
            while !launch.is_over() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Ok(launch.report())
    }

    /// The launch that started the game `i`, if it was one of this server.
    pub(crate) fn of(&self, i: &Instance) -> Option<Arc<Launch>> {
        self.all().into_iter().find(|l| i.info["launch_id"] == json!(l.id))
    }

    /// The last game of this server that `wanted` means, or any, when no
    /// game that runs is meant: why it is gone.
    pub(crate) fn gone(&self, wanted: Option<&str>) -> Option<(Arc<Launch>, String)> {
        let launch = self.all().into_iter().rev().find(|l| match l.state() {
            State::Running(info) | State::Ended(info, _) => wanted.is_none_or(|w| l.is_called(&info, w)),
            _ => false,
        })?;
        let why = launch.why_gone()?;
        Some((launch, why))
    }

    /// Cancels the launches that are still building and end with the server.
    pub(crate) fn cancel_builds(&self) {
        for l in self.all() {
            if !l.keep && matches!(l.state(), State::Starting) {
                l.stop.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Ends every game that isn't kept, and waits for it.
    pub(crate) fn end_all(&self) {
        self.cancel_builds();
        let mine: Vec<_> = self.all().into_iter().filter(|l| !l.keep).collect();
        for l in &mine {
            lock(&l.stdin).take(); // the game quits
        }
        let over_by = |deadline: Instant| {
            while mine.iter().any(|l| !l.is_over()) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        over_by(Instant::now() + QUIT_WAIT);
        for l in &mine {
            l.stop.store(true, Ordering::Relaxed);
        }
        over_by(Instant::now() + QUIT_WAIT);
    }
}

impl Drop for Launches {
    fn drop(&mut self) {
        self.end_all();
    }
}

/// Sets the caller's extra environment for a launched game, over the
/// variables `launch` sets itself.
pub(crate) fn apply_env(cmd: &mut Command, env: &Map<String, Value>) {
    for (key, value) in env {
        let value = value.as_str().map_or_else(|| value.to_string(), str::to_string);
        cmd.env(key, value);
    }
}
