//! Retained, game-styled UI. Taffy owns only layout; this module owns nodes,
//! focus, screens and events, and Ponko draws the results with sprites/text.
//! Taffy's flex/grid algorithms embed without a renderer or event loop.
//! Egui embeds well but is immediate-mode (and remains the inspector); the
//! standard Xilem/Masonry stack couples widgets to Vello and winit. Keeping
//! our tree makes game-owned textures, stable IDs and queued events natural.
//! Layout uses logical window units; the window handles DPI and `Ui::set_scale`
//! adds an accessibility/user scale. Nodes persist until explicitly removed.

use super::anim::Xf;
use super::build::UiLayout;
use super::still::{Marked, Nodes};
use crate::{camera::Rect, color::Color, text::Font, texture::Texture};
use glam::{Vec2, vec2};
use taffy::prelude::*;

/// Whether the layout goes to `node` from `holder`, which it is placed in.
fn in_list(tree: &TaffyTree<usize>, holder: NodeId, node: NodeId) -> bool {
    tree.hoisted_children(holder).is_ok_and(|list| list.contains(&node))
}

/// Stable node identity, never reused within a UI.
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// let id: ponko::ui::UiId = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
/// assert!(ui.rect(id).is_some());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UiId(pub(super) usize);

/// Bits of a [`UiId`] that name its slot in the node table; the bits above
/// count how often the slot was used before. A removed node's slot is
/// used again under the next generation, so a UI that builds and removes
/// menus all session keeps a table the size of its largest UI, and an id
/// kept past [`Ui::remove`] never names the node made in its slot. A slot
/// whose generations run out is retired instead of wrapping (after 4095
/// uses on 32-bit targets; never in practice on 64-bit ones).
const SLOT_BITS: u32 = if usize::BITS >= 64 { 32 } else { 20 };
const SLOT_MASK: usize = (1 << SLOT_BITS) - 1;
/// The last generation, never given out: `UiId::from_bits(u64::MAX)` has it.
const LAST_GENERATION: usize = usize::MAX >> SLOT_BITS;

impl UiId {
    /// The node table slot this id names (live or stale).
    #[inline]
    pub(super) const fn slot(self) -> usize {
        self.0 & SLOT_MASK
    }

    /// The id as an integer, for hosts that store ids outside the UI (the C
    /// API does).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// assert_eq!(ponko::ui::UiId::from_bits(id.bits()), id);
    /// ```
    pub const fn bits(self) -> u64 {
        self.0 as u64
    }
    /// Rebuild an id from [`UiId::bits`]. Unknown values are stale: every call
    /// ignores or rejects them instead of panicking.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(ponko::ui::Ui::default().rect(ponko::ui::UiId::from_bits(7)).is_none());
    /// ```
    pub const fn from_bits(bits: u64) -> Self {
        // Out-of-range values (32-bit targets) become an id no node has.
        Self(if bits > usize::MAX as u64 {
            usize::MAX
        } else {
            bits as usize
        })
    }
}

/// Built-in behavior; text, images and decoration are configured separately.
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// let button = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
/// ui.set_text(button, "Buy");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UiWidget {
    /// Non-focusable container.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Panel;
    /// ```
    Panel,
    /// Non-focusable text.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Label;
    /// ```
    Label,
    /// Press/release or confirm emits `Clicked`.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Button;
    /// ```
    Button,
    /// Non-focusable texture.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Image;
    /// ```
    Image,
    /// Clipped container with two-axis wheel scrolling and vertical drag/bar.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Scroll;
    /// ```
    Scroll,
    /// Single-line Unicode input, with selection, IME and clipboard shortcuts.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::TextInput;
    /// ```
    TextInput,
    /// Checkbox; confirm or clicking toggles its value.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Toggle;
    /// ```
    Toggle,
    /// Normalized 0..1 value, changed by pointer or left/right.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiWidget::Slider;
    /// ```
    Slider,
    /// A select box: shows its chosen option and opens a list of options
    /// ([`Ui::dropdown`]).
    Dropdown,
    /// A tab strip with one page per tab ([`Ui::tabs`], [`Ui::tab`]).
    Tabs,
    /// One tab of a [`Tabs`](Self::Tabs) strip; activating it shows its page.
    Tab,
    /// A group of radio buttons, one of which is chosen ([`Ui::radio_group`]).
    RadioGroup,
    /// One option of a [`RadioGroup`](Self::RadioGroup) ([`Ui::radio`]).
    Radio,
    /// A bar filled to its value, 0 to 1 ([`Ui::progress_bar`]).
    Progress,
    /// A busy indicator that turns while shown ([`Ui::spinner`]).
    Spinner,
    /// A number between a minimum and a maximum, stepped with the arrows or
    /// its `-` and `+` ends, or typed ([`Ui::number_field`]).
    NumberField,
    /// A scrolling list or grid of any number of items that keeps only the
    /// rows on screen as nodes ([`Ui::list`], [`Ui::grid_view`]).
    List,
    /// One shown row (or cell) of a [`List`](Self::List); the list reuses it
    /// for the items scrolled into view ([`Ui::list_item`]).
    ListItem,
    /// The pop-up list of a dropdown or a context menu, open as the top screen.
    Menu,
    /// One entry of a [`Menu`](Self::Menu).
    MenuItem,
    /// Two panes split by a divider the player drags ([`Ui::split`]).
    Split,
    /// The divider between a [`Split`](Self::Split)'s panes.
    Splitter,
    /// A field that shows a key, mouse button or gamepad button and records
    /// the next one pressed after it is activated ([`Ui::key_binding`]).
    KeyBinding,
    /// A floating window the player moves, resizes, collapses, closes and
    /// brings to the front ([`Ui::window`]).
    Window,
    /// A [`Window`](Self::Window)'s title bar: dragged to move the window;
    /// confirm picks the window up to move it with the arrows.
    WindowBar,
    /// A colour picker, inline ([`Ui::color_picker`]) or the pop-up of a
    /// colour button ([`Ui::color_button`]).
    ColorPicker,
    /// A [`ColorPicker`](Self::ColorPicker)'s saturation and value square.
    ColorArea,
    /// A [`ColorPicker`](Self::ColorPicker)'s hue or opacity strip.
    ColorSlider,
    /// Rows of any length under a header of columns the player sorts by and
    /// resizes; only the rows on screen are nodes ([`Ui::table`]).
    Table,
    /// A line chart, a bar chart or a sparkline of number series
    /// ([`Ui::line_chart`], [`Ui::bar_chart`], [`Ui::sparkline`]).
    Chart,
}

/// Visual style, independent of Taffy's layout style. A texture with
/// `slice > 0` is drawn as nine patches; `slice` is the source border in pixels.
/// ```
/// use ponko::prelude::*;
/// let paint = ponko::ui::UiPaint { background: Color::BLUE, font_size: 20.0, ..Default::default() };
/// assert_eq!(paint.font_size, 20.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiPaint {
    /// Normal background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().background;
    /// ```
    pub background: Color,
    /// Hovered/focused background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().hover;
    /// ```
    pub hover: Color,
    /// Pointer-held background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().pressed;
    /// ```
    pub pressed: Color,
    /// Disabled background.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().disabled;
    /// ```
    pub disabled: Color,
    /// The ring of the focus and what a widget highlights: a slider's filled
    /// part, a ticked box, a progress bar.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::UiPaint::default().accent, ponko::ui::UiTheme::default().accent);
    /// ```
    pub accent: Color,
    /// Border color.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().border;
    /// ```
    pub border: Color,
    /// Border thickness in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().border_width;
    /// ```
    pub border_width: f32,
    /// The color of the text. With [`set_paint`](Ui::set_paint), one other than
    /// the theme's also tints the node's picture.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().color;
    /// ```
    pub color: Color,
    /// Font handle, from `Graphics::load_font`.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().font;
    /// ```
    pub font: Font,
    /// Text line height in logical units.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().font_size;
    /// ```
    pub font_size: f32,
    /// Break text at word boundaries, splitting oversized words.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().wrap;
    /// ```
    pub wrap: bool,
    /// Horizontal text alignment.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().align;
    /// ```
    pub align: crate::text::TextAlign,
    /// Image or background texture; `None` draws only color.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().texture;
    /// ```
    pub texture: Option<super::UiImage>,
    /// Source border size for nine-slice drawing; zero stretches the image,
    /// except for the `corners` that its [import settings](crate::import) say.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiPaint::default().slice;
    /// ```
    pub slice: f32,
    /// The image, or with a [`slice`](Self::slice) what is between its
    /// corners, repeats instead of being stretched.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(!ponko::ui::UiPaint::default().tiled);
    /// ```
    pub tiled: bool,
    /// The node, and everything in it, shows only inside this picture, laid
    /// over the whole node: a round portrait, a minimap in a frame. Where the
    /// picture is see-through, so is the node. A node inside a masked one
    /// that has a mask itself shows where both let it.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::UiPaint::default().mask, None);
    /// ```
    pub mask: Option<Texture>,
    /// How round its corners are, in logical units; `None` takes the
    /// theme's ([`UiTheme::radius`](super::UiTheme::radius); a label and a
    /// picture are square).
    /// ```
    /// use ponko::ui::{UiCorners, UiPaint};
    /// assert_eq!(UiPaint::default().radius, None);
    /// let tab = UiPaint { radius: Some(UiCorners::top(8.0)), ..Default::default() };
    /// assert_eq!(tab.radius.unwrap().bottom_left, 0.0);
    /// ```
    pub radius: Option<super::UiCorners>,
    /// A line around the letters of its text ([`TextOutline`](crate::text::TextOutline)).
    /// ```
    /// use ponko::{text::TextOutline, ui::UiPaint};
    /// assert_eq!(UiPaint::default().text_outline, TextOutline::NONE);
    /// ```
    pub text_outline: crate::text::TextOutline,
    /// A shadow behind the letters of its text ([`TextShadow`](crate::text::TextShadow)).
    /// ```
    /// use ponko::{text::TextShadow, ui::UiPaint};
    /// assert_eq!(UiPaint::default().text_shadow, TextShadow::NONE);
    /// ```
    pub text_shadow: crate::text::TextShadow,
    /// Its text gets a thin soft edge where it stands straight on the game's
    /// picture ([`UiTheme::text_halo`](super::UiTheme::text_halo)).
    /// ```
    /// assert!(ponko::ui::UiPaint::default().text_halo);
    /// ```
    pub text_halo: bool,
}
impl Default for UiPaint {
    fn default() -> Self {
        Self {
            background: Color::rgb(0.20, 0.23, 0.30),
            hover: Color::rgb(0.28, 0.33, 0.43),
            pressed: Color::rgb(0.10, 0.12, 0.17),
            disabled: Color::rgba(0.15, 0.15, 0.15, 0.5),
            accent: Color::hex(0xf28c28),
            border: Color::rgba(1.0, 1.0, 1.0, 0.16),
            border_width: 0.0,
            color: Color::WHITE,
            font: Font::DEFAULT,
            font_size: 18.0,
            wrap: false,
            align: crate::text::TextAlign::Start,
            texture: None,
            slice: 0.0,
            tiled: false,
            mask: None,
            radius: None,
            text_outline: crate::text::TextOutline::NONE,
            text_shadow: crate::text::TextShadow::NONE,
            text_halo: true,
        }
    }
}

/// What the player did in the [`Ui`], from [`Ui::events`]: a button pressed,
/// a value changed. After [`Changed`](Self::Changed) the new value is read
/// from the node. A screen that only has buttons asks [`Ui::clicked`].
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::UiEvent;
///
/// fn options(ctx: &mut Ctx) {
///     let events: Vec<UiEvent> = ctx.ui.events().collect();
///     for event in events {
///         match event {
///             UiEvent::Clicked(id) => println!("{:?} was pressed", ctx.ui.text(id)),
///             UiEvent::Changed(id) => println!("{id:?} has a new value"),
///             _ => {}
///         }
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UiEvent {
    /// A button was activated.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
    /// let _ = ponko::ui::UiEvent::Clicked(id);
    /// ```
    Clicked(UiId),
    /// Text, checkbox or slider value changed.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
    /// let _ = ponko::ui::UiEvent::Changed(id);
    /// ```
    Changed(UiId),
    /// Enter/confirm in a text field.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
    /// let _ = ponko::ui::UiEvent::Submitted(id);
    /// ```
    Submitted(UiId),
    /// The screen was closed by the player: Cancel (Escape, a gamepad's East
    /// button) or a button that [closes its screen](Ui::set_closes_screen)
    /// popped it. The input is consumed for this frame.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
    /// let _ = ponko::ui::UiEvent::ScreenPopped(id);
    /// ```
    ScreenPopped(UiId),
    /// A link in a rich node's text ([`Ui::set_rich`]) was clicked: the
    /// node, and which of its links, counted from 0 in the order they
    /// appear. [`Ui::link`] gives its target.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiLayout, UiWidget};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let line = ui.label(root, "[link=rules]Rules[/link]").rich().id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// let at = ui.rect(line).unwrap().min + vec2(4.0, 4.0);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { pointer: at, pressed: true, held: true, ..Default::default() });
    /// ui.frame(vec2(320.0, 240.0), &UiInput { pointer: at, released: true, ..Default::default() });
    /// let link = ui.events().find_map(|e| match e { UiEvent::LinkClicked(id, link) => Some((id, link)), _ => None });
    /// assert_eq!(link, Some((line, 0)));
    /// assert_eq!(ui.link(line, 0), Some("rules"));
    /// ```
    LinkClicked(UiId, u32),
    /// An entry of a node's context menu ([`Ui::set_context_menu`]) was
    /// chosen: the node, and which entry, counted from 0.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let slot = ui.button(root, "Potion").context_menu(["Use", "Drop"]).id();
    /// ui.push_modeless(root);
    /// ui.frame(vec2(320.0, 240.0), &UiInput::default());
    /// ui.open_context_menu(slot);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { direction: vec2(0.0, 1.0), ..Default::default() });
    /// ui.frame(vec2(320.0, 240.0), &UiInput { confirm: true, ..Default::default() });
    /// assert!(ui.events().any(|e| e == UiEvent::Chosen(slot, 1)));
    /// ```
    Chosen(UiId, u32),
    /// A draggable node ([`Ui::set_draggable`]) was dropped on a drop target
    /// ([`Ui::set_drop_target`]): the item, then the target. Nothing moves
    /// on its own; [`Ui::set_parent`] moves the item if the game accepts.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let bag = ui.panel(root).layout(UiLayout::fixed(100.0, 100.0)).drop_target().id();
    /// let chest = ui.panel(root).layout(UiLayout::fixed(100.0, 100.0)).drop_target().id();
    /// let gem = ui.label(bag, "Gem").draggable().id();
    /// ui.push_modeless(root);
    /// ui.set_focus(gem);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { confirm: true, ..Default::default() }); // pick up
    /// ui.set_focus(chest);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { confirm: true, ..Default::default() }); // drop
    /// assert!(ui.events().any(|e| e == UiEvent::Dropped(gem, chest)));
    /// ```
    Dropped(UiId, UiId),
    /// A list ([`Ui::list`]) shows other items than before: it scrolled, was
    /// resized or its length changed. Refill the rows [`Ui::list_rows`]
    /// gives when they show more than their text.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let list = ui.list(root, 20.0).layout(UiLayout::fixed(200.0, 100.0)).id();
    /// ui.set_list_len(list, 1000);
    /// ui.push_modeless(root);
    /// ui.frame(vec2(320.0, 240.0), &UiInput::default());
    /// assert!(ui.events().any(|e| e == UiEvent::RowsShown(list)));
    /// ```
    RowsShown(UiId),
    /// A tween ([`Ui::animate`]) or a timeline ([`Ui::play`]) on the node
    /// ended: its values are where they stay. Not sent for a timeline
    /// that loops, was stopped or had a property taken over.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiTween};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// ui.push_modeless(root);
    /// ui.animate(root, UiTween::opacity(0.5).seconds(0.1));
    /// ui.frame(vec2(320.0, 240.0), &UiInput { dt: 0.2, ..Default::default() });
    /// assert!(ui.events().any(|e| e == UiEvent::AnimationDone(root)));
    /// ```
    AnimationDone(UiId),
    /// A node that turns over ([`Ui::flip`]) is seen from the side and shows
    /// its other side from now on: the moment for the sound of a card.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput};
    /// let mut ui = Ui::default();
    /// let card = ui.root().id();
    /// ui.push_modeless(card);
    /// ui.flip(card, 0.2, |ui, card| ui.set_text(card, "Ace"));
    /// ui.frame(vec2(320.0, 240.0), &UiInput { dt: 0.1, ..Default::default() });
    /// assert!(ui.events().any(|e| e == UiEvent::Turned(card)));
    /// ```
    Turned(UiId),
    /// The player closed a floating window ([`Ui::window`]) with its close
    /// button, or with cancel while the focus was inside it. It is hidden,
    /// not removed: [`Ui::set_window_open`] shows it again.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiEvent, UiInput, UiWindowOptions};
    /// let mut ui = Ui::default();
    /// let desk = ui.desk();
    /// let window = ui.window(desk, "Map", UiWindowOptions::default()).id();
    /// ui.set_focus(ui.window_bar(window).unwrap());
    /// ui.frame(vec2(640.0, 480.0), &UiInput { cancel: true, ..Default::default() });
    /// assert!(ui.events().any(|e| e == UiEvent::Closed(window)));
    /// assert!(!ui.is_window_open(window));
    /// ```
    Closed(UiId),
    /// A colour picker's colour ([`Ui::color`]) changes: sent on every
    /// change, each frame of a drag included. Follow it to preview the
    /// colour live.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColorPickerOptions, UiEvent, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let paint = ui.color_picker(root, Color::RED, UiColorPickerOptions::default()).id();
    /// ui.push_modeless(root);
    /// ui.frame(vec2(640.0, 480.0), &UiInput::default());
    /// ui.set_focus(ui.color_picker_parts(paint).unwrap().hue);
    /// ui.frame(vec2(640.0, 480.0), &UiInput { direction: vec2(1.0, 0.0), ..Default::default() });
    /// assert!(ui.events().any(|e| e == UiEvent::ColorChanged(paint)));
    /// ```
    ColorChanged(UiId),
    /// A colour picker's colour was chosen: the pointer let go after a drag,
    /// or a key, a field, a swatch or assistive technology set it. Follow it
    /// to apply the colour or record an undo step.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColorPickerOptions, UiEvent, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let paint = ui.color_picker(root, Color::RED, UiColorPickerOptions::default()).id();
    /// ui.push_modeless(root);
    /// ui.frame(vec2(640.0, 480.0), &UiInput::default());
    /// ui.set_focus(ui.color_picker_parts(paint).unwrap().area);
    /// ui.frame(vec2(640.0, 480.0), &UiInput { direction: vec2(0.0, 1.0), ..Default::default() });
    /// assert!(ui.events().any(|e| e == UiEvent::ColorCommitted(paint)));
    /// assert!(ui.color(paint).unwrap().r < 1.0, "darker");
    /// ```
    ColorCommitted(UiId),
    /// The player chose how a table ([`Ui::table`]) is sorted: clicked a
    /// column's header (or confirmed it with the keyboard or a gamepad).
    /// The table orders nothing itself: sort the rows and fill them again.
    /// [`Ui::table_sort`] reads it back.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiEvent, UiInput, UiLayout, UiSortDirection};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui.table(root, [UiColumn::new("Name"), UiColumn::new("Gold")]).layout(UiLayout::fill()).id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// let gold = ui.table_header(table, 1).unwrap();
    /// ui.set_focus(gold);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { confirm: true, ..Default::default() });
    /// let sorted = UiEvent::Sorted { table, column: 1, direction: UiSortDirection::Ascending };
    /// assert!(ui.events().any(|e| e == sorted));
    /// ```
    Sorted {
        /// The table.
        table: UiId,
        /// The column, counted from 0.
        column: u32,
        /// Which way.
        direction: super::UiSortDirection,
    },
}

