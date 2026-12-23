//! The lines of the Log panel: what cargo, the game and the editor said.

use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Build,
    Game,
    Editor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub level: Level,
    pub source: Source,
    pub text: String,
    /// `src/lib.rs:42`, if the line points into a file of the project.
    pub place: Option<(String, u32)>,
}

/// The most lines kept; the oldest go first.
const KEEP: usize = 20_000;

#[derive(Debug, Default)]
pub struct Log {
    lines: VecDeque<Line>,
    /// Goes up with every change.
    revision: u64,
    /// The level the last lines of a multi-line message have.
    carried: Option<Level>,
}

impl Log {
    pub fn lines(&self) -> &VecDeque<Line> {
        &self.lines
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn count(&self, level: Level) -> usize {
        self.lines
            .iter()
            .filter(|l| l.level == level && !l.text.starts_with(' '))
            .count()
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.carried = None;
        self.revision += 1;
    }

    /// Adds a line as cargo or the game printed it.
    pub fn print(&mut self, source: Source, text: &str) {
        let text = without_colors(text);
        let level = level_of(source, &text);
        // The body of a compiler message is as grave as its first line.
        let level = match level {
            Some(level) => {
                self.carried = Some(level);
                level
            }
            None if source == Source::Build && !text.trim().is_empty() => self.carried.unwrap_or(Level::Info),
            None => {
                self.carried = None;
                Level::Info
            }
        };
        let place = place_in(&text);
        self.add(Line {
            level,
            source,
            text,
            place,
        });
    }

    pub fn add(&mut self, line: Line) {
        self.lines.push_back(line);
        if self.lines.len() > KEEP {
            self.lines.pop_front();
        }
        self.revision += 1;
    }

    /// A line of the editor's own.
    pub fn say(&mut self, level: Level, text: impl Into<String>) {
        self.add(Line {
            level,
            source: Source::Editor,
            text: text.into(),
            place: None,
        });
    }
}

fn level_of(source: Source, text: &str) -> Option<Level> {
    let start = text.trim_start();
    let begins = |words: &[&str]| words.iter().any(|w| start.starts_with(w));
    if begins(&["error", "ERROR", "Error"]) || start.contains(" panicked at ") || begins(&["[ERROR"]) {
        return Some(Level::Error);
    }
    if begins(&["warning", "WARN", "Warning", "[WARN"]) {
        return Some(Level::Warn);
    }
    // "   Compiling ...", "    Finished ...": a cargo message of its own.
    let progress = [
        "Compiling",
        "Finished",
        "Checking",
        "Running",
        "Updating",
        "Locking",
        "Downloading",
        "Blocking",
    ];
    (source == Source::Build && begins(&progress)).then_some(Level::Info)
}

/// The file and line a compiler message or a panic names.
fn place_in(text: &str) -> Option<(String, u32)> {
    let at = text
        .split_once("--> ")
        .or_else(|| text.split_once(" panicked at "))
        .map(|(_, at)| at.trim())?;
    let mut parts = at.split(':');
    let file = parts.next()?;
    let line = parts.next()?.parse().ok()?;
    file.ends_with(".rs").then(|| (file.to_string(), line))
}

/// Text without the escapes that colour a terminal.
fn without_colors(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ ... letter
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compiler_message_is_one_error_with_its_place() {
        let mut log = Log::default();
        for line in [
            "   Compiling reef v0.1.0",
            "\u{1b}[1m\u{1b}[31merror[E0425]\u{1b}[0m: cannot find value `speed`",
            "  --> src/lib.rs:42:9",
            "   |",
            "",
            "    Finished",
        ] {
            log.print(Source::Build, line);
        }
        let levels: Vec<Level> = log.lines().iter().map(|l| l.level).collect();
        use Level::{Error, Info};
        assert_eq!(levels, [Info, Error, Error, Error, Info, Info]);
        assert_eq!(log.lines()[2].place, Some(("src/lib.rs".into(), 42)));
        assert!(log.lines()[1].text.starts_with("error[E0425]"));
        assert_eq!(log.count(Error), 1);
        log.print(Source::Game, "thread 'main' panicked at src/main.rs:7:5:");
        assert_eq!(log.lines()[6].place, Some(("src/main.rs".into(), 7)));
    }
}
