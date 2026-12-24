//! What an editor of menus asks of a [`Ui`]: which node of a file is where on
//! the screen, what a widget looks like in a state it isn't in, and to read a
//! file that changed. A game needs none of it.

use glam::vec2;
use serde_json::Value;

use super::color_picker::hex_of;
use super::file::key_order;
use super::file_text::{Spot, patched};
use super::file_tree::UiVar;
use super::retained::Node;
use super::widgets_draw::PaintState;
use super::{Ui, UiId};
use crate::camera::Rect;
use crate::color::Color;
use crate::error::{Error, ErrorKind};

/// A state that a widget can be shown in ([`Ui::show_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UiPose {
    /// The pointer is over it.
    Hovered,
    /// It is held down.
    Pressed,
    /// It has the focus: a controller or the Tab key came to it.
    Focused,
    /// It can't be used.
    Disabled,
}

/// What a node is drawn with now ([`Ui::shown_as`]): its own values, those of
/// its styles and of the state it is in, put together.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct UiShown {
    /// The colour of its box.
    pub background: Color,
    /// The colour of its text.
    pub color: Color,
    /// The colour of its edge; with the focus, of the ring.
    pub border: Color,
    /// How wide that is.
    pub border_width: f32,
}

/// A node of a UI file and what it became on the screen
/// ([`Ui::file_nodes`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiFileNode {
    /// Where it stands in the file: `[1, 0]` is the first child of the
    /// root's second one, `[]` the root.
    pub at: Vec<usize>,
    /// The node on the screen; its place is [`Ui::rect`].
    pub id: UiId,
}

/// The text of a UI file or a theme file after a change: `now` as JSON, with
/// everything that is as it was in `before` written as it was there.
/// [`UiFile::to_text`](super::UiFile::to_text) does the same for a file that
/// a tool holds as a whole.
/// ```
/// let before = "{ \"colors\": { \"danger\":  \"#c0392b\" } }\n";
/// let mut now: serde_json::Value = serde_json::from_str(before).unwrap();
/// now["radius"] = 6.into();
/// assert_eq!(
///     ponko::ui::patched_text(before, &now)?,
///     "{ \"colors\": { \"danger\":  \"#c0392b\" }, \"radius\": 6 }\n",
/// );
/// # Ok::<(), ponko::error::Error>(())
/// ```
///
/// # Errors
/// [`ErrorKind::Json`] if `before` isn't JSON.
pub fn patched_text(before: &str, now: &Value) -> Result<String, Error> {
    let was: Value = serde_json::from_str(before).map_err(|e| Error::new(ErrorKind::Json, e.to_string()))?;
    let spot = Spot::of(before);
    let order = if now["format"] == super::THEME_FORMAT {
        super::theme_file::key_order
    } else {
        key_order
    };
    let whole = patched(before, &spot, &was, now, &order);
    Ok([&before[..spot.span.start], &whole, &before[spot.span.end..]].concat())
}

/// # For editors of menus
impl Ui {
    /// The files that are on the screen with the values the game gave them,
    /// lists as arrays of their rows, for a tool that wants to show them the
    /// same way.
    pub(crate) fn file_values(&self) -> Vec<Value> {
        const ROWS: usize = 500;
        let json = |var: &UiVar| match var {
            UiVar::Text(text) => Some(Value::from(text.as_ref())),
            UiVar::Whole(n) => Some((*n).into()),
            UiVar::Number(n) => Some((*n).into()),
            UiVar::Flag(on) => Some((*on).into()),
            UiVar::Color(color) => Some(hex_of(*color, color.a < 1.0).into()),
            // It has no name any more.
            UiVar::Texture(_) => None,
        };
        let screens = self.files.open.iter();
        let screens = screens.filter(|open| !open.is_row() && self.is_shown(open.root));
        screens
            .map(|open| {
                let mut values = serde_json::Map::new();
                for (name, var) in open.values() {
                    values.extend(json(var).map(|value| (name.to_string(), value)));
                }
                for list in self.files.fills.iter().filter(|f| f.screen() == open.root) {
                    let rows = (0..list.len().min(ROWS)).map(|i| {
                        let row = list
                            .values(i)
                            .filter_map(|(name, var)| Some((name.to_string(), json(var)?)));
                        Value::Object(row.collect())
                    });
                    values.insert(list.name().to_string(), rows.collect());
                }
                serde_json::json!({ "file": open.path(), "values": values })
            })
            .collect()
    }

