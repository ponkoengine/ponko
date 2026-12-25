//! Screens from UI files: what [`Ui::open`] and [`Ui::set`] do. A file's
//! nodes are ordinary nodes, made by the calls a game makes; beside them is
//! kept what of the file each one came from, so that a changed file changes
//! only what it says differently.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use glam::{Vec2, vec2};
use serde_json::Value;

use super::file::{FileNode, Kind, Length, NODE_KEYS, ReadFile, SAID, Takes, bound_name, length};
use super::file_parts::fill_slot;
use super::file_rows::Filled;
use super::layout::{UiAlign, UiPin, UiSpread};
use super::retained::*;
use super::theme_file::{Asset, Base, Loaded, NONE, Which, corners};
use super::{UiAxis, UiChartOptions, UiColorPickerOptions, UiColumn, UiLayout, UiLive, UiPaint, UiWindowOptions};
use crate::assets::{SharedSources, Sources};
use crate::audio::Audio;
use crate::color::Color;
use crate::error::Error;
use crate::gfx::Graphics;
use crate::locale::{Arg, Strings};
use crate::text::{Font, TextAlign};
use crate::texture::Texture;

/// Frames a closed screen's nodes stay, for the systems that still read
/// what the player did in it.
const KEEP_CLOSED: u32 = 30;
/// Frames a screen is up before it is told that a value it shows was never
/// set.
const SET_BY: u32 = 30;
/// What stands for a value that isn't set.
const UNSET: &Arg = &Arg::Text(String::new());

/// What [`Ui::set`] gives a UI file for one of its names: a text, a number,
/// yes or no, a colour or a picture. It is made from any of them.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::UiVar;
/// assert_eq!(UiVar::from(3), UiVar::Whole(3));
/// assert_eq!(UiVar::from("Ada"), UiVar::Text("Ada".into()));
/// assert_eq!(UiVar::from(Color::RED), UiVar::Color(Color::RED));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum UiVar<'a> {
    /// Words.
    Text(Cow<'a, str>),
    /// A whole number.
    Whole(i64),
    /// A number.
    Number(f64),
    /// Yes or no.
    Flag(bool),
    /// A colour.
    Color(Color),
    /// A picture, or a part of one.
    Image(super::UiImage),
}

impl<'a> From<&'a str> for UiVar<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text.into())
    }
}
impl<'a> From<&'a String> for UiVar<'a> {
    fn from(text: &'a String) -> Self {
        Self::Text(text.as_str().into())
    }
}
impl From<String> for UiVar<'_> {
    fn from(text: String) -> Self {
        Self::Text(text.into())
    }
}
impl<'a> From<Cow<'a, str>> for UiVar<'a> {
    fn from(text: Cow<'a, str>) -> Self {
        Self::Text(text)
    }
}
impl From<bool> for UiVar<'_> {
    fn from(on: bool) -> Self {
        Self::Flag(on)
    }
}
impl From<Color> for UiVar<'_> {
    fn from(color: Color) -> Self {
        Self::Color(color)
    }
}
impl From<Texture> for UiVar<'_> {
    fn from(texture: Texture) -> Self {
        Self::Image(texture.into())
    }
}
impl From<super::UiImage> for UiVar<'_> {
    fn from(image: super::UiImage) -> Self {
        Self::Image(image)
    }
}
impl From<f64> for UiVar<'_> {
    fn from(n: f64) -> Self {
        Self::Number(n)
    }
}
impl From<f32> for UiVar<'_> {
    fn from(n: f32) -> Self {
        // As it was written: 0.1, not 0.10000000149.
        let wide = f64::from(n);
        let short = (wide * 1e6).round() / 1e6;
        Self::Number(if short as f32 == n { short } else { wide })
    }
}
macro_rules! whole_var {
    ($($t:ty),*) => {$(
        impl From<$t> for UiVar<'_> {
            fn from(n: $t) -> Self {
                Self::Whole(n as i64)
            }
        }
    )*};
}
whole_var!(i8, i16, i32, i64, u8, u16, u32, u64, usize, isize);

impl UiVar<'_> {
    /// The same, without its words being copied.
    pub(super) fn lent(&self) -> UiVar<'_> {
        match self {
            Self::Text(t) => UiVar::Text(Cow::Borrowed(t)),
            Self::Whole(n) => UiVar::Whole(*n),
            Self::Number(n) => UiVar::Number(*n),
            Self::Flag(on) => UiVar::Flag(*on),
            Self::Color(c) => UiVar::Color(*c),
            Self::Image(i) => UiVar::Image(*i),
        }
    }

    /// What a file gives one of its parts.
    fn given(json: &Value) -> UiVar<'static> {
        match json {
            Value::Bool(on) => UiVar::Flag(*on),
            Value::Number(n) => match n.as_i64() {
                Some(n) => UiVar::Whole(n),
                None => UiVar::Number(n.as_f64().unwrap_or(0.0)),
            },
            Value::String(text) => UiVar::Text(Cow::Owned(text.clone())),
            _ => UiVar::Text(Cow::Borrowed("")),
        }
    }

    pub(super) fn kept(self) -> UiVar<'static> {
        match self {
            Self::Text(t) => UiVar::Text(Cow::Owned(t.into_owned())),
            Self::Whole(n) => UiVar::Whole(n),
            Self::Number(n) => UiVar::Number(n),
            Self::Flag(on) => UiVar::Flag(on),
            Self::Color(c) => UiVar::Color(c),
            Self::Image(i) => UiVar::Image(i),
        }
    }

    /// As it stands in a text.
    fn arg(&self) -> Arg {
        match self {
            Self::Text(t) => Arg::Text(t.to_string()),
            Self::Whole(n) => Arg::Int(*n),
            Self::Number(n) => Arg::Number(*n),
            Self::Flag(on) => Arg::Text(on.to_string()),
            Self::Color(_) | Self::Image(_) => Arg::Text(String::new()),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Self::Whole(n) => Some(*n as f64),
            Self::Number(n) => Some(*n),
            Self::Flag(on) => Some(f64::from(u8::from(*on))),
            _ => None,
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Self::Text(_) => "a text",
            Self::Whole(_) | Self::Number(_) => "a number",
            Self::Flag(_) => "yes or no",
            Self::Color(_) => "a colour",
            Self::Image(_) => "a picture",
        }
    }
}

/// A value the game gave a screen.
struct Held {
    name: String,
    var: UiVar<'static>,
    arg: Arg,
}

/// A node made from a file.
pub(super) struct Built {
    /// What it was made from, without its children.
    pub node: FileNode,
    pub id: UiId,
    /// Where its children go: itself, or a window's content.
    inner: UiId,
    children: Vec<usize>,
    /// Its picture and font, once the engine loaded them.
    texture: Option<Texture>,
    font: Option<Font>,
    /// Its picture or font isn't there.
    missing: bool,
    /// Something is in it.
    filled: bool,
}

/// A screen made from a file.
pub(super) struct Opened {
    path: String,
    pub root: UiId,
    /// Its theme: the game's, or one of its own.
    theme: u8,
    /// Its nodes, the root first; empty while the file couldn't be read.
    pub built: Vec<Built>,
    values: Vec<Held>,
    /// The values its file gives its parts; the game's go before them.
    given: Vec<Held>,
    /// The files of its parts.
    uses: Vec<String>,
    /// What it was made from, and which of its rules apply now.
    pub(super) read: Option<Arc<ReadFile>>,
    pub(super) on: Vec<bool>,
    /// It is a row of this list: its actions are `list/action`.
    row: Option<String>,
    /// Another copy of it says what is wrong.
    quiet: bool,
    /// Names the game set or asked for that aren't in the file, told once.
    told: Vec<String>,
    /// Of those that were set: not told yet.
    untold: Vec<String>,
    /// Its nodes go once it is closed ([`Ui::open`]).
    goes: bool,
    /// The nodes that its file names neighbours of.
    routed: Vec<UiId>,
    /// Frames it has been up, and has been closed again.
    up: u32,
    gone: u32,
}

impl Opened {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn is_row(&self) -> bool {
        self.row.is_some()
    }

    /// The values that the game gave it.
    pub fn values(&self) -> impl Iterator<Item = (&str, &UiVar<'static>)> {
        self.values.iter().map(|held| (held.name.as_str(), &held.var))
    }
}

/// What a file that isn't a whole screen by itself stands in: a button alone,
/// or the row of a list.
fn in_a_box(mut node: FileNode, row: bool, alone: bool) -> FileNode {
    let kind = if alone { Kind::Panel } else { Kind::Column };
    let mut outer = FileNode::new(kind, "root".into());
    if row {
        outer.layout.insert("width".into(), "fill".into());
        outer.layout.insert("height".into(), "fill".into());
        outer.layout.insert("gap".into(), 0.into());
        let says = |key: &str| node.layout.contains_key(key);
        if !says("height") && !says("grow") && !says("aspect") {
            node.layout.insert("grow".into(), 1.into());
        }
    }
    outer.children.push(node);
    outer
}

/// A picture or font a node waits for.
struct Wanted {
    node: UiId,
    path: String,
    kind: Asset,
}

#[derive(Default)]
pub(super) struct UiFiles {
    /// Whose files are read ([`UiFilesHome`]).
    pub home: Option<u32>,
    pub open: Vec<Opened>,
    /// The files that are parts of others, as they were read.
    pub parts: HashMap<String, Result<Arc<ReadFile>, String>>,
    /// The last of each of them that could be read.
    pub right: HashMap<String, Arc<ReadFile>>,
    /// Texts that an editor has stand for files while they are changed there.
    pub given: HashMap<String, String>,
    /// The lists the game filled.
    pub fills: Vec<Filled>,
    /// The pictures that values name by their file.
    pictures: HashMap<String, Texture>,
    problems: HashMap<String, Vec<String>>,
    wanted: Vec<Wanted>,
    scratch: String,
    /// The name of the value that is being shown.
    name: String,
    /// What the rules were worked out for last.
    pub(super) situation: super::file_when::Situation,
    /// Where the focus was when a rule changed a screen.
    pub(super) focus_at: Option<glam::Vec2>,
}

thread_local! {
    /// Where the UIs of each running game find their files. A `Ui` can go to
    /// another thread, what reads files can't: it keeps only the number.
    static HOMES: RefCell<Vec<Home>> = const { RefCell::new(Vec::new()) };
}

struct Home {
    id: u32,
    sources: SharedSources,
    watcher: crate::hot_reload::SharedWatcher,
}

/// Lends a game's files to its UIs for as long as it lives.
pub(crate) struct UiFilesHome(u32);

impl UiFilesHome {
    pub(crate) fn new(sources: SharedSources, watcher: crate::hot_reload::SharedWatcher) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        HOMES.with_borrow_mut(|homes| homes.push(Home { id, sources, watcher }));
        Self(id)
    }

    pub(crate) fn lend(&self, ui: &mut Ui) {
        if ui.files.home != Some(self.0) {
            ui.files.home = Some(self.0);
            // What it opened before is watched from now on.
            ui.files.parts.clear();
            for file in &ui.files.open {
                for path in std::iter::once(&file.path).chain(&file.uses) {
                    let _ = ui.files.read(path);
                }
            }
        }
    }
}

impl Drop for UiFilesHome {
    fn drop(&mut self) {
        // At the end of a thread the list may be gone first.
        let _ = HOMES.try_with(|homes| homes.borrow_mut().retain(|h| h.id != self.0));
    }
}

