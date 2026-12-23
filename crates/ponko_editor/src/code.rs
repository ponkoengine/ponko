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
