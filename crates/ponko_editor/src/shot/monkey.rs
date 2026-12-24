//! Uses the whole editor at random: clicks, drags, keys, commands, files
//! that another program writes. It must never panic, what is typed out again
//! must open as the same level, and undoing everything must give the file.
//!
//! `monkey:17,500` does 500 things with seed 17. Give it a copy of a project,
//! since it renames, deletes and rewrites files. With `monkey:17,500,alone`
//! no other program does anything to them: a file that changed under a level
//! can't be reached by undoing, so only then every level is held to it. Each
//! thing it does is
//! written to the standard error, so that the last lines say what broke it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};

use super::Studio;
use crate::document::Document;
use crate::editor::Request;

/// Numbers that look random and are the same in every run (SplitMix64).
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }

    fn pick<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        list.get(self.below(list.len())).cloned()
    }
}

/// Commands that leave the project or the program, or start others.
const NOT: [&str; 6] = [
    "project.new",
    "project.open",
    "project.close",
    "project.reveal",
    "help.",
    "play.",
];

const KEYS: [Key; 36] = [
    Key::W,
    Key::E,
    Key::R,
    Key::Q,
    Key::B,
    Key::F,
    Key::G,
    Key::H,
    Key::L,
    Key::M,
    Key::S,
    Key::V,
    Key::X,
    Key::Y,
    Key::Z,
    Key::D,
    Key::A,
    Key::N,
    Key::Num1,
    Key::Num2,
    Key::Escape,
    Key::Escape,
    Key::Enter,
    Key::Enter,
    Key::Tab,
    Key::Space,
    Key::Delete,
    Key::Backspace,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::F2,
    Key::Home,
    Key::PageUp,
    Key::PageDown,
];

const TEXTS: [&str; 14] = [
    "Frog",
    "0",
    "-3.5",
    "1e9",
    "*2",
    "=-1",
    "1/0",
    "a/b",
    "../x",
    "Köln ü",
    "{name}",
    "main",
    "has:Sprite",
    " ",
];

/// What it knows of a level that is open.
struct Known {
    first: String,
    /// It got a name or a file from outside: undo isn't the way back.
    moved: bool,
    /// Another program wrote its file, so that it may be anything.
    touched: bool,
}

pub fn run(studio: &mut Studio, with: &str) -> Result<(), String> {
    let (seed, steps) = with.split_once(',').ok_or("monkey:seed,steps")?;
    let (steps, alone) = steps
        .split_once(',')
        .map_or((steps, false), |(steps, how)| (steps, how.trim() == "alone"));
    let number = |text: &str| text.trim().parse::<u64>().map_err(|e| format!("{text}: {e}"));
    let (seed, steps) = (number(seed)?, number(steps)?);
    let mut dice = Dice(seed);
    let mut known = BTreeMap::new();
    studio.app.editor.runner.extra_env.push(("HEADLESS".into(), "1".into()));
    look(studio, &mut known, alone, false, None)?;
    let mut there = files(studio);
    for i in 0..steps {
        let what = step(studio, &mut dice, alone)?;
        eprintln!("monkey {seed} {i}: {what}");
        studio.app.editor.runner.stop_build();
        studio.app.editor.runner.stop();
        // Not the question that ends the program.
        studio.app.editor.quit = false;
        if i % 16 == 15 {
            studio.settle()?;
        }
        let touched = what.starts_with("outside").then_some(what.as_str());
        // Names in the levels follow a file that got another one, and undoing
        // in a level isn't the way back from that.
        let now = files(studio);
        let moved = there.iter().any(|name| now.binary_search(name).is_err());
        there = now;
        look(studio, &mut known, alone, touched.is_some() || moved, touched)?;
    }
    // Nothing in the middle any more, and everything back.
    studio.modifiers = Modifiers::NONE;
    studio.button(false)?;
    studio.settle()?;
    let names: Vec<String> = studio.app.editor.levels().map(|l| l.name.clone()).collect();
    for name in names {
        let Some(level) = studio.app.editor.level_named_mut(&name) else {
            continue;
        };
        let undone = std::iter::from_fn(|| level.doc.undo()).count();
        let text = level.doc.text();
        let Some(known) = known.get(&name).filter(|k| !k.moved) else {
            continue;
        };
        same(&format!("{name}: undoing all {undone} steps"), &known.first, &text)?;
        eprintln!("monkey {seed}: {name} is as it was after undoing {undone} steps");
    }
    studio.settle()
}

