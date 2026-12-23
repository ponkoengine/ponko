//! Layout words with names of ponko's own: where a node is pinned, how it
//! fills its parent, how its children line up. They are what a menu needs
//! beside the presets of [`UiLayout`], they are the words of UI files, and
//! they stay the same when the layout library changes.

use glam::{Vec2, vec2};
use taffy::prelude::{auto, fr, length, percent, span};
use taffy::{AlignContent, AlignItems, AlignSelf, Display, FlexDirection, FlexWrap, Position, Size, Style};

use super::{Ui, UiId, UiLayout};

/// A place in a box: one of its corners, the middle of a side, or its
/// middle. See [`UiLayout::pin`].
/// ```
/// use ponko::ui::{UiLayout, UiPin};
/// let clock = UiLayout::auto().pin(UiPin::TopRight).offset(-16.0, 16.0);
/// # let _ = clock;
/// ```
#[derive(
    ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum UiPin {
    /// The top left corner.
    TopLeft,
    /// The middle of the top side.
    Top,
    /// The top right corner.
    TopRight,
    /// The middle of the left side.
    Left,
    /// The middle.
    #[default]
    Center,
    /// The middle of the right side.
    Right,
    /// The bottom left corner.
    BottomLeft,
    /// The middle of the bottom side.
    Bottom,
    /// The bottom right corner.
    BottomRight,
}

impl UiPin {
    /// How far along each side it is: 0 at the left and top, 1 at the
    /// right and bottom.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::UiPin::TopRight.fraction(), vec2(1.0, 0.0));
    /// ```
    #[must_use]
    pub fn fraction(self) -> Vec2 {
        use UiPin::*;
        vec2(
            match self {
                TopLeft | Left | BottomLeft => 0.0,
                Top | Center | Bottom => 0.5,
                TopRight | Right | BottomRight => 1.0,
            },
            match self {
                TopLeft | Top | TopRight => 0.0,
                Left | Center | Right => 0.5,
                BottomLeft | Bottom | BottomRight => 1.0,
            },
        )
    }
}

/// How children line up across the way they flow: in a column, from left
/// to right; in a row, from top to bottom. See [`UiLayout::align`].
/// ```
/// use ponko::ui::{UiAlign, UiLayout};
/// let centred = UiLayout::fill().align(UiAlign::Center);
/// # let _ = centred;
/// ```
#[derive(
    ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum UiAlign {
    /// At the left, or the top.
    Start,
    /// In the middle.
    Center,
    /// At the right, or the bottom.
    End,
    /// As wide as the column, or as high as the row.
    #[default]
    Stretch,
}

impl UiAlign {
    fn items(self) -> AlignItems {
        match self {
            Self::Start => AlignItems::START,
            Self::Center => AlignItems::CENTER,
            Self::End => AlignItems::END,
            Self::Stretch => AlignItems::STRETCH,
        }
    }
}

/// What happens to the room that is left along the way children flow. See
/// [`UiLayout::spread`].
/// ```
/// use ponko::ui::{UiLayout, UiSpread};
/// // One thing at the left end of a bar, one at the right.
/// let bar = UiLayout::row(40.0).spread(UiSpread::Between);
/// # let _ = bar;
/// ```
#[derive(
    ponko_macros::Describe, Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum UiSpread {
    /// The children are at the start, the room is after them.
    #[default]
    Start,
    /// The children are in the middle.
    Center,
    /// The children are at the end.
    End,
    /// The room is shared between the children; the first and the last
    /// touch the ends.
    Between,
}

/// What a layout says that depends on the parent: worked out when the node
/// gets one, and again when the parent's layout changes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Fit {
    /// Where it is pinned, and how far from there.
    pub pin: Option<UiPin>,
    pub offset: Vec2,
    /// Across and down: as large as the parent lets it.
    pub fill: [bool; 2],
}

