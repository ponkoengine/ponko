//! Colour pickers: a saturation and value square with a hue strip, an
//! optional opacity strip, hex, RGB and HSV fields, a palette the game
//! supplies and the colours used last. Inline ([`Ui::color_picker`]) or as
//! the pop-up of a swatch button ([`Ui::color_button`]).
//!
//! A square and a strip, not a wheel: the square's two axes are the arrow
//! keys' two axes (left and right saturation, up and down value) and the
//! strip is one more, so the d-pad reaches every colour; rectangles lay out
//! and hit-test like every other node; and the square needs no ring to
//! leave room for, so it uses the picker's whole width.
//!
//! Colours are the engine's [`Color`]: sRGB values, 0 to 1. Hue, saturation
//! and value are those sRGB values reshaped ([`Color::hsv`],
//! [`Color::to_hsv`]), as in a paint program: no linear light anywhere. The
//! RGB fields show the channels times 255, rounded; the hex field
//! `#rrggbb` (`#rrggbbaa` with opacity); hue is in degrees, saturation,
//! value and opacity in percent. The square is drawn from a texture baked
//! from those same sRGB values for its hue, so what it shows under the
//! pointer is the colour picked.

use super::build::{UiBuilder, UiLayout};
use super::retained::{Drag, Node, Screen, Ui, UiEvent, UiId, UiWidget};
use super::widgets::Popup;
use crate::camera::Rect;
use crate::color::Color;
use crate::render::batch::{SpriteInstance, uv_region};
use crate::texture::Texture;
use glam::{Vec2, vec2};
use taffy::prelude::*;

/// How much one arrow press changes saturation, value, opacity or (of the
/// whole circle) hue.
const STEP: f32 = super::access::SLIDER_STEP;
/// How many recent colours are kept.
const RECENT: usize = 12;
/// The square's texture is this many texels a side.
const SQUARE: u32 = 32;
/// The strips' textures are this many texels long.
const STRIP: u32 = 128;
/// A swatch's side, in UI units.
const SWATCH: f32 = 20.0;
/// The square's thumb's side, in UI units.
const THUMB: f32 = 12.0;

/// The built-in words: their string table keys and English.
const WORDS: [(&str, &str); 17] = [
    ("ui.color.r", "R"),
    ("ui.color.g", "G"),
    ("ui.color.b", "B"),
    ("ui.color.h", "H"),
    ("ui.color.s", "S"),
    ("ui.color.v", "V"),
    ("ui.color.a", "A"),
    ("ui.color.red", "Red"),
    ("ui.color.green", "Green"),
    ("ui.color.blue", "Blue"),
    ("ui.color.hue", "Hue"),
    ("ui.color.saturation", "Saturation"),
    ("ui.color.value", "Value"),
    ("ui.color.opacity", "Opacity"),
    ("ui.color.hex", "Hex"),
    ("ui.color.area", "Saturation and value"),
    ("ui.color.recent", "Recent"),
];
const W_HUE: usize = 10;
const W_OPACITY: usize = 13;
const W_HEX: usize = 14;
const W_AREA: usize = 15;
const W_RECENT: usize = 16;

/// What a colour picker ([`Ui::color_picker`]) or a colour button's pop-up
/// ([`Ui::color_button`]) shows. Start from `UiColorPickerOptions::default()`
/// and change what you need with the `with_*` methods.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::UiColorPickerOptions;
/// let options = UiColorPickerOptions::default()
///     .with_alpha(true)
///     .with_palette([Color::RED, Color::hex(0x2e8b57), Color::BLUE]);
/// assert!(options.alpha && options.fields);
/// assert_eq!(options.palette.len(), 3);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct UiColorPickerOptions {
    /// An opacity strip and field; without it every colour is opaque.
    /// Default off.
    pub alpha: bool,
    /// The RGB and HSV fields (and opacity's, with `alpha`). The hex field
    /// always shows. Default on.
    pub fields: bool,
    /// A row of the colours chosen last, in any picker of this UI
    /// ([`Ui::recent_colors`]). Default on.
    pub recent: bool,
    /// The game's colours, shown as a row of swatches to choose from.
    /// Default none.
    pub palette: Vec<Color>,
    /// The picker's width, in UI units. Default 240.
    pub width: f32,
    /// The saturation and value square's height, in UI units. Default 140.
    pub area_height: f32,
}

impl Default for UiColorPickerOptions {
    fn default() -> Self {
        Self {
            alpha: false,
            fields: true,
            recent: true,
            palette: Vec::new(),
            width: 240.0,
            area_height: 140.0,
        }
    }
}

impl UiColorPickerOptions {
    /// Whether it has an opacity strip and field.
    #[must_use]
    pub fn with_alpha(mut self, on: bool) -> Self {
        self.alpha = on;
        self
    }
    /// Whether it has the RGB and HSV fields.
    #[must_use]
    pub fn with_fields(mut self, on: bool) -> Self {
        self.fields = on;
        self
    }
    /// Whether it shows the recent colours.
    #[must_use]
    pub fn with_recent(mut self, on: bool) -> Self {
        self.recent = on;
        self
    }
    /// The game's palette.
    #[must_use]
    pub fn with_palette(mut self, palette: impl IntoIterator<Item = Color>) -> Self {
        self.palette = palette.into_iter().collect();
        self
    }
    /// Its width, in UI units.
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// The square's height, in UI units.
    #[must_use]
    pub fn with_area_height(mut self, height: f32) -> Self {
        self.area_height = height;
        self
    }
}

/// The nodes a colour picker is made of ([`Ui::color_picker_parts`]): to
/// focus one, name one, or read a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiColorPickerParts {
    /// The saturation and value square.
    pub area: UiId,
    /// The hue strip.
    pub hue: UiId,
    /// The opacity strip, with [`UiColorPickerOptions::alpha`].
    pub alpha: Option<UiId>,
    /// The hex text field.
    pub hex: UiId,
    /// The red, green and blue number fields, with
    /// [`UiColorPickerOptions::fields`].
    pub rgb: Option<[UiId; 3]>,
    /// The hue, saturation and value number fields.
    pub hsv: Option<[UiId; 3]>,
    /// The opacity number field, with both `fields` and `alpha`.
    pub opacity: Option<UiId>,
    /// The row of palette swatches (buttons, one per colour).
    pub palette: UiId,
    /// The row of recent colours' swatches, with
    /// [`UiColorPickerOptions::recent`].
    pub recent: Option<UiId>,
}

