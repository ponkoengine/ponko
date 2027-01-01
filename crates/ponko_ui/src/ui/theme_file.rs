//! Named styles, and theme files (`"format": "ponko-ui-theme"`). A style is a
//! name and what it changes; [`Styles`] works out what a widget with a style
//! looks like, once for each pair, and a node only remembers which it has.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::UiImage;
use super::build::{UiTheme, follow_look, reads_badly, shades};
use super::file::{self, Takes, near};
use super::file_text::{Spot, line_of};
use super::layout::UiCorners;
use super::retained::*;
use super::sounds::OwnSound;
use super::{UiPaint, UiSounds, UiTransition};
use crate::color::{Color, contrast_of};
use crate::text::{Font, TextAlign, TextOutline, TextShadow};
use crate::texture::Texture;
use glam::Vec2;
use ponko_audio::{AudioBus, Sound};
use ponko_reflect::FieldNotes;
use ponko_reflect::parts::Part;
use ponko_reflect::{ValueSchema, schema_item};

/// What a file says first, to be known as a theme.
#[doc(hidden)]
pub const FORMAT: &str = "ponko-ui-theme";
pub(crate) const VERSION: u64 = 1;

::inventory::submit! { Part::File(|| schema_item(FORMAT, Some(&schema()), None)) }

/// What kind of file is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub enum Asset {
    Picture,
    Font,
    Sound,
    /// No file: an audio bus, by its name.
    Bus,
}

/// A file that was asked for.
#[doc(hidden)]
pub enum Loaded {
    /// It isn't there, and nothing stands in for it.
    Nothing,
    Picture(Texture),
    Font(Font),
    Sound(Sound),
    Bus(AudioBus),
}

/// The name of a style, by its place in [`Styles::names`].
pub(super) type StyleId = u16;
/// No style: the widget's own look.
pub(super) const NONE: StyleId = 0;
/// The heading of a screen ([`Ui::title`]).
pub(super) const TITLE: StyleId = 1;
/// The one button a screen is about ([`UiBuilder::primary`](super::UiBuilder::primary)).
pub(super) const PRIMARY: StyleId = 2;
/// The box that says what a key does to the thing in front of the player.
const PROMPT: StyleId = 3;
/// The last that there is without a theme file.
const BUILT_IN: StyleId = PROMPT;

/// The states a style can give a look of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub enum State {
    Hover,
    Pressed,
    Focused,
    Disabled,
    Checked,
}

const STATES: [(&str, State); 5] = [
    ("hover", State::Hover),
    ("pressed", State::Pressed),
    ("focused", State::Focused),
    ("disabled", State::Disabled),
    ("checked", State::Checked),
];

/// What a state changes of a look.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc(hidden)]
pub struct StateStyle {
    pub fill: Option<Color>,
    pub ink: Option<Color>,
    pub line: Option<Color>,
    pub width: Option<f32>,
    pub scale: Option<f32>,
    pub texture: Option<UiImage>,
}

/// What a widget with a style looks like.
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub struct Look {
    pub paint: UiPaint,
    /// By [`State`].
    pub states: [StateStyle; 5],
    /// Left, top, right, bottom.
    pub padding: Option<[f32; 4]>,
    /// The colours of its states tint its picture.
    pub tint: bool,
    /// Its color is for the picture of an image.
    pub ink_tints: bool,
    pub sound: Option<OwnSound>,
}

impl Look {
    pub fn plain(paint: UiPaint) -> Self {
        Self {
            paint,
            states: Default::default(),
            padding: None,
            tint: false,
            ink_tints: false,
            sound: None,
        }
    }

    pub fn state(&self, state: State) -> &StateStyle {
        &self.states[state as usize]
    }
}

/// What a node is before its style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub enum Base {
    /// Its widget.
    Widget,
    /// The heading of a screen ([`Ui::title`]).
    Title,
    /// Only there to hold others, a `row` of a file: nothing of a panel's.
    Bare,
}

/// Which look: the theme, the style, the widget and what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub struct Which {
    pub theme: u8,
    pub style: StyleId,
    pub widget: UiWidget,
    pub base: Base,
}

struct Key {
    name: &'static str,
    takes: Takes,
    help: &'static str,
}

macro_rules! keys {
    ($($name:literal $takes:expr, $help:literal;)*) => {
        &[$(Key { name: $name, takes: $takes, help: $help },)*]
    };
}

const STYLE_KEYS: &[Key] = {
    use Takes::*;
    keys! {
        "based_on" Text, "The style it is a change of.";
        "background" Color, "The colour of its box. `hover` and `pressed` are made from it unless they are given.";
        "color" Color, "The colour of its text. Without, it is black or white where the text could not be read.";
        "accent" Color, "The colour of what it marks or fills, and of the ring when it has the focus.";
        "border" Color, "The colour of its edge.";
        "border_width" Positive, "How wide its edge is.";
        "radius" Corners, "How round its corners are: one number, or four clockwise from the top left.";
        "text_size" Positive, "How high a line of its text is.";
        "font" File("font"), "The font of its text.";
        "text_align" Word(&["start", "center", "end"]), "Where each line of its text is.";
        "text_outline" Color, "The colour of an outline around its text.";
        "text_outline_width" Positive, "How wide that outline is, 2 unless it is said.";
        "text_shadow" Color, "The colour of a shadow under its text.";
        "text_shadow_offset" Pair, "How far right and down the shadow is, `[2, 2]` unless it is said.";
        "text_shadow_blur" Positive, "How soft the shadow's edge is.";
        "text_halo" Flag, "Whether its text has a soft edge where it lies over the game.";
        "texture" File("image"), "A picture as its background.";
        "slice" Positive, "How many pixels of the picture's edge keep their size when it is stretched.";
        "tiled" Flag, "The picture, or what is between its edges, repeats instead of being stretched.";
        "padding" Sides, "Room between its edge and what is in it: one number, `[across, down]` or `[left, top, right, bottom]`.";
        "sound" File("sound"), "What is heard when it is used, instead of the sound of `sounds`.";
        "silent" Flag, "Whether it, and what is in it, makes no sound.";
    }
};