/// `[left, top, width, height]` as a part of a picture. One without a size is
/// all of it.
fn region(value: &Value) -> Option<crate::camera::Rect> {
    let mut n = value.as_array()?.iter().filter_map(Value::as_f64).map(|n| n as f32);
    let (x, y, w, h) = (n.next()?, n.next()?, n.next()?, n.next()?);
    (w > 0.0 && h > 0.0).then(|| crate::camera::Rect::new(x, y, w, h))
}

impl UiFiles {
    /// Keeps what is wrong in file `path`, and logs what is new.
    pub(super) fn say_problems(&mut self, path: &str, problems: Vec<String>) {
        if self.problems.get(path).is_none_or(|old| *old != problems) {
            for problem in &problems {
                ponko_base::say!(Error in path, "{path}: {problem}");
            }
            self.problems.insert(path.to_string(), problems);
        } else {
            ponko_base::messages::still_so(path);
        }
    }

    /// The picture of a node: that of its file, or of a value.
    fn picture(&self, file: &Opened, b: &Built) -> Option<super::UiImage> {
        let texture = match b.node.text("texture").and_then(bound_name) {
            None => b.texture,
            Some(name) => match &file.value(name)?.var {
                // The game says which part, too.
                UiVar::Image(image) if image.region.is_some() => return Some(*image),
                UiVar::Image(image) => Some(image.texture),
                // One that isn't there is squares, which the node has.
                UiVar::Text(path) => self.pictures.get(path.as_ref()).copied().or(b.texture),
                _ => None,
            },
        };
        let region = b.node.keys.get("region").and_then(region);
        texture.map(|texture| super::UiImage { texture, region })
    }

    /// One more thing that is wrong in file `path`.
    fn add_problem(&mut self, path: &str, what: String) {
        let problems = self.problems.entry(path.to_string()).or_default();
        if !problems.contains(&what) {
            ponko_base::say!(Error in path, "{path}: {what}");
            problems.push(what);
        }
    }

    /// The text of file `path`; a game is also told when it changes.
    pub(super) fn read(&self, path: &str) -> Result<String, Error> {
        if let Some(text) = self.given.get(path) {
            return Ok(text.clone());
        }
        let found = HOMES.with_borrow(|homes| match homes.iter().find(|h| Some(h.id) == self.home) {
            Some(home) => {
                if let Some(place) = crate::assets::place_of(&home.sources, path) {
                    home.watcher.watch(path, place, crate::hot_reload::Asset::UiFile);
                }
                home.sources.find(path)?.into_text(path)
            }
            None => Sources::default().find(path)?.into_text(path),
        });
        // The engine's own, which a game can have instead.
        match crate::options::ready_file(path) {
            Some(ready)
                if found
                    .as_ref()
                    .is_err_and(|e| e.kind() == crate::error::ErrorKind::NotFound) =>
            {
                Ok(ready.to_string())
            }
            _ => found,
        }
    }
}

/// # Menus and HUDs from files
///
/// A screen can be a file (`"format": "ponko-ui"`) instead of code: which
/// nodes there are, where they are and what they look like. The game opens it
/// with one line and drives it by three kinds of names: the *values* it
/// [sets](Self::set), the *actions* it [asks for](Self::action), and the
/// *nodes* it [finds](Self::find_in). While the game runs, a saved file
/// changes the open screen. The guide's "Menus as files" has every kind of
/// node and every key.
impl Ui {
    /// Opens a menu from a file and gives it the input: makes its nodes and
    /// pushes them as a screen ([`push_screen_with_mode`](Self::push_screen_with_mode)).
    /// The node it gives is the screen's root.
    ///
    /// It closes as any screen does: by Escape or a gamepad's East button, by
    /// a button with `"closes_screen": true`, or with [`close`](Self::close).
    /// Its nodes are removed then, so opening it again gives a new one. Two
    /// open copies of one file have their own names and values.
    ///
    /// A file that is missing or broken is no reason to stop: the screen
    /// says what is wrong, as the log does, and is there as soon as the file
    /// is right.
    /// ```no_run
    /// use ponko::prelude::*;
    /// use ponko::ui::{ScreenMode, UiId};
    /// # struct Wallet { coins: u32 }
    /// # fn f(ctx: &mut Ctx, wallet: &mut Wallet) {
    /// let shop = ctx.ui.open("ui/shop.json", ScreenMode::Modal);
    /// // .. and every frame:
    /// ctx.ui.set(shop, "coins", wallet.coins);
    /// if ctx.ui.action(shop, "buy") {
    ///     wallet.coins -= 30;
    /// }
    /// # }
    /// ```
    pub fn open(&mut self, path: &str, mode: ScreenMode) -> UiId {
        let root = self.load(path);
        if let Some(file) = self.files.open.last_mut() {
            file.goes = true;
        }
        self.push_screen_with_mode(root, mode);
        root
    }

    /// Opens a file as a HUD: below every screen and without the input
    /// ([`show_hud`](Self::show_hud)). [`close`](Self::close) takes it away.
    /// ```no_run
    /// use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, health: f32) {
    /// let hud = ctx.ui.open_hud("ui/hud.json");
    /// // .. and every frame:
    /// ctx.ui.set(hud, "health", health);
    /// # }
    /// ```
    pub fn open_hud(&mut self, path: &str) -> UiId {
        let root = self.load(path);
        if let Some(file) = self.files.open.last_mut() {
            file.goes = true;
        }
        self.show_hud(root);
        root
    }

    /// Makes the nodes of a file under a node of yours, in its flow: a panel
    /// from a file in a screen made in code.
    /// ```no_run
    /// use ponko::ui::{Ui, UiId};
    /// # fn f(ui: &mut Ui, sidebar: UiId) {
    /// let quests = ui.add_file(sidebar, "ui/quests.json");
    /// ui.set(quests, "count", 3);
    /// # }
    /// ```
    ///
    /// # Panics
    /// If `parent` was removed or belongs to another UI, as
    /// [`add_child`](Self::add_child) does.
    pub fn add_file(&mut self, parent: UiId, path: &str) -> UiId {
        let root = self.add_child(parent, UiWidget::Panel, UiLayout::auto());
        self.fill_with_file(root, path, None);
        root
    }

    /// Makes the nodes of a file without showing them, for you to push, show
    /// as a HUD or give to [`Game::state_screen`](crate::game::Game::state_screen).
    /// They stay when the screen is closed, until you [`remove`](Self::remove)
    /// them.
    /// ```no_run
    /// use ponko::ui::Ui;
    /// # fn f(ui: &mut Ui) {
    /// let map = ui.load("ui/map.json");
    /// ui.push_modeless(map);
    /// ui.pop_screen();
    /// ui.push_modeless(map); // the same nodes, as they were
    /// # }
    /// ```
    pub fn load(&mut self, path: &str) -> UiId {
        let root = self.add(UiWidget::Panel, UiLayout::auto());
        self.fill_with_file(root, path, None);
        root
    }

    /// Makes the nodes of file `path` in row `row` of the list named `list`.
    pub(super) fn row_from_file(&mut self, row: UiId, path: &str, list: &str, quiet: bool) -> UiId {
        let root = self.add_child(row, UiWidget::Panel, UiLayout::auto());
        // In the row of another list: `days/quests`.
        let around = std::iter::successors(self.parent(row), |&at| self.parent(at));
        let outer = around.filter_map(|at| self.files.open.iter().find(|open| open.root == at)?.row.as_deref());
        let name = outer
            .take(1)
            .fold(list.to_string(), |list, outer| format!("{outer}/{list}"));
        self.fill_with_file(root, path, Some((&name, quiet)));
        root
    }

    /// `row`: the list it is a row of, and whether another row says what is
    /// wrong.
    fn fill_with_file(&mut self, root: UiId, path: &str, row: Option<(&str, bool)>) {
        self.files.open.push(Opened {
            path: path.to_string(),
            root,
            theme: 0,
            built: Vec::new(),
            values: Vec::new(),
            given: Vec::new(),
            uses: Vec::new(),
            read: None,
            on: Vec::new(),
            row: row.map(|r| r.0.to_string()),
            quiet: row.is_some_and(|r| r.1),
            told: Vec::new(),
            untold: Vec::new(),
            goes: false,
            routed: Vec::new(),
            up: 0,
            gone: 0,
        });
        let read = match row {
            // Every row is a copy of the same.
            Some(_) => self.files.part(path, &mut Vec::new()),
            None => self.read_file(path),
        };
        let index = self.files.open.len() - 1;
        self.show_file(index, &read);
    }

    /// Reads file `path` and says what is wrong in it.
    fn read_file(&mut self, path: &str) -> Result<Arc<ReadFile>, String> {
        if self.files.home.is_none() {
            // Nobody says when one changes.
            self.files.parts.clear();
        }
        let read = self.files.whole(path, &mut Vec::new()).map(Arc::new);
        let problems = match &read {
            Ok(file) => file.problems.clone(),
            Err(e) => vec![e.clone()],
        };
        self.files.say_problems(path, problems);
        read
    }