/// One colour picker, inline or a pop-up.
#[derive(Debug)]
struct PickerData {
    id: UiId,
    /// The colour button whose pop-up it is: its events are the button's.
    owner: Option<UiId>,
    color: Color,
    /// Hue (degrees), saturation and value, kept apart from `color` so a
    /// gray keeps its hue and black its saturation.
    hsv: [f32; 3],
    /// The colour it opened with: cancel on a pop-up puts it back.
    opened_with: Color,
    alpha: bool,
    parts: UiColorPickerParts,
    thumb: UiId,
    preview: UiId,
    /// Nodes showing a built-in word: (node, word, as its text (else its
    /// accessible name)).
    words: Vec<(UiId, usize, bool)>,
    /// The rows that follow the words' direction.
    rows: Vec<UiId>,
    palette: Vec<Color>,
    palette_dirty: bool,
    /// The recent colours' revision its row shows.
    recent_shown: u64,
    /// The words' revision it shows.
    words_shown: u64,
    /// The colour its parts show.
    synced: Option<(Color, [f32; 3])>,
    /// The hex field had the focus last frame.
    hex_focused: bool,
}

/// One colour button.
#[derive(Debug)]
struct ButtonData {
    id: UiId,
    color: Color,
    options: UiColorPickerOptions,
}

/// Which part of a picker a node is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Part {
    Area,
    Hue,
    Alpha,
}

/// What a part of a picker sent this frame, taken from the event queue.
#[derive(Debug, Clone, Copy)]
enum Sent {
    Swatch(UiId),
    Button(UiId),
    Field(UiId),
    Hex(UiId),
}

/// The colour pickers and colour buttons of a UI, and the recent colours.
#[derive(Debug, Default)]
pub(crate) struct Pickers {
    list: Vec<PickerData>,
    buttons: Vec<ButtonData>,
    recent: Vec<Color>,
    recent_revision: u64,
    /// The picker that put the newest recent colour there, while the focus
    /// stays in it: its next colour replaces it.
    recent_owner: Option<UiId>,
    words: Vec<String>,
    words_revision: u64,
    sent: Vec<Sent>,
    /// Reused for the hex text of a colour.
    hex: String,
}

/// `color` as `#rrggbb`, or `#rrggbbaa` with `alpha`.
pub(super) fn hex_of(color: Color, alpha: bool) -> String {
    let mut out = String::with_capacity(9);
    write_hex(&mut out, color, alpha);
    out
}

/// [`hex_of`] into `out`, which keeps its capacity: no allocation once it
/// has held nine bytes.
fn write_hex(out: &mut String, color: Color, alpha: bool) {
    use std::fmt::Write as _;
    let [r, g, b, a] = color.to_rgba8();
    out.clear();
    let _ = write!(out, "#{r:02x}{g:02x}{b:02x}");
    if alpha {
        let _ = write!(out, "{a:02x}");
    }
}

/// The node of `nodes` with id `id`, if it is live.
fn live(nodes: &[Option<Node>], id: UiId) -> Option<&Node> {
    nodes.get(id.slot())?.as_ref().filter(|n| n.id == id)
}

impl Pickers {
    fn word(&self, i: usize) -> &str {
        self.words.get(i).map_or(WORDS[i].1, String::as_str)
    }

    /// What `event` is, if a part of a picker or a colour button sent it.
    fn sent(&self, nodes: &[Option<Node>], event: &UiEvent) -> Option<Sent> {
        match *event {
            UiEvent::Clicked(id) => {
                if self.buttons.iter().any(|b| b.id == id) {
                    return Some(Sent::Button(id));
                }
                let row = live(nodes, id)?.parent?;
                self.list
                    .iter()
                    .any(|p| p.parts.palette == row || p.parts.recent == Some(row))
                    .then_some(Sent::Swatch(id))
            }
            UiEvent::Changed(id) => self
                .list
                .iter()
                .any(|p| {
                    p.parts.hex == id
                        || p.parts.rgb.is_some_and(|f| f.contains(&id))
                        || p.parts.hsv.is_some_and(|f| f.contains(&id))
                        || p.parts.opacity == Some(id)
                })
                .then_some(if self.list.iter().any(|p| p.parts.hex == id) {
                    Sent::Hex(UiId(usize::MAX))
                } else {
                    Sent::Field(id)
                }),
            UiEvent::Submitted(id) => self.list.iter().any(|p| p.parts.hex == id).then_some(Sent::Hex(id)),
            _ => None,
        }
    }
}

impl Ui {
    // ---- building -----------------------------------------------------------

