//! What is wrong with the game's code: the compiler's messages and the
//! panics of a running game, each with the place in the project it is
//! about.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::log::{Level, plain};

/// A line of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub file: PathBuf,
    pub line: u32,
    pub column: u32,
}

impl Place {
    /// As written in messages: `src/lib.rs:42`, from the project's folder.
    pub fn name(&self, root: &Path) -> String {
        let file = self.file.strip_prefix(root).unwrap_or(&self.file);
        format!("{}:{}", file.display(), self.line)
    }
}

/// A change the compiler is sure of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub label: String,
    edits: Vec<Edit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    file: PathBuf,
    /// In bytes from the start of the file.
    start: usize,
    end: usize,
    text: String,
    line: usize,
    /// How that line was when the compiler read it.
    was: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub level: Level,
    /// The message in one line.
    pub title: String,
    pub place: Option<Place>,
    /// All of it, as the compiler prints it, with its colours.
    pub text: String,
    pub fixes: Vec<Fix>,
}

impl Problem {
    /// The problem in a `compiler-message` of cargo's JSON. `None` for one
    /// that says nothing new, and for a warning about somebody else's code.
    /// The compiler's paths start at `base`.
    pub fn read(message: &Value, root: &Path, base: &Path) -> Option<Self> {
        let said = &message["message"];
        let level = match said["level"].as_str()? {
            "warning" => Level::Warn,
            level if level.starts_with("error") => Level::Error,
            _ => return None,
        };
        let own = message["manifest_path"]
            .as_str()
            .is_some_and(|path| Path::new(path).starts_with(root));
        if level == Level::Warn && !own {
            return None;
        }
        let title = said["message"].as_str()?.lines().next()?.to_string();
        let spans = said["spans"].as_array().map_or(&[][..], Vec::as_slice);
        // "aborting due to 2 previous errors", "2 warnings emitted".
        if spans.is_empty() && (title.starts_with("aborting due to") || title.ends_with("emitted")) {
            return None;
        }
        let main = spans.iter().find(|s| s["is_primary"] == true).or(spans.first());
        let place = main.and_then(|span| {
            // In a macro of another crate: where the project calls it.
            let mut span = span;
            loop {
                let place = place(span, base)?;
                let outer = &span["expansion"]["span"];
                if place.file.starts_with(root) || outer.is_null() {
                    return Some(place);
                }
                span = outer;
            }
        });
        let children = said["children"].as_array().into_iter().flatten();
        let fixes = children.chain([said]).filter_map(|m| fix(m, root, base)).collect();
        Some(Self {
            level,
            title,
            place,
            text: said["rendered"].as_str().unwrap_or_default().trim_end().to_string(),
            fixes,
        })
    }

    /// An error of cargo itself, as with a mistake in `Cargo.toml`.
    pub fn of_cargo(lines: &[String], root: &Path) -> Option<Self> {
        let first = lines.first()?;
        let title = first.trim_start_matches("error: ").to_string();
        let place = lines.iter().find_map(|line| {
            let mut parts = line.split_once("--> ")?.1.trim().split(':');
            Some(Place {
                file: root.join(parts.next()?),
                line: parts.next()?.parse().ok()?,
                column: parts.next().and_then(|c| c.parse().ok()).unwrap_or(1),
            })
        });
        Some(Self {
            level: Level::Error,
            title,
            place,
            text: lines.join("\n"),
            fixes: Vec::new(),
        })
    }
}

fn place(span: &Value, base: &Path) -> Option<Place> {
    Some(Place {
        file: base.join(span["file_name"].as_str()?),
        line: u32::try_from(span["line_start"].as_u64()?).ok()?,
        column: u32::try_from(span["column_start"].as_u64()?).ok()?,
    })
}

/// The change message `said` offers, if the compiler says it can be made
/// without looking at it.
fn fix(said: &Value, root: &Path, base: &Path) -> Option<Fix> {
    let spans = said["spans"].as_array()?;
    let mut edits = Vec::new();
    for span in spans {
        let Some(text) = span["suggested_replacement"].as_str() else {
            continue;
        };
        if span["suggestion_applicability"] != "MachineApplicable" {
            return None;
        }
        edits.push(Edit {
            file: base.join(span["file_name"].as_str()?),
            start: usize::try_from(span["byte_start"].as_u64()?).ok()?,
            end: usize::try_from(span["byte_end"].as_u64()?).ok()?,
            text: text.to_string(),
            line: usize::try_from(span["line_start"].as_u64()?).ok()?,
            was: span["text"][0]["text"].as_str()?.to_string(),
        });
    }
    let own = |e: &Edit| e.file.starts_with(root);
    (!edits.is_empty() && edits.iter().all(own)).then(|| Fix {
        label: said["message"].as_str().unwrap_or("Apply").to_string(),
        edits,
    })
}

