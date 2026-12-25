//! Builders, layout presets and a theme for the retained [`Ui`].
//!
//! Everything here is a thin layer over [`Ui::add_child`] and the setters: a
//! builder adds the node first, each method changes it right away, and
//! [`UiBuilder::id`] hands back its [`UiId`]. Nothing new is stored in the
//! tree except the theme, which gives new nodes their [`UiPaint`].

use super::retained::{Ui, UiId, UiPaint, UiWidget};
use super::theme_file::{Base, Which};
use crate::text::{TextAlign, TextOutline, TextShadow};
use crate::ui::UiStyle;
use crate::{
    color::{Color, contrast_of},
    text::Font,
    texture::Texture,
    ui::UiImage,
};
use taffy::prelude::*;

/// A node's layout: the one layout type of the retained [`Ui`], with presets
/// for the common shapes of game UI and chained refinements.
///
/// Lengths are logical window units. Fractions are of the parent's size (of
/// the window for a screen root). Children stack top to bottom, except
/// inside a [`UiLayout::row`], where they go left to right.
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// let root = ui.root().layout(ponko::ui::UiLayout::fill().padding(10.0).gap(4.0)).id();
/// let a = ui.label(root, "A").layout(ponko::ui::UiLayout::row(20.0)).id();
/// let b = ui.label(root, "B").layout(ponko::ui::UiLayout::row(20.0)).id();
/// ui.push_modeless(root);
/// ui.layout(vec2(200.0, 100.0));
/// assert_eq!(ui.rect(a).unwrap().min, vec2(10.0, 10.0));
/// assert_eq!(ui.rect(b).unwrap().min, vec2(10.0, 34.0));
/// assert_eq!(ui.rect(b).unwrap().size(), vec2(180.0, 20.0));
/// ```
///
/// It is backed by Taffy. For a flex or grid setting the presets don't
/// cover, [`UiLayout::unstable_custom`], [`UiLayout::unstable_style`],
/// [`UiLayout::unstable_style_mut`] and [`UiLayout::into_unstable_style`]
/// reach the Taffy style through
/// [`ui::unstable_taffy`](crate::ui::unstable_taffy). They are outside
/// ponko's stability promise, as their names say: their signatures follow
/// Taffy's and change with Taffy upgrades.
#[derive(Debug, Clone, PartialEq)]
pub struct UiLayout {
    pub(super) style: Style,
    /// What depends on the parent.
    pub(super) fit: super::layout::Fit,
}

impl Default for UiLayout {
    fn default() -> Self {
        Self::auto()
    }
}

// Preset containers establish the containing block for anchored children.
fn flow_style() -> Style {
    Style {
        position: Position::Relative,
        ..Default::default()
    }
}

fn column_style() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        ..flow_style()
    }
}

impl UiLayout {
    fn of(style: Style) -> Self {
        Self {
            style,
            fit: Default::default(),
        }
    }
    /// Sized by its content (text, children). Anchored children use this node's box.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::auto().into_unstable_style();
    /// assert_eq!(style.position, ponko::ui::unstable_taffy::Position::Relative);
    /// ```
    pub fn auto() -> Self {
        Self::of(flow_style())
    }
    /// Any Taffy style, for flex and grid settings the presets don't cover.
    ///
    /// **Unstable**, outside ponko's stability promise: the signature follows
    /// Taffy's `Style`, which changes when ponko upgrades Taffy (see
    /// [`crate::ui::unstable_taffy`] and STABILITY.md). Prefer the presets in
    /// code that must keep compiling.
    /// ```
    /// use ponko::prelude::*;
    /// let layout = ponko::ui::UiLayout::unstable_custom(ponko::ui::unstable_taffy::Style { flex_grow: 2.0, ..Default::default() });
    /// assert_eq!(layout.unstable_style().flex_grow, 2.0);
    /// ```
    pub fn unstable_custom(style: Style) -> Self {
        Self::of(style)
    }
    /// A horizontal strip: the parent's full width, `height` tall, never
    /// squeezed. Its children go left to right.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::row(30.0).into_unstable_style();
    /// assert_eq!(style.flex_direction, ponko::ui::unstable_taffy::FlexDirection::Row);
    /// ```
    pub fn row(height: f32) -> Self {
        Self::of(Style {
            flex_direction: FlexDirection::Row,
            size: Size {
                width: percent(1.0),
                height: length(height),
            },
            flex_shrink: 0.0,
            ..flow_style()
        })
    }
    /// A vertical strip: `width` wide, the parent's full height, never
    /// squeezed. Its children go top to bottom.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill().horizontal()).id();
    /// let side = ui.panel(root).layout(ponko::ui::UiLayout::column(120.0)).id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// assert_eq!(ui.rect(side).unwrap().size(), vec2(120.0, 300.0));
    /// ```
    pub fn column(width: f32) -> Self {
        Self::of(Style {
            size: Size {
                width: length(width),
                height: percent(1.0),
            },
            flex_shrink: 0.0,
            ..column_style()
        })
    }
    /// The parent's whole content box. Next to siblings in a column it
    /// shrinks to the space they leave (it can shrink to nothing).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// let header = ui.label(root, "Inventory").layout(ponko::ui::UiLayout::row(40.0)).id();
    /// let list = ui.scroll_area(root).layout(ponko::ui::UiLayout::fill()).id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// assert_eq!(ui.rect(list).unwrap().size(), vec2(400.0, 260.0));
    /// ```
    pub fn fill() -> Self {
        Self::of(Style {
            size: Size {
                width: percent(1.0),
                height: percent(1.0),
            },
            min_size: Size::length(0.0),
            flex_shrink: 1.0,
            ..column_style()
        })
    }
    /// Exactly `width` x `height`, never squeezed.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::fixed(200.0, 40.0).into_unstable_style();
    /// assert_eq!(style.flex_shrink, 0.0);
    /// ```
    pub fn fixed(width: f32, height: f32) -> Self {
        Self::of(Style {
            size: Size {
                width: length(width),
                height: length(height),
            },
            flex_shrink: 0.0,
            ..column_style()
        })
    }
    /// Placed by fractions of the parent, out of the flow of its siblings:
    /// top-left corner at (`x`, `y`), size `width` x `height`. For a screen
    /// root these are fractions of the window, so a HUD keeps its place at
    /// any resolution.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let hud = ui.root().layout(ponko::ui::UiLayout::anchored(0.75, 0.0, 0.25, 0.1)).id();
    /// ui.push_modeless(hud);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(hud).unwrap().min, vec2(600.0, 0.0));
    /// assert_eq!(ui.rect(hud).unwrap().size(), vec2(200.0, 60.0));
    /// ```
    pub fn anchored(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::of(Style {
            position: Position::Absolute,
            inset: taffy::Rect {
                left: percent(x),
                top: percent(y),
                right: auto(),
                bottom: auto(),
            },
            size: Size {
                width: percent(width),
                height: percent(height),
            },
            ..column_style()
        })
    }
    /// `width` x `height`, centered in the parent and out of the flow of its
    /// siblings: a dialog.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let dialog = ui.root().layout(ponko::ui::UiLayout::centered(200.0, 100.0)).id();
    /// ui.push_modal(dialog);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(dialog).unwrap().min, vec2(300.0, 250.0));
    /// ```
    pub fn centered(width: f32, height: f32) -> Self {
        Self::of(Style {
            position: Position::Absolute,
            inset: taffy::Rect {
                left: percent(0.5),
                top: percent(0.5),
                right: auto(),
                bottom: auto(),
            },
            margin: taffy::Rect {
                left: length(-width * 0.5),
                top: length(-height * 0.5),
                right: auto(),
                bottom: auto(),
            },
            size: Size {
                width: length(width),
                height: length(height),
            },
            ..column_style()
        })
    }
    /// A grid of `columns` equal columns as wide as the parent, with rows
    /// `row_height` tall and as many as the children need: an inventory.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fixed(300.0, 300.0)).id();
    /// let grid = ui.panel(root).layout(ponko::ui::UiLayout::grid(3, 50.0)).id();
    /// let cells: Vec<ponko::ui::UiId> = (0..4).map(|_| ui.button(grid, "").id()).collect();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(cells[1]).unwrap().min, vec2(100.0, 0.0));
    /// assert_eq!(ui.rect(cells[3]).unwrap().min, vec2(0.0, 50.0));
    /// ```
    pub fn grid(columns: usize, row_height: f32) -> Self {
        Self::of(Style {
            display: Display::Grid,
            size: Size {
                width: percent(1.0),
                height: auto(),
            },
            grid_template_columns: vec![fr(1.0); columns],
            grid_auto_rows: vec![length(row_height)],
            flex_shrink: 0.0,
            ..flow_style()
        })
    }