    /// Adds a colour picker under `parent` showing `color`: a saturation and
    /// value square, a hue strip, an opacity strip (with
    /// [`alpha`](UiColorPickerOptions::alpha)), a preview and hex field,
    /// the RGB and HSV fields, the game's palette and the recent colours.
    ///
    /// Dragging in the square or a strip queues [`UiEvent::ColorChanged`]
    /// for the picker on every change and [`UiEvent::ColorCommitted`] when
    /// the pointer lets go. A key, a field, a swatch or assistive technology
    /// changes it in one step: both events. [`Ui::color`] reads the colour.
    ///
    /// With the keyboard or a gamepad, the square takes the focus: the
    /// arrows change saturation (left and right) and value (up and down).
    /// The strips take left and right; the fields take typed numbers (the
    /// hex field `#rgb`, `#rrggbb` or `#rrggbbaa`, kept with Enter or when
    /// the focus leaves it), and the swatches confirm.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColorPickerOptions, UiEvent, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let options = UiColorPickerOptions::default().with_palette([Color::RED, Color::BLUE]);
    /// let team = ui.color_picker(root, Color::hex(0x2e8b57), options).id();
    /// ui.push_modeless(root);
    /// let view = vec2(640.0, 480.0);
    /// ui.frame(view, &UiInput::default());
    /// // Click the palette's blue swatch, the second (20 units square, 4 apart).
    /// let palette = ui.color_picker_parts(team).unwrap().palette;
    /// let blue = ui.rect(palette).unwrap().min + vec2(24.0 + 10.0, 10.0);
    /// ui.frame(view, &UiInput { pointer: blue, pressed: true, held: true, ..Default::default() });
    /// ui.frame(view, &UiInput { pointer: blue, released: true, ..Default::default() });
    /// assert_eq!(ui.color(team), Some(Color::BLUE));
    /// assert!(ui.events().any(|e| e == UiEvent::ColorCommitted(team)));
    /// assert_eq!(ui.recent_colors(), &[Color::BLUE]);
    /// ```
    pub fn color_picker(&mut self, parent: UiId, color: Color, options: UiColorPickerOptions) -> UiBuilder<'_> {
        let picker = self.add_child(parent, UiWidget::ColorPicker, UiLayout::auto());
        self.build_picker(picker, color, &options, None);
        UiBuilder { ui: self, id: picker }
    }

    /// Adds a colour button under `parent`: a swatch showing `color` that
    /// opens a compact colour picker as a pop-up below it (above it when
    /// there is no room). The pop-up's changes are the button's: it queues
    /// [`UiEvent::ColorChanged`] and [`UiEvent::ColorCommitted`] for the
    /// button, and [`Ui::color`] of the button reads the colour.
    ///
    /// The pop-up closes like a dropdown's: a press outside it or confirm on
    /// its square or strips keeps the colour; cancel (Escape, a gamepad's
    /// East) puts back the colour it opened with.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColorPickerOptions, UiEvent, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let paint = ui.color_button(root, Color::RED, UiColorPickerOptions::default()).id();
    /// ui.push_modeless(root);
    /// let view = vec2(640.0, 480.0);
    /// ui.set_focus(paint);
    /// ui.frame(view, &UiInput { confirm: true, ..Default::default() }); // opens
    /// assert_eq!(ui.popup_owner(), Some(paint));
    /// ui.frame(view, &UiInput { direction: vec2(0.0, 1.0), ..Default::default() }); // darker
    /// assert!(ui.events().any(|e| e == UiEvent::ColorChanged(paint)));
    /// ui.frame(view, &UiInput { cancel: true, ..Default::default() }); // puts it back
    /// assert_eq!(ui.color(paint), Some(Color::RED));
    /// ```
    pub fn color_button(&mut self, parent: UiId, color: Color, options: UiColorPickerOptions) -> UiBuilder<'_> {
        let button = self.add_child(parent, UiWidget::Button, UiLayout::fixed(36.0, 24.0));
        let color = if options.alpha { color } else { color.with_alpha(1.0) };
        self.pickers.buttons.push(ButtonData {
            id: button,
            color,
            options,
        });
        self.paint_button(button, color);
        UiBuilder { ui: self, id: button }
    }

    /// Builds a picker's parts under `picker` (a `ColorPicker` node).
    fn build_picker(&mut self, picker: UiId, color: Color, options: &UiColorPickerOptions, owner: Option<UiId>) {
        let theme = self.theme;
        let line = theme.text_size + theme.spacing * 0.75;
        let gap = theme.spacing * 0.5;
        let width = options.width.max(120.0);
        self.restyle_picker(picker, |s| {
            s.flex_direction = FlexDirection::Column;
            s.gap = Size::length(gap);
            s.size.width = length(width);
            s.flex_shrink = 0.0;
        });
        let mut words = Vec::new();
        let mut rows = Vec::new();
        let area = self.add_child(
            picker,
            UiWidget::ColorArea,
            UiLayout::row(options.area_height.max(32.0)),
        );
        words.push((area, W_AREA, false));
        let thumb = self.add_child(
            area,
            UiWidget::Panel,
            UiLayout::unstable_custom(Style {
                position: Position::Absolute,
                size: Size::length(THUMB),
                margin: taffy::Rect {
                    left: length(-THUMB * 0.5),
                    top: length(-THUMB * 0.5),
                    right: length(0.0),
                    bottom: length(0.0),
                },
                ..Default::default()
            }),
        );
        self.set_pointer_events(thumb, false);
        if let Some(p) = self.paint_mut(thumb) {
            p.border_width = 2.0;
        }
        let hue = self.add_child(picker, UiWidget::ColorSlider, UiLayout::row(14.0));
        words.push((hue, W_HUE, false));
        let alpha = options.alpha.then(|| {
            let strip = self.add_child(picker, UiWidget::ColorSlider, UiLayout::row(14.0));
            words.push((strip, W_OPACITY, false));
            strip
        });
        let field_row = |ui: &mut Self, rows: &mut Vec<UiId>| {
            let row = ui.add_child(picker, UiWidget::Panel, UiLayout::row(line).horizontal().gap(4.0));
            if let Some(p) = ui.paint_mut(row) {
                p.background = Color::TRANSPARENT;
            }
            rows.push(row);
            row
        };
        let top = field_row(self, &mut rows);
        let preview = self.add_child(top, UiWidget::Panel, UiLayout::fixed(36.0, line));
        let hex = self.add_child(top, UiWidget::TextInput, UiLayout::auto().grow(1.0));
        self.restyle_picker(hex, |s| s.min_size.width = length(0.0));
        self.set_ime_allowed(hex, false);
        words.push((hex, W_HEX, false));
        // A label (`word`) and its number field, sharing a row.
        let number = |ui: &mut Self, row: UiId, word: usize, max: f64, words: &mut Vec<(UiId, usize, bool)>| {
            let label = ui.add_child(row, UiWidget::Label, UiLayout::auto());
            ui.set_label_vertical_center(label, true);
            words.push((label, word, true));
            let field = ui
                .number_field(row, 0.0)
                .range(0.0, max)
                .step(1.0)
                .layout(UiLayout::auto().grow(1.0))
                .id();
            ui.restyle_picker(field, |s| {
                s.flex_basis = length(0.0);
                s.min_size.width = length(0.0);
            });
            // Its name: the long word after the short one.
            words.push((field, word + 7, false));
            field
        };
        let (rgb, hsv, opacity) = if options.fields {
            let row = field_row(self, &mut rows);
            let rgb = [0, 1, 2].map(|i| number(self, row, i, 255.0, &mut words));
            let row = field_row(self, &mut rows);
            let hsv = [3, 4, 5].map(|i| number(self, row, i, if i == 3 { 360.0 } else { 100.0 }, &mut words));
            let opacity = options.alpha.then(|| {
                let row = field_row(self, &mut rows);
                number(self, row, 6, 100.0, &mut words)
            });
            (Some(rgb), Some(hsv), opacity)
        } else {
            (None, None, None)
        };
        let swatch_row = |ui: &mut Self| {
            let mut style = UiLayout::auto().horizontal().gap(4.0).into_unstable_style();
            style.flex_wrap = FlexWrap::Wrap;
            let row = ui.add_child(picker, UiWidget::Panel, UiLayout::unstable_custom(style));
            if let Some(p) = ui.paint_mut(row) {
                p.background = Color::TRANSPARENT;
            }
            row
        };
        let palette = swatch_row(self);
        let recent = options.recent.then(|| {
            let label = self.add_child(picker, UiWidget::Label, UiLayout::auto());
            words.push((label, W_RECENT, true));
            swatch_row(self)
        });
        let parts = UiColorPickerParts {
            area,
            hue,
            alpha,
            hex,
            rgb,
            hsv,
            opacity,
            palette,
            recent,
        };
        let color = if options.alpha { color } else { color.with_alpha(1.0) };
        let (h, s, v) = color.to_hsv();
        self.pickers.list.push(PickerData {
            id: picker,
            owner,
            color,
            hsv: [h, s, v],
            opened_with: color,
            alpha: options.alpha,
            parts,
            thumb,
            preview,
            words,
            rows,
            palette: options.palette.clone(),
            palette_dirty: true,
            recent_shown: u64::MAX,
            words_shown: u64::MAX,
            synced: None,
            hex_focused: false,
        });
        // The built-in words follow the language from the next frame.
        self.locale.dirty = true;
    }

    /// Changes node `id`'s Taffy style with `f` when that changes it.
    fn restyle_picker(&mut self, id: UiId, f: impl FnOnce(&mut Style)) {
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

    /// A colour button's paint: its colour in every state.
    fn paint_button(&mut self, button: UiId, color: Color) {
        let border = self.theme.border_width.max(1.0);
        if let Some(p) = self.paint_mut(button) {
            p.background = color;
            p.hover = color;
            p.pressed = color;
            p.border_width = border;
        }
        let mut hex = std::mem::take(&mut self.pickers.quiet().hex);
        write_hex(&mut hex, color, color.a < 1.0);
        if let Some(n) = self.node_mut(button) {
            n.access_description.clone_from(&hex);
        }
        self.pickers.quiet().hex = hex;
    }

    // ---- reading and changing ------------------------------------------------

    fn picker_index(&self, id: UiId) -> Option<usize> {
        self.pickers.list.iter().position(|p| p.id == id)
    }

    /// The colour of a colour picker or a colour button; `None` for other
    /// nodes.
    pub fn color(&self, id: UiId) -> Option<Color> {
        if let Some(i) = self.picker_index(id) {
            return Some(self.pickers.list[i].color);
        }
        self.pickers.buttons.iter().find(|b| b.id == id).map(|b| b.color)
    }

    /// Sets the colour of a colour picker or a colour button (its pop-up
    /// too, if open) from code; queues no event. A picker without
    /// [opacity](UiColorPickerOptions::alpha) makes it opaque.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColorPickerOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let paint = ui.color_picker(root, Color::RED, UiColorPickerOptions::default()).id();
    /// ui.set_color(paint, Color::hex(0x336699));
    /// assert_eq!(ui.color(paint), Some(Color::hex(0x336699)));
    /// ```
    pub fn set_color(&mut self, id: UiId, color: Color) {
        if let Some(i) = self.picker_index(id) {
            self.apply_color(i, color);
            return;
        }
        let Some(b) = self.pickers.buttons.iter_mut().find(|b| b.id == id) else {
            return;
        };
        let color = if b.options.alpha { color } else { color.with_alpha(1.0) };
        b.color = color;
        self.paint_button(id, color);
        if let Some(i) = self.pickers.list.iter().position(|p| p.owner == Some(id)) {
            self.apply_color(i, color);
        }
    }

    /// Replaces the palette a colour picker or a colour button's pop-up
    /// shows.
    pub fn set_color_palette(&mut self, id: UiId, palette: impl IntoIterator<Item = Color>) {
        let palette: Vec<Color> = palette.into_iter().collect();
        if let Some(b) = self.pickers.buttons.iter_mut().find(|b| b.id == id) {
            b.options.palette.clone_from(&palette);
        }
        let owner = Some(id);
        for p in self.pickers.list.iter_mut().filter(|p| p.id == id || p.owner == owner) {
            p.palette.clone_from(&palette);
            p.palette_dirty = true;
        }
    }

    /// The nodes a colour picker is made of; `None` for other nodes.
    pub fn color_picker_parts(&self, picker: UiId) -> Option<UiColorPickerParts> {
        self.picker_index(picker).map(|i| self.pickers.list[i].parts)
    }

    /// The colours chosen last in this UI's pickers, newest first (at most
    /// 12): save them with the game's settings and give them back with
    /// [`set_recent_colors`](Self::set_recent_colors). A colour joins when
    /// it is committed; the colours one picker commits while it keeps the
    /// focus count as one, the last.
    pub fn recent_colors(&self) -> &[Color] {
        &self.pickers.recent
    }

    /// Replaces the recent colours (newest first; at most 12 are kept).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// ui.set_recent_colors([Color::RED, Color::GREEN]);
    /// assert_eq!(ui.recent_colors(), &[Color::RED, Color::GREEN]);
    /// ```
    pub fn set_recent_colors(&mut self, colors: impl IntoIterator<Item = Color>) {
        let p = &mut self.pickers;
        p.recent.clear();
        p.recent.extend(colors.into_iter().take(RECENT));
        p.recent_revision += 1;
        p.recent_owner = None;
    }

    /// Sets picker `i`'s colour; a gray keeps its hue, black its
    /// saturation. True if the colour changed.
    fn apply_color(&mut self, i: usize, color: Color) -> bool {
        let p = &mut self.pickers.list[i];
        let color = if p.alpha { color } else { color.with_alpha(1.0) };
        let (h, s, v) = color.to_hsv();
        let [old_h, old_s, _] = p.hsv;
        p.hsv = match (s > 0.0, v > 0.0) {
            (true, _) => [h, s, v],
            (false, true) => [old_h, 0.0, v],
            (false, false) => [old_h, old_s, 0.0],
        };
        let changed = p.color != color;
        p.color = color;
        changed
    }

    /// Sets picker `i`'s hue, saturation, value and opacity. True if the
    /// colour changed.
    fn apply_hsv(&mut self, i: usize, [h, s, v]: [f32; 3], a: f32) -> bool {
        let p = &mut self.pickers.list[i];
        let a = if p.alpha { a.clamp(0.0, 1.0) } else { 1.0 };
        let hsv = [h.clamp(0.0, 360.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)];
        let color = Color::hsv(hsv[0], hsv[1], hsv[2]).with_alpha(a);
        let changed = p.color != color;
        p.hsv = hsv;
        p.color = color;
        changed
    }

    /// Queues picker `i`'s events (its button's, for a pop-up):
    /// `ColorChanged` if it `changed`, and `ColorCommitted` if `commit`,
    /// which also makes it a recent colour.
    fn color_sent(&mut self, i: usize, changed: bool, commit: bool) {
        let p = &self.pickers.list[i];
        let (picker, color) = (p.id, p.color);
        let target = p.owner.unwrap_or(picker);
        if let Some(owner) = p.owner
            && let Some(b) = self.pickers.buttons.iter_mut().find(|b| b.id == owner)
        {
            b.color = color;
            self.paint_button(owner, color);
        }
        if changed {
            self.events.push(UiEvent::ColorChanged(target));
        }
        if commit {
            self.events.push(UiEvent::ColorCommitted(target));
            self.add_recent(picker, color);
        }
    }

    /// `color`, committed in `picker`, becomes the newest recent colour.
    fn add_recent(&mut self, picker: UiId, color: Color) {
        let p = &mut self.pickers;
        if p.recent_owner == Some(picker) && !p.recent.is_empty() {
            p.recent.remove(0);
        }
        p.recent.retain(|&c| c != color);
        p.recent.insert(0, color);
        p.recent.truncate(RECENT);
        p.recent_revision += 1;
        p.recent_owner = Some(picker);
    }

    /// The picker `id` is a square or strip of, and which.
    fn part_of(&self, id: UiId) -> Option<(usize, Part)> {
        self.pickers.list.iter().enumerate().find_map(|(i, p)| {
            if p.parts.area == id {
                Some((i, Part::Area))
            } else if p.parts.hue == id {
                Some((i, Part::Hue))
            } else if p.parts.alpha == Some(id) {
                Some((i, Part::Alpha))
            } else {
                None
            }
        })
    }

    /// What drawing part `id` needs: which part, the colour, hue,
    /// saturation and value.
    pub(super) fn color_part(&self, id: UiId) -> Option<(Part, Color, [f32; 3])> {
        let (i, part) = self.part_of(id)?;
        let p = &self.pickers.list[i];
        Some((part, p.color, p.hsv))
    }

    // ---- input ------------------------------------------------------------------

    /// A press on `id`: the square or a strip is held.
    pub(super) fn color_press(&self, id: UiId) -> Option<Drag> {
        self.part_of(id).map(|_| Drag::Color(id))
    }

    /// Square or strip `id` set from `pointer`; true if the colour changed.
    fn color_at(&mut self, id: UiId, pointer: Vec2) -> Option<(usize, bool)> {
        let (i, part) = self.part_of(id)?;
        if !self.interactive(id) {
            return None;
        }
        let r = self.rect(id)?;
        let f = ((pointer - r.min) / r.size().max(Vec2::ONE)).clamp(Vec2::ZERO, Vec2::ONE);
        let p = &self.pickers.list[i];
        let [mut h, mut s, mut v] = p.hsv;
        let mut a = p.color.a;
        match part {
            Part::Area => (s, v) = (f.x, 1.0 - f.y),
            Part::Hue => h = f.x * 360.0,
            Part::Alpha => a = f.x,
        }
        Some((i, self.apply_hsv(i, [h, s, v], a)))
    }

    /// The pointer drags in square or strip `id`.
    pub(super) fn drag_color(&mut self, id: UiId, pointer: Vec2) {
        if let Some((i, true)) = self.color_at(id, pointer) {
            self.color_sent(i, true, false);
        }
    }

    /// The pointer let go of square or strip `id`: the colour is committed.
    pub(super) fn release_color(&mut self, id: UiId, pointer: Vec2) {
        if let Some((i, changed)) = self.color_at(id, pointer) {
            self.color_sent(i, changed, true);
        }
    }

    /// The arrows on a focused square or strip. False for an axis it
    /// doesn't use: the focus moves instead.
    pub(super) fn color_direction(&mut self, id: UiId, direction: Vec2) -> bool {
        let Some((i, part)) = self.part_of(id) else {
            return false;
        };
        let p = &self.pickers.list[i];
        let [mut h, mut s, mut v] = p.hsv;
        let mut a = p.color.a;
        let sign = |x: f32| (x > 0.0) as i32 as f32 - (x < 0.0) as i32 as f32;
        match part {
            Part::Area => {
                s += sign(direction.x) * STEP;
                v -= sign(direction.y) * STEP;
            }
            _ if direction.x == 0.0 => return false,
            Part::Hue => h = (h + sign(direction.x) * STEP * 360.0).clamp(0.0, 360.0),
            Part::Alpha => a += sign(direction.x) * STEP,
        }
        let changed = self.apply_hsv(i, [h, s, v], a);
        if changed {
            self.color_sent(i, true, true);
        }
        true
    }

    /// Confirm on a square or strip: a pop-up closes, keeping its colour.
    pub(super) fn color_confirm(&mut self, id: UiId) {
        let Some((i, _)) = self.part_of(id) else { return };
        let root = self.pickers.list[i].id;
        if self.widgets.popup.is_some_and(|p| p.root == root) {
            self.close_popup();
        }
    }

    /// Assistive technology sets a strip's value (0 to 1).
    pub(super) fn color_access_value(&mut self, id: UiId, value: f32) {
        let Some((i, part)) = self.part_of(id) else { return };
        let p = &self.pickers.list[i];
        let [mut h, s, v] = p.hsv;
        let mut a = p.color.a;
        let value = value.clamp(0.0, 1.0);
        match part {
            Part::Hue => h = value * 360.0,
            Part::Alpha => a = value,
            Part::Area => return,
        }
        if self.apply_hsv(i, [h, s, v], a) {
            self.color_sent(i, true, true);
        }
    }

    /// Cancel with a colour pop-up open: its colour goes back to what it
    /// opened with.
    pub(super) fn cancel_color_popup(&mut self) {
        let Some(root) = self.widgets.popup.map(|p| p.root) else {
            return;
        };
        let Some(i) = self.picker_index(root) else { return };
        let back = self.pickers.list[i].opened_with;
        if self.apply_color(i, back) {
            let p = &self.pickers.list[i];
            if self.pickers.recent_owner == Some(p.id) && !self.pickers.recent.is_empty() {
                // What it committed while open doesn't stay recent.
                self.pickers.recent.remove(0);
                self.pickers.recent_revision += 1;
                self.pickers.recent_owner = None;
            }
            self.color_sent(i, true, false);
            if let Some(owner) = self.pickers.list[i].owner {
                self.events.push(UiEvent::ColorCommitted(owner));
            }
        }
    }

    /// Opens colour button `button`'s picker as a pop-up below it.
    fn open_color_popup(&mut self, button: UiId) {
        let Some(b) = self.pickers.buttons.iter().find(|b| b.id == button) else {
            return;
        };
        let (color, options) = (b.color, b.options.clone());
        self.close_popup();
        let theme = self.theme;
        let pad = theme.spacing * 0.5;
        let root = self.add(
            UiWidget::ColorPicker,
            UiLayout::unstable_custom(Style {
                position: Position::Absolute,
                padding: taffy::Rect::length(pad),
                ..Default::default()
            }),
        );
        if let Some(p) = self.paint_mut(root) {
            p.background = theme.control;
            p.border_width = theme.border_width.max(1.0);
        }
        self.build_picker(root, color, &options, Some(button));
        self.screens.push(Screen {
            root,
            modal: false,
            saved_focus: self.focus.or(Some(button)),
        });
        self.pressed = None;
        self.drag = None;
        self.hovered = None;
        self.widgets.popup = Some(Popup {
            root,
            owner: button,
            context: false,
        });
        // Laid out once to learn its height, then placed below the button,
        // or above it when there is no room below.
        let viewport = self.viewport;
        self.layout(viewport);
        let scale = self.scale;
        let size = self.rect(root).map_or(Vec2::ZERO, |r| r.size()) / scale;
        let at = self.rect(button).unwrap_or_default();
        let view = viewport / scale;
        let mut pos = vec2(at.min.x, at.max.y) / scale + vec2(0.0, 4.0);
        if pos.y + size.y > view.y {
            pos.y = at.min.y / scale - 4.0 - size.y;
        }
        let pos = pos.min(view - size).max(Vec2::ZERO);
        self.restyle_picker(root, |s| {
            s.inset = taffy::Rect {
                left: length(pos.x),
                top: length(pos.y),
                right: auto(),
                bottom: auto(),
            };
        });
        self.layout(viewport);
        let area = self.pickers.list.last().map(|p| p.parts.area);
        self.focus = area.filter(|&a| self.can_focus(a));
        self.widgets.focus_by_keys = true;
    }

    // ---- bookkeeping --------------------------------------------------------------

    /// The end of a frame: what the pickers' swatches, fields and colour
    /// buttons sent becomes colours (their own events are taken out), a hex
    /// field the focus left is read, and the recent colours' run ends when
    /// the focus leaves its picker.
    pub(super) fn frame_pickers(&mut self) {
        if self.pickers.list.is_empty() && self.pickers.buttons.is_empty() {
            return;
        }
        let mut sent = std::mem::take(&mut self.pickers.quiet().sent);
        sent.clear();
        let (pickers, nodes) = (&self.pickers, &self.nodes);
        self.events.rewrite(|e| match pickers.sent(nodes, &e) {
            Some(Sent::Hex(id)) if id == UiId(usize::MAX) => None,
            Some(s) => {
                sent.push(s);
                None
            }
            None => Some(e),
        });
        for &s in &sent {
            match s {
                Sent::Button(button) => self.open_color_popup(button),
                Sent::Swatch(swatch) => {
                    let Some(row) = self.parent(swatch) else { continue };
                    let Some(i) = self
                        .pickers
                        .list
                        .iter()
                        .position(|p| p.parts.palette == row || p.parts.recent == Some(row))
                    else {
                        continue;
                    };
                    let color = self.paint(swatch).map_or(Color::WHITE, |p| p.background);
                    let changed = self.apply_color(i, color);
                    self.color_sent(i, changed, true);
                }
                Sent::Field(field) => self.read_field(field),
                Sent::Hex(hex) => self.read_hex(hex),
            }
        }
        self.pickers.quiet().sent = sent;
        // A hex field the focus left keeps what was typed.
        for i in 0..self.pickers.list.len() {
            let hex = self.pickers.list[i].parts.hex;
            let focused = self.focus == Some(hex);
            if std::mem::replace(&mut self.pickers.quiet().list[i].hex_focused, focused) && !focused {
                self.read_hex(hex);
            }
        }
        if let Some(owner) = self.pickers.recent_owner
            && !self.focus.is_some_and(|f| self.is_under(f, owner))
        {
            self.pickers.recent_owner = None;
        }
    }

    /// Whether `id` is `ancestor` or under it.
    fn is_under(&self, id: UiId, ancestor: UiId) -> bool {
        let mut at = Some(id);
        while let Some(a) = at {
            if a == ancestor {
                return true;
            }
            at = self.parent(a);
        }
        false
    }

    /// A number field of a picker changed: the colour follows it.
    fn read_field(&mut self, field: UiId) {
        let Some(i) = self.pickers.list.iter().position(|p| {
            p.parts.rgb.is_some_and(|f| f.contains(&field))
                || p.parts.hsv.is_some_and(|f| f.contains(&field))
                || p.parts.opacity == Some(field)
        }) else {
            return;
        };
        let parts = self.pickers.list[i].parts;
        let n = |ui: &Self, id: UiId| ui.number(id).unwrap_or_default() as f32;
        let color = self.pickers.list[i].color;
        let changed = if let Some(rgb) = parts.rgb.filter(|f| f.contains(&field)) {
            let c = Color::rgba(
                n(self, rgb[0]) / 255.0,
                n(self, rgb[1]) / 255.0,
                n(self, rgb[2]) / 255.0,
                color.a,
            );
            self.apply_color(i, c)
        } else if let Some(hsv) = parts.hsv.filter(|f| f.contains(&field)) {
            let hsv = [n(self, hsv[0]), n(self, hsv[1]) / 100.0, n(self, hsv[2]) / 100.0];
            self.apply_hsv(i, hsv, color.a)
        } else {
            let a = n(self, field) / 100.0;
            self.apply_color(i, color.with_alpha(a))
        };
        // Its fields show what it is now, the one typed in included.
        self.pickers.list[i].synced = None;
        if changed {
            self.color_sent(i, true, true);
        }
    }

    /// A hex field was kept: the colour follows it if it reads as one, else
    /// it shows the colour again.
    fn read_hex(&mut self, hex: UiId) {
        let Some(i) = self.pickers.list.iter().position(|p| p.parts.hex == hex) else {
            return;
        };
        let parsed = self.text(hex).and_then(|t| t.trim().parse::<Color>().ok());
        self.pickers.list[i].synced = None;
        // The text names the colour it shows (rounded to 8 bits): nothing
        // was typed, so the exact colour stays.
        let shown = self.pickers.list[i].color.to_rgba8();
        if let Some(color) = parsed
            && color.to_rgba8() != shown
            && self.apply_color(i, color)
        {
            self.color_sent(i, true, true);
        }
    }

    /// Before layout: each picker's parts show its colour (the thumb's place,
    /// the square's hue, the strips' values, the fields), its swatch rows
    /// their colours and its words the language's.
    pub(super) fn sync_pickers(&mut self) {
        for i in 0..self.pickers.list.len() {
            if self.node(self.pickers.list[i].id).is_none() {
                continue;
            }
            if self.pickers.list[i].words_shown != self.pickers.words_revision {
                self.sync_picker_words(i);
            }
            if self.pickers.list[i].palette_dirty {
                self.pickers.list[i].palette_dirty = false;
                let (row, palette) = {
                    let p = &self.pickers.list[i];
                    (p.parts.palette, p.palette.clone())
                };
                self.fill_swatches(row, &palette);
            }
            let revision = self.pickers.recent_revision;
            if let Some(row) = self.pickers.list[i].parts.recent
                && self.pickers.list[i].recent_shown != revision
            {
                self.pickers.list[i].recent_shown = revision;
                let recent = self.pickers.recent.clone();
                self.fill_swatches(row, &recent);
            }
            let p = &self.pickers.list[i];
            let state = (p.color, p.hsv);
            if p.synced == Some(state) {
                continue;
            }
            self.pickers.list[i].synced = Some(state);
            self.sync_picker_parts(i);
        }
    }

    /// Picker `i`'s parts show its colour.
    fn sync_picker_parts(&mut self, i: usize) {
        let p = &self.pickers.list[i];
        let (color, [h, s, v], parts, thumb, preview, alpha) = (p.color, p.hsv, p.parts, p.thumb, p.preview, p.alpha);
        let opaque = color.with_alpha(1.0);
        self.restyle_picker(thumb, |st| {
            st.inset = taffy::Rect {
                left: percent(s),
                top: percent(1.0 - v),
                right: auto(),
                bottom: auto(),
            };
        });
        // A ring that shows on light and dark colours alike.
        let ring = if v > 0.6 && s < 0.5 { Color::BLACK } else { Color::WHITE };
        if let Some(pt) = self.paint_mut(thumb) {
            pt.background = opaque;
            pt.border = ring;
        }
        if let Some(pt) = self.paint_mut(parts.area) {
            pt.background = Color::hsv(h, 1.0, 1.0);
        }
        if let Some(n) = self.node_mut(parts.hue) {
            n.value = (h / 360.0).clamp(0.0, 1.0);
        }
        if let Some(strip) = parts.alpha {
            if let Some(n) = self.node_mut(strip) {
                n.value = color.a;
            }
            if let Some(pt) = self.paint_mut(strip) {
                pt.color = opaque;
            }
        }
        if let Some(pt) = self.paint_mut(preview) {
            pt.background = color;
            pt.hover = color;
        }
        let mut hex = std::mem::take(&mut self.pickers.quiet().hex);
        write_hex(&mut hex, color, alpha);
        if let Some(n) = self.node_mut(parts.area) {
            n.access_description.clone_from(&hex);
        }
        if self.focus != Some(parts.hex) && self.text(parts.hex) != Some(hex.as_str()) {
            self.set_text(parts.hex, &hex);
        }
        self.pickers.quiet().hex = hex;
        let [r, g, b, _] = color.to_rgba8();
        let mut numbers = [None; 7];
        if let Some(rgb) = parts.rgb {
            for (k, (field, value)) in rgb.into_iter().zip([r, g, b]).enumerate() {
                numbers[k] = Some((field, f64::from(value)));
            }
        }
        if let Some(hsv) = parts.hsv {
            let values = [h.round() % 360.0, (s * 100.0).round(), (v * 100.0).round()];
            for (k, (field, value)) in hsv.into_iter().zip(values).enumerate() {
                numbers[3 + k] = Some((field, f64::from(value)));
            }
        }
        if let Some(field) = parts.opacity {
            numbers[6] = Some((field, f64::from((color.a * 100.0).round())));
        }
        for (field, value) in numbers.into_iter().flatten() {
            if self.focus != Some(field) && self.number(field) != Some(value) {
                self.set_number(field, value);
            }
        }
    }

    /// Picker `i`'s words in the current language, and its rows facing
    /// their direction.
    fn sync_picker_words(&mut self, i: usize) {
        self.pickers.list[i].words_shown = self.pickers.words_revision;
        let words = std::mem::take(&mut self.pickers.list[i].words);
        for &(node, word, as_text) in &words {
            let text = self.pickers.word(word).to_string();
            if as_text {
                if self.text(node) != Some(text.as_str()) {
                    self.set_text(node, &text);
                }
            } else if let Some(n) = self.node_mut(node) {
                n.access_name = text;
            }
        }
        self.pickers.list[i].words = words;
        let rtl = crate::text::Text::is_rtl(self.pickers.word(0));
        let direction = if rtl {
            FlexDirection::RowReverse
        } else {
            FlexDirection::Row
        };
        for k in 0..self.pickers.list[i].rows.len() {
            let row = self.pickers.list[i].rows[k];
            self.restyle_picker(row, |s| {
                s.flex_direction = direction;
                s.direction = taffy::Direction::Ltr;
            });
        }
    }

    /// Swatch row `row` shows `colors`, one button each.
    fn fill_swatches(&mut self, row: UiId, colors: &[Color]) {
        while let Some(&last) = self.node(row).and_then(|n| n.children.last()) {
            self.remove(last);
        }
        let border = self.theme.border_width;
        for &color in colors {
            let swatch = self.add_child(row, UiWidget::Button, UiLayout::fixed(SWATCH, SWATCH));
            if let Some(p) = self.paint_mut(swatch) {
                p.background = color;
                p.hover = color;
                p.pressed = color;
                p.border_width = border;
            }
            let name = hex_of(color, color.a < 1.0);
            if let Some(n) = self.node_mut(swatch) {
                n.access_name = name;
            }
        }
        let shown = if colors.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        self.restyle_picker(row, |s| s.display = shown);
    }

    /// A node is being removed: forget it as a picker or a colour button.
    pub(super) fn picker_removed(&mut self, id: UiId) {
        let p = &mut self.pickers;
        p.list.retain(|d| d.id != id);
        p.buttons.retain(|b| b.id != id);
        if p.recent_owner == Some(id) {
            p.recent_owner = None;
        }
    }

    /// The built-in words in `strings`' language.
    pub(super) fn localize_pickers(&mut self, strings: &crate::locale::Strings) {
        let p = &mut self.pickers;
        p.words.resize(WORDS.len(), String::new());
        for (word, (key, english)) in p.words.iter_mut().zip(WORDS) {
            super::window::builtin_text(strings, key, english, word);
        }
        p.words_revision += 1;
    }
}