const SOUND_KEYS: &[Key] = {
    use Takes::*;
    keys! {
        "focus" File("sound"), "The focus moved, or the mouse came over something that can be used.";
        "confirm" File("sound"), "Something was pressed, chosen or dropped.";
        "change" File("sound"), "A slider moved, or a value changed with the arrows. Without, `focus` is heard.";
        "back" File("sound"), "A screen, a window or a pop-up was closed. Without, `confirm` is heard.";
        "refused" File("sound"), "Something that is disabled was pressed.";
        "bus" Text, "The audio bus they play on; `sfx`, that of sound effects, if none is said.";
        "volume" Positive, "1 is as recorded.";
        "pitch" Positive, "How far each one's pitch is off, so that a long list doesn't sound like a machine; 0.04 if not said.";
        "gap" Positive, "The least seconds between two of them; 0.06 if not said.";
    }
};

const STATE_KEYS: &[Key] = {
    use Takes::*;
    keys! {
        "background" Color, "The colour of its box.";
        "color" Color, "The colour of its text.";
        "border" Color, "The colour of its edge; with the focus, of the ring.";
        "border_width" Positive, "How wide its edge is; with the focus, the ring.";
        "texture" File("image"), "The picture that is its background.";
        "scale" Positive, "How large it is drawn, 1 being its size.";
    }
};

const THEME_KEYS: &[Key] = {
    use Takes::*;
    keys! {
        "base" Word(&["dark", "light"]), "The look that everything not said here has.";
        "colors" Colors, "Names for colours. `accent`, `panel`, `control`, `text` and the other words of the theme are its own; every other name is yours, to be used wherever a colour can stand.";
        "font" File("font"), "The font of every text.";
        "text_size" Positive, "How high a line of text is.";
        "title_size" Positive, "How high a line of a title is.";
        "radius" Positive, "How round corners are.";
        "border_width" Positive, "How wide the edge of a control is.";
        "spacing" Positive, "The room between things and inside edges.";
        "control_height" Positive, "The least height of a button and the other controls.";
        "transition" Positive, "Seconds that a colour takes from one state to the next.";
        "press_scale" Positive, "How large a control is drawn while it is pressed, 1 being its size.";
        "tooltip_delay" Positive, "Seconds until a tooltip shows.";
        "sounds" Sounds, "What menus sound like: `focus`, `confirm`, `change`, `back` and `refused`. The engine plays them for what the player does.";
        "styles" Styles, "Looks by name: those of your own, and `button`, `label`, `slider` .. for every widget of that kind.";
    }
};

/// Every widget, for the names of their styles.
const WIDGETS: [UiWidget; 30] = {
    use UiWidget::*;
    [
        Panel,
        Label,
        Button,
        Image,
        Scroll,
        TextInput,
        Toggle,
        Slider,
        Dropdown,
        Tabs,
        Tab,
        RadioGroup,
        Radio,
        Progress,
        Spinner,
        NumberField,
        KeyBinding,
        List,
        ListItem,
        Menu,
        MenuItem,
        Split,
        Splitter,
        Window,
        WindowBar,
        ColorPicker,
        ColorArea,
        ColorSlider,
        Table,
        Chart,
    ]
};

/// The name of the style that every `widget` has.
pub(super) fn widget_style(widget: UiWidget) -> &'static str {
    match widget {
        UiWidget::Panel => "panel",
        UiWidget::Label => "label",
        UiWidget::Button => "button",
        UiWidget::Image => "image",
        UiWidget::Scroll => "scroll",
        UiWidget::TextInput => "text_input",
        UiWidget::Toggle => "toggle",
        UiWidget::Slider => "slider",
        UiWidget::Dropdown => "dropdown",
        UiWidget::Tabs => "tabs",
        UiWidget::Tab => "tab",
        UiWidget::RadioGroup => "radio_group",
        UiWidget::Radio => "radio",
        UiWidget::Progress => "progress",
        UiWidget::Spinner => "spinner",
        UiWidget::NumberField => "number_field",
        UiWidget::KeyBinding => "key_binding",
        UiWidget::List => "list",
        UiWidget::ListItem => "list_item",
        UiWidget::Menu => "menu",
        UiWidget::MenuItem => "menu_item",
        UiWidget::Split => "split",
        UiWidget::Splitter => "splitter",
        UiWidget::Window => "window",
        UiWidget::WindowBar => "window_bar",
        UiWidget::ColorPicker => "color_picker",
        UiWidget::ColorArea => "color_area",
        UiWidget::ColorSlider => "color_slider",
        UiWidget::Table => "table",
        UiWidget::Chart => "chart",
    }
}

/// A theme as its file has it; only what is right.
#[derive(Debug, Clone, Default)]
#[doc(hidden)]
pub struct ThemeFile {
    path: String,
    /// The theme's own values that it changes.
    tokens: Map<String, Value>,
    colors: Vec<(String, Color)>,
    styles: Vec<(StyleId, Map<String, Value>)>,
}

/// The styles of a [`Ui`], and what they come to.
#[doc(hidden)]
pub struct Styles {
    names: Vec<Box<str>>,
    /// Styles that no theme has and that were told.
    told: Vec<(u8, StyleId)>,
    /// Some state of some style is drawn larger or smaller.
    pub scales: bool,
    /// To look for such styles at the next frame.
    pub unsure: bool,
    /// The game's theme, then those that screens have for themselves.
    pub themes: Vec<Theme>,
    looks: Vec<(Which, Look)>,
    index: HashMap<Which, u16>,
    /// Files that styles name, once they are loaded.
    pictures: HashMap<String, Texture>,
    fonts: HashMap<String, Font>,
    sounds: HashMap<String, Sound>,
    /// The audio buses that themes name.
    buses: HashMap<String, AudioBus>,
    pub wanted: Vec<(String, Asset)>,
}

/// One theme: its values, and what its file adds to them.
#[doc(hidden)]
pub struct Theme {
    /// The game's are in [`Ui::theme`]; these are a screen's.
    pub tokens: UiTheme,
    pub file: ThemeFile,
}