    /// Space between children, in both directions.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::fill().gap(8.0).into_unstable_style();
    /// assert_eq!(style.gap, ponko::ui::unstable_taffy::Size::length(8.0));
    /// ```
    pub fn gap(mut self, gap: f32) -> Self {
        self.style.gap = Size::length(gap);
        self
    }
    /// Space inside the edges, on all four sides.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::fill().padding(12.0).into_unstable_style();
    /// assert_eq!(style.padding, ponko::ui::unstable_taffy::Rect::length(12.0));
    /// ```
    pub fn padding(mut self, padding: f32) -> Self {
        self.style.padding = taffy::Rect::length(padding);
        self.fit.bare = padding == 0.0;
        self
    }
    /// Take a `factor` share of the space the siblings leave free, along the
    /// parent's direction.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fixed(300.0, 100.0)).id();
    /// let top = ui.panel(root).layout(ponko::ui::UiLayout::auto().grow(1.0)).id();
    /// ui.panel(root).layout(ponko::ui::UiLayout::row(40.0));
    /// ui.push_modeless(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(top).unwrap().size().y, 60.0);
    /// ```
    pub fn grow(mut self, factor: f32) -> Self {
        self.style.flex_grow = factor;
        self
    }
    /// Children go left to right.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::fill().horizontal().into_unstable_style();
    /// assert_eq!(style.flex_direction, ponko::ui::unstable_taffy::FlexDirection::Row);
    /// ```
    pub fn horizontal(mut self) -> Self {
        self.style.flex_direction = FlexDirection::Row;
        self
    }
    /// Children go top to bottom.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::row(30.0).vertical().into_unstable_style();
    /// assert_eq!(style.flex_direction, ponko::ui::unstable_taffy::FlexDirection::Column);
    /// ```
    pub fn vertical(mut self) -> Self {
        self.style.flex_direction = FlexDirection::Column;
        self
    }
    /// Width in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::row(30.0).width(200.0).into_unstable_style();
    /// assert_eq!(style.size.width, ponko::ui::unstable_taffy::Dimension::length(200.0));
    /// ```
    pub fn width(mut self, width: f32) -> Self {
        self.fit.fill[0] = false;
        self.style.size.width = length(width);
        self
    }
    /// Height in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::column(30.0).height(200.0).into_unstable_style();
    /// assert_eq!(style.size.height, ponko::ui::unstable_taffy::Dimension::length(200.0));
    /// ```
    pub fn height(mut self, height: f32) -> Self {
        self.fit.fill[1] = false;
        self.style.size.height = length(height);
        self
    }
    /// Width as a fraction of the parent's.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::grid(3, 50.0).width_fraction(0.95).into_unstable_style();
    /// assert_eq!(style.size.width, ponko::ui::unstable_taffy::Dimension::percent(0.95));
    /// ```
    pub fn width_fraction(mut self, fraction: f32) -> Self {
        self.fit.fill[0] = false;
        self.style.size.width = percent(fraction);
        self
    }
    /// Height as a fraction of the parent's.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::row(30.0).height_fraction(0.5).into_unstable_style();
    /// assert_eq!(style.size.height, ponko::ui::unstable_taffy::Dimension::percent(0.5));
    /// ```
    pub fn height_fraction(mut self, fraction: f32) -> Self {
        self.fit.fill[1] = false;
        self.style.size.height = percent(fraction);
        self
    }
    /// Puts its top edge `y` pixels below its parent's top, instead of where
    /// the preset put it: a [`centered`](Self::centered) dialog that sits
    /// near the top, an [`anchored`](Self::anchored) panel placed in pixels.
    /// On a node in a row or column it is a margin above it.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let dialog = ui.root().layout(ponko::ui::UiLayout::centered(200.0, 100.0).top(40.0)).id();
    /// ui.push_modal(dialog);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(dialog).unwrap().min, vec2(300.0, 40.0));
    /// ```
    pub fn top(mut self, y: f32) -> Self {
        if self.style.position == Position::Absolute {
            self.style.inset.top = length(y);
            self.style.margin.top = zero();
        } else {
            self.style.margin.top = length(y);
        }
        self
    }
    /// Puts its left edge `x` pixels right of its parent's left; see
    /// [`top`](Self::top).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// let map = ui.panel(root).layout(ponko::ui::UiLayout::anchored(0.0, 0.0, 0.25, 0.25).left(16.0).top(16.0)).id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(800.0, 600.0));
    /// assert_eq!(ui.rect(map).unwrap().min, vec2(16.0, 16.0));
    /// assert_eq!(ui.rect(map).unwrap().size(), vec2(200.0, 150.0));
    /// ```
    pub fn left(mut self, x: f32) -> Self {
        if self.style.position == Position::Absolute {
            self.style.inset.left = length(x);
            self.style.margin.left = zero();
        } else {
            self.style.margin.left = length(x);
        }
        self
    }
    /// The Taffy style, to read a field the presets don't cover.
    ///
    /// **Unstable**, like [`UiLayout::unstable_custom`]: it hands out a Taffy
    /// type, which changes when ponko upgrades Taffy.
    /// ```
    /// use ponko::prelude::*;
    /// let mut layout = ponko::ui::UiLayout::fill();
    /// layout.unstable_style_mut().flex_wrap = ponko::ui::unstable_taffy::FlexWrap::Wrap;
    /// assert_eq!(layout.unstable_style().flex_wrap, ponko::ui::unstable_taffy::FlexWrap::Wrap);
    /// ```
    pub fn unstable_style(&self) -> &Style {
        &self.style
    }
    /// Mutable access to the Taffy style, to adjust a field the presets don't
    /// cover. **Unstable**, like [`UiLayout::unstable_style`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut layout = ponko::ui::UiLayout::auto();
    /// layout.unstable_style_mut().flex_grow = 1.0;
    /// ```
    pub fn unstable_style_mut(&mut self) -> &mut Style {
        &mut self.style
    }
    /// Hidden: the node and its whole subtree take no space, aren't drawn,
    /// don't take the pointer or focus, and are left out of the
    /// accessibility tree. To show it again, set its layout without
    /// `hidden`.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::UiLayout;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let a = ui.label(root, "A").layout(UiLayout::row(20.0).hidden()).id();
    /// let b = ui.label(root, "B").layout(UiLayout::row(20.0)).id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(200.0, 100.0));
    /// assert_eq!(ui.rect(b).unwrap().min, vec2(0.0, 0.0), "A takes no space");
    /// assert!(ui.node_layout(a).unwrap().is_hidden());
    ///
    /// ui.set_layout(a, UiLayout::row(20.0));
    /// ui.layout(vec2(200.0, 100.0));
    /// assert_eq!(ui.rect(b).unwrap().min, vec2(0.0, 20.0));
    /// ```
    pub fn hidden(mut self) -> Self {
        self.style.display = Display::None;
        self
    }
    /// Whether the layout is [`hidden`](Self::hidden).
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.style.display == Display::None
    }
    /// The finished Taffy style. **Unstable**, like
    /// [`UiLayout::unstable_custom`]: it hands out a Taffy type.
    /// ```
    /// use ponko::prelude::*;
    /// let style = ponko::ui::UiLayout::fill().into_unstable_style();
    /// assert_eq!(style.flex_shrink, 1.0);
    /// ```
    pub fn into_unstable_style(self) -> Style {
        self.style
    }
}