/// The colour pickers' gradient textures, made and kept by the drawing.
#[derive(Debug, Default)]
pub(crate) struct ColorTextures {
    /// The hue circle along a strip.
    hue: Option<Texture>,
    /// White from clear to opaque along a strip.
    ramp: Option<Texture>,
    /// Each square's colours for the hue it was baked for.
    squares: Vec<Square>,
    /// Reused for baking.
    pixels: Vec<u8>,
    /// Every texture made or updated, with its pixels, for the offscreen
    /// render tests, whose rig has no renderer to make them.
    #[cfg(all(test, feature = "window", feature = "3d"))]
    pub(crate) uploads: Vec<(crate::texture::Texture, Vec<u8>)>,
}

/// A square's texture.
#[derive(Debug)]
struct Square {
    area: UiId,
    texture: Texture,
    hue: f32,
}

/// The part of a `texels`-long texture between its first and last texels'
/// centres: a quad drawn with it starts and ends exactly on the colours
/// baked at the ends.
fn centres(texels: u32) -> f32 {
    0.5 / texels as f32
}

impl crate::ctx::Ctx {
    /// What a colour picker's square or strip draws in its `content` box.
    pub(super) fn draw_color_parts(&mut self, ui: &Ui, id: UiId, content: Rect, z: f32) {
        let Some((part, color, [h, _, _])) = ui.color_part(id) else {
            return;
        };
        let Some(n) = ui.node(id) else { return };
        let scale = ui.scale();
        match part {
            Part::Area => {
                let texture = self.color_square(ui, id, h);
                let edge = centres(SQUARE);
                self.color_quad(
                    texture,
                    content,
                    [edge, edge],
                    [1.0 - 2.0 * edge; 2],
                    Color::WHITE,
                    z + 0.3,
                );
            }
            Part::Hue => {
                let texture = self.color_strip(true);
                let edge = centres(STRIP);
                self.color_quad(
                    texture,
                    content,
                    [edge, 0.5],
                    [1.0 - 2.0 * edge, 0.0],
                    Color::WHITE,
                    z + 0.3,
                );
                self.color_strip_thumb(content, n.value, scale, z);
            }
            Part::Alpha => {
                // A checkerboard under the colour, from clear to opaque.
                let cell = (content.size().y * 0.5).max(1.0);
                let (light, dark) = (Color::rgb(0.8, 0.8, 0.8), Color::rgb(0.55, 0.55, 0.55));
                let mut x = content.min.x;
                let mut column = 0;
                while x < content.max.x {
                    let w = cell.min(content.max.x - x);
                    for row in 0..2 {
                        let fill = if (column + row) % 2 == 0 { light } else { dark };
                        let y = content.min.y + row as f32 * cell;
                        let h = cell.min(content.max.y - y);
                        self.gfx.ui_fill(Rect::new(x, y, w, h), fill, z + 0.25);
                    }
                    x += cell;
                    column += 1;
                }
                let texture = self.color_strip(false);
                let edge = centres(STRIP);
                let tint = color.with_alpha(1.0);
                self.color_quad(texture, content, [edge, 0.5], [1.0 - 2.0 * edge, 0.0], tint, z + 0.3);
                self.color_strip_thumb(content, n.value, scale, z);
            }
        }
    }

