//! The on-screen keyboard: how a player without keys types a name.
//!
//! It opens by itself when a controller confirms a text field, is drawn with
//! the UI's own widgets in the game's theme, and what it types reaches the
//! field with the events of a real keyboard. Where the system has a keyboard
//! of its own (a phone, a Steam Deck), that one opens instead.
#![deny(missing_docs)]

mod rows;

use glam::{Vec2, vec2};

use super::{Ui, UiEvent, UiId, UiInput, UiLayout, UiPaint, UiWidget};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::input::{GamepadButton, Glyph, Key, MouseButton};
use rows::{DIGITS, LATIN, Rows, SIGNS, accents, capital, rows};

/// When the engine's on-screen keyboard opens ([`Ui::set_onscreen_keyboard`]).
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OnscreenKeyboard {
    /// When the player has no other keys: they confirm a text or number
    /// field with a controller, or tap one in a browser. A phone's own
    /// keyboard, and Steam's on a Steam Deck, come first. The default.
    #[default]
    Auto,
    /// Whenever the player clicks, taps or confirms a text or number field:
    /// a kiosk, a game played with the mouse alone.
    Always,
    /// Never: the game has a keyboard of its own, or wants none.
    Never,
}

/// What the UI knows of the on-screen keyboard.
#[derive(Debug, Default)]
pub(super) struct Typing {
    pub mode: OnscreenKeyboard,
    /// Confirming a field, clicking one, asks for the keyboard.
    pub confirm_asks: bool,
    pub click_asks: bool,
    /// The field it is asked for.
    pub asked: Option<UiId>,
    /// The field it types into, while it is open.
    pub field: Option<UiId>,
    /// The root that is moved up so that a field shows above the keyboard,
    /// and how far, in window units.
    pub lifted: Option<(UiId, f32)>,
}

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Act {
    /// Types the letter; a small one, which the shift key makes a capital.
    Type(char),
    Shift,
    /// Letters, or digits and signs.
    Signs,
    /// Latin letters, or the language's own.
    Latin,
    Space,
    Left,
    Right,
    Delete,
    Done,
}

/// The shift key: off, for one letter, or until it is pressed again.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Shift {
    #[default]
    Off,
    Once,
    Lock,
}

/// What the keys were made for: made again when it differs.
#[derive(Debug, Clone, PartialEq)]
struct Made {
    signs: bool,
    latin: bool,
    pad: Option<crate::input::ControllerFamily>,
    view: Vec2,
}

/// The letters that holding a key offers.
#[derive(Debug)]
struct Strip {
    root: UiId,
    keys: Vec<(UiId, char)>,
    /// Pressing the key typed its letter already: the chosen one replaces it.
    typed: bool,
}

/// The open keyboard's nodes, and what is pressed on it.
#[derive(Debug)]
pub(crate) struct Board {
    root: UiId,
    /// The strip across the window that the keys lie on: it hides what the
    /// lifted screen leaves empty.
    back: UiId,
    card: UiId,
    keys: Vec<(UiId, Act)>,
    /// A number field's keyboard: digits alone.
    digits: bool,
    /// Whether it has a minus and a point.
    minus: bool,
    point: bool,
    language: String,
    signs: bool,
    latin: bool,
    shift: Shift,
    made: Option<Made>,
    strip: Option<Strip>,
    /// The key that is held, for how long, and whether its letter is typed.
    held: Option<(UiId, f32, bool)>,
    /// How long the controller's delete button is held.
    deleting: f32,
    /// How high it is, in window units.
    height: f32,
}

/// Seconds a key is held until it offers its other letters.
const HOLD: f32 = 0.45;
/// Seconds between two letters that a held delete button takes.
const REPEAT: f32 = 0.06;
/// Room around the keys and between them, in UI units.
const PADDING: f32 = 10.0;
const GAP: f32 = 6.0;
/// The largest a key gets, in UI units.
const LARGEST: Vec2 = Vec2::new(64.0, 50.0);
/// What the words on the keys are called in the string tables, and in
/// English.
const WORDS: [(&str, &str); 7] = [
    ("ui.keyboard.shift", "Shift"),
    ("ui.keyboard.delete", "Delete"),
    ("ui.keyboard.space", "Space"),
    ("ui.keyboard.done", "Done"),
    ("ui.keyboard.left", "Left"),
    ("ui.keyboard.right", "Right"),
    ("ui.keyboard.title", "Keyboard"),
];