/// Checks every open level; `touched` says what another program did to a file.
fn look(
    studio: &mut Studio,
    known: &mut BTreeMap<String, Known>,
    alone: bool,
    outside: bool,
    touched: Option<&str>,
) -> Result<(), String> {
    let editor = &studio.app.editor;
    known.retain(|name, _| editor.level_named(name).is_some());
    for level in editor.levels() {
        let text = level.doc.text();
        let known = known.entry(level.name.clone()).or_insert_with(|| Known {
            first: text.clone(),
            moved: level.doc.steps() > 0,
            touched: false,
        });
        known.touched |= touched.is_some_and(|what| what.ends_with(&level.name));
        known.moved |= outside;
        if outside && level.doc.steps() == 0 && !level.doc.is_dirty() {
            known.first.clone_from(&text);
            known.moved = false;
        }
        let again = Document::parse(&text).map_err(|e| format!("{}: what it would save is broken: {e}", level.name))?;
        same(&format!("{}: saved and opened", level.name), &text, &again.text())?;
        // What counts as saved is what the file has.
        // One that something else moved has none, until it is followed.
        let there = alone || level.path.exists();
        if there && !level.doc.is_dirty() && level.outside.is_none() && !known.moved && !known.touched {
            let file = std::fs::read_to_string(&level.path).map_err(|e| format!("{}: {e}", level.name))?;
            let file = Document::parse(&file).map_err(|e| format!("{}: its file is broken: {e}", level.name))?;
            same(&format!("{}: called saved, the file", level.name), &text, &file.text())?;
        }
    }
    Ok(())
}

fn same(what: &str, wanted: &str, got: &str) -> Result<(), String> {
    if wanted == got {
        return Ok(());
    }
    let (a, b) = wanted
        .lines()
        .zip(got.lines())
        .find(|(a, b)| a != b)
        .unwrap_or(("(shorter)", "(longer)"));
    Err(format!("{what} differs:\n  wanted {a}\n  got    {b}"))
}

/// Does one thing, and says which.
fn step(studio: &mut Studio, dice: &mut Dice, alone: bool) -> Result<String, String> {
    let size = Vec2::new(studio.size[0] as f32, studio.size[1] as f32) / studio.scale;
    let mut place = || Pos2::new(dice.below(size.x as usize) as f32, dice.below(size.y as usize) as f32);
    let (at, to) = (place(), place());
    let held = match dice.below(8) {
        0 => Modifiers::SHIFT,
        1 => Modifiers::ALT,
        2 => Modifiers::COMMAND,
        _ => Modifiers::NONE,
    };
    let what = match dice.below(40) {
        0..=9 => {
            studio.modifiers = held;
            studio.pointer = at;
            studio.frame(false)?;
            let double = dice.below(5) == 0;
            for _ in 0..if double { 2 } else { 1 } {
                studio.button(true)?;
                studio.button(false)?;
            }
            format!("{} {at:?} {held:?}", if double { "double" } else { "click" })
        }
        10 | 11 => {
            studio.pointer = at;
            studio.frame(false)?;
            studio.press(PointerButton::Secondary, true)?;
            studio.press(PointerButton::Secondary, false)?;
            format!("right {at:?}")
        }
        12..=16 => {
            // Now and then something else happens before it is let go.
            studio.modifiers = held;
            studio.pull(at, at + (to - at) * 0.3)?;
            let mut meanwhile = "nothing";
            match dice.below(6) {
                0 => {
                    meanwhile = "save";
                    studio.app.editor.run("level.save");
                }
                1 => {
                    meanwhile = "undo";
                    studio.app.editor.run("edit.undo");
                }
                2 => {
                    meanwhile = "escape";
                    key(studio, Key::Escape, Modifiers::NONE)?;
                }
                3 => {
                    meanwhile = "delete";
                    studio.app.editor.run("edit.delete");
                }
                _ => {}
            }
            studio.frame(false)?;
            studio.pointer = to;
            studio.frame(false)?;
            studio.button(false)?;
            format!("drag {at:?} to {to:?} {held:?}, in it {meanwhile}")
        }
        17..=22 => {
            let pressed = dice.pick(&KEYS).unwrap_or(Key::Escape);
            key(studio, pressed, held)?;
            format!("key {} {held:?}", pressed.name())
        }
        23..=25 => {
            let text = dice.pick(&TEXTS).unwrap_or(" ");
            studio.events.push(Event::Text(text.to_string()));
            studio.frame(false)?;
            format!("type {text:?}")
        }
        26..=31 => {
            let all: Vec<&str> = crate::commands::all().map(|c| c.id).collect();
            let all: Vec<&str> = all
                .into_iter()
                .filter(|id| !NOT.iter().any(|n| id.starts_with(n)))
                .collect();
            let id = dice.pick(&all).unwrap_or("edit.undo");
            studio.app.editor.run(id);
            format!("run {id}")
        }
        32 => {
            let n = 1 + dice.below(8);
            let id = if dice.below(3) == 0 { "edit.redo" } else { "edit.undo" };
            for _ in 0..n {
                studio.app.editor.run(id);
                studio.frame(false)?;
            }
            format!("{n} times {id}")
        }
        33 | 34 => {
            let name = dice.pick(&files(studio)).unwrap_or_default();
            studio.app.editor.request(Request::Open(name.clone()));
            format!("open {name}")
        }
        35 => {
            studio.pointer = at;
            let delta = Vec2::new(0.0, dice.below(900) as f32 - 450.0);
            studio.events.push(Event::MouseWheel {
                unit: eframe::egui::MouseWheelUnit::Point,
                delta,
                phase: eframe::egui::TouchPhase::Move,
                source: eframe::egui::MouseWheelSource::Unknown,
                modifiers: held,
            });
            format!("scroll {delta:?} at {at:?}")
        }
        36 => {
            studio.events.push(Event::Paste(studio.copied.clone()));
            "paste".into()
        }
        37 => {
            // Straight to what is hard to hit: something of the level.
            let level = studio.app.editor.level_mut();
            let Some(level) = level else {
                return Ok("no level".into());
            };
            let ids = level.doc.ids().to_vec();
            let some: Vec<u64> = (0..=dice.below(3)).filter_map(|_| dice.pick(&ids)).collect();
            level.selection.set(some.iter().copied());
            format!("select {some:?}")
        }
        _ if alone => "nothing".into(),
        _ => outside(studio, dice),
    };
    studio.modifiers = Modifiers::NONE;
    studio.frame(false)?;
    studio.frame(false)?;
    Ok(what)
}