/// Colors and text defaults shared by the whole tree. Every new node takes
/// its [`UiPaint`] from the theme for its widget; paint set on a node
/// (through a builder or [`Ui::set_paint`]) overrides it.
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// ui.set_theme(ponko::ui::UiTheme { text: Color::YELLOW, text_size: 14.0, ..Default::default() });
/// let root = ui.root().id();
/// let label = ui.label(root, "Gold").id();
/// assert_eq!(ui.paint(label).unwrap().color, Color::YELLOW);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiTheme {
    /// Background of panels and scroll areas.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().panel;
    /// ```
    pub panel: Color,
    /// Background of buttons, text inputs, toggles and sliders.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().control;
    /// ```
    pub control: Color,
    /// Hovered or focused background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().hover;
    /// ```
    pub hover: Color,
    /// Pointer-held background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().pressed;
    /// ```
    pub pressed: Color,
    /// Disabled background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().disabled;
    /// ```
    pub disabled: Color,
    /// The ring of the focus, a slider's and a bar's filled part, a ticked
    /// box, and the fill of a primary button ([`UiBuilder::primary`]).
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().accent;
    /// ```
    pub accent: Color,
    /// The line around controls that have one ([`border_width`](Self::border_width)).
    /// ```
    /// let theme = ponko::ui::UiTheme::default();
    /// assert_ne!(theme.border, theme.accent);
    /// ```
    pub border: Color,
    /// The color of text.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().text;
    /// ```
    pub text: Color,
    /// Text of titles ([`Ui::title`]).
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().title;
    /// ```
    pub title: Color,
    /// Font handle, from `Graphics::load_font`.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().font;
    /// ```
    pub font: Font,
    /// Text line height in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().text_size;
    /// ```
    pub text_size: f32,
    /// Line height of titles ([`Ui::title`]) in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(ponko::ui::UiTheme::default().title_size > ponko::ui::UiTheme::default().text_size);
    /// ```
    pub title_size: f32,
    /// Border thickness of controls in logical units; panels and text have none.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiTheme::default().border_width;
    /// ```
    pub border_width: f32,
    /// The spacing token, in UI units: the space the widget set leaves
    /// around a pop-up's entries, a tooltip's text and between tabs. Use it
    /// for gaps and padding of your own (`UiLayout::gap(theme.spacing)`) so
    /// one number spaces the whole screen.
    /// ```
    /// assert_eq!(ponko::ui::UiTheme::default().spacing, 10.0);
    /// ```
    pub spacing: f32,
    /// The corner radius token, in UI units: controls, panels, pop-ups and
    /// tooltips are drawn with corners this round. Zero: square corners.
    /// ```
    /// assert_eq!(ponko::ui::UiTheme::default().radius, 6.0);
    /// ```
    pub radius: f32,
    /// The least height of a button, a field, a toggle and the other controls
    /// whose layout sets none, in UI units. `None` (the default): 32, and 44
    /// where the player has a touch screen
    /// ([`Ui::set_touch_screen`](super::Ui::set_touch_screen)), so a finger
    /// hits it.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// let play = ui.button(root, "Play").id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// assert_eq!(ui.rect(play).unwrap().size().y, 32.0);
    /// ```
    pub control_height: Option<f32>,
    /// Seconds the pointer rests on a node before its tooltip shows
    /// ([`Ui::set_tooltip`]). Keyboard and gamepad focus shows it at once.
    /// ```
    /// assert_eq!(ponko::ui::UiTheme::default().tooltip_delay, 0.5);
    /// ```
    pub tooltip_delay: f32,
    /// How a control's look follows its state (idle, hovered, focused,
    /// pressed, disabled): its fill and its [`press_scale`](Self::press_scale)
    /// ease over this, starting from what is shown when the state changes,
    /// on the UI clock. [`UiTransition::NONE`](super::UiTransition::NONE):
    /// at once. [`Ui::set_reduced_motion`] turns it off too.
    /// ```
    /// use ponko::ui::{UiTheme, UiTransition};
    /// assert_eq!(UiTheme::default().transition, UiTransition::new(0.1));
    /// let hard = UiTheme { transition: UiTransition::NONE, ..Default::default() };
    /// assert!(hard.transition.is_instant());
    /// ```
    pub transition: super::UiTransition,
    /// The size a control is drawn at while pressed, around its centre: a
    /// slight push by default; 1 leaves it as it is. Drawn only: layout and
    /// input keep its place.
    /// ```
    /// assert_eq!(ponko::ui::UiTheme::default().press_scale, 0.97);
    /// ```
    pub press_scale: f32,
    /// The colors a chart gives its series, in order ([`Ui::line_chart`],
    /// [`Ui::add_series`]): the series after the eighth start again from the
    /// first. Every built-in theme's is the Okabe-Ito set, which readers
    /// with the common forms of color blindness tell apart, ordered for
    /// contrast with the theme's panels.
    /// ```
    /// let theme = ponko::ui::UiTheme::dark();
    /// assert_ne!(theme.palette[0], theme.palette[1]);
    /// assert_ne!(theme.palette, ponko::ui::UiTheme::light().palette);
    /// ```
    pub palette: [Color; 8],
    /// A line around the letters of every text. Default none.
    /// ```
    /// use ponko::{text::TextOutline, ui::UiTheme};
    /// assert_eq!(UiTheme::default().text_outline, TextOutline::NONE);
    /// ```
    pub text_outline: TextOutline,
    /// A shadow behind the letters of every text. Default none.
    /// ```
    /// use ponko::{prelude::*, text::TextShadow, ui::UiTheme};
    /// let comic = UiTheme { text_shadow: TextShadow::new(vec2(2.0, 2.0), Color::BLACK), ..Default::default() };
    /// # let _ = comic;
    /// ```
    pub text_shadow: TextShadow,
    /// Text that stands straight on the game's picture gets a thin soft
    /// edge, dark around light text and light around dark text, so a HUD can
    /// be read over a bright sky as well as over a cave. Text on a panel or a
    /// control, and text with an outline or a shadow, has none. Default true.
    /// ```
    /// assert!(ponko::ui::UiTheme::default().text_halo);
    /// ```
    pub text_halo: bool,
}

/// The Okabe-Ito colors, lightest first: for dark panels.
const PALETTE_DARK: [u32; 8] = [
    0x56b4e9, 0xe69f00, 0x009e73, 0xf0e442, 0xcc79a7, 0xd55e00, 0x0072b2, 0xbbbbbb,
];
/// The Okabe-Ito colors, darkest first and without yellow: for light panels.
const PALETTE_LIGHT: [u32; 8] = [
    0x0072b2, 0xe69f00, 0x009e73, 0xd55e00, 0xcc79a7, 0x56b4e9, 0x000000, 0x999999,
];

impl Default for UiTheme {
    /// The engine's look: dark blue-grey panels, lighter controls with round
    /// corners, white text and an orange accent.
    fn default() -> Self {
        let paint = UiPaint::default();
        Self {
            panel: Color::rgba(0.12, 0.14, 0.18, 0.94),
            control: paint.background,
            hover: paint.hover,
            pressed: paint.pressed,
            disabled: paint.disabled,
            accent: paint.accent,
            border: paint.border,
            text: paint.color,
            title: paint.color,
            font: paint.font,
            text_size: paint.font_size,
            title_size: paint.font_size * 1.6,
            border_width: paint.border_width,
            spacing: 10.0,
            radius: 6.0,
            control_height: None,
            tooltip_delay: 0.5,
            transition: super::UiTransition::new(0.1),
            press_scale: 0.97,
            palette: PALETTE_DARK.map(Color::hex),
            text_outline: TextOutline::NONE,
            text_shadow: TextShadow::NONE,
            text_halo: true,
        }
    }
}

