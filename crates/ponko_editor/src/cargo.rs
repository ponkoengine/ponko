//! Cargo, as the editor runs it: which programs a project has, building one
//! of them, and what cargo says meanwhile. It builds as `cargo run` does in
//! a terminal, with the same folder, features and profile, so that the two
//! never build everything again in turns.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::log::plain;
use crate::problems::Problem;

/// A program of the project: `src/main.rs`, one of `src/bin` or an example.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub package: String,
    pub example: bool,
    pub features: Vec<String>,
}

/// What cargo knows about a project without building it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    /// Where the paths in the compiler's messages start.
    pub base: PathBuf,
    /// The one to play first.
    pub programs: Vec<Program>,
    /// Whether the computer runs on its battery, which builds would empty.
    pub on_battery: bool,
}

/// What this computer lacks to build games.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Rust,
    Linker,
}

/// Why the list of programs can't be read.
#[derive(Debug)]
pub enum Unknown {
    Missing(Missing),
    Problem(Problem),
    Stopped,
}

/// What cargo says while it builds.
#[derive(Debug)]
pub enum Said {
    /// A line for the person to read.
    Line(String),
    /// How many of how many parts are done, and what is at work.
    Progress(usize, usize, String),
    /// Another cargo holds the folder.
    Waiting,
    Problem(Problem),
}

/// How a build ended.
#[derive(Debug)]
pub enum Outcome {
    Built(Built),
    Failed,
    Missing(Missing),
    Stopped,
}

/// A program as built, with what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub file: PathBuf,
    /// The folders with dynamic libraries it needs, which came with one of
    /// its dependencies, as Valve's for Steam.
    pub libraries: Vec<PathBuf>,
    /// When that build began.
    begun: SystemTime,
    /// Every file that went into it.
    pub sources: Vec<PathBuf>,
}

impl Built {
    /// A program from an earlier time, of which nobody knows any more what
    /// went into it: never current.
    pub fn old(file: PathBuf, libraries: Vec<PathBuf>) -> Self {
        Self {
            libraries,
            sources: vec![file.clone()],
            file,
            begun: SystemTime::UNIX_EPOCH,
        }
    }

    /// When any of what it was made from changed last.
    pub fn newest(&self) -> Option<SystemTime> {
        let time = |file: &PathBuf| std::fs::metadata(file).and_then(|m| m.modified()).ok();
        self.sources.iter().filter_map(time).max()
    }

    /// Whether nothing it was made from has changed since.
    pub fn is_current(&self) -> bool {
        let old = |file: &PathBuf| {
            let time = std::fs::metadata(file).and_then(|m| m.modified());
            time.is_ok_and(|time| time < self.begun)
        };
        self.file.is_file() && self.sources.iter().all(old)
    }
}

/// A process that another thread may have to end.
#[derive(Clone, Default)]
pub struct Handle(Arc<Mutex<Slot>>);

#[derive(Default)]
struct Slot {
    child: Option<Child>,
    stopped: bool,
}

impl Handle {
    /// Starts `command`, unless this was stopped already. With `Stdio::piped`
    /// as its `input`, that ends when the editor does.
    pub fn start(
        &self,
        command: &mut Command,
        input: Stdio,
    ) -> std::io::Result<Option<(impl Read + use<>, impl Read + use<>)>> {
        command.stdin(input).stdout(Stdio::piped()).stderr(Stdio::piped());
        // A group of its own, so that what cargo started ends with it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(command, 0);
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.stopped {
            return Ok(None);
        }
        let mut child = command.spawn()?;
        let pipes = child.stdout.take().zip(child.stderr.take());
        slot.child = Some(child);
        Ok(pipes)
    }