impl UiEvent {
    /// The node of a [`Clicked`](Self::Clicked) event, else `None`. For a
    /// screen that reacts only to clicks:
    /// `ui.events().filter_map(UiEvent::clicked).last()`.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
    /// assert_eq!(ponko::ui::UiEvent::Clicked(id).clicked(), Some(id));
    /// assert_eq!(ponko::ui::UiEvent::Changed(id).clicked(), None);
    /// ```
    #[must_use]
    pub fn clicked(self) -> Option<UiId> {
        match self {
            Self::Clicked(id) => Some(id),
            _ => None,
        }
    }
}

/// Input snapshot in logical window coordinates. `Ctx` supplies this each
/// frame; tests and custom hosts can call `Ui::frame` directly.
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// ui.frame(vec2(800.0,600.0), &ponko::ui::UiInput::default());
/// ```
#[derive(Debug, Default, Clone)]
pub struct UiInput {
    /// Pointer position in logical window units (before user scaling).
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().pointer;
    /// ```
    pub pointer: Vec2,
    /// Primary pointer pressed this frame.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().pressed;
    /// ```
    pub pressed: bool,
    /// Primary pointer held.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().held;
    /// ```
    pub held: bool,
    /// Primary pointer released this frame.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().released;
    /// ```
    pub released: bool,
    /// Wheel displacement in logical units (positive scrolls down/right).
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().wheel;
    /// ```
    pub wheel: Vec2,
    /// Tab/next focus.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().next;
    /// ```
    pub next: bool,
    /// Shift-tab/previous focus.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().previous;
    /// ```
    pub previous: bool,
    /// Directional focus, caret or slider movement (-1..1 per axis), one
    /// step this frame. Held keys go in [`keys_held`](Self::keys_held),
    /// which steps and repeats by itself.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().direction;
    /// ```
    pub direction: Vec2,
    /// Enter/space/gamepad south.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().confirm;
    /// ```
    pub confirm: bool,
    /// Escape/gamepad east, pops a screen.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().cancel;
    /// ```
    pub cancel: bool,
    /// Shift extends text selection.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().shift;
    /// ```
    pub shift: bool,
    /// Select all text.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().select_all;
    /// ```
    pub select_all: bool,
    /// Delete before caret.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().backspace;
    /// ```
    pub backspace: bool,
    /// Delete after caret.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().delete;
    /// ```
    pub delete: bool,
    /// Move caret to start.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().home;
    /// ```
    pub home: bool,
    /// Move caret to end.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().end;
    /// ```
    pub end: bool,
    /// Committed text; control characters are ignored.
    /// ```
    /// use ponko::prelude::*;
    /// let _ = ponko::ui::UiInput::default().text;
    /// ```
    pub text: String,
    /// The IME composition so far ([`Input::preedit`](crate::input::Input::preedit)),
    /// shown underlined at the caret of the focused text input that takes
    /// IME. Empty: none.
    /// ```
    /// let _ = ponko::ui::UiInput::default().preedit;
    /// ```
    pub preedit: String,
    /// The caret inside `preedit`, a byte range
    /// ([`Input::preedit_cursor`](crate::input::Input::preedit_cursor)).
    /// ```
    /// let _ = ponko::ui::UiInput::default().preedit_cursor;
    /// ```
    pub preedit_cursor: Option<(usize, usize)>,
    /// A composition went on this frame
    /// ([`Input::composing`](crate::input::Input::composing)): the focused
    /// text input leaves Enter, Escape, Backspace, Delete, Home, End, the
    /// arrows and select-all to the IME, and takes only committed `text`.
    /// ```
    /// let _ = ponko::ui::UiInput::default().composing;
    /// ```
    pub composing: bool,
    /// Seconds since the last frame: tooltips wait for it
    /// ([`UiTheme::tooltip_delay`](super::UiTheme::tooltip_delay)) and
    /// spinners turn with it. Zero: time stands still.
    /// ```
    /// let _ = ponko::ui::UiInput::default().dt;
    /// ```
    pub dt: f32,
    /// The pointer is a finger, not a mouse: it moves further until a press is
    /// a drag ([`UiNavigation::finger_drag_distance`](super::UiNavigation::finger_drag_distance)).
    /// ```
    /// let _ = ponko::ui::UiInput::default().finger;
    /// ```
    pub finger: bool,
    /// The secondary pointer button (the right mouse button) was pressed
    /// this frame: opens the context menu of the node under the pointer.
    /// ```
    /// let _ = ponko::ui::UiInput::default().secondary;
    /// ```
    pub secondary: bool,
    /// The menu input (Shift+F10, a gamepad's North button) was pressed this
    /// frame: opens the context menu of the focused node.
    /// ```
    /// let _ = ponko::ui::UiInput::default().menu;
    /// ```
    pub menu: bool,
    /// The first key, mouse button or gamepad button pressed this frame, for
    /// a listening key-binding field ([`Ui::key_binding`]).
    /// ```
    /// let _ = ponko::ui::UiInput::default().captured;
    /// ```
    pub captured: Option<crate::actions::ButtonBinding>,
    /// The arrows, d-pad, left stick, Backspace and Delete as they are held
    /// now: the UI steps when one goes down and repeats while it stays down.
    /// ```
    /// use ponko::ui::{UiHeldInput, UiInput};
    /// assert_eq!(UiInput::default().keys_held, UiHeldInput::default());
    /// ```
    pub keys_held: super::UiHeldInput,
}

pub(super) struct Node {
    /// The id this node was made under: an id naming its slot under an
    /// older generation is stale.
    pub id: UiId,
    pub widget: UiWidget,
    pub layout: NodeId,
    pub parent: Option<UiId>,
    pub children: Vec<UiId>,
    pub text: String,
    pub paint: UiPaint,
    /// A background was given to it (`background`, `set_paint`, a
    /// background tween): a full-window HUD root draws it
    /// ([`Ui::show_hud`]).
    pub own_background: bool,
    /// A color was given to it (`color`, `set_paint`, a color tween, the
    /// `color` of an image in a menu file): it tints its picture.
    pub own_color: bool,
    pub enabled: bool,
    pub clip_children: bool,
    pub pointer_events: bool,
    pub texture_state_tint: bool,
    pub label_fit: Option<f32>,
    pub label_vertical_center: bool,
    pub italic: bool,
    pub rect: Rect,
    pub clip: Rect,
    pub scroll: Vec2,
    pub max_scroll: Vec2,
    pub value: f32,
    pub caret: usize,
    pub anchor: usize,
    /// How far a text input's text is moved left, in layout units.
    pub text_scroll: f32,
    /// Accessible name override; empty means "derive it from the text".
    pub access_name: String,
    /// What assistive technology reads after the name; empty: nothing.
    pub access_description: String,
    /// Whether changes to it are announced without it having focus.
    pub access_live: super::UiLive,
    /// The name it is found by ([`Ui::find`]); empty: none.
    pub name: String,
    /// Which of the looks its paint follows ([`Styles`](super::theme_file::Styles)).
    pub look: u16,
    /// Its screen opens with it focused ([`Ui::set_initial_focus`]).
    pub initial_focus: bool,
    /// Pressing it also closes its screen ([`Ui::set_closes_screen`]).
    pub closes_screen: bool,
    /// The word [`Ui::action`] asks for.
    pub action: Option<Box<str>>,
    /// As a root, laid out inside the safe area ([`Ui::set_inside_safe_area`]).
    pub inside_safe_area: bool,
    /// A text input takes IME composition ([`Ui::set_ime_allowed`]).
    pub ime: bool,
    /// The IME composition it shows at its caret; empty: none.
    pub preedit: String,
    /// The caret inside `preedit`, a byte range.
    pub preedit_cursor: Option<(usize, usize)>,
    /// The string table key its text comes from ([`Ui::set_text_key`]).
    pub key: Option<Box<super::retained_locale::TextKey>>,
    /// Its text is markup ([`Ui::set_rich`]), parsed.
    pub rich: Option<Box<super::rich::RichText>>,
    /// What the widget set keeps for the widgets that need more than text
    /// and a value (items, a choice, a number, a binding, a tooltip, ...).
    pub extra: Option<Box<super::widgets::Extra>>,
    /// Its animation: drawn properties, state and screen transitions,
    /// where it is drawn.
    pub motion: super::anim::NodeMotion,
    /// What its text was measured from in the last layout.
    pub measured: super::retained_layout::Measured,
    /// What it drew last, kept until what it is drawn from changes.
    pub drawn: super::retained_draw::Drawn,
    /// Its layout as it was set, when part of it depends on the parent.
    pub fit: Option<Box<UiLayout>>,
    /// How far it is turned around its pivot, clockwise, in radians
    /// ([`Ui::set_rotation`]).
    pub turn: f32,
    /// What it is turned and scaled around, in shares of its box.
    pub pivot: Vec2,
    /// How long its children take to a new place ([`Ui::set_glides`]).
    pub glides: f32,
}
impl Node {
    /// Its pivot where it is laid out at `rect`.
    pub(super) fn pivot_in(&self, rect: Rect) -> Vec2 {
        if self.pivot == Vec2::splat(0.5) {
            return rect.center();
        }
        rect.min + rect.size() * self.pivot
    }
}
/// How a node is drawn, for what is in it.
#[derive(Clone, Copy)]
struct Turned {
    /// Its map to the screen.
    xf: Xf,
    /// Its turns alone, for input.
    hit: Xf,
    /// Its clip on the screen.
    clip: Rect,
}
/// Where a node's pinned children go: its box without its padding, in UI
/// units from its corner.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub min: Vec2,
    pub size: Vec2,
}
/// How a screen pushed on the [`Ui`]'s stack treats the screens below it
/// ([`Ui::push_screen_with_mode`]). Either way only the top screen takes
/// input; more modes may come, so a `match` needs a `_` arm.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::ScreenMode;
/// let mut ui = ponko::ui::Ui::default();
/// let root = ui.root().id();
/// ui.push_screen_with_mode(root, ScreenMode::Modal);
/// let dims = matches!(ui.screen_mode(root), Some(ScreenMode::Modal));
/// assert!(dims);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum ScreenMode {
    /// A menu, page or HUD-like screen: drawn as it is, no overlay. The
    /// default.
    #[default]
    Modeless,
    /// A dialog: draws a dim overlay over the screens below it, owns the
    /// pointer outside its own rectangle (a click there is swallowed) and is
    /// a dialog to assistive technology.
    Modal,
}

pub(super) struct Screen {
    pub root: UiId,
    pub modal: bool,
    pub(super) saved_focus: Option<UiId>,
}
/// Room for the caret after a text input's last letter, in layout units.
const CARET_ROOM: f32 = 3.0;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    /// The content of scroll areas.
    Scroll(super::flick::Pull),
    Bar(UiId, f32, f32),
    Text(UiId),
    /// A split's divider, held.
    Split(UiId),
    /// A draggable node pressed at a point, not yet moved far enough to drag.
    Item(UiId, Vec2),
    /// A floating window's title bar or edge, held.
    Window(UiId, super::window::Grab),
    /// A colour picker's square or strip, held.
    Color(UiId),
    /// A table's column edge, held: the table, the column, the pointer's
    /// x and the column's width when it was pressed.
    Column(UiId, usize, f32, f32),
}

/// What of a frame's input a [`Ui`] used: it pressed the focused button,
/// clicked something or closed a screen or pop-up.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct UiUsed {
    pub(crate) confirm: bool,
    pub(crate) cancel: bool,
    pub(crate) menu: bool,
    pub(crate) pointer: bool,
    pub(crate) secondary: bool,
    /// The on-screen keyboard is open: the controller's buttons are its own.
    pub(crate) typing: bool,
    /// What a listening key-binding field took.
    pub(crate) captured: Option<crate::actions::ButtonBinding>,
    /// Which gamepad buttons confirm, cancel and open menus.
    pub(crate) buttons: super::UiNavigation,
}

impl UiUsed {
    pub(crate) fn any(&self) -> bool {
        self.confirm
            || self.cancel
            || self.menu
            || self.pointer
            || self.secondary
            || self.typing
            || self.captured.is_some()
    }
}