/// Whether text of this colour is hard to read on `fill`; a see-through one
/// says nothing about that.
pub(super) fn reads_badly(ink: Color, fill: Color) -> bool {
    fill.a > 0.5 && contrast(ink, fill) < 3.0
}

/// How far two colours are apart in lightness, 1 to 21, as WCAG measures it.
fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.lightness(), b.lightness());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The colours of a control under the pointer and while it is pressed, for one
/// with this fill.
pub(super) fn shades(fill: Color) -> (Color, Color) {
    if contrast_of(fill) == Color::WHITE {
        // White text would fade on a lighter fill.
        (towards(fill, 0.0, 0.12), towards(fill, 0.0, 0.25))
    } else {
        (towards(fill, 1.0, 0.18), towards(fill, 0.0, 0.18))
    }
}

/// `color` moved towards `to` by `t` (0 to 1), its alpha kept.
fn towards(color: Color, to: f32, t: f32) -> Color {
    let mix = |c: f32| c + (to - c) * t;
    Color::rgba(mix(color.r), mix(color.g), mix(color.b), color.a)
}

impl UiTheme {
    /// The dark theme, which is the default one. Every token can be
    /// changed after: `UiTheme { accent: .., ..UiTheme::dark() }`.
    /// ```
    /// use ponko::ui::UiTheme;
    /// assert_eq!(UiTheme::dark(), UiTheme::default());
    /// ```
    pub fn dark() -> Self {
        Self::default()
    }
    /// The light theme: light grey panels, white controls with a thin grey
    /// line around them, dark text and a blue accent. Every token can be
    /// changed after: `UiTheme { accent: .., ..UiTheme::light() }`.
    /// ```
    /// let light = ponko::ui::UiTheme::light();
    /// assert!(light.text.r < 0.2 && light.panel.r > 0.8);
    /// ```
    pub fn light() -> Self {
        Self {
            panel: Color::rgba(0.92, 0.93, 0.95, 0.97),
            control: Color::rgb(1.0, 1.0, 1.0),
            hover: Color::rgb(0.85, 0.90, 0.98),
            pressed: Color::rgb(0.74, 0.81, 0.93),
            disabled: Color::rgba(0.85, 0.85, 0.87, 0.6),
            accent: Color::hex(0x2f6fdb),
            border: Color::rgb(0.72, 0.75, 0.80),
            text: Color::rgb(0.10, 0.11, 0.14),
            title: Color::rgb(0.05, 0.06, 0.09),
            border_width: 1.0,
            palette: PALETTE_LIGHT.map(Color::hex),
            ..Self::default()
        }
    }
    /// The style the [immediate widgets](Ui::immediate) get from this theme:
    /// one theme for the retained tree and the debug widgets. A field this
    /// theme leaves at its default keeps the immediate widgets' own default
    /// (their panels are see-through, for overlays), so the default theme
    /// gives `UiStyle::default()`; a field it changes is taken as it is.
    /// `padding` is the immediate widgets' own.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::UiTheme::default().style(), ponko::ui::UiStyle::default());
    /// let theme = ponko::ui::UiTheme { accent: Color::GREEN, panel: Color::BLACK, ..Default::default() };
    /// let style = theme.style();
    /// assert_eq!((style.accent, style.panel), (Color::GREEN, Color::BLACK));
    /// assert_eq!(style.button, ponko::ui::UiStyle::default().button);
    /// ```
    pub fn style(&self) -> UiStyle {
        let (plain, mut style) = (UiTheme::default(), UiStyle::default());
        macro_rules! take {
            ($($theme:ident => $style:ident),*) => {$(
                if self.$theme != plain.$theme {
                    style.$style = self.$theme;
                }
            )*};
        }
        take!(panel => panel, control => button, hover => button_hovered, pressed => button_pressed,
              accent => accent, text => text, text_size => text_size);
        style
    }

    /// The paint a new node of this widget gets. Labels and images have a
    /// clear background; a button's, a number field's and a key-binding
    /// field's text is centred.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::{text::TextAlign, ui::UiWidget};
    /// let theme = ponko::ui::UiTheme::default();
    /// assert_eq!(theme.paint(UiWidget::Label).background.a, 0.0);
    /// assert_eq!(theme.paint(UiWidget::Button).background, theme.control);
    /// assert_eq!(theme.paint(UiWidget::Button).align, TextAlign::Center);
    /// assert_eq!(theme.paint(UiWidget::Label).align, TextAlign::Start);
    /// ```
    pub fn paint(&self, widget: UiWidget) -> UiPaint {
        let (background, border_width) = match widget {
            UiWidget::Label | UiWidget::Image => (Color::rgba(0.0, 0.0, 0.0, 0.0), 0.0),
            UiWidget::Panel | UiWidget::Scroll => (self.panel, 0.0),
            UiWidget::Button | UiWidget::TextInput | UiWidget::Toggle | UiWidget::Slider => {
                (self.control, self.border_width)
            }
            // The widget set's containers are see-through; a list and a
            // pop-up are panels.
            UiWidget::Tabs | UiWidget::RadioGroup | UiWidget::Split | UiWidget::Spinner => {
                (Color::rgba(0.0, 0.0, 0.0, 0.0), 0.0)
            }
            UiWidget::List => (self.panel, self.border_width),
            // A table's rows are a list on it; a chart is drawn on a panel.
            UiWidget::Table | UiWidget::Chart => (self.panel, self.border_width),
            // A pop-up floats over panels: a control's color and at least a
            // one unit border.
            UiWidget::Menu => (self.control, self.border_width.max(1.0)),
            // Rows, options and tabs are drawn on their container.
            UiWidget::ListItem | UiWidget::MenuItem | UiWidget::Tab => (Color::rgba(0.0, 0.0, 0.0, 0.0), 0.0),
            UiWidget::Splitter => (self.control, 0.0),
            UiWidget::Dropdown
            | UiWidget::Radio
            | UiWidget::Progress
            | UiWidget::NumberField
            | UiWidget::KeyBinding => (self.control, self.border_width),
            // A window floats over the game: a panel with at least a one
            // unit frame; its title bar is a control.
            UiWidget::Window => (self.panel, self.border_width.max(1.0)),
            UiWidget::WindowBar => (self.control, 0.0),
            // A picker is see-through inline (its pop-up is painted as a
            // menu); its square and strips are covered by their colours.
            UiWidget::ColorPicker => (Color::rgba(0.0, 0.0, 0.0, 0.0), 0.0),
            UiWidget::ColorArea | UiWidget::ColorSlider => (self.control, self.border_width),
        };
        // A button's, a number field's and a key-binding field's text is
        // centred; the rest start at their left.
        let align = match widget {
            UiWidget::Button | UiWidget::NumberField | UiWidget::KeyBinding => TextAlign::Center,
            _ => TextAlign::Start,
        };
        UiPaint {
            background,
            hover: self.hover,
            pressed: self.pressed,
            disabled: self.disabled,
            accent: self.accent,
            border: self.border,
            border_width,
            color: self.text,
            font: self.font,
            font_size: self.text_size,
            text_outline: self.text_outline,
            text_shadow: self.text_shadow,
            text_halo: self.text_halo,
            align,
            ..UiPaint::default()
        }
    }