impl Fit {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// The layout library's style of a node that says this, in a parent
    /// with the style `parent` (`None` for a root).
    pub fn resolve(&self, mut s: Style, parent: Option<&Style>) -> Style {
        let row = parent.is_some_and(|p| {
            matches!(p.flex_direction, FlexDirection::Row | FlexDirection::RowReverse) && p.display == Display::Flex
        });
        if self.pin.is_some() {
            s.position = Position::Absolute;
            s.inset = taffy::Rect::auto();
            s.flex_shrink = 0.0;
        }
        for (axis, fill) in self.fill.into_iter().enumerate() {
            if !fill {
                continue;
            }
            let size = if axis == 0 {
                &mut s.size.width
            } else {
                &mut s.size.height
            };
            let Some(parent) = parent else {
                *size = percent(1.0);
                continue;
            };
            *size = auto();
            if self.pin.is_some() {
                // From one side of the parent's padding to the other.
                let p = &parent.padding;
                if axis == 0 {
                    (s.inset.left, s.inset.right) = (p.left.into(), p.right.into());
                } else {
                    (s.inset.top, s.inset.bottom) = (p.top.into(), p.bottom.into());
                }
            } else if parent.display == Display::Grid {
                if axis == 0 {
                    s.justify_self = Some(AlignSelf::STRETCH);
                } else {
                    s.align_self = Some(AlignSelf::STRETCH);
                }
            } else if row == (axis == 0) {
                s.flex_basis = length(0.0);
                s.flex_grow = if s.flex_grow > 0.0 { s.flex_grow } else { 1.0 };
                s.flex_shrink = 1.0;
                let least = if axis == 0 {
                    &mut s.min_size.width
                } else {
                    &mut s.min_size.height
                };
                if least.is_auto() {
                    *least = length(0.0);
                }
            } else {
                s.align_self = Some(AlignSelf::STRETCH);
            }
        }
        s
    }
}

impl UiLayout {
    /// Takes the node out of the flow and puts it at one place of its
    /// parent, inside the parent's padding: a clock in the top right
    /// corner, a dialog in the middle. A screen's root is pinned in the
    /// window. It is as large as its content unless a size is given, and
    /// stays in place whatever its size. [`offset`](Self::offset) moves it
    /// from there.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout, UiPin};
    /// let mut ui = Ui::default();
    /// let hud = ui.root().layout(UiLayout::fill().padding(16.0)).id();
    /// let clock = ui.panel(hud).layout(UiLayout::fixed(80.0, 30.0).pin(UiPin::TopRight)).id();
    /// ui.show_hud(hud);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(clock).unwrap().min, vec2(704.0, 16.0));
    /// ```
    pub fn pin(mut self, pin: UiPin) -> Self {
        self.fit.pin = Some(pin);
        self
    }

    /// Moves a pinned node from its place: `x` to the right and `y` down,
    /// whatever it is pinned to. Pins it to the top left corner if it isn't
    /// pinned.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout, UiPin};
    /// let mut ui = Ui::default();
    /// let dialog = ui.root().layout(UiLayout::fixed(200.0, 100.0).pin(UiPin::Center).offset(0.0, -50.0)).id();
    /// ui.push_modal(dialog);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(dialog).unwrap().center(), vec2(400.0, 250.0));
    /// ```
    pub fn offset(mut self, x: f32, y: f32) -> Self {
        self.fit.pin.get_or_insert(UiPin::TopLeft);
        self.fit.offset = vec2(x, y);
        self
    }

    /// As wide as the parent lets it: in a row, the room its neighbours
    /// leave (shared between those that fill), otherwise the whole width.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let row = ui.root().layout(UiLayout::fixed(300.0, 40.0).horizontal()).id();
    /// ui.panel(row).layout(UiLayout::fixed(100.0, 40.0));
    /// let rest = ui.panel(row).layout(UiLayout::auto().fill_width()).id();
    /// ui.push_modal(row);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(rest).unwrap().size().x, 200.0);
    /// ```
    pub fn fill_width(mut self) -> Self {
        self.fit.fill[0] = true;
        self
    }