    /// What is wrong in UI file `path`, which was opened: each says the
    /// line, the node and what is expected. The log says the same.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// for problem in ctx.ui.file_problems("ui/shop.json") {
    ///     eprintln!("shop: {problem}");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn file_problems(&self, path: &str) -> &[String] {
        self.files.problems.get(path).map_or(&[], Vec::as_slice)
    }

    /// Closes a screen or takes away a HUD, wherever in the stack it is.
    /// One from [`open`](Self::open) or [`open_hud`](Self::open_hud) is then
    /// removed; the nodes of others stay.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let (menu, dialog) = (ui.root().id(), ui.root().id());
    /// ui.push_modeless(menu);
    /// ui.push_modal(dialog);
    /// ui.close(menu);
    /// assert!(!ui.is_screen(menu) && ui.top_screen() == Some(dialog));
    /// ```
    pub fn close(&mut self, screen: UiId) {
        self.take_out_screen(screen);
        self.hide_hud(screen);
    }

    /// The screen, HUD or part of one made from file `path`, if there is one;
    /// of several the one opened last. For the systems that drive a screen
    /// that others open, such as
    /// [`Game::state_screen_file`](crate::game::Game::state_screen_file).
    ///
    /// A screen that was just closed is still given for half a second, so that
    /// its last [action](Self::action) can be asked for;
    /// [`is_shown`](Self::is_shown) tells whether it is up.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn system(ctx: &mut Ctx) {
    /// if let Some(pause) = ctx.ui.file_screen("ui/pause.json")
    ///     && ctx.ui.action(pause, "quit")
    /// {
    ///     ctx.quit();
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn file_screen(&self, path: &str) -> Option<UiId> {
        let open = self.files.open.iter().rev();
        open.filter(|f| f.path == path && f.row.is_none())
            .map(|f| f.root)
            .find(|&root| self.node(root).is_some())
    }

    /// Gives a value to a screen from a file: every place in the file that
    /// says `{name}` shows it, a text, a bar, whether something is shown. A
    /// text, a number, `true` or `false`, a [`Color`] or a [`Texture`].
    ///
    /// Call it every frame if you like: a value that is as it was costs
    /// nothing. `screen` is what [`open`](Self::open) gave.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, shop: ponko::ui::UiId, coins: u32) {
    /// ctx.ui.set(shop, "coins", coins); // "text": "{coins} coins"
    /// ctx.ui.set(shop, "can_buy", coins >= 30); // "enabled": "{can_buy}"
    /// # }
    /// ```
    pub fn set<'a>(&mut self, screen: UiId, name: &str, value: impl Into<UiVar<'a>>) {
        let value = value.into();
        let Some(at) = self.files.open.iter().position(|f| f.root == screen) else {
            // A screen that was closed: the system that drives it runs on.
            return;
        };
        let file = &mut self.files.open[at];
        let slot = file.values.iter().position(|v| v.name == name);
        let slot = match slot {
            Some(i) if file.values[i].var == value => return,
            Some(i) => {
                let held = &mut file.values[i];
                held.arg = value.arg();
                held.var = value.kept();
                i
            }
            None => {
                file.values.push(Held {
                    name: name.to_string(),
                    arg: value.arg(),
                    var: value.kept(),
                });
                if !file.built.is_empty() && !file.shows(name) {
                    file.untold.push(name.to_string());
                }
                file.values.len() - 1
            }
        };
        self.show_value(at, slot);
    }

    /// Whether something in the file of `screen` shows the value `name`.
    pub(super) fn file_shows(&self, screen: UiId, name: &str) -> bool {
        let file = self.files.open.iter().find(|f| f.root == screen);
        file.is_some_and(|f| f.built.is_empty() || f.shows(name))
    }

    /// Takes back a value of a row, which now shows an item without it.
    pub(super) fn unset(&mut self, screen: UiId, name: &str) {
        let Some(at) = self.files.open.iter().position(|f| f.root == screen) else {
            return;
        };
        let file = &mut self.files.open[at];
        if let Some(slot) = file.values.iter().position(|v| v.name == name) {
            let held = &mut file.values[slot];
            (held.var, held.arg) = (UiVar::Text(Cow::Borrowed("")), UNSET.clone());
            self.show_value(at, slot);
            self.files.open[at].values.remove(slot);
        }
    }

    /// [`find_in`](Self::find_in) for a name that a file may well not have.
    pub(crate) fn find_if_there(&self, screen: UiId, name: &str) -> Option<UiId> {
        let file = self.files.open.iter().find(|f| f.root == screen)?;
        let id = file.named(name)?.id;
        self.node(id).map(|_| id)
    }

    /// The node named `name` in a screen from a file. `None` if you removed
    /// it, or if there is none, which is told once with the names there are.
    /// ```no_run
    /// # fn f(ui: &mut ponko::ui::Ui, shop: ponko::ui::UiId) {
    /// if let Some(list) = ui.find_in(shop, "goods") {
    ///     ui.set_list_len(list, 40);
    /// }
    /// # }
    /// ```
    pub fn find_in(&mut self, screen: UiId, name: &str) -> Option<UiId> {
        if let Some(found) = self.find_if_there(screen, name) {
            return Some(found);
        }
        let at = self.files.open.iter().position(|f| f.root == screen)?;
        let file = &mut self.files.open[at];
        if file.named(name).is_some() {
            return None; // removed since
        }
        if !file.told.iter().any(|t| t == name) {
            file.told.push(name.to_string());
            // One in a part with no name has none for code.
            let names = file.built.iter().filter_map(|b| b.node.text("name"));
            let names: Vec<&str> = names.filter(|n| !n.starts_with('#')).collect();
            ponko_base::say!(
                Warn,
                "{}: no node is named \"{name}\"{}",
                file.path,
                there_are(name, &names)
            );
        }
        None
    }

    /// A node of a shown file by its name alone, for tools: the topmost.
    pub(super) fn find_in_files(&self, name: &str) -> Option<UiId> {
        let mut found = None;
        for file in self.files.open.iter().filter(|f| f.row.is_none()) {
            if let Some(b) = file.named(name)
                && self.node(b.id).is_some()
                && (found.is_none() || self.is_shown(b.id))
            {
                found = Some(b.id);
            }
        }
        found
    }

    // ---- making the nodes -------------------------------------------------

    /// Makes opened file `at` what `read` says. One that can't be read leaves
    /// the old nodes, or says so where the screen would be.
    pub(super) fn show_file(&mut self, at: usize, read: &Result<Arc<ReadFile>, String>) {
        let (root, parent) = (self.files.open[at].root, self.parent(self.files.open[at].root));
        let read = match read {
            Ok(read) => read,
            Err(why) => {
                if self.files.open[at].built.is_empty() {
                    let path = self.files.open[at].path.clone();
                    self.show_broken_file(root, &path, why);
                }
                return;
            }
        };
        let beside = |theme: &String| file_beside(&self.files.open[at].path, theme);
        let theme = read.theme.as_ref().map(beside);
        self.files.open[at].theme = self.theme_of_file(theme.as_deref());
        self.styles.unsure = true;
        // The values that parts are given now, and which of them are new.
        let given = |(name, json): &(String, Value)| {
            let var = UiVar::given(json);
            Held {
                name: name.clone(),
                arg: var.arg(),
                var,
            }
        };
        let given: Vec<Held> = read.given.iter().map(given).collect();
        let file = &mut self.files.open[at];
        file.uses.clone_from(&read.uses);
        let was = std::mem::replace(&mut file.given, given);
        let same = |a: &Held, list: &[Held]| list.iter().any(|b| a.name == b.name && a.var == b.var);
        let mut other: Vec<String> = Vec::new();
        for (list, there) in [(&was, &file.given), (&file.given, &was)] {
            let new = list.iter().filter(|held| !same(held, there));
            other.extend(new.map(|held| held.name.clone()));
        }
        let on = self.rules_on(&read.rules);
        let mut tree = super::file_when::applied(&read.root, &read.rules, &on);
        (self.files.open[at].read, self.files.open[at].on) = (Some(read.clone()), on);
        fill_slot(&mut tree, &mut Some(Vec::new()));
        if self.files.open[at].row.is_some() || !tree.kind.can_be_screen() {
            tree = in_a_box(tree, self.files.open[at].row.is_some(), parent.is_none());
        }
        let mut old = std::mem::take(&mut self.files.open[at].built);
        if old.is_empty() {
            // The words that stood for it.
            while let Some(child) = self.node(root).and_then(|n| n.children.first().copied()) {
                self.remove(child);
            }
        }
        let was = (!old.is_empty()).then_some(0);
        let mut making = Making {
            at,
            used: vec![false; old.len()],
            old: &mut old,
            new: Vec::new(),
        };
        self.make_node(&mut making, &tree, None, was);
        let Making { used, new, .. } = making;
        self.files.open[at].built = new;
        for (gone, used) in old.iter().zip(used) {
            if !used {
                self.remove(gone.id);
            }
        }
        // Where the focus starts, and what keeps clear of the notch.
        let focus = read.focus.as_deref();
        for i in 0..self.files.open[at].built.len() {
            let b = &self.files.open[at].built[i];
            let (id, first) = (b.id, focus.is_some() && b.node.text("name") == focus);
            if let Some(n) = self.node_mut(id) {
                n.initial_focus = first;
            }
        }
        self.route(at);
        for name in other {
            self.show_name(at, &name);
        }
        self.check_given(at);
        let safe = read.safe_area.unwrap_or(parent.is_none());
        self.set_inside_safe_area(root, safe);
        let file = &mut self.files.open[at];
        let set: Vec<String> = file.values.iter().map(|v| v.name.clone()).collect();
        file.untold = set
            .into_iter()
            .filter(|name| !file.shows(name) && !file.told.contains(name))
            .collect();
        self.locale.dirty = true;
        self.refill(root);
    }

    /// Has the focus go the ways that opened file `at` names.
    fn route(&mut self, at: usize) {
        use super::UiDirection::{Down, Left, Right, Up};
        for id in std::mem::take(&mut self.files.open[at].routed) {
            for way in [Up, Down, Left, Right] {
                self.set_neighbor(id, way, None);
            }
        }
        let file = &self.files.open[at];
        let mut ways = Vec::new();
        for b in &file.built {
            for (way, name) in b.node.neighbors() {
                let way = match way {
                    "up" => Up,
                    "down" => Down,
                    "left" => Left,
                    _ => Right,
                };
                ways.extend(file.named(name).map(|near| (b.id, way, near.id)));
            }
        }
        for (id, way, near) in ways {
            self.set_neighbor(id, way, Some(near));
            self.files.open[at].routed.push(id);
        }
    }

    /// Stands for a file that can't be read, so that a menu isn't just
    /// nothing with the input gone.
    fn show_broken_file(&mut self, root: UiId, path: &str, why: &str) {
        self.remove_children(root);
        let layout = UiLayout::auto().vertical().padding(20.0).gap(10.0).width(480.0);
        let pinned = self.parent(root).is_none();
        self.set_layout(root, if pinned { layout.pin(UiPin::Center) } else { layout });
        self.label(root, format!("{path} can't be shown")).wrap();
        if cfg!(debug_assertions) {
            let ink = self.theme.text;
            self.label(root, why).wrap().color(ink.with_alpha(ink.a * 0.7));
        }
    }

    fn remove_children(&mut self, id: UiId) {
        while let Some(child) = self.node(id).and_then(|n| n.children.last().copied()) {
            self.remove(child);
        }
    }

    /// Makes `node` and what is in it; `parent` is where it goes, `None` for
    /// the root. `was` is the old node that stood there, if one did.
    fn make_node(&mut self, m: &mut Making<'_>, node: &FileNode, parent: Option<Place>, was: Option<usize>) -> usize {
        // The root is always the same node; one that code removed is made
        // again.
        let was = was.filter(|&i| parent.is_none() || self.node(m.old[i].id).is_some());
        let (id, inner) = match (was, parent) {
            (Some(i), _) => {
                m.used[i] = true;
                (m.old[i].id, m.old[i].inner)
            }
            (None, None) => {
                let root = self.files.open[m.at].root;
                (root, root)
            }
            (None, Some(place)) => self.new_node(place.id, node),
        };
        if let Some(place) = parent
            && was.is_some()
            && !place.fixed
            && self.parent(id) != Some(place.id)
        {
            self.set_parent(id, place.id);
        }
        let mut alone = node.clone();
        let children = std::mem::take(&mut alone.children);
        // A picture that wasn't there is asked for again.
        let (texture, font, same) = match was {
            Some(i) => {
                let old = &m.old[i];
                let same = |key: &str| old.node.keys.get(key) == alone.keys.get(key);
                let texture = old.texture.filter(|_| same("texture") && !old.missing);
                let font = old.font.filter(|_| same("font") && !old.missing);
                let as_was = old.node.keys == alone.keys
                    && old.node.layout == alone.layout
                    && (&old.node.prefix, &old.node.args) == (&alone.prefix, &alone.args)
                    && old.node.kind == alone.kind
                    && old.filled != children.is_empty();
                (texture, font, as_was && !old.missing)
            }
            None => (None, None, false),
        };
        let index = m.new.len();
        m.new.push(Built {
            node: alone,
            id,
            inner,
            children: Vec::new(),
            texture,
            font,
            missing: false,
            filled: !children.is_empty(),
        });
        if !same {
            let before = was.map(|i| m.old[i].node.clone());
            // It is put where the setters find it.
            std::mem::swap(&mut self.files.open[m.at].built, &mut m.new);
            self.dress(m.at, index, before.as_ref());
            std::mem::swap(&mut self.files.open[m.at].built, &mut m.new);
        } else if parent.is_some_and(|p| p.moved) {
            std::mem::swap(&mut self.files.open[m.at].built, &mut m.new);
            self.dress_place(m.at, index);
            std::mem::swap(&mut self.files.open[m.at].built, &mut m.new);
        }
        let panes = (node.kind == Kind::Split).then(|| self.panes(id)).flatten();
        let fixed = matches!(node.kind, Kind::Tabs | Kind::RadioGroup);
        let old_children: Vec<usize> = was.map(|i| m.old[i].children.clone()).unwrap_or_default();
        let mut wanted = Vec::with_capacity(children.len());
        let mut made = Vec::with_capacity(children.len());
        for (nth, child) in children.iter().enumerate() {
            let place = match (panes, nth) {
                (Some((first, _)), 0) => first,
                (Some((_, second)), _) => second,
                _ => inner,
            };
            let old = m.match_child(child, &old_children, nth, fixed);
            let i = self.make_node(
                m,
                child,
                Some(Place {
                    id: place,
                    fixed,
                    moved: !same,
                }),
                old,
            );
            wanted.push(m.new[i].id);
            made.push(i);
        }
        m.new[index].children = made;
        if panes.is_none() && node.kind != Kind::Tabs {
            self.order_children(inner, &wanted);
        }
        // The choice of tabs that are there only now.
        if fixed && was.is_none() && node.keys.contains_key("selected") {
            std::mem::swap(&mut self.files.open[m.at].built, &mut m.new);
            self.dress_state(m.at, index, None);
            std::mem::swap(&mut self.files.open[m.at].built, &mut m.new);
        }
        index
    }

    /// Puts the children a file has in its order; those that code added stay
    /// behind them.
    pub(super) fn order_children(&mut self, parent: UiId, wanted: &[UiId]) {
        let Some(n) = self.node(parent) else { return };
        if n.children.starts_with(wanted) {
            return;
        }
        let mut all: Vec<UiId> = wanted.to_vec();
        all.extend(n.children.iter().filter(|c| !wanted.contains(c)));
        let place = n.layout;
        let layouts: Vec<_> = all.iter().filter_map(|&c| self.node(c)).map(|n| n.layout).collect();
        let _ = self.tree.set_children(place, &layouts);
        if let Some(n) = self.node_mut(parent) {
            n.children = all;
        }
    }

    /// A new node under `parent`, and where its children go.
    fn new_node(&mut self, parent: UiId, node: &FileNode) -> (UiId, UiId) {
        let id = match node.kind {
            // Parts and slots are gone by now.
            Kind::Panel | Kind::Row | Kind::Column | Kind::Grid | Kind::Part | Kind::Slot => self.panel(parent).id(),
            Kind::Label => self.label(parent, "").id(),
            Kind::Title => self.title(parent, "").id(),
            Kind::Button => self.button(parent, "").id(),
            Kind::Image => self.add_child(parent, UiWidget::Image, UiLayout::auto()),
            Kind::Scroll => self.scroll_area(parent).id(),
            Kind::TextInput => self.text_input(parent).id(),
            Kind::Toggle => self.toggle(parent, "").id(),
            Kind::Slider => self.slider(parent).id(),
            Kind::Dropdown => self.dropdown::<&str>(parent, []).id(),
            Kind::Tabs => self.tabs(parent).id(),
            // What is behind the tabs is behind their pages.
            Kind::Tab => self.tab(parent, "").background(Color::TRANSPARENT).id(),
            Kind::RadioGroup => self.radio_group(parent).id(),
            Kind::Radio => self.radio(parent, "").id(),
            Kind::Progress => self.progress_bar(parent).id(),
            Kind::Spinner => self.spinner(parent).id(),
            Kind::NumberField => self.number_field(parent, 0.0).id(),
            Kind::KeyBinding => self.key_binding(parent, None).id(),
            Kind::List => {
                let columns = node.number("columns").map_or(1, |n| n as usize);
                self.grid_view(parent, columns, node.row_height(self)).id()
            }
            Kind::Split => {
                let down = node.layout.get("flow").and_then(Value::as_str) == Some("column");
                let axis = if down { UiAxis::Vertical } else { UiAxis::Horizontal };
                self.split(parent, axis).id()
            }
            Kind::Window => {
                let window = self.window(parent, "", node.window_options()).id();
                return (window, self.window_content(window).unwrap_or(window));
            }
            Kind::ColorPicker => self
                .color_picker(parent, Color::WHITE, UiColorPickerOptions::default())
                .id(),
            Kind::ColorButton => self
                .color_button(parent, Color::WHITE, UiColorPickerOptions::default())
                .id(),
            Kind::Table => {
                let headers = node.texts("headers");
                let table = self.table(parent, headers.iter().map(|h| UiColumn::new(*h))).id();
                if let Some(height) = node.number("row_height") {
                    let options = self.table_options(table).unwrap_or_default();
                    self.set_table_options(table, options.with_row_height(height.max(1.0)));
                }
                table
            }
            Kind::Chart => {
                let options = match node.text("chart") {
                    Some("bars") => UiChartOptions::bars(),
                    Some("sparkline") => UiChartOptions::sparkline(),
                    _ => UiChartOptions::default(),
                };
                self.line_chart(parent).chart_options(options).id()
            }
        };
        (id, id)
    }

    // ---- giving a node what its file says --------------------------------

    /// Gives node `index` of opened file `at` everything its file says.
    /// `before` is what it was made from last; what the player and the game
    /// changed since stays, where the file still says the same.
    fn dress(&mut self, at: usize, index: usize, before: Option<&FileNode>) {
        let b = &self.files.open[at].built[index];
        let (id, kind) = (b.id, b.node.kind);
        let node = b.node.clone();
        // Without either, a sound that code gave it stays.
        let sounds = |node: &FileNode| node.keys.contains_key("sound") || node.keys.contains_key("silent");
        if sounds(&node) || before.is_some_and(sounds) {
            self.set_silent(id, node.flag("silent").unwrap_or(false));
        }
        for (key, kind) in [
            ("texture", Asset::Picture),
            ("font", Asset::Font),
            ("sound", Asset::Sound),
        ] {
            let b = &self.files.open[at].built[index];
            let there = match kind {
                Asset::Picture => b.texture.is_some(),
                Asset::Font => b.font.is_some(),
                _ => node.flag("silent") == Some(true),
            };
            if let Some(name) = node.text(key).filter(|name| !there && bound_name(name).is_none()) {
                self.files.wanted.push(Wanted {
                    node: id,
                    path: file_beside(&self.files.open[at].path, name),
                    kind,
                });
            }
        }
        self.want_picture(at, index);
        if let Some(n) = self.node_mut(id) {
            n.name.clear();
            n.name.push_str(node.text("name").unwrap_or_default());
            n.pointer_events = node.flag("pointer_events").unwrap_or(true);
            n.clip_children = node.flag("clip").unwrap_or(false);
            n.closes_screen = node.flag("closes_screen").unwrap_or(false);
            n.turn = node.number("turn").unwrap_or(0.0).to_radians();
            n.pivot = node.keys.get("pivot").map_or(Vec2::splat(0.5), |v| pair(v).into());
            n.glides = node.number("glides").unwrap_or(0.0);
        }
        match (&self.files.open[at].row, node.text("action")) {
            (Some(list), Some(action)) => {
                let action = format!("{list}/{action}");
                self.set_action(id, &action);
            }
            (_, action) => self.set_action(id, action.unwrap_or_default()),
        }
        if node.keys.contains_key("draggable") || before.is_some() {
            let on = self.files.open[at].flag(&node, "draggable");
            self.set_draggable(id, on.unwrap_or(false));
        }
        if node.keys.contains_key("drop_target") || before.is_some() {
            self.set_drop_target(id, node.flag("drop_target").unwrap_or(false));
        }
        let live = match node.text("live") {
            Some("polite") => UiLive::Polite,
            Some("assertive") => UiLive::Assertive,
            _ => UiLive::Off,
        };
        self.set_live_region(id, live);
        if kind == Kind::TextInput {
            self.set_max_length(id, node.number("max_length").map(|n| n as usize));
        }
        if matches!(kind, Kind::TextInput | Kind::KeyBinding) {
            match node.text("placeholder_key") {
                Some(key) => self.set_placeholder_key(id, key),
                None => self.set_placeholder(id, node.text("placeholder").unwrap_or_default()),
            }
        }
        for key in SAID {
            if key != "tooltip" || node.keys.contains_key(key) || before.is_some() {
                self.dress_said(at, index, key);
            }
        }
        self.dress_look(at, index);
        self.dress_text(at, index, before);
        self.dress_state(at, index, before);
        self.dress_place(at, index);
    }

    /// What is said about it, one of [`SAID`], with the game's values in it.
    fn dress_said(&mut self, at: usize, index: usize, key: &str) {
        let mut text = std::mem::take(&mut self.files.scratch);
        let file = &self.files.open[at];
        let b = &file.built[index];
        let id = b.id;
        let value = |name: &str| Some(file.value(name).map_or(UNSET, |v| &v.arg));
        let numbers = &self.locale.numbers;
        numbers.fill(b.node.text(key).unwrap_or_default(), value, &mut text);
        match key {
            "tooltip" => self.set_tooltip(id, &text),
            "accessible_name" => self.set_accessible_name(id, &text),
            _ => self.set_accessible_description(id, &text),
        }
        self.files.scratch = text;
    }

    /// Its paint.
    fn dress_look(&mut self, at: usize, index: usize) {
        let file = &self.files.open[at];
        let b = &file.built[index];
        let (id, kind, node) = (b.id, b.node.kind, &b.node);
        if kind == Kind::Tab {
            return;
        }
        let base = match kind {
            Kind::Title => Base::Title,
            Kind::Row | Kind::Column | Kind::Grid => Base::Bare,
            _ => Base::Widget,
        };
        let Some(widget) = self.widget(id) else { return };
        let theme = file.theme;
        let which = Which {
            theme,
            style: self.styles.id(node.text("style").unwrap_or_default()),
            widget,
            base,
        };
        let look = self.styles.find(which);
        let mut p: UiPaint = self.styles.look(look).paint;
        let mut own = false;
        own |= base == Base::Bare || which.style != NONE;
        let color = |key: &str| {
            let text = node.text(key)?;
            match bound_name(text) {
                Some(name) => match &file.value(name)?.var {
                    UiVar::Color(c) => Some(*c),
                    UiVar::Text(word) => self.styles.themes[usize::from(theme)].color(word),
                    _ => None,
                },
                None => self.styles.themes[usize::from(theme)].color(text),
            }
        };
        let texture = self.files.picture(file, b);
        if node.keys.contains_key("texture") {
            p.texture = texture;
            p.slice = node.number("slice").unwrap_or(0.0);
            p.tiled = node.flag("tiled").unwrap_or(false);
            if kind == Kind::Button {
                // The picture is the button: its colours are the states'.
                p.background = Color::WHITE;
                p.hover = Color::rgb(0.86, 0.86, 0.86);
                p.pressed = Color::rgb(0.7, 0.7, 0.7);
                p.disabled = Color::rgba(0.6, 0.6, 0.6, 0.5);
            } else if kind != Kind::Image {
                p.background = Color::TRANSPARENT;
            }
            own = true;
        }
        let tint = kind == Kind::Button && node.keys.contains_key("texture");
        for (key, slot) in [
            ("background", &mut p.background),
            ("hover", &mut p.hover),
            ("pressed", &mut p.pressed),
            ("disabled", &mut p.disabled),
            ("accent", &mut p.accent),
            ("border", &mut p.border),
            ("color", &mut p.color),
        ] {
            if let Some(c) = color(key) {
                *slot = c;
                own |= key == "background";
            }
        }
        let own_color = kind == Kind::Image && color("color").is_some();
        if node.keys.contains_key("border") {
            p.border_width = p.border_width.max(1.0);
        }
        if let Some(width) = node.number("border_width") {
            p.border_width = width;
        }
        if let Some(radius) = node.keys.get("radius").and_then(corners) {
            p.radius = Some(radius);
        }
        if let Some(size) = node.number("text_size") {
            p.font_size = size;
        }
        if let Some(font) = b.font {
            p.font = font;
        }
        p.wrap = node.flag("wrap").unwrap_or(p.wrap);
        match node.text("text_align") {
            Some("start") => p.align = TextAlign::Start,
            Some("center") => p.align = TextAlign::Center,
            Some("end") => p.align = TextAlign::End,
            _ => {}
        }
        let (fit, italic, rich) = (node.number("fit"), node.flag("italic"), node.flag("rich"));
        let Some(n) = self.node_mut(id) else { return };
        n.look = look;
        // A font of the language goes over the node's own.
        let language = n.key.is_some() && n.paint.font != p.font;
        n.paint = p;
        n.own_background = own;
        // Anywhere else it is the words'.
        n.own_color = own_color;
        n.texture_state_tint = tint;
        n.label_fit = fit;
        self.locale.dirty |= language;
        self.set_italic(id, italic.unwrap_or(false));
        if matches!(kind, Kind::Label | Kind::Title | Kind::Button) {
            self.set_rich(id, rich.unwrap_or(false));
        }
    }

    /// The node that shows its text.
    fn text_node(&self, id: UiId, kind: Kind) -> Option<UiId> {
        match kind {
            Kind::Window => self.window_title(id),
            Kind::Tab => {
                let page = self.extra(id)?;
                self.tab_button(page.owner?, page.index)
            }
            _ => Some(id),
        }
    }

    fn dress_text(&mut self, at: usize, index: usize, before: Option<&FileNode>) {
        let file = &self.files.open[at];
        let b = &file.built[index];
        if !b.node.kind.has_text() {
            return;
        }
        let Some(id) = self.text_node(b.id, b.node.kind) else {
            return;
        };
        // What the player typed stays.
        let typed = b.node.kind == Kind::TextInput;
        if typed && before.is_some_and(|old| old.keys.get("text") == b.node.keys.get("text")) {
            return;
        }
        if let Some(key) = b.node.text("text_key") {
            let key = key.to_string();
            let args = self.table_values(file, &b.node);
            let args: Vec<(&str, Arg)> = args.iter().map(|(n, a)| (n.as_str(), a.clone())).collect();
            if let Some(n) = self.node_mut(id) {
                n.key = None;
            }
            self.set_text_key(id, &key, &args);
            return;
        }
        let mut text = std::mem::take(&mut self.files.scratch);
        let file = &self.files.open[at];
        let node = &file.built[index].node;
        let template = node.text("text").unwrap_or_default();
        // As with string tables: what is put into rich text shows as it is.
        // A text that is only a value is the game's own, with its marks.
        let mut plain: Vec<(String, Arg)> = Vec::new();
        if node.flag("rich") == Some(true) && bound_name(template).is_none() {
            node.values(&mut |name| {
                if let Some(Arg::Text(value)) = file.value(name).map(|v| &v.arg)
                    && value.contains('[')
                {
                    let mut escaped = String::new();
                    super::rich::escape_into(value, &mut escaped);
                    plain.push((name.to_string(), Arg::Text(escaped)));
                }
            });
        }
        self.locale.numbers.fill(
            template,
            |name| {
                let own = plain.iter().find(|(n, _)| n == name).map(|(_, arg)| arg);
                Some(own.unwrap_or_else(|| file.value(name).map_or(UNSET, |v| &v.arg)))
            },
            &mut text,
        );
        if self.text(id) != Some(text.as_str()) || self.text_key(id).is_some() {
            self.set_text(id, &text);
        }
        self.files.scratch = text;
    }

    /// Whether it can be used, what it stands at and what is chosen.
    fn dress_state(&mut self, at: usize, index: usize, before: Option<&FileNode>) {
        let b = &self.files.open[at].built[index];
        let (id, kind) = (b.id, b.node.kind);
        // What the player changed stays while the file says the same.
        let new = |key: &str, node: &FileNode| {
            node.keys.contains_key(key) && before.is_none_or(|old| old.keys.get(key) != node.keys.get(key))
        };
        let (value, selected, items) = (new("value", &b.node), new("selected", &b.node), new("items", &b.node));
        let range = kind == Kind::NumberField && ["min", "max", "step"].iter().any(|k| new(k, &b.node));
        let node = b.node.clone();
        if let Some(on) = self.files.open[at].flag(&node, "enabled") {
            self.set_enabled(id, on);
        } else if before.is_some_and(|old| old.keys.contains_key("enabled")) {
            self.set_enabled(id, true);
        }
        if range {
            let (min, max, step) = self.number_range(id).unwrap_or((f64::MIN, f64::MAX, 1.0));
            let or = |key: &str, else_: f64| node.keys.get(key).and_then(Value::as_f64).unwrap_or(else_);
            self.set_number_range(id, or("min", min), or("max", max), or("step", step));
        }
        if items {
            self.set_items(id, node.texts("items"));
        }
        if value {
            self.dress_value(at, index);
        }
        if selected {
            self.dress_choice(at, index);
        }
    }

    fn dress_value(&mut self, at: usize, index: usize) {
        let file = &self.files.open[at];
        let b = &file.built[index];
        let (id, kind) = (b.id, b.node.kind);
        let Some(value) = b.node.keys.get("value") else { return };
        let var = match value {
            Value::String(text) => match bound_name(text) {
                Some(name) => file.value(name).map(|v| v.var.clone()),
                None => text.parse().ok().map(UiVar::Color),
            },
            Value::Bool(on) => Some(UiVar::Flag(*on)),
            number => number.as_f64().map(UiVar::Number),
        };
        match (kind, var) {
            (Kind::ColorPicker | Kind::ColorButton, Some(UiVar::Color(c))) => self.set_color(id, c),
            (Kind::ColorPicker | Kind::ColorButton, _) => {}
            (Kind::NumberField, Some(var)) => {
                if let Some(n) = var.number() {
                    self.set_number(id, n);
                }
            }
            (_, var) => {
                let n = var.and_then(|v| v.number()).unwrap_or(0.0);
                self.set_value(id, n as f32);
            }
        }
    }

    fn dress_choice(&mut self, at: usize, index: usize) {
        let file = &self.files.open[at];
        let b = &file.built[index];
        let choice = match b.node.keys.get("selected") {
            Some(Value::String(text)) => bound_name(text).and_then(|name| file.value(name)?.var.number()),
            Some(n) => n.as_f64(),
            None => None,
        };
        if let Some(n) = choice.filter(|n| *n >= 0.0) {
            self.set_selected(b.id, Some(n as usize));
        }
    }

    /// Where it is, how large, and whether it is there.
    fn dress_place(&mut self, at: usize, index: usize) {
        let file = &self.files.open[at];
        let b = &file.built[index];
        let (id, inner, kind) = (b.id, b.inner, b.node.kind);
        let shown = file.flag(&b.node, "shown").unwrap_or(true);
        if kind == Kind::Window {
            let content = self.file_layout(b, true, false, None);
            let mut style = content.into_unstable_style();
            // The window has the size.
            style.size = taffy::Size::percent(1.0);
            style.position = taffy::Position::Relative;
            self.set_layout(inner, UiLayout::unstable_custom(style));
            if shown != self.is_window_open(id) {
                self.set_window_open(id, shown);
            }
            return;
        }
        if kind == Kind::Tab {
            // Its place is the strip's; its children are its own.
            let mut layout = self.file_layout(b, false, false, None);
            layout = layout.grow(1.0).min_height(0.0);
            self.set_layout(id, layout);
            return;
        }
        let picture = (kind == Kind::Image).then(|| self.files.picture(file, b)).flatten();
        let root = index == 0;
        let detached = root && self.parent(id).is_none();
        let mut layout = self.file_layout(b, root, detached, picture.map(|p| p.size()));
        // A number is a promise unless a least size is said beside it, and
        // what scrolls is as long as it is: only the rest gives way when
        // there is too little room.
        if let Some(parent) = self.parent(id).and_then(|p| self.node(p)) {
            let across = self.tree.style(parent.layout).is_ok_and(|s| {
                matches!(
                    s.flex_direction,
                    taffy::FlexDirection::Row | taffy::FlexDirection::RowReverse
                )
            });
            let (along, least) = if across {
                ("width", "min_width")
            } else {
                ("height", "min_height")
            };
            let said = &b.node.layout;
            let kept = said.get(along).is_some_and(Value::is_number) && !said.contains_key(least);
            if parent.widget == UiWidget::Scroll || kept {
                layout.style.flex_shrink = 0.0;
            }
        }
        self.set_layout(id, if shown { layout } else { layout.hidden() });
    }

    /// The layout of a node: its kind's own, changed by what its file says.
    fn file_layout(&self, b: &Built, root: bool, detached: bool, picture: Option<Vec2>) -> UiLayout {
        let node = &b.node;
        let look = self.node(b.id).map(|n| n.look);
        let gap = look.map_or(self.theme.spacing, |l| {
            self.styles.themes[usize::from(self.styles.which(l).theme)]
                .tokens
                .spacing
        });
        // How far the edge of its box reaches in: a line, or the frame of its
        // picture.
        let frame = self.node(b.id).map_or(0.0, |n| {
            let picture = if n.paint.texture.is_some() { n.paint.slice } else { 0.0 };
            n.paint.border_width.max(picture)
        });
        let word = |key: &str| node.layout.get(key).and_then(Value::as_str);
        let number = |key: &str| Some(node.layout.get(key)?.as_f64()? as f32);
        let flow = word("flow").unwrap_or(match node.kind {
            Kind::Row | Kind::Button => "row",
            Kind::Grid => "grid",
            _ => "column",
        });
        let holds = node.kind.holds() && node.kind != Kind::Split && (node.kind != Kind::Button || b.filled);
        let mut l = match flow {
            _ if !holds => UiLayout::auto(),
            "row" => UiLayout::auto().horizontal().gap(gap).align(UiAlign::Center),
            "grid" => {
                let l = match node.layout.get("columns") {
                    Some(shares @ Value::Array(_)) => UiLayout::columns_of(numbers(shares)),
                    Some(count) => UiLayout::columns(count.as_u64().unwrap_or(1) as usize),
                    None => UiLayout::columns(2),
                };
                let l = match number("row_height") {
                    Some(height) => {
                        let mut style = l.into_unstable_style();
                        style.grid_auto_rows = vec![taffy::prelude::length(height)];
                        UiLayout::unstable_custom(style)
                    }
                    None => l,
                };
                l.gap(gap)
            }
            _ => UiLayout::auto().vertical().gap(gap),
        };
        match node.kind {
            Kind::Panel | Kind::Window => l = l.padding((2.0 * gap).max(frame + gap)),
            Kind::Row | Kind::Column | Kind::Grid if detached => l = l.padding(2.0 * gap),
            Kind::Button if b.filled => l = l.padding(gap),
            Kind::Scroll => l = l.grow(1.0).min_height(0.0),
            Kind::Tabs => l = l.vertical().grow(1.0).min_height(0.0),
            Kind::Table | Kind::Split | Kind::Chart => l = l.grow(1.0).min_height(120.0),
            Kind::List => l = l.height(5.0 * node.row_height(self)),
            Kind::Image => {
                if let Some(size) = picture {
                    // One side given: the other follows the picture's shape.
                    let given = |key| node.layout.contains_key(key);
                    if !given("width") && !given("height") {
                        l = l.width(size.x).height(size.y);
                    } else if !given("aspect") && size.min_element() > 0.0 {
                        l = l.aspect(size.x / size.y);
                    }
                }
            }
            _ => {}
        }
        if let Some([left, top, right, bottom]) = look.and_then(|l| self.styles.look(l).padding) {
            l = l.paddings(left, top, right, bottom);
            // The style's, which another theme changes; not the file's own.
            l.fit.bare = false;
        }
        if root && detached {
            // A menu is in the middle; a screen with nothing drawn is the
            // whole window.
            l = match node.kind {
                Kind::Panel => l.pin(UiPin::Center).min_width(28.0 * gap),
                _ => l.fill_width().fill_height(),
            };
        }
        if let Some(on) = node.layout.get("mirror").and_then(Value::as_bool) {
            l = l.mirrored(on);
        }
        if let Some(pin) = word("pin") {
            l = match pin {
                "fill" => l.pin(UiPin::TopLeft).fill_width().fill_height(),
                pin => match ponko_base::floats::read(&Value::from(pin)) {
                    Ok(pin) => l.pin(pin),
                    Err(_) => l,
                },
            };
        }
        if let Some([x, y]) = node.layout.get("offset").map(pair) {
            l = l.offset(x, y);
        }
        for (key, across) in [("width", true), ("height", false)] {
            l = match node.layout.get(key) {
                Some(Value::String(text)) => match (length(text), across) {
                    (Some(Length::Share(share)), true) => l.width_fraction(share),
                    (Some(Length::Share(share)), false) => l.height_fraction(share),
                    (Some(Length::Fill), true) => l.fill_width(),
                    (Some(Length::Fill), false) => l.fill_height(),
                    (Some(Length::Auto), true) => {
                        l.fit.fill[0] = false;
                        l.style.size.width = taffy::Dimension::auto();
                        l
                    }
                    (Some(Length::Auto), false) => {
                        l.fit.fill[1] = false;
                        l.style.size.height = taffy::Dimension::auto();
                        l
                    }
                    (None, _) => l,
                },
                Some(size) => match (size.as_f64().unwrap_or(0.0) as f32, across) {
                    (size, true) => l.width(size),
                    (size, false) => l.height(size),
                },
                None => l,
            };
        }
        type Set = fn(UiLayout, f32) -> UiLayout;
        let sizes: [(&str, Set); 6] = [
            ("min_width", UiLayout::min_width),
            ("min_height", UiLayout::min_height),
            ("max_width", UiLayout::max_width),
            ("max_height", UiLayout::max_height),
            ("aspect", UiLayout::aspect),
            ("grow", UiLayout::grow),
        ];
        for (key, set) in sizes {
            if let Some(size) = number(key) {
                l = set(l, size);
            }
        }
        if let Some(v) = node.layout.get("gap") {
            let [x, y] = pair(v);
            l = l.gaps(x, y);
        }
        if let Some([left, top, right, bottom]) = node.layout.get("padding").map(sides) {
            l = l.paddings(left, top, right, bottom);
        }
        if let Some([left, top, right, bottom]) = node.layout.get("margin").map(sides) {
            l = l.margins(left, top, right, bottom);
        }
        if let Some(align) = word("align").and_then(align) {
            l = l.align(align);
        }
        if let Some(align) = word("align_self").and_then(align) {
            l = l.align_self(align);
        }
        l = match word("spread") {
            Some("start") => l.spread(UiSpread::Start),
            Some("center") => l.spread(UiSpread::Center),
            Some("end") => l.spread(UiSpread::End),
            Some("between") => l.spread(UiSpread::Between),
            _ => l,
        };
        if node.layout.get("wrap").and_then(Value::as_bool) == Some(true) {
            l = l.wrapping();
        }
        if let Some(span) = node.layout.get("span") {
            let [columns, rows] = match span {
                Value::Array(_) => pair(span),
                one => [one.as_f64().unwrap_or(1.0) as f32, 1.0],
            };
            l = l.spanning(columns as u16, rows as u16);
        }
        // A screen that is drawn itself reaches the edges of the window.
        let drawn =
            node.kind == Kind::Panel || node.keys.contains_key("background") || node.keys.contains_key("texture");
        match node.layout.get("bleed").and_then(Value::as_bool) {
            Some(on) => l.bleed(on),
            None => {
                let whole = l.fills();
                l.bleed(root && detached && drawn && whole)
            }
        }
    }

    // ---- parts and rows ---------------------------------------------------

    /// Asks for the picture whose file a value names.
    fn want_picture(&mut self, at: usize, index: usize) {
        let file = &self.files.open[at];
        let b = &file.built[index];
        let value = b
            .node
            .text("texture")
            .and_then(bound_name)
            .and_then(|name| file.value(name));
        if let Some(UiVar::Text(path)) = value.map(|v| &v.var)
            && !path.is_empty()
            && !self.files.pictures.contains_key(path.as_ref())
        {
            let (node, path) = (b.id, path.to_string());
            self.files.wanted.push(Wanted {
                node,
                path,
                kind: Asset::Picture,
            });
        }
    }

    /// The values for a text of the string tables, by the names they have
    /// where it was written.
    fn table_values(&self, file: &Opened, node: &FileNode) -> Vec<(String, Arg)> {
        let mut args: Vec<(String, Arg)> = Vec::with_capacity(node.args.len() + file.values.len());
        for (name, source) in &node.args {
            let arg = match bound_name(source) {
                Some(name) => file.value(name).map_or(UNSET, |v| &v.arg).clone(),
                None => {
                    let mut text = String::new();
                    let value = |name: &str| Some(file.value(name).map_or(UNSET, |v| &v.arg));
                    self.locale.numbers.fill(source, value, &mut text);
                    Arg::Text(text)
                }
            };
            args.push((name.clone(), arg));
        }
        for held in file.values.iter().chain(&file.given) {
            if let Some(short) = held.name.strip_prefix(node.prefix.as_str())
                && !args.iter().any(|a| a.0 == short)
            {
                args.push((short.to_string(), held.arg.clone()));
            }
        }
        args
    }

    /// Tells what a file gives its parts that isn't what they take.
    fn check_given(&mut self, at: usize) {
        let file = &self.files.open[at];
        if file.quiet || file.given.is_empty() {
            return;
        }
        let mut wrong = Vec::new();
        for held in &file.given {
            wrong.extend(file.built.iter().find_map(|b| b.wrong_kind(held)));
        }
        let path = file.path.clone();
        for what in wrong {
            let what = what.replace("the game set", "it is given");
            self.files.add_problem(&path, what);
        }
    }

    /// The node `name` of a screen, without a word if there is none.
    pub(super) fn named_in(&self, screen: UiId, name: &str) -> Option<UiId> {
        let file = self.files.open.iter().find(|f| f.root == screen)?;
        Some(file.named(name)?.id).filter(|&id| self.node(id).is_some())
    }

    /// The file that draws the rows of list `name`.
    pub(super) fn row_file(&self, screen: UiId, name: &str) -> Option<String> {
        let file = self.files.open.iter().find(|f| f.root == screen)?;
        let b = file.named(name).filter(|b| b.node.kind == Kind::List)?;
        Some(b.node.text("row")?.to_string())
    }

    /// What list `name` says without rows, and whether that is a key of the
    /// string tables.
    pub(super) fn empty_text(&self, screen: UiId, name: &str) -> Option<(String, bool)> {
        let file = self.files.open.iter().find(|f| f.root == screen)?;
        let node = &file.named(name)?.node;
        let key = node.text("empty_key").map(|key| (key.to_string(), true));
        key.or_else(|| Some((node.text("empty")?.to_string(), false)))
    }

    /// Says something about a screen's file, once.
    pub(super) fn tell_once(&mut self, screen: UiId, what: String) {
        if let Some(file) = self.files.open.iter_mut().find(|f| f.root == screen)
            && !file.told.contains(&what)
        {
            ponko_base::say!(Warn in &file.path, "{}: {what}", file.path);
            file.told.push(what);
        }
    }

    /// The kinds of the nodes that file `root` made.
    pub(super) fn kinds_in(&self, root: UiId) -> impl Iterator<Item = Kind> + '_ {
        let file = self.files.open.iter().find(|f| f.root == root);
        file.into_iter().flat_map(|f| &f.built).map(|b| b.node.kind)
    }

    /// The place of node `id` among those that file `root` made.
    pub(super) fn place_in_file(&self, root: UiId, id: UiId) -> Option<usize> {
        let file = self.files.open.iter().find(|f| f.root == root)?;
        file.built.iter().position(|b| b.id == id)
    }

    /// What can be used among the nodes that file `root` made: their places.
    pub(super) fn controls_in(&self, root: UiId) -> Vec<(usize, UiId)> {
        let file = self.files.open.iter().find(|f| f.root == root);
        let built = file.into_iter().flat_map(|f| f.built.iter().enumerate());
        built
            .filter(|(_, b)| b.node.kind.acts() && self.interactive(b.id))
            .map(|(i, b)| (i, b.id))
            .collect()
    }

    /// Row `root` shows another item: what the player did to the one before
    /// is not about this one.
    pub(super) fn forget_player(&mut self, root: UiId) {
        let Some(at) = self.files.open.iter().position(|f| f.root == root) else {
            return;
        };
        for index in 0..self.files.open[at].built.len() {
            let b = &self.files.open[at].built[index];
            let (id, kind) = (b.id, b.node.kind);
            let says_value = b.node.keys.contains_key("value");
            match kind {
                Kind::Toggle | Kind::Slider if !says_value => self.set_value(id, 0.0),
                Kind::TextInput => self.dress_text(at, index, None),
                Kind::Scroll => self.set_scroll(id, Vec2::ZERO),
                _ => {}
            }
            if kind.acts() {
                self.dress_state(at, index, None);
            }
            self.restart_state(id);
        }
    }

    // ---- values -----------------------------------------------------------

    /// Shows value `slot` of opened file `at` where the file says its name.
    fn show_value(&mut self, at: usize, slot: usize) {
        let mut name = std::mem::take(&mut self.files.name);
        name.clear();
        name.push_str(&self.files.open[at].values[slot].name);
        self.show_name(at, &name);
        self.files.name = name;
    }

    /// Shows the value `name` as it is now.
    fn show_name(&mut self, at: usize, name: &str) {
        for index in 0..self.files.open[at].built.len() {
            let file = &self.files.open[at];
            let b = &file.built[index];
            if b.node.keys.contains_key("text_key") {
                let (id, kind) = (b.id, b.node.kind);
                if b.node.args.iter().any(|(_, source)| mentions(source, name)) {
                    self.dress_text(at, index, None);
                } else if let Some(short) = name.strip_prefix(b.node.prefix.as_str())
                    && let Some(id) = self.text_node(id, kind)
                {
                    let arg = file.value(name).map_or(UNSET, |v| &v.arg).clone();
                    self.set_text_arg(id, short, &arg);
                }
            } else if b.node.text("text").is_some_and(|t| mentions(t, name)) {
                self.dress_text(at, index, None);
            }
            for key in SAID {
                let node = &self.files.open[at].built[index].node;
                if node.text(key).is_some_and(|t| mentions(t, name)) {
                    self.dress_said(at, index, key);
                }
            }
            let file = &self.files.open[at];
            let b = &file.built[index];
            let says = |key: &str| b.node.text(key).and_then(bound_name) == Some(name);
            if !b
                .node
                .keys
                .values()
                .any(|v| v.as_str().is_some_and(|t| bound_name(t).is_some()))
            {
                continue;
            }
            let look = [
                "background",
                "hover",
                "pressed",
                "disabled",
                "accent",
                "border",
                "color",
                "texture",
            ];
            let (look, place) = (look.iter().any(|k| says(k)), says("shown") || says("texture"));
            let (enabled, value, selected) = (says("enabled"), says("value"), says("selected"));
            let draggable = says("draggable").then(|| file.flag(&b.node, "draggable")).flatten();
            let wrong = file
                .value(name)
                .filter(|_| !file.quiet)
                .and_then(|held| b.wrong_kind(held));
            if says("texture") {
                self.files.open[at].built[index].texture = None;
                self.want_picture(at, index);
            }
            let file = &self.files.open[at];
            let b = &file.built[index];
            if enabled && let Some(on) = file.flag(&b.node, "enabled") {
                let id = b.id;
                self.set_enabled(id, on);
                self.focus_late(at, index);
            }
            if let Some(on) = draggable {
                let id = self.files.open[at].built[index].id;
                self.set_draggable(id, on);
            }
            if value {
                self.dress_value(at, index);
            }
            if selected {
                self.dress_choice(at, index);
            }
            if look {
                self.dress_look(at, index);
            }
            if place {
                self.dress_place(at, index);
                self.focus_late(at, index);
            }
            if let Some(what) = wrong {
                let file = &mut self.files.open[at];
                if !file.told.contains(&what) {
                    ponko_base::say!(Warn in &file.path, "{}: {what}", file.path);
                    file.told.push(what);
                }
            }
        }
    }

    /// The screen just opened on this node, before it was told that it is
    /// there or can be used: now it has the focus.
    fn focus_late(&mut self, at: usize, index: usize) {
        let file = &self.files.open[at];
        let id = file.built[index].id;
        if file.up <= 1
            && self.focus.is_none()
            && self.top_screen() == Some(file.root)
            && self.node(id).is_some_and(|n| n.initial_focus)
        {
            self.set_focus(id);
        }
    }

    /// The language writes numbers another way: texts with some are made
    /// again.
    pub(super) fn file_numbers_changed(&mut self) {
        for at in 0..self.files.open.len() {
            for index in 0..self.files.open[at].built.len() {
                let node = &self.files.open[at].built[index].node;
                if node.kind != Kind::TextInput && node.text("text").is_some_and(|t| t.contains('{')) {
                    self.dress_text(at, index, None);
                }
            }
        }
    }

    /// Names that were set and that no text of a file has: they may be in
    /// the texts of the string tables.
    pub(super) fn file_values_in(&mut self, strings: &Strings) {
        for file in &mut self.files.open {
            if file.untold.is_empty() {
                continue;
            }
            for name in std::mem::take(&mut file.untold) {
                let used = file.built.iter().any(|b| {
                    let short = name.strip_prefix(b.node.prefix.as_str());
                    let key = b.node.text("text_key");
                    key.is_some_and(|key| short.is_some_and(|name| strings.uses(key, name)))
                });
                if !used {
                    file.unused(name);
                }
            }
        }
    }

    /// What else of files is by its name in the string tables.
    pub(super) fn localize_files(&mut self, strings: &Strings, all: bool) {
        let mut text = String::new();
        for at in 0..self.files.open.len() {
            for index in 0..self.files.open[at].built.len() {
                let b = &self.files.open[at].built[index];
                let id = b.id;
                for (key, what) in [("tooltip_key", 0), ("accessible_name_key", 1)] {
                    if let Some(key) = self.files.open[at].built[index].node.text(key) {
                        strings.format_into(key, &[], &mut text);
                        if what == 0 && self.tooltip(id) != Some(&text) {
                            self.set_tooltip(id, &text);
                        } else if what == 1 {
                            self.set_accessible_name(id, &text);
                        }
                    }
                }
                let node = &self.files.open[at].built[index].node;
                let empty = || self.items(id).is_none_or(<[String]>::is_empty);
                if node.keys.contains_key("item_keys") && (all || empty()) {
                    let items: Vec<String> = node.texts("item_keys").iter().map(|k| strings.format(k, &[])).collect();
                    let chosen = self.selected(id);
                    self.set_items(id, items);
                    if chosen.is_some() {
                        self.set_selected(id, chosen);
                    }
                    if chosen.is_none() {
                        self.dress_choice(at, index);
                    }
                }
            }
        }
    }

    // ---- the frame ----------------------------------------------------------

    /// The start of a frame: closed screens go, and what was never set or has
    /// no place is told.
    pub(super) fn files_frame(&mut self) {
        self.check_styles();
        self.drop_fills();
        let mut at = 0;
        while at < self.files.open.len() {
            let root = self.files.open[at].root;
            if self.node(root).is_none() {
                self.files.open.remove(at);
                continue;
            }
            let up = self.is_screen(root) || self.is_hud(root) || self.parent(root).is_some();
            let file = &mut self.files.open[at];
            if up {
                file.up = file.up.saturating_add(1);
                file.gone = 0;
                if file.up == SET_BY {
                    file.never_set();
                }
                let set = file.up == 2;
                let tables = || file.built.iter().any(|b| b.node.keys.contains_key("text_key"));
                if !file.untold.is_empty() && (file.up >= SET_BY || !tables()) {
                    for name in std::mem::take(&mut file.untold) {
                        file.unused(name);
                    }
                }
                // What it opens on isn't there, "Continue" without a save:
                // the first that is.
                if set
                    && self.focus.is_none()
                    && self.top_screen() == Some(root)
                    && (self.files.open[at].built.iter()).any(|b| self.is_initial_focus(b.id))
                {
                    self.tab_focus(false);
                }
            } else if file.goes {
                file.gone += 1;
                let read = file.gone > KEEP_CLOSED
                    && !self.exiting(root)
                    && !self.events.any_about(|id| self.is_inside(id, root));
                if read {
                    self.remove(root);
                    self.files.open.remove(at);
                    continue;
                }
            }
            at += 1;
        }
    }

    /// Tells the names of colours in files that their theme doesn't have.
    pub(super) fn check_colors(&mut self) {
        for file in &mut self.files.open {
            let theme = &self.styles.themes[usize::from(file.theme)];
            for b in &file.built {
                for (key, value) in &b.node.keys {
                    let known = NODE_KEYS.iter().find(|k| k.name == key);
                    let Some(word) = value
                        .as_str()
                        .filter(|_| known.is_some_and(|k| k.takes == Takes::Color))
                    else {
                        continue;
                    };
                    if bound_name(word).is_some() || theme.color(word).is_some() || file.told.iter().any(|t| t == word)
                    {
                        continue;
                    }
                    let hint = there_are(word, &theme.colors());
                    ponko_base::say!(
                        Warn,
                        "{}: {}: \"{key}\": the theme has no colour \"{word}\"{hint}",
                        file.path,
                        b.node.place
                    );
                    file.told.push(word.to_string());
                }
            }
        }
    }

    /// The themes changed: everything from files is dressed anew.
    pub(super) fn dress_files(&mut self) {
        for at in 0..self.files.open.len() {
            for index in 0..self.files.open[at].built.len() {
                self.dress_look(at, index);
                self.dress_place(at, index);
            }
        }
    }

    // ---- what the engine does ----------------------------------------------

    /// Picture `now` got another size: what is as large as it follows.
    pub(crate) fn picture_resized(&mut self, now: Texture) {
        self.style_picture_resized(now);
        for picture in self.files.pictures.values_mut().filter(|t| t.id == now.id) {
            *picture = now;
        }
        for at in 0..self.files.open.len() {
            for index in 0..self.files.open[at].built.len() {
                let b = &mut self.files.open[at].built[index];
                if b.texture.is_some_and(|t| t.id == now.id) {
                    b.texture = Some(now);
                }
                let file = &self.files.open[at];
                let shown = self.files.picture(file, &file.built[index]);
                if shown.is_some_and(|image| image.texture == now) {
                    self.dress_look(at, index);
                    self.dress_place(at, index);
                }
            }
        }
    }

    /// Reads file `path` again for every screen made from it.
    pub(crate) fn reload_file(&mut self, path: &str) -> Result<(), String> {
        if let Some(done) = self.reload_theme(path) {
            return done;
        }
        self.files.forget_part(path);
        // The screens made from it, and those it is a part of.
        let mut again: Vec<(String, bool)> = Vec::new();
        for file in &self.files.open {
            let known = (file.path.clone(), file.row.is_some());
            if (file.path == path || file.uses.iter().any(|u| u == path)) && !again.contains(&known) {
                again.push(known);
            }
        }
        let mut done = Ok(());
        let part = !again.iter().any(|a| a.0 == path && !a.1);
        for (name, row) in again {
            let read = match row {
                true => self.files.part(&name, &mut Vec::new()),
                false => self.read_file(&name),
            };
            let mut at = 0;
            while at < self.files.open.len() {
                let file = &self.files.open[at];
                // One the game removed is forgotten when the frame starts.
                let there = self.node(file.root).is_some();
                if there && file.path == name && file.row.is_some() == row {
                    self.show_file(at, &read);
                }
                at += 1;
            }
            if name == path
                && let Err(why) = &read
            {
                done = Err(why.clone());
            }
        }
        // As a part it may have stayed what it was.
        if part
            && let Err(why) = self
                .files
                .read(path)
                .map_err(|e| e.to_string())
                .and_then(|t| can_be_read(&t))
        {
            done = Err(why);
        }
        done
    }

    /// Gives a node the file it waited for. `why` says what went wrong, if
    /// something did.
    fn file_loaded(&mut self, wanted: &Wanted, loaded: Loaded, why: Option<Error>) {
        let (texture, font) = match loaded {
            Loaded::Picture(texture) => (Some(texture), None),
            Loaded::Font(font) => (None, Some(font)),
            Loaded::Sound(sound) => {
                self.set_sound(wanted.node, Some(sound));
                (None, None)
            }
            Loaded::Nothing | Loaded::Bus(_) => (None, None),
        };
        let place = self.files.open.iter().enumerate().find_map(|(at, file)| {
            let index = file.built.iter().position(|b| b.id == wanted.node)?;
            Some((at, index))
        });
        if let Some(texture) = texture.filter(|_| why.is_none()) {
            self.files.pictures.insert(wanted.path.clone(), texture);
        }
        let Some((at, index)) = place else { return };
        let file = &mut self.files.open[at];
        let b = &mut file.built[index];
        if texture.is_some() {
            b.texture = texture;
        }
        if font.is_some() {
            b.font = font;
        }
        if let Some(why) = why {
            b.missing = true;
            let what = format!("{}: {why}", b.node.place);
            let path = file.path.clone();
            self.files.add_problem(&path, what);
        }
        self.dress_look(at, index);
        self.dress_place(at, index);
    }

    /// The file that made a node wait, to try again when a file it misses
    /// is there.
    fn file_of(&self, wanted: &Wanted) -> Option<&str> {
        let has = |f: &&Opened| f.built.iter().any(|b| b.id == wanted.node);
        self.files.open.iter().find(has).map(|f| f.path.as_str())
    }
}

