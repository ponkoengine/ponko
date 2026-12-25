//! `ponko editor`: starts the editor (`crates/ponko_editor`). It is a
//! program of its own: the one installed beside this one, else the one of
//! an engine checkout, which is built first.

use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const USAGE: &str = "\
ponko editor: make and edit games

Usage: ponko editor [<project>] [--open <file>]
       ponko editor <project> --run <commands.json> [--save <level>]

Opens the editor: its start screen, or a project. In a project's folder
`ponko editor` opens that project.

Arguments:
  <project>       The game's folder

Options:
  --open <file>   A level or another file of its assets folder to open
  --run <file>    Changes the level without a window: does the requests in
                  the file, as an open editor does them for a script, and
                  prints the answers (- reads them from what is piped in)
  --save <level>  Saves the level under this name when all of them worked

From a checkout of the engine the editor is built the first time, which
takes some minutes; after that it opens at once.

Guide: https://ponko.dev/guide/new-editor.html";

/// What the editor's program is called.
const PROGRAM: &str = "ponko_editor";

/// The checkout `from` is in: the closest folder around it that has the
/// editor's crate.
fn checkout(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|folder| folder.join("crates").join(PROGRAM).join("Cargo.toml").is_file())
        .map(Path::to_path_buf)
}

/// The command that starts the editor with `args`: the program in `beside`,
/// else the first of `places` that is in a checkout.
fn command(args: &[String], beside: Option<&Path>, places: &[&Path]) -> Result<Command, String> {
    let program = format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX);
    if let Some(program) = beside.map(|folder| folder.join(program)).filter(|p| p.is_file()) {
        let mut command = Command::new(program);
        command.args(args);
        return Ok(command);
    }
    let Some(root) = places.iter().find_map(|place| checkout(place)) else {
        return Err(
            "the editor isn't installed beside this program. Get it from a checkout of the engine:\n  \
                    git clone https://github.com/ponkoengine/ponko\n  \
                    cargo install --path ponko/crates/ponko_editor"
                .into(),
        );
    };
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    // Optimized: large levels are worth the longer first build.
    command
        .args(["run", "--quiet", "--release", "-p", PROGRAM, "--manifest-path"])
        .arg(root.join("Cargo.toml"))
        .arg("--")
        .args(args);
    Ok(command)
}

/// Runs `ponko editor` with `args`; returns what to print.
pub(crate) fn run(args: &[String], cwd: &Path) -> Result<String, String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(USAGE.to_string());
    }
    let mut args = args.to_vec();
    let mut project = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--open" | "--run" | "--save" => {
                rest.next().ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))?;
            }
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
            path if !project && cwd.join(path).join("Cargo.toml").is_file() => project = true,
            path if !project => return Err(format!("{path} has no Cargo.toml: it isn't a project")),
            _ => return Err(format!("one project only\n\n{USAGE}")),
        }
    }
    // The project one stands in; the engine's own checkout isn't one.
    if !project && cwd.join("Cargo.toml").is_file() && checkout(cwd).as_deref() != Some(cwd) {
        args.insert(0, ".".into());
    }
    let own = std::env::current_exe().ok();
    let beside = own.as_deref().and_then(Path::parent);
    let mut command = command(&args, beside, &[cwd, Path::new(env!("CARGO_MANIFEST_DIR"))])?;
    if command.get_args().any(|a| a == "--manifest-path") {
        eprintln!("Starting the editor (the first time it is built, which takes some minutes)...");
    }
    let status = command
        .current_dir(cwd)
        .status()
        .map_err(|e| format!("can't start the editor: {e}"))?;
    if status.success() {
        Ok(String::new())
    } else {
        Err(format!("the editor ended with {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(command: &Command) -> String {
        let words = command.get_args().map(|a| a.to_string_lossy().into_owned());
        words.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_checkout_builds_and_runs_its_editor() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let args = ["my-game".to_string(), "--open".into(), "levels/main.json".into()];
        let command = command(&args, None, &[Path::new("/"), here]).unwrap();
        let words = words(&command);
        assert!(words.starts_with("run --quiet --release -p ponko_editor"), "{words}");
        assert!(words.ends_with("-- my-game --open levels/main.json"), "{words}");
    }

    #[test]
    fn without_an_editor_the_error_says_how_to_get_one() {
        let error = command(&[], None, &[Path::new("/")]).unwrap_err();
        assert!(error.contains("cargo install --path"), "{error}");
    }

    #[test]
    fn a_folder_without_a_project_is_an_error() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let error = run(&["no-such-game".into()], here).unwrap_err();
        assert!(error.contains("no Cargo.toml"), "{error}");
        assert!(run(&["--fast".into()], here).unwrap_err().contains("unknown option"));
        assert!(
            run(&["--run".into()], here)
                .unwrap_err()
                .contains("--run needs a value")
        );
    }
}
