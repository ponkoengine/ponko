//! Floating windows: titled panels the player drags by the title bar,
//! resizes from the edges and corners, collapses to the title bar, closes
//! and brings to the front, for games that keep several panels open at once
//! (an inspector, a list, a finance panel) and let the player arrange them.
//!
//! A window is an ordinary node placed out of its parent's flow
//! ([`UiWidget::Window`]): a title bar ([`UiWidget::WindowBar`]) with the
//! title and its collapse and close buttons, over a content panel the game
//! fills. Windows under one parent are drawn and hit in their stacking
//! order; a press anywhere in one, or the keyboard focus reaching it, brings
//! it to the front, and the others keep their order. Each layout keeps every
//! window inside its parent (the game window, for a [desk](Ui::desk)), so a
//! smaller window or a larger UI scale never strands one off screen.
//!
//! The keyboard and a gamepad reach windows as they reach anything else:
//! Tab and the arrows move the focus, F6 (Shift+F6) or the shoulder buttons
//! go to the next (previous) window. Confirm on a title bar picks the window
//! up, as drag and drop picks an item up: the arrows move it (with Shift, or
//! after the menu input, they resize it), confirm puts it down and cancel
//! puts it back.

use super::build::{UiBuilder, UiLayout};
use super::retained::{Drag, Ui, UiEvent, UiId, UiInput, UiWidget};
use crate::camera::Rect;
use crate::color::Color;
use glam::{Vec2, vec2};
use taffy::prelude::*;

/// The strip round a window's content, in UI units, where a press resizes it.
const EDGE: f32 = 5.0;
/// How far from a corner, in UI units, a press on an edge takes both edges.
const CORNER: f32 = 16.0;
/// How far one arrow press moves or resizes a picked-up window, in UI units.
const STEP: f32 = 16.0;

const LEFT: u8 = 1;
const RIGHT: u8 = 2;
const TOP: u8 = 4;
const BOTTOM: u8 = 8;

/// How a floating window ([`Ui::window`]) starts and what the player may do
/// with it. Start from `UiWindowOptions::default()` and change what you need
/// with the `with_*` methods.
///
/// Sizes and positions are in UI units: window pixels at UI scale 1
/// ([`Ui::set_scale`]), from the top left of the window's parent.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::UiWindowOptions;
/// let options = UiWindowOptions::default()
///     .with_position(vec2(40.0, 60.0))
///     .with_size(vec2(300.0, 220.0))
///     .with_min_size(vec2(200.0, 120.0))
///     .with_closable(false);
/// assert_eq!(options.size, vec2(300.0, 220.0));
/// assert!(options.resizable && !options.closable);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiWindowOptions {
    /// Where its top left starts. Default (32, 32).
    pub position: Vec2,
    /// Its size, title bar included. Default 280 by 200.
    pub size: Vec2,
    /// The smallest size the player can resize it to (never less than the
    /// title bar). Default 120 by 60.
    pub min_size: Vec2,
    /// The largest size the player can resize it to. Default: unbounded.
    pub max_size: Vec2,
    /// The player can resize it from its edges and corners. Default on.
    pub resizable: bool,
    /// It has a close button, and cancel (Escape, a gamepad's East) closes
    /// it while the focus is inside it. Default on.
    pub closable: bool,
    /// It has a button that collapses it to its title bar. Default on.
    pub collapsible: bool,
    /// How close, in UI units, a dragged edge must come to an edge of the
    /// parent or of another window to snap to it; 0 turns snapping off.
    /// Default 8.
    pub snap: f32,
}

impl Default for UiWindowOptions {
    fn default() -> Self {
        Self {
            position: vec2(32.0, 32.0),
            size: vec2(280.0, 200.0),
            min_size: vec2(120.0, 60.0),
            max_size: Vec2::splat(f32::INFINITY),
            resizable: true,
            closable: true,
            collapsible: true,
            snap: 8.0,
        }
    }
}

impl UiWindowOptions {
    /// Where its top left starts.
    #[must_use]
    pub fn with_position(mut self, position: Vec2) -> Self {
        self.position = position;
        self
    }
    /// Its size, title bar included.
    #[must_use]
    pub fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }
    /// The smallest size the player can resize it to.
    #[must_use]
    pub fn with_min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }
    /// The largest size the player can resize it to.
    #[must_use]
    pub fn with_max_size(mut self, size: Vec2) -> Self {
        self.max_size = size;
        self
    }
    /// Whether the player can resize it.
    #[must_use]
    pub fn with_resizable(mut self, on: bool) -> Self {
        self.resizable = on;
        self
    }
    /// Whether it has a close button (and cancel closes it).
    #[must_use]
    pub fn with_closable(mut self, on: bool) -> Self {
        self.closable = on;
        self
    }
    /// Whether it has a collapse button.
    #[must_use]
    pub fn with_collapsible(mut self, on: bool) -> Self {
        self.collapsible = on;
        self
    }
    /// The snapping distance, in UI units; 0 turns snapping off.
    #[must_use]
    pub fn with_snap(mut self, distance: f32) -> Self {
        self.snap = distance;
        self
    }
}

/// Where a floating window is, how big, whether it is open or collapsed and
/// where it stacks: what a game saves to restore the player's arrangement
/// ([`Ui::window_layout`], [`Ui::set_window_layout`]). It serializes with
/// serde (fields missing from an older save take their defaults).
///
/// `position` and `size` are in UI units from the top left of the window's
/// parent, as the player left them: a window the parent is too small for
/// right now is shown moved or shrunk, and goes back when there is room.
/// `order` is its place among the windows of its parent, 0 at the bottom.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::{Ui, UiWindowLayout, UiWindowOptions};
/// let mut ui = Ui::default();
/// let desk = ui.desk();
/// let list = ui.window(desk, "List", UiWindowOptions::default()).id();
/// let saved = ui.window_layout(list).unwrap();
/// let text = serde_json::to_string(&saved).unwrap();
/// let back: UiWindowLayout = serde_json::from_str(&text).unwrap();
/// ui.set_window_layout(list, back.with_position(vec2(100.0, 80.0)));
/// assert_eq!(ui.window_layout(list).unwrap().position, vec2(100.0, 80.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct UiWindowLayout {
    /// Its top left, in UI units from its parent's top left.
    pub position: Vec2,
    /// Its size in UI units, title bar included (as when expanded).
    pub size: Vec2,
    /// It is shown (not closed).
    pub open: bool,
    /// It is collapsed to its title bar.
    pub collapsed: bool,
    /// Its place among its parent's windows: 0 at the bottom.
    pub order: u32,
}