    /// The nodes of the file that `screen` was made from, those around others
    /// first. What is inside a part belongs to the part's own file and isn't
    /// among them; the part itself is.
    /// ```no_run
    /// # fn f(ui: &ponko::ui::Ui, menu: ponko::ui::UiId, pointer: glam::Vec2) {
    /// let under = |id| ui.rect(id).is_some_and(|r| r.contains(pointer));
    /// let hit = ui.file_nodes(menu).filter(|n| under(n.id)).last();
    /// # }
    /// ```
    pub fn file_nodes(&self, screen: UiId) -> impl Iterator<Item = UiFileNode> + '_ {
        let file = self.files.open.iter().find(|f| f.root == screen);
        let built = file.into_iter().flat_map(|f| &f.built);
        built.filter_map(|b| {
            let at = b.node.at.clone()?;
            Some(UiFileNode { at, id: b.id })
        })
    }

    /// The room in `id` for what is in it, as [`rect`](Self::rect) gives its
    /// box: without its edge and its padding. Children are pinned to the
    /// sides of this.
    /// ```no_run
    /// # fn f(ui: &ponko::ui::Ui, bag: ponko::ui::UiId) {
    /// let left = ui.inner_rect(bag).map(|room| room.min.x);
    /// # }
    /// ```
    #[must_use]
    pub fn inner_rect(&self, id: UiId) -> Option<Rect> {
        let node = self.node(id)?;
        let own = self.tree.layout(node.layout).ok()?;
        let (pad, edge, scale) = (own.padding, own.border, self.scale);
        let min = node.rect.min + vec2(pad.left + edge.left, pad.top + edge.top) * scale;
        let max = node.rect.max - vec2(pad.right + edge.right, pad.bottom + edge.bottom) * scale;
        Some(Rect { min, max: max.max(min) })
    }

    /// Reads a UI file or a theme file again for everything made from it. A
    /// running game does this by itself when a file is saved; an editor does
    /// it for a change that isn't saved yet.
    ///
    /// # Errors
    /// Says why the file can't be read; what was shown stays then.
    pub fn read_file_again(&mut self, path: &str) -> Result<(), Error> {
        self.reload_file(path).map_err(|why| Error::new(ErrorKind::Json, why))
    }

    /// Shows node `id` as it looks in a state, whatever the pointer does;
    /// `None` shows it as it is. It is only drawn so: nothing is pressed.
    pub fn show_state(&mut self, id: UiId, state: Option<UiPose>) {
        self.posed
            .retain(|(of, _)| *of != id && self.nodes.get(of.slot()).is_some());
        self.posed.extend(state.map(|state| (id, state)));
        // It may stand still, and is drawn from its picture then.
        self.node_mut(id);
    }

    /// What node `id` is drawn with in the state it is in, or is
    /// [shown in](Self::show_state). `None` for a removed node.
    /// ```
    /// use ponko::ui::{Ui, UiPose};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let quit = ui.button(root, "Quit").id();
    /// ui.show_state(quit, Some(UiPose::Hovered));
    /// assert_eq!(ui.shown_as(quit).unwrap().background, ui.paint(quit).unwrap().hover);
    /// ```
    #[must_use]
    pub fn shown_as(&self, id: UiId) -> Option<UiShown> {
        let state = self.paint_state(id);
        let (border_width, border) = self.edge(self.node(id)?);
        Some(UiShown {
            background: self.fill_in(id, state)?,
            color: self.ink_in(id, state)?,
            border,
            border_width,
        })
    }

    /// The styles in which a value of node `id` is looked up, one after the
    /// other, before that of the theme: its own style, what that is based on,
    /// and the one that is named like its widget. A style may be among them
    /// that the theme has no values for.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").style("primary").id();
    /// assert_eq!(ui.style_order(play), ["primary", "button"]);
    /// ```
    #[must_use]
    pub fn style_order(&self, id: UiId) -> Vec<&str> {
        self.node(id).map_or_else(Vec::new, |n| self.styles.order(n.look))
    }

    /// What widget `id` consists of that has a style of its own: the names of
    /// tabs, radio buttons, the rows of a list that are on the screen, the
    /// entries of an open dropdown; in their order.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let choice = ui.dropdown(root, ["Low", "High"]).id();
    /// ui.push(root);
    /// ui.open_dropdown(choice);
    /// assert_eq!(ui.parts(choice).len(), 2);
    /// ```
    #[must_use]
    pub fn parts(&self, id: UiId) -> Vec<UiId> {
        let owned = |child: &UiId| self.extra(*child).is_some_and(|e| e.owner == Some(id));
        if self.popup_owner() == Some(id) {
            let root = self
                .nodes
                .iter()
                .flatten()
                .find(|n| n.widget == super::UiWidget::Menu && owned(&n.id));
            return root.map_or_else(Vec::new, |n| n.children.clone());
        }
        let Some(own) = self.extra(id) else { return Vec::new() };
        let mut parts: Vec<UiId> = own
            .parts
            .iter()
            .copied()
            .filter(|part| self.node(*part).is_some())
            .collect();
        if self.widget(id) == Some(super::UiWidget::List) {
            let at = |part: &UiId| self.extra(*part).map_or(usize::MAX, |e| e.index);
            parts.retain(|part| at(part) != usize::MAX);
            parts.sort_by_key(at);
        }
        parts
    }

    /// Opens the entries of dropdown `id` as a press on it does. Does
    /// nothing for another widget, or one that isn't shown.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let choice = ui.dropdown(root, ["Low", "High"]).id();
    /// ui.push(root);
    /// ui.open_dropdown(choice);
    /// assert_eq!(ui.popup_owner(), Some(choice));
    /// ```
    pub fn open_dropdown(&mut self, id: UiId) {
        let other = self.popup_owner() != Some(id);
        if other && self.is_shown(id) && self.widget(id) == Some(super::UiWidget::Dropdown) {
            self.activate_widget(id);
        }
    }

    /// Has `text` stand for what is in the UI file or theme file `path`, for
    /// everything made from it, until `None` lets the file count again. For
    /// changes that an editor hasn't saved.
    pub(crate) fn give_file(&mut self, path: &str, text: Option<String>) -> Result<(), Error> {
        match text {
            Some(text) => drop(self.files.given.insert(path.to_string(), text)),
            None => drop(self.files.given.remove(path)),
        }
        self.read_file_again(path)
    }

    /// The state a tool shows `id` in.
    pub(super) fn posed_as(&self, id: UiId) -> Option<PaintState> {
        let (_, state) = self.posed.iter().find(|(of, _)| *of == id)?;
        Some(match state {
            UiPose::Hovered => PaintState::Hovered,
            UiPose::Pressed => PaintState::Pressed,
            UiPose::Focused => PaintState::Focused,
            UiPose::Disabled => PaintState::Disabled,
        })
    }

    pub(super) fn looks_focused(&self, id: UiId) -> bool {
        match self.posed_as(id) {
            Some(state) => state == PaintState::Focused,
            None => self.focus == Some(id),
        }
    }

    pub(super) fn looks_enabled(&self, n: &Node) -> bool {
        self.posed_as(n.id)
            .map_or(n.enabled, |state| state != PaintState::Disabled)
    }
}