/// The screen's UI: `ctx.ui`. An owned widget tree and screen stack: build
/// once, then mutate node properties. Draining events avoids callbacks
/// borrowing the game and UI together.
///
/// - **What lives here:** the retained widget tree with its screen stack,
///   focus and queued events; who has the pointer and the keyboard
///   ([`wants_pointer`](Self::wants_pointer),
///   [`wants_keyboard`](Self::wants_keyboard)); and the immediate widgets
///   for debug overlays, [`immediate`](Self::immediate).
/// - **When to call it:** build the tree in setup, then change text, values
///   and screens from any system. The engine lays it out and feeds it input
///   before the frame's systems, so [`events`](Self::events) queued this
///   frame are read in a frame or simulation system. Input a system feeds
///   (`ctx.input.feed`) reaches it before the next system runs. Immediate widgets are
///   drawn the frame they are called.
/// - **What it needs:** nothing to build and query (tests drive it with
///   [`frame`](Self::frame)); drawing needs a window. It borrows apart from
///   the world and the other services: read its events while playing
///   sounds or changing entities.
///
/// ```
/// use ponko::prelude::*;
/// let mut ui = ponko::ui::Ui::default();
/// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
/// let title = ui.label(root, "Paused").name("pause.title").id();
/// ui.push_modeless(root);
/// ui.frame(vec2(800.0,600.0), &ponko::ui::UiInput::default());
/// assert_eq!(ui.find("pause.title"), Some(title));
/// assert_eq!(ui.text(title), Some("Paused"));
/// assert_ne!(ui.rect(title), Some(Rect::default())); // laid out by `frame`
/// ```
pub struct Ui {
    pub(super) tree: Marked<TaffyTree<usize>>,
    /// Layout nodes of removed widgets that the layout still goes to, each
    /// after the one whose list it is in: see [`Ui::drop_layout`].
    leftovers: Vec<(NodeId, NodeId)>,
    /// Those of widgets that were moved out from under the one whose list
    /// they are in, in the same way.
    moved: Vec<(NodeId, NodeId)>,
    pub(super) nodes: Nodes,
    /// Ids of removed nodes whose slots are used next, under a new
    /// generation (see [`SLOT_BITS`]).
    free_ids: Vec<UiId>,
    pub(super) screens: Marked<Vec<Screen>>,
    /// The screens that belong to one player.
    pub(super) screen_players: Vec<(UiId, usize)>,
    /// What stays over something in the world.
    pub(super) pins: Marked<super::pin::Pins>,
    /// The HUD roots ([`Ui::show_hud`]), drawn below every screen, bottom first.
    pub(super) huds: Marked<Vec<UiId>>,
    /// Short messages, over every screen ([`Ui::toast`]).
    pub(super) toasts: Marked<super::toast::Toasts>,
    pub(super) visible: Vec<UiId>,
    /// The nodes that fade as one image ([`Ui::set_fade_as_group`]).
    pub(super) fade_groups: Marked<Vec<UiId>>,
    pub(super) events: super::events::UiEvents,
    /// The screens the player closed in this frame (each also sent a
    /// `ScreenPopped`), kept apart from `events`, which systems drain.
    closed: Vec<UiId>,
    /// IME composition ([`Ui::preedit`], [`Ui::ime_area`]).
    pub(super) ime: super::retained_ime::UiImeState,
    /// Which string tables the keyed nodes show ([`Ui::localize`]).
    pub(super) locale: super::retained_locale::UiLocaleState,
    pub(super) focus: Option<UiId>,
    pub(super) hovered: Option<UiId>,
    /// What a tool shows in a state it isn't in ([`Ui::show_state`]).
    pub(super) posed: Vec<(UiId, super::UiPose)>,
    pub(super) pressed: Option<UiId>,
    pub(super) drag: Option<Drag>,
    /// Content that goes on by itself.
    pub(super) flick: Option<super::flick::Flick>,
    /// The widget set's state: the open pop-up, the item being dragged, the
    /// key-binding field listening, the tooltip, the clock.
    pub(super) widgets: Marked<super::widgets::WidgetState>,
    /// The animations: the UI clock, playing tracks, screens going off.
    pub(super) motion: Marked<super::anim::Motion>,
    /// The on-screen keyboard.
    pub(super) typing: Marked<super::keyboard::Typing>,
    /// How keys and gamepads drive it ([`Ui::set_navigation`]).
    pub(super) navigation: super::UiNavigation,
    /// The keys held, and when they repeat.
    pub(super) key_repeat: super::navigation::KeyRepeat,
    /// The floating windows and their desks.
    pub(super) windows: Marked<super::window::Windows>,
    /// What it sounds like, and the sound to play now.
    pub(super) sounds: super::sounds::SoundState,
    /// The screens made from files.
    pub(super) files: super::file_tree::UiFiles,
    /// The colour pickers and colour buttons, and the recent colours.
    pub(super) pickers: Marked<super::color_picker::Pickers>,
    pub(super) scale: f32,
    /// `scale` is the game's times the player's.
    game_scale: f32,
    player_scale: f32,
    /// Physical pixels per window pixel where the tree is drawn (the
    /// window's scale factor; 1 for a world panel). Text is measured at
    /// the size it is drawn, in physical pixels, so glyph widths rounded
    /// to whole pixels add up the same in layout and drawing.
    pub(super) pixels: f32,
    pub(super) viewport: Vec2,
    /// The part of the viewport roots inside the safe area are laid out
    /// in ([`Ui::set_safe_area`]); `None`: the whole viewport.
    pub(super) safe_area: Option<Rect>,
    /// What the player uses, for the rules of files.
    pub(super) devices: super::file_when::Devices,
    /// The part of the viewport a pixel-art game with bars shows its picture
    /// in: every root is laid out inside. `None`: the whole viewport.
    pub(super) picture: Option<Rect>,
    pub(super) pointer: Vec2,
    /// The player has a touch screen: controls are a finger high.
    pub(super) touch_screen: bool,
    pub(super) measure: crate::text::Text,
    pub(super) external_fonts: bool,
    pub(super) consumed: bool,
    /// What of this frame's input pressed a button or closed something.
    pub(super) used: UiUsed,
    /// Requests from assistive technology, applied by the next [`Ui::frame`].
    pub(super) access_actions: Vec<super::UiAccessAction>,
    pub(super) theme: super::UiTheme,
    /// The named styles, and what each look is.
    pub(super) styles: Marked<super::theme_file::Styles>,
    /// The theme of the node that is added.
    pub(super) adding: u8,
    /// The fonts and images rich text names ([`Ui::set_inline_font`]).
    pub(super) rich_assets: Marked<super::rich::RichAssets>,
    /// Scratch space for laying out rich text.
    pub(super) rich_layout: super::rich::RichLayout,
    /// What [`Ui::set_text`] prints into, kept so that a text set every
    /// frame allocates nothing.
    printed: String,
    /// What the last layout was computed for, and how many ran.
    pub(super) layout_cache: super::retained_layout::LayoutCache,
    /// What need not be done again while nothing changes.
    pub(super) still: super::still::Still,
    /// What the nodes' kept drawing was drawn for, and how many were drawn
    /// again ([`Ui::node_redraws`]).
    pub(super) draw_cache: super::retained_draw::DrawCache,
    /// The named nodes ([`Ui::find`]).
    pub(super) names: std::collections::HashMap<String, UiId>,
    /// The immediate widgets (a panel, a label, a button drawn the frame
    /// they are called) and their style. Only the screen's UI (`ctx.ui`)
    /// shows them; a `d3::UiPanel`'s tree leaves it unused.
    pub immediate: super::UiImmediate,
    /// The inspector overlay is open.
    pub(crate) overlay_open: bool,
    /// The mouse is over the inspector overlay.
    pub(crate) overlay_has_pointer: bool,
    /// The inspector overlay is typing (one of its text fields has the
    /// focus).
    pub(crate) overlay_wants_keyboard: bool,
    /// Who the pointer's press this frame or still held belongs to
    /// ([`Ui::wants_pointer`]).
    pub(super) owner: PointerOwner,
    /// This frame's input moved the scroll wheel ([`Ui::wheel_consumed`]).
    pub(super) wheel_moved: bool,
    /// The pointer is over a world-space panel (`d3::UiPanel`) or presses
    /// one: set by the screen's UI after the panels' frame.
    pub(crate) panel_has_pointer: bool,
    /// A world-space panel's text field has the keyboard.
    pub(crate) panel_wants_keyboard: bool,
    /// The ray the mouse uses on world panels instead of the camera's through it.
    #[cfg(feature = "3d")]
    pub(crate) pointer_ray: Option<(glam::Vec3, glam::Vec3)>,
    /// A second pass in the same frame, for input a system fed.
    pub(super) same_frame: super::same_frame::SameFrame,
    /// The text input whose text is scrolled to its caret.
    scrolled_field: Option<UiId>,
}
/// Who a press of the pointer belongs to, from the moment it goes down
/// until it is let go: the UI when it went down on UI (a widget, a window,
/// an immediate widget, an open pop-up, a modal screen), the game when it
/// went down anywhere else. A drag keeps its owner wherever it goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PointerOwner {
    /// No press is held.
    #[default]
    Nobody,
    /// The press went down on the retained UI or an overlay.
    Ui,
    /// The press went down on an immediate widget.
    Immediate,
    /// The press went down on a panel in the 3D world.
    #[cfg(feature = "3d")]
    Panel,
    /// The press went down where no UI was: the game's, until let go.
    Game,
}

// SAFETY: the only part that isn't `Send`/`Sync` is taffy's `CompactLength`,
// which may hold an opaque `calc()` handle as a raw pointer. The engine
// never turns on taffy's `calc` feature or makes such values, so every
// length is plain numbers; the rest of `Ui` is owned data with no interior
// mutability. That lets a `Ui` live in a component (`UiPanel3D`).
unsafe impl Send for Ui {}
unsafe impl Sync for Ui {}
impl Default for Ui {
    fn default() -> Self {
        Self {
            tree: Marked::new(TaffyTree::new()),
            leftovers: Vec::new(),
            moved: Vec::new(),
            nodes: Default::default(),
            free_ids: Vec::new(),
            screens: Default::default(),
            screen_players: Vec::new(),
            pins: Default::default(),
            huds: Default::default(),
            toasts: Default::default(),
            visible: Vec::new(),
            fade_groups: Default::default(),
            events: Default::default(),
            closed: Vec::new(),
            ime: Default::default(),
            locale: Default::default(),
            focus: None,
            hovered: None,
            posed: Vec::new(),
            pressed: None,
            drag: None,
            flick: None,
            widgets: Default::default(),
            sounds: Default::default(),
            typing: Default::default(),
            motion: Default::default(),
            navigation: Default::default(),
            key_repeat: Default::default(),
            windows: Default::default(),
            files: Default::default(),
            pickers: Default::default(),
            scale: 1.0,
            game_scale: 1.0,
            player_scale: 1.0,
            pixels: 1.0,
            viewport: Vec2::ZERO,
            safe_area: None,
            devices: super::file_when::Devices::default(),
            picture: None,
            pointer: Vec2::ZERO,
            touch_screen: false,
            measure: crate::text::Text::new(),
            external_fonts: false,
            consumed: false,
            used: UiUsed::default(),
            access_actions: Vec::new(),
            theme: super::UiTheme::default(),
            styles: Default::default(),
            adding: 0,
            rich_assets: Default::default(),
            rich_layout: Default::default(),
            printed: String::new(),
            layout_cache: Default::default(),
            still: Default::default(),
            draw_cache: Default::default(),
            names: std::collections::HashMap::new(),
            immediate: super::UiImmediate::default(),
            overlay_open: false,
            overlay_has_pointer: false,
            overlay_wants_keyboard: false,
            owner: PointerOwner::default(),
            wheel_moved: false,
            panel_has_pointer: false,
            panel_wants_keyboard: false,
            #[cfg(feature = "3d")]
            pointer_ray: None,
            same_frame: Default::default(),
            scrolled_field: None,
        }
    }
}
/// Where a root is laid out: in the picture of a game with bars, else in the
/// whole viewport, and there in the safe area if it has to be.
fn area_of(picture: Option<Rect>, safe: Option<Rect>, viewport: Vec2) -> Rect {
    let whole = Rect {
        min: Vec2::ZERO,
        max: viewport,
    };
    let inside = |area: Rect, part: Rect| {
        let min = part.min.clamp(area.min, area.max);
        Rect {
            min,
            max: part.max.clamp(min, area.max),
        }
    };
    let area = picture.map_or(whole, |picture| inside(whole, picture));
    safe.map_or(area, |safe| inside(area, safe))
}

impl Ui {
    pub(super) fn node(&self, id: UiId) -> Option<&Node> {
        self.nodes.get(id.slot())?.as_ref().filter(|n| n.id == id)
    }
    pub(super) fn node_mut(&mut self, id: UiId) -> Option<&mut Node> {
        self.nodes.get_mut(id.slot()).filter(|n| n.id == id)
    }
    /// [`node_mut`](Self::node_mut) for what follows from the rest of the
    /// tree: it doesn't count as a change ([`Nodes`]).
    pub(super) fn node_quiet(&mut self, id: UiId) -> Option<&mut Node> {
        self.nodes.quiet(id.slot()).filter(|n| n.id == id)
    }
    /// Changes a node's paint with `f`, when that changes it.
    pub(super) fn repaint(&mut self, id: UiId, f: impl FnOnce(&mut UiPaint)) {
        if let Some(mut paint) = self.paint(id) {
            f(&mut paint);
            self.nodes.set(id, |n| &mut n.paint, paint);
        }
    }
    pub(super) fn paint_mut(&mut self, id: UiId) -> Option<&mut UiPaint> {
        Some(&mut self.node_mut(id)?.paint)
    }

    /// Add a detached node. Push it as a screen or use `add_child` instead.
    /// Its paint comes from the theme ([`Ui::set_theme`]). [`Ui::root`] and
    /// the other builders do the same in one expression.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ```
    pub fn add(&mut self, widget: UiWidget, layout: UiLayout) -> UiId {
        let id = match self.free_ids.pop() {
            Some(freed) => UiId(freed.0 + (1 << SLOT_BITS)),
            None => {
                assert!(
                    self.nodes.len() < SLOT_MASK,
                    "ponko: more than {SLOT_MASK} UI nodes; remove nodes you no longer show"
                );
                UiId(self.nodes.add_slot())
            }
        };
        let fit = (!layout.fit.is_none()).then(|| layout.clone());
        let turned = self.locale.numbers.rtl && !layout.fit.sides;
        let layout = self
            .tree
            .new_leaf_with_context(
                if turned {
                    super::layout::turned(layout.style)
                } else {
                    layout.style
                },
                id.slot(),
            )
            .expect("valid UI layout");
        let look = self.styles.quiet().find(super::theme_file::Which {
            theme: self.adding,
            style: super::theme_file::NONE,
            widget,
            base: super::theme_file::Base::Widget,
        });
        let paint = self.styles.look(look).paint;
        self.nodes.put(Node {
            id,
            widget,
            layout,
            parent: None,
            children: Vec::new(),
            text: String::new(),
            paint,
            own_background: false,
            own_color: false,
            enabled: true,
            clip_children: false,
            turn: 0.0,
            pivot: Vec2::splat(0.5),
            glides: 0.0,
            pointer_events: true,
            texture_state_tint: false,
            label_fit: None,
            label_vertical_center: false,
            italic: false,
            rect: Rect::default(),
            clip: Rect::default(),
            scroll: Vec2::ZERO,
            max_scroll: Vec2::ZERO,
            value: 0.0,
            caret: 0,
            anchor: 0,
            text_scroll: 0.0,
            access_name: String::new(),
            access_description: String::new(),
            access_live: super::UiLive::Off,
            name: String::new(),
            look,
            initial_focus: false,
            closes_screen: false,
            action: None,
            inside_safe_area: false,
            ime: true,
            preedit: String::new(),
            preedit_cursor: None,
            key: None,
            rich: None,
            extra: None,
            motion: Default::default(),
            measured: Default::default(),
            drawn: Default::default(),
            fit: None,
        });
        if let Some(layout) = fit {
            self.fit_layout(id, layout);
        }
        id
    }
    /// Add a child.
    ///
    /// # Panics
    ///
    /// If the parent was removed or belongs to another UI.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// let child = ui.add_child(root, ponko::ui::UiWidget::Label, ponko::ui::UiLayout::auto());
    /// ```
    pub fn add_child(&mut self, parent: UiId, widget: UiWidget, layout: UiLayout) -> UiId {
        let parent = self.made_parent(parent);
        let p = self
            .node(parent)
            .expect("UI parent is freed or absent; add a live parent in this UI first")
            .layout;
        let id = self.add_for(parent, widget, layout);
        let node = self.node_mut(id).unwrap();
        node.parent = Some(parent);
        let layout = node.layout;
        self.tree.add_child(p, layout).expect("valid UI child");
        self.node_mut(parent).unwrap().children.push(id);
        self.refit(id);
        id
    }
    /// A child panel that only holds others: it has nothing of the theme's
    /// `panel`, no background, picture, edge or padding.
    pub(super) fn add_bare(&mut self, parent: UiId, layout: UiLayout) -> UiId {
        let id = self.add_child(parent, UiWidget::Panel, layout);
        let look = self.node(id).expect("added just above").look;
        let which = super::theme_file::Which {
            base: super::theme_file::Base::Bare,
            ..self.styles.which(look)
        };
        let look = self.styles.quiet().find(which);
        let paint = self.styles.look(look).paint;
        let node = self.node_mut(id).expect("added just above");
        (node.look, node.paint) = (look, paint);
        id
    }
    /// [`add`](Self::add) for something that belongs to node `owner`: it has the
    /// theme of its screen.
    pub(super) fn add_for(&mut self, owner: UiId, widget: UiWidget, layout: UiLayout) -> UiId {
        self.adding = self.node(owner).map_or(0, |n| self.styles.which(n.look).theme);
        let id = self.add(widget, layout);
        self.adding = 0;
        id
    }
    /// Remove a subtree. Stale IDs stay invalid; removing a screen drops it.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.remove(id);
    /// assert!(ui.rect(id).is_none());
    /// ```
    pub fn remove(&mut self, id: UiId) {
        while let Some(child) = self.node(id).and_then(|n| n.children.last().copied()) {
            self.remove(child);
        }
        if let Some(n) = self.node(id).is_some().then(|| self.nodes.take(id.slot())).flatten() {
            if (id.0 >> SLOT_BITS) + 1 < LAST_GENERATION {
                self.free_ids.push(id);
            }
            if let Some(parent) = n.parent.and_then(|p| self.node_mut(p)) {
                parent.children.retain(|&c| c != id);
            }
            self.drop_layout(n.layout);
            if self.names.get(&n.name) == Some(&id) {
                self.names.remove(&n.name);
            }
        }
        self.screens.retain(|s| s.root != id);
        self.huds.retain(|&h| h != id);
        self.visible.retain(|&n| n != id);
        if self.drag.is_some_and(|d| match d {
            Drag::Scroll(pull) => pull.areas.contains(&Some(id)),
            Drag::Bar(n, _, _)
            | Drag::Text(n)
            | Drag::Split(n)
            | Drag::Item(n, _)
            | Drag::Window(n, _)
            | Drag::Color(n)
            | Drag::Column(n, ..) => n == id,
        }) {
            self.drag = None;
        }
        if self.focus == Some(id) {
            self.focus = None;
        }
        if self.pressed == Some(id) {
            self.pressed = None;
            self.drag = None;
        }
        self.events.forget(id);
        self.widget_removed(id);
        self.window_removed(id);
        self.picker_removed(id);
        self.motion_removed(id);
        if self.typing.field == Some(id) {
            self.typing.field = None;
        }
    }
    /// Replace the node's layout (flex, grid, absolute positioning and
    /// constraints). [`Ui::node_layout`] reads it back.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.set_layout(id, ponko::ui::UiLayout::fixed(100.0, 40.0));
    /// ```
    pub fn set_layout(&mut self, id: UiId, mut layout: UiLayout) {
        // The room of its style, unless it says its own.
        if let Some(padding) = self.node(id).and_then(|n| self.styles.look(n.look).padding)
            && layout.style.padding == taffy::Rect::zero()
            && !layout.fit.bare
        {
            layout.style.padding = super::theme_file::room(padding);
        }
        self.fit_layout(id, layout);
        self.refit_children(id);
    }
    /// The node's current layout, or `None` for a removed node.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let id = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::fill());
    /// assert_eq!(ui.node_layout(id), Some(ponko::ui::UiLayout::fill()));
    /// ```
    pub fn node_layout(&self, id: UiId) -> Option<UiLayout> {
        let n = self.node(id)?;
        if let Some(layout) = &n.fit {
            return Some((**layout).clone());
        }
        let style = self.tree.style(n.layout).ok()?;
        Some(UiLayout::unstable_custom(Self::as_given(style)))
    }
    /// Replace visual style.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.set_paint(id, ponko::ui::UiPaint::default());
    /// ```
    pub fn set_paint(&mut self, id: UiId, paint: UiPaint) {
        let look = self.node(id).map(|n| self.styles.look(n.look).paint.color);
        let own_color = self.node(id).is_some_and(|n| n.own_color) || look.is_some_and(|c| c != paint.color);
        self.nodes.set(id, |n| &mut n.paint, paint);
        self.nodes.set(id, |n| &mut n.own_background, true);
        self.nodes.set(id, |n| &mut n.own_color, own_color);
    }
    /// Sets the text of a label, a button or an input: a string, a number,
    /// anything that can be printed. A text that is made of parts is
    /// `format_args!(..)`: written straight into the node, it allocates
    /// nothing, so a HUD can set it every frame. The same text again
    /// changes nothing.
    ///
    /// An input leaves control characters out. A node that held a string
    /// table key ([`Ui::set_text_key`]) lets go of it.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Label, ponko::ui::UiLayout::auto());
    /// ui.set_text(id, "Shop"); assert_eq!(ui.text(id), Some("Shop"));
    /// let (health, most) = (3, 5);
    /// ui.set_text(id, format_args!("Health {health} / {most}"));
    /// assert_eq!(ui.text(id), Some("Health 3 / 5"));
    /// ```
    pub fn set_text(&mut self, id: UiId, text: impl std::fmt::Display) {
        let mut printed = std::mem::take(&mut self.printed);
        crate::text::print_into(&mut printed, text);
        self.put_text(id, &printed);
        self.printed = printed;
    }