    /// Ends it and everything it started.
    pub fn stop(&self) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.stopped = true;
        let Some(child) = &mut slot.child else { return };
        let id = child.id();
        let mut end = if cfg!(windows) {
            let mut end = Command::new("taskkill");
            end.args(["/T", "/F", "/PID", &id.to_string()]);
            end
        } else {
            let mut end = Command::new("kill");
            end.args(["-KILL", &format!("-{id}")]);
            end
        };
        end.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if !end.status().is_ok_and(|s| s.success()) {
            // It may have ended by itself already.
            let _ = child.kill();
        }
        let _ = child.wait();
    }

    pub fn is_stopped(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).stopped
    }

    /// The exit code once it has ended: `None` inside for a signal.
    pub fn ended(&self) -> Option<Option<i32>> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(child) = &mut slot.child else {
            return Some(None);
        };
        match child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => {
                slot.child = None;
                Some(status.code())
            }
            Err(_) => Some(None),
        }
    }

    pub fn wait(&self) -> Option<i32> {
        loop {
            if let Some(code) = self.ended() {
                return code;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// The folders programs are looked for in, as in the person's terminal. With
/// two Rusts installed, another than the terminal's would build everything
/// again each time the two take turns.
pub fn search_path() -> &'static [PathBuf] {
    static PATH: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let own = std::env::var_os("PATH").unwrap_or_default();
        let mut path: Vec<PathBuf> = std::env::split_paths(&own).collect();
        if std::env::var_os("RUSTUP_TOOLCHAIN").is_some() {
            // Put there by rustup for `cargo run`: one toolchain, which knows
            // nothing of the project's own choice.
            path.retain(|folder| !folder.components().any(|c| c.as_os_str() == "toolchains"));
        }
        // A program started from a dock has only the system's folders.
        if cfg!(unix) && std::env::var_os("TERM").is_none() {
            path.splice(0..0, path_of_shell().unwrap_or_default());
        }
        let home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        path.extend(home.map(|h| h.join("bin")));
        let below_home = |folder: &str| Some(std::env::home_dir()?.join(folder));
        path.extend([".cargo/bin", ".local/bin"].into_iter().filter_map(below_home));
        if cfg!(unix) {
            path.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/snap/bin"].map(PathBuf::from));
        }
        let mut seen = std::collections::HashSet::new();
        path.retain(|folder| seen.insert(folder.clone()));
        path
    })
}

/// The path the person's shell sets up in a terminal.
fn path_of_shell() -> Option<Vec<PathBuf>> {
    let shell = std::env::var_os("SHELL")?;
    let handle = Handle::default();
    let mut command = Command::new(shell);
    // It may greet first, so the path is marked.
    command.args(["-l", "-i", "-c", "printf '\\nponko-path=%s\\n' \"$PATH\""]);
    let (out, _err) = handle.start(&mut command, Stdio::null()).ok()??;
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(out).lines().map_while(Result::ok);
        let _ = send.send(lines.find_map(|line| Some(line.strip_prefix("ponko-path=")?.to_string())));
    });
    // One that asks something never gets there.
    let path = answer.recv_timeout(Duration::from_secs(5)).ok().flatten();
    handle.stop();
    Some(std::env::split_paths(&path?).collect())
}

/// The program `name`, as the person's terminal finds it.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    let mut files =
        (search_path().iter()).flat_map(|folder| endings.iter().map(move |end| folder.join(format!("{name}{end}"))));
    files.find(|file| file.is_file())
}

/// `command` without what cargo tells the programs it runs. An editor
/// started by `cargo run` would hand it on, and the project would be built
/// again each time a terminal and the editor take turns.
pub fn cleaned(command: &mut Command) -> &mut Command {
    if std::env::var_os("CARGO_PKG_NAME").is_none() {
        return command;
    }
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy();
        let cargos = ["CARGO_PKG_", "CARGO_BIN_", "CARGO_MANIFEST_"];
        let others = [
            "CARGO",
            "CARGO_CRATE_NAME",
            "CARGO_PRIMARY_PACKAGE",
            "OUT_DIR",
            "RUSTUP_TOOLCHAIN",
        ];
        if cargos.iter().any(|start| name.starts_with(start)) || others.contains(&&*name) {
            command.env_remove(&key);
        }
    }
    command
}

fn cargo(root: &Path) -> Option<Command> {
    let program = on_path("cargo")?;
    let mut command = Command::new(&program);
    if let Ok(path) = std::env::join_paths(search_path()) {
        command.env("PATH", path);
    }
    cleaned(&mut command).current_dir(root);
    Some(command)
}