impl Default for Styles {
    fn default() -> Self {
        Self {
            names: ["", "title", "primary", "prompt"].map(Box::from).to_vec(),
            told: Vec::new(),
            scales: false,
            unsure: false,
            themes: vec![Theme {
                tokens: UiTheme::default(),
                file: ThemeFile::default(),
            }],
            looks: Vec::new(),
            index: HashMap::new(),
            pictures: HashMap::new(),
            fonts: HashMap::new(),
            sounds: HashMap::new(),
            buses: HashMap::new(),
            wanted: Vec::new(),
        }
    }
}

impl Styles {
    /// The number of style `name`, given out when it is first met.
    pub fn id(&mut self, name: &str) -> StyleId {
        if let Some(at) = self.names.iter().position(|n| **n == *name) {
            return at as StyleId;
        }
        // Far more names than a game has: what comes after looks plain.
        if self.names.len() >= usize::from(StyleId::MAX) {
            return NONE;
        }
        self.names.push(name.into());
        (self.names.len() - 1) as StyleId
    }

    pub fn name(&self, style: StyleId) -> &str {
        &self.names[usize::from(style)]
    }

    pub fn look(&self, at: u16) -> &Look {
        &self.looks[usize::from(at)].1
    }

    pub fn which(&self, at: u16) -> Which {
        self.looks[usize::from(at)].0
    }

    /// Where the look `which` is, worked out if nothing had it so far.
    pub fn find(&mut self, which: Which) -> u16 {
        if let Some(&at) = self.index.get(&which) {
            return at;
        }
        let look = self.work_out(which);
        self.scales |= look.states.iter().any(|s| s.scale.is_some());
        self.looks.push((which, look));
        let at = u16::try_from(self.looks.len() - 1).expect("a style for each of the widgets");
        self.index.insert(which, at);
        at
    }

    /// Works every look out again; gives those before.
    fn anew(&mut self) -> Vec<(Which, Look)> {
        let all: Vec<(Which, Look)> = self.looks.iter().map(|(w, _)| (*w, self.work_out(*w))).collect();
        self.scales = all.iter().any(|(_, l)| l.states.iter().any(|s| s.scale.is_some()));
        std::mem::replace(&mut self.looks, all)
    }

    /// The styles that `style` is a change of, itself last. A circle ends
    /// where it closes: it was told when the file was read.
    fn chain(&self, theme: &ThemeFile, style: StyleId) -> Vec<StyleId> {
        let mut chain = vec![style];
        while let Some(base) = theme
            .keys(chain[chain.len() - 1])
            .and_then(|k| k.get("based_on"))
            .and_then(Value::as_str)
        {
            match self.names.iter().position(|n| **n == *base) {
                Some(at) if !chain.contains(&(at as StyleId)) => chain.push(at as StyleId),
                _ => break,
            }
        }
        chain.reverse();
        chain
    }