impl Ui {
    /// Sets when the engine's on-screen keyboard opens. As it is
    /// ([`OnscreenKeyboard::Auto`]) it does when a controller confirms a
    /// text or number field, so a game that has one needs no call.
    ///
    /// The keyboard has the letters of the game's language, digits for a
    /// number field, and other letters (é, ß) on a key that is held. On a
    /// controller, West deletes, North types a space, Start is done and East
    /// closes it. The field reports [`UiEvent::Changed`] and
    /// [`UiEvent::Submitted`] as with a real keyboard, and its screen moves
    /// up while the keyboard would cover it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::OnscreenKeyboard;
    /// Game::new("chat", 1, 1).run_headless_with(0, |ctx| {
    ///     // This game draws a keyboard of its own.
    ///     ctx.ui.set_onscreen_keyboard(OnscreenKeyboard::Never);
    /// });
    /// ```
    pub fn set_onscreen_keyboard(&mut self, when: OnscreenKeyboard) {
        self.typing.mode = when;
    }

    /// When the engine's on-screen keyboard opens.
    #[must_use]
    pub fn onscreen_keyboard(&self) -> OnscreenKeyboard {
        self.typing.mode
    }

    /// The field that the on-screen keyboard types into, while it is open.
    #[must_use]
    pub fn onscreen_keyboard_field(&self) -> Option<UiId> {
        self.typing.field
    }

    /// The field that takes what is typed: the on-screen keyboard's, else
    /// the one with the focus.
    pub(super) fn typed_into(&self) -> Option<UiId> {
        self.typing.field.or(self.focus)
    }

    /// The player confirms (or clicks) field `id`: whether that asks for the
    /// on-screen keyboard.
    pub(super) fn asks_for_keyboard(&mut self, id: UiId, click: bool) -> bool {
        let asks = if click {
            self.typing.click_asks
        } else {
            self.typing.confirm_asks
        };
        let asks = asks && self.typing.field.is_none();
        if asks {
            self.typing.quiet().asked = Some(id);
        }
        asks
    }

    /// The root that node `id` is in.
    fn root_of(&self, mut id: UiId) -> UiId {
        while let Some(up) = self.parent(id) {
            id = up;
        }
        id
    }

    /// Moves the screen of the field that is typed into up, until the field
    /// shows above what covers the window's lower `covered` units.
    fn lift_field(&mut self, covered: f32) {
        let field = self.typed_into().filter(|&id| {
            covered > 0.0 && matches!(self.widget(id), Some(UiWidget::TextInput | UiWidget::NumberField))
        });
        let lifted = field.and_then(|id| {
            let (root, rect) = (self.root_of(id), self.rect(id)?);
            let now = self.typing.lifted.filter(|l| l.0 == root).map_or(0.0, |l| l.1);
            let room = self.viewport.y - covered - 12.0 * self.scale;
            // Its top stays in the window.
            let up = (rect.max.y + now - room).min(rect.min.y + now).round();
            (up > 0.0).then_some((root, up))
        });
        if self.typing.lifted != lifted {
            self.typing.lifted = lifted;
        }
    }

    /// Whether `field` is there, can be used, and is on a screen that shows.
    fn takes_keys(&self, field: UiId) -> bool {
        let root = self.root_of(field);
        self.node(field).is_some_and(|n| n.enabled) && (self.is_screen(root) || self.huds.contains(&root))
    }

    /// Whether the letter before the caret of `field` is a capital.
    fn capital_before_caret(&self, field: UiId) -> bool {
        self.node(field)
            .and_then(|n| n.text[..n.caret.min(n.text.len())].chars().next_back())
            .is_some_and(char::is_uppercase)
    }