    /// As high as the parent lets it; see [`fill_width`](Self::fill_width).
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fixed(300.0, 200.0)).id();
    /// ui.panel(root).layout(UiLayout::row(50.0));
    /// let rest = ui.panel(root).layout(UiLayout::auto().fill_height()).id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(rest).unwrap().size().y, 150.0);
    /// ```
    pub fn fill_height(mut self) -> Self {
        self.fit.fill[1] = true;
        self
    }

    /// Never narrower than this, in UI units.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let ok = ui.button(root, "OK").layout(UiLayout::auto().min_width(160.0)).id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(ok).unwrap().size().x, 160.0);
    /// ```
    pub fn min_width(mut self, width: f32) -> Self {
        self.style.min_size.width = length(width);
        self
    }

    /// Never lower than this, in UI units; see [`min_width`](Self::min_width).
    /// ```
    /// let bar = ponko::ui::UiLayout::auto().min_height(24.0);
    /// # let _ = bar;
    /// ```
    pub fn min_height(mut self, height: f32) -> Self {
        self.style.min_size.height = length(height);
        self
    }

    /// Never wider than this, in UI units: a page of text that stays easy
    /// to read in a wide window.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill().max_width(500.0)).id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(root).unwrap().size().x, 500.0);
    /// ```
    pub fn max_width(mut self, width: f32) -> Self {
        self.style.max_size.width = length(width);
        self
    }

    /// Never higher than this, in UI units; see [`max_width`](Self::max_width).
    /// ```
    /// let list = ponko::ui::UiLayout::auto().max_height(400.0);
    /// # let _ = list;
    /// ```
    pub fn max_height(mut self, height: f32) -> Self {
        self.style.max_size.height = length(height);
        self
    }

    /// Keeps this many units of width for each unit of height: 16.0 / 9.0
    /// for a wide picture, 1.0 for a square. The side that has no size
    /// follows the other.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let map = ui.root().layout(UiLayout::auto().width(320.0).aspect(16.0 / 9.0)).id();
    /// ui.push_modal(map);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(map).unwrap().size(), vec2(320.0, 180.0));
    /// ```
    pub fn aspect(mut self, width_to_height: f32) -> Self {
        self.style.aspect_ratio = (width_to_height > 0.0).then_some(width_to_height);
        self
    }

    /// Padding for each side: left, top, right and bottom.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill().paddings(30.0, 10.0, 0.0, 0.0)).id();
    /// let a = ui.label(root, "A").id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(a).unwrap().min, vec2(30.0, 10.0));
    /// ```
    pub fn paddings(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.style.padding = taffy::Rect {
            left: length(left),
            top: length(top),
            right: length(right),
            bottom: length(bottom),
        };
        self
    }

    /// Room around the node, outside it: left, top, right and bottom. For
    /// the same room between all children, use [`gap`](Self::gap) on their
    /// parent.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let quit = ui.button(root, "Quit").layout(UiLayout::auto().margins(0.0, 40.0, 0.0, 0.0)).id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(quit).unwrap().min.y, 40.0);
    /// ```
    pub fn margins(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.style.margin = taffy::Rect {
            left: length(left),
            top: length(top),
            right: length(right),
            bottom: length(bottom),
        };
        self
    }

    /// Room between the children: `x` between columns, `y` between rows.
    /// ```
    /// let shelf = ponko::ui::UiLayout::grid(4, 80.0).gaps(6.0, 14.0);
    /// # let _ = shelf;
    /// ```
    pub fn gaps(mut self, x: f32, y: f32) -> Self {
        self.style.gap = Size {
            width: length(x),
            height: length(y),
        };
        self
    }

    /// How the children line up across the way they flow.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiAlign, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill().align(UiAlign::Center)).id();
    /// let box_ = ui.panel(root).layout(UiLayout::fixed(100.0, 50.0)).id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(box_).unwrap().min, vec2(350.0, 0.0));
    /// ```
    pub fn align(mut self, align: UiAlign) -> Self {
        self.style.align_items = align.items();
        self
    }

    /// How this node lines up in its parent, instead of as the parent's
    /// [`align`](Self::align) says.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiAlign, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let close = ui.button(root, "X").layout(UiLayout::fixed(40.0, 40.0).align_self(UiAlign::End)).id();
    /// ui.push_modal(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(close).unwrap().max.x, 800.0);
    /// ```
    pub fn align_self(mut self, align: UiAlign) -> Self {
        self.style.align_self = Some(align.items());
        self
    }

    /// What happens to the room that is left along the way the children
    /// flow.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout, UiSpread};
    /// let mut ui = Ui::default();
    /// let bar = ui.root().layout(UiLayout::row(40.0).spread(UiSpread::Between)).id();
    /// ui.panel(bar).layout(UiLayout::fixed(100.0, 40.0));
    /// let right = ui.panel(bar).layout(UiLayout::fixed(100.0, 40.0)).id();
    /// ui.push_modal(bar);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(right).unwrap().max.x, 800.0);
    /// ```
    pub fn spread(mut self, spread: UiSpread) -> Self {
        self.style.justify_content = match spread {
            UiSpread::Start => AlignContent::START,
            UiSpread::Center => AlignContent::CENTER,
            UiSpread::End => AlignContent::END,
            UiSpread::Between => AlignContent::SPACE_BETWEEN,
        };
        self
    }

    /// What doesn't fit in the row (or column) goes on in the next one:
    /// tags, a bar of icons in a narrow window.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let bag = ui.root().layout(UiLayout::auto().width(250.0).horizontal().wrapping()).id();
    /// let items = [0; 3].map(|_| ui.panel(bag).layout(UiLayout::fixed(100.0, 20.0)).id());
    /// ui.push_modal(bag);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(items[2]).unwrap().min, vec2(0.0, 20.0));
    /// ```
    pub fn wrapping(mut self) -> Self {
        self.style.flex_wrap = FlexWrap::Wrap;
        self
    }

    /// `columns` columns of the same width; each row is as high as what is
    /// in it, and room that is left stays below them. [`grid`](Self::grid)
    /// gives the rows one height.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let shelf = ui.root().layout(UiLayout::columns(2).width(200.0)).id();
    /// let items = [0; 3].map(|_| ui.panel(shelf).layout(UiLayout::auto().height(20.0)).id());
    /// ui.push_modal(shelf);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(items[1]).unwrap().min, vec2(100.0, 0.0));
    /// assert_eq!(ui.rect(items[2]).unwrap().min, vec2(0.0, 20.0));
    /// ```
    pub fn columns(columns: usize) -> Self {
        let mut layout = Self::grid(columns, 0.0);
        layout.style.grid_auto_rows = vec![auto()];
        layout.style.align_content = AlignContent::START;
        layout
    }

    /// In a grid: takes this many columns and rows instead of one.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let bag = ui.root().layout(UiLayout::grid(4, 50.0).width(200.0)).id();
    /// let bow = ui.panel(bag).layout(UiLayout::auto().spanning(1, 3)).id();
    /// ui.push_modal(bag);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(bow).unwrap().size(), vec2(50.0, 150.0));
    /// ```
    pub fn spanning(mut self, columns: u16, rows: u16) -> Self {
        self.style.grid_column = span(columns.max(1));
        self.style.grid_row = span(rows.max(1));
        self
    }

    /// Columns of their own widths, in shares of the room: `[1.0, 2.0]`
    /// makes the second twice as wide as the first. Its rows share the
    /// height that is left: a page beside a pane as high as itself.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiLayout};
    /// let mut ui = Ui::default();
    /// let form = ui.root().layout(UiLayout::columns_of([1.0, 2.0]).width(300.0)).id();
    /// ui.label(form, "Name");
    /// let field = ui.text_input(form).id();
    /// ui.push_modal(form);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(field).unwrap().size().x, 200.0);
    /// ```
    pub fn columns_of(shares: impl IntoIterator<Item = f32>) -> Self {
        let mut layout = Self::columns(1);
        layout.style.align_content = AlignContent::STRETCH;
        layout.style.grid_template_columns = shares.into_iter().map(|share| fr(share.max(0.0))).collect();
        layout
    }
}