    /// The names of the styles that look `at` is made of, the first to be
    /// asked first.
    pub fn order(&self, at: u16) -> Vec<&str> {
        let which = self.which(at);
        let theme = &self.themes[usize::from(which.theme)].file;
        let mut order = Vec::new();
        let mut add = |style: StyleId| order.extend(self.chain(theme, style).into_iter().rev());
        if which.style != NONE {
            add(which.style);
        }
        if which.base == Base::Title {
            add(TITLE);
        }
        let widget = widget_style(which.widget);
        let known = self.names.iter().position(|n| **n == *widget);
        if let Some(style) = known.filter(|_| which.base != Base::Bare) {
            add(style as StyleId);
        }
        let mut names: Vec<&str> = Vec::new();
        for style in order {
            let name = self.name(style);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if which.base != Base::Bare && !names.contains(&widget) {
            names.push(widget);
        }
        names
    }

    /// Node, style, the styles that is based on, the widget's style, the
    /// theme: this is the order in which a value is looked up, so here they
    /// are put on from the last to the first.
    fn work_out(&self, which: Which) -> Look {
        let theme = &self.themes[usize::from(which.theme)];
        let t = &theme.tokens;
        let mut look = Look::plain(t.paint(which.widget));
        if which.base == Base::Bare {
            look.paint.background = Color::TRANSPARENT;
            look.paint.border_width = 0.0;
        } else if let Some(at) = self.names.iter().position(|n| **n == *widget_style(which.widget)) {
            for style in self.chain(&theme.file, at as StyleId) {
                self.put_on(&mut look, theme, style, which.widget);
            }
        }
        if which.base == Base::Title {
            for style in self.chain(&theme.file, TITLE) {
                self.put_on(&mut look, theme, style, which.widget);
            }
        }
        if which.style != NONE {
            for style in self.chain(&theme.file, which.style) {
                self.put_on(&mut look, theme, style, which.widget);
            }
        }
        // The corners of a screen's own theme.
        if which.theme != 0 && look.paint.radius.is_none() && super::widget_look::round(which.widget) {
            look.paint.radius = Some(t.radius.into());
        }
        look
    }

    fn put_on(&self, look: &mut Look, theme: &Theme, style: StyleId, widget: UiWidget) {
        let t = &theme.tokens;
        let control = super::widget_look::is_control(widget);
        let p = &mut look.paint;
        match style {
            TITLE => (p.color, p.font_size) = (t.title, t.title_size),
            PRIMARY => {
                let primary = t.primary_paint();
                p.background = primary.background;
                p.hover = primary.hover;
                p.pressed = primary.pressed;
                p.color = primary.color;
                p.accent = primary.accent;
                p.border_width = primary.border_width;
            }
            // Small, however much room the panels of menus have.
            PROMPT => look.padding = Some([t.spacing; 4]),
            _ => {}
        }
        let Some(keys) = theme.file.keys(style) else { return };
        let color = |keys: &Map<String, Value>, key: &str| theme.color(keys.get(key)?.as_str()?);
        let number = |keys: &Map<String, Value>, key: &str| Some(keys.get(key)?.as_f64()? as f32);
        let picture = |keys: &Map<String, Value>| self.pictures.get(keys.get("texture")?.as_str()?).copied();
        if let Some(texture) = picture(keys) {
            p.texture = Some(texture.into());
            p.slice = 0.0;
            if control {
                // The picture is the control: its colours are the states'.
                p.background = Color::WHITE;
                p.hover = Color::rgb(0.86, 0.86, 0.86);
                p.pressed = Color::rgb(0.7, 0.7, 0.7);
                p.disabled = Color::rgba(0.6, 0.6, 0.6, 0.5);
                look.tint = true;
            } else {
                p.background = Color::TRANSPARENT;
            }
        }
        if let Some(slice) = number(keys, "slice") {
            p.slice = slice;
        }
        if let Some(tiled) = keys.get("tiled").and_then(Value::as_bool) {
            p.tiled = tiled;
        }
        if let Some(fill) = color(keys, "background") {
            p.background = fill;
            if control && fill.a > 0.1 {
                (p.hover, p.pressed) = shades(fill);
            }
            if keys.get("color").is_none() && reads_badly(p.color, fill) {
                p.color = contrast_of(fill);
            }
        }
        if let Some(ink) = color(keys, "color") {
            p.color = ink;
            look.ink_tints = widget == UiWidget::Image;
        }
        if let Some(accent) = color(keys, "accent") {
            p.accent = accent;
        }
        if let Some(line) = color(keys, "border") {
            p.border = line;
            p.border_width = p.border_width.max(1.0);
        }
        if let Some(width) = number(keys, "border_width") {
            p.border_width = width;
        }
        if let Some(radius) = keys.get("radius").and_then(corners) {
            p.radius = Some(radius);
        }
        if let Some(size) = number(keys, "text_size") {
            p.font_size = size;
        }
        if let Some(font) = keys.get("font").and_then(Value::as_str) {
            p.font = self.fonts.get(font).copied().unwrap_or(p.font);
        }
        match (keys.get("silent"), keys.get("sound").and_then(Value::as_str)) {
            (Some(Value::Bool(true)), _) => look.sound = Some(OwnSound::Silent),
            (_, Some(sound)) => look.sound = self.sounds.get(sound).copied().map(OwnSound::Plays),
            (Some(_), None) => look.sound = None,
            (None, None) => {}
        }
        match keys.get("text_align").and_then(Value::as_str) {
            Some("start") => p.align = TextAlign::Start,
            Some("center") => p.align = TextAlign::Center,
            Some("end") => p.align = TextAlign::End,
            _ => {}
        }
        if let Some(line) = color(keys, "text_outline") {
            p.text_outline = TextOutline::new(line, 2.0);
        }
        if let Some(width) = number(keys, "text_outline_width") {
            p.text_outline.width = width;
        }
        if let Some(shade) = color(keys, "text_shadow") {
            p.text_shadow = TextShadow::new(Vec2::splat(2.0), shade);
        }
        if let Some([x, y]) = keys.get("text_shadow_offset").map(super::file_tree::pair) {
            p.text_shadow.offset = Vec2::new(x, y);
        }
        if let Some(blur) = number(keys, "text_shadow_blur") {
            p.text_shadow.blur = blur;
        }
        if let Some(halo) = keys.get("text_halo").and_then(Value::as_bool) {
            p.text_halo = halo;
        }
        if let Some(padding) = keys.get("padding") {
            look.padding = Some(super::file_tree::sides(padding));
        }
        for (name, state) in STATES {
            let Some(change) = keys.get(name) else { continue };
            let short;
            let change = match change {
                Value::Object(keys) => keys,
                // A colour alone is the box's.
                fill => {
                    short = Map::from_iter([("background".to_string(), fill.clone())]);
                    &short
                }
            };
            let s = &mut look.states[state as usize];
            if let Some(fill) = color(change, "background") {
                match state {
                    State::Hover => p.hover = fill,
                    State::Pressed => p.pressed = fill,
                    State::Disabled => p.disabled = fill,
                    State::Focused | State::Checked => s.fill = Some(fill),
                }
                s.ink = reads_badly(p.color, fill).then(|| contrast_of(fill));
            }
            s.ink = color(change, "color").or(s.ink);
            s.line = color(change, "border").or(s.line);
            s.width = number(change, "border_width").or(s.width);
            s.scale = number(change, "scale").or(s.scale);
            s.texture = picture(change).map(UiImage::from).or(s.texture);
        }
    }

    /// The names a node can have as its style.
    fn known(&self, theme: u8) -> Vec<&str> {
        let own = self.themes[usize::from(theme)]
            .file
            .styles
            .iter()
            .map(|(s, _)| self.name(*s));
        let mut names: Vec<&str> = ["primary", "title", "prompt"].into_iter().chain(own).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    fn exists(&self, theme: u8, style: StyleId) -> bool {
        style <= BUILT_IN || self.themes[usize::from(theme)].file.keys(style).is_some()
    }
}

/// Left, top, right, bottom as the layout has it.
pub(super) fn room([left, top, right, bottom]: [f32; 4]) -> taffy::Rect<taffy::LengthPercentage> {
    let length = taffy::LengthPercentage::length;
    taffy::Rect {
        left: length(left),
        top: length(top),
        right: length(right),
        bottom: length(bottom),
    }
}

#[doc(hidden)]
pub fn corners(value: &Value) -> Option<UiCorners> {
    match value {
        Value::Array(_) => {
            let r = super::file_tree::numbers(value);
            Some(UiCorners::from([*r.first()?, *r.get(1)?, *r.get(2)?, *r.get(3)?]))
        }
        one => Some((one.as_f64()? as f32).into()),
    }
}

impl ThemeFile {
    fn sounds(&self) -> Option<&Map<String, Value>> {
        self.tokens.get("sounds")?.as_object()
    }

    /// The files it names.
    fn files(&self, f: &mut dyn FnMut(&str, Asset)) {
        if let Some(sounds) = self.sounds() {
            for key in SOUND_KEYS {
                let kind = match key.takes {
                    Takes::File(_) => Asset::Sound,
                    Takes::Text => Asset::Bus,
                    _ => continue,
                };
                if let Some(name) = sounds.get(key.name).and_then(Value::as_str) {
                    f(name, kind);
                }
            }
        }
        let mut of = |keys: &Map<String, Value>| {
            for (key, kind) in [
                ("texture", Asset::Picture),
                ("font", Asset::Font),
                ("sound", Asset::Sound),
            ] {
                if let Some(name) = keys.get(key).and_then(Value::as_str) {
                    f(name, kind);
                }
            }
        };
        of(&self.tokens);
        for (_, style) in &self.styles {
            of(style);
            for (state, _) in STATES {
                if let Some(state) = style.get(state).and_then(Value::as_object) {
                    of(state);
                }
            }
        }
    }

    fn keys(&self, style: StyleId) -> Option<&Map<String, Value>> {
        self.styles.iter().find(|(s, _)| *s == style).map(|(_, keys)| keys)
    }
}

impl Theme {
    /// The names it has for colours.
    pub fn colors(&self) -> Vec<&str> {
        let own = self.file.colors.iter().map(|(name, _)| name.as_str());
        file::THEME_COLORS.into_iter().chain(own).collect()
    }

    /// A colour of a file: `#rrggbb`, a word of the theme or a name that the
    /// theme gives one.
    pub fn color(&self, text: &str) -> Option<Color> {
        let named = self.file.colors.iter().find(|(n, _)| n == text);
        named
            .map(|(_, c)| *c)
            .or_else(|| self.tokens.word(text))
            .or_else(|| text.starts_with('#').then(|| text.parse().ok()).flatten())
    }
}

impl UiTheme {
    /// The colour that a word stands for in a file.
    pub(super) fn word(&self, word: &str) -> Option<Color> {
        Some(match word {
            "transparent" => Color::TRANSPARENT,
            "panel" => self.panel,
            "control" => self.control,
            "hover" => self.hover,
            "pressed" => self.pressed,
            "disabled" => self.disabled,
            "accent" => self.accent,
            "border" => self.border,
            "text" => self.text,
            "title" => self.title,
            _ => return None,
        })
    }

    /// The theme that a file with these values is.
    fn of_file(tokens: &Map<String, Value>, colors: &[(String, Color)], font: Option<Font>) -> Self {
        let mut t = match tokens.get("base").and_then(Value::as_str) {
            Some("light") => Self::light(),
            _ => Self::dark(),
        };
        let given = |name: &str| colors.iter().find(|(n, _)| n == name).map(|(_, c)| *c);
        // What follows from a colour comes first, so that it can be said too.
        if let Some(control) = given("control") {
            (t.hover, t.pressed) = shades(control);
            t.disabled = control.with_alpha(control.a * 0.5);
        }
        if let Some(panel) = given("panel")
            && reads_badly(t.text, panel)
        {
            (t.text, t.title) = (contrast_of(panel), contrast_of(panel));
        }
        if let Some(text) = given("text") {
            t.title = text;
        }
        for (name, slot) in [
            ("panel", &mut t.panel),
            ("control", &mut t.control),
            ("hover", &mut t.hover),
            ("pressed", &mut t.pressed),
            ("disabled", &mut t.disabled),
            ("accent", &mut t.accent),
            ("border", &mut t.border),
            ("text", &mut t.text),
            ("title", &mut t.title),
        ] {
            *slot = given(name).unwrap_or(*slot);
        }
        let number = |key: &str| Some(tokens.get(key)?.as_f64()? as f32);
        t.font = font.unwrap_or(t.font);
        if let Some(size) = number("text_size") {
            t.title_size *= size / t.text_size.max(1.0);
            t.text_size = size;
        }
        t.title_size = number("title_size").unwrap_or(t.title_size);
        t.radius = number("radius").unwrap_or(t.radius);
        t.border_width = number("border_width").unwrap_or(t.border_width);
        t.spacing = number("spacing").unwrap_or(t.spacing);
        t.control_height = number("control_height").or(t.control_height);
        t.press_scale = number("press_scale").unwrap_or(t.press_scale);
        t.tooltip_delay = number("tooltip_delay").unwrap_or(t.tooltip_delay);
        t.transition = number("transition").map_or(t.transition, UiTransition::new);
        t
    }
}

/// Reads the text of a theme file: what is right in it, and what is wrong
/// with the rest.
fn read(path: &str, text: &str, styles: &mut Styles) -> Result<(ThemeFile, Vec<String>), String> {
    let json: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    file::check_format(&json, FORMAT, VERSION, "a theme")?;
    let spot = Spot::of(text);
    let mut check = Check {
        text,
        problems: Vec::new(),
        words: Vec::new(),
    };
    let mut theme = ThemeFile {
        path: path.to_string(),
        ..Default::default()
    };
    if let Some(Value::Object(colors)) = json.get("colors") {
        check.words = colors.keys().cloned().collect();
    }
    let empty = Spot::default();
    for (key, value) in json.as_object().into_iter().flatten() {
        let at = spot.member(key);
        let (start, at) = at.map_or((0, &empty), |m| (m.start, &m.value));
        if key == "format" || key == "version" || !check.right(THEME_KEYS, key, value, start, "", "a theme") {
            continue;
        }
        match (key.as_str(), value) {
            ("colors", Value::Object(colors)) => {
                for (name, color) in colors {
                    match color.as_str().and_then(|c| c.parse::<Color>().ok()) {
                        Some(color) => theme.colors.push((name.clone(), color)),
                        None => {
                            let start = at.member(name).map_or(start, |m| m.start);
                            let what = format!("\"{name}\" is {color}, but takes \"#rrggbb\" or \"#rrggbbaa\"");
                            check.say(start, "colors", &what);
                        }
                    }
                }
            }
            ("sounds", Value::Object(all)) => {
                let mut sounds = Map::new();
                for (key, value) in all {
                    let start = at.member(key).map_or(start, |m| m.start);
                    if check.right(SOUND_KEYS, key, value, start, "sounds", "it") {
                        let file = SOUND_KEYS
                            .iter()
                            .any(|k| k.name == key && matches!(k.takes, Takes::File(_)));
                        let value = if file {
                            beside(path, "sound", value)
                        } else {
                            value.clone()
                        };
                        sounds.insert(key.clone(), value);
                    }
                }
                theme.tokens.insert(key.clone(), sounds.into());
            }
            ("styles", Value::Object(all)) => {
                for (name, style) in all {
                    let (start, at) = at.member(name).map_or((start, &empty), |m| (m.start, &m.value));
                    let Value::Object(style) = style else {
                        check.say(start, name, "a style is an object, { \"background\": \"accent\" }");
                        continue;
                    };
                    let keys = check.style(path, name, style, at);
                    theme.styles.push((styles.id(name), keys));
                }
            }
            _ => {
                theme.tokens.insert(key.clone(), beside(path, key, value));
            }
        }
    }
    // What a style is based on has to be there, and not be the style.
    for (id, keys) in &theme.styles {
        let Some(base) = keys.get("based_on").and_then(Value::as_str) else {
            continue;
        };
        let name = styles.name(*id);
        let member = spot.member("styles").and_then(|s| s.value.member(name));
        let start = member.and_then(|m| m.value.member("based_on")).map_or(0, |m| m.start);
        let widget = WIDGETS.iter().any(|w| widget_style(*w) == base);
        let known = widget
            || styles
                .names
                .iter()
                .position(|n| **n == *base)
                .is_some_and(|at| at as StyleId <= BUILT_IN || theme.keys(at as StyleId).is_some());
        if !known {
            let names: Vec<&str> = theme.styles.iter().map(|(s, _)| styles.name(*s)).collect();
            let what = format!("\"based_on\": there is no style \"{base}\"{}", near(base, &names));
            check.say(start, name, &what);
            continue;
        }
        let mut circle = vec![name];
        let mut at = base;
        loop {
            if at == name {
                circle.push(name);
                check.say(
                    start,
                    name,
                    &format!("\"based_on\" goes in a circle: {}", circle.join(" > ")),
                );
                break;
            }
            // A circle further up is told of the styles that are in it.
            if circle.contains(&at) {
                break;
            }
            circle.push(at);
            let of = |name: &str| {
                let (_, keys) = theme.styles.iter().find(|(s, _)| styles.name(*s) == name)?;
                keys.get("based_on")?.as_str()
            };
            match of(at) {
                Some(next) => at = next,
                None => break,
            }
        }
    }
    Ok((theme, check.problems))
}

/// A file that a theme names: one that starts with a dot is beside it.
fn beside(path: &str, key: &str, value: &Value) -> Value {
    match (key, value) {
        ("font" | "texture" | "sound", Value::String(name)) => super::file_tree::file_beside(path, name).into(),
        _ => value.clone(),
    }
}

struct Check<'a> {
    text: &'a str,
    problems: Vec<String>,
    /// The names that the file gives colours.
    words: Vec<String>,
}

impl Check<'_> {
    fn say(&mut self, at: usize, place: &str, what: &str) {
        let line = line_of(self.text, at);
        let place = if place.is_empty() {
            String::new()
        } else {
            format!("{place}: ")
        };
        self.problems.push(format!("line {line}: {place}{what}"));
    }