/// Loads the pictures, fonts and sounds that the open files of `ui` name. A
/// picture that isn't there is shown as squares, and waited for.
pub(crate) fn load_ui_files(gfx: &mut Graphics, audio: &mut Audio, ui: &mut Ui) {
    gfx.ui_files.lend(ui);
    let mut load = |path: &str, kind: Asset, owner: Option<&str>| {
        let (loaded, why) = match kind {
            Asset::Font => match gfx.try_load_font(path) {
                Ok(font) => {
                    if gfx.font_fallbacks(font).is_empty() {
                        gfx.set_font_fallbacks(font, &[Font::DEFAULT]);
                    }
                    (Loaded::Font(font), None)
                }
                Err(why) => (Loaded::Nothing, Some(why)),
            },
            Asset::Picture => match gfx.try_load_texture(path) {
                Ok(texture) => (Loaded::Picture(texture), None),
                Err(why) => (Loaded::Picture(gfx.squares(crate::material_load::COLOR)), Some(why)),
            },
            Asset::Sound => match audio.try_load_sound(path) {
                Ok(sound) => (Loaded::Sound(sound), None),
                Err(why) => (Loaded::Nothing, Some(why)),
            },
            Asset::Bus => (Loaded::Bus(audio.bus(path)), None),
        };
        if why.is_some()
            && let (Some(file), Some(place)) = (owner, gfx.place_of(path))
        {
            gfx.watcher.watch(file, place, crate::hot_reload::Asset::UiFile);
        }
        (loaded, why)
    };
    let styles = std::mem::take(&mut ui.styles.quiet().wanted);
    for (path, kind) in &styles {
        let owner = ui.theme_naming(path);
        let (loaded, why) = load(path, *kind, owner.as_deref());
        ui.style_file_loaded(path, loaded, why.map(|w| w.to_string()));
    }
    if !styles.is_empty() {
        ui.restyle(None);
    }
    for wanted in std::mem::take(&mut ui.files.wanted) {
        let owner = ui.file_of(&wanted).map(str::to_string);
        let (loaded, why) = load(&wanted.path, wanted.kind, owner.as_deref());
        ui.file_loaded(&wanted, loaded, why);
    }
}