impl Ui {
    /// Puts `layout` on node `id` as its parent lets it: the style goes to
    /// the layout library, what depends on the parent stays with the node.
    pub(super) fn fit_layout(&mut self, id: UiId, layout: UiLayout) {
        let Some(n) = self.node(id) else { return };
        let (node, parent) = (n.layout, n.parent.and_then(|p| self.node(p)).map(|p| p.layout));
        let style = if layout.fit.is_none() {
            layout.style.clone()
        } else {
            let parent = parent.and_then(|p| self.tree.style(p).ok());
            layout.fit.resolve(layout.style.clone(), parent)
        };
        let fit = (!layout.fit.is_none()).then(|| Box::new(layout));
        let moved = n.fit != fit;
        // The same layout again leaves the node's layout standing.
        let same = self.tree.style(node).is_ok_and(|old| *old == style);
        if moved && let Some(n) = self.node_mut(id) {
            n.fit = fit;
        }
        if !same {
            let _ = self.tree.set_style(node, style);
        } else if moved {
            // Pinned somewhere else: it is placed again.
            let _ = self.tree.mark_dirty(node);
        }
    }

    /// Works its layout out again if it depends on the parent, which is new.
    pub(super) fn refit(&mut self, id: UiId) {
        if let Some(layout) = self.node(id).and_then(|n| n.fit.as_deref().cloned()) {
            self.fit_layout(id, layout);
        }
    }