    fn right(&mut self, keys: &[Key], key: &str, value: &Value, at: usize, place: &str, who: &str) -> bool {
        let Some(known) = keys.iter().find(|k| k.name == key) else {
            let names: Vec<&str> = keys.iter().map(|k| k.name).collect();
            let hint = match near(key, &names) {
                hint if hint.is_empty() => format!("; it has {}", names.join(", ")),
                hint => hint,
            };
            self.say(at, place, &format!("{who} has no key \"{key}\"{hint}"));
            return false;
        };
        if known.takes == Takes::Color
            && let Some(word) = value.as_str().filter(|w| !w.starts_with('#'))
        {
            let theme = file::THEME_COLORS.iter().copied().chain(["transparent"]);
            let words: Vec<&str> = theme.chain(self.words.iter().map(String::as_str)).collect();
            if !words.contains(&word) {
                let hint = near(word, &words);
                let what = format!("\"{key}\": there is no colour \"{word}\"{hint}");
                self.say(at, place, &what);
                return false;
            }
        }
        let Some(expected) = known.takes.refuses(value) else {
            return true;
        };
        self.say(at, place, &format!("\"{key}\" is {value}, but takes {expected}"));
        false
    }

    /// The keys of style `name` that are right.
    fn style(&mut self, path: &str, name: &str, style: &Map<String, Value>, spot: &Spot) -> Map<String, Value> {
        let mut keys = Map::new();
        for (key, value) in style {
            let (start, at) = spot
                .member(key)
                .map_or((0, Spot::default()), |m| (m.start, m.value.clone()));
            if !STATES.iter().any(|(s, _)| s == key) {
                if self.right(STYLE_KEYS, key, value, start, name, "a style") {
                    keys.insert(key.clone(), beside(path, key, value));
                }
                continue;
            }
            let place = format!("{name} > {key}");
            match value {
                Value::Object(state) => {
                    let mut change = Map::new();
                    for (key, value) in state {
                        let start = at.member(key).map_or(start, |m| m.start);
                        if self.right(STATE_KEYS, key, value, start, &place, "a state") {
                            change.insert(key.clone(), beside(path, key, value));
                        }
                    }
                    keys.insert(key.clone(), change.into());
                }
                fill => {
                    if self.right(STATE_KEYS, "background", fill, start, &place, "a state") {
                        keys.insert(key.clone(), fill.clone());
                    }
                }
            }
        }
        keys
    }
}