/// Asks cargo what programs the project in `root` has.
///
/// # Errors
/// What cargo says, as with a mistake in `Cargo.toml`.
pub fn about(root: &Path, handle: &Handle) -> Result<About, Unknown> {
    let mut command = cargo(root).ok_or(Unknown::Missing(Missing::Rust))?;
    command.args(["metadata", "--no-deps", "--format-version=1"]);
    let failed = |lines: &[String]| Problem::of_cargo(lines, root).map_or(Unknown::Stopped, Unknown::Problem);
    let (mut out, mut err) = handle
        .start(&mut command, Stdio::null())
        .map_err(|error| failed(&[format!("can't run cargo: {error}")]))?
        .ok_or(Unknown::Stopped)?;
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = err.read_to_string(&mut text);
        text
    });
    let mut text = String::new();
    let _ = out.read_to_string(&mut text);
    let errors = errors.join().unwrap_or_default();
    match (handle.wait(), serde_json::from_str(&text)) {
        (Some(0), Ok(list)) => Ok(read_about(&list, root)),
        _ if handle.is_stopped() => Err(Unknown::Stopped),
        _ => Err(failed(&errors.lines().map(plain).collect::<Vec<_>>())),
    }
}

fn read_about(list: &Value, root: &Path) -> About {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let mut programs: Vec<(u8, Program)> = Vec::new();
    for package in list["packages"].as_array().into_iter().flatten() {
        let here = Path::new(&text(&package["manifest_path"])) == root.join("Cargo.toml");
        let first = package["default_run"].as_str().or(package["name"].as_str());
        for target in package["targets"].as_array().into_iter().flatten() {
            let example = target["kind"][0] == "example";
            // An example that is a library has no program.
            if target["crate_types"][0] != "bin" || !(example || target["kind"][0] == "bin") {
                continue;
            }
            let rank = match (here, example, target["name"].as_str() == first) {
                (true, false, true) => 0,
                (true, false, false) => 1,
                (false, false, _) => 2,
                _ => 3,
            };
            let features = target["required-features"].as_array().into_iter().flatten();
            let program = Program {
                name: text(&target["name"]),
                package: text(&package["name"]),
                example,
                features: features.map(text).collect(),
            };
            programs.push((rank, program));
        }
    }
    programs.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    About {
        base: PathBuf::from(text(&list["workspace_root"])),
        programs: programs.into_iter().map(|(_, program)| program).collect(),
        on_battery: on_battery(),
    }
}

fn on_battery() -> bool {
    if cfg!(target_os = "linux") {
        let all = std::fs::read_dir("/sys/class/power_supply")
            .into_iter()
            .flatten()
            .flatten();
        let says = |file: PathBuf| std::fs::read_to_string(file).unwrap_or_default();
        let supplies: Vec<PathBuf> = all.map(|entry| entry.path()).collect();
        let battery = supplies.iter().any(|s| says(s.join("status")).trim() == "Discharging");
        return battery && !supplies.iter().any(|s| says(s.join("online")).trim() == "1");
    }
    let (program, args, answer): (_, &[&str], _) = if cfg!(target_os = "macos") {
        ("pmset", &["-g", "batt"], "'Battery Power'")
    } else {
        let ask = "(Get-CimInstance Win32_Battery).BatteryStatus -contains 1";
        ("powershell", &["-NoProfile", "-Command", ask], "True")
    };
    let output = Command::new(program).args(args).stdin(Stdio::null()).output();
    output.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(answer))
}