    fn put_text(&mut self, id: UiId, text: &str) {
        let shows = |n: &Node| n.key.is_none() && n.text == text && [n.caret, n.anchor] == [text.len(); 2];
        if self.node(id).is_none_or(shows) {
            return;
        }
        if let Some(n) = self.node_mut(id) {
            n.key = None;
            n.put_text(text);
        }
        self.parse_rich_node(id);
    }
    /// Read text, or `None` for a stale ID.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Label, ponko::ui::UiLayout::auto());
    /// assert_eq!(ui.text(id), Some(""));
    /// ```
    pub fn text(&self, id: UiId) -> Option<&str> {
        Some(&self.node(id)?.text)
    }
    /// Enable/disable a node and all descendant interaction.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Button, ponko::ui::UiLayout::auto());
    /// ui.set_enabled(id, false);
    /// ```
    pub fn set_enabled(&mut self, id: UiId, enabled: bool) {
        self.nodes.set(id, |n| &mut n.enabled, enabled);
    }
    /// Clip descendants to this node's rectangle for drawing and hit tests.
    /// Scroll widgets already clip their descendants.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = Ui::default();
    /// let panel = ui.root().id();
    /// ui.set_clip_children(panel, true);
    /// ```
    pub fn set_clip_children(&mut self, id: UiId, clip: bool) {
        self.nodes.set(id, |n| &mut n.clip_children, clip);
    }

    /// Turns the node, and everything in it, around its
    /// [`pivot`](Self::set_pivot) by `angle` radians, clockwise: a card in a
    /// hand, a name along a road on a map, a dial's hand. It is clicked where
    /// it is drawn; its place in the layout stays, so what is around it makes
    /// no room. Turned, it draws past its own box, but not past the scroll
    /// area it is in. What a turned node clips is cut at the upright box
    /// around it. [`UiTween::rotation`](super::UiTween::rotation) turns it
    /// slowly.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let map = ui.root().id();
    /// let river = ui.label(map, "River").rotated(0.4).id();
    /// assert_eq!(ui.rotation(river), 0.4);
    /// ui.set_rotation(river, 0.0);
    /// ```
    pub fn set_rotation(&mut self, id: UiId, angle: f32) {
        let angle = if angle.is_finite() { angle } else { 0.0 };
        self.nodes.set(id, |n| &mut n.turn, angle);
    }

    /// How far the node is drawn turned, in radians
    /// ([`Ui::set_rotation`]).
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert_eq!(ui.rotation(root), 0.0);
    /// ```
    #[must_use]
    pub fn rotation(&self, id: UiId) -> f32 {
        self.node(id).map_or(0.0, |n| n.turn)
    }

    /// What the node is turned and scaled around, from `(0, 0)` at its top
    /// left to `(1, 1)` at its bottom right: its middle, `(0.5, 0.5)`, by
    /// default. It can be outside: `(0.5, 1.2)` is a card held below its
    /// edge.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let card = ui.root().id();
    /// assert_eq!(ui.pivot(card), vec2(0.5, 0.5));
    /// ui.set_pivot(card, vec2(0.5, 1.2));
    /// ```
    pub fn set_pivot(&mut self, id: UiId, pivot: Vec2) {
        let pivot = if pivot.is_finite() { pivot } else { Vec2::splat(0.5) };
        self.nodes.set(id, |n| &mut n.pivot, pivot);
    }

    /// What the node is turned and scaled around ([`Ui::set_pivot`]).
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let card = ui.root().id();
    /// assert_eq!(ui.pivot(card), ponko::prelude::vec2(0.5, 0.5));
    /// ```
    #[must_use]
    pub fn pivot(&self, id: UiId) -> Vec2 {
        self.node(id).map_or(Vec2::splat(0.5), |n| n.pivot)
    }

    /// Shows another picture on an image, or behind any other node: the front
    /// of a card, a frame of a sheet.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ui: &mut ponko::ui::Ui, card: ponko::ui::UiId, cards: SpriteSheet) {
    /// ui.set_image(card, cards.image(7));
    /// # }
    /// ```
    pub fn set_image(&mut self, id: UiId, image: impl Into<super::UiImage>) {
        let image = Some(image.into());
        self.nodes.set(id, |n| &mut n.paint.texture, image);
    }

    /// Set whether this node participates in pointer hit tests. Its children
    /// and keyboard interaction still work when pointer events pass through.
    ///
    /// A label, a picture or a panel inside a button needs no
    /// `pointer_events(false)`: a press on it is a press on the button. It is
    /// for what lies over other things and is not part of them.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = Ui::default();
    /// let panel = ui.root().id();
    /// ui.set_pointer_events(panel, false);
    /// ```
    pub fn set_pointer_events(&mut self, id: UiId, enabled: bool) {
        self.nodes.set(id, |n| &mut n.pointer_events, enabled);
    }

    /// Multiply a node's texture tint by its animated background color
    /// for its current state. Off by default.
    pub fn set_texture_state_tint(&mut self, id: UiId, enabled: bool) {
        self.nodes.set(id, |n| &mut n.texture_state_tint, enabled);
    }

    /// Allow a plain label to shrink its text to fit its content box.
    /// `min_size` is the smallest permitted font size in logical units.
    /// `None` or a nonpositive or non-finite minimum disables fitting.
    pub fn set_label_fit(&mut self, id: UiId, min_size: Option<f32>) {
        let min_size = min_size.filter(|size| size.is_finite() && *size > 0.0);
        self.nodes.set(id, |n| &mut n.label_fit, min_size);
    }

    /// Center a plain label's text vertically in its content box.
    pub fn set_label_vertical_center(&mut self, id: UiId, centered: bool) {
        self.nodes.set(id, |n| &mut n.label_vertical_center, centered);
    }

    /// Shows the node's text in italics: its font slanted to the right
    /// (12 degrees from the baseline, or the angle set with
    /// [`Graphics::set_italic_slant_degrees`](crate::gfx::Graphics::set_italic_slant_degrees)), for
    /// a font that comes without an italic face. Any node with text takes it: a label, a
    /// button's caption, a toggle, a text input. The text measures a
    /// little wider than upright, for the lean of its last letter.
    ///
    /// With an italic font file, set it as the node's font instead. In
    /// rich text ([`Ui::set_rich`]) `[i]…[/i]` makes a part italic; on a
    /// rich node this makes every run italic, and runs in the font named
    /// `italic` ([`Ui::set_inline_font`]) are left as they are.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::row(30.0)).id();
    /// let upright = ui.label(root, "Sold out").id();
    /// let note = ui.label(root, "Sold out").id();
    /// ui.set_italic(note, true);
    /// assert!(ui.is_italic(note));
    /// ui.show_hud(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// assert!(ui.rect(note).unwrap().size().x > ui.rect(upright).unwrap().size().x);
    /// ```
    pub fn set_italic(&mut self, id: UiId, on: bool) {
        self.nodes.set(id, |n| &mut n.italic, on);
    }

    /// Whether the node's text is shown in italics ([`Ui::set_italic`]).
    #[must_use]
    pub fn is_italic(&self, id: UiId) -> bool {
        self.node(id).is_some_and(|n| n.italic)
    }