    /// Types `text` into `field`, after taking `back` letters away.
    fn type_text(&mut self, field: UiId, text: &str, back: bool) {
        let steps = super::navigation::KeySteps {
            backspace: back,
            ..Default::default()
        };
        let mut input = UiInput::default();
        input.text.push_str(text);
        match self.widget(field) {
            Some(UiWidget::TextInput) => self.edit(field, &input, steps, false),
            Some(UiWidget::NumberField) => {
                self.type_number(field, &input, back);
            }
            _ => {}
        }
    }

    /// Moves the caret of `field` one letter.
    fn step_caret(&mut self, field: UiId, by: f32) {
        if self.widget(field) == Some(UiWidget::TextInput) {
            let steps = super::navigation::KeySteps {
                direction: vec2(by, 0.0),
                ..Default::default()
            };
            self.edit(field, &UiInput::default(), steps, false);
        }
    }
}

/// The colour of the card under the keys: the panels', darker, so that it is
/// told from the menu above, which doesn't show through.
fn card_color(panel: Color) -> Color {
    let light = panel.r * 0.3 + panel.g * 0.6 + panel.b * 0.1 > 0.5;
    let by = if light { 0.86 } else { 0.5 };
    Color {
        r: panel.r * by,
        g: panel.g * by,
        b: panel.b * by,
        a: 1.0,
    }
}

/// Where the keys go: `(what it does, how wide it is in keys)`, row by row.
fn plan(board: &Board, letters: &Rows) -> Vec<Vec<(Act, f32)>> {
    let typed = |row: &str| row.chars().map(|c| (Act::Type(c), 1.0)).collect::<Vec<_>>();
    if board.digits {
        let has = |c: &char| match c {
            '-' => board.minus,
            '.' => board.point,
            _ => true,
        };
        let mut plan: Vec<_> = DIGITS
            .iter()
            .map(|row| row.chars().filter(has).map(|c| (Act::Type(c), 1.0)).collect::<Vec<_>>())
            .collect();
        plan.push(vec![(Act::Delete, 1.5), (Act::Done, 1.5)]);
        return plan;
    }
    let shown = if board.signs { &SIGNS } else { &letters.letters };
    let mut plan = vec![typed("1234567890"), typed(shown[0]), typed(shown[1])];
    let cased = |row: &str| row.chars().any(|c| capital(c, &board.language) != c);
    let mut last = Vec::new();
    if !board.signs && cased(shown[0]) {
        last.push((Act::Shift, 1.6));
    }
    last.extend(typed(shown[2]));
    last.push((Act::Delete, 1.6));
    plan.push(last);
    let mut below = vec![(Act::Signs, 1.6)];
    let wide = |plan: &[Vec<(Act, f32)>]| {
        let width = |row: &Vec<(Act, f32)>| row.iter().map(|k| k.1).sum::<f32>();
        plan.iter().map(width).fold(0.0, f32::max)
    };
    let mut used = 1.6 + 2.0 + 2.0;
    if rows(&board.language).other_alphabet && !board.signs {
        below.push((Act::Latin, 1.6));
        used += 1.6;
    }
    below.push((Act::Space, wide(&plan) - used));
    below.extend([(Act::Left, 1.0), (Act::Right, 1.0), (Act::Done, 2.0)]);
    plan.push(below);
    plan
}

impl Ctx {
    /// Before the UI's frame: whether using a field asks for the keyboard,
    /// with the device the player has in their hands now.
    pub(super) fn follow_typing_device(&mut self) {
        let mode = self.ui.typing.mode;
        // The system opens its own.
        let phone = cfg!(any(target_os = "ios", target_os = "android"));
        let pad = self.input.last_device().gamepad().is_some();
        let finger = self.input.touch.pointer_is_touch;
        let steam = finger && self.steam_types();
        let (confirm, click) = match mode {
            OnscreenKeyboard::Never => (false, false),
            OnscreenKeyboard::Always => (true, true),
            OnscreenKeyboard::Auto => (pad && !phone, steam || finger && cfg!(target_arch = "wasm32")),
        };
        let typing = self.ui.typing.quiet();
        (typing.confirm_asks, typing.click_asks) = (confirm, click);
    }

    /// Whether Steam has a keyboard to show: on a Steam Deck.
    fn steam_types(&self) -> bool {
        #[cfg(feature = "steam")]
        {
            crate::steam::typing(&self.world).is_some_and(|steam| steam.is_steam_deck())
        }
        #[cfg(not(feature = "steam"))]
        false
    }