    /// A strip's thumb at `value` along it: a white bar edged in black.
    fn color_strip_thumb(&mut self, content: Rect, value: f32, scale: f32, z: f32) {
        let x = content.min.x + value.clamp(0.0, 1.0) * content.size().x;
        let (outer, inner) = (4.0 * scale, 2.0 * scale);
        let tall = content.size().y + 4.0 * scale;
        let top = content.min.y - 2.0 * scale;
        self.gfx
            .ui_fill(Rect::new(x - outer * 0.5, top, outer, tall), Color::BLACK, z + 0.5);
        self.gfx.ui_fill(
            Rect::new(x - inner * 0.5, top + scale, inner, tall - 2.0 * scale),
            Color::WHITE,
            z + 0.55,
        );
    }

    /// `texture`'s part from `uv` `size` big, stretched over `rect`.
    fn color_quad(&mut self, texture: Texture, rect: Rect, uv: [f32; 2], size: [f32; 2], tint: Color, z: f32) {
        if rect.size().cmple(Vec2::ZERO).any() {
            return;
        }
        self.gfx.ui_list.push(
            texture.id,
            z,
            SpriteInstance::new(rect.min.into(), rect.size().into(), [0.0, 0.0], 0.0, tint.to_rgba8())
                .with_uv(uv_region(uv, size)),
        );
    }