/// The place of a key where a new one is written.
pub(super) fn key_order(key: &str) -> usize {
    let theme = THEME_KEYS.iter().map(|k| k.name);
    let style = STYLE_KEYS.iter().map(|k| k.name).chain(STATES.map(|s| s.0));
    let mut all = ["format", "version"].into_iter().chain(theme).chain(style);
    all.position(|k| k == key).unwrap_or(usize::MAX)
}

/// What a theme file looks like, for an editor and other tools.
pub(crate) fn schema() -> ValueSchema {
    let field = |key: &Key, shape: ValueSchema| {
        let shape = ValueSchema::optional(shape).with(FieldNotes::new().help(key.help));
        (key.name.to_string(), shape)
    };
    let fields =
        |keys: &[Key]| -> Vec<(String, ValueSchema)> { keys.iter().map(|k| field(k, k.takes.schema())).collect() };
    let state = ValueSchema::any_of([Takes::Color.schema(), ValueSchema::strict_object(fields(STATE_KEYS))]);
    let mut style = fields(STYLE_KEYS);
    style.extend(STATES.map(|(name, _)| (name.to_string(), ValueSchema::optional(state.clone()))));
    let style = ValueSchema::strict_object(style);
    let mut all = vec![
        ("format".to_string(), ValueSchema::enum_of([FORMAT])),
        ("version".to_string(), ValueSchema::Unsigned),
    ];
    all.extend(THEME_KEYS.iter().map(|key| {
        let shape = match key.takes {
            Takes::Styles => ValueSchema::map(style.clone()),
            Takes::Sounds => ValueSchema::strict_object(fields(SOUND_KEYS)),
            takes => takes.schema(),
        };
        field(key, shape)
    }));
    ValueSchema::object(all)
}