    /// Children whose layout depends on that of `parent`, which changed.
    pub(super) fn refit_children(&mut self, parent: UiId) {
        let count = self.node(parent).map_or(0, |n| n.children.len());
        for i in 0..count {
            let Some(&child) = self.node(parent).and_then(|n| n.children.get(i)) else {
                return;
            };
            self.refit(child);
        }
    }

    /// Where a pinned child of `size` goes in a parent whose room is
    /// `room`, both in UI units.
    pub(super) fn pinned_at(&self, id: UiId, own: &taffy::Layout, room: super::retained::Room) -> Option<Vec2> {
        let fit = self.node(id)?.fit.as_deref()?.fit;
        let at = fit.pin?.fraction();
        let margin = own.margin;
        let size = vec2(
            own.size.width + margin.left + margin.right,
            own.size.height + margin.top + margin.bottom,
        );
        Some(room.min + (room.size - size) * at + vec2(margin.left, margin.top) + fit.offset)
    }
}

/// How round the corners of a box are, each in UI units. A plain number
/// rounds all four.
/// ```
/// use ponko::ui::UiCorners;
/// assert_eq!(UiCorners::from(6.0), UiCorners::all(6.0));
/// let speech = UiCorners { bottom_left: 0.0, ..UiCorners::all(12.0) };
/// assert_eq!(speech.top_left, 12.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UiCorners {
    /// The top left corner's radius.
    pub top_left: f32,
    /// The top right corner's radius.
    pub top_right: f32,
    /// The bottom right corner's radius.
    pub bottom_right: f32,
    /// The bottom left corner's radius.
    pub bottom_left: f32,
}

impl UiCorners {
    /// The same radius at every corner.
    /// ```
    /// assert_eq!(ponko::ui::UiCorners::all(4.0).bottom_right, 4.0);
    /// ```
    pub const fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// Round at the top, square at the bottom: a tab, a card's header.
    /// ```
    /// assert_eq!(ponko::ui::UiCorners::top(4.0).bottom_right, 0.0);
    /// ```
    pub const fn top(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: 0.0,
            bottom_left: 0.0,
        }
    }

    /// Round at the bottom, square at the top.
    /// ```
    /// assert_eq!(ponko::ui::UiCorners::bottom(4.0).top_right, 0.0);
    /// ```
    pub const fn bottom(radius: f32) -> Self {
        Self {
            top_left: 0.0,
            top_right: 0.0,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    pub(crate) fn map(self, f: impl Fn(f32) -> f32) -> Self {
        Self {
            top_left: f(self.top_left),
            top_right: f(self.top_right),
            bottom_right: f(self.bottom_right),
            bottom_left: f(self.bottom_left),
        }
    }

    /// The radii a box of `size` is drawn with, clockwise from the top left:
    /// at most half its shorter side, zero below half a pixel.
    pub(crate) fn fitted(self, size: Vec2) -> [f32; 4] {
        let most = size.min_element() * 0.5;
        [self.top_left, self.top_right, self.bottom_right, self.bottom_left].map(|r| {
            let r = r.min(most);
            if r < 0.5 { 0.0 } else { r }
        })
    }
}

impl From<f32> for UiCorners {
    fn from(radius: f32) -> Self {
        Self::all(radius)
    }
}

/// Clockwise from the top left, as in CSS.
impl From<[f32; 4]> for UiCorners {
    fn from([top_left, top_right, bottom_right, bottom_left]: [f32; 4]) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }
}
