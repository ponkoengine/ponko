//! `ponko run`: starts the game as `cargo run` does; with `--hot` its code
//! can change while it runs ([`ponko_cli::hot`]); with `--web` it plays in the
//! browser ([`crate::package::serve`]).

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use crate::clip::FreshData;
use crate::package::serve::{self, Serve};
use ponko_cli::fetch::asked;
use ponko_cli::hot::{self, Hot, Ready, Said, Wanted};

pub(crate) const USAGE: &str = "\
ponko run: start the game

Usage: ponko run [<project>] [--hot] [options] [-- <arguments of the game>]
       ponko run [<project>] --web [--lan] [--threads] [options]

With --hot the game keeps running while you change its code: save, and the
new code of a system runs from the next frame on, with everything in the
game as it was. A change that can't go into a running game (the fields of a
component, `main`) starts it again and says why.

With --web the game plays in your browser. Saving its code builds it again
and loads the page again; a saved asset changes in the running game. What
is missing for it (Rust's web target, the right wasm-bindgen) is fetched.

Arguments:
  <project>           The game's folder; without it the one you are in

Options:
  --hot               Change code while the game runs (debug builds)
  --web               Play in the browser
  --lan               With --web: let phones and others on your network play
  --port <number>     With --web: the port (default: the first free from 8000)
  --threads           With --web: a build with worker threads (nightly Rust)
  --no-open           With --web: don't open the page by itself
  --yes               Fetch what is missing without asking (--hot: the helper
                      `dx`, 30 MB; --web: parts of Rust)
  --bin <name>        The program, if there are several
  --example <name>    An example instead
  --record-input <file>
                      Write down what you press, for `ponko clip`. The game
                      starts without your saved games and settings
  -p, --package <name>
  --features <list>   Features of the game to turn on
  --release           An optimized build; not with --hot

Guide: https://ponko.dev/guide/hot-patching.html and
       https://ponko.dev/guide/web.html";

#[derive(Debug, Default, PartialEq)]
struct Options {
    project: Option<PathBuf>,
    hot: bool,
    web: bool,
    lan: bool,
    port: Option<u16>,
    threads: bool,
    no_open: bool,
    yes: bool,
    release: bool,
    program: Option<String>,
    example: bool,
    package: Option<String>,
    features: Vec<String>,
    record_input: Option<PathBuf>,
    args: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let mut value = || {
                let value = rest.next().cloned();
                value.ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))
            };
            match arg.as_str() {
                "--" => {
                    options.args = rest.cloned().collect();
                    break;
                }
                "--hot" => options.hot = true,
                "--web" => options.web = true,
                "--lan" => options.lan = true,
                "--threads" => options.threads = true,
                "--no-open" => options.no_open = true,
                "--port" => {
                    let port = value()?;
                    let number = port
                        .parse()
                        .map_err(|_| format!("--port takes a number, not `{port}`"))?;
                    options.port = Some(number);
                }
                "--yes" | "-y" => options.yes = true,
                "--release" => options.release = true,
                "--bin" => options.program = Some(value()?),
                "--example" => (options.program, options.example) = (Some(value()?), true),
                "-p" | "--package" => options.package = Some(value()?),
                "--record-input" => options.record_input = Some(value()?.into()),
                "--features" => options.features.extend(value()?.split([',', ' ']).map(str::to_string)),
                other if other.starts_with('-') => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
                path if options.project.is_none() => options.project = Some(path.into()),
                path => return Err(format!("one project only, not also {path}\n\n{USAGE}")),
            }
        }
        if options.hot && options.release {
            return Err("--hot needs a debug build: leave --release out".into());
        }
        if options.web && options.hot {
            return Err("--hot is for the desktop; with --web the page loads again when you save".into());
        }
        if options.record_input.is_some() && (options.hot || options.web) {
            return Err("--record-input is for a plain run: leave --hot and --web out".into());
        }
        if options.web && !options.args.is_empty() {
            return Err("a game in a browser gets no arguments".into());
        }
        if !options.web && (options.lan || options.threads || options.no_open || options.port.is_some()) {
            return Err("--lan, --port, --threads and --no-open are for --web".into());
        }
        Ok(options)
    }
}

