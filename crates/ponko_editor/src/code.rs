//! The game's code: finding where something is written, and opening it at
//! the line in the person's own code editor.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::cargo::on_path;

/// Where the type `name` is declared under `folder`: the file and the line,
/// counted from 1.
pub fn find(folder: &Path, name: &str) -> Option<(PathBuf, u32)> {
    let mut open = vec![folder.to_path_buf()];
    while let Some(folder) = open.pop() {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // Links are not followed: they may lead back here.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                open.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
        files.sort();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            if let Some(line) = declared(&text, name) {
                return Some((file, u32::try_from(line).unwrap_or(1)));
            }
        }
    }
    None
}

fn declared(text: &str, name: &str) -> Option<usize> {
    let declares = |line: &str| {
        let mut words = line
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty());
        words.any(|word| matches!(word, "struct" | "enum")) && words.next() == Some(name)
    };
    text.lines()
        .position(|line| !line.trim_start().starts_with("//") && declares(line))
        .map(|at| at + 1)
}

/// The choice of whatever the system opens such files with.
pub const SYSTEM: &str = "System default";

/// A code editor the editor knows how to start.
struct Known {
    name: &'static str,
    /// What it is called on a command line.
    programs: &'static [&'static str],
    /// Where macOS apps have that, for those who never put it on their path.
    app: &'static str,
    /// Arguments with `{file}`, `{line}`, `{column}` and `{folder}`, the
    /// project's.
    args: &'static [&'static str],
    terminal: bool,
}

const KNOWN: [Known; 11] = {
    const fn known(
        name: &'static str,
        programs: &'static [&'static str],
        app: &'static str,
        args: &'static [&'static str],
    ) -> Known {
        Known {
            name,
            programs,
            app,
            args,
            terminal: false,
        }
    }
    const CODE: &[&str] = &["{folder}", "--goto", "{file}:{line}:{column}"];
    const PLACE: &[&str] = &["{folder}", "{file}:{line}:{column}"];
    const VIM: &[&str] = &["+{line}", "{file}"];
    [
        known(
            "VS Code",
            &["code"],
            "Visual Studio Code.app/Contents/Resources/app/bin/code",
            CODE,
        ),
        known(
            "VSCodium",
            &["codium"],
            "VSCodium.app/Contents/Resources/app/bin/codium",
            CODE,
        ),
        known(
            "Cursor",
            &["cursor"],
            "Cursor.app/Contents/Resources/app/bin/cursor",
            CODE,
        ),
        known("Zed", &["zed", "zeditor"], "Zed.app/Contents/MacOS/cli", PLACE),
        known(
            "RustRover",
            &["rustrover", "rustrover64"],
            "RustRover.app/Contents/MacOS/rustrover",
            &["--line", "{line}", "{file}"],
        ),
        known(
            "Sublime Text",
            &["subl"],
            "Sublime Text.app/Contents/SharedSupport/bin/subl",
            &["{file}:{line}:{column}"],
        ),
        known(
            "Emacs",
            &["emacsclient"],
            "",
            &["-n", "-a", "emacs", "+{line}:{column}", "{file}"],
        ),
        known("MacVim", &["mvim"], "MacVim.app/Contents/bin/mvim", VIM),
        Known {
            terminal: true,
            ..known("Neovim", &["nvim"], "", VIM)
        },
        Known {
            terminal: true,
            ..known("Vim", &["vim"], "", VIM)
        },
        Known {
            terminal: true,
            ..known("Helix", &["hx", "helix"], "", &["{file}:{line}:{column}"])
        },
    ]
};

/// One that is installed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: &'static str,
    program: PathBuf,
}

/// Every known code editor that is installed.
fn installed() -> Vec<Installed> {
    let all = KNOWN.iter();
    all.filter_map(|known| {
        let program = known
            .programs
            .iter()
            .find_map(|p| on_path(p))
            .or_else(|| app(known.app))?;
        Some(Installed {
            name: known.name,
            program,
        })
    })
    .collect()
}

/// [`installed`], looked for once.
pub fn installed_once() -> &'static [Installed] {
    static ALL: std::sync::OnceLock<Vec<Installed>> = std::sync::OnceLock::new();
    ALL.get_or_init(installed)
}

fn app(inside: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") || inside.is_empty() {
        return None;
    }
    let own = std::env::home_dir().map(|home| home.join("Applications"));
    let folders = [PathBuf::from("/Applications")].into_iter().chain(own);
    folders.map(|folder| folder.join(inside)).find(|file| file.is_file())
}