    /// Slider value (0..1), or toggle value (zero/off, one/on).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Slider, ponko::ui::UiLayout::auto());
    /// ui.set_value(id, 0.5); assert_eq!(ui.value(id), Some(0.5));
    /// ```
    pub fn set_value(&mut self, id: UiId, value: f32) {
        let value = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        self.nodes.set(id, |n| &mut n.value, value);
    }
    /// Read the current slider/toggle value.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Toggle, ponko::ui::UiLayout::auto());
    /// assert_eq!(ui.value(id), Some(0.0));
    /// ```
    pub fn value(&self, id: UiId) -> Option<f32> {
        Some(self.node(id)?.value)
    }
    /// Set scroll offset in unscaled layout units; clamped during layout.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Scroll, ponko::ui::UiLayout::auto());
    /// ui.set_scroll(id, vec2(0.0,40.0));
    /// ```
    pub fn set_scroll(&mut self, id: UiId, offset: Vec2) {
        self.nodes.set(id, |n| &mut n.scroll, offset.max(Vec2::ZERO));
    }
    /// Current clamped offset, after layout.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Scroll, ponko::ui::UiLayout::auto());
    /// assert_eq!(ui.scroll(id), Some(Vec2::ZERO));
    /// ```
    pub fn scroll(&self, id: UiId) -> Option<Vec2> {
        Some(self.node(id)?.scroll)
    }
    /// Push a detached root as the new top screen, in `mode`: only the top
    /// screen is interactive, and a [`ScreenMode::Modal`] one also draws a
    /// dim overlay below itself, owns the pointer outside its rectangle and
    /// is a dialog to assistive technology. A detached root that has a
    /// parent, is already on the stack or is shown as a [HUD](Self::show_hud)
    /// panics.
    ///
    /// # Panics
    ///
    /// If `root` has a parent (or was removed), is already a screen, or is
    /// shown as a [HUD](Self::show_hud).
    ///
    /// The screen opens with its [initial focus](Self::set_initial_focus)
    /// (the builder's [`focused`](super::UiBuilder::focused)) focused, every
    /// time it is pushed; without one, nothing is focused until Tab, an
    /// arrow key or [`set_focus`](Self::set_focus).
    ///
    /// [`push_modal`](Self::push_modal) and
    /// [`push_modeless`](Self::push_modeless) say the same in fewer words.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{ScreenMode, UiLayout, UiWidget};
    /// let mut ui = ponko::ui::Ui::default();
    /// let menu = ui.add(UiWidget::Panel, UiLayout::fill());
    /// let dialog = ui.add(UiWidget::Panel, UiLayout::centered(300.0, 120.0));
    /// ui.push_screen_with_mode(menu, ScreenMode::Modeless);
    /// ui.push_screen_with_mode(dialog, ScreenMode::Modal);
    /// assert_eq!(ui.screen_mode(dialog), Some(ScreenMode::Modal));
    /// assert_eq!(ui.screen_mode(menu), Some(ScreenMode::Modeless));
    /// ```
    pub fn push_screen_with_mode(&mut self, root: UiId, mode: ScreenMode) {
        assert!(
            self.node(root).is_some_and(|n| n.parent.is_none()),
            "UI screen must be a detached root; add a root node or detach it before pushing"
        );
        assert!(
            !self.screens.iter().any(|s| s.root == root),
            "UI screen already on stack; pop it before pushing again"
        );
        assert!(
            !self.huds.contains(&root),
            "UI screen is shown as a HUD; hide the HUD before pushing it"
        );
        self.screens.push(Screen {
            root,
            modal: mode == ScreenMode::Modal,
            saved_focus: self.focus.take(),
        });
        self.pressed = None;
        self.drag = None;
        self.hovered = None;
        self.focus = self.initial_focus_in(root);
        self.screen_entered(root);
    }
    /// Push `root` as a [modal](ScreenMode::Modal) screen: a dialog that
    /// dims what is below it and keeps the input to itself. Short for
    /// [`push_screen_with_mode`](Self::push_screen_with_mode)`(root, ScreenMode::Modal)`.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.push_modal(root);
    /// assert_eq!(ui.screen_mode(root), Some(ponko::ui::ScreenMode::Modal));
    /// ```
    pub fn push_modal(&mut self, root: UiId) {
        self.push_screen_with_mode(root, ScreenMode::Modal);
    }
    /// Push `root` as a [modeless](ScreenMode::Modeless) screen: a menu or
    /// page drawn as it is, with no overlay. Short for
    /// [`push_screen_with_mode`](Self::push_screen_with_mode)`(root, ScreenMode::Modeless)`.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.push_modeless(root);
    /// assert_eq!(ui.top_screen(), Some(root));
    /// ```
    pub fn push_modeless(&mut self, root: UiId) {
        self.push_screen_with_mode(root, ScreenMode::Modeless);
    }
    /// The mode `root` was pushed with, or `None` when it is not on the
    /// screen stack.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// assert_eq!(ui.screen_mode(root), None);
    /// ui.push_modeless(root);
    /// assert_eq!(ui.screen_mode(root), Some(ponko::ui::ScreenMode::Modeless));
    /// ```
    pub fn screen_mode(&self, root: UiId) -> Option<ScreenMode> {
        let screen = self.screens.iter().find(|s| s.root == root)?;
        Some(if screen.modal {
            ScreenMode::Modal
        } else {
            ScreenMode::Modeless
        })
    }
    /// The first node under `root`, depth-first, marked as its screen's
    /// initial focus that can take the focus now.
    fn initial_focus_in(&self, root: UiId) -> Option<UiId> {
        let n = self.node(root)?;
        if n.initial_focus && self.can_focus(root) {
            return Some(root);
        }
        n.children.iter().find_map(|&child| self.initial_focus_in(child))
    }
    /// Moves the keyboard and gamepad focus to `id`, as Tab or a click
    /// would: Enter (or a gamepad's South button) then activates it. Returns
    /// whether it took. A button, text input, toggle, slider and the like can
    /// have the focus, while it is enabled, [shown](Self::is_shown) and on
    /// the top screen. For any other node, such as a row or what
    /// [`add_file`](Self::add_file) made, the focus goes to the node in it that
    /// a file or [`set_initial_focus`](Self::set_initial_focus) marks, or else
    /// to the first that can have it. With none in it the focus stays as it is
    /// and this returns `false`. A node with no size after the next layout
    /// loses it again.
    ///
    /// For the node a screen should open on every time it is pushed, mark it
    /// instead ([`set_initial_focus`](Self::set_initial_focus), or the
    /// builder's [`focused`](super::UiBuilder::focused)).
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{UiInput, UiLayout};
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let play = ui.button(root, "Play").layout(UiLayout::row(40.0)).id();
    /// let quit = ui.button(root, "Quit").layout(UiLayout::row(40.0)).id();
    /// ui.push_modeless(root);
    /// assert!(ui.set_focus(quit));
    /// ui.frame(vec2(800.0, 600.0), &UiInput { confirm: true, ..Default::default() });
    /// assert_eq!(ui.events().filter_map(ponko::ui::UiEvent::clicked).last(), Some(quit));
    /// assert!(ui.set_focus(root));
    /// assert_eq!(ui.focus(), Some(play), "the first in it");
    /// ```
    pub fn set_focus(&mut self, id: UiId) -> bool {
        let to = if self.can_focus(id) {
            Some(id)
        } else {
            self.initial_focus_in(id).or_else(|| self.first_focus_in(id))
        };
        if to.is_some() {
            self.focus = to;
        }
        to.is_some()
    }
    /// The first node under `root`, depth-first, that can take the focus now.
    fn first_focus_in(&self, root: UiId) -> Option<UiId> {
        if self.can_focus(root) {
            return Some(root);
        }
        let children = &self.node(root)?.children;
        children.iter().find_map(|&child| self.first_focus_in(child))
    }
    /// Takes the focus away: no node has it until Tab, an arrow key, a click
    /// or [`set_focus`](Self::set_focus).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let ok = ui.button(root, "OK").focused().id();
    /// ui.push_modeless(root);
    /// assert_eq!(ui.focus(), Some(ok));
    /// ui.clear_focus();
    /// assert_eq!(ui.focus(), None);
    /// ```
    pub fn clear_focus(&mut self) {
        self.focus = None;
    }
    /// Marks `id` as the node its screen opens on (or unmarks it): every
    /// [push](Self::push_screen_with_mode) of the screen focuses it, so a
    /// keyboard or gamepad player can press Enter at once, and a menu that
    /// is opened again starts on it again. If several nodes of a screen are
    /// marked, the first one (depth-first) that can take the focus wins. The
    /// builder's [`focused`](super::UiBuilder::focused) does the same.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").id();
    /// ui.set_initial_focus(play, true);
    /// assert!(ui.is_initial_focus(play));
    /// ui.push_modeless(root);
    /// assert_eq!(ui.focus(), Some(play));
    /// ```
    pub fn set_initial_focus(&mut self, id: UiId, on: bool) {
        self.nodes.set(id, |n| &mut n.initial_focus, on);
    }
    /// Whether `id` is marked as the node its screen opens on
    /// ([`set_initial_focus`](Self::set_initial_focus)).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").focused().id();
    /// assert!(ui.is_initial_focus(play));
    /// assert!(!ui.is_initial_focus(root));
    /// ```
    pub fn is_initial_focus(&self, id: UiId) -> bool {
        self.node(id).is_some_and(|n| n.initial_focus)
    }
    /// Makes pressing button `id` also close its screen (or stops it): a
    /// Back, Cancel, Close or Resume button. A click or Enter on it sends
    /// its [`Clicked`](UiEvent::Clicked) and then pops its screen as
    /// Escape would, with a [`ScreenPopped`](UiEvent::ScreenPopped), so a
    /// game that handles Escape handles the button too. Only while its
    /// screen is the top one, as only that one takes input. The builder's
    /// [`closes_screen`](super::UiBuilder::closes_screen) does the same.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{UiEvent, UiInput};
    /// let mut ui = ponko::ui::Ui::default();
    /// let dialog = ui.root().id();
    /// let back = ui.button(dialog, "Back").focused().id();
    /// ui.set_closes_screen(back, true);
    /// assert!(ui.closes_screen(back));
    /// ui.push_modal(dialog);
    /// ui.frame(vec2(800.0, 600.0), &UiInput { confirm: true, ..Default::default() });
    /// let events: Vec<UiEvent> = ui.events().collect();
    /// assert_eq!(events, [UiEvent::Clicked(back), UiEvent::ScreenPopped(dialog)]);
    /// assert!(!ui.is_screen(dialog));
    /// ```
    pub fn set_closes_screen(&mut self, id: UiId, on: bool) {
        self.nodes.set(id, |n| &mut n.closes_screen, on);
    }
    /// Whether pressing `id` closes its screen
    /// ([`set_closes_screen`](Self::set_closes_screen)).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let ok = ui.button(root, "OK").id();
    /// assert!(!ui.closes_screen(ok));
    /// ```
    pub fn closes_screen(&self, id: UiId) -> bool {
        self.node(id).is_some_and(|n| n.closes_screen)
    }
    /// Lays out root `id` (a screen or a HUD) inside the safe area, the
    /// part of the window a phone's notch, home bar and rounded corners
    /// leave ([`ctx.window.safe_area`](crate::window::WindowService::safe_area)), instead of
    /// the whole window: its sizes, fractions, anchors and `auto` margins
    /// count from the safe area's edges. Off by default, so a background
    /// still fills the screen; put the buttons and the HUD in it. Only
    /// roots move; a child follows its root. The builder's
    /// [`inside_safe_area`](super::UiBuilder::inside_safe_area) does the same.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{UiInput, UiLayout};
    /// let mut ui = ponko::ui::Ui::default();
    /// let hud = ui.root().layout(UiLayout::fill()).id();
    /// ui.set_inside_safe_area(hud, true);
    /// ui.show_hud(hud);
    /// // A notch 47 wide on the left, a home bar 21 tall below.
    /// ui.set_safe_area(Some(Rect::new(47.0, 0.0, 753.0, 379.0)));
    /// ui.frame(vec2(800.0, 400.0), &UiInput::default());
    /// assert_eq!(ui.rect(hud), Some(Rect::new(47.0, 0.0, 753.0, 379.0)));
    /// ```
    pub fn set_inside_safe_area(&mut self, id: UiId, on: bool) {
        if let Some(n) = self.node_mut(id)
            && n.inside_safe_area != on
        {
            n.inside_safe_area = on;
            let layout = n.layout;
            let _ = self.tree.mark_dirty(layout);
            self.refit(id);
            self.refit_children(id);
        }
    }
    /// Whether root `id` is laid out inside the safe area
    /// ([`set_inside_safe_area`](Self::set_inside_safe_area)).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert!(!ui.inside_safe_area(root));
    /// ```
    pub fn inside_safe_area(&self, id: UiId) -> bool {
        self.node(id).is_some_and(|n| n.inside_safe_area)
    }
    /// Says whether the player has a touch screen: controls whose layout
    /// sets no height are then 44 units high instead of 32
    /// ([`UiTheme::control_height`](super::UiTheme::control_height)). The
    /// engine sets it for its own tree every frame; set it on a tree you lay
    /// out yourself, to see a menu as a phone shows it.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.set_touch_screen(true);
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// let play = ui.button(root, "Play").id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// assert_eq!(ui.rect(play).unwrap().size().y, 44.0);
    /// ```
    pub fn set_touch_screen(&mut self, on: bool) {
        self.touch_screen = on;
    }
    /// The least height of a control, in UI units.
    pub(super) fn control_height(&self) -> f32 {
        let auto = if self.touch_screen { 44.0 } else { 32.0 };
        self.theme.control_height.map_or(auto, |h| h.max(0.0))
    }
    /// The part of the viewport, in its pixels, that roots
    /// [inside the safe area](Self::set_inside_safe_area) are laid out in;
    /// `None` (the default) for the whole viewport. The engine sets it
    /// from [`ctx.window.safe_area`](crate::window::WindowService::safe_area) every frame; a
    /// `Ui` of the game's own (a world panel's) sets it itself.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.set_safe_area(Some(Rect::new(0.0, 30.0, 800.0, 570.0)));
    /// assert_eq!(ui.safe_area(), Some(Rect::new(0.0, 30.0, 800.0, 570.0)));
    /// ```
    pub fn set_safe_area(&mut self, area: Option<Rect>) {
        self.safe_area = area.filter(|r| r.min.is_finite() && r.max.is_finite());
    }
    /// The safe area roots are laid out in ([`set_safe_area`](Self::set_safe_area)).
    pub fn safe_area(&self) -> Option<Rect> {
        self.safe_area
    }
    /// The part of the viewport root `root` is laid out in: the safe area
    /// (inside the viewport) for a root inside it, else the viewport.
    fn root_area(&self, root: UiId, viewport: Vec2) -> Rect {
        let safe = self
            .safe_area
            .filter(|_| self.inside_safe_area(root) && !self.bleeds(root));
        area_of(self.picture, safe, viewport)
    }
    /// The part of the window that the game's picture covers.
    pub(super) fn window_area(&self) -> Vec2 {
        self.area(None).size()
    }
    /// The part of the window that the picture covers and `safe` leaves.
    pub(super) fn area(&self, safe: Option<Rect>) -> Rect {
        area_of(self.picture, safe, self.viewport)
    }
    /// Whether `id` may take the focus now, before layout gives it a size.
    pub(super) fn can_focus(&self, id: UiId) -> bool {
        self.interactive(id) && self.is_shown(id) && self.node(id).is_some_and(|n| self.takes_focus(n))
    }
    /// Shows the tree under a detached `root` as a HUD: display-only UI,
    /// such as a score or a health bar, drawn below every screen and kept
    /// up while screens open and close above it. Escape (or a gamepad's
    /// East button) never closes it, its nodes never take the pointer or the
    /// focus, and it doesn't make [`wants_pointer`](Self::wants_pointer) or
    /// [`wants_keyboard`](Self::wants_keyboard) true, so the game keeps its
    /// keys. Anything the player clicks belongs on a screen
    /// ([`push_modeless`](Self::push_modeless)). Several HUDs are drawn in the
    /// order they were shown; showing one again changes nothing.
    ///
    /// A HUD lies over the game, so a HUD root laid out to fill the window
    /// ([`UiLayout::fill`], padding allowed) draws no background and no
    /// edge of its own unless a background was given to it: with the builder's
    /// [`background`](super::UiBuilder::background) (any color, the theme's
    /// [`panel`](super::UiTheme::panel) included), [`set_paint`](Self::set_paint)
    /// or a background tween. A picture the theme has for panels isn't drawn
    /// either, one of its own is, and its children draw as usual. A
    /// smaller HUD root (a box in a corner) and every screen keep the theme's
    /// panel.
    ///
    /// # Panics
    ///
    /// Like [`push_screen_with_mode`](Self::push_screen_with_mode), for a node
    /// with a parent, or one on the screen stack.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{UiInput, UiLayout};
    /// let mut ui = ponko::ui::Ui::default();
    /// let hud = ui.root().layout(UiLayout::fill().padding(16.0)).id();
    /// let coins = ui.label(hud, "Coins: 0").id();
    /// ui.show_hud(hud);
    /// assert!(ui.is_shown(coins) && !ui.wants_keyboard());
    /// ui.frame(vec2(800.0, 600.0), &UiInput { cancel: true, ..Default::default() });
    /// assert!(ui.is_shown(coins), "Escape leaves a HUD up");
    /// ```
    pub fn show_hud(&mut self, root: UiId) {
        assert!(
            self.node(root).is_some_and(|n| n.parent.is_none()),
            "UI HUD must be a detached root; add a root node or detach it first"
        );
        assert!(
            !self.is_screen(root),
            "UI HUD is already a screen; pop it before showing it as a HUD"
        );
        if !self.huds.contains(&root) {
            self.huds.push(root);
            // Its fill may change with it (see above): no fade to it.
            self.restart_state(root);
        }
        // A screen still going off stops going: it is the HUD now.
        self.screen_shown_as_hud(root);
    }
    /// Takes a HUD ([`show_hud`](Self::show_hud)) off the screen. Its nodes
    /// stay, so it can be shown again. Does nothing for a node that isn't a
    /// HUD.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let hud = ui.root().id();
    /// ui.show_hud(hud);
    /// ui.hide_hud(hud);
    /// assert!(!ui.is_hud(hud) && !ui.is_shown(hud));
    /// ```
    pub fn hide_hud(&mut self, root: UiId) {
        if self.huds.contains(&root) {
            self.huds.retain(|&h| h != root);
            self.restart_state(root);
        }
    }
    /// Whether `id` is a HUD's root ([`show_hud`](Self::show_hud)) right now.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let hud = ui.root().id();
    /// assert!(!ui.is_hud(hud));
    /// ui.show_hud(hud);
    /// assert!(ui.is_hud(hud));
    /// ```
    pub fn is_hud(&self, id: UiId) -> bool {
        self.huds.contains(&id)
    }
    /// Whether node `n` is a HUD root that lets the game show through: one
    /// laid out to fill its area ([`UiLayout::fill`]) whose background
    /// nobody set ([`show_hud`](Self::show_hud) has the rule).
    pub(super) fn clear_hud_backdrop(&self, n: &Node) -> bool {
        n.parent.is_none()
            && !n.own_background
            && n.paint.texture == self.styles.look(n.look).paint.texture
            && self.huds.contains(&n.id)
            && self.tree.style(n.layout).is_ok_and(|style| {
                style.size.width == Dimension::percent(1.0) && style.size.height == Dimension::percent(1.0)
            })
    }
    /// Whether node `n` is the root of a menu that lies over another one: the
    /// theme's panel, a little see-through, is solid there, so that the words
    /// of two menus don't mix.
    pub(super) fn over_a_menu(&self, n: &Node) -> bool {
        n.parent.is_none()
            && !n.own_background
            && n.paint.background.a > 0.8
            && self.screens.iter().skip(1).any(|s| s.root == n.id)
    }
    /// Pop a screen, restoring the previous focus. Nodes remain reusable.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.push_modal(root); assert_eq!(ui.pop_screen(), Some(root));
    /// ```
    pub fn pop_screen(&mut self) -> Option<UiId> {
        let screen = self.screens.pop()?;
        self.consumed = true;
        self.focus = screen.saved_focus.filter(|&id| self.interactive(id));
        self.pressed = None;
        self.drag = None;
        self.hovered = None;
        self.screen_left(screen.root, screen.modal);
        Some(screen.root)
    }
    /// Puts screen `root` on top of the others that are up, as if it had been
    /// pushed last.
    pub(crate) fn raise_screen(&mut self, root: UiId) {
        let Some(at) = self.screens.iter().position(|s| s.root == root) else {
            return;
        };
        if at + 1 == self.screens.len() {
            return;
        }
        let mut screen = self.screens.remove(at);
        self.screens[at].saved_focus = std::mem::replace(&mut screen.saved_focus, self.focus.take());
        self.screens.push(screen);
        self.pressed = None;
        self.drag = None;
        self.hovered = None;
        self.focus = self.initial_focus_in(root);
    }
    /// Takes screen `root` out of the stack, wherever in it it is.
    pub(super) fn take_out_screen(&mut self, root: UiId) {
        let Some(at) = self.screens.iter().position(|s| s.root == root) else {
            return;
        };
        if at + 1 == self.screens.len() {
            self.pop_screen();
            return;
        }
        let gone = self.screens.remove(at);
        // The one above it gives the focus back to what had it before this.
        self.screens[at].saved_focus = gone.saved_focus;
        self.screen_left(root, gone.modal);
        if let Some(going) = self.motion.exiting.iter_mut().find(|e| e.root == root) {
            going.depth = at;
        }
    }
    /// The node's parent, or `None` for a detached root and for stale IDs.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// let child = ui.add_child(root, ponko::ui::UiWidget::Label, ponko::ui::UiLayout::auto());
    /// assert_eq!(ui.parent(child), Some(root));
    /// assert_eq!(ui.parent(root), None);
    /// ```
    pub fn parent(&self, id: UiId) -> Option<UiId> {
        self.node(id)?.parent
    }
    /// What is in the node, in the order it is laid out; nothing for stale
    /// IDs.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let bag = ui.root().id();
    /// let gem = ui.label(bag, "Gem").id();
    /// assert_eq!(ui.children(bag), [gem]);
    /// ```
    #[must_use]
    pub fn children(&self, id: UiId) -> &[UiId] {
        self.node(id).map_or(&[], |n| &n.children)
    }
    /// Whether `id` is on the screen stack right now.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// assert!(!ui.is_screen(root));
    /// ui.push_modeless(root);
    /// assert!(ui.is_screen(root));
    /// ```
    pub fn is_screen(&self, id: UiId) -> bool {
        self.screens.iter().any(|s| s.root == id)
    }
    /// Whether the node is shown: it belongs to a screen on the stack (a
    /// modal above may cover it) or a [HUD](Self::show_hud), and neither it nor a node above it is
    /// [hidden](super::UiLayout::hidden). A tree built but not pushed, or a
    /// popped screen, is not shown. Stale ids are not shown.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let ok = ui.button(root, "OK").id();
    /// assert!(!ui.is_shown(ok), "built, not pushed");
    /// ui.push_modeless(root);
    /// assert!(ui.is_shown(ok));
    /// ui.set_layout(ok, ponko::ui::UiLayout::auto().hidden());
    /// assert!(!ui.is_shown(ok));
    /// ```
    pub fn is_shown(&self, id: UiId) -> bool {
        let mut at = id;
        loop {
            let Some(n) = self.node(at) else { return false };
            if self
                .tree
                .style(n.layout)
                .is_ok_and(|s| s.display == taffy::Display::None)
            {
                return false;
            }
            match n.parent {
                Some(parent) => at = parent,
                None => return self.is_screen(at) || self.is_hud(at) || self.toasts.root() == Some(at),
            }
        }
    }
    /// Top screen root.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::Ui::default().top_screen(), None);
    /// ```
    pub fn top_screen(&self) -> Option<UiId> {
        self.screens.last().map(|s| s.root)
    }
    /// The screens on the stack from the bottom up, then the HUDs.
    pub(crate) fn open_screens(&self) -> impl Iterator<Item = UiId> + '_ {
        self.screens.iter().map(|s| s.root).chain(self.huds.iter().copied())
    }
    /// User scale, multiplied with the window's existing DPI handling. The
    /// [immediate widgets](Ui::immediate) are drawn at it too: their sizes
    /// are in the same units as the tree's layout.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); ui.set_scale(1.5);
    /// assert_eq!(ui.immediate.scale(), 1.5);
    /// ```
    ///
    /// The size the player chose
    /// ([`Settings::set_text_size`](crate::settings::Settings::set_text_size))
    /// multiplies it.
    pub fn set_scale(&mut self, scale: f32) {
        self.game_scale = if scale.is_finite() { scale.clamp(0.25, 8.0) } else { 1.0 };
        self.scale = (self.game_scale * self.player_scale).clamp(0.25, 8.0);
        self.immediate.scale = self.scale;
    }
    /// How large the player wants it, times the game's own scale.
    pub(crate) fn set_player_scale(&mut self, scale: f32) {
        if self.player_scale != scale {
            self.player_scale = scale;
            self.set_scale(self.game_scale);
        }
    }
    /// How large it is now: the game's [`set_scale`](Self::set_scale) times
    /// the player's text size.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.set_scale(1.5);
    /// assert_eq!(ui.scale(), 1.5);
    /// ```
    pub fn scale(&self) -> f32 {
        self.scale
    }
    /// The node's rectangle in logical window coordinates (including user
    /// scale) as of the last layout: [`Ui::frame`] (run by the engine before
    /// the frame's systems) or [`Ui::layout`]. It is a zero rectangle until the
    /// first layout, and changes made since then show only after the next
    /// one. `None` for an id not in the tree.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); let id = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// assert_eq!(ui.rect(id), Some(Rect::default()), "no layout yet");
    /// ```
    pub fn rect(&self, id: UiId) -> Option<Rect> {
        Some(self.node(id)?.rect)
    }
    /// Current keyboard/gamepad focus.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::Ui::default().focus(), None);
    /// ```
    pub fn focus(&self) -> Option<UiId> {
        self.focus
    }
    /// What the pointer is over: the topmost control, or another node that
    /// stops the pointer. Of a button or something draggable it is that, not
    /// the label or the picture in it. `None` while a finger or a controller
    /// is all there is.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let play = ui.button(root, "Play").layout(UiLayout::fixed(200.0, 40.0)).id();
    /// ui.push_modeless(root);
    /// ui.frame(vec2(320.0, 240.0), &UiInput::default());
    /// let pointer = ui.rect(play).unwrap().center();
    /// ui.frame(vec2(320.0, 240.0), &UiInput { pointer, ..Default::default() });
    /// assert_eq!(ui.hovered(), Some(play));
    /// ```
    #[must_use]
    pub fn hovered(&self) -> Option<UiId> {
        self.hovered
    }
    /// The pointer belongs to the UI this frame: check it before reacting
    /// to the pointer in the world, so clicking a button doesn't also
    /// select a unit behind it. One of three questions game code asks
    /// the screen's UI, with [`wants_keyboard`](Self::wants_keyboard) and
    /// [`wheel_consumed`](Self::wheel_consumed); they cover the retained
    /// tree and the [immediate](Self::immediate) widgets alike.
    ///
    /// It is true while the pointer is over a widget of the top screen or
    /// a HUD that takes the pointer (a window, its title bar, an open
    /// pop-up or menu), over an immediate widget drawn this frame or the
    /// last, over the inspector overlay or a world-space panel, while a
    /// modal screen is open (it takes clicks outside too), and in the
    /// frame the UI used the input (Escape, a press closing a pop-up).
    /// A node made with `pointer_events(false)`, such as a desk's bare
    /// area between its windows or a see-through overlay, lets the pointer
    /// through to the game.
    ///
    /// A press belongs to where it went down until it is let go: a drag
    /// that starts on a window, a slider or an immediate widget keeps
    /// this true wherever the pointer goes, and one that starts in the
    /// world keeps it false while the pointer crosses windows (a modal
    /// screen opening takes it still).
    ///
    /// It answers for this frame as soon as the UI has taken the frame's
    /// input, which is before the first system: a click on a button is
    /// the UI's in the same frame, in every system. The pointer is the
    /// mouse, or the first finger on a touch screen; between systems it
    /// is where the mouse was when the running system started. After a
    /// finger is lifted there is no pointer: false, but in the frame it
    /// was lifted.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(!ponko::ui::Ui::default().wants_pointer());
    /// # fn select(ctx: &mut Ctx) {
    /// if ctx.input.mouse_pressed(MouseButton::Left) && !ctx.ui.wants_pointer() {
    ///     let at = ctx.mouse_world();
    ///     # let _ = at;
    /// }
    /// # }
    /// ```
    pub fn wants_pointer(&self) -> bool {
        let modal = self.is_modal();
        match self.owner {
            PointerOwner::Ui | PointerOwner::Immediate => true,
            #[cfg(feature = "3d")]
            PointerOwner::Panel => true,
            // A drag that began in the game stays the game's over UI.
            PointerOwner::Game => self.consumed || modal,
            PointerOwner::Nobody => {
                self.consumed
                    || self.pressed.is_some()
                    || self.drag.is_some()
                    || modal
                    || self.pointer_on_ui(self.pointer)
            }
        }
    }
    /// Whether the screen on top leaves the game below it nothing.
    pub(crate) fn is_modal(&self) -> bool {
        self.screens.last().is_some_and(|s| s.modal)
    }
    /// The scroll wheel moved this frame and the UI takes it: the pointer
    /// is the UI's ([`wants_pointer`](Self::wants_pointer)), so a list,
    /// table or scroll area under it scrolled, or the UI under it has no
    /// use for the wheel but stands between it and the world. Check it
    /// before zooming the camera with the wheel. It never counts a wheel
    /// turned while a drag that began in the game is held.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(!ponko::ui::Ui::default().wheel_consumed());
    /// # fn zoom(ctx: &mut Ctx, distance: &mut f32) {
    /// let wheel = ctx.input.mouse_wheel().y;
    /// if wheel != 0.0 && !ctx.ui.wheel_consumed() {
    ///     *distance *= 1.0 - wheel * 0.1;
    /// }
    /// # }
    /// ```
    pub fn wheel_consumed(&self) -> bool {
        self.wheel_moved && self.wants_pointer()
    }
    /// Whether `point` (window units) is on UI: a widget of the top screen
    /// or a HUD that takes the pointer, an immediate widget drawn this
    /// frame or the last, the inspector overlay or a world-space panel.
    fn pointer_on_ui(&self, point: Vec2) -> bool {
        self.pointer_on_screen_ui(point) || self.panel_has_pointer
    }
    /// [`pointer_on_ui`](Self::pointer_on_ui) without the panels in the world.
    fn pointer_on_screen_ui(&self, point: Vec2) -> bool {
        self.hit_test(point).is_some() || self.overlay_has_pointer || self.immediate.covers(point)
    }
    /// The start of a frame's input: a press takes its owner (the UI when
    /// it lands on UI or an open pop-up or a listening key field takes it,
    /// the game otherwise), kept until the pointer is let go; the wheel is
    /// noted.
    fn take_pointer_owner(&mut self, input: &UiInput, again: bool) {
        if !again {
            self.wheel_moved = false;
        }
        self.wheel_moved |= input.wheel != Vec2::ZERO;
        if input.pressed {
            let modal = self.screens.last().is_some_and(|s| s.modal);
            self.owner = if self.immediate.covers(input.pointer) {
                PointerOwner::Immediate
            } else if modal
                || self.widgets.popup.is_some()
                || self.capturing()
                || self.pointer_on_screen_ui(input.pointer)
            {
                PointerOwner::Ui
            } else {
                // Or a panel's: `panel_took_press`, once it is known.
                PointerOwner::Game
            };
        } else if !input.held && !input.released {
            self.owner = PointerOwner::Nobody;
        }
    }
    /// Engine side: a world-space panel took this frame's press, which the
    /// screen's UI saw land on nothing of its own.
    #[cfg(feature = "3d")]
    pub(crate) fn panel_took_press(&mut self) {
        if self.owner == PointerOwner::Game {
            self.owner = PointerOwner::Panel;
        }
    }
    /// Engine side: whether a press that went down on this tree is still held.
    #[cfg(feature = "3d")]
    pub(crate) fn holds_pointer(&self) -> bool {
        matches!(self.owner, PointerOwner::Ui | PointerOwner::Immediate)
    }
    /// Engine side: whether the pointer is the screen's UI's, so no panel
    /// in the world gets it. A press that went down on a panel stays with
    /// the panels until it is let go.
    #[cfg(feature = "3d")]
    pub(crate) fn screen_wants_pointer(&self) -> bool {
        if self.owner == PointerOwner::Panel {
            return self.screens.last().is_some_and(|s| s.modal);
        }
        self.wants_pointer()
    }
    /// Engine side: what of the last frame's input the UI used, so it isn't
    /// the game's as well.
    pub(crate) fn used(&self) -> &UiUsed {
        &self.used
    }
    /// Engine side: where the mouse is now, between frames of the tree.
    pub(crate) fn set_pointer(&mut self, at: Vec2) {
        self.pointer = at;
    }
    /// Sets the ray the mouse uses on [`UiPanel3D`](crate::d3::UiPanel)s this
    /// frame and later (origin and direction, in the world), instead of the
    /// camera's ray through the mouse: for a locked cursor, use the camera's
    /// forward ray; for VR, a controller's. `None` goes back to the mouse.
    /// Only the screen's UI (`ctx.ui`) reads it.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn update(ctx: &mut Ctx) {
    /// // Aim with the screen's center while the cursor is locked.
    /// let (origin, forward) = (ctx.scene3d.camera.position, ctx.scene3d.camera.forward());
    /// ctx.ui.set_pointer_ray(Some((origin, forward)));
    /// # }
    /// ```
    #[cfg(feature = "3d")]
    pub fn set_pointer_ray(&mut self, ray: Option<(glam::Vec3, glam::Vec3)>) {
        self.pointer_ray = ray;
    }
    /// Keyboard/gamepad belongs to UI while a screen is open (including text
    /// focus); a [HUD](Self::show_hud) doesn't count, nor does a
    /// [desk](Self::desk) on top with nothing in its windows focused (a
    /// focused text field in one of them does). A text field focused on a
    /// world-space panel, and the inspector overlay typing, count too.
    /// Check it before the game's own movement and actions, just as
    /// [`wants_pointer`](Self::wants_pointer) guards the mouse. Like it,
    /// it answers for this frame from the first system on: a click that
    /// focuses a text field takes the keys in the same frame.
    /// ```
    /// use ponko::prelude::*;
    /// assert!(!ponko::ui::Ui::default().wants_keyboard());
    /// # fn update(ctx: &mut Ctx) {
    /// if !ctx.ui.wants_keyboard() && ctx.input.key_pressed(Key::Space) { /* jump */ }
    /// # }
    /// ```
    pub fn wants_keyboard(&self) -> bool {
        self.consumed
            || (!self.screens.is_empty() && !self.desk_idle())
            || self.overlay_wants_keyboard
            || self.panel_wants_keyboard
    }
    /// Whether what is typed now goes into a text field, or into a tool over
    /// the game.
    pub(crate) fn is_typing(&self) -> bool {
        self.focus
            .is_some_and(|id| self.widget(id) == Some(UiWidget::TextInput))
            || self.overlay_wants_keyboard
            || self.panel_wants_keyboard
    }
    pub(super) fn interactive(&self, id: UiId) -> bool {
        let mut at = Some(id);
        while let Some(id) = at {
            let Some(n) = self.node(id) else { return false };
            if !n.enabled {
                return false;
            }
            if Some(id) == self.top_screen() {
                return true;
            }
            at = n.parent;
        }
        false
    }
    pub(super) fn focusable(&self, id: UiId) -> bool {
        self.interactive(id)
            && self.node(id).is_some_and(|n| {
                // A scroll area whose content fits has nothing to scroll.
                let idle = n.widget == UiWidget::Scroll && n.max_scroll == Vec2::ZERO && !self.drags_or_drops(n);
                !idle && n.rect.size().cmpgt(Vec2::ZERO).all() && self.takes_focus(n)
            })
    }
    /// Hit test the top screen, respecting ancestor clips and disabled nodes.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::Ui::default().hit_test(Vec2::ZERO), None);
    /// ```
    pub fn hit_test(&self, point: Vec2) -> Option<UiId> {
        self.visible.iter().rev().copied().find(|&id| {
            self.interactive(id)
                && self.node(id).is_some_and(|n| {
                    n.pointer_events
                        && n.rect.size().cmpgt(Vec2::ZERO).all()
                        && n.rect.contains(n.motion.hit.back(point))
                        && n.clip.contains(point)
                        && n.clip.size().cmpgt(Vec2::ZERO).all()
                })
        })
    }
    /// `point` where node `id` is laid out, which may be turned.
    fn pointer_in(&self, id: UiId, point: Vec2) -> Vec2 {
        self.node(id).map_or(point, |n| n.motion.hit.back(point))
    }
    /// The node a press at `point` goes to: the topmost one, or the button,
    /// tab or list row it is a part of, when it is a label, a picture or a
    /// panel that does nothing by itself.
    fn control_at(&mut self, point: Vec2) -> Option<UiId> {
        let hit = self.hit_test(point)?;
        let mut at = hit;
        loop {
            let n = self.node(at)?;
            let part = match n.widget {
                // What is in something that is dragged is a part of it.
                _ if at != hit && self.is_draggable(at) => return Some(at),
                UiWidget::Button | UiWidget::Toggle | UiWidget::Radio | UiWidget::Tab => return Some(at),
                UiWidget::ListItem | UiWidget::MenuItem => return Some(at),
                UiWidget::Label | UiWidget::Image | UiWidget::Panel | UiWidget::Progress | UiWidget::Spinner => {
                    !self.drags_or_drops(n)
                }
                _ => false,
            };
            let parent = n.parent;
            match parent {
                Some(parent) if part && self.link_under(at, point).is_none() => at = parent,
                _ => return Some(hit),
            }
        }
    }
    /// Resolve all screens against the logical window size. Percent sizes,
    /// min/max, flex/grid and absolute offsets are Taffy styles. Only what
    /// changed since the last layout is laid out again; with nothing
    /// changed, nodes are only placed where scrolling and animations put
    /// them ([`Ui::layout_passes`]).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); ui.layout(vec2(800.0,600.0));
    /// ```
    pub fn layout(&mut self, viewport: Vec2) {
        self.viewport = viewport.max(Vec2::ZERO);
        self.apply_rules();
        self.lay_out_changes(Self::layout_changes);
    }
    /// What [`layout`](Self::layout) does when something changed.
    fn layout_changes(&mut self) {
        let viewport = self.viewport;
        // State transitions start from what was shown when a state changed.
        self.update_states();
        // Split panes take their divider's place before Taffy runs.
        self.sync_splits();
        // Windows take their place, pickers show their colour.
        self.sync_windows();
        self.sync_pickers();
        self.compute_layout(viewport);
        // Windows are kept inside a parent that changed size.
        if self.window_areas_changed() {
            self.sync_windows();
            self.compute_layout(viewport);
        }
        // A list that shows other items than its rows held is laid out
        // again, as is a table whose columns or rows changed.
        let lists = self.sync_lists();
        let tables = self.sync_tables();
        if tables | lists {
            self.compute_layout(viewport);
        }
        // A table that restyled itself (its first layout, new columns) gave
        // its rows another height: they are counted again, in this layout.
        if tables && self.sync_lists() {
            self.sync_tables();
            self.compute_layout(viewport);
        }
        // Charts fit their data to where they were laid out.
        self.sync_charts();
        let lost = self.focus.is_some_and(|id| !self.focusable(id));
        if lost {
            self.focus = None;
        }
        if let Some(near) = self.focus_after_rules(lost) {
            self.focus = Some(near);
        }
        self.scroll_text_fields();
    }
    /// Taffy's layout of the roots where something changed since the last
    /// one (`retained_layout`), then each node's rectangle and clip.
    fn compute_layout(&mut self, viewport: Vec2) {
        self.parse_rich();
        self.sync_edges();
        // Taffy lays out again only what changed: a style or a child (it
        // sees those), a node's text measure (marked here), or everything
        // for another window size, scale or font set.
        let key = self.layout_key(viewport);
        if self.mark_layout_changes(key) {
            self.layout_cache.passes += 1;
            self.run_taffy(viewport);
            self.free_leftovers();
        }
        // Placing is a cheap walk: it runs every time, so scrolling and
        // animations move nodes without a layout.
        self.place_roots(viewport);
    }
    /// Removes the layout node of a removed widget. Taffy lists an absolutely
    /// placed node with the node it is placed in, makes that list anew only
    /// when it lays that one out, which it doesn't while it is hidden, and
    /// goes through the list all the same. So a node that is in one stays,
    /// on its own, until it isn't.
    fn drop_layout(&mut self, layout: NodeId) {
        let listed = |&holder: &NodeId| in_list(&self.tree, holder, layout);
        let above = std::iter::successors(self.tree.parent(layout), |&at| self.tree.parent(at));
        let moved = self.moved.iter().filter(|(_, node)| *node == layout);
        let mut holders: Vec<NodeId> = Vec::new();
        for holder in above.chain(moved.map(|&(holder, _)| holder)).filter(listed) {
            if !holders.contains(&holder) {
                holders.push(holder);
            }
        }
        if holders.is_empty() {
            return self.free_layout(layout);
        }
        if let Some(parent) = self.tree.parent(layout) {
            let _ = self.tree.remove_child(parent, layout);
        }
        self.leftovers
            .extend(holders.into_iter().map(|holder| (holder, layout)));
    }

    /// Notes which nodes in and under `layout` are in the list of one above
    /// it, before it moves to another parent.
    pub(super) fn note_moved(&mut self, layout: NodeId) {
        let above = |of| std::iter::successors(self.tree.parent(of), |&at| self.tree.parent(at));
        for holder in above(layout) {
            for &node in self.tree.hoisted_children(holder).unwrap_or_default() {
                if node == layout || above(node).any(|at| at == layout) {
                    self.moved.push((holder, node));
                }
            }
        }
    }

    /// Frees a layout node, and those that stayed only for its list.
    fn free_layout(&mut self, layout: NodeId) {
        let mut free = vec![layout];
        while let Some(layout) = free.pop() {
            let _ = self.tree.remove(layout);
            self.moved.retain(|&(holder, node)| holder != layout && node != layout);
            let left = self.leftovers.extract_if(.., |(holder, _)| *holder == layout);
            let left: Vec<NodeId> = left.map(|(_, node)| node).collect();
            free.extend(left.into_iter().filter(|node| !self.is_left(*node)));
        }
    }

    /// Whether `node` stays for some list.
    fn is_left(&self, node: NodeId) -> bool {
        self.leftovers.iter().any(|(_, left)| *left == node)
    }

    /// Frees the layout nodes that are in no list any more.
    fn free_leftovers(&mut self) {
        let tree = &self.tree;
        self.moved.retain(|&(holder, node)| in_list(tree, holder, node));
        while let Some(i) = (self.leftovers.iter()).position(|&(holder, node)| !in_list(&self.tree, holder, node)) {
            let (_, node) = self.leftovers.swap_remove(i);
            if !self.is_left(node) {
                self.free_layout(node);
            }
        }
    }

    /// Taffy's layout of every shown root with something dirty, text
    /// measured with the engine's font layout (headlessly too).
    fn run_taffy(&mut self, viewport: Vec2) {
        let control = [self.control_height(), self.theme.spacing];
        let nodes = &self.nodes;
        let text = &mut self.measure;
        let scratch = &mut self.rich_layout;
        let sizes = &mut self.layout_cache.sizes;
        let external_fonts = self.external_fonts;
        // Physical pixels per layout unit: text is measured at the size
        // it is drawn.
        let k = self.scale * self.pixels;
        // A screen going off keeps the layout it had on the stack: it costs
        // no layout work while it goes.
        let over = self.toasts.root();
        let roots = self
            .huds
            .iter()
            .chain(self.screens.iter().map(|s| &s.root))
            .chain(over.iter());
        for root in roots {
            let layout = nodes[root.slot()].as_ref().unwrap().layout;
            if !self.tree.dirty(layout).unwrap_or(true) {
                continue;
            }
            // As `root_area`, which borrows all of `self`.
            let inside = nodes[root.slot()]
                .as_ref()
                .is_some_and(|n| n.inside_safe_area && !n.fit.as_deref().is_some_and(|l| l.fit.bleed));
            let area = area_of(self.picture, self.safe_area.filter(|_| inside), viewport).size();
            let _ = self.tree.compute_layout_with_measure(
                layout,
                Size {
                    width: AvailableSpace::Definite(area.x / self.scale),
                    height: AvailableSpace::Definite(area.y / self.scale),
                },
                |inputs, _, context, style| {
                    let Some((slot, n)) = context.and_then(|index| Some((*index, nodes[*index].as_ref()?))) else {
                        return taffy::tree::LayoutOutput::HIDDEN;
                    };
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, available| {
                            // Room for a control's parts beside its text, and
                            // the least size it has.
                            let edges = super::widgets_draw::lengths(style.padding);
                            let need = super::widgets_draw::natural_size(n.widget, control);
                            let sides = edges.left + edges.right;
                            let beside = (need.beside - sides).max(0.0);
                            let within = |least: f32, room: AvailableSpace| match room {
                                AvailableSpace::Definite(room) => least.min(room).max(0.0),
                                _ => least.max(0.0),
                            };
                            let least = vec2(
                                within(need.least.x - sides, available.width),
                                within(need.least.y - edges.top - edges.bottom, available.height),
                            );
                            let grown = |size: Size<f32>| Size {
                                width: if need.fixed {
                                    least.x
                                } else {
                                    (size.width + beside).max(least.x)
                                },
                                height: size.height.max(least.y),
                            };
                            let known = Size {
                                width: known.width.map(|w| (w - sides - beside).max(0.0)),
                                height: None,
                            };
                            let available = Size {
                                width: match available.width {
                                    AvailableSpace::Definite(w) => AvailableSpace::Definite(w - beside),
                                    other => other,
                                },
                                height: available.height,
                            };
                            let mut spare = super::retained_layout::TextSizes::default();
                            let sizes = sizes.get_mut(slot).unwrap_or(&mut spare);
                            if let Some(rich) = n.rich() {
                                return grown(rich_size(
                                    rich,
                                    n,
                                    (external_fonts, k),
                                    (known, available),
                                    text,
                                    scratch,
                                    sizes,
                                ));
                            }
                            let font = if external_fonts { n.paint.font } else { Font::DEFAULT };
                            let px = n.paint.font_size * k;
                            // Italic text is slanted: each line needs
                            // room for the lean of its last letter.
                            let lean = if n.italic {
                                super::rich::italic_lean(n.paint.font_size, text.italic_slant())
                            } else {
                                0.0
                            };
                            // Its width unwrapped, and its height when it
                            // doesn't wrap: the same whatever room it is
                            // offered, measured once.
                            let natural = sizes.natural(|| {
                                let size = text.layout(&n.text, font, px, false) / k;
                                if n.paint.wrap {
                                    Vec2::new(size.x + lean, size.y)
                                } else {
                                    Vec2::new(size.x + lean, plain_height(text, &n.text, (font, px, k), None))
                                }
                            });
                            let width = known.width.unwrap_or_else(|| match available.width {
                                AvailableSpace::Definite(w) if n.paint.wrap => whole(natural.x).min(w.max(0.0)),
                                AvailableSpace::MinContent if n.paint.wrap => {
                                    sizes.min_content(|| text.min_content_width(&n.text, font, px) / k + lean)
                                }
                                _ if n.paint.wrap => whole(natural.x),
                                _ => natural.x,
                            });
                            // Wrapped, its height for each of the last few
                            // ranges of widths it was offered that wrap it
                            // the same way: a row resized back and forth
                            // measures it once for each.
                            let mut height = if n.paint.wrap {
                                sizes.wrapped((width - lean).max(0.0) * k, |room| {
                                    plain_height(text, &n.text, (font, px, k), Some(room))
                                })
                            } else {
                                natural.y
                            };
                            if n.text.is_empty() && !super::widgets::keeps_line(n.widget) {
                                height = 0.0;
                            }
                            grown(Size { width, height })
                        },
                    )
                },
            );
        }
    }
    /// Each shown node's rectangle and clip from Taffy's layout, where
    /// scrolling and animations put it.
    fn place_roots(&mut self, viewport: Vec2) {
        self.visible.clear();
        self.layout_cache.placed += 1;
        // HUDs first: `visible` is drawing order, so they are under the
        // screens. A screen going off is drawn where it was on the stack.
        let window = Rect::new(0.0, 0.0, viewport.x, viewport.y);
        for i in 0..self.huds.len() {
            let root = self.huds[i];
            let origin = self.root_origin(root, viewport);
            self.place_root(root, origin, window);
        }
        let screens = self.screens.len();
        for depth in 0..=screens {
            for e in 0..self.motion.exiting.len() {
                let going = self.motion.exiting[e];
                if going.depth.min(screens) == depth {
                    let root = going.root;
                    let origin = self.root_origin(root, viewport);
                    self.place_root(root, origin, window);
                }
            }
            if depth < screens {
                let root = self.screens[depth].root;
                let origin = self.root_origin(root, viewport);
                self.place_root(root, origin, window);
            }
        }
        if let Some(root) = self.toasts.root() {
            let origin = self.root_origin(root, viewport);
            self.place_root(root, origin, window);
        }
        self.motion.quiet().window = Some((self.viewport, self.scale));
    }
    /// Places a screen, and over the rest of it what flies in it.
    fn place_root(&mut self, root: UiId, origin: Vec2, window: Rect) {
        let upright = Turned {
            xf: Xf::IDENTITY,
            hit: Xf::IDENTITY,
            clip: window,
        };
        self.place(root, origin, window, upright);
        let mut next = 0;
        while let Some(&above) = self.motion.above.get(next) {
            let shown = Turned {
                xf: above.xf,
                hit: above.hit,
                clip: window,
            };
            self.place(above.node, above.origin, above.clip, shown);
            next += 1;
        }
        self.motion.quiet().above.clear();
    }
    /// Where root `root`'s top left goes: the corner of the area it is
    /// laid out in (`root_area`), moved by its `auto` margins.
    fn root_origin(&self, root: UiId, viewport: Vec2) -> Vec2 {
        let area = self.root_area(root, viewport);
        let whole = Room {
            min: Vec2::ZERO,
            size: area.size() / self.scale,
        };
        // Above the on-screen keyboard.
        let up = self.typing.lifted.filter(|l| l.0 == root).map_or(0.0, |l| l.1);
        let corner = area.min - vec2(0.0, up);
        let layout = self.node(root).and_then(|n| self.tree.layout(n.layout).ok());
        if let Some(own) = layout
            && let Some(at) = self.pinned_at(root, own, whole, whole.size)
        {
            // `place` adds where the layout library put it.
            return corner + (at - vec2(own.location.x, own.location.y)) * self.scale;
        }
        corner + self.root_offset(root, area.size())
    }
    /// Where a screen root's `auto` margins move it: they take its area's
    /// free space, as they do for a child of a flex container (both sides
    /// `auto` centers it, one side pushes it to the other edge). Taffy gives
    /// a root's auto margins nothing, because a root has no container. Roots
    /// out of the flow are placed by their insets instead.
    fn root_offset(&self, root: UiId, area: Vec2) -> Vec2 {
        let Some(node) = self.node(root) else { return Vec2::ZERO };
        let (Ok(style), Ok(layout)) = (self.tree.style(node.layout), self.tree.layout(node.layout)) else {
            return Vec2::ZERO;
        };
        if matches!(style.position, Position::Absolute | Position::Fixed) {
            return Vec2::ZERO;
        }
        let (margin, own) = (&style.margin, layout.margin);
        let share = |start: bool, end: bool, free: f32| match (start, end) {
            (true, true) => free * 0.5,
            (true, false) => free,
            _ => 0.0,
        };
        let free = area / self.scale
            - vec2(
                layout.size.width + own.left + own.right,
                layout.size.height + own.top + own.bottom,
            );
        let free = free.max(Vec2::ZERO);
        vec2(
            share(margin.left.is_auto(), margin.right.is_auto(), free.x),
            share(margin.top.is_auto(), margin.bottom.is_auto(), free.y),
        ) * self.scale
    }
    /// Places node `id` at `origin` inside `clip`, and its subtree;
    /// `shown` is how its parent is drawn.
    fn place(&mut self, id: UiId, origin: Vec2, clip: Rect, shown: Turned) {
        let layout = *self.tree.layout(self.node(id).unwrap().layout).unwrap();
        let scale = self.scale;
        let pos = origin + vec2(layout.location.x, layout.location.y) * scale;
        // Hidden (`display: none`): not drawn, not hit, nothing inside it
        // either. Taffy lays a hidden child out empty, but a root it lays
        // out whatever its display says.
        if self
            .tree
            .style(self.node(id).unwrap().layout)
            .is_ok_and(|s| s.display == taffy::Display::None)
        {
            self.place_hidden(id, pos);
            return;
        }
        let size = vec2(layout.size.width, layout.size.height) * scale;
        let (pos, clip, shown) = match self.world_spot(id, size) {
            super::pin::Spot::Flow => (pos, clip, shown),
            super::pin::Spot::At(at, view) => {
                let clipped = intersect(shown.clip, view);
                (at, intersect(clip, view), Turned { clip: clipped, ..shown })
            }
            super::pin::Spot::Hidden => {
                self.place_hidden(id, pos);
                return;
            }
        };
        let rect = Rect {
            min: pos,
            max: pos + size,
        };
        let xf = self.on_the_way(id, self.node_xf(id, shown.xf, rect), rect);
        let placed = self.layout_cache.placed;
        let n = self.node_quiet(id).unwrap();
        if n.motion.placed + 1 < placed {
            // It wasn't shown: it comes on as its state is, with no
            // transition from what it was when it went.
            n.motion.restart_state();
        }
        n.motion.placed = placed;
        n.rect = rect;
        n.clip = clip;
        n.motion.xf = xf;
        let hit = match n.turn {
            0.0 => shown.hit,
            turn => shown.hit.turned(turn, n.pivot_in(rect)),
        };
        n.motion.hit = hit;
        n.motion.shown_clip = shown.clip;
        let scrollable = super::widgets::scrolls(n.widget);
        n.max_scroll = if super::widgets::scrolls_nodes(n.widget) {
            vec2(layout.scroll_width(), layout.scroll_height())
        } else if scrollable {
            // A list scrolls over all its items, not over the rows it keeps.
            super::widgets::list_max_scroll(n, size / scale)
        } else {
            Vec2::ZERO
        };
        n.scroll = n.scroll.clamp(Vec2::ZERO, n.max_scroll);
        let scroll = n.scroll * scale;
        let clip_children = scrollable || n.clip_children;
        let has_scrollbar = scrollable && n.max_scroll.y > 0.0;
        self.visible.push(id);
        let (child_clip, child_shown) = if clip_children {
            let mut inner = rect;
            if has_scrollbar {
                inner.max.x = (inner.max.x - super::widgets::SCROLLBAR * scale).max(inner.min.x);
            }
            (
                intersect(clip, hit.map_rect(inner)),
                intersect(shown.clip, xf.map_rect(inner)),
            )
        } else {
            (clip, shown.clip)
        };
        let glides = self.node(id).is_some_and(|n| n.glides > 0.0);
        let room_changed = glides && self.room_changed(id, size / scale);
        let count = self.node(id).unwrap().children.len();
        for i in 0..count {
            let child = match self.world_order(id) {
                Some(order) => order[i],
                None => self.node(id).unwrap().children[i],
            };
            let mut from = pos - scroll;
            if let Some(n) = self.node(child).filter(|n| n.fit.is_some())
                && let Ok(own) = self.tree.layout(n.layout)
            {
                let (padding, border) = (layout.padding, layout.border);
                let min = vec2(padding.left + border.left, padding.top + border.top);
                let room = Room {
                    min,
                    size: size / scale - min - vec2(padding.right + border.right, padding.bottom + border.bottom),
                };
                if let Some(at) = self.pinned_at(child, own, room, size / scale) {
                    from += (at - vec2(own.location.x, own.location.y)) * scale;
                }
            }
            if glides && let Some(own) = self.node(child).and_then(|n| self.tree.layout(n.layout).ok()) {
                let at = (from - (pos - scroll)) / scale + vec2(own.location.x, own.location.y);
                let size = vec2(own.size.width, own.size.height);
                self.glide_child(child, id, (at, size), room_changed);
            }
            if self.flies(child) {
                self.motion.quiet().above.push(super::fly::Above {
                    node: child,
                    origin: from,
                    clip: child_clip,
                    xf,
                    hit,
                });
                continue;
            }
            let shown = Turned {
                xf,
                hit,
                clip: child_shown,
            };
            self.place(child, from, child_clip, shown);
        }
    }
    /// A hidden node and everything inside it: an empty rectangle at `pos`.
    fn place_hidden(&mut self, id: UiId, pos: Vec2) {
        let empty = Rect { min: pos, max: pos };
        let n = self.node_quiet(id).unwrap();
        n.rect = empty;
        n.clip = empty;
        n.max_scroll = Vec2::ZERO;
        let count = n.children.len();
        for i in 0..count {
            let child = self.node(id).unwrap().children[i];
            self.place_hidden(child, pos);
        }
    }
    /// Layout and process one input snapshot. Call once per frame, before game
    /// logic reads events. Cancel consumes the frame, preventing click-through.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default(); ui.frame(vec2(800.0,600.0), &ponko::ui::UiInput::default());
    /// ```
    pub fn frame(&mut self, viewport: Vec2, input: &UiInput) {
        self.used = UiUsed {
            buttons: self.navigation,
            typing: self.typing.field.is_some(),
            ..Default::default()
        };
        // A second pass in a frame (input a system fed) keeps the first's
        // events and closed screens, and its clock stays.
        let again = self.start_frame_pass();
        if !again {
            self.closed.clear();
            self.consumed = false;
            self.viewport = viewport.max(Vec2::ZERO);
            self.apply_rules();
            self.files_frame();
        }
        if again {
            self.frame_with_sounds(viewport, input, true);
        } else {
            self.frame_changes(viewport, input, |ui| ui.frame_with_sounds(viewport, input, false));
        }
    }
    fn frame_with_sounds(&mut self, viewport: Vec2, input: &UiInput, again: bool) {
        let before = self.before_sounds();
        self.frame_pass(viewport, input, again);
        self.after_sounds(before, input, if again { 0.0 } else { self.widgets.dt });
    }
    /// A frame in which nothing happens: the clocks go on.
    pub(super) fn rest_frame(&mut self, dt: f32) {
        self.widgets.quiet().advance(dt);
        let dt = self.widgets.dt;
        self.advance_motion(dt);
        self.sounds.rest(dt);
        self.wheel_moved = false;
        self.owner = PointerOwner::Nobody;
    }
    fn frame_pass(&mut self, viewport: Vec2, input: &UiInput, again: bool) {
        self.motion.quiet().let_go = None;
        self.pointer = input.pointer;
        self.widgets.quiet().advance(if again { 0.0 } else { input.dt });
        self.advance_motion(self.widgets.dt);
        self.frame_toasts(self.widgets.dt);
        self.layout(viewport);
        self.take_pointer_owner(input, again);
        let access_moved_focus = self.apply_access_actions();
        // Mid-composition, Enter, Escape and the arrows belong to the IME.
        let ime_keys = self.ime_owns_keys(input);
        let steps = self.key_steps(input, ime_keys);
        // A key-binding field that listens takes the whole frame's input.
        if self.capture_input(input) {
            self.end_frame(viewport, input);
            return;
        }
        if input.cancel && !ime_keys {
            // Escape closes a pop-up, puts back a carried item or undoes a
            // number being typed before it closes a screen.
            if self.cancel_widget() {
                self.consumed = true;
                self.used.cancel = true;
            } else if self.desk_on_top() {
                // A desk leaves Escape to the game.
            } else if let Some(root) = self.pop_screen() {
                self.used.cancel = true;
                self.screen_closed(root);
            }
            self.end_frame(viewport, input);
            return;
        }
        // A press outside an open pop-up closes it and goes no further.
        if input.pressed && self.close_popup_outside(input.pointer) {
            self.used.pointer = true;
            self.end_frame(viewport, input);
            return;
        }
        let direction = steps.direction;
        self.window_keys(input);
        self.hovered = self.control_at(input.pointer);
        if input.next || input.previous {
            self.tab_focus(input.previous);
            self.widgets.focus_by_keys = true;
        }
        if self.focus.is_some_and(|id| !self.focusable(id)) {
            self.focus = None;
        }
        if input.pressed && self.catch_flick() {
            self.pressed = None;
            self.drag = self.hovered.and_then(|id| self.scroll_press(id, input.pointer));
        } else if input.pressed {
            self.pressed = self.hovered;
            self.drag = None;
            self.widgets.focus_by_keys = false;
            if let Some(id) = self.hovered {
                self.raise_windows_at(id);
                // A press scrolls a scroll area; it doesn't focus it.
                // Nor does a button of a tool bar, beside a desk's windows:
                // the keys stay the game's.
                let takes = self.widget(id) != Some(UiWidget::Scroll) && self.focusable(id) && !self.tool_button(id);
                self.focus = takes.then_some(id);
                let n = self.node(id).unwrap();
                if n.widget == UiWidget::TextInput {
                    let caret = self.caret_at(id, self.pointer_in(id, input.pointer));
                    let n = self.node_mut(id).unwrap();
                    n.caret = caret;
                    if !input.shift {
                        n.anchor = caret;
                    }
                    self.drag = Some(Drag::Text(id));
                } else if let Some(drag) = self.widget_press(id, input.pointer) {
                    self.drag = Some(drag);
                } else if n.widget != UiWidget::Slider {
                    self.drag = self.scroll_press(id, input.pointer);
                }
            } else {
                self.focus = None;
            }
        }
        if (input.secondary || input.menu) && self.context_input(input) {
            self.used.secondary = input.secondary;
            self.used.menu = input.menu;
        }
        if input.wheel != Vec2::ZERO {
            self.flick = None;
            let [x, y] = self.scrolled_from(self.hovered);
            let wheel = input.wheel / self.scale;
            if let Some(n) = x.and_then(|id| self.node_mut(id)) {
                n.scroll.x += wheel.x;
            }
            if let Some(n) = y.and_then(|id| self.node_mut(id)) {
                n.scroll.y += wheel.y;
            }
        }
        self.move_flick();
        if input.held {
            if let Some(drag) = self.drag {
                match drag {
                    Drag::Scroll(mut pull) => {
                        if self.pull(&mut pull, input) {
                            self.pressed = None;
                        }
                        self.drag = Some(Drag::Scroll(pull));
                    }
                    Drag::Bar(id, start, offset) => {
                        let n = self.node(id).unwrap();
                        let h = n.rect.size().y;
                        let thumb = (h * h / (h + n.max_scroll.y * self.scale))
                            .max(20.0 * self.scale)
                            .min(h);
                        let track = (h - thumb).max(1.0);
                        let value = offset + (input.pointer.y - start) / track * n.max_scroll.y;
                        self.node_mut(id).unwrap().scroll.y = value;
                        self.pressed = None;
                    }
                    Drag::Text(id) => {
                        self.drag_text(id, self.pointer_in(id, input.pointer));
                    }
                    Drag::Split(id) => self.drag_split(id, self.pointer_in(id, input.pointer)),
                    Drag::Window(id, grab) => self.drag_window(id, grab, input.pointer),
                    Drag::Color(id) => self.drag_color(id, self.pointer_in(id, input.pointer)),
                    Drag::Column(table, column, start, width) => {
                        // A column's edge resizes it: letting go doesn't sort.
                        self.drag_column(table, column, input.pointer.x - start, width);
                        self.pressed = None;
                    }
                    Drag::Item(id, start) => {
                        if (input.pointer - start).length() > self.drag_distance(input) {
                            if self.widgets.dragging != Some(id) {
                                self.widgets.taken_from = self.row_around(id);
                            }
                            self.widgets.dragging = Some(id);
                            self.pressed = None;
                        }
                    }
                }
            }
            if let Some(id) = self
                .pressed
                .filter(|&id| self.node(id).is_some_and(|n| n.widget == UiWidget::Slider))
            {
                let (start, length) = self.slider_span(id);
                let at = self.pointer_in(id, input.pointer);
                let value = ((at.x - start) / length).clamp(0.0, 1.0);
                self.change_value(id, value);
            }
        }
        if input.released {
            let (events, popup) = (self.events.sent_now(), self.widgets.popup.is_some());
            if let Some(item) = self.widgets.dragging.take() {
                self.drop_at(item, input.pointer);
                self.pressed = None;
            }
            let released = self.pressed.take().filter(|id| Some(*id) == self.hovered);
            // A link in rich text takes the click (a button's too).
            let link = released.and_then(|id| Some((id, self.link_under(id, input.pointer)?)));
            if let Some((id, link)) = link {
                self.events.push(UiEvent::LinkClicked(id, link));
            } else if let Some(id) = released {
                self.release_on(id, self.pointer_in(id, input.pointer));
            }
            match self.drag {
                Some(Drag::Window(id, grab)) => self.release_window(id, grab),
                Some(Drag::Color(id)) => self.release_color(id, self.pointer_in(id, input.pointer)),
                Some(Drag::Scroll(pull)) => self.let_go(&pull),
                _ => {}
            }
            self.drag = None;
            // A click that did something here is none in the world.
            self.used.pointer |= self.events.sent_now() > events
                || self.widgets.popup.is_some() != popup
                || self.owner == PointerOwner::Immediate;
        }
        let focused = self.focus.and_then(|id| Some((id, self.node(id)?.widget)));
        if let Some((id, UiWidget::TextInput)) = focused
            && direction.y == 0.0
        {
            self.edit(id, input, steps, ime_keys);
        } else if let Some((id, UiWidget::NumberField)) = focused
            && !ime_keys
            && self.type_number(id, input, steps.backspace)
        {
        } else if let Some((id, _)) = focused
            && direction != Vec2::ZERO
            && self.widget_direction(id, steps)
        {
        } else if direction != Vec2::ZERO && !self.desk_idle() {
            self.navigate(direction);
            self.widgets.focus_by_keys = true;
        }
        let paged = !ime_keys && self.scroll_keys(input, steps);
        if input.confirm
            && !ime_keys
            && let Some(id) = self.focus.filter(|&id| self.interactive(id))
        {
            self.used.confirm = true;
            self.confirm(id);
        }
        self.layout(viewport);
        if input.next || input.previous || direction != Vec2::ZERO || paged || access_moved_focus {
            self.reveal_focus();
            self.layout(viewport);
        }
        self.apply_composition(input);
        self.frame_widgets();
        self.frame_data_widgets(input);
    }
    /// The end of a frame cut short (a cancel, a listening field, a press
    /// outside a pop-up): fresh layout, the IME, the widgets' bookkeeping.
    fn end_frame(&mut self, viewport: Vec2, input: &UiInput) {
        self.layout(viewport);
        self.apply_composition(input);
        self.frame_widgets();
        self.frame_data_widgets(input);
    }
    /// Scrolls what the focused node is in until it shows.
    pub(super) fn reveal_focus(&mut self) {
        let Some(id) = self.focus else { return };
        let mut rect = self.node(id).unwrap().rect;
        let mut at = self.node(id).unwrap().parent;
        let scale = self.scale;
        while let Some(id) = at {
            let n = self.node_mut(id).unwrap();
            if n.widget == UiWidget::ListItem {
                // The whole row, not only the button in it.
                rect = n.rect;
            }
            if super::widgets::scrolls(n.widget) {
                let delta = (rect.max - n.rect.max).max(Vec2::ZERO) + (rect.min - n.rect.min).min(Vec2::ZERO);
                let old = n.scroll;
                n.scroll = (n.scroll + delta / scale).clamp(Vec2::ZERO, n.max_scroll);
                let moved = (n.scroll - old) * scale;
                rect.min -= moved;
                rect.max -= moved;
            }
            at = n.parent;
        }
    }
    pub(super) fn tab_focus(&mut self, back: bool) {
        if self.tab_rows(back) {
            return;
        }
        let current = self.focus.and_then(|id| self.visible.iter().position(|&n| n == id));
        let len = self.visible.len();
        for step in 1..=len {
            let index = if back {
                (current.unwrap_or(0) + len - step % len) % len
            } else {
                current.map_or(step - 1, |i| (i + step) % len)
            };
            let id = self.visible[index];
            if self.focusable(id) {
                self.focus = Some(id);
                break;
            }
        }
    }
    pub(super) fn activate(&mut self, id: UiId) {
        if !self.interactive(id) {
            return;
        }
        self.sound_used(id);
        match self.node(id).unwrap().widget {
            UiWidget::Button => {
                self.events.push(UiEvent::Clicked(id));
                if self.node(id).is_some_and(|n| n.closes_screen) {
                    let mut root = id;
                    while let Some(parent) = self.parent(root) {
                        root = parent;
                    }
                    if self.top_screen() == Some(root) {
                        self.pop_screen();
                        self.screen_closed(root);
                    }
                }
            }
            UiWidget::Toggle => {
                let v = 1.0 - self.value(id).unwrap();
                self.change_value(id, v);
            }
            UiWidget::TextInput => {
                if !self.asks_for_keyboard(id, false) {
                    self.events.push(UiEvent::Submitted(id));
                }
            }
            _ => self.activate_widget(id),
        }
    }
    /// The player closed screen `root` (it was popped).
    pub(super) fn screen_closed(&mut self, root: UiId) {
        self.events.push(UiEvent::ScreenPopped(root));
        self.closed.push(root);
    }
    /// Whether the player closed screen `root` in this frame (Escape, or a
    /// button that closes its screen), whether or not a system has read the
    /// `ScreenPopped` event yet.
    pub(crate) fn closed_this_frame(&self, root: UiId) -> bool {
        self.closed.contains(&root)
    }
    pub(super) fn push_changed(&mut self, id: UiId) {
        self.events.push(UiEvent::Changed(id));
    }
    pub(super) fn change_value(&mut self, id: UiId, value: f32) {
        if self.value(id) != Some(value) {
            self.set_value(id, value);
            self.events.push(UiEvent::Changed(id));
        }
    }
    fn caret_at(&mut self, id: UiId, p: Vec2) -> usize {
        let n = self.nodes[id.slot()].as_ref().unwrap();
        let font = if self.external_fonts {
            n.paint.font
        } else {
            Font::DEFAULT
        };
        let (left, _) = self.text_field_room(n);
        let x = (p.x - n.rect.min.x) / self.scale - left + n.text_scroll;
        let k = self.text_pixels();
        self.measure.hit(&n.text, font, n.paint.font_size * k, x * k)
    }
    /// Where a text input's text starts from its left edge, and the width it
    /// has, in layout units: as it is drawn.
    pub(super) fn text_field_room(&self, n: &Node) -> (f32, f32) {
        let Ok(l) = self.tree.layout(n.layout) else {
            return (0.0, 0.0);
        };
        let least = self.theme.spacing * super::widgets_draw::FRAMED_SIDE;
        let left = l.padding.left.max(least) + l.border.left;
        let right = l.padding.right.max(least) + l.border.right;
        (left, (n.rect.size().x / self.scale - left - right).max(0.0))
    }
    /// The held pointer moves the caret of a text input: to the letter under
    /// it, and past either end the text scrolls that way, faster the further
    /// out it is.
    fn drag_text(&mut self, id: UiId, pointer: Vec2) {
        let Some(n) = self.node(id) else { return };
        let (left, width) = self.text_field_room(n);
        let start = n.rect.min.x + left * self.scale;
        let end = start + width * self.scale;
        let past = (pointer.x - pointer.x.clamp(start, end)) / self.scale;
        if past != 0.0 {
            let most = self.text_field_width(id) - width;
            let step = past.signum() * (40.0 + past.abs() * 8.0) * self.widgets.dt;
            if let Some(n) = self.node_mut(id) {
                n.text_scroll = (n.text_scroll + step).clamp(0.0, most.max(0.0));
            }
        }
        let caret = self.caret_at(id, Vec2::new(pointer.x.clamp(start, end), pointer.y));
        if let Some(n) = self.node_mut(id) {
            n.caret = caret;
        }
    }
    /// The width of a text input's text with room for the caret after it, in
    /// layout units.
    fn text_field_width(&mut self, id: UiId) -> f32 {
        let end = self.node(id).map_or(0, |n| n.text.len());
        self.text_field_x(id, end) + CARET_ROOM
    }
    /// Where byte `at` of what a text input shows is, from the start of its
    /// text, in layout units.
    pub(super) fn text_field_x(&mut self, id: UiId, at: usize) -> f32 {
        let k = self.text_pixels();
        let mut shown = std::mem::take(&mut self.ime.scratch);
        let Some(n) = self.nodes.get(id.slot()).and_then(Option::as_ref) else {
            self.ime.scratch = shown;
            return 0.0;
        };
        let font = if self.external_fonts {
            n.paint.font
        } else {
            Font::DEFAULT
        };
        n.shown_text(&mut shown);
        let x = self.measure.caret_x(&shown, font, n.paint.font_size * k, at) / k;
        self.ime.scratch = shown;
        x
    }
    /// Scrolls the focused text input so that its caret shows; one without
    /// the focus shows its start. While the pointer drags in it, only
    /// `drag_text` scrolls it: the text stands still under a still pointer.
    fn scroll_text_fields(&mut self) {
        let focus = self
            .typed_into()
            .filter(|&id| self.widget(id) == Some(UiWidget::TextInput));
        if self.scrolled_field != focus
            && let Some(n) = std::mem::replace(&mut self.scrolled_field, focus).and_then(|id| self.node_mut(id))
        {
            n.text_scroll = 0.0;
        }
        let Some(id) = focus else { return };
        if matches!(self.drag, Some(Drag::Text(_))) {
            return;
        }
        let mut shown = std::mem::take(&mut self.ime.scratch);
        let (mut end, mut caret, mut width) = (0, 0, 0.0);
        if let Some(n) = self.node(id) {
            let at = n.shown_text(&mut shown);
            (end, caret) = (shown.len(), at.caret.unwrap_or(at.preedit.end));
            width = self.text_field_room(n).1;
        }
        self.ime.scratch = shown;
        let most = (self.text_field_x(id, end) + CARET_ROOM - width).max(0.0);
        let x = if most > 0.0 { self.text_field_x(id, caret) } else { 0.0 };
        if let Some(at) = self.node(id).map(|n| n.text_scroll) {
            let at = at.max(x + CARET_ROOM - width).min(x).clamp(0.0, most);
            self.nodes.set(id, |n| &mut n.text_scroll, at);
        }
    }
    /// The nearest of `id` and the nodes around it that has something to
    /// scroll sideways, and the nearest with something to scroll up or down.
    pub(super) fn scrolled_from(&self, id: Option<UiId>) -> [Option<UiId>; 2] {
        let mut found = [None; 2];
        let mut at = id;
        while let Some(n) = at.and_then(|id| self.node(id)) {
            if super::widgets::scrolls(n.widget) {
                for (axis, found) in found.iter_mut().enumerate() {
                    if found.is_none() && n.max_scroll[axis] > 0.0 {
                        *found = Some(n.id);
                    }
                }
            }
            at = n.parent;
        }
        found
    }
    /// What a press on `id` scrolls: the bar of an area under the pointer, or
    /// the areas around it by dragging their content.
    fn scroll_press(&self, id: UiId, pointer: Vec2) -> Option<Drag> {
        let [x, y] = self.scrolled_from(Some(id));
        if let Some(n) = y.and_then(|id| self.node(id))
            && pointer.x >= n.rect.max.x - super::widgets::SCROLLBAR * self.scale
        {
            return Some(Drag::Bar(n.id, pointer.y, n.scroll.y));
        }
        let from = |id: Option<UiId>| id.and_then(|id| self.scroll(id)).unwrap_or_default();
        let offset = vec2(from(x).x, from(y).y);
        (x.is_some() || y.is_some()).then(|| Drag::Scroll(super::flick::Pull::new([x, y], pointer, offset)))
    }
    /// Applies this frame's editing to text input `id`. With
    /// `ime_keys`, a composition owns the keys: only committed text goes in.
    pub(super) fn edit(&mut self, id: UiId, input: &UiInput, steps: super::navigation::KeySteps, ime_keys: bool) {
        let moves = input.select_all || input.home || input.end || steps.direction.x != 0.0;
        if !(moves || steps.backspace || steps.delete) && input.text.is_empty() {
            return;
        }
        let Some(n) = self.node_mut(id) else { return };
        let mut changed = false;
        let keys = !ime_keys;
        let (backspace, delete) = (steps.backspace, steps.delete);
        if keys && input.select_all {
            n.anchor = 0;
            n.caret = n.text.len();
        }
        if keys && input.home {
            n.caret = 0;
            if !input.shift {
                n.anchor = n.caret;
            }
        }
        if keys && input.end {
            n.caret = n.text.len();
            if !input.shift {
                n.anchor = n.caret;
            }
        }
        if steps.direction.x != 0.0 {
            n.caret = if steps.direction.x < 0.0 {
                n.text[..n.caret].char_indices().next_back().map_or(0, |(i, _)| i)
            } else {
                n.text[n.caret..]
                    .chars()
                    .next()
                    .map_or(n.caret, |c| n.caret + c.len_utf8())
            };
            if !input.shift {
                n.anchor = n.caret;
            }
        }
        if backspace || delete || input.text.chars().any(|c| !c.is_control()) {
            let lo = n.caret.min(n.anchor);
            let hi = n.caret.max(n.anchor);
            if lo != hi {
                n.text.replace_range(lo..hi, "");
                n.caret = lo;
                changed = true;
            } else if backspace && n.caret > 0 {
                let prev = n.text[..n.caret].char_indices().next_back().unwrap().0;
                n.text.replace_range(prev..n.caret, "");
                n.caret = prev;
                changed = true;
            } else if delete && n.caret < n.text.len() {
                let end = n.caret + n.text[n.caret..].chars().next().unwrap().len_utf8();
                n.text.replace_range(n.caret..end, "");
                changed = true;
            }
            let room = n.text_room();
            for ch in input.text.chars().filter(|c| !c.is_control()).take(room) {
                n.text.insert(n.caret, ch);
                n.caret += ch.len_utf8();
                changed = true;
            }
            n.anchor = n.caret;
        }
        if changed {
            self.events.push(UiEvent::Changed(id));
        }
    }
    pub(super) fn layout_with_text(&mut self, viewport: Vec2, text: &mut crate::text::Text) {
        std::mem::swap(&mut self.measure, text);
        self.external_fonts = true;
        self.layout(viewport);
        self.external_fonts = false;
        std::mem::swap(&mut self.measure, text);
    }
    pub(super) fn frame_with_text(&mut self, viewport: Vec2, input: &UiInput, text: &mut crate::text::Text) {
        std::mem::swap(&mut self.measure, text);
        self.external_fonts = true;
        self.frame(viewport, input);
        self.external_fonts = false;
        std::mem::swap(&mut self.measure, text);
    }
    /// Physical pixels per layout unit, the size text is measured at.
    pub(super) fn text_pixels(&self) -> f32 {
        self.scale * self.pixels
    }
    pub(super) fn modal_root(&self, id: UiId) -> bool {
        self.screens.iter().any(|s| s.root == id && s.modal)
    }
}
pub(super) fn intersect(a: Rect, b: Rect) -> Rect {
    let min = a.min.max(b.min);
    Rect {
        min,
        max: a.max.min(b.max).max(min),
    }
}