    /// Makes the gradient textures every picker of the UI draws with, as
    /// size-only handles with no renderer, recording their pixels in
    /// [`ColorTextures::uploads`]: the offscreen render tests' rig uploads
    /// them before drawing.
    #[cfg(all(test, feature = "window", feature = "3d"))]
    pub(crate) fn make_color_textures_for_tests(&mut self) {
        if self.ui.pickers.list.is_empty() {
            return;
        }
        let headless = self.gfx.headless;
        self.gfx.headless = true;
        let ui = std::mem::take(&mut self.ui);
        self.color_strip(true);
        self.color_strip(false);
        for i in 0..ui.pickers.list.len() {
            let area = ui.pickers.list[i].parts.area;
            if let Some((_, _, [h, _, _])) = ui.color_part(area) {
                self.color_square(&ui, area, h);
            }
        }
        self.ui = ui;
        self.gfx.headless = headless;
    }

    /// The hue strip's texture (`hue`), or the clear-to-white ramp's.
    fn color_strip(&mut self, hue: bool) -> Texture {
        let colors = &mut self.ui_state.colors;
        if let Some(t) = if hue { colors.hue } else { colors.ramp } {
            return t;
        }
        let mut pixels = std::mem::take(&mut colors.pixels);
        pixels.clear();
        for x in 0..STRIP {
            let f = x as f32 / (STRIP - 1) as f32;
            let rgba = if hue {
                Color::hsv(f * 360.0, 1.0, 1.0).to_rgba8()
            } else {
                Color::WHITE.with_alpha(f).to_rgba8()
            };
            pixels.extend_from_slice(&rgba);
        }
        let texture = self.gfx.make_texture(STRIP, 1, &pixels);
        let colors = &mut self.ui_state.colors;
        #[cfg(all(test, feature = "window", feature = "3d"))]
        colors.uploads.push((texture, pixels.clone()));
        colors.pixels = pixels;
        if hue {
            colors.hue = Some(texture);
        } else {
            colors.ramp = Some(texture);
        }
        texture
    }