/// Where a node goes.
#[derive(Clone, Copy)]
struct Place {
    id: UiId,
    /// It was made for this place and stays in it: a tab.
    fixed: bool,
    /// The parent was laid out anew.
    moved: bool,
}

struct Making<'a> {
    at: usize,
    old: &'a mut Vec<Built>,
    used: Vec<bool>,
    new: Vec<Built>,
}

impl Making<'_> {
    /// Which old node `child`, the `nth` of its parent, is: the one with its
    /// name, else one like it that stood in the same place.
    fn match_child(&self, child: &FileNode, siblings: &[usize], nth: usize, fixed: bool) -> Option<usize> {
        // Tabs and radio buttons are made with their owner: all of them
        // stay, or none does.
        let kinds = |i: usize| self.old[i].children.iter().map(|&c| self.old[c].node.kind);
        let whole = |i: usize| {
            !matches!(child.kind, Kind::Tabs | Kind::RadioGroup) || kinds(i).eq(child.children.iter().map(|c| c.kind))
        };
        let free = |i: usize| !self.used[i] && self.old[i].node.made_like(child) && whole(i);
        if fixed {
            return siblings.get(nth).copied().filter(|&i| free(i));
        }
        if let Some(name) = child.text("name") {
            // Anywhere in the screen: it may have been moved. The root and
            // tabs stay where they are.
            return (1..self.old.len()).find(|&i| free(i) && self.old[i].node.text("name") == Some(name));
        }
        // Among those with no name, so that a named one put before them
        // doesn't make them others.
        let mut like = siblings
            .iter()
            .copied()
            .filter(|&i| free(i) && self.old[i].node.text("name").is_none());
        // One that says the same goes first.
        let same = like.clone().find(|&i| self.old[i].node.keys == child.keys);
        same.or_else(|| like.next())
    }
}

