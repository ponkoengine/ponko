//! The pictures of a menu on its page: one, or several side by side, each
//! for a screen and a language of its own. All are of the same file, so all
//! follow what is changed in one of them.

use std::time::Instant;

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use ponko::locale::Strings;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::preview::{Look, Preview};
use super::tree;
use crate::editor::Editor;
use crate::panels::texts::plain;
use crate::project::Project;

/// A window a game may have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub name: &'static str,
    /// Its size in points, 0 for that of the game's own window.
    pub size: [f32; 2],
    pub touch: bool,
    /// What its corners and camera cover: top, right, bottom, left.
    pub insets: [f32; 4],
}

const fn screen(name: &'static str, w: f32, h: f32) -> Screen {
    Screen {
        name,
        size: [w, h],
        touch: false,
        insets: [0.0; 4],
    }
}

const fn touch(name: &'static str, size: [f32; 2], insets: [f32; 4]) -> Screen {
    Screen {
        name,
        size,
        touch: true,
        insets,
    }
}

const SCREENS: [Screen; 7] = [
    screen("Game's Window", 0.0, 0.0),
    touch("Phone", [844.0, 390.0], [0.0, 47.0, 21.0, 47.0]),
    touch("Phone Upright", [390.0, 844.0], [47.0, 0.0, 34.0, 0.0]),
    touch("Tablet", [1180.0, 820.0], [24.0, 0.0, 20.0, 0.0]),
    screen("Steam Deck", 1280.0, 800.0),
    screen("Full HD", 1920.0, 1080.0),
    screen("Wide Screen", 2560.0, 1080.0),
];
/// The screen whose size the person says.
pub const OWN: &str = "Own Size";

/// The screens somebody looks at together: the person's own, never part of
/// the menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Screens {
    pub shown: Vec<String>,
    pub own: [f32; 2],
}

impl Default for Screens {
    fn default() -> Self {
        Self {
            shown: ["Phone", "Steam Deck", "Full HD"].map(String::from).to_vec(),
            own: [1024.0, 768.0],
        }
    }
}

/// All screens with the sizes they have in this project.
pub fn screens(editor: &Editor) -> Vec<Screen> {
    let window = editor
        .project
        .as_ref()
        .and_then(|p| p.sizes.window)
        .unwrap_or([1280.0, 720.0]);
    let mut all = SCREENS.to_vec();
    all[0].size = window;
    let [w, h] = editor.settings.screens.own;
    all.push(screen(OWN, w, h));
    all
}

/// How a page shows its menu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Edit,
    Sizes,
    Languages,
    Controller,
}

impl View {
    /// Whether the menu is used with fingers, and with a controller, when
    /// `rule` is shown.
    pub fn device(self, rule: Option<&Value>, screen: &Screen) -> (bool, bool) {
        let said = |key: &str| rule.and_then(|rule| rule[key].as_bool());
        let controller = said("controller").unwrap_or(self == Self::Controller && said("touch") != Some(true));
        (said("touch").unwrap_or(screen.touch) && !controller, controller)
    }
}

/// One picture of the menu.
pub struct Frame {
    pub title: String,
    pub screen: Screen,
    pub language: String,
    pub preview: Option<Result<Preview, String>>,
    /// Where it is on the page.
    pub rect: Rect,
}

impl Frame {
    fn new(title: String, screen: Screen, language: String) -> Self {
        Self {
            title,
            screen,
            language,
            preview: None,
            rect: Rect::NOTHING,
        }
    }

    pub fn is(&self, other: &Self) -> bool {
        self.screen == other.screen && self.language == other.language
    }

    pub fn ready(&self) -> Option<&Preview> {
        self.preview.as_ref().and_then(|p| p.as_ref().ok())
    }
}

/// The frames of `view`, without their pictures.
pub fn wanted(editor: &Editor, view: View, now: &Screen) -> Vec<Frame> {
    let language = editor.texts.language().to_string();
    match view {
        View::Edit | View::Controller => vec![Frame::new(now.name.into(), *now, language)],
        View::Sizes => {
            let shown = &editor.settings.screens.shown;
            let all = screens(editor);
            let all = all.iter().filter(|s| shown.iter().any(|name| name == s.name));
            all.map(|s| Frame::new(s.name.into(), *s, language.clone())).collect()
        }
        View::Languages => {
            let tables = &editor.texts.book.tables;
            let mut all: Vec<Frame> = tables
                .iter()
                .map(|table| Frame::new(plain(&table.title, &table.code), *now, table.code.clone()))
                .collect();
            if all.is_empty() {
                all.push(Frame::new("As It Is".into(), *now, language));
            }
            for (name, code) in [("Longer", Strings::PSEUDO), ("Right to Left", Strings::PSEUDO_RTL)] {
                all.push(Frame::new(name.into(), *now, code.into()));
            }
            all
        }
    }
}

/// Room over a frame for its name, and between two of them.
const TITLE: f32 = 24.0;
const GAP: f32 = 22.0;
/// Lower than this they say nothing: then the page is scrolled.
const LOWEST: f32 = 120.0;