    /// The paint a primary button gets ([`UiBuilder::primary`]): a button's,
    /// filled with the accent color, with dark or white text on it, whichever
    /// reads better.
    /// ```
    /// let theme = ponko::ui::UiTheme::default();
    /// assert_eq!(theme.primary_paint().background, theme.accent);
    /// ```
    pub fn primary_paint(&self) -> UiPaint {
        let color = contrast_of(self.accent);
        let (hover, pressed) = shades(self.accent);
        UiPaint {
            background: self.accent,
            hover,
            pressed,
            color,
            // The ring has to show on the accent color too.
            accent: self.text,
            border_width: 0.0,
            ..self.paint(UiWidget::Button)
        }
    }

    /// The paint a title gets ([`Ui::title`]): a label's, in the title
    /// color and size.
    /// ```
    /// use ponko::prelude::*;
    /// let theme = ponko::ui::UiTheme { title: Color::YELLOW, title_size: 30.0, ..Default::default() };
    /// let paint = theme.title_paint();
    /// assert_eq!((paint.color, paint.font_size), (Color::YELLOW, 30.0));
    /// assert_eq!(paint.background.a, 0.0);
    /// ```
    pub fn title_paint(&self) -> UiPaint {
        UiPaint {
            color: self.title,
            font_size: self.title_size,
            ..self.paint(UiWidget::Label)
        }
    }
}

/// Gives `paint` the look `to` where it still has the look `from`: what was
/// set on the node stays.
pub(super) fn follow_look(paint: &mut UiPaint, from: &UiPaint, to: &UiPaint) {
    macro_rules! follow {
        ($($field:ident),*) => {$(
            if paint.$field == from.$field {
                paint.$field = to.$field;
            }
        )*};
    }
    follow!(
        background,
        hover,
        pressed,
        disabled,
        accent,
        border,
        border_width,
        color,
        font,
        font_size,
        wrap,
        align,
        texture,
        slice,
        radius,
        text_outline,
        text_shadow,
        text_halo
    );
}

/// A node being built: each method changes it right away, and [`UiBuilder::id`]
/// returns its id. Dropping the builder keeps the node, so a label nothing
/// refers to again needs no `.id()`.
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
/// let title = ui.label(root, "LOBBY").layout(ponko::ui::UiLayout::row(20.0)).size(13.0).color(Color::YELLOW).id();
/// assert_eq!(ui.text(title), Some("LOBBY"));
/// assert_eq!(ui.paint(title).unwrap().font_size, 13.0);
/// ```
pub struct UiBuilder<'a> {
    pub(super) ui: &'a mut Ui,
    pub(super) id: UiId,
}