/// A rich node's size for Taffy, as plain text is measured: wrapped at the
/// The width a text that may wrap asks for: whole units, as the layout rounds
/// a node to them, and one a fraction too narrow would wrap its last word.
fn whole(width: f32) -> f32 {
    width.ceil()
}

/// width it is given when it wraps.
fn rich_size(
    rich: &super::rich::RichText,
    n: &Node,
    (external_fonts, pixels): (bool, f32),
    (known, available): (Size<Option<f32>>, Size<AvailableSpace>),
    text: &mut crate::text::Text,
    scratch: &mut super::rich::RichLayout,
    sizes: &mut super::retained_layout::TextSizes,
) -> Size<f32> {
    use super::rich::{Align, Base};
    let base = Base {
        font: if external_fonts { n.paint.font } else { Font::DEFAULT },
        size: n.paint.font_size,
        scale: 1.0,
        fonts: external_fonts,
        pixels,
        italic: n.italic,
    };
    let natural = sizes.natural(|| rich.layout(base, None, Align::MEASURE, text, scratch));
    let width = known.width.unwrap_or_else(|| match available.width {
        AvailableSpace::Definite(w) if n.paint.wrap => whole(natural.x).min(w.max(0.0)),
        AvailableSpace::MinContent if n.paint.wrap => sizes.min_content(|| rich.min_content(base, text)),
        _ if n.paint.wrap => whole(natural.x),
        _ => natural.x,
    });
    let mut height = if n.paint.wrap {
        sizes.wrapped(width.max(0.0), |room| {
            let height = rich.layout(base, Some(width), Align::MEASURE, text, scratch).y;
            *room = scratch.room;
            height
        })
    } else {
        natural.y
    };
    if rich.text.is_empty() && !super::widgets::keeps_line(n.widget) {
        height = 0.0;
    }
    Size {
        width,
        height: known.height.unwrap_or(height),
    }
}

