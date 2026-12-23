//! What the Log panel shows: what the game and the editor said, what cargo
//! said, and the problems of the code.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::cargo::Missing;
use crate::problems::{Place, Problem};
use crate::runner::Crash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The game of this player, counted from 0.
    Game(usize),
    Editor,
}

/// The parts of the Log panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// What the compiler finds wrong, and how the game crashed.
    Problems,
    #[default]
    Game,
    Build,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub level: Level,
    pub source: Source,
    pub text: String,
    /// The place in the project the line names, and where in the text.
    pub place: Option<(Place, std::ops::Range<usize>)>,
    /// Seconds since the game started.
    pub time: f32,
    /// How many times it came in a row.
    pub count: u32,
}

/// The most lines kept; the oldest go first.
const KEEP: usize = 20_000;

#[derive(Debug)]
pub struct Log {
    lines: VecDeque<Line>,
    /// What cargo printed, for the last build.
    build: Vec<String>,
    /// What the compiler finds wrong with the code as it was last built.
    pub problems: Vec<Problem>,
    /// How the last game ended, if that wasn't well.
    pub crash: Option<Crash>,
    /// The part that is shown.
    pub page: Page,
    /// What has to be installed before anything can be built.
    pub missing: Option<Missing>,
    /// Goes up with every change.
    revision: u64,
    since: Instant,
    /// The project's folder, for the files that lines name.
    root: PathBuf,
}

impl Default for Log {
    fn default() -> Self {
        Self {
            lines: VecDeque::new(),
            build: Vec::new(),
            problems: Vec::new(),
            crash: None,
            page: Page::default(),
            missing: None,
            revision: 0,
            since: Instant::now(),
            root: PathBuf::new(),
        }
    }
}

impl Log {
    /// Starts anew for the project in `root`.
    pub fn open(&mut self, root: &Path) {
        *self = Self {
            revision: self.revision + 1,
            root: root.to_path_buf(),
            ..Self::default()
        };
    }

    pub fn lines(&self) -> &VecDeque<Line> {
        &self.lines
    }

    pub fn build(&self) -> &[String] {
        &self.build
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Problems and lines of this level, for the numbers at the bottom.
    pub fn count(&self, level: Level) -> usize {
        let crash = usize::from(level == Level::Error && self.crash.is_some());
        let lines = self
            .lines
            .iter()
            .filter(|l| l.level == level && !l.text.starts_with(' '));
        self.count_problems(level) + lines.count() + crash
    }

    pub fn count_problems(&self, level: Level) -> usize {
        self.problems.iter().filter(|p| p.level == level).count()
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.revision += 1;
    }

    /// A game starts: the lines of the one before go, its crash too.
    pub fn game_started(&mut self) {
        self.lines.retain(|line| line.source == Source::Editor);
        self.crash = None;
        self.since = Instant::now();
        self.revision += 1;
    }

    /// A build starts. What is wrong with the code is found again.
    pub fn build_started(&mut self) {
        self.build.clear();
        self.problems.clear();
        self.missing = None;
        self.revision += 1;
    }

    /// Adds a line cargo printed.
    pub fn built(&mut self, line: String) {
        self.build.push(line);
        self.revision += 1;
    }

    /// Adds a problem, the errors before the warnings, and else in the
    /// order they come: the first is mostly the cause of the others.
    pub fn problem(&mut self, problem: Problem) {
        self.build.extend(problem.text.lines().map(str::to_string));
        if !self.problems.contains(&problem) {
            let after = self.problems.iter().rposition(|p| p.level >= problem.level);
            self.problems.insert(after.map_or(0, |i| i + 1), problem);
        }
        self.revision += 1;
    }

    /// Adds a line as the game of `player` printed it.
    pub fn print(&mut self, player: usize, text: &str) {
        let text = plain(text);
        let text = text.trim_end().to_string();
        let place = place_in(&text, &self.root);
        self.add(level_of(&text), Source::Game(player), text, place);
    }

    /// A line of the editor's own.
    pub fn say(&mut self, level: Level, text: impl Into<String>) {
        self.add(level, Source::Editor, text.into(), None);
    }

    fn add(&mut self, level: Level, source: Source, text: String, place: Option<(Place, std::ops::Range<usize>)>) {
        self.revision += 1;
        let time = self.since.elapsed().as_secs_f32();
        if let Some(last) = self.lines.back_mut()
            && last.text == text
            && last.source == source
            && last.level == level
        {
            last.count += 1;
            last.time = time;
            return;
        }
        self.lines.push_back(Line {
            level,
            source,
            text,
            place,
            time,
            count: 1,
        });
        if self.lines.len() > KEEP {
            self.lines.pop_front();
        }
    }
}

fn level_of(text: &str) -> Level {
    // "ponko: warning: ..." and "[2026-12-23T10:00:00Z WARN  reef] ...".
    let start = text.trim_start().trim_start_matches("ponko: ");
    let start = match start.strip_prefix('[').and_then(|s| s.split_once(']')) {
        Some((head, _)) if head.contains("ERROR") => return Level::Error,
        Some((head, _)) if head.contains("WARN") => return Level::Warn,
        _ => start,
    };
    let word = start
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    match word.to_ascii_lowercase().as_str() {
        "error" => Level::Error,
        "warning" | "warn" => Level::Warn,
        _ if start.contains(" panicked at ") => Level::Error,
        _ => Level::Info,
    }
}

/// The file of the project a line names, as in `src/lib.rs:42:9`.
fn place_in(text: &str, root: &Path) -> Option<(Place, std::ops::Range<usize>)> {
    for (dot, _) in text.match_indices(".rs:") {
        let start = text[..dot]
            .rfind(|c: char| c.is_whitespace() || "\"'`(<[".contains(c))
            .map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
        let rest = &text[dot + 4..];
        let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let line = digits(rest);
        let Ok(number) = rest[..line].parse() else { continue };
        let (mut end, mut column) = (dot + 4 + line, 1);
        if let Some(more) = text[end..].strip_prefix(':')
            && let Ok(found) = more[..digits(more)].parse()
        {
            column = found;
            end += 1 + digits(more);
        }
        let file = root.join(text[start..dot + 3].trim_start_matches("./"));
        if file.is_file() {
            let place = Place {
                file,
                line: number,
                column,
            };
            return Some((place, start..end));
        }
    }
    None
}

/// Text without the escapes that colour a terminal.
pub fn plain(text: &str) -> String {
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
    fn lines_know_their_level_their_place_and_how_often_they_came() {
        let mut log = Log::default();
        log.open(Path::new(env!("CARGO_MANIFEST_DIR")));
        for line in [
            "coins: 3",
            "ponko: warning: the level has bodies",
            "\u{1b}[31merror\u{1b}[0m: (src/log.rs:42:9) is odd",
            "[12:00 WARN reef] slow",
            "errors are fun, see src/nowhere.rs:7",
            "same",
            "same",
        ] {
            log.print(0, line);
        }
        use Level::{Error, Info, Warn};
        let levels: Vec<Level> = log.lines().iter().map(|l| l.level).collect();
        assert_eq!(levels, [Info, Warn, Error, Warn, Info, Info]);
        assert_eq!(log.lines()[5].count, 2);
        let (place, range) = log.lines()[2].place.clone().unwrap();
        assert_eq!((place.line, place.column), (42, 9));
        assert_eq!(&log.lines()[2].text[range], "src/log.rs:42:9");
        assert!(log.lines()[4].place.is_none());
    }
}