impl Opened {
    fn value(&self, name: &str) -> Option<&Held> {
        self.values.iter().chain(&self.given).find(|v| v.name == name)
    }

    fn named(&self, name: &str) -> Option<&Built> {
        self.built.iter().find(|b| b.node.text("name") == Some(name))
    }

    /// Whether something in the file says `{name}`.
    fn shows(&self, name: &str) -> bool {
        let mut found = false;
        let rules = self.read.iter().flat_map(|read| &read.rules);
        for node in self.built.iter().map(|b| &b.node).chain(rules.flat_map(|r| r.nodes())) {
            node.values(&mut |n| found |= n == name);
        }
        found
    }

    /// A yes or no of `node`: `None` if its file doesn't say.
    fn flag(&self, node: &FileNode, key: &str) -> Option<bool> {
        match node.keys.get(key)? {
            Value::Bool(on) => Some(*on),
            Value::String(text) => {
                // A value that isn't set is no.
                let value = bound_name(text).and_then(|name| self.value(name));
                Some(value.is_some_and(|v| match &v.var {
                    UiVar::Text(t) => !t.is_empty(),
                    UiVar::Color(_) | UiVar::Image(_) => true,
                    var => var.number().is_some_and(|n| n != 0.0),
                }))
            }
            _ => None,
        }
    }