/// Runs `ponko run` with `args`; returns what to print at the end.
pub(crate) fn run(args: &[String], cwd: &Path) -> Result<String, String> {
    if args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "-h" || a == "--help")
    {
        return Ok(USAGE.to_string());
    }
    start_game(args, cwd, &[])
}

/// [`run`], with environment variables for the game.
pub(crate) fn start_game(args: &[String], cwd: &Path, envs: &[(&str, OsString)]) -> Result<String, String> {
    let options = Options::parse(args)?;
    let root = options
        .project
        .as_ref()
        .map_or_else(|| cwd.to_path_buf(), |p| cwd.join(p));
    if !root.join("Cargo.toml").is_file() {
        return Err(format!(
            "{} has no Cargo.toml: go to the game's folder, or make a game with `ponko new`",
            root.display()
        ));
    }
    if options.web {
        serve::run(for_web(options), &root)
    } else if options.hot {
        run_hot(&options, root)
    } else if let Some(file) = &options.record_input {
        let data = FreshData::new();
        let mut envs = envs.to_vec();
        envs.extend([("PONKO_RECORD_INPUT", cwd.join(file).into()), data.env()]);
        run_once(&options, &root, &envs)
    } else {
        run_once(&options, &root, envs)
    }
}

fn for_web(options: Options) -> Serve {
    let (bin, example) = match options.example {
        true => (None, options.program),
        false => (options.program, None),
    };
    Serve {
        options: crate::package::Options {
            bin,
            example,
            package: options.package,
            features: Some(options.features.join(",")).filter(|f| !f.is_empty()),
            profile: options.release.then(|| "release".into()),
            threads: options.threads,
            ..Default::default()
        },
        yes: options.yes,
        lan: options.lan,
        port: options.port,
        open: !options.no_open && serve::somebody_watches(),
    }
}

fn run_once(options: &Options, root: &Path, envs: &[(&str, OsString)]) -> Result<String, String> {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.arg("run").current_dir(root).envs(envs.iter().cloned());
    if options.release {
        command.arg("--release");
    }
    if let Some(package) = &options.package {
        command.args(["-p", package]);
    }
    if let Some(program) = &options.program {
        command.args([if options.example { "--example" } else { "--bin" }, program]);
    }
    if !options.features.is_empty() {
        command.args(["--features", &options.features.join(",")]);
    }
    let status = command.arg("--").args(&options.args).status();
    ended(status.map_err(|e| format!("can't run cargo: {e}"))?)
}

fn ended(status: std::process::ExitStatus) -> Result<String, String> {
    if status.success() {
        Ok(String::new())
    } else {
        Err(format!("the game ended with {status}"))
    }
}

/// The `dx` there is, or a new one if the person wants it.
fn helper(yes: bool) -> Result<PathBuf, String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(dx) = hot::find(&std::env::split_paths(&path).collect::<Vec<_>>()) {
        return Ok(dx);
    }
    let get = asked(hot::QUESTION, yes).map_err(|why| format!("{why} Say so with `ponko run --hot --yes`."))?;
    if !get {
        return Err("nothing was fetched; `ponko run` without --hot needs no helper".into());
    }
    eprintln!("ponko: fetching dx...");
    hot::install()
}

/// The game that runs, which ends with this command.
struct Game(Child);