    /// Square `area`'s texture, baked for hue `h` (degrees): saturation
    /// from left to right, value from top to bottom, sRGB values as
    /// [`Color::hsv`] gives them. A square that is gone gives its texture
    /// to the next one.
    fn color_square(&mut self, ui: &Ui, area: UiId, h: f32) -> Texture {
        let colors = &mut self.ui_state.colors;
        let index = match colors.squares.iter().position(|s| s.area == area) {
            Some(i) => i,
            None => match colors.squares.iter().position(|s| ui.node(s.area).is_none()) {
                Some(i) => {
                    colors.squares[i].area = area;
                    colors.squares[i].hue = f32::NAN;
                    i
                }
                None => {
                    let blank = vec![0u8; (SQUARE * SQUARE * 4) as usize];
                    let texture = self.gfx.make_texture(SQUARE, SQUARE, &blank);
                    let colors = &mut self.ui_state.colors;
                    colors.squares.push(Square {
                        area,
                        texture,
                        hue: f32::NAN,
                    });
                    colors.squares.len() - 1
                }
            },
        };
        let colors = &mut self.ui_state.colors;
        let square = &colors.squares[index];
        let texture = square.texture;
        if square.hue == h {
            return texture;
        }
        let mut pixels = std::mem::take(&mut colors.pixels);
        pixels.clear();
        let last = (SQUARE - 1) as f32;
        for y in 0..SQUARE {
            for x in 0..SQUARE {
                let rgba = Color::hsv(h, x as f32 / last, 1.0 - y as f32 / last).to_rgba8();
                pixels.extend_from_slice(&rgba);
            }
        }
        self.gfx.update_engine_texture(texture, &pixels);
        let colors = &mut self.ui_state.colors;
        #[cfg(all(test, feature = "window", feature = "3d"))]
        colors.uploads.push((texture, pixels.clone()));
        colors.pixels = pixels;
        colors.squares[index].hue = h;
        texture
    }
}