impl Fix {
    /// Makes the change in the project's files.
    ///
    /// # Errors
    /// If a file has changed there since the compiler read it. No file is
    /// changed then.
    pub fn apply(&self) -> Result<(), String> {
        let mut files: Vec<(&Path, String)> = Vec::new();
        let mut edits: Vec<&Edit> = self.edits.iter().collect();
        // From the end, so that what is before stays where it is.
        edits.sort_by_key(|e| std::cmp::Reverse(e.start));
        for edit in edits {
            let changed = || format!("{} has changed since the build: play again first.", edit.file.display());
            let i = if let Some(i) = files.iter().position(|(file, _)| *file == edit.file) {
                i
            } else {
                let text = std::fs::read_to_string(&edit.file).map_err(|e| format!("{}: {e}", edit.file.display()))?;
                if text.lines().nth(edit.line.saturating_sub(1)) != Some(edit.was.as_str()) {
                    return Err(changed());
                }
                files.push((&edit.file, text));
                files.len() - 1
            };
            let text = &mut files[i].1;
            if text.get(edit.start..edit.end).is_none() {
                return Err(changed());
            }
            text.replace_range(edit.start..edit.end, &edit.text);
        }
        for (file, text) in files {
            crate::settings::write_file(file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Ok(())
    }
}

/// Puts a panic together from what a game prints, line by line.
#[derive(Debug, Default)]
pub struct Panics {
    lines: Vec<String>,
}

impl Panics {
    /// Takes in a line the game printed. Whether it is part of a panic.
    pub fn read(&mut self, line: &str) -> bool {
        let line = plain(line);
        if line.starts_with("thread ") && line.contains(" panicked at ") {
            // Of two panics the first is the cause.
            if self.lines.is_empty() {
                self.lines.push(line);
            }
            return true;
        }
        let open = !self.lines.is_empty() && !self.lines.last().is_some_and(|l| l.starts_with("note: "));
        if open {
            self.lines.push(line);
        }
        open
    }

    /// The panic, if there was one: its message, and the place in the
    /// project nearest to it.
    pub fn take(&mut self, root: &Path) -> Option<Problem> {
        let lines = std::mem::take(&mut self.lines);
        let at = |text: &str| -> Option<Place> {
            let mut parts = text.trim().trim_end_matches(':').rsplitn(3, ':');
            let column = parts.next()?.parse().ok()?;
            let line = parts.next()?.parse().ok()?;
            let file = root.join(parts.next()?.trim_start_matches("./"));
            // Not a file of the standard library or of a dependency.
            let own = file.starts_with(root) && !file.starts_with(root.join("target")) && file.is_file();
            own.then_some(Place { file, line, column })
        };
        let first = lines.first()?;
        let thrown = at(first.split_once(" panicked at ")?.1);
        let trace = lines.iter().position(|l| l.starts_with("stack backtrace:"));
        let message: Vec<&str> = lines[1..trace.unwrap_or(lines.len())]
            .iter()
            .map(String::as_str)
            .filter(|l| !l.starts_with("note: "))
            .collect();
        let mut called = lines[trace.unwrap_or(lines.len())..]
            .iter()
            .filter_map(|l| at(l.trim_start().strip_prefix("at ")?));
        let title = message
            .iter()
            .find(|l| !l.trim().is_empty())
            .unwrap_or(&"it doesn't say why");
        Some(Problem {
            level: Level::Error,
            title: (*title).to_string(),
            place: thrown.or_else(|| called.next()),
            text: message.join("\n").trim_end().to_string(),
            fixes: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn project(name: &str) -> PathBuf {
        let root = crate::settings::folder().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&root);
        crate::settings::write_file(&root.join("src/lib.rs"), "fn walk() {\n    let x = 1;\n}\n").unwrap();
        root
    }

    fn unused(root: &Path) -> Value {
        json!({
            "manifest_path": root.join("Cargo.toml"),
            "message": {
                "level": "warning",
                "message": "unused variable: `x`",
                "rendered": "warning: unused variable: `x`\n",
                "spans": [{ "file_name": "src/lib.rs", "line_start": 2, "column_start": 9, "is_primary": true }],
                "children": [{
                    "message": "if this is intentional, prefix it with an underscore",
                    "spans": [{
                        "file_name": "src/lib.rs", "line_start": 2, "byte_start": 20, "byte_end": 21,
                        "suggested_replacement": "_x", "suggestion_applicability": "MachineApplicable",
                        "text": [{ "text": "    let x = 1;" }],
                    }],
                }],
            },
        })
    }

    #[test]
    fn a_fix_changes_the_line_it_is_for_and_no_other() {
        let root = project("fixes");
        let problem = Problem::read(&unused(&root), &root, &root).unwrap();
        assert_eq!(problem.place.as_ref().unwrap().name(&root), "src/lib.rs:2");
        let text = || std::fs::read_to_string(root.join("src/lib.rs")).unwrap();
        problem.fixes[0].apply().unwrap();
        assert_eq!(text(), "fn walk() {\n    let _x = 1;\n}\n");
        let error = problem.fixes[0].apply().unwrap_err();
        assert!(error.contains("changed since"), "{error}");
        assert_eq!(text(), "fn walk() {\n    let _x = 1;\n}\n");
    }

    #[test]
    fn warnings_about_other_peoples_code_are_left_out() {
        let root = project("others");
        assert!(Problem::read(&unused(Path::new("/engine")), &root, &root).is_none());
    }

    #[test]
    fn a_panic_leads_to_the_projects_own_line() {
        let root = project("panics");
        let mut panics = Panics::default();
        let printed = [
            "coins: 3",
            "thread 'main' (1) panicked at /engine/src/world.rs:9:5:",
            "no such entity",
            "stack backtrace:",
            "   0: ponko::world::get",
            "             at /engine/src/world.rs:9:5",
            "   1: reef::walk",
            "             at ./src/lib.rs:2:9",
            "note: Some details are omitted",
            "bye",
        ];
        let kept: Vec<bool> = printed.iter().map(|line| panics.read(line)).collect();
        assert!(!kept[0] && kept[1..9].iter().all(|k| *k) && !kept[9], "{kept:?}");
        let panic = panics.take(&root).unwrap();
        assert_eq!(panic.title, "no such entity");
        assert_eq!(panic.place.unwrap().name(&root), "src/lib.rs:2");
        assert!(panics.take(&root).is_none());
    }
}