impl UiBuilder<'_> {
    fn paint_with(self, f: impl FnOnce(&mut UiPaint)) -> Self {
        if let Some(paint) = self.ui.paint_mut(self.id) {
            f(paint);
        }
        self
    }
    /// The node's id.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert!(ui.rect(root).is_some());
    /// ```
    pub fn id(self) -> UiId {
        self.id
    }
    /// Layout; see [`Ui::set_layout`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fixed(100.0, 50.0)).id();
    /// assert_eq!(ui.node_layout(root), Some(ponko::ui::UiLayout::fixed(100.0, 50.0)));
    /// ```
    pub fn layout(self, layout: UiLayout) -> Self {
        self.ui.set_layout(self.id, layout);
        self
    }
    /// Label, button or input text; see [`Ui::set_text`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let name = ui.text_input(root).text("Player").id();
    /// assert_eq!(ui.text(name), Some("Player"));
    /// ```
    pub fn text(self, text: impl std::fmt::Display) -> Self {
        self.ui.set_text(self.id, text);
        self
    }
    /// Text from the string tables: the key `key`, shown in the current
    /// language; see [`Ui::set_text_key`] (which also takes arguments).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "").text_key("menu.play").id();
    /// assert_eq!(ui.text_key(play), Some("menu.play"));
    /// ```
    pub fn text_key(self, key: &str) -> Self {
        self.ui.set_text_key(self.id, key, &[]);
        self
    }
    /// Clip descendants for drawing and hit tests. See [`Ui::set_clip_children`].
    pub fn clip_children(self, clip: bool) -> Self {
        self.ui.set_clip_children(self.id, clip);
        self
    }

    /// Include this node in pointer hit tests. See [`Ui::set_pointer_events`].
    pub fn pointer_events(self, enabled: bool) -> Self {
        self.ui.set_pointer_events(self.id, enabled);
        self
    }

    /// Tint the texture by the node's state color. See [`Ui::set_texture_state_tint`].
    pub fn texture_state_tint(self, enabled: bool) -> Self {
        self.ui.set_texture_state_tint(self.id, enabled);
        self
    }

    /// Let a plain label shrink to fit. See [`Ui::set_label_fit`].
    pub fn label_fit(self, min_size: f32) -> Self {
        self.ui.set_label_fit(self.id, Some(min_size));
        self
    }

    /// Center a plain label vertically. See [`Ui::set_label_vertical_center`].
    pub fn label_vertical_center(self, centered: bool) -> Self {
        self.ui.set_label_vertical_center(self.id, centered);
        self
    }

    /// Its text in italics: its font slanted. See [`Ui::set_italic`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let note = ui.label(root, "Out of stock").italic().id();
    /// assert!(ui.is_italic(note));
    /// ```
    pub fn italic(self) -> Self {
        self.ui.set_italic(self.id, true);
        self
    }

    /// Its text (or keyed text) is rich-text markup: colors, bold, italics,
    /// fonts, sizes, inline images and links; see [`Ui::set_rich`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let line = ui.label(root, "[color=#ffcc00]Mira:[/color] Hello!").rich().wrap().id();
    /// assert_eq!(ui.accessible_name(line), Some("Mira: Hello!"));
    /// ```
    pub fn rich(self) -> Self {
        self.ui.set_rich(self.id, true);
        self
    }
    /// Text line height in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let id = ui.label(root, "Hi").size(30.0).id();
    /// assert_eq!(ui.paint(id).unwrap().font_size, 30.0);
    /// ```
    pub fn size(self, font_size: f32) -> Self {
        self.paint_with(|p| p.font_size = font_size)
    }
    /// The color of its text, and the tint of its picture, which is drawn as
    /// it is without this: the theme's text color is for text.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let id = ui.label(root, "Hi").color(Color::RED).id();
    /// assert_eq!(ui.paint(id).unwrap().color, Color::RED);
    /// ```
    pub fn color(self, color: Color) -> Self {
        if let Some(n) = self.ui.node_mut(self.id) {
            n.own_color = true;
        }
        self.paint_with(|p| p.color = color)
    }
    /// Sets a line in `color` around the letters, reaching `width` logical
    /// units out from them.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let score = ui.label(root, "120").text_outline(Color::BLACK, 2.0).id();
    /// assert_eq!(ui.paint(score).unwrap().text_outline.width, 2.0);
    /// ```
    pub fn text_outline(self, color: Color, width: f32) -> Self {
        self.paint_with(|p| p.text_outline = TextOutline::new(color, width))
    }
    /// Sets the shadow behind the letters: `offset` logical units right and
    /// down of them, in `color`. A soft one: [`UiPaint::text_shadow`] with a
    /// [`blur`](TextShadow::blur).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let title = ui.label(root, "PAUSED").text_shadow(vec2(0.0, 3.0), Color::BLACK).id();
    /// assert_eq!(ui.paint(title).unwrap().text_shadow.offset, vec2(0.0, 3.0));
    /// ```
    pub fn text_shadow(self, offset: glam::Vec2, color: Color) -> Self {
        self.paint_with(|p| {
            p.text_shadow = TextShadow {
                offset,
                color,
                ..p.text_shadow
            }
        })
    }
    /// Whether its text gets the thin soft edge that keeps it readable
    /// straight on the game's picture ([`UiTheme::text_halo`]).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let plain = ui.label(root, "plain").text_halo(false).id();
    /// assert!(!ui.paint(plain).unwrap().text_halo);
    /// ```
    pub fn text_halo(self, halo: bool) -> Self {
        self.paint_with(|p| p.text_halo = halo)
    }
    /// Normal background, in place of the one the theme gives it, be that a
    /// color or a picture.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().background(Color::BLACK).id();
    /// assert_eq!(ui.paint(root).unwrap().background, Color::BLACK);
    /// ```
    pub fn background(self, color: Color) -> Self {
        let ui = &mut *self.ui;
        let themed = ui.node(self.id).and_then(|n| ui.styles.look(n.look).paint.texture);
        if let Some(n) = ui.node_mut(self.id) {
            n.own_background = true;
            if n.paint.texture == themed {
                n.paint.texture = None;
            }
        }
        self.paint_with(|p| p.background = color)
    }
    /// The button to press: filled with the theme's accent color. A menu has
    /// one ("Play", "Buy", "Save"), which this makes stand out, and which
    /// follows the theme when it changes.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").primary().id();
    /// assert_eq!(ui.paint(play).unwrap().background, ui.theme().accent);
    /// ```
    pub fn primary(self) -> Self {
        self.style("primary")
    }
    /// What it sounds like when it is used, instead of the sound that every
    /// widget has ([`Ui::set_sounds`]). See [`Ui::set_sound`].
    /// ```
    /// # fn f(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId, coins: ponko::audio::Sound) {
    /// ui.button(root, "Buy").sound(coins);
    /// # }
    /// ```
    pub fn sound(self, sound: crate::audio::Sound) -> Self {
        self.ui.set_sound(self.id, Some(sound));
        self
    }
    /// It, and what is in it, makes no sound ([`Ui::set_silent`]).
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// ui.button(root, "Skip").silent();
    /// ```
    pub fn silent(self) -> Self {
        self.ui.set_silent(self.id, true);
        self
    }
    /// The look of a named style, one of the theme file's
    /// ([`Ui::load_theme`]): "danger", "card". See [`Ui::set_style`].
    /// ```no_run
    /// # fn f(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId) {
    /// ui.load_theme("ui/main.theme.json");
    /// ui.button(root, "Delete").style("danger");
    /// # }
    /// ```
    pub fn style(self, name: &str) -> Self {
        self.ui.set_style(self.id, name);
        self
    }
    /// The color a progress bar and a slider are filled with, and a toggle's
    /// mark: red for health, blue for mana.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let health = ui.progress_bar(root).accent(Color::RED).value(0.7).id();
    /// assert_eq!(ui.paint(health).unwrap().accent, Color::RED);
    /// ```
    pub fn accent(self, color: Color) -> Self {
        self.paint_with(|p| p.accent = color)
    }
    /// Border color and thickness in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().border(Color::WHITE, 2.0).id();
    /// assert_eq!(ui.paint(root).unwrap().border_width, 2.0);
    /// ```
    pub fn border(self, color: Color, width: f32) -> Self {
        self.paint_with(|p| {
            p.border = color;
            p.border_width = width;
        })
    }
    /// Border thickness in logical units, in the theme's border color.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let slot = ui.button(root, "").border_width(1.0).id();
    /// assert_eq!(ui.paint(slot).unwrap().border, ponko::ui::UiTheme::default().border);
    /// ```
    pub fn border_width(self, width: f32) -> Self {
        self.paint_with(|p| p.border_width = width)
    }
    /// Font handle, from `Graphics::load_font`.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let id = ui.label(root, "Hi").font(Font::DEFAULT).id();
    /// ```
    pub fn font(self, font: Font) -> Self {
        self.paint_with(|p| p.font = font)
    }
    /// Break text at word boundaries.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let id = ui.label(root, "A long story").wrap().id();
    /// assert!(ui.paint(id).unwrap().wrap);
    /// ```
    pub fn wrap(self) -> Self {
        self.paint_with(|p| p.wrap = true)
    }
    /// Horizontal text alignment.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let id = ui.label(root, "Hi").align(ponko::text::TextAlign::Center).id();
    /// assert_eq!(ui.paint(id).unwrap().align, ponko::text::TextAlign::Center);
    /// ```
    pub fn align(self, align: TextAlign) -> Self {
        self.paint_with(|p| p.align = align)
    }
    /// Image or background texture; `slice > 0` draws it as nine patches
    /// with that source border in pixels.
    /// ```
    /// use ponko::prelude::*;
    /// # fn build(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId, frame: Texture) {
    /// let id = ui.panel(root).texture(frame, 4.0).id();
    /// assert_eq!(ui.paint(id).unwrap().slice, 4.0);
    /// # }
    /// ```
    pub fn texture(self, image: impl Into<UiImage>, slice: f32) -> Self {
        self.paint_with(|p| {
            p.texture = Some(image.into());
            p.slice = slice;
        })
    }
    /// Shows the node, and everything in it, only inside `picture`, laid over
    /// the whole node: a round portrait, a minimap in a frame.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId, face: Texture, circle: Texture) {
    /// ui.image(root, face).mask(circle);
    /// # }
    /// ```
    pub fn mask(self, picture: Texture) -> Self {
        self.paint_with(|p| p.mask = Some(picture))
    }
    /// Its image repeats instead of being stretched: all of it, or with a
    /// nine-slice border what is between the corners.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId, wood: Texture) {
    /// ui.panel(root).texture(wood, 6.0).tiled();
    /// # }
    /// ```
    pub fn tiled(self) -> Self {
        self.paint_with(|p| p.tiled = true)
    }
    /// Replace the whole paint; see [`Ui::set_paint`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().paint(ponko::ui::UiPaint { wrap: true, ..Default::default() }).id();
    /// assert!(ui.paint(root).unwrap().wrap);
    /// ```
    pub fn paint(self, paint: UiPaint) -> Self {
        self.ui.set_paint(self.id, paint);
        self
    }
    /// Fade it and its children as one image; see [`Ui::set_fade_as_group`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let menu = ui.root().fade_as_group().id();
    /// assert!(ui.fades_as_group(menu));
    /// ```
    pub fn fade_as_group(self) -> Self {
        self.ui.set_fade_as_group(self.id, true);
        self
    }
    /// Enable or disable interaction; see [`Ui::set_enabled`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let buy = ui.button(root, "Buy").enabled(false).id();
    /// ```
    pub fn enabled(self, enabled: bool) -> Self {
        self.ui.set_enabled(self.id, enabled);
        self
    }
    /// Let a text input take IME composition, or not (for digits, a key
    /// binding or a password); see [`Ui::set_ime_allowed`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let pin = ui.text_input(root).ime_allowed(false).id();
    /// assert!(!ui.ime_allowed(pin));
    /// ```
    pub fn ime_allowed(self, allowed: bool) -> Self {
        self.ui.set_ime_allowed(self.id, allowed);
        self
    }
    /// The node its screen opens on: every push
    /// ([`Ui::push_screen_with_mode`]) of the screen focuses it, so Enter (or a gamepad's South button)
    /// presses it at once; see [`Ui::set_initial_focus`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").focused().id();
    /// ui.button(root, "Quit");
    /// ui.push_modeless(root);
    /// assert_eq!(ui.focus(), Some(play));
    /// ```
    pub fn focused(self) -> Self {
        self.ui.set_initial_focus(self.id, true);
        self
    }
    /// How round its corners are, instead of the theme's: a number for all
    /// four, or a [`UiCorners`](crate::ui::UiCorners).
    /// ```
    /// use ponko::ui::{UiCorners, UiLayout};
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let pill = ui.button(root, "Buy").radius(18.0).id();
    /// let header = ui.panel(root).radius(UiCorners::top(8.0)).id();
    /// assert_eq!(ui.paint(pill).unwrap().radius, Some(UiCorners::all(18.0)));
    /// # let _ = header;
    /// ```
    pub fn radius(self, radius: impl Into<crate::ui::UiCorners>) -> Self {
        let radius = radius.into();
        self.paint_with(|p| p.radius = Some(radius))
    }
    /// Turns it, and what is in it, around its [`pivot`](Self::pivot), in
    /// radians, clockwise; see [`Ui::set_rotation`].
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let map = ui.root().id();
    /// ui.label(map, "Old road").rotated(-0.3);
    /// ```
    pub fn rotated(self, angle: f32) -> Self {
        self.ui.set_rotation(self.id, angle);
        self
    }
    /// What it is turned and scaled around, from `(0, 0)` at its top left to
    /// `(1, 1)` at its bottom right; see [`Ui::set_pivot`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let hand = ui.root().id();
    /// ui.button(hand, "Ace").rotated(-0.1).pivot(vec2(0.5, 1.2));
    /// ```
    pub fn pivot(self, pivot: glam::Vec2) -> Self {
        self.ui.set_pivot(self.id, pivot);
        self
    }
    /// Its children glide to their new places in `seconds`; see
    /// [`Ui::set_glides`].
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// ui.panel(root).glides(0.2);
    /// ```
    pub fn glides(self, seconds: f32) -> Self {
        self.ui.set_glides(self.id, seconds);
        self
    }
    /// The words an empty text field shows; see [`Ui::set_placeholder`].
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// ui.text_input(root).placeholder("Your name").max_length(16);
    /// ```
    pub fn placeholder(self, text: impl AsRef<str>) -> Self {
        self.ui.set_placeholder(self.id, text);
        self
    }
    /// The most characters the player can put into a text field; see
    /// [`Ui::set_max_length`].
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// ui.text_input(root).max_length(16);
    /// ```
    pub fn max_length(self, characters: usize) -> Self {
        self.ui.set_max_length(self.id, Some(characters));
        self
    }
    /// Gives it an action: the word a system asks for with [`Ui::action`],
    /// so it needs no id.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let quit = ui.button(root, "Quit").action("quit").id();
    /// assert_eq!(ui.action_of(quit), Some("quit"));
    /// ```
    pub fn action(self, name: &str) -> Self {
        self.ui.set_action(self.id, name);
        self
    }
    /// Pressing this button also closes its screen, as Escape would: a
    /// Back, Close or Resume button; see [`Ui::set_closes_screen`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let back = ui.button(root, "Back").closes_screen().id();
    /// assert!(ui.closes_screen(back));
    /// ```
    pub fn closes_screen(self) -> Self {
        self.ui.set_closes_screen(self.id, true);
        self
    }
    /// Lays this root out inside the safe area, clear of a phone's notch,
    /// home bar and rounded corners; see [`Ui::set_inside_safe_area`].
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::UiLayout;
    /// let mut ui = ponko::ui::Ui::default();
    /// let hud = ui.root().layout(UiLayout::fill()).inside_safe_area().id();
    /// assert!(ui.inside_safe_area(hud));
    /// ```
    pub fn inside_safe_area(self) -> Self {
        self.ui.set_inside_safe_area(self.id, true);
        self
    }
    /// Slider (0..1) or toggle (0 off, 1 on) value; see [`Ui::set_value`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let volume = ui.slider(root).value(0.8).id();
    /// assert_eq!(ui.value(volume), Some(0.8));
    /// ```
    pub fn value(self, value: f32) -> Self {
        self.ui.set_value(self.id, value);
        self
    }
    /// Name read by assistive technology; see [`Ui::set_accessible_name`].
    /// Give one to sliders, text inputs, images and icon-only buttons.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let volume = ui.slider(root).accessible_name("Volume").id();
    /// assert_eq!(ui.accessible_name(volume), Some("Volume"));
    /// ```
    pub fn accessible_name(self, name: impl AsRef<str>) -> Self {
        self.ui.set_accessible_name(self.id, name);
        self
    }
    /// Read by assistive technology after the name; see
    /// [`Ui::set_accessible_description`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let wipe = ui.button(root, "Reset").accessible_description("Deletes every save").id();
    /// assert_eq!(ui.accessible_description(wipe), Some("Deletes every save"));
    /// ```
    pub fn accessible_description(self, description: impl AsRef<str>) -> Self {
        self.ui.set_accessible_description(self.id, description);
        self
    }
    /// Announce this node's changes without focus; see [`Ui::set_live_region`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let status = ui.label(root, "Saved").live_region(ponko::ui::UiLive::Polite).id();
    /// assert_eq!(ui.live_region(status), Some(ponko::ui::UiLive::Polite));
    /// ```
    pub fn live_region(self, live: crate::ui::UiLive) -> Self {
        self.ui.set_live_region(self.id, live);
        self
    }
    /// A name to find the node by later ([`Ui::find`]), instead of keeping
    /// its id.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// ui.label(root, "0 coins").name("hud.coins");
    /// let coins = ui.find("hud.coins").unwrap();
    /// assert_eq!(ui.text(coins), Some("0 coins"));
    /// ```
    pub fn name(self, name: impl AsRef<str>) -> Self {
        self.ui.set_name(self.id, name);
        self
    }
}