fn key(studio: &mut Studio, key: Key, modifiers: Modifiers) -> Result<(), String> {
    studio.modifiers = modifiers;
    for pressed in [true, false] {
        studio.events.push(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
        studio.frame(false)?;
    }
    Ok(())
}

/// The project's assets, by their names.
fn files(studio: &Studio) -> Vec<String> {
    fn walk(folder: &Path, start: &Path, list: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, start, list);
            } else if let Ok(name) = path.strip_prefix(start) {
                list.push(name.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut list = Vec::new();
    if let Some(assets) = assets(studio) {
        walk(&assets, &assets, &mut list);
    }
    list.sort();
    list
}

fn assets(studio: &Studio) -> Option<PathBuf> {
    Some(studio.app.editor.project.as_ref()?.root.join("assets"))
}

/// Another program does something to a file.
fn outside(studio: &mut Studio, dice: &mut Dice) -> String {
    let (Some(assets), Some(name)) = (assets(studio), dice.pick(&files(studio))) else {
        return "nothing".into();
    };
    let path = assets.join(&name);
    let Ok(bytes) = std::fs::read(&path) else {
        return "nothing".into();
    };
    let (what, done) = match dice.below(7) {
        0 => ("cuts", std::fs::write(&path, &bytes[..dice.below(bytes.len())])),
        1 => ("empties", std::fs::write(&path, "")),
        2 => ("deletes", std::fs::remove_file(&path)),
        3 => (
            "renames",
            std::fs::rename(&path, path.with_file_name(format!("moved_{}", dice.below(99)))),
        ),
        4 => ("writes again", std::fs::write(&path, &bytes)),
        _ => {
            // Another value for one of its numbers.
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let digits: Vec<usize> = text
                .match_indices(|c: char| c.is_ascii_digit())
                .map(|(at, _)| at)
                .collect();
            match dice.pick(&digits).filter(|_| name.ends_with(".json")) {
                Some(at) => {
                    let new = format!("{}{}{}", &text[..at], dice.below(10), &text[at + 1..]);
                    ("changes a number of", std::fs::write(&path, new))
                }
                None => ("leaves", Ok(())),
            }
        }
    };
    std::thread::sleep(Duration::from_millis(60));
    format!("outside {}{what} {name}", if done.is_ok() { "" } else { "in vain " })
}