/// Builds `program` of the project in `root`; `say` hears what cargo has to
/// say.
///
/// # Errors
/// If cargo can't be run at all.
pub fn build(
    root: &Path,
    base: &Path,
    program: &Program,
    handle: &Handle,
    say: &(impl Fn(Said) + Sync),
) -> Result<Outcome, String> {
    let Some(mut command) = cargo(root) else {
        return Ok(Outcome::Missing(Missing::Rust));
    };
    command.args([
        "build",
        "--message-format=json-diagnostic-rendered-ansi",
        "-p",
        &program.package,
    ]);
    command.args([if program.example { "--example" } else { "--bin" }, &program.name]);
    if !program.features.is_empty() {
        command.args(["--features", &program.features.join(",")]);
    }
    // Its progress bar is read below, for "120/243: ponko".
    command
        .env("CARGO_TERM_PROGRESS_WHEN", "always")
        .env("CARGO_TERM_PROGRESS_WIDTH", "160");
    command.env("CARGO_TERM_COLOR", "always");
    let begun = SystemTime::now();
    let Some((out, err)) = handle
        .start(&mut command, Stdio::null())
        .map_err(|e| format!("Can't run cargo: {e}"))?
    else {
        return Ok(Outcome::Stopped);
    };
    let mut file = None;
    let mut libraries = Vec::new();
    let mut found = false;
    let mut linker = false;
    let errors = std::thread::scope(|scope| {
        let errors = scope.spawn(|| read_progress(err, say));
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message["reason"] == "compiler-message" {
                let title = message["message"]["message"].as_str().unwrap_or_default();
                linker |= title.starts_with("linker `") && title.ends_with("not found");
                if let Some(problem) = Problem::read(&message, root, base) {
                    found |= problem.level == crate::log::Level::Error;
                    say(Said::Problem(problem));
                }
            } else if message["reason"] == "compiler-artifact"
                && message["target"]["name"] == program.name.as_str()
                && let Some(program) = message["executable"].as_str()
            {
                file = Some(PathBuf::from(program));
            } else if message["reason"] == "build-script-executed" {
                libraries.extend(libraries_of(&message));
            }
        }
        errors.join().unwrap_or_default()
    });
    let code = handle.wait();
    if handle.is_stopped() {
        return Ok(Outcome::Stopped);
    }
    linker |= errors
        .iter()
        .any(|l| l.contains("xcode-select --install") || l.contains("linker `link.exe` not found"));
    if linker {
        return Ok(Outcome::Missing(Missing::Linker));
    }
    if code != Some(0) {
        if !found && let Some(problem) = Problem::of_cargo(&errors, root) {
            say(Said::Problem(problem));
        }
        return Ok(Outcome::Failed);
    }
    let file = file.ok_or("Cargo built the game, but doesn't say where it is.")?;
    let mut sources = sources(&file);
    for name in ["Cargo.toml", "Cargo.lock", ".cargo/config.toml"] {
        sources.extend(
            [root, base]
                .map(|folder| folder.join(name))
                .into_iter()
                .filter(|f| f.is_file()),
        );
    }
    Ok(Outcome::Built(Built {
        file,
        libraries,
        begun,
        sources,
    }))
}

/// The folders a build script put dynamic libraries into. `cargo run` tells
/// the program about them; whoever starts it otherwise has to.
fn libraries_of(message: &Value) -> Vec<PathBuf> {
    let texts = |key: &str| {
        let list = message[key].as_array().into_iter().flatten();
        list.filter_map(Value::as_str).collect::<Vec<_>>()
    };
    let is_static = |lib: &&str| lib.starts_with("static") || lib.starts_with("framework");
    if texts("linked_libs").iter().all(is_static) {
        return Vec::new();
    }
    let out = message["out_dir"].as_str().unwrap_or("/");
    let folders = texts("linked_paths").into_iter();
    folders
        .map(|path| path.split_once('=').map_or(path, |(_, path)| path))
        .filter(|path| Path::new(path).starts_with(out))
        .map(PathBuf::from)
        .collect()
}

/// Lets `command` find the dynamic libraries in `folders`.
pub fn with_libraries(command: &mut Command, folders: &[PathBuf]) {
    if folders.is_empty() {
        return;
    }
    let name = if cfg!(target_os = "macos") {
        "DYLD_FALLBACK_LIBRARY_PATH"
    } else if cfg!(windows) {
        "PATH"
    } else {
        "LD_LIBRARY_PATH"
    };
    let mut all = folders.to_vec();
    match std::env::var_os(name) {
        Some(before) => all.extend(std::env::split_paths(&before)),
        // Where macOS looks as long as nothing is set.
        None if cfg!(target_os = "macos") => all.extend(["/usr/local/lib", "/usr/lib"].map(PathBuf::from)),
        None => {}
    }
    if let Ok(all) = std::env::join_paths(all) {
        command.env(name, all);
    }
}

/// The files `program` was made from, by the list cargo leaves beside it.
fn sources(program: &Path) -> Vec<PathBuf> {
    let list = std::fs::read_to_string(program.with_extension("d")).unwrap_or_default();
    let Some((_, files)) = list.lines().next().unwrap_or_default().split_once(": ") else {
        return Vec::new();
    };
    // Spaces between two, and `\ ` inside a name.
    let files = files.replace("\\ ", "\0");
    files
        .split(' ')
        .filter(|f| !f.is_empty())
        .map(|f| PathBuf::from(f.replace('\0', " ")))
        .collect()
}

