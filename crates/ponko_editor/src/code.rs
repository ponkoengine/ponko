//! The game's code: finding where something is written, and opening it in
//! the program the system has for it.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the type `name` is declared under `folder`: the file and the line,
/// counted from 1.
pub fn find(folder: &Path, name: &str) -> Option<(PathBuf, usize)> {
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
                return Some((file, line));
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

/// Opens `file` in the system's program for it.
///
/// # Errors
/// If there is none.
pub fn open(file: &Path) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        let mut open = Command::new("open");
        open.arg(file);
        open
    } else if cfg!(windows) {
        let mut open = Command::new("explorer");
        open.arg(file);
        open
    } else {
        let mut open = Command::new("xdg-open");
        open.arg(file);
        open
    };
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Programs for code that open a file at a line: the command, the name of
/// the app on macOS, and whether the line follows the file without `-g`.
const EDITORS: [(&str, &str, bool); 7] = [
    ("code", "Visual Studio Code", false),
    ("cursor", "Cursor", false),
    ("zed", "Zed", true),
    ("subl", "Sublime Text", true),
    ("codium", "VSCodium", false),
    ("windsurf", "Windsurf", false),
    ("rustrover", "RustRover", false),
];

/// Opens `file` at `line`, counted from 1, in the person's editor for code
/// if it is one that can, else in the system's program for it.
///
/// # Errors
/// If there is none.
pub fn open_at(file: &Path, line: usize) -> std::io::Result<()> {
    let wanted = ["VISUAL", "EDITOR"].iter().filter_map(|name| std::env::var(name).ok());
    let wanted: Vec<String> = wanted.collect();
    let is_wanted = |command: &str| {
        wanted
            .iter()
            .any(|w| w.split(['/', '\\', ' ']).any(|part| part == command))
    };
    let mut editors = EDITORS.to_vec();
    editors.sort_by_key(|(command, ..)| !is_wanted(command));
    for (command, app, plain) in editors {
        let Some(program) = program(command, app) else {
            continue;
        };
        let mut start = Command::new(program);
        if command == "rustrover" {
            start.arg("--line").arg(line.to_string()).arg(file);
        } else {
            let mut at = file.as_os_str().to_owned();
            at.push(format!(":{line}"));
            if !plain {
                start.arg("-g");
            }
            start.arg(at);
        }
        if let Ok(mut child) = start.spawn() {
            std::thread::spawn(move || child.wait());
            return Ok(());
        }
    }
    open(file)
}

/// Where `command` is: on the path, or in the app on macOS, where a program
/// started from the desktop doesn't have the shell's path.
fn program(command: &str, app: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&paths)
        .flat_map(|folder| {
            endings
                .iter()
                .map(move |ending| folder.join(format!("{command}{ending}")))
        })
        .find(|file| file.is_file());
    if on_path.is_some() || !cfg!(target_os = "macos") {
        return on_path;
    }
    let inside = match command {
        "zed" => "MacOS/cli".to_string(),
        "subl" => "SharedSupport/bin/subl".to_string(),
        "rustrover" => "MacOS/rustrover".to_string(),
        command => format!("Resources/app/bin/{command}"),
    };
    let home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
    let mut folders = std::iter::once(PathBuf::from("/Applications")).chain(home);
    folders.find_map(|folder| {
        let file = folder.join(format!("{app}.app/Contents/{inside}"));
        file.is_file().then_some(file)
    })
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
}