impl Default for UiWindowLayout {
    fn default() -> Self {
        let options = UiWindowOptions::default();
        Self {
            position: options.position,
            size: options.size,
            open: true,
            collapsed: false,
            order: 0,
        }
    }
}

impl UiWindowLayout {
    /// Its top left.
    #[must_use]
    pub fn with_position(mut self, position: Vec2) -> Self {
        self.position = position;
        self
    }
    /// Its size.
    #[must_use]
    pub fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }
    /// Whether it is open.
    #[must_use]
    pub fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    /// Whether it is collapsed.
    #[must_use]
    pub fn with_collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
    /// Its place among its parent's windows.
    #[must_use]
    pub fn with_order(mut self, order: u32) -> Self {
        self.order = order;
        self
    }
}

/// What a press on a window grabbed: its edges (none: the title bar, to
/// move it), where the pointer was and the window's rectangle then.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grab {
    edges: u8,
    from: Vec2,
    rect: Rect,
}

/// A window picked up with the keyboard or a gamepad.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moving {
    window: UiId,
    /// Where it was when picked up: cancel puts it back.
    from: Rect,
    /// The arrows resize it instead of moving it.
    resize: bool,
}

/// One floating window.
#[derive(Debug)]
pub(super) struct WindowData {
    id: UiId,
    bar: UiId,
    title: UiId,
    collapse: Option<UiId>,
    close: Option<UiId>,
    content: UiId,
    options: UiWindowOptions,
    /// Where the player (or the game) put it, UI units in its parent.
    rect: Rect,
    /// Where it is shown: `rect` kept inside its parent.
    shown: Rect,
    /// Its parent's size at the last layout, UI units; zero before one.
    area: Vec2,
    open: bool,
    collapsed: bool,
    /// Its stacking key among its parent's windows: higher is in front.
    key: f64,
    /// The node inside it last focused: the focus goes back there.
    last_focus: Option<UiId>,
}

impl WindowData {
    /// Where it is, at the size it has when expanded: what moving it starts
    /// from.
    fn place(&self) -> Rect {
        if self.collapsed {
            Rect {
                min: self.shown.min,
                max: self.shown.min + self.rect.size(),
            }
        } else {
            self.shown
        }
    }
}

/// The built-in text windows show or announce, in the current language.
#[derive(Debug)]
struct WindowText {
    close: String,
    collapse: String,
    expand: String,
}

impl Default for WindowText {
    fn default() -> Self {
        Self {
            close: "Close".into(),
            collapse: "Collapse".into(),
            expand: "Expand".into(),
        }
    }
}

/// The floating windows of a UI and the desks they may live on.
#[derive(Debug, Default)]
pub(crate) struct Windows {
    list: Vec<WindowData>,
    /// Desk roots ([`Ui::desk`]).
    desks: Vec<UiId>,
    moving: Option<Moving>,
    /// This frame's Shift: the arrows resize a picked-up window.
    shift: bool,
    text: WindowText,
    /// Reused when windows are reordered.
    scratch: Vec<UiId>,
    keys: Vec<(f64, UiId)>,
}

/// `rect` kept inside `area` (UI units): shrunk to fit, but never below
/// `min`, then moved in. A collapsed window (its height `bar`) is kept in by
/// its title bar. Nothing is kept in an area not laid out yet.
fn keep_inside(rect: Rect, area: Vec2, min: Vec2, collapsed: Option<f32>) -> Rect {
    if area.cmple(Vec2::ZERO).any() {
        return rect;
    }
    let size = rect.size().min(area).max(min);
    let height = collapsed.unwrap_or(size.y);
    let pos = rect.min.min(area - vec2(size.x, height)).max(Vec2::ZERO);
    Rect {
        min: pos,
        max: pos + size,
    }
}

/// Keeps the edges being dragged inside an area of size `area`: an edge pulled
/// past the wall stops there instead of pushing the window the other way.
fn stop_at_walls(mut rect: Rect, area: Vec2, edges: u8) -> Rect {
    for (axis, [low, high]) in [[LEFT, RIGHT], [TOP, BOTTOM]].into_iter().enumerate() {
        if area[axis] <= 0.0 {
            continue;
        }
        if edges & low != 0 {
            rect.min[axis] = rect.min[axis].max(0.0);
        }
        if edges & high != 0 {
            rect.max[axis] = rect.max[axis].min(area[axis]);
        }
    }
    rect
}

/// The style a window node gets for `shown` (open or not).
fn window_style(style: &mut Style, shown: Rect, open: bool) {
    style.position = Position::Absolute;
    style.inset = taffy::Rect {
        left: length(shown.min.x),
        top: length(shown.min.y),
        right: auto(),
        bottom: auto(),
    };
    style.size = Size {
        width: length(shown.size().x),
        height: length(shown.size().y),
    };
    style.display = if open { Display::Flex } else { Display::None };
}

/// `out` is `key`'s text in `strings` when it has one, else `english`.
pub(super) fn builtin_text(strings: &crate::locale::Strings, key: &str, english: &str, out: &mut String) {
    out.clear();
    match crate::locale::engine_words::find(Some(strings), key) {
        Some(word) => out.push_str(&word),
        None => out.push_str(english),
    }
}

impl Ui {
    // ---- building -----------------------------------------------------------

    /// Adds a desk and shows it: a see-through screen that fills the window,
    /// for [floating windows](Self::window) that stay up while the game is
    /// played. Push it before the game's other screens, so menus open above
    /// it.
    ///
    /// A desk lets the game keep what windows don't take. Its own area lets
    /// the pointer through to the game ([`wants_pointer`](Self::wants_pointer)
    /// is true only over a window). While nothing on it has the focus, the
    /// keyboard is the game's ([`wants_keyboard`](Self::wants_keyboard) is
    /// false), the arrows don't move the focus, and cancel (Escape) is left
    /// to the game instead of closing the desk. Tab, a click in a window or
    /// F6 gives a window the focus; clicking outside the windows takes it
    /// back, on a button there too: a tool bar on the desk leaves the game
    /// its keys.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let inspector = ui.window(desk, "Inspector", UiWindowOptions::default()).id();
    /// ui.frame(vec2(800.0, 600.0), &UiInput { pointer: vec2(700.0, 500.0), ..Default::default() });
    /// assert!(!ui.wants_pointer() && !ui.wants_keyboard(), "the game has both");
    /// ui.frame(vec2(800.0, 600.0), &UiInput { pointer: vec2(100.0, 100.0), ..Default::default() });
    /// assert!(ui.wants_pointer(), "over the window");
    /// ui.frame(vec2(800.0, 600.0), &UiInput { cancel: true, ..Default::default() });
    /// assert!(ui.is_screen(desk), "Escape is the game's");
    /// # let _ = inspector;
    /// ```
    pub fn desk(&mut self) -> UiId {
        let desk = self
            .root()
            .layout(UiLayout::fill())
            .pointer_events(false)
            .background(Color::TRANSPARENT)
            .id();
        self.windows.desks.push(desk);
        self.push_modeless(desk);
        desk
    }