    /// Opens Steam's keyboard over `field`; its keys arrive as typed text.
    fn open_steam_keyboard(&mut self, field: UiId) -> bool {
        #[cfg(feature = "steam")]
        if self.ui.typing.mode == OnscreenKeyboard::Auto
            && let Some(steam) = crate::steam::typing(&self.world)
        {
            use crate::steam::SteamTextMode;
            let mode = match self.ui.widget(field) {
                Some(UiWidget::NumberField) => SteamTextMode::Numeric,
                _ => SteamTextMode::SingleLine,
            };
            let pixels = self.gfx.scale_factor;
            let r = self.ui.rect(field).unwrap_or_default();
            let (at, size) = (r.min * pixels, r.size() * pixels);
            if steam.show_floating_keyboard(mode, at.x as i32, at.y as i32, size.x as i32, size.y as i32) {
                self.ui.set_focus(field);
                return true;
            }
        }
        #[cfg(not(feature = "steam"))]
        let _ = field;
        false
    }

    /// Engine side, after each pass of the retained UI: the on-screen
    /// keyboard opens where it was asked for, and types.
    pub(crate) fn update_onscreen_keyboard(&mut self) {
        if let Some(field) = self.ui.typing.quiet().asked.take()
            && self.ui_state.keyboard.is_none()
            && !self.open_steam_keyboard(field)
        {
            self.open_keyboard(field);
        }
        let mut height = 0.0;
        if let Some(mut board) = self.ui_state.keyboard.take() {
            if self.run_keyboard(&mut board) {
                height = board.height;
                self.ui_state.keyboard = Some(board);
            } else {
                self.close_keyboard(&board);
            }
        }
        self.window.cover_with_keyboard(height);
        let covered = self.window.keyboard_inset();
        if covered > 0.0 || self.ui.typing.lifted.is_some() {
            self.ui.lift_field(covered);
        }
    }

    fn open_keyboard(&mut self, field: UiId) {
        let digits = self.ui.widget(field) == Some(UiWidget::NumberField);
        let (min, _, step) = self.ui.number_range(field).unwrap_or((0.0, 0.0, 1.0));
        let strings = self.world.get_resource::<crate::locale::Strings>();
        let language = strings.map_or("en", |s| s.language()).to_owned();
        let ui = &mut self.ui;
        let clear = UiPaint {
            background: Color::TRANSPARENT,
            border_width: 0.0,
            ..ui.theme().paint(UiWidget::Panel)
        };
        let root = ui
            .root()
            .layout(UiLayout::fill().mirrored(false))
            .paint(clear)
            .name("ui.keyboard")
            .id();
        let color = card_color(ui.theme().panel);
        let back = ui.panel(root).paint(clear).background(color).id();
        let card = ui.panel(back).paint(clear).id();
        ui.push_modeless(root);
        ui.typing.field = Some(field);
        self.ui_state.keyboard = Some(Box::new(Board {
            root,
            back,
            card,
            keys: Vec::new(),
            digits,
            minus: min < 0.0,
            point: step.fract() != 0.0,
            language,
            signs: false,
            latin: false,
            // A name starts with a capital.
            shift: match ui.text(field) {
                Some("") => Shift::Once,
                _ => Shift::Off,
            },
            made: None,
            strip: None,
            held: None,
            deleting: 0.0,
            height: 0.0,
        }));
    }

    /// The word on a key, in the game's language.
    fn keyboard_word(&self, at: usize) -> String {
        let (key, english) = WORDS[at];
        let mut word = String::new();
        match self.world.get_resource::<crate::locale::Strings>() {
            Some(strings) => super::window::builtin_text(strings, key, english, &mut word),
            None => word.push_str(english),
        }
        word
    }