/// # Themes and styles
///
/// A theme is a file (`"format": "ponko-ui-theme"`): colours with names, a
/// font, and *styles*, looks with a name. A node takes one with a word, from
/// code ([`set_style`](Self::set_style)) or from a UI file (`"style"`). A
/// saved theme file changes the running game. The guide's "Themes and styles"
/// has every key.
impl Ui {
    /// Gives this UI the theme of a file. What was made before follows it, as
    /// with [`set_theme`](Self::set_theme), and what a node says itself stays.
    ///
    /// While the game runs, a saved file changes the open screens. One that is
    /// missing or broken leaves the look as it is, and the log says what is
    /// wrong ([`file_problems`](Self::file_problems) has it too).
    /// ```no_run
    /// use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, root: ponko::ui::UiId) {
    /// ctx.ui.load_theme("ui/main.theme.json");
    /// ctx.ui.button(root, "Delete save").style("danger");
    /// # }
    /// ```
    pub fn load_theme(&mut self, path: &str) {
        let _ = self.put_theme(0, path);
        self.restyle(None);
    }

    /// Gives a node the look of style `name`: one of the theme file's
    /// ([`load_theme`](Self::load_theme)), or `primary` or `title`, which
    /// every theme has. An empty name takes it back.
    ///
    /// A value is looked up in the node itself, then in the style, in the one
    /// that is `based_on`, in the style named like the widget (`button`), and
    /// last in the theme. A name that no style has is told once, and the node
    /// looks as its widget does.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let play = ui.button(root, "Play").id();
    /// ui.set_style(play, "primary");
    /// assert_eq!(ui.style(play), Some("primary"));
    /// assert_eq!(ui.paint(play).unwrap().background, ui.theme().accent);
    /// ```
    pub fn set_style(&mut self, id: UiId, name: &str) {
        let Some(n) = self.node(id) else { return };
        let which = self.styles.which(n.look);
        let style = self.styles.id(name);
        self.styles.unsure |= style > BUILT_IN;
        self.set_which(id, Which { style, ..which });
    }

    /// The style of a node; empty without one. `None` for a removed node.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert_eq!(ui.style(root), Some(""));
    /// ```
    pub fn style(&self, id: UiId) -> Option<&str> {
        let n = self.node(id)?;
        Some(self.styles.name(self.styles.which(n.look).style))
    }

    /// The colour that `name` has in the theme: a name of the theme file's
    /// `colors`, or one of the theme's own words, such as `accent`.
    /// ```
    /// let ui = ponko::ui::Ui::default();
    /// assert_eq!(ui.theme_color("accent"), Some(ui.theme().accent));
    /// assert_eq!(ui.theme_color("danger"), None);
    /// ```
    #[must_use]
    pub fn theme_color(&self, name: &str) -> Option<Color> {
        self.styles.themes[0].color(name)
    }

    /// Gives a node another look: what it said itself stays.
    pub(super) fn set_which(&mut self, id: UiId, which: Which) {
        let to = self.styles.quiet().find(which);
        if self
            .node(id)
            .is_none_or(|n| n.look == to && (n.own_background || which.style == NONE))
        {
            return;
        }
        let Some(n) = self.nodes.get_mut(id.slot()).filter(|n| n.id == id) else {
            return;
        };
        let from = std::mem::replace(&mut n.look, to);
        let (from, to) = (self.styles.look(from), self.styles.look(to));
        follow_look(&mut n.paint, &from.paint, &to.paint);
        // A HUD that fills the window draws the background of its style.
        n.own_background |= which.style != NONE;
        let (from, to) = (from.padding, to.padding);
        self.follow_padding(id, from, to);
    }

    fn follow_padding(&mut self, id: UiId, from: Option<[f32; 4]>, to: Option<[f32; 4]>) {
        if from == to {
            return;
        }
        let Some(mut layout) = self.node_layout(id) else { return };
        // One that the node was given stays, also none.
        if !layout.fit.bare && layout.style.padding == room(from.unwrap_or_default()) {
            layout.style.padding = room(to.unwrap_or_default());
            self.set_layout(id, layout);
        }
    }

    /// The theme that a UI file names for its screen; 0, the game's, if none.
    pub(super) fn theme_of_file(&mut self, path: Option<&str>) -> u8 {
        let Some(path) = path else { return 0 };
        let themes = &self.styles.themes;
        if let Some(at) = themes.iter().skip(1).position(|t| t.file.path == path) {
            return at as u8 + 1;
        }
        if themes.len() > usize::from(u8::MAX) {
            return 0;
        }
        self.styles.themes.push(Theme {
            tokens: UiTheme::default(),
            file: ThemeFile::default(),
        });
        let at = self.styles.themes.len() - 1;
        let _ = self.put_theme(at, path);
        self.styles.themes[at].tokens = self.styles.tokens(at);
        at as u8
    }

    /// Reads theme file `path` for the theme at `at`. A broken one leaves
    /// what was.
    fn put_theme(&mut self, at: usize, path: &str) -> Result<(), String> {
        let text = self.files.read(path).map_err(|e| e.to_string());
        let (problems, done) = match text.and_then(|text| read(path, &text, &mut self.styles)) {
            Ok((file, problems)) => {
                self.styles.want(&file);
                self.styles.themes[at].file = file;
                (problems, Ok(()))
            }
            Err(why) => {
                // Followed all the same: it is the theme once it is right.
                self.styles.themes[at].file.path = path.to_string();
                (vec![why.clone()], Err(why))
            }
        };
        self.styles.unsure = true;
        self.files.say_problems(path, problems);
        done
    }