impl Drop for Game {
    fn drop(&mut self) {
        // It may have ended by itself.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_hot(options: &Options, root: PathBuf) -> Result<String, String> {
    let wanted = Wanted {
        root: root.clone(),
        package: options.package.clone(),
        program: options.program.clone(),
        example: options.example,
        features: options.features.clone(),
        dx: helper(options.yes)?,
        path: None,
    };
    eprintln!("ponko: building the game so that its code can change while it runs (the first time takes minutes)");
    if !cfg!(target_os = "macos") {
        eprintln!(
            "ponko: this was only tried on macOS so far, so it may not work here; without --hot the game starts as usual"
        );
    }
    let (send, said) = channel();
    let _hot = Hot::start(wanted, move |what| {
        // Nobody listens once the game has ended.
        let _ = send.send(what);
    })
    .map_err(|e| format!("can't wait for the game: {e}"))?;
    let mut game: Option<Game> = None;
    let mut progress = Progress::default();
    loop {
        match said.recv_timeout(Duration::from_millis(50)) {
            Ok(Said::Progress(done, all, what)) => progress.show(done, all, &what),
            Ok(Said::Line(line)) => progress.line(&line),
            Ok(Said::Ready(ready)) => {
                progress.line("ponko: the game runs; save a file of its code to change it");
                // The old one first: two would fight over saves and ports.
                drop(game.take());
                game = Some(start(&ready, options, &root)?);
            }
            Ok(Said::Patched(took, ran_already)) => {
                progress.line(&format!("ponko: new code runs ({} ms after saving)", took.as_millis()));
                if !ran_already.is_empty() {
                    let names = ran_already.join("`, `");
                    progress.line(&format!(
                        "ponko: `{names}` ran at the start of the game: start it again to see that change"
                    ));
                }
            }
            Ok(Said::Restart(why)) => progress.line(&format!("ponko: the game starts again: {why}")),
            Ok(Said::Failed) => progress.line(if game.is_some() {
                "ponko: that doesn't compile; the game goes on with the code it has"
            } else {
                "ponko: that doesn't compile; save a change to try again"
            }),
            Ok(Said::Over(why)) => return Err(why),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err("the building of the game stopped".into()),
        }
        if let Some(Game(child)) = &mut game
            && let Some(status) = child.try_wait().map_err(|e| e.to_string())?
        {
            return ended(status);
        }
    }
}

fn start(ready: &Ready, options: &Options, root: &Path) -> Result<Game, String> {
    let mut command = Command::new(&ready.file);
    command
        .args(&options.args)
        .envs(ready.envs.iter().cloned())
        .current_dir(root);
    let child = command.spawn();
    child
        .map(Game)
        .map_err(|e| format!("can't start {}: {e}", ready.file.display()))
}

/// One line that counts up in a terminal, and nothing in a file.
#[derive(Default)]
struct Progress {
    shown: bool,
}

impl Progress {
    fn show(&mut self, done: usize, all: usize, what: &str) {
        if std::io::stderr().is_terminal() {
            eprint!("\r\x1b[K  building {done} of {all}: {what}");
            let _ = std::io::stderr().flush();
            self.shown = true;
        }
    }

    fn line(&mut self, text: &str) {
        if std::mem::take(&mut self.shown) {
            eprint!("\r\x1b[K");
        }
        eprintln!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_follows_two_dashes_is_the_games() {
        let args = [
            "my-game",
            "--hot",
            "--example",
            "arena",
            "--features",
            "a,b",
            "--",
            "--hot",
            "x",
        ];
        let options = Options::parse(&args.map(str::to_string)).unwrap();
        assert!(options.hot && options.example);
        assert_eq!(options.program.as_deref(), Some("arena"));
        assert_eq!(options.features, ["a", "b"]);
        assert_eq!(options.args, ["--hot", "x"]);
        let both = Options::parse(&["--hot".into(), "--release".into()]).unwrap_err();
        assert!(both.contains("debug build"), "{both}");
    }

    #[test]
    fn a_web_run_takes_the_program_and_its_own_options() {
        let parse = |args: &[&str]| Options::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let web = parse(&[
            "--web",
            "--lan",
            "--port",
            "9000",
            "--example",
            "arena",
            "--features",
            "a,b",
        ])
        .unwrap();
        let web = for_web(web);
        assert_eq!((web.lan, web.port), (true, Some(9000)));
        assert_eq!((web.options.bin, web.options.example.as_deref()), (None, Some("arena")));
        assert_eq!(web.options.features.as_deref(), Some("a,b"));
        for (args, why) in [
            (&["--lan"][..], "for --web"),
            (&["--web", "--hot"], "for the desktop"),
            (&["--web", "--port", "x"], "a number"),
            (&["--web", "--", "x"], "no arguments"),
        ] {
            let said = parse(args).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }
}