    /// Tells that code set `name` and nothing shows it.
    fn unused(&mut self, name: String) {
        if self.quiet || self.told.contains(&name) {
            return;
        }
        let mut names = Vec::new();
        for b in &self.built {
            b.node.values(&mut |n| {
                if !names.iter().any(|m| m == n) {
                    names.push(n.to_string());
                }
            });
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        ponko_base::say!(
            Warn,
            "{}: the game sets \"{name}\", which nothing in it shows{}",
            self.path,
            there_are(&name, &names)
        );
        self.told.push(name);
    }

    /// Tells which values the file shows that code never set.
    fn never_set(&mut self) {
        if self.quiet {
            return;
        }
        let mut names: Vec<String> = Vec::new();
        for b in &self.built {
            b.node.values(&mut |n| {
                if self.value(n).is_none() && !names.iter().any(|m| m == n) {
                    names.push(n.to_string());
                }
            });
        }
        if !names.is_empty() {
            let list: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
            ponko_base::say!(
                Warn,
                "{}: it shows {}, which the game hasn't set: they are empty",
                self.path,
                list.join(", ")
            );
        }
    }
}

impl Built {
    /// What is wrong with `held` for the keys of this node that show it.
    fn wrong_kind(&self, held: &Held) -> Option<String> {
        for (key, value) in &self.node.keys {
            if value.as_str().and_then(bound_name) != Some(&held.name) {
                continue;
            }
            let (fits, takes) = match key.as_str() {
                "texture" => (
                    matches!(held.var, UiVar::Image(_) | UiVar::Text(_)),
                    "a picture, or the name of its file",
                ),
                "shown" | "enabled" | "draggable" => {
                    (!matches!(held.var, UiVar::Color(_) | UiVar::Image(_)), "yes or no")
                }
                "value" if matches!(self.node.kind, Kind::ColorPicker | Kind::ColorButton) => {
                    (matches!(held.var, UiVar::Color(_)), "a colour")
                }
                "value" | "selected" => (held.var.number().is_some(), "a number"),
                "text" | "name" => continue,
                // A word for one is looked up in the theme.
                _ => (matches!(held.var, UiVar::Color(_) | UiVar::Text(_)), "a colour"),
            };
            if !fits {
                return Some(format!(
                    "{}: \"{key}\" takes {takes}, and the game set \"{}\" to {}",
                    self.node.place,
                    held.name,
                    held.var.what()
                ));
            }
        }
        None
    }
}

impl FileNode {
    /// Whether a node made from `self` can become one of `other`: what can
    /// only be said when a widget is made is the same.
    fn made_like(&self, other: &FileNode) -> bool {
        let same = |keys: &[&str]| keys.iter().all(|k| self.keys.get(*k) == other.keys.get(*k));
        let one = matches!(self.kind, Kind::Panel | Kind::Row | Kind::Column | Kind::Grid)
            && matches!(other.kind, Kind::Panel | Kind::Row | Kind::Column | Kind::Grid);
        (one || self.kind == other.kind)
            && match self.kind {
                Kind::List => same(&["columns", "row_height", "row"]),
                Kind::Table => same(&["headers", "row_height"]),
                Kind::Chart => same(&["chart"]),
                Kind::Split => self.layout.get("flow") == other.layout.get("flow"),
                Kind::Window => same(&["resizable", "closable", "collapsible"]) && self.layout == other.layout,
                _ => true,
            }
    }