    /// Reads theme file `path` again, if it is one of this UI's.
    pub(super) fn reload_theme(&mut self, path: &str) -> Option<Result<(), String>> {
        let mut done = None;
        for at in 0..self.styles.themes.len() {
            if self.styles.themes[at].file.path == path {
                let read = self.put_theme(at, path);
                if at > 0 && read.is_ok() {
                    self.styles.themes[at].tokens = self.styles.tokens(at);
                }
                done = Some(read);
            }
        }
        if let Some(Ok(())) = done {
            self.restyle(None);
        }
        done
    }

    /// Everything follows the themes as they are now; the game's takes the
    /// values of `theme`, or those of its file.
    #[doc(hidden)]
    pub fn restyle(&mut self, theme: Option<UiTheme>) {
        let theme = theme.unwrap_or_else(|| match self.styles.themes[0].file.path.is_empty() {
            true => self.theme,
            false => self.styles.tokens(0),
        });
        self.styles.themes[0].tokens = theme;
        let old = std::mem::replace(&mut self.theme, theme);
        self.immediate_follows(&old);
        let before = self.styles.anew();
        let mut padded = Vec::new();
        for n in self.nodes.iter_mut() {
            let (from, to) = (&before[usize::from(n.look)].1, self.styles.look(n.look));
            follow_look(&mut n.paint, &from.paint, &to.paint);
            if from.padding != to.padding {
                padded.push((n.id, from.padding, to.padding));
            }
        }
        for (id, from, to) in padded {
            self.follow_padding(id, from, to);
        }
        self.rich_assets.set_colors(&self.styles.themes[0].file.colors, &theme);
        self.dress_files();
    }

    /// The theme file that names file `path`, to try again when it
    /// is there.
    #[doc(hidden)]
    pub fn theme_naming(&self, path: &str) -> Option<String> {
        let names = |t: &&Theme| {
            let mut found = false;
            t.file.files(&mut |name, _| found |= name == path);
            found
        };
        self.styles.themes.iter().find(names).map(|t| t.file.path.clone())
    }

    /// A file of a theme is loaded; `why` says what went wrong, if something
    /// did.
    #[doc(hidden)]
    pub fn style_file_loaded(&mut self, path: &str, loaded: Loaded, why: Option<String>) {
        if let (Some(why), Some(theme)) = (why, self.theme_naming(path)) {
            let mut problems = self.file_problems(&theme).to_vec();
            problems.push(why);
            self.files.say_problems(&theme, problems);
        }
        let path = path.to_string();
        match loaded {
            Loaded::Nothing => {}
            Loaded::Picture(texture) => drop(self.styles.pictures.insert(path, texture)),
            Loaded::Font(font) => drop(self.styles.fonts.insert(path, font)),
            Loaded::Sound(sound) => drop(self.styles.sounds.insert(path, sound)),
            Loaded::Bus(bus) => drop(self.styles.buses.insert(path, bus)),
        }
    }

    /// A picture got another size: what is drawn with it follows.
    pub(super) fn style_picture_resized(&mut self, now: Texture) {
        let mut any = false;
        for t in self.styles.pictures.values_mut().filter(|t| t.id == now.id) {
            *t = now;
            any = true;
        }
        if any {
            self.restyle(Some(self.theme));
        }
    }

    /// Whether node `n` stands ticked, chosen or open.
    pub(super) fn is_checked(&self, n: &Node) -> bool {
        match n.widget {
            UiWidget::Toggle | UiWidget::Radio | UiWidget::Tab => n.value >= 0.5,
            UiWidget::ListItem | UiWidget::MenuItem => self.access_state(n.id).selected,
            _ => false,
        }
    }

    /// Tells the styles that nodes have and no theme.
    pub(super) fn check_styles(&mut self) {
        if !self.styles.unsure {
            return;
        }
        self.styles.unsure = false;
        self.check_colors();
        let used = self.nodes.iter().flatten().map(|n| self.styles.which(n.look));
        let mut missing: Vec<(u8, StyleId)> = used
            .filter(|w| !self.styles.exists(w.theme, w.style))
            .map(|w| (w.theme, w.style))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        missing.retain(|m| !self.styles.told.contains(m));
        for (theme, style) in missing {
            let names = self.styles.known(theme);
            let name = self.styles.name(style);
            let hint = match near(name, &names) {
                hint if hint.is_empty() => format!("; there are {}", names.join(", ")),
                hint => hint,
            };
            let file = match self.styles.themes[usize::from(theme)].file.path.as_str() {
                "" => "no theme file is loaded (Ui::load_theme)".to_string(),
                path => format!("{path} has no such style"),
            };
            ponko_base::say!(Warn, "a UI node has the style \"{name}\", but {file}{hint}");
            self.styles.told.push((theme, style));
        }
    }
}

impl Styles {
    fn tokens(&self, at: usize) -> UiTheme {
        let file = &self.themes[at].file;
        let font = file.tokens.get("font").and_then(Value::as_str);
        UiTheme::of_file(
            &file.tokens,
            &file.colors,
            font.and_then(|f| self.fonts.get(f)).copied(),
        )
    }

    /// What menus sound like in the theme at `at`, if its file says.
    pub fn sounds(&self, at: usize) -> Option<UiSounds> {
        let keys = self.themes[at].file.sounds()?;
        let text = |key: &str| keys.get(key)?.as_str();
        let sound = |key: &str| self.sounds.get(text(key)?).copied();
        let number = |key: &str| Some(keys.get(key)?.as_f64()? as f32);
        let bus = text("bus").and_then(|name| self.buses.get(name));
        let plain = UiSounds::on_bus(bus.copied().unwrap_or_default());
        Some(UiSounds {
            focus: sound("focus"),
            confirm: sound("confirm"),
            change: sound("change"),
            back: sound("back"),
            refused: sound("refused"),
            volume: number("volume").unwrap_or(plain.volume),
            pitch: number("pitch").unwrap_or(plain.pitch),
            gap: number("gap").unwrap_or(plain.gap),
            ..plain
        })
    }

    /// Asks for the files that a theme names.
    fn want(&mut self, theme: &ThemeFile) {
        theme.files(&mut |name, kind| {
            // What is there already is loaded again at no cost: it may have
            // been missing.
            if !self.wanted.iter().any(|(n, k)| n == name && *k == kind) {
                self.wanted.push((name.to_string(), kind));
            }
        });
    }
}