    /// Makes the keys for how the window, the page and the device are now.
    fn make_keys(&mut self, board: &mut Board) {
        let pad = self.input.last_device().gamepad();
        let family = pad.map(|p| self.input.gamepad_family(p));
        let scale = self.ui.scale().max(1e-3);
        let whole = self.ui.viewport / scale;
        let safe = self.window.safe_area().size() / scale;
        let view = safe.min(whole);
        let made = Made {
            signs: board.signs,
            latin: board.latin,
            pad: family,
            view,
        };
        if board.made.as_ref() == Some(&made) {
            return;
        }
        let had = board.keys.iter().find(|k| Some(k.0) == self.ui.focus()).map(|k| k.1);
        for (id, _) in board.keys.drain(..) {
            self.ui.remove(id);
        }
        board.held = None;
        let letters = if board.latin { &LATIN } else { rows(&board.language) };
        let plan = plan(board, letters);
        let columns = plan
            .iter()
            .map(|row| row.iter().map(|k| k.1).sum::<f32>())
            .fold(0.0, f32::max);
        let rows = plan.len() as f32;
        let wide = view.x - 2.0 * PADDING - GAP * (columns - 1.0);
        let key = vec2(
            (wide / columns).min(LARGEST.x),
            // Half of the window stays for the field and what is around it.
            ((view.y * 0.56 - 2.0 * PADDING + GAP) / rows - GAP).clamp(18.0, LARGEST.y),
        );
        let step = key + Vec2::splat(GAP);
        let size = vec2(columns * step.x - GAP, rows * step.y - GAP) + Vec2::splat(2.0 * PADDING);
        // The keys stay in the safe area; the strip goes to the edges.
        let area = self.window.safe_area();
        let under = (self.ui.viewport.y - area.max.y).max(0.0);
        board.height = size.y * scale + under;
        let aside = (area.center().x - self.ui.viewport.x * 0.5) / scale;
        let strip = UiLayout::fixed(whole.x, board.height / scale).padding(0.0);
        self.ui.set_layout(board.back, strip.pin(super::UiPin::Bottom));
        let keys = UiLayout::fixed(size.x, size.y)
            .pin(super::UiPin::Top)
            .offset(aside, 0.0);
        self.ui.set_layout(board.card, keys.mirrored(false));
        let text_size = (key.y * 0.46).min(key.x * 0.62).min(22.0);
        // A word is as wide as one and a half keys allow.
        let word_size = text_size.min(key.x * 0.3).max(9.0);
        // The controller's own button on the key it stands for.
        let picture = |ctx: &mut Ctx, button| {
            let family = family.filter(|_| key.x > 40.0)?;
            let names = ctx.ui.widgets.names.clone();
            let texture = ctx.gfx.glyph_picture(Glyph::Button(family, button), names.keys());
            let name = match button {
                GamepadButton::West => "ui.keyboard.west",
                GamepadButton::North => "ui.keyboard.north",
                _ => "ui.keyboard.start",
            };
            ctx.ui.set_inline_image(name, texture);
            Some(name)
        };
        for (y, row) in plan.iter().enumerate() {
            let width = row.iter().map(|k| k.1).sum::<f32>();
            let mut x = PADDING + (columns - width) * 0.5 * step.x;
            for &(act, keys) in row {
                let word = |at| self.keyboard_word(at);
                let (text, name, button) = match act {
                    Act::Type(c) => (c.to_string(), None, None),
                    Act::Shift => (word(0), None, None),
                    Act::Signs if board.signs => ("ABC".into(), None, None),
                    Act::Signs => ("?#+".into(), None, None),
                    Act::Latin if board.latin => (rows_name(&board.language), None, None),
                    Act::Latin => ("ABC".into(), None, None),
                    Act::Delete => (word(1), None, Some(GamepadButton::West)),
                    Act::Space => (word(2), None, Some(GamepadButton::North)),
                    Act::Done => (word(3), None, Some(GamepadButton::Start)),
                    Act::Left => ("<".into(), Some(word(4)), None),
                    Act::Right => (">".into(), Some(word(5)), None),
                };
                let button = button.and_then(|b| picture(self, b));
                let letter = matches!(act, Act::Type(_) | Act::Left | Act::Right);
                let layout = UiLayout::fixed(keys * step.x - GAP, key.y)
                    .padding(0.0)
                    .offset(x, PADDING + y as f32 * step.y)
                    .mirrored(false);
                x += keys * step.x;
                let made =
                    self.ui
                        .button(board.card, &text)
                        .layout(layout)
                        .size(if letter { text_size } else { word_size });
                let made = if act == Act::Done { made.primary() } else { made };
                let id = made.id();
                if let Some(picture) = button {
                    let (side, text) = (word_size * 1.5, text.replace('[', "[["));
                    let shown = format!("[size={side}][img={picture} alt=\"\"][/size] {text}");
                    self.ui.set_rich(id, true);
                    self.ui.set_text(id, shown);
                    self.ui.set_accessible_name(id, &text);
                }
                if let Some(name) = name {
                    self.ui.set_accessible_name(id, name);
                }
                board.keys.push((id, act));
            }
        }
        board.made = Some(made);
        self.show_shift(board);
        // The focus stays on its key; a new keyboard starts in its middle.
        let first = had.unwrap_or(match board.keys.len() {
            _ if board.digits => Act::Type('5'),
            _ => plan[2][plan[2].len() / 2].0,
        });
        let to = board.keys.iter().find(|k| k.1 == first).or(board.keys.last());
        if let Some(&(id, _)) = to {
            // The focus goes to what was laid out.
            self.ui.layout(self.ui.viewport);
            self.ui.set_focus(id);
        }
    }