/// The height of plain text `s`'s lines in layout units, measured in
/// `font` at `px` physical pixels (`k` per layout unit), wrapped in
/// `wrap` (physical pixels) when given.
fn plain_height(
    text: &mut crate::text::Text,
    s: &str,
    (font, px, k): (Font, f32, f32),
    mut wrap: Option<&mut crate::text::WrapRoom>,
) -> f32 {
    let mut height = 0.0;
    for paragraph in s.split('\n') {
        let mut rest = paragraph;
        loop {
            let end = match wrap.as_deref_mut() {
                Some(room) => wrap_end(text, rest, font, px, room),
                None => rest.len(),
            };
            height += text.layout(&rest[..end], font, px, false).y / k;
            if end == rest.len() {
                break;
            }
            rest = rest[end..].trim_start();
        }
    }
    height
}

/// Where `line` wrapped in `room` (physical pixels) ends its first line:
/// at the last space before what doesn't fit (or the first character
/// that doesn't). `room` keeps the range of widths that end it there.
pub(super) fn wrap_end(
    text: &mut crate::text::Text,
    line: &str,
    font: Font,
    size: f32,
    room: &mut crate::text::WrapRoom,
) -> usize {
    if let Some(end) = text.wrap_end_shaped_or_none(line, font, size, room) {
        return end;
    }
    let mut space = None;
    for (i, ch) in line.char_indices() {
        if ch.is_whitespace() {
            space = Some(i);
        }
        let next = i + ch.len_utf8();
        if room.exceeds(text.layout(&line[..next], font, size, false).x) {
            return space.filter(|&s| s > 0).unwrap_or(if i == 0 { next } else { i });
        }
    }
    line.len()
}

#[path = "clipboard.rs"]
mod clipboard;