    fn row_height(&self, ui: &Ui) -> f32 {
        self.number("row_height")
            .unwrap_or_else(|| ui.control_height())
            .max(1.0)
    }

    fn texts(&self, key: &str) -> Vec<&str> {
        let list = self.keys.get(key).and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Value::as_str).collect()
    }

    fn window_options(&self) -> UiWindowOptions {
        let mut o = UiWindowOptions::default();
        let number = |key: &str| Some(self.layout.get(key)?.as_f64()? as f32);
        if let Some([x, y]) = self.layout.get("offset").map(pair) {
            o.position = vec2(x, y);
        }
        o.size = vec2(
            number("width").unwrap_or(o.size.x),
            number("height").unwrap_or(o.size.y),
        );
        o.min_size = vec2(
            number("min_width").unwrap_or(o.min_size.x),
            number("min_height").unwrap_or(o.min_size.y),
        );
        o.max_size = vec2(
            number("max_width").unwrap_or(o.max_size.x),
            number("max_height").unwrap_or(o.max_size.y),
        );
        o.resizable = self.flag("resizable").unwrap_or(o.resizable);
        o.closable = self.flag("closable").unwrap_or(o.closable);
        o.collapsible = self.flag("collapsible").unwrap_or(o.collapsible);
        o
    }
}

/// Whether `text` is a UI file, whatever is wrong in it otherwise.
fn can_be_read(text: &str) -> Result<(), String> {
    super::UiFile::parse(text)
        .map_err(|e| e.message().to_string())
        .map(|_| ())
}

/// A file named in UI file `base`: from the assets folder, as in code, or,
/// starting with a dot, from the file's own.
pub(super) fn file_beside(base: &str, name: &str) -> String {
    use crate::assets::{beside, named::leaves_the_game};
    if name.starts_with("./") || name.starts_with("../") {
        beside(base, name)
    } else if leaves_the_game(name) && !leaves_the_game(base) {
        beside("", name)
    } else {
        name.to_string()
    }
}

/// Whether `text` has a place for value `name`.
fn mentions(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let after = &text[at + name.len()..];
        text[..at].ends_with('{') && (after.starts_with('}') || after.starts_with(':'))
    })
}

fn there_are(name: &str, names: &[&str]) -> String {
    match super::file::near(name, names) {
        hint if !hint.is_empty() => hint,
        _ if names.is_empty() => "; there are none".to_string(),
        _ => format!("; there are {}", names.join(", ")),
    }
}

pub(super) fn numbers(value: &Value) -> Vec<f32> {
    let list = value.as_array().into_iter().flatten();
    list.filter_map(Value::as_f64).map(|n| n as f32).collect()
}

/// One number for both, or two.
pub(super) fn pair(value: &Value) -> [f32; 2] {
    match numbers(value)[..] {
        [x, y] => [x, y],
        _ => [value.as_f64().unwrap_or(0.0) as f32; 2],
    }
}

/// Left, top, right, bottom.
pub(super) fn sides(value: &Value) -> [f32; 4] {
    match numbers(value)[..] {
        [left, top, right, bottom] => [left, top, right, bottom],
        _ => {
            let [x, y] = pair(value);
            [x, y, x, y]
        }
    }
}

fn align(word: &str) -> Option<UiAlign> {
    ponko_base::floats::read(&Value::from(word)).ok()
}