impl Ui {
    pub(super) fn build(&mut self, parent: UiId, widget: UiWidget) -> UiBuilder<'_> {
        let id = self.add_child(parent, widget, UiLayout::auto());
        UiBuilder { ui: self, id }
    }
    /// A detached panel, to fill with children and push as a screen. Shown
    /// as a HUD instead and filling the window, it draws no background unless
    /// it is given one ([`Ui::show_hud`]).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// ui.push_modeless(root);
    /// assert_eq!(ui.top_screen(), Some(root));
    /// ```
    pub fn root(&mut self) -> UiBuilder<'_> {
        let id = self.add(UiWidget::Panel, UiLayout::auto());
        UiBuilder { ui: self, id }
    }
    /// A child container. Panics, like [`Ui::add_child`], if `parent` was removed.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let bar = ui.panel(root).layout(ponko::ui::UiLayout::row(40.0)).id();
    /// ```
    pub fn panel(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Panel)
    }
    /// A text label.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let score = ui.label(root, "Score: 0").id();
    /// ```
    pub fn label(&mut self, parent: UiId, text: impl std::fmt::Display) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Label).text(text)
    }
    /// A title: a label in the theme's title color and size
    /// ([`UiTheme::title`], [`UiTheme::title_size`]), which it follows when
    /// the theme changes.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.set_theme(ponko::ui::UiTheme { title: Color::YELLOW, title_size: 30.0, ..Default::default() });
    /// let root = ui.root().id();
    /// let lobby = ui.title(root, "LOBBY").layout(ponko::ui::UiLayout::row(36.0)).id();
    /// let paint = ui.paint(lobby).unwrap();
    /// assert_eq!((paint.color, paint.font_size), (Color::YELLOW, 30.0));
    /// ```
    pub fn title(&mut self, parent: UiId, text: impl std::fmt::Display) -> UiBuilder<'_> {
        let builder = self.build(parent, UiWidget::Label).text(text);
        if let Some(n) = builder.ui.node(builder.id) {
            let which = builder.ui.styles.which(n.look);
            builder.ui.set_which(
                builder.id,
                Which {
                    base: Base::Title,
                    ..which
                },
            );
        }
        builder
    }
    /// A button; activating it queues [`crate::ui::UiEvent::Clicked`].
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").layout(ponko::ui::UiLayout::fixed(200.0, 40.0)).id();
    /// ```
    pub fn button(&mut self, parent: UiId, text: impl std::fmt::Display) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Button).text(text)
    }
    /// An image, stretched over the node: a [`Texture`], a
    /// [frame of a sheet](crate::sheet::SpriteSheet::image) or a part of a
    /// picture ([`UiImage`]).
    /// ```
    /// use ponko::prelude::*;
    /// # fn build(ui: &mut ponko::ui::Ui, root: ponko::ui::UiId, coin: Texture) {
    /// let icon = ui.image(root, coin).layout(ponko::ui::UiLayout::fixed(32.0, 32.0)).id();
    /// # }
    /// ```
    pub fn image(&mut self, parent: UiId, image: impl Into<UiImage>) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Image).texture(image, 0.0)
    }
    /// A clipped, scrolling container. Not called `scroll`, because
    /// [`Ui::scroll`] already reads a node's scroll offset.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// let list = ui.scroll_area(root).layout(ponko::ui::UiLayout::fill()).id();
    /// ```
    pub fn scroll_area(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Scroll)
    }
    /// A single-line text field.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let chat = ui.text_input(root).layout(ponko::ui::UiLayout::row(30.0)).id();
    /// ```
    pub fn text_input(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.build(parent, UiWidget::TextInput)
    }
    /// A checkbox with a caption.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let music = ui.toggle(root, "Music").value(1.0).id();
    /// ```
    pub fn toggle(&mut self, parent: UiId, text: impl std::fmt::Display) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Toggle).text(text)
    }
    /// A 0..1 slider.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let volume = ui.slider(root).layout(ponko::ui::UiLayout::fixed(200.0, 24.0)).id();
    /// ```
    pub fn slider(&mut self, parent: UiId) -> UiBuilder<'_> {
        self.build(parent, UiWidget::Slider)
    }

    /// The current theme.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(*ponko::ui::Ui::default().theme(), ponko::ui::UiTheme::default());
    /// ```
    pub fn theme(&self) -> &UiTheme {
        &self.theme
    }
    /// Replace the theme. New nodes take their paint from it; existing nodes
    /// follow it in every paint field still equal to the old theme's value,
    /// and keep the fields set on them.
    ///
    /// The [immediate widgets](Ui::immediate) follow the theme by the same
    /// rule: every field of their [`UiStyle`] still equal to what the old
    /// theme gave them (see [`UiTheme::style`]) takes the new theme's, and a
    /// field set by hand stays. So do their font
    /// ([`UiImmediate::font`](crate::ui::UiImmediate::font), the theme's
    /// [`font`](UiTheme::font)) and button border
    /// ([`UiImmediate::border_width`](crate::ui::UiImmediate::border_width),
    /// the theme's [`border_width`](UiTheme::border_width)).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.immediate.style.text_size = 20.0; // set by hand: kept
    /// ui.set_theme(ponko::ui::UiTheme { accent: Color::GREEN, text_size: 12.0, ..Default::default() });
    /// assert_eq!(ui.immediate.style.accent, Color::GREEN);
    /// assert_eq!(ui.immediate.style.text_size, 20.0);
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let plain = ui.label(root, "a").id();
    /// let red = ui.label(root, "b").color(Color::RED).id();
    /// ui.set_theme(ponko::ui::UiTheme { text: Color::YELLOW, ..Default::default() });
    /// assert_eq!(ui.paint(plain).unwrap().color, Color::YELLOW);
    /// assert_eq!(ui.paint(red).unwrap().color, Color::RED);
    /// ```
    ///
    /// The styles and named colours of a theme file
    /// ([`load_theme`](Self::load_theme)) stay.
    pub fn set_theme(&mut self, theme: UiTheme) {
        self.restyle(Some(theme));
    }

    /// The immediate widgets go from theme `old` to the one there is now.
    pub(super) fn immediate_follows(&mut self, old: &UiTheme) {
        let theme = self.theme;
        let (from, to) = (old.style(), theme.style());
        let style = &mut self.immediate.style;
        macro_rules! follow_style {
            ($($field:ident),*) => {$(
                if style.$field == from.$field {
                    style.$field = to.$field;
                }
            )*};
        }
        follow_style!(panel, button, button_hovered, button_pressed, accent, text, text_size);
        // The font and the border are the theme's as they are: their
        // defaults are the immediate widgets' own.
        let immediate = &mut self.immediate;
        if immediate.font == old.font {
            immediate.font = theme.font;
        }
        if immediate.border_width == old.border_width {
            immediate.border_width = theme.border_width;
        }
    }
    /// Names a node, so code that didn't build it finds it with
    /// [`find`](Self::find): an update system needs no resource full of ids.
    /// A name belongs to one node of this tree: naming another node the same
    /// moves the name to it. An empty name takes the node's name off. Dotted
    /// names (`"chat.history"`) are a convention, not a hierarchy. Stale ids
    /// are ignored.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let a = ui.label(root, "a").id();
    /// let b = ui.label(root, "b").id();
    /// ui.set_name(a, "status");
    /// assert_eq!((ui.find("status"), ui.name(a)), (Some(a), Some("status")));
    /// ui.set_name(b, "status"); // moves
    /// assert_eq!((ui.find("status"), ui.name(a), ui.name(b)), (Some(b), None, Some("status")));
    /// ui.set_name(b, "");
    /// assert_eq!(ui.find("status"), None);
    /// ```
    pub fn set_name(&mut self, id: UiId, name: impl AsRef<str>) {
        let name = name.as_ref();
        let Some(old) = self
            .node_mut(id)
            .map(|n| std::mem::replace(&mut n.name, name.to_string()))
        else {
            return;
        };
        if self.names.get(&old) == Some(&id) {
            self.names.remove(&old);
        }
        if name.is_empty() {
            return;
        }
        if let Some(before) = self.names.insert(name.to_string(), id).filter(|&b| b != id)
            && let Some(n) = self.node_mut(before)
        {
            n.name.clear();
        }
    }
    /// The node named `name` ([`set_name`](Self::set_name), or `.name(..)`
    /// on a builder), or in the topmost open screen from a file, if there is
    /// one. A removed node's name is free again.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().name("shop").id();
    /// let buy = ui.button(root, "Buy").name("shop.buy").id();
    /// assert_eq!(ui.find("shop.buy"), Some(buy));
    /// assert_eq!(ui.find("shop.sell"), None);
    /// ui.remove(root); // with its children
    /// assert_eq!((ui.find("shop"), ui.find("shop.buy")), (None, None));
    /// ```
    pub fn find(&self, name: &str) -> Option<UiId> {
        self.names.get(name).copied().or_else(|| self.find_in_files(name))
    }
    /// [`find`](Self::find) for a node that must be there: resolve its
    /// name once (after building the screen) and keep the [`UiId`], so the
    /// systems that run every frame don't look names up.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) for a name
    /// no node has; its message lists the node names.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().name("shop").id();
    /// let buy = ui.button(root, "Buy").name("shop.buy").id();
    /// assert_eq!(ui.try_find("shop.buy").unwrap(), buy);
    /// let err = ui.try_find("shop.bye").unwrap_err();
    /// assert_eq!(err.to_string(), r#"ponko: unknown UI node name "shop.bye" (known: shop, shop.buy)"#);
    /// ```
    pub fn try_find(&self, name: &str) -> Result<UiId, crate::error::Error> {
        self.find(name).ok_or_else(|| {
            crate::error::Error::unknown_name("UI node name", name, self.names.keys().map(String::as_str))
        })
    }
    /// A node's name, or `None` without one (or for a stale id).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().name("menu").id();
    /// assert_eq!(ui.name(root), Some("menu"));
    /// ```
    pub fn name(&self, id: UiId) -> Option<&str> {
        self.node(id).map(|n| n.name.as_str()).filter(|n| !n.is_empty())
    }
    /// A node's resolved paint (theme plus its own settings), or `None` for a
    /// stale id.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert_eq!(ui.paint(root).unwrap().background, ponko::ui::UiTheme::default().panel);
    /// ```
    pub fn paint(&self, id: UiId) -> Option<UiPaint> {
        Some(self.node(id)?.paint)
    }
}