/// Reads what cargo prints: lines, and a bar that it draws over and over.
/// The lines of its last error of its own come back.
fn read_progress(pipe: impl Read, say: &impl Fn(Said)) -> Vec<String> {
    let mut errors: Vec<String> = Vec::new();
    let mut reader = BufReader::new(pipe);
    let mut part = Vec::new();
    loop {
        part.clear();
        // Both ends of a line: `\n`, and the `\r` before the bar is drawn anew.
        let Ok(read) = read_until(&mut reader, &mut part) else {
            break;
        };
        if !read {
            break;
        }
        let raw = String::from_utf8_lossy(&part);
        let line = plain(&raw);
        let line = line.trim_end();
        if let Some((done, all, what)) = progress(line) {
            say(Said::Progress(done, all, what));
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        if line.trim_start().starts_with("Blocking waiting for file lock") {
            say(Said::Waiting);
        }
        // Said better by the list of problems.
        let counts = line.starts_with("warning: `") && line.contains(" generated ");
        if counts {
            continue;
        }
        if line.starts_with("error") {
            errors.clear();
        }
        if line.starts_with("error") || !errors.is_empty() {
            errors.push(line.to_string());
        }
        say(Said::Line(line.to_string()));
    }
    errors
}

/// Reads up to a `\n` or `\r`. Whether there was anything.
fn read_until(reader: &mut impl BufRead, into: &mut Vec<u8>) -> std::io::Result<bool> {
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok(!into.is_empty());
        }
        if let Some(end) = bytes.iter().position(|b| matches!(b, b'\n' | b'\r')) {
            into.extend_from_slice(&bytes[..end]);
            reader.consume(end + 1);
            return Ok(true);
        }
        let all = bytes.len();
        into.extend_from_slice(bytes);
        reader.consume(all);
    }
}

/// `Building [====>   ] 120/243: ponko, serde`.
fn progress(line: &str) -> Option<(usize, usize, String)> {
    let (_, rest) = line.trim_start().strip_prefix("Building [")?.split_once("] ")?;
    let (count, names) = rest.split_once(':').unwrap_or((rest, ""));
    let (done, all) = count.trim().split_once('/')?;
    Some((done.parse().ok()?, all.parse().ok()?, names.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_that_come_with_a_dependency_are_found() {
        let message = |libs: &[&str]| {
            serde_json::json!({
                "linked_libs": libs,
                "linked_paths": ["native=/b/steam/out", "/usr/lib"],
                "out_dir": "/b/steam/out",
            })
        };
        assert_eq!(
            libraries_of(&message(&["dylib=steam_api"])),
            [Path::new("/b/steam/out")]
        );
        assert!(libraries_of(&message(&["static=ring", "framework=Metal"])).is_empty());
        assert!(libraries_of(&message(&[])).is_empty());
    }

    #[test]
    fn cargos_bar_says_how_far_it_is() {
        let bar = "    Building [=======>      ] 120/243: ponko, serde(build)";
        assert_eq!(progress(bar), Some((120, 243, "ponko, serde(build)".into())));
        assert_eq!(progress("    Finished `dev` profile in 3 s"), None);
    }

    #[test]
    fn the_projects_own_program_comes_first() {
        let root = Path::new("/reef");
        let target = |name: &str, kind: &str| serde_json::json!({ "name": name, "kind": [kind], "crate_types": [if kind == "lib" { "lib" } else { "bin" }] });
        let list = serde_json::json!({
            "workspace_root": "/reef",
            "packages": [
                { "name": "tools", "manifest_path": "/reef/tools/Cargo.toml", "targets": [target("a-tool", "bin")] },
                { "name": "reef", "manifest_path": "/reef/Cargo.toml", "targets":
                    [target("reef", "lib"), target("demo", "example"), target("bot", "bin"), target("reef", "bin")] },
            ],
        });
        let names: Vec<String> = read_about(&list, root).programs.into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["reef", "bot", "a-tool", "demo"]);
    }
}