    /// The letters as the shift key makes them, and the key itself lit.
    fn show_shift(&mut self, board: &Board) {
        let accent = self.ui.theme().accent;
        for &(id, act) in &board.keys {
            match act {
                Act::Type(c) => {
                    let shown = board.shifted(c);
                    let mut bytes = [0; 4];
                    self.ui.set_text(id, shown.encode_utf8(&mut bytes));
                }
                Act::Shift => {
                    let Some(mut paint) = self.ui.paint(id) else { continue };
                    (paint.border, paint.border_width) = match board.shift {
                        Shift::Off => {
                            let theme = self.ui.theme().paint(UiWidget::Button);
                            (theme.border, theme.border_width)
                        }
                        Shift::Once => (accent, 1.5),
                        Shift::Lock => (accent, 3.0),
                    };
                    self.ui.set_paint(id, paint);
                }
                _ => {}
            }
        }
    }

    /// One pass of the open keyboard; false when it is done.
    fn run_keyboard(&mut self, board: &mut Board) -> bool {
        let Some(field) = self.ui.typing.field.filter(|&f| self.ui.takes_keys(f)) else {
            return false;
        };
        if !self.ui.is_screen(board.root) {
            // East, Escape, or the game: what was typed stays.
            return false;
        }
        self.make_keys(board);
        // Real keys: the player has some after all.
        let typed = self.input.typed_text().chars().any(|c| !c.is_control());
        if typed && self.ui.typing.mode == OnscreenKeyboard::Auto {
            let text = self.input.typed_text().to_owned();
            while self.keyboard_click(board).is_some() {}
            self.ui.type_text(field, &text, false);
            return false;
        }
        while let Some(id) = self.keyboard_click(board) {
            let from_strip = board.strip.as_ref().and_then(|strip| {
                let key = strip.keys.iter().find(|k| k.0 == id)?;
                Some((key.1, strip.typed))
            });
            if let Some((letter, replaces)) = from_strip {
                self.close_strip(board);
                self.ui.type_text(field, "", replaces);
                self.type_letter(board, field, letter);
                continue;
            }
            let Some(&(_, act)) = board.keys.iter().find(|k| k.0 == id) else {
                continue;
            };
            if let Act::Type(_) = act {
                board.held = Some((id, 0.0, true));
            }
            if !self.press_key(board, field, act) {
                return false;
            }
        }
        if let Some(strip) = &board.strip
            && !self.ui.is_screen(strip.root)
        {
            self.close_strip(board);
        }
        self.hold_key(board);
        self.pad_shortcuts(board, field)
    }

    /// The next key of the keyboard that was pressed.
    fn keyboard_click(&mut self, board: &Board) -> Option<UiId> {
        let strip = board.strip.as_ref();
        let ours = |id: UiId| {
            id == board.root
                || board.keys.iter().any(|k| k.0 == id)
                || strip.is_some_and(|s| s.root == id || s.keys.iter().any(|k| k.0 == id))
        };
        loop {
            // Nobody else hears of its keys.
            match self.ui.events.take(|e| ours(e.node()))? {
                UiEvent::Clicked(id) => return Some(id),
                _ => continue,
            }
        }
    }