/// Opens `file` at a line. `with` is the name of a known editor or a
/// command with `{file}` and `{line}` in it.
///
/// # Errors
/// If that can't be started.
pub fn open(with: &str, folder: &Path, file: &Path, line: u32, column: u32) -> Result<(), String> {
    let fill = |arg: &str| {
        arg.replace("{folder}", &folder.display().to_string())
            .replace("{file}", &file.display().to_string())
            .replace("{line}", &line.to_string())
            .replace("{column}", &column.to_string())
    };
    let known = KNOWN.iter().find(|k| k.name == with);
    let mut command = if let Some(known) = known {
        let here = installed_once().iter().find(|i| i.name == with);
        let program = &here.ok_or_else(|| format!("{with} isn't installed any more."))?.program;
        let args: Vec<String> = known.args.iter().map(|a| fill(a)).collect();
        if known.terminal {
            in_terminal(program, &args)?
        } else {
            let mut command = Command::new(program);
            command.args(args);
            command
        }
    } else {
        let mut words = crate::runner::words(with).into_iter();
        let program = words.next().ok_or("The command for the code editor is empty.")?;
        let mut args: Vec<String> = words.map(|w| fill(&w)).collect();
        if !with.contains("{file}") {
            args.push(file.display().to_string());
        }
        let mut command = Command::new(on_path(&program).unwrap_or_else(|| PathBuf::from(&program)));
        command.args(args);
        command
    };
    command.current_dir(folder);
    start(command).map_err(|e| format!("Can't start {with}: {e}"))
}

fn start(mut command: Command) -> std::io::Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn()?;
    // Nobody waits for it, but it has to be waited for once it ends.
    let _ = std::thread::Builder::new()
        .name("code editor".into())
        .spawn(move || child.wait());
    Ok(())
}

/// A terminal window with `program` in it.
fn in_terminal(program: &Path, args: &[String]) -> Result<Command, String> {
    if cfg!(target_os = "macos") {
        let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let mut line = quote(&program.display().to_string());
        for arg in args {
            line = format!("{line} {}", quote(arg));
        }
        let line = line.replace('\\', "\\\\").replace('"', "\\\"");
        let mut command = Command::new("osascript");
        command.args(["-e", &format!("tell application \"Terminal\" to do script \"{line}\"")]);
        command.args(["-e", "tell application \"Terminal\" to activate"]);
        return Ok(command);
    }
    let own = std::env::var("TERMINAL").unwrap_or_default();
    let terminals: [(&str, &[&str]); 9] = [
        (&own, &["-e"]),
        ("wt", &[]),
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("foot", &[]),
        ("xterm", &["-e"]),
    ];
    let mut all = terminals.iter().filter(|(name, _)| !name.is_empty());
    let (terminal, before) = all
        .find_map(|(name, before)| Some((on_path(name)?, before)))
        .ok_or("No terminal was found to open it in. Set the variable TERMINAL.")?;
    let mut command = Command::new(terminal);
    command.args(*before).arg(program).args(args);
    Ok(command)
}

/// Opens `file` with whatever the system has for it, when no code editor
/// was found.
///
/// # Errors
/// If there is nothing.
pub fn open_with_system(file: &Path) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(program);
    command.arg(file);
    start(command).map_err(|e| format!("Can't open {}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_is_found_where_it_is_declared() {
        let text =
            "// struct Crab is below\n#[derive(Component)]\npub struct CrabHouse;\npub(crate) struct Crab {\n}\n";
        assert_eq!(declared(text, "Crab"), Some(4));
        assert_eq!(declared(text, "CrabHouse"), Some(3));
        assert_eq!(declared(text, "Fish"), None);
    }

    /// With spaces in the path, which no shell may take apart.
    #[cfg(unix)]
    #[test]
    fn a_command_of_ones_own_gets_the_file_and_the_line() {
        use std::os::unix::fs::PermissionsExt;
        let folder = crate::settings::folder().unwrap().join("own code editor");
        std::fs::create_dir_all(&folder).unwrap();
        let (script, said) = (folder.join("edit"), folder.join("said"));
        let _ = std::fs::remove_file(&said);
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf '%s|%s' \"$1\" \"$2\" > half && mv half said\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, PermissionsExt::from_mode(0o755)).unwrap();
        let with = format!("\"{}\" --at {{file}}:{{line}}:{{column}}", script.display());
        let file = folder.join("src/patrol.rs");
        open(&with, &folder, &file, 25, 13).unwrap();
        let begun = std::time::Instant::now();
        while !said.exists() && begun.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let said = std::fs::read_to_string(&said).unwrap();
        assert_eq!(said, format!("--at|{}:25:13", file.display()));
    }
}
