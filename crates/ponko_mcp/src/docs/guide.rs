//! The chapters of the guide, cut into sections.

use std::path::Path;

use super::{Part, Passage};

/// Adds the sections of a chapter, the chapter's beginning first.
pub fn read(file: &Path, text: &str, passages: &mut Vec<Passage>) {
    // `cookbook/camera`: where it is below `book/src`.
    let path = file.with_extension("").to_string_lossy().replace('\\', "/");
    let chapter = path.rsplit("book/src/").next().unwrap_or_default().to_string();
    // The headings above this line, with their levels.
    let mut above: Vec<(usize, String)> = Vec::new();
    let mut ids = std::collections::HashMap::<String, usize>::new();
    // The backticks that the block of code around this line began with.
    let mut fence = 0;
    let mut hidden = false;
    for (i, line) in text.lines().enumerate() {
        let ticks = line.trim_start().bytes().take_while(|b| *b == b'`').count();
        if fence == 0 && ticks >= 3 {
            fence = ticks;
            hidden = line.contains("rust");
        } else if ticks >= fence && line.trim().len() == ticks {
            fence = 0;
        }
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if fence == 0 && (1..=6).contains(&level) && line.as_bytes().get(level) == Some(&b' ') {
            let heading = line[level..].trim().replace('`', "");
            above.retain(|(l, _)| *l < level);
            above.push((level, heading.clone()));
            let mut id = id_of(&heading);
            let times = ids.entry(id.clone()).or_default();
            *times += 1;
            if *times > 1 {
                id = format!("{id}-{}", *times - 1);
            }
            let first = level == 1;
            passages.push(Passage {
                part: Part::Guide,
                at: if first {
                    format!("guide/{chapter}")
                } else {
                    format!("guide/{chapter}#{id}")
                },
                title: above.iter().map(|a| a.1.as_str()).collect::<Vec<_>>().join(" > "),
                signature: String::new(),
                text: String::new(),
                file: file.to_path_buf(),
                line: i + 1,
                owner: None,
            });
            continue;
        }
        let Some(section) = passages.last_mut().filter(|p| p.file == file) else {
            continue;
        };
        // Lines of Rust that the guide doesn't show either.
        if fence > 0 && hidden && (line == "#" || line.starts_with("# ")) {
            continue;
        }
        let out = &mut section.text;
        match line
            .trim()
            .strip_prefix("{{#include ")
            .and_then(|l| l.strip_suffix("}}"))
        {
            Some(from) => included(file, from, out),
            None if matches!(line.trim(), "<div>" | "</div>" | "<div class=\"lang-pair\">") => {}
            None if line.is_empty() && (out.is_empty() || out.ends_with("\n\n")) => {}
            None => {
                *out += line;
                *out += "\n";
            }
        }
    }
    for section in passages.iter_mut().rev().take_while(|p| p.file == file) {
        section.text.truncate(section.text.trim_end().len());
    }
}

/// A heading's id as mdBook makes it.
fn id_of(heading: &str) -> String {
    let kept = heading.trim().to_lowercase();
    let kept = kept
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    kept.map(|c| if c == ' ' { '-' } else { c }).collect()
}

/// Puts in the code that `{{#include file:anchor}}` names, if it is there: a
/// published engine leaves some of it out.
fn included(chapter: &Path, from: &str, out: &mut String) {
    let (path, anchor) = from.split_once(':').unwrap_or((from, ""));
    let Some(text) = chapter
        .parent()
        .and_then(|dir| std::fs::read_to_string(dir.join(path)).ok())
    else {
        return;
    };
    let is = |line: &str, which: &str| {
        let named = line.split_once(which).map(|(_, rest)| rest.trim_start());
        named.is_some_and(|rest| rest.split_whitespace().next() == Some(anchor))
    };
    let mut inside = anchor.is_empty();
    for line in text.lines() {
        if line.contains("ANCHOR") {
            inside = (inside || is(line, "ANCHOR:")) && !is(line, "ANCHOR_END:");
        } else if inside {
            *out += line;
            *out += "\n";
        }
    }
}