/// Puts frames of these `sizes` side by side into `room`, all as high as fits
/// `larger` times. Where each is, from the left top of the room, and how high
/// all are together.
pub fn side_by_side(sizes: &[[f32; 2]], room: Vec2, larger: f32) -> (Vec<Rect>, f32) {
    let widest = sizes.iter().map(|[w, h]| w / h.max(1.0)).fold(0.1, f32::max);
    let rows = |high: f32| {
        let mut rows: Vec<Vec<f32>> = Vec::new();
        let mut left = 0.0;
        for [w, h] in sizes {
            let wide = high * w / h.max(1.0);
            match rows.last_mut() {
                Some(row) if left >= GAP + wide => {
                    left -= GAP + wide;
                    row.push(wide);
                }
                _ => {
                    left = room.x - wide;
                    rows.push(vec![wide]);
                }
            }
        }
        rows
    };
    let tall = |high: f32, rows: usize| rows as f32 * (high + TITLE + GAP) - GAP;
    // The largest that fits: lower ones make fewer rows, but not always.
    let mut high = (room.y - TITLE).min(room.x / widest).floor();
    while high > LOWEST && tall(high, rows(high).len()) > room.y {
        high -= 2.0;
    }
    let high = (high.max(LOWEST.min(room.x / widest)) * larger).max(40.0);
    let rows = rows(high);
    let whole = tall(high, rows.len());
    let mut all = Vec::new();
    let mut y = ((room.y - whole) / 2.0).max(0.0);
    for row in rows {
        let wide = row.iter().sum::<f32>() + GAP * (row.len() as f32 - 1.0);
        let mut x = (room.x - wide) / 2.0;
        for wide in row {
            all.push(Rect::from_min_size(pos2(x, y + TITLE), vec2(wide, high)));
            x += wide + GAP;
        }
        y += TITLE + high + GAP;
    }
    (all, whole)
}

/// Longer than this, in seconds, the pictures of one frame of the editor
/// don't take: the rest of them follow with its next one.
const PATIENCE: f32 = 0.012;

/// Brings the pictures that `sight` shows up to date: `first` always, the
/// others in turn from `turn` on while there is time. Whether some are left.
pub fn show(
    editor: &Editor,
    frames: &mut [Frame],
    first: usize,
    turn: &mut usize,
    sight: Rect,
    look: &dyn Fn(&Frame) -> Look,
) -> bool {
    let began = Instant::now();
    let count = frames.len();
    let others = (0..count).map(|i| (*turn + i) % count).filter(|i| *i != first);
    let order: Vec<usize> = std::iter::once(first).chain(others).collect();
    for i in order {
        let Some(frame) = frames.get_mut(i) else { continue };
        if i != first && !frame.rect.intersects(sight) {
            continue;
        }
        if i != first && began.elapsed().as_secs_f32() > PATIENCE {
            *turn = i;
            editor.ctx.request_repaint();
            return true;
        }
        let look = look(frame);
        let old = match &frame.preview {
            Some(Ok(preview)) => preview.is_old(editor),
            Some(Err(_)) => false,
            None => true,
        };
        if old {
            frame.preview = Some(Preview::new(editor, look.clone()));
        }
        if let Some(Ok(preview)) = &mut frame.preview {
            preview.show(editor, look);
        }
    }
    false
}

/// The nodes whose text is the same in every language: it is in the menu and
/// not in the tables.
pub fn same_everywhere(json: &Value) -> Vec<(tree::Path, String)> {
    let mut all = Vec::new();
    tree::each(json, &mut |path, node| {
        let Some(text) = node["text"].as_str().filter(|_| node["text_key"].is_null()) else {
            return;
        };
        // Numbers and signs are the same everywhere, and so is what the game
        // says.
        let mut inside = false;
        let words = text.chars().any(|c| {
            inside = (inside || c == '{') && c != '}';
            !inside && c.is_alphabetic()
        });
        if words {
            all.push((path.to_vec(), text.to_string()));
        }
    });
    all
}

/// The theme file that the project's settings name, or that the game's code
/// loads, else the only one there is.
pub fn theme_of(project: &Project) -> Option<String> {
    let all = project.of_kind(crate::project::AssetKind::Theme);
    let said = super::preview::json(project, crate::project::PROJECT);
    if let Some(said) = said["theme"]
        .as_str()
        .filter(|said| all.iter().any(|name| name == said))
    {
        return Some(said.to_string());
    }
    let in_code = |name: &&String| project.index.uses(name).iter().any(|u| u.file.ends_with(".rs"));
    let used = all.iter().find(in_code).cloned();
    used.or_else(|| all.into_iter().next())
}

/// `rect` on whole pixels, where it is as sharp as in the game.
pub fn sharp(rect: Rect, ppp: f32) -> Rect {
    let whole = |n: f32| (n * ppp).round() / ppp;
    Rect::from_min_size(Pos2::new(whole(rect.left()), whole(rect.top())), rect.size())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_side_by_side_are_as_large_as_fits() {
        let sizes = [[844.0, 390.0], [1280.0, 800.0], [1920.0, 1080.0]];
        for room in [vec2(950.0, 530.0), vec2(1700.0, 500.0), vec2(500.0, 900.0)] {
            let (all, tall) = side_by_side(&sizes, room, 1.0);
            assert!(tall <= room.y + 0.5, "{room:?} {tall}");
            for (i, a) in all.iter().enumerate() {
                assert!(a.left() >= -0.5 && a.right() <= room.x + 0.5, "{room:?} {a:?}");
                assert!(all[i + 1..].iter().all(|b| !a.intersects(*b)), "{room:?}");
            }
        }
        // Too many for the room: they stay large enough, and it is scrolled.
        let (all, tall) = side_by_side(&[[1280.0, 800.0]; 12], vec2(600.0, 400.0), 1.0);
        assert!(tall > 400.0 && all[0].height() >= LOWEST);
    }

    #[test]
    fn a_text_outside_the_tables_is_the_same_everywhere() {
        let menu = json!({ "root": { "kind": "column", "children": [
            { "kind": "label", "text": "Play" }, { "kind": "label", "text": "Play", "text_key": "play" },
            { "kind": "label", "text": "{coins} / 10" }, { "kind": "label", "text": "{name}, hello" } ] } });
        let all: Vec<_> = same_everywhere(&menu).into_iter().map(|(path, _)| path).collect();
        assert_eq!(all, [vec![0], vec![3]]);
    }
}