    /// Types `letter` as the shift key makes it.
    fn type_letter(&mut self, board: &mut Board, field: UiId, letter: char) {
        let mut bytes = [0; 4];
        self.ui.type_text(field, letter.encode_utf8(&mut bytes), false);
        if board.shift == Shift::Once {
            board.shift = Shift::Off;
            self.show_shift(board);
        }
    }

    /// Takes a letter away. The first of a text is a capital again.
    fn delete_letter(&mut self, board: &mut Board, field: UiId) {
        self.ui.type_text(field, "", true);
        if board.shift == Shift::Off && self.ui.text(field) == Some("") {
            board.shift = Shift::Once;
            self.show_shift(board);
        }
    }

    /// Does what a key does; false when the player is done.
    fn press_key(&mut self, board: &mut Board, field: UiId, act: Act) -> bool {
        match act {
            Act::Type(c) => {
                let letter = board.shifted(c);
                self.type_letter(board, field, letter);
            }
            Act::Shift => {
                board.shift = match board.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once => Shift::Lock,
                    Shift::Lock => Shift::Off,
                };
                self.show_shift(board);
            }
            Act::Signs => {
                board.signs = !board.signs;
                self.make_keys(board);
            }
            Act::Latin => {
                board.latin = !board.latin;
                self.make_keys(board);
            }
            Act::Space => self.ui.type_text(field, " ", false),
            Act::Left => self.ui.step_caret(field, -1.0),
            Act::Right => self.ui.step_caret(field, 1.0),
            Act::Delete => self.delete_letter(board, field),
            Act::Done => {
                self.leave_keyboard(board);
                self.ui.typing.quiet().confirm_asks = false;
                self.ui.confirm(field);
                return false;
            }
        }
        true
    }

    /// The buttons of a controller that need no key: West deletes, North
    /// types a space, Start is done. False when the player is done.
    fn pad_shortcuts(&mut self, board: &mut Board, field: UiId) -> bool {
        let pads = self.input.gamepads().to_vec();
        let pressed = |ctx: &Self, b| pads.iter().any(|&p| ctx.input.gamepad_pressed(p, b));
        if board.strip.is_some() {
            return true;
        }
        if pressed(self, GamepadButton::West) {
            board.deleting = 0.0;
            self.delete_letter(board, field);
        } else if pads.iter().any(|&p| self.input.gamepad_down(p, GamepadButton::West)) {
            let before = board.deleting;
            board.deleting += self.ui.widgets.dt;
            let steps = |t: f32| ((t - self.ui.navigation().repeat_delay) / REPEAT).ceil().max(0.0);
            if steps(board.deleting) > steps(before) {
                self.delete_letter(board, field);
            }
        }
        if pressed(self, GamepadButton::North) && !board.digits {
            self.ui.type_text(field, " ", false);
        }
        !pressed(self, GamepadButton::Start) || self.press_key(board, field, Act::Done)
    }

    /// A key that is held long enough offers its other letters.
    fn hold_key(&mut self, board: &mut Board) {
        if board.strip.is_some() || board.digits {
            return;
        }
        let confirm = self.ui.navigation().confirm;
        let confirms = self.input.key_down(Key::Enter)
            || self
                .input
                .gamepads()
                .iter()
                .any(|&p| self.input.gamepad_down(p, confirm));
        let pointed = self.ui.pressed.filter(|_| self.input.mouse_down(MouseButton::Left));
        let held = match (board.held, pointed) {
            (Some((id, for_, true)), None) if confirms => Some((id, for_, true)),
            (Some((id, for_, false)), Some(on)) if id == on => Some((id, for_, false)),
            (_, Some(on)) => Some((on, 0.0, false)),
            _ => None,
        };
        board.held = held;
        let Some((id, time, typed)) = &mut board.held else {
            return;
        };
        *time += self.ui.widgets.dt;
        if *time < HOLD {
            return;
        }
        let (id, typed) = (*id, *typed);
        board.held = None;
        let Some(&(_, Act::Type(letter))) = board.keys.iter().find(|k| k.0 == id) else {
            return;
        };
        let offered = accents(letter);
        if !offered.is_empty() {
            self.open_strip(board, id, offered, typed);
        }
    }

    /// Shows `offered` in a row above key `over`.
    fn open_strip(&mut self, board: &mut Board, over: UiId, offered: &str, typed: bool) {
        let scale = self.ui.scale().max(1e-3);
        let Some(key) = self.ui.rect(over) else { return };
        // The shift that typed the letter is over; the letter shows it.
        let was_capital = typed && self.ui.typing.field.is_some_and(|f| self.ui.capital_before_caret(f));
        let safe = self.window.safe_area();
        let (at, size) = ((key.min - safe.min) / scale, key.size() / scale);
        let wide = offered.chars().count() as f32 * (size.x + GAP) - GAP + 2.0 * PADDING;
        let left = (at.x + size.x * 0.5 - wide * 0.5).clamp(0.0, (safe.size().x / scale - wide).max(0.0));
        let paint = self.ui.paint(over).unwrap_or_default();
        let ui = &mut self.ui;
        let theme = ui.theme();
        let (background, border) = (card_color(theme.panel), theme.accent);
        let clear = UiPaint {
            background: Color::TRANSPARENT,
            border_width: 0.0,
            ..theme.paint(UiWidget::Panel)
        };
        let root = ui
            .root()
            .layout(UiLayout::fill().mirrored(false))
            .paint(clear)
            .inside_safe_area()
            .name("ui.keyboard.accents")
            .id();
        let card = ui
            .panel(root)
            .layout(
                UiLayout::fixed(wide, size.y + 2.0 * PADDING)
                    .offset(left, (at.y - size.y - 2.0 * PADDING - 2.0).max(0.0))
                    .mirrored(false),
            )
            .background(background)
            .border(border, 1.0)
            .id();
        let mut keys = Vec::new();
        for (i, c) in offered.chars().enumerate() {
            let c = if was_capital || !typed && board.shift != Shift::Off {
                capital(c, &board.language)
            } else {
                c
            };
            let layout = UiLayout::fixed(size.x, size.y)
                .padding(0.0)
                .offset(PADDING + i as f32 * (size.x + GAP), PADDING)
                .mirrored(false);
            let id = ui.button(card, c.to_string()).layout(layout).size(paint.font_size).id();
            keys.push((id, c));
        }
        ui.push_modeless(root);
        ui.layout(ui.viewport);
        ui.set_focus(keys[0].0);
        // Letting go of the key doesn't press it.
        (ui.pressed, ui.drag) = (None, None);
        board.strip = Some(Strip { root, keys, typed });
    }

    fn close_strip(&mut self, board: &mut Board) {
        if let Some(strip) = board.strip.take() {
            if self.ui.is_screen(strip.root) {
                self.ui.take_out_screen(strip.root);
            }
            self.ui.remove(strip.root);
        }
    }

    /// Takes the keyboard's screens down: the field has the focus again.
    fn leave_keyboard(&mut self, board: &mut Board) {
        self.close_strip(board);
        if self.ui.is_screen(board.root) {
            self.ui.take_out_screen(board.root);
        }
        if let Some(field) = self.ui.typing.field.take() {
            self.ui.set_focus(field);
        }
    }

    fn close_keyboard(&mut self, board: &Board) {
        while self.keyboard_click(board).is_some() {}
        if let Some(strip) = &board.strip {
            self.ui.take_out_screen(strip.root);
            self.ui.remove(strip.root);
        }
        self.ui.take_out_screen(board.root);
        if let Some(field) = self.ui.typing.field.take() {
            self.ui.set_focus(field);
        }
        self.ui.remove(board.root);
    }
}

impl Board {
    /// `letter` as the shift key makes it.
    fn shifted(&self, letter: char) -> char {
        if self.shift == Shift::Off || self.signs {
            letter
        } else {
            capital(letter, &self.language)
        }
    }
}

/// What the key back to a language's own letters says: the first of them.
fn rows_name(language: &str) -> String {
    let first = |row: &str| row.chars().take(2).collect::<String>();
    let letters = rows(language).letters;
    first(letters[1])
}