    /// Adds a floating window under `parent` (usually a [desk](Self::desk)),
    /// titled `title`, in front of the other windows there. Fill it under
    /// [`window_content`](Self::window_content). It is placed out of its
    /// parent's flow by `options` (in UI units from the parent's top left),
    /// not by a [`UiLayout`]; [`set_window_layout`](Self::set_window_layout)
    /// moves it from code.
    ///
    /// The player drags it by its title bar, resizes it from its edges and
    /// corners (between its minimum and maximum size), collapses it to the
    /// title bar and closes it, as `options` allow. A press in it, or the
    /// focus reaching it, brings it to the front. Moving, resizing and
    /// collapsing queue [`UiEvent::Changed`] for the window when the player
    /// lets go; closing queues [`UiEvent::Closed`] and only hides it
    /// ([`set_window_open`](Self::set_window_open) shows it again).
    ///
    /// Its title is a label ([`window_title`](Self::window_title)): give it
    /// a string table key with [`set_text_key`](Self::set_text_key) to
    /// translate it. A right-to-left title puts the buttons on the left.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let options = UiWindowOptions::default().with_position(vec2(20.0, 20.0)).with_size(vec2(200.0, 150.0));
    /// let window = ui.window(desk, "Finances", options).id();
    /// let body = ui.window_content(window).unwrap();
    /// ui.label(body, "Balance: 1200");
    /// let view = vec2(640.0, 480.0);
    /// ui.frame(view, &UiInput::default());
    /// // Drag the title bar 100 to the right.
    /// let bar = ui.rect(ui.window_bar(window).unwrap()).unwrap().center();
    /// ui.frame(view, &UiInput { pointer: bar, pressed: true, held: true, ..Default::default() });
    /// ui.frame(view, &UiInput { pointer: bar + vec2(100.0, 0.0), held: true, ..Default::default() });
    /// ui.frame(view, &UiInput { pointer: bar + vec2(100.0, 0.0), released: true, ..Default::default() });
    /// assert_eq!(ui.window_layout(window).unwrap().position, vec2(120.0, 20.0));
    /// assert!(ui.events().any(|e| e == UiEvent::Changed(window)));
    /// ```
    pub fn window(&mut self, parent: UiId, title: impl AsRef<str>, options: UiWindowOptions) -> UiBuilder<'_> {
        let heading = title.as_ref();
        let theme = self.theme;
        let bar_height = theme.text_size + theme.spacing;
        let rect = Rect {
            min: options.position,
            max: options.position + options.size.max(Vec2::ZERO),
        };
        let mut style = Style {
            flex_direction: FlexDirection::Column,
            padding: taffy::Rect::length(EDGE),
            flex_shrink: 0.0,
            ..Default::default()
        };
        window_style(&mut style, rect, true);
        let window = self.add_child(parent, UiWidget::Window, UiLayout::unstable_custom(style));
        let bar = self.add_child(
            window,
            UiWidget::WindowBar,
            UiLayout::unstable_custom(Style {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::CENTER,
                flex_shrink: 0.0,
                size: Size {
                    width: auto(),
                    height: length(bar_height),
                },
                padding: taffy::Rect {
                    left: length(theme.spacing * 0.5),
                    right: length(2.0),
                    top: length(0.0),
                    bottom: length(0.0),
                },
                gap: Size {
                    width: length(2.0),
                    height: length(0.0),
                },
                ..Default::default()
            }),
        );
        self.set_clip_children(bar, true);
        let title = self.add_child(
            bar,
            UiWidget::Label,
            UiLayout::unstable_custom(Style {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                flex_basis: length(0.0),
                min_size: Size {
                    width: length(0.0),
                    height: auto(),
                },
                ..Default::default()
            }),
        );
        self.set_text(title, heading);
        self.set_label_vertical_center(title, true);
        let button = (bar_height - 6.0).max(8.0);
        let icon = |ui: &mut Self, glyph: &str| {
            let id = ui.add_child(bar, UiWidget::Button, UiLayout::fixed(button, button));
            ui.set_text(id, glyph);
            if let Some(p) = ui.paint_mut(id) {
                p.background = Color::TRANSPARENT;
                p.border_width = 0.0;
            }
            id
        };
        let collapse = options.collapsible.then(|| icon(self, "-"));
        let close = options.closable.then(|| icon(self, "\u{d7}"));
        let content = self.add_bare(
            window,
            UiLayout::unstable_custom(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_shrink: 1.0,
                flex_basis: length(0.0),
                min_size: Size::length(0.0),
                padding: taffy::Rect::length(theme.spacing),
                gap: Size::length(theme.spacing * 0.5),
                ..Default::default()
            }),
        );
        self.set_clip_children(content, true);
        let key = self.top_window_key(Some(parent)) + 1.0;
        self.windows.list.push(WindowData {
            id: window,
            bar,
            title,
            collapse,
            close,
            content,
            options,
            rect,
            shown: rect,
            area: Vec2::ZERO,
            open: true,
            collapsed: false,
            key,
            last_focus: None,
        });
        // The built-in names follow the language from the next frame.
        self.locale.dirty = true;
        UiBuilder { ui: self, id: window }
    }

    // ---- reading and changing ------------------------------------------------

    fn window_data(&self, window: UiId) -> Option<&WindowData> {
        self.windows.list.iter().find(|w| w.id == window)
    }

    fn window_data_mut(&mut self, window: UiId) -> Option<&mut WindowData> {
        self.windows.list.iter_mut().find(|w| w.id == window)
    }

    /// The panel inside a window that holds its contents: add the window's
    /// widgets under it. `None` for a node that isn't a window.
    pub fn window_content(&self, window: UiId) -> Option<UiId> {
        self.window_data(window).map(|w| w.content)
    }

    /// A window's title bar, the node that takes the focus to move it.
    pub fn window_bar(&self, window: UiId) -> Option<UiId> {
        self.window_data(window).map(|w| w.bar)
    }

    /// The label in a window's title bar that shows its title.
    /// ```
    /// use ponko::ui::{Ui, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let window = ui.window(desk, "Map", UiWindowOptions::default()).id();
    /// assert_eq!(ui.text(ui.window_title(window).unwrap()), Some("Map"));
    /// ```
    pub fn window_title(&self, window: UiId) -> Option<UiId> {
        self.window_data(window).map(|w| w.title)
    }

    /// Where a window is, its size, whether it is open or collapsed and its
    /// place among its parent's windows: what to save to restore the layout.
    /// `None` for a node that isn't a window. [`rect`](Self::rect) gives
    /// where it is shown now, in window pixels.
    pub fn window_layout(&self, window: UiId) -> Option<UiWindowLayout> {
        let w = self.window_data(window)?;
        Some(UiWindowLayout {
            position: w.rect.min,
            size: w.rect.size(),
            open: w.open,
            collapsed: w.collapsed,
            order: self.window_rank(w),
        })
    }

    /// Restores a window's layout ([`window_layout`](Self::window_layout)):
    /// its place and size (kept between its minimum and maximum size), open
    /// state, collapse and stacking. Restoring every window of a parent
    /// restores their order, whatever order they are restored in. Queues no
    /// event.
    pub fn set_window_layout(&mut self, window: UiId, layout: UiWindowLayout) {
        let parent = self.parent(window);
        let Some(w) = self.window_data_mut(window) else { return };
        let size = layout
            .size
            .max(w.options.min_size)
            .min(w.options.max_size.max(w.options.min_size));
        let position = if layout.position.is_finite() {
            layout.position
        } else {
            Vec2::ZERO
        };
        w.rect = Rect {
            min: position,
            max: position + size,
        };
        w.open = layout.open;
        w.collapsed = layout.collapsed && w.options.collapsible;
        w.key = f64::from(layout.order);
        self.sort_windows(parent);
        if !layout.open {
            self.window_hidden(window);
        }
        self.sync_windows();
    }

    /// Opens (shows) or closes (hides) a window from code; opening brings it
    /// to the front. Queues no event: [`UiEvent::Closed`] is for the player
    /// closing it.
    /// ```
    /// use ponko::ui::{Ui, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let window = ui.window(desk, "Map", UiWindowOptions::default()).id();
    /// ui.set_window_open(window, false);
    /// assert!(!ui.is_window_open(window) && !ui.is_shown(window));
    /// ```
    pub fn set_window_open(&mut self, window: UiId, open: bool) {
        if self.window_data(window).is_none_or(|w| w.open == open) {
            return;
        }
        let Some(w) = self.window_data_mut(window) else { return };
        w.open = open;
        if open {
            self.raise_window(window);
        } else {
            self.window_hidden(window);
        }
        self.sync_windows();
    }

    /// Whether a window is open (not closed). `false` for other nodes.
    pub fn is_window_open(&self, window: UiId) -> bool {
        self.window_data(window).is_some_and(|w| w.open)
    }

    /// Collapses a window to its title bar, or expands it. Does nothing for
    /// a window that isn't [collapsible](UiWindowOptions::collapsible).
    pub fn set_window_collapsed(&mut self, window: UiId, collapsed: bool) {
        let Some(w) = self.window_data_mut(window) else { return };
        if w.options.collapsible {
            w.collapsed = collapsed;
        }
        if collapsed {
            self.window_hidden_content(window);
        }
        self.sync_windows();
    }

    /// Whether a window is collapsed to its title bar.
    pub fn is_window_collapsed(&self, window: UiId) -> bool {
        self.window_data(window).is_some_and(|w| w.collapsed)
    }

    /// Brings a window in front of its parent's other windows; they keep
    /// their order behind it.
    /// ```
    /// use ponko::ui::{Ui, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let a = ui.window(desk, "A", UiWindowOptions::default()).id();
    /// let b = ui.window(desk, "B", UiWindowOptions::default()).id();
    /// assert_eq!(ui.window_layout(b).unwrap().order, 1, "the newest is in front");
    /// ui.raise_window(a);
    /// assert_eq!(ui.window_layout(a).unwrap().order, 1);
    /// assert_eq!(ui.window_layout(b).unwrap().order, 0);
    /// ```
    pub fn raise_window(&mut self, window: UiId) {
        let parent = self.parent(window);
        let top = self.top_window_key(parent);
        let Some(w) = self.window_data(window) else { return };
        // Several may have been given the same order.
        let key = w.key;
        let behind = self
            .windows
            .list
            .iter()
            .any(|o| o.id != window && o.key >= key && self.parent(o.id) == parent);
        if behind && let Some(w) = self.window_data_mut(window) {
            w.key = top + 1.0;
            self.sort_windows(parent);
        }
    }

    /// Moves the focus to the next floating window, as F6 and a gamepad's
    /// right shoulder button do when the engine runs the UI: the window at
    /// the back comes to the front with the focus (on what had it in that
    /// window, else its title bar). From outside every window, the front
    /// window takes the focus. Call it from a key of your own, or when
    /// driving a [`Ui`] yourself.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let map = ui.window(desk, "Map", UiWindowOptions::default()).id();
    /// ui.frame(vec2(800.0, 600.0), &UiInput::default());
    /// ui.focus_next_window();
    /// assert_eq!(ui.focus(), ui.window_bar(map));
    /// ```
    pub fn focus_next_window(&mut self) {
        self.cycle_windows(false);
        self.widgets.focus_by_keys = true;
    }

    /// Moves the focus to the previous floating window, as Shift+F6 and a
    /// gamepad's left shoulder button do: the front window goes to the back
    /// and the one now in front takes the focus.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let map = ui.window(desk, "Map", UiWindowOptions::default()).id();
    /// let log = ui.window(desk, "Log", UiWindowOptions::default()).id();
    /// ui.frame(vec2(800.0, 600.0), &UiInput::default());
    /// ui.focus_next_window(); // the front window, "Log"
    /// ui.focus_previous_window();
    /// assert_eq!(ui.focus(), ui.window_bar(map));
    /// # let _ = log;
    /// ```
    pub fn focus_previous_window(&mut self) {
        self.cycle_windows(true);
        self.widgets.focus_by_keys = true;
    }

    /// The front window's key among the windows under `parent`.
    fn top_window_key(&self, parent: Option<UiId>) -> f64 {
        self.windows
            .list
            .iter()
            .filter(|w| self.parent(w.id) == parent)
            .map(|w| w.key)
            .fold(f64::NEG_INFINITY, f64::max)
            .max(0.0)
    }

    /// Window `w`'s place among its parent's windows, 0 at the bottom.
    fn window_rank(&self, w: &WindowData) -> u32 {
        let parent = self.parent(w.id);
        let Some(p) = parent.and_then(|p| self.node(p)) else {
            return 0;
        };
        p.children
            .iter()
            .filter(|&&c| self.window_data(c).is_some())
            .position(|&c| c == w.id)
            .unwrap_or(0) as u32
    }

    /// Puts the windows among `parent`'s children in the order of their
    /// keys, in the places windows held; other children stay where they
    /// are. Drawing, hits and Tab follow the children's order; Taffy places
    /// windows out of the flow, so its order needn't change.
    fn sort_windows(&mut self, parent: Option<UiId>) {
        let Some(parent) = parent else { return };
        let mut keys = std::mem::take(&mut self.windows.keys);
        keys.clear();
        let Some(p) = self.node(parent) else {
            self.windows.keys = keys;
            return;
        };
        for &child in &p.children {
            if let Some(w) = self.window_data(child) {
                keys.push((w.key, child));
            }
        }
        // Stable: equal keys keep their order.
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut next = keys.iter();
        let windows = &self.windows.list;
        if let Some(p) = self.nodes.get_mut(parent.slot()) {
            for child in &mut p.children {
                if windows.iter().any(|w| w.id == *child)
                    && let Some(&(_, id)) = next.next()
                {
                    *child = id;
                }
            }
        }
        self.windows.keys = keys;
    }

    /// The window `id` is in (or is), innermost first.
    fn window_of(&self, id: UiId) -> Option<&WindowData> {
        let mut at = Some(id);
        while let Some(a) = at {
            if let Some(w) = self.window_data(a) {
                return Some(w);
            }
            at = self.parent(a);
        }
        None
    }

    /// Whether `id` is `ancestor` or under it.
    pub(super) fn is_inside(&self, id: UiId, ancestor: UiId) -> bool {
        let mut at = Some(id);
        while let Some(a) = at {
            if a == ancestor {
                return true;
            }
            at = self.parent(a);
        }
        false
    }

    /// A window was hidden: the focus inside it and a pick-up of it end.
    fn window_hidden(&mut self, window: UiId) {
        if self.windows.moving.is_some_and(|m| m.window == window) {
            self.windows.moving = None;
        }
        if self.focus.is_some_and(|f| self.is_inside(f, window)) {
            self.focus = None;
        }
        if self.pressed.is_some_and(|p| self.is_inside(p, window)) {
            self.pressed = None;
            self.drag = None;
        }
    }

    /// A window's content was hidden (collapsed): the focus in it moves to
    /// the title bar.
    fn window_hidden_content(&mut self, window: UiId) {
        let Some((content, bar)) = self.window_data(window).map(|w| (w.content, w.bar)) else {
            return;
        };
        if self.focus.is_some_and(|f| self.is_inside(f, content)) {
            self.focus = Some(bar);
        }
    }

    // ---- desks ----------------------------------------------------------------

    /// The top screen is a desk.
    pub(super) fn desk_on_top(&self) -> bool {
        self.top_screen().is_some_and(|root| self.windows.desks.contains(&root))
    }

    /// Something is there for the mouse: a screen (not a HUD, and a desk
    /// only while a window on it is open) or the inspector's panels.
    pub(crate) fn has_menu(&self) -> bool {
        self.overlay_open
            || self.screens.iter().any(|s| {
                !self.windows.desks.contains(&s.root)
                    || self.windows.list.iter().any(|w| w.open && self.is_inside(w.id, s.root))
            })
    }

    /// The top screen is a desk and nothing on it has the focus: the
    /// keyboard is the game's.
    pub(super) fn desk_idle(&self) -> bool {
        self.focus.is_none() && self.windows.moving.is_none() && self.desk_on_top()
    }

    /// `id` is a button or checkbox on the desk on top, outside its windows,
    /// such as one of a tool bar.
    pub(super) fn tool_button(&self, id: UiId) -> bool {
        matches!(self.widget(id), Some(UiWidget::Button | UiWidget::Toggle))
            && self.desk_on_top()
            && self.window_of(id).is_none()
    }

    // ---- input ------------------------------------------------------------------

    /// This frame's window keys: the menu input switching a picked-up
    /// window between moving and resizing, and Shift for resizing.
    pub(super) fn window_keys(&mut self, input: &UiInput) {
        self.windows.quiet().shift = input.shift;
        if input.menu
            && let Some(m) = self.windows.moving
            && self
                .window_data(m.window)
                .is_some_and(|w| w.options.resizable && !w.collapsed)
            && let Some(m) = self.windows.moving.as_mut()
        {
            m.resize = !m.resize;
        }
    }

    /// F6 (or a shoulder button): the focus goes to the window at the back,
    /// which comes to the front; Shift+F6 sends the front window to the back
    /// and focuses the one now in front. From outside every window, both go
    /// to the front window.
    fn cycle_windows(&mut self, back: bool) {
        let mut order = std::mem::take(&mut self.windows.quiet().scratch);
        order.clear();
        // Back to front, as drawn.
        order.extend(self.visible.iter().copied().filter(|&id| {
            self.window_data(id)
                .is_some_and(|w| w.open && self.interactive(id) && self.is_shown(id))
        }));
        let current = self.focus.and_then(|f| self.window_of(f)).map(|w| w.id);
        let target = match (current.and_then(|c| order.iter().position(|&w| w == c)), back) {
            (None, _) => order.last().copied(),
            // The back window, unless it is this one (focused while at the
            // back): then the one above it.
            (Some(_), false) => order.iter().copied().find(|&w| Some(w) != current).or(current),
            (Some(i), true) => {
                let below = order[(i + order.len() - 1) % order.len()];
                if let Some(c) = current {
                    self.lower_window(c);
                }
                Some(below)
            }
        };
        self.windows.quiet().scratch = order;
        if let Some(target) = target {
            self.focus_window(target);
        }
    }

    /// Sends a window behind its parent's other windows.
    fn lower_window(&mut self, window: UiId) {
        let parent = self.parent(window);
        let bottom = self
            .windows
            .list
            .iter()
            .filter(|w| self.parent(w.id) == parent)
            .map(|w| w.key)
            .fold(f64::INFINITY, f64::min);
        if let Some(w) = self.window_data_mut(window) {
            w.key = bottom - 1.0;
        }
        self.sort_windows(parent);
    }

    /// Brings a window to the front and focuses what was focused in it
    /// last, else its title bar.
    fn focus_window(&mut self, window: UiId) {
        self.raise_window(window);
        let Some(w) = self.window_data(window) else { return };
        let (last, bar) = (w.last_focus, w.bar);
        let target = last
            .filter(|&f| self.can_focus(f) && self.is_inside(f, window))
            .unwrap_or(bar);
        if self.can_focus(target) {
            self.focus = Some(target);
        }
    }

    /// A press on `id`: brings the windows it is in to the front.
    pub(super) fn raise_windows_at(&mut self, id: UiId) {
        let mut at = Some(id);
        while let Some(a) = at {
            if self.window_data(a).is_some() {
                self.raise_window(a);
            }
            at = self.parent(a);
        }
    }

    /// A press on `id` at `pointer`: what it drags of a window, if anything
    /// (its title bar moves it, its edges and corners resize it).
    pub(super) fn window_press(&self, id: UiId, pointer: Vec2) -> Option<Drag> {
        let w = self.window_of(id)?;
        if !w.open {
            return None;
        }
        let grab = |edges| {
            Some(Drag::Window(
                w.id,
                Grab {
                    edges,
                    from: pointer,
                    rect: w.place(),
                },
            ))
        };
        if id == w.bar || id == w.title {
            return grab(0);
        }
        if !w.options.resizable || w.collapsed || (id != w.id && id != w.content) {
            return None;
        }
        let r = self.rect(w.id)?;
        let scale = self.scale;
        let (edge, corner) = ((EDGE + 1.0) * scale, CORNER * scale);
        let mut edges = 0;
        if id == w.id {
            if pointer.x < r.min.x + edge {
                edges |= LEFT;
            } else if pointer.x > r.max.x - edge {
                edges |= RIGHT;
            }
            if pointer.y < r.min.y + edge {
                edges |= TOP;
            } else if pointer.y > r.max.y - edge {
                edges |= BOTTOM;
            }
            // Near a corner, an edge takes the other edge of the corner too.
            if edges & (LEFT | RIGHT) != 0 && edges & (TOP | BOTTOM) == 0 {
                if pointer.y > r.max.y - corner {
                    edges |= BOTTOM;
                } else if pointer.y < r.min.y + corner {
                    edges |= TOP;
                }
            } else if edges & (TOP | BOTTOM) != 0 && edges & (LEFT | RIGHT) == 0 {
                if pointer.x > r.max.x - corner {
                    edges |= RIGHT;
                } else if pointer.x < r.min.x + corner {
                    edges |= LEFT;
                }
            }
        } else {
            // The grip drawn in the content's lower corner.
            let rtl = self.window_rtl(w);
            let in_corner = pointer.y > r.max.y - corner
                && if rtl {
                    pointer.x < r.min.x + corner
                } else {
                    pointer.x > r.max.x - corner
                };
            if in_corner {
                edges = BOTTOM | if rtl { LEFT } else { RIGHT };
            }
        }
        (edges != 0).then(|| grab(edges)).flatten()
    }

    /// Whether window `w`'s title reads right to left.
    fn window_rtl(&self, w: &WindowData) -> bool {
        self.text(w.title).is_some_and(crate::text::Text::is_rtl)
    }

    /// A window dragged to `pointer` by `grab`.
    pub(super) fn drag_window(&mut self, window: UiId, grab: Grab, pointer: Vec2) {
        let scale = self.scale;
        let bar = self.window_bar_height();
        let Some(w) = self.window_data(window) else { return };
        let (options, area) = (w.options, w.area);
        let collapsed = w.collapsed.then_some(bar);
        let d = (pointer - grab.from) / scale;
        if d == Vec2::ZERO && w.place() == grab.rect {
            // Only clicked: it keeps the place and size it wants, also when
            // its parent has no room for them right now.
            return;
        }
        let mut r = grab.rect;
        if grab.edges == 0 {
            r.min += d;
            r.max += d;
        } else {
            if grab.edges & LEFT != 0 {
                r.min.x += d.x;
            }
            if grab.edges & RIGHT != 0 {
                r.max.x += d.x;
            }
            if grab.edges & TOP != 0 {
                r.min.y += d.y;
            }
            if grab.edges & BOTTOM != 0 {
                r.max.y += d.y;
            }
        }
        if options.snap > 0.0 {
            // A collapsed window's lower edge is its title bar's.
            let size = r.size();
            if let Some(bar) = collapsed {
                r.max.y = r.min.y + bar;
            }
            self.snap_window(window, &mut r, grab.edges, options.snap);
            if collapsed.is_some() {
                r.max = r.min + size;
            }
        }
        let r = self.fit_window(window, stop_at_walls(r, area, grab.edges), grab.edges);
        let r = keep_inside(r, area, self.window_min(window), collapsed);
        if let Some(w) = self.window_data_mut(window) {
            w.rect = r;
        }
        self.sync_windows();
    }

    /// The smallest size of a window: its own minimum, and room for the
    /// title bar.
    fn window_min(&self, window: UiId) -> Vec2 {
        let bar = self.theme.text_size + self.theme.spacing + 2.0 * EDGE;
        self.window_data(window)
            .map_or(Vec2::ZERO, |w| w.options.min_size.max(vec2(bar * 2.0, bar)))
    }

    /// `r` with its size kept between the window's minimum and maximum, the
    /// moved `edges` giving way (the right and bottom ones when moving).
    fn fit_window(&self, window: UiId, mut r: Rect, edges: u8) -> Rect {
        let Some(w) = self.window_data(window) else { return r };
        let min = self.window_min(window);
        let max = w.options.max_size.max(min);
        let size = r.size().clamp(min, max);
        if edges & LEFT != 0 {
            r.min.x = r.max.x - size.x;
        } else {
            r.max.x = r.min.x + size.x;
        }
        if edges & TOP != 0 {
            r.min.y = r.max.y - size.y;
        } else {
            r.max.y = r.min.y + size.y;
        }
        r
    }

    /// Snaps the moving edges of `r` (all four when `edges` is 0) to the
    /// parent's edges and the edges of the other open windows beside it,
    /// when one is within `distance`.
    fn snap_window(&self, window: UiId, r: &mut Rect, edges: u8, distance: f32) {
        let Some(w) = self.window_data(window) else { return };
        let parent = self.parent(window);
        let area = w.area;
        let moving = edges == 0;
        // The smallest move along each axis that lines an edge up.
        let mut best = [distance + 1.0; 2];
        let mut consider = |axis: usize, from: f32, to: f32| {
            let d = to - from;
            if d.abs() <= distance && d.abs() < best[axis].abs() {
                best[axis] = d;
            }
        };
        let (lo, hi) = (r.min, r.max);
        // The parent's edges.
        if area.cmpgt(Vec2::ZERO).all() {
            for axis in 0..2 {
                let (start, end, size) = (lo[axis], hi[axis], area[axis]);
                if moving || edges & [LEFT, TOP][axis] != 0 {
                    consider(axis, start, 0.0);
                }
                if moving || edges & [RIGHT, BOTTOM][axis] != 0 {
                    consider(axis, end, size);
                }
            }
        }
        // The other windows' edges, for windows beside it on the other axis.
        for o in &self.windows.list {
            if o.id == window || !o.open || self.parent(o.id) != parent {
                continue;
            }
            let s = o.shown;
            for axis in 0..2 {
                let other = 1 - axis;
                if hi[other] < s.min[other] - distance || lo[other] > s.max[other] + distance {
                    continue;
                }
                if moving || edges & [LEFT, TOP][axis] != 0 {
                    consider(axis, lo[axis], s.max[axis]);
                    consider(axis, lo[axis], s.min[axis]);
                }
                if moving || edges & [RIGHT, BOTTOM][axis] != 0 {
                    consider(axis, hi[axis], s.min[axis]);
                    consider(axis, hi[axis], s.max[axis]);
                }
            }
        }
        for (axis, shift) in best.into_iter().enumerate() {
            if shift.abs() > distance {
                continue;
            }
            if moving {
                r.min[axis] += shift;
                r.max[axis] += shift;
            } else {
                if edges & [LEFT, TOP][axis] != 0 {
                    r.min[axis] += shift;
                }
                if edges & [RIGHT, BOTTOM][axis] != 0 {
                    r.max[axis] += shift;
                }
            }
        }
    }

    /// The pointer let go of a window it dragged.
    pub(super) fn release_window(&mut self, window: UiId, grab: Grab) {
        if self.window_data(window).is_some_and(|w| w.place() != grab.rect) {
            self.events.push(UiEvent::Changed(window));
        }
    }

    /// Confirm on a title bar: picks its window up, or puts it down.
    pub(super) fn window_bar_confirm(&mut self, bar: UiId) {
        let Some(w) = self.window_of(bar).filter(|w| w.bar == bar) else {
            return;
        };
        let (window, from) = (w.id, w.rect);
        if self.windows.moving.is_some_and(|m| m.window == window) {
            self.windows.moving = None;
        } else {
            self.windows.moving = Some(Moving {
                window,
                from,
                resize: false,
            });
            self.raise_window(window);
        }
    }

    /// The arrows on a focused title bar: move (or resize) its picked-up
    /// window. False when it isn't picked up: the focus moves instead.
    pub(super) fn window_direction(&mut self, bar: UiId, direction: Vec2) -> bool {
        let Some(m) = self.windows.moving else { return false };
        let Some(w) = self.window_data(m.window).filter(|w| w.bar == bar) else {
            return false;
        };
        let (window, area, options) = (w.id, w.area, w.options);
        let resize = (m.resize || self.windows.shift) && options.resizable && !w.collapsed;
        let mut r = w.place();
        let step = direction.signum() * Vec2::select(direction.cmpeq(Vec2::ZERO), Vec2::ZERO, Vec2::ONE) * STEP;
        if resize {
            r.max += step;
            r = self.fit_window(window, stop_at_walls(r, area, RIGHT | BOTTOM), 0);
        } else {
            r.min += step;
            r.max += step;
        }
        let collapsed = w.collapsed.then(|| self.window_bar_height());
        let r = keep_inside(r, area, self.window_min(window), collapsed);
        if let Some(w) = self.window_data_mut(window) {
            w.rect = r;
        }
        self.sync_windows();
        self.events.push(UiEvent::Changed(window));
        true
    }

    /// A title bar's height with the window's edge strip, as laid out.
    fn window_bar_height(&self) -> f32 {
        self.theme.text_size + self.theme.spacing + 2.0 * EDGE
    }

    /// Cancel on a window: puts a picked-up window back, else closes the
    /// closable window holding the focus. True if it did one.
    pub(super) fn cancel_window(&mut self) -> bool {
        if let Some(m) = self.windows.moving.take() {
            if let Some(w) = self.window_data_mut(m.window) {
                w.rect = m.from;
            }
            self.sync_windows();
            return true;
        }
        let Some(window) = self
            .focus
            .and_then(|f| self.window_of(f))
            .filter(|w| w.open && w.options.closable)
            .map(|w| w.id)
        else {
            return false;
        };
        self.close_window_by_player(window);
        true
    }

    /// The player closed a window: it hides, queues `Closed`, and the focus
    /// goes to the front window left.
    fn close_window_by_player(&mut self, window: UiId) {
        let had_focus = self.focus.is_some_and(|f| self.is_inside(f, window));
        if let Some(w) = self.window_data_mut(window) {
            w.open = false;
        }
        self.window_hidden(window);
        self.events.push(UiEvent::Closed(window));
        if had_focus {
            let parent = self.parent(window);
            let next = self
                .windows
                .list
                .iter()
                .filter(|w| w.open && w.id != window && self.parent(w.id) == parent)
                .max_by(|a, b| a.key.total_cmp(&b.key))
                .map(|w| w.id);
            if let Some(next) = next {
                self.focus_window(next);
            }
        }
    }

    // ---- bookkeeping --------------------------------------------------------------

    /// The end of a frame: the title bar buttons the player pressed, the
    /// focus a window keeps, a pick-up the focus left.
    pub(super) fn frame_windows(&mut self) {
        if self.windows.list.is_empty() {
            return;
        }
        let mut pressed = std::mem::take(&mut self.windows.quiet().scratch);
        pressed.clear();
        let windows = &self.windows.list;
        self.events.rewrite(|e| match e {
            UiEvent::Clicked(id) if windows.iter().any(|w| w.close == Some(id) || w.collapse == Some(id)) => {
                pressed.push(id);
                None
            }
            _ => Some(e),
        });
        for &button in &pressed {
            let Some(w) = self
                .windows
                .list
                .iter()
                .find(|w| w.close == Some(button) || w.collapse == Some(button))
            else {
                continue;
            };
            let window = w.id;
            if w.close == Some(button) {
                self.close_window_by_player(window);
            } else {
                let collapsed = !w.collapsed;
                self.set_window_collapsed(window, collapsed);
                self.events.push(UiEvent::Changed(window));
            }
        }
        let acted = !pressed.is_empty();
        self.windows.quiet().scratch = pressed;
        if acted {
            // What the buttons did shows (and is hit) from now on.
            let viewport = self.viewport;
            self.layout(viewport);
        }
        if let Some(focus) = self.focus
            && let Some(window) = self.window_of(focus).map(|w| w.id)
        {
            if self.window_data(window).is_some_and(|w| w.last_focus != Some(focus))
                && let Some(w) = self.window_data_mut(window)
            {
                w.last_focus = Some(focus);
            }
            if self.widgets.focus_by_keys {
                self.raise_window(window);
            }
        }
        if let Some(m) = self.windows.moving
            && self.window_data(m.window).is_none_or(|w| self.focus != Some(w.bar))
        {
            self.windows.moving = None;
        }
    }

    /// Before layout: each window takes its place (kept inside its parent),
    /// shows or hides, collapses, faces its title's direction, and paints
    /// its title bar as the front window's or not.
    pub(super) fn sync_windows(&mut self) {
        let theme = self.theme;
        let bar = self.window_bar_height();
        for i in 0..self.windows.list.len() {
            let w = &self.windows.list[i];
            if self.node(w.id).is_none() {
                continue;
            }
            let min = self.window_min(w.id);
            let collapsed = w.collapsed.then_some(bar);
            let mut shown = keep_inside(w.rect, w.area, min, collapsed);
            if w.collapsed {
                shown.max.y = shown.min.y + bar;
            }
            let (id, open, content, bar_id, title) = (w.id, w.open, w.content, w.bar, w.title);
            let (collapse, close, is_collapsed) = (w.collapse, w.close, w.collapsed);
            let rtl = self.window_rtl(w);
            let parent = self.parent(id);
            let front = !self.windows.list.iter().any(|o| {
                o.id != id
                    && o.open
                    && self.parent(o.id) == parent
                    && (o.key > w.key || (o.key == w.key && self.window_rank(o) > self.window_rank(w)))
            });
            self.windows.quiet().list[i].shown = shown;
            self.restyle_window(id, |s| window_style(s, shown, open));
            let display = if is_collapsed { Display::None } else { Display::Flex };
            self.restyle_window(content, |s| s.display = display);
            let direction = if rtl {
                FlexDirection::RowReverse
            } else {
                FlexDirection::Row
            };
            self.restyle_window(bar_id, |s| {
                s.flex_direction = direction;
                s.direction = taffy::Direction::Ltr;
            });
            // The front window's frame and title bar stand out.
            let (border, fill) = if front {
                (theme.accent, theme.hover)
            } else {
                (theme.hover, theme.control)
            };
            self.repaint(id, |p| {
                p.border = border;
                p.border_width = p.border_width.max(1.0);
            });
            self.repaint(bar_id, |p| p.background = fill);
            // The names assistive technology reads.
            let name = self.text(title).unwrap_or_default();
            if self.node(id).is_some_and(|n| n.access_name != name) {
                let name = name.to_string();
                if let Some(n) = self.node_mut(id) {
                    n.access_name.clone_from(&name);
                }
                if let Some(n) = self.node_mut(bar_id) {
                    n.access_name = name;
                }
            }
            let text = &self.windows.text;
            let names = [
                (close, text.close.as_str(), "\u{d7}"),
                (
                    collapse,
                    if is_collapsed {
                        text.expand.as_str()
                    } else {
                        text.collapse.as_str()
                    },
                    if is_collapsed { "+" } else { "-" },
                ),
            ];
            let mut renames: [Option<(UiId, String, &str)>; 2] = [None, None];
            for (slot, (button, name, glyph)) in renames.iter_mut().zip(names) {
                if let Some(b) = button
                    && let Some(n) = self.node(b)
                    && (n.access_name != name || n.text != glyph)
                {
                    *slot = Some((b, name.to_string(), glyph));
                }
            }
            for (b, name, glyph) in renames.into_iter().flatten() {
                if let Some(n) = self.node_mut(b) {
                    n.access_name = name;
                    n.put_text(glyph);
                }
            }
        }
    }

    /// Changes node `id`'s Taffy style with `f` when that changes it.
    fn restyle_window(&mut self, id: UiId, f: impl FnOnce(&mut Style)) {
        let Some(layout) = self.node(id).map(|n| n.layout) else {
            return;
        };
        let Ok(old) = self.tree.style(layout) else { return };
        let mut style = old.clone();
        f(&mut style);
        if style != *old {
            let _ = self.tree.set_style(layout, style);
        }
    }

    /// After layout: each window's parent size. True if one changed, so the
    /// windows are kept inside again and laid out once more.
    pub(super) fn window_areas_changed(&mut self) -> bool {
        let mut changed = false;
        let view = self.viewport / self.scale;
        for i in 0..self.windows.list.len() {
            let id = self.windows.list[i].id;
            let area = match self.parent(id).and_then(|p| self.node(p)) {
                Some(p) => self.tree.layout(p.layout).map_or(Vec2::ZERO, |l| {
                    vec2(
                        l.size.width - l.border.left - l.border.right,
                        l.size.height - l.border.top - l.border.bottom,
                    )
                }),
                None => view,
            };
            if (self.windows.list[i].area - area).abs().max_element() > 0.01 {
                self.windows.list[i].area = area;
                changed = true;
            }
        }
        changed
    }

    /// A node is being removed: forget it as a window or a desk.
    pub(super) fn window_removed(&mut self, id: UiId) {
        self.windows.list.retain(|w| w.id != id);
        self.windows.desks.retain(|&d| d != id);
        if self.windows.moving.is_some_and(|m| m.window == id) {
            self.windows.moving = None;
        }
    }

    /// The built-in names in `strings`' language.
    pub(super) fn localize_windows(&mut self, strings: &crate::locale::Strings) {
        let t = &mut self.windows.text;
        builtin_text(strings, "ui.window.close", "Close", &mut t.close);
        builtin_text(strings, "ui.window.collapse", "Collapse", &mut t.collapse);
        builtin_text(strings, "ui.window.expand", "Expand", &mut t.expand);
    }

    /// Whether `id` is a window's title bar that is picked up.
    pub(super) fn window_picked_up(&self, bar: UiId) -> bool {
        self.windows
            .moving
            .is_some_and(|m| self.window_data(m.window).is_some_and(|w| w.bar == bar))
    }

    /// Whether the window `id` is resizable and expanded (it draws a grip),
    /// and whether its title reads right to left.
    pub(super) fn window_grip(&self, id: UiId) -> Option<bool> {
        let w = self.window_data(id)?;
        (w.options.resizable && !w.collapsed).then(|| self.window_rtl(w))
    }
}

impl crate::ctx::Ctx {
    /// What a window draws over its box: the resize grip in the lower
    /// corner of its content.
    pub(super) fn draw_window_parts(&mut self, ui: &Ui, id: UiId, z: f32) {
        let Some(n) = ui.node(id) else { return };
        let Some(rtl) = ui.window_grip(id) else { return };
        let scale = ui.scale();
        let ink = n.paint.color.with_alpha(n.paint.color.a * 0.45);
        let r = n.rect;
        let dot = 2.0 * scale;
        let corner = if rtl {
            vec2(r.min.x + EDGE * scale, r.max.y - EDGE * scale)
        } else {
            vec2(r.max.x - EDGE * scale, r.max.y - EDGE * scale)
        };
        // Three dots along the diagonal, then two, then one.
        for row in 0..3 {
            for i in 0..(3 - row) {
                let along = (i + row) as f32 * 4.0 * scale + dot;
                let up = row as f32 * 4.0 * scale + dot;
                let x = if rtl { corner.x + along - dot } else { corner.x - along };
                self.gfx.ui_fill(Rect::new(x, corner.y - up, dot, dot), ink, z + 0.4);
            }
        }
    }
}
