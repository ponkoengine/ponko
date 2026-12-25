//! The open options page: its rows, what the player does with them, and the
//! questions it asks.

use super::{Control, OptionsPage, OptionsTab};
use crate::actions::{Action, Axis2Binding, AxisBinding, ButtonBinding, PressedInput};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::input::{GamepadButton, LookSettings};
use crate::locale::{Strings, engine_words};
use crate::settings::{BindingDevice, BindingPart, RebindError};
use crate::ui::{ScreenMode, UiDirection, UiId, UiLayout};
use crate::window::WindowMode;
use std::borrow::Cow;
use std::ops::RangeInclusive;

pub(super) const PAGE: &str = "ponko/options/page.json";
pub(super) const TAB: &str = "ponko/options/tab.json";
pub(super) const HEADING: &str = "ponko/options/heading.json";
pub(super) const SLIDER: &str = "ponko/options/slider.json";
pub(super) const TOGGLE: &str = "ponko/options/toggle.json";
pub(super) const CHOICE: &str = "ponko/options/choice.json";
pub(super) const BUTTON: &str = "ponko/options/button.json";
pub(super) const KEYS: &str = "ponko/options/keys.json";
pub(super) const ASK: &str = "ponko/options/ask.json";

/// The sizes of text to choose from.
const TEXT_SIZES: [f32; 5] = [0.85, 1.0, 1.25, 1.5, 2.0];
/// The frame rates to choose from, after "no limit".
const FRAME_RATES: [f32; 5] = [30.0, 60.0, 90.0, 120.0, 144.0];
/// How fast the view can be made to turn.
const LOOK_SPEEDS: RangeInclusive<f32> = 0.1..=3.0;
/// A window lower than this, in UI units, has no room for the title.
const LOW: f32 = 400.0;
/// How long the player has to say that they can see the new picture.
const KEEP_SECONDS: f64 = 10.0;
/// A phone or a browser has the window it has.
const HAS_WINDOW: bool = cfg!(not(any(
    target_arch = "wasm32",
    target_os = "ios",
    target_os = "android"
)));

/// What a row is for.
#[derive(Debug, Clone, PartialEq)]
enum What {
    Heading(Heading),
    /// Of a bus, or `"master"`.
    Volume(String),
    WindowMode,
    Vsync,
    FrameRate,
    #[cfg(feature = "3d")]
    Quality,
    MouseSpeed,
    StickSpeed,
    TouchSpeed,
    InvertMouse,
    InvertStick,
    /// Whether this action is held.
    Held(String),
    Keys(String, BindingPart),
    Language,
    TextSize,
    Captions,
    ReducedMotion,
    /// The game's own, by its place in [`OptionsPage::rows`].
    Own(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Heading {
    Looking,
    Keys,
}

struct Row {
    what: What,
    /// The tabs there were when it was made: its own is the last of them.
    tabs: usize,
    /// The nodes of its file.
    file: UiId,
    /// What the player uses, and for keys the one of the controller.
    controls: [Option<UiId>; 2],
}

/// A question over the page.
struct Ask {
    screen: UiId,
    about: About,
}

enum About {
    /// Whether the player sees the new picture.
    Keep { before: WindowMode, until: f64 },
    /// Whether two actions change their keys.
    Swap {
        action: String,
        part: BindingPart,
        input: ButtonBinding,
        by: Vec<String>,
    },
    /// Whether everything in a tab goes back.
    Defaults(Option<OptionsTab>),
}

/// The page while it is open.
pub(crate) struct Open {
    page: OptionsPage,
    screen: UiId,
    /// The strip of tabs, if the file has a place for it.
    tabs: Option<UiId>,
    /// What each tab of the strip is.
    strip: Vec<OptionsTab>,
    /// Which of them is open.
    chosen: usize,
    rows: Vec<Row>,
    /// What decides which rows there are, as they were made.
    made_for: MadeFor,
    message: String,
    ask: Option<Ask>,
    /// A key field was listening when the last frame ended.
    listening: bool,
}

/// Actions, buses, the texts and controllers.
type MadeFor = (usize, usize, u64, usize);

/// # The options page
impl Ctx {
    /// Opens a page where the player sets what [`ctx.settings`](Self::settings)
    /// has: sound, video, controls, language and accessibility, and the rows
    /// that the game adds. It is a menu over the ones that are open; Escape
    /// or "Done" closes it, and the engine runs it until then.
    ///
    /// Give the game
    /// [`player_settings`](crate::game::Game::player_settings), or what the
    /// player sets is forgotten when it ends.
    ///
    /// Only what works is there: no full screen on a phone, no graphics in a
    /// 2D game, no language in a game that has one.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::options::OptionsPage;
    /// Game::new("t", 640, 480).headless_frames(true).run_headless_with(1, |ctx| {
    ///     let page = ctx.open_options(OptionsPage::default());
    ///     assert!(ctx.ui.is_screen(page));
    /// });
    /// ```
    ///
    /// The node it gives is the screen's root.
    pub fn open_options(&mut self, page: OptionsPage) -> UiId {
        self.close_options();
        #[cfg(debug_assertions)]
        engine_words::say_missing(self.world.get_resource::<Strings>());
        let screen = self.ui.open(PAGE, ScreenMode::Modal);
        let mut open = Open {
            page,
            screen,
            tabs: None,
            strip: Vec::new(),
            chosen: 0,
            rows: Vec::new(),
            made_for: MadeFor::default(),
            message: String::new(),
            ask: None,
            listening: false,
        };
        open.make(self);
        open.show(self);
        if let Some(first) = open.first_control() {
            self.ui.set_focus(first);
        }
        self.options = Some(Box::new(open));
        screen
    }

    /// Whether the [options page](Self::open_options) is open: a game that
    /// goes on behind it may want to wait.
    pub fn options_open(&self) -> bool {
        self.options.as_ref().is_some_and(|open| self.ui.is_screen(open.screen))
    }

    /// Closes the options page, as its "Done" does.
    pub fn close_options(&mut self) {
        if let Some(open) = self.options.take() {
            open.close(self);
        }
    }

    /// Whether the game draws something in 3D.
    #[cfg(feature = "3d")]
    pub(super) fn draws_3d(&self) -> bool {
        self.gfx.frame3d.prepared_content
    }

    /// Once a frame, when the UI has had all of its input.
    #[inline]
    pub(crate) fn drive_options(&mut self) {
        let Some(mut open) = self.options.take() else { return };
        let stays = open.drive(self);
        // A button of the game's may have opened another one.
        if stays && self.options.is_none() {
            self.options = Some(open);
        }
    }

    /// `text` in the player's language if it is a key, as it is otherwise.
    pub(crate) fn told(&self, text: &str) -> String {
        match self.strings_with(text) {
            Some(strings) => strings.get(text).into_owned(),
            None => text.to_string(),
        }
    }

    /// The game's text for `key`, or the engine's own: in the player's
    /// language if it has that, or else `english`.
    fn word(&self, key: &str, english: &str) -> String {
        engine_words::find(self.world.get_resource::<Strings>(), key)
            .map_or_else(|| english.to_string(), Cow::into_owned)
    }

    fn strings_with(&self, key: &str) -> Option<&Strings> {
        self.world.get_resource::<Strings>().filter(|s| s.contains(key))
    }
}

/// `text` with each `{name}` as what it stands for.
fn filled(mut text: String, values: &[(&str, &str)]) -> String {
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// `fire_weapon` as "Fire weapon".
fn pretty(name: &str) -> String {
    let words = name.replace(['_', '.', '-', '/'], " ");
    let mut letters = words.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// Whether the player can give `action` another key.
fn can_be_rebound(action: &Action) -> bool {
    match action {
        Action::Button(list) => {
            let known = |b: &ButtonBinding| {
                matches!(
                    b,
                    ButtonBinding::Key(_)
                        | ButtonBinding::Mouse(_)
                        | ButtonBinding::Wheel(_)
                        | ButtonBinding::Gamepad { .. }
                )
            };
            list.is_empty() || list.iter().any(known)
        }
        Action::Axis(list) => list
            .iter()
            .any(|b| matches!(b, AxisBinding::Keys { .. } | AxisBinding::Buttons { .. })),
        Action::Axis2(list) => list
            .iter()
            .any(|b| matches!(b, Axis2Binding::Keys { .. } | Axis2Binding::Buttons { .. })),
        _ => false,
    }
}

/// The languages that this build can show: one written from right to left
/// needs the letters joined.
fn languages(strings: &Strings) -> Vec<String> {
    let shown = |l: &&str| cfg!(feature = "text-shaping") || !strings.table(l).is_some_and(|t| t.is_rtl());
    strings
        .languages()
        .into_iter()
        .filter(shown)
        .map(String::from)
        .collect()
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

impl OptionsTab {
    fn title(&self, ctx: &Ctx, languages: bool) -> String {
        match self {
            Self::Sound => ctx.word("options.sound", "Sound"),
            Self::Video => ctx.word("options.video", "Video"),
            Self::Controls => ctx.word("options.controls", "Controls"),
            Self::Language if languages => ctx.word("options.language", "Language"),
            Self::Language => ctx.word("options.text", "Text"),
            Self::Accessibility => ctx.word("options.accessibility", "Accessibility"),
            Self::Own(name) => ctx.told(name),
        }
    }

    /// The node of a page's file that takes its rows instead of a tab.
    fn place(&self) -> &str {
        match self {
            Self::Sound => "sound",
            Self::Video => "video",
            Self::Controls => "controls",
            Self::Language => "language",
            Self::Accessibility => "accessibility",
            Self::Own(name) => name,
        }
    }
}

/// Which rows there are.
impl Open {
    fn wanted(&self, ctx: &Ctx) -> Vec<(OptionsTab, Vec<What>)> {
        use OptionsTab::{Accessibility, Controls, Language, Sound, Video};
        let mut tabs: Vec<(OptionsTab, Vec<What>)> = Vec::new();
        // The game's own first, in its order.
        let own = self.page.rows.iter().map(|row| &row.tab);
        for tab in own.filter(|t| matches!(t, OptionsTab::Own(_))) {
            if !tabs.iter().any(|(t, _)| t == tab) {
                tabs.push((tab.clone(), Vec::new()));
            }
        }
        tabs.push((Sound, self.volumes(ctx)));
        tabs.push((Video, video(ctx)));
        tabs.push((Controls, self.keys(ctx)));
        tabs.push((Language, language(ctx)));
        let captions = self.page.captions.then_some(What::Captions);
        tabs.push((
            Accessibility,
            captions.into_iter().chain([What::ReducedMotion]).collect(),
        ));
        for (i, row) in self.page.rows.iter().enumerate() {
            if let Some((_, rows)) = tabs.iter_mut().find(|(tab, _)| *tab == row.tab) {
                rows.push(What::Own(i));
            }
        }
        tabs.retain(|(tab, rows)| !rows.is_empty() && !self.page.without.contains(tab));
        tabs
    }

    fn volumes(&self, ctx: &Ctx) -> Vec<What> {
        let buses = ctx.audio.bus_names();
        let has_master = buses.iter().any(|name| name == "master");
        let mut names: Vec<String> = Vec::new();
        // One bus alone is everything.
        if buses.len() != 1 || has_master {
            names.push("master".to_string());
        }
        names.extend(buses.into_iter().filter(|name| name != "master"));
        names.retain(|name| !self.page.without_volumes.contains(name));
        names.into_iter().map(What::Volume).collect()
    }

    fn keys(&self, ctx: &Ctx) -> Vec<What> {
        let mut rows = Vec::new();
        if ctx.input.looks_around() || ctx.settings.look().is_some() {
            rows.push(What::Heading(Heading::Looking));
            if ctx.input.touch_device() {
                rows.push(What::TouchSpeed);
            }
            if HAS_WINDOW || cfg!(target_arch = "wasm32") {
                rows.extend([What::MouseSpeed, What::InvertMouse]);
            }
            rows.extend([What::StickSpeed, What::InvertStick]);
        }
        // Nothing to press on a phone, until a controller is there.
        if !HAS_WINDOW && ctx.input.touch_device() && ctx.input.gamepads().is_empty() {
            return rows;
        }
        let actions = ctx.settings.bindings();
        let held = self.page.held.iter().filter(|name| actions.get(name).is_some());
        rows.extend(held.map(|name| What::Held(name.clone())));
        let named = |name: &str| self.page.actions.iter().position(|(action, _)| action == name);
        let kept = |name: &str| !self.page.without_actions.iter().any(|a| a == name);
        let mut list: Vec<(&str, &Action)> = actions
            .iter()
            .filter(|(name, action)| kept(name) && can_be_rebound(action))
            .collect();
        // Those the game named, in its order; then movement, then the rest by name.
        list.sort_by_key(|(name, action)| (named(name).unwrap_or(usize::MAX), matches!(action, Action::Button(_))));
        if !list.is_empty() {
            rows.push(What::Heading(Heading::Keys));
        }
        for (name, action) in list {
            let parts = BindingPart::of(action).iter();
            rows.extend(parts.map(|&part| What::Keys(name.to_string(), part)));
        }
        rows
    }

    /// Makes the tabs and rows, in place of those there were.
    fn make(&mut self, ctx: &mut Ctx) {
        self.made_for = made_for(ctx);
        let chosen = self.tab();
        for row in self.rows.drain(..) {
            ctx.ui.remove(row.file);
        }
        self.strip.clear();
        if let Some(old) = self.tabs.take() {
            ctx.ui.remove(old);
        }
        let place = ctx.ui.find_in(self.screen, "tabs");
        for (tab, rows) in self.wanted(ctx) {
            // A file can have a place of its own for a part.
            let own_place = ctx.ui.find_if_there(self.screen, tab.place());
            let body = match (own_place, place) {
                (Some(body), _) => body,
                (None, Some(place)) => {
                    let ui = &mut ctx.ui;
                    let strip = *self.tabs.get_or_insert_with(|| {
                        let strip = ui.tabs(place).layout(UiLayout::fill());
                        strip.background(Color::TRANSPARENT).id()
                    });
                    let sheet = ui.tab(strip, "").background(Color::TRANSPARENT).id();
                    let file = ui.add_file(sheet, TAB);
                    self.strip.push(tab);
                    ui.find_in(file, "rows").unwrap_or(file)
                }
                (None, None) => continue,
            };
            let first = self.rows.len();
            for what in rows {
                self.make_row(ctx, body, what);
            }
            if own_place.is_none() {
                self.link(ctx, first);
            }
        }
        if let (Some(tabs), Some(chosen)) = (self.tabs, chosen) {
            ctx.ui.set_selected(tabs, self.strip.iter().position(|t| *t == chosen));
        }
        self.lead_back(ctx);
    }

    /// Up from "Defaults" is the last row of the open tab.
    fn lead_back(&self, ctx: &mut Ctx) {
        let Some(defaults) = ctx.ui.find_if_there(self.screen, "defaults") else {
            return;
        };
        let mut rows = self.rows.iter().rev().filter(|row| row.tabs == self.chosen + 1);
        let last = rows.find_map(|row| row.controls[0]);
        ctx.ui.set_neighbor(defaults, UiDirection::Up, last);
    }

    /// The way from the newest tab, whose rows start at `first`, for arrows
    /// and a controller. The nearest thing under a tab may well be a button
    /// at the bottom of the page.
    fn link(&self, ctx: &mut Ctx, first: usize) {
        let Some(tabs) = self.tabs else { return };
        let at = self.strip.len() - 1;
        let Some(tab) = ctx.ui.tab_button(tabs, at) else { return };
        let mut rows = self.rows[first..].iter();
        if let Some(top) = rows.find(|row| row.controls[0].is_some()) {
            ctx.ui.set_neighbor(tab, UiDirection::Down, top.controls[0]);
            for control in top.controls.into_iter().flatten() {
                ctx.ui.set_neighbor(control, UiDirection::Up, Some(tab));
            }
        }
        // They can be in several lines.
        if let Some(before) = at.checked_sub(1).and_then(|at| ctx.ui.tab_button(tabs, at)) {
            ctx.ui.set_neighbor(before, UiDirection::Right, Some(tab));
            ctx.ui.set_neighbor(tab, UiDirection::Left, Some(before));
        }
    }

    fn make_row(&mut self, ctx: &mut Ctx, body: UiId, what: What) {
        let path = match &what {
            What::Heading(_) => HEADING,
            What::Volume(_) | What::MouseSpeed | What::StickSpeed | What::TouchSpeed => SLIDER,
            What::Vsync | What::InvertMouse | What::InvertStick | What::Captions | What::ReducedMotion => TOGGLE,
            What::WindowMode | What::FrameRate | What::Language | What::TextSize | What::Held(_) => CHOICE,
            #[cfg(feature = "3d")]
            What::Quality => CHOICE,
            What::Keys(..) => KEYS,
            What::Own(i) => match self.page.rows[*i].control {
                Control::Toggle(_) => TOGGLE,
                Control::Slider(..) => SLIDER,
                Control::Choice(..) => CHOICE,
                Control::Button(_) => BUTTON,
            },
        };
        let file = ctx.ui.add_file(body, path);
        let names = if path == KEYS {
            [Some("first"), Some("second")]
        } else {
            [(path != HEADING).then_some("control"), None]
        };
        let controls = names.map(|name| ctx.ui.find_in(file, name?));
        self.rows.push(Row {
            what,
            tabs: self.strip.len(),
            file,
            controls,
        });
    }

    /// The tab that is open; `None` on a page without a strip.
    fn tab(&self) -> Option<OptionsTab> {
        self.strip.get(self.chosen).cloned()
    }

    fn first_control(&self) -> Option<UiId> {
        self.rows.iter().find_map(|row| row.controls[0])
    }
}

/// Changes when other rows may be needed.
fn made_for(ctx: &Ctx) -> MadeFor {
    (
        ctx.settings.bindings().len(),
        ctx.audio.bus_names().len(),
        ctx.world.get_resource::<Strings>().map_or(0, Strings::revision),
        ctx.input.gamepads().len(),
    )
}

fn video(ctx: &Ctx) -> Vec<What> {
    let mut rows = Vec::new();
    #[cfg(feature = "3d")]
    if ctx.settings.quality().is_some() || ctx.draws_3d() {
        rows.push(What::Quality);
    }
    if HAS_WINDOW {
        rows.extend([What::WindowMode, What::Vsync]);
    }
    rows.push(What::FrameRate);
    let _ = ctx;
    rows
}

fn language(ctx: &Ctx) -> Vec<What> {
    let several = ctx
        .world
        .get_resource::<Strings>()
        .is_some_and(|s| languages(s).len() > 1);
    let language = several.then_some(What::Language);
    language.into_iter().chain([What::TextSize]).collect()
}

/// What the rows show.
impl Open {
    fn show(&mut self, ctx: &mut Ctx) {
        let screen = self.screen;
        for (name, text) in [
            ("title", ctx.word("options.title", "Options")),
            ("done", ctx.word("options.done", "Done")),
            ("defaults", ctx.word("options.defaults", "Defaults")),
            ("message", self.message.clone()),
        ] {
            ctx.ui.set(screen, name, text);
        }
        ctx.ui.set(screen, "has_message", !self.message.is_empty());
        // With large text in a small window the rows need the room.
        let height = ctx.window_size().y / ctx.ui.scale().max(0.1);
        ctx.ui.set(screen, "has_title", height >= LOW);
        if let Some(tabs) = self.tabs {
            let languages = self.rows.iter().any(|row| row.what == What::Language);
            for (i, tab) in self.strip.iter().enumerate() {
                let title = tab.title(ctx, languages);
                if let Some(button) = ctx.ui.tab_button(tabs, i)
                    && ctx.ui.text(button) != Some(title.as_str())
                {
                    ctx.ui.set_text(button, title);
                }
            }
        }
        for row in &self.rows {
            self.show_row(ctx, row);
        }
    }

    fn show_row(&self, ctx: &mut Ctx, row: &Row) {
        let label = self.label(ctx, &row.what);
        if let Some(control) = row.controls[0].filter(|_| !matches!(row.what, What::Keys(..))) {
            ctx.ui.set_accessible_name(control, &label);
        }
        match &row.what {
            What::Heading(heading) => {
                let columns = match heading {
                    Heading::Looking => [String::new(), String::new()],
                    Heading::Keys => [
                        ctx.word("options.keyboard", "Keyboard"),
                        ctx.word("options.controller", "Controller"),
                    ],
                };
                let [first, second] = columns;
                ctx.ui.set(row.file, "first", first);
                ctx.ui.set(row.file, "second", second);
            }
            What::Keys(action, part) => {
                self.show_keys(ctx, row, &label, action, *part);
            }
            what => {
                let (value, number, items) = self.value(ctx, what);
                match row.controls[0].and_then(|c| ctx.ui.widget(c)) {
                    Some(crate::ui::UiWidget::Slider) => {
                        ctx.ui.set(row.file, "value", value);
                        ctx.ui.set(row.file, "number", number);
                    }
                    Some(crate::ui::UiWidget::Dropdown) => {
                        if let Some(control) = row.controls[0]
                            && ctx.ui.items(control) != Some(items.as_slice())
                        {
                            ctx.ui.set_items(control, items);
                        }
                        ctx.ui.set(row.file, "chosen", value);
                    }
                    Some(crate::ui::UiWidget::Toggle) => ctx.ui.set(row.file, "value", value > 0.5),
                    _ => {}
                }
            }
        }
        ctx.ui.set(row.file, "label", label);
    }

    fn show_keys(&self, ctx: &mut Ctx, row: &Row, label: &str, action: &str, part: BindingPart) {
        let button_action = matches!(ctx.settings.bindings().get(action), Some(Action::Button(_)));
        let columns = [
            (BindingDevice::Keyboard, ["can_first", "hides_first", "no_first"]),
            (BindingDevice::Controller, ["can_second", "hides_second", "no_second"]),
        ];
        for ((device, [can, hides, no]), control) in columns.into_iter().zip(row.controls) {
            let now = ctx.settings.binding(action, part, device);
            let (binding, instead) = match now {
                Some(PressedInput::Button(button)) => (Some(Some(button)), String::new()),
                // A stick: all of it moves, not a direction.
                Some(stick) => (None, ctx.stick_label(stick)),
                None if button_action => (Some(None), String::new()),
                None => (None, "-".to_string()),
            };
            ctx.ui.set(row.file, can, binding.is_some());
            ctx.ui.set(row.file, hides, binding.is_none());
            ctx.ui.set(row.file, no, instead);
            if let (Some(control), Some(binding)) = (control, binding) {
                let device = match device {
                    BindingDevice::Keyboard => ctx.word("options.keyboard", "Keyboard"),
                    BindingDevice::Controller => ctx.word("options.controller", "Controller"),
                };
                let key = binding
                    .as_ref()
                    .map(|b| ctx.binding_label(b.clone()))
                    .unwrap_or_default();
                ctx.ui.set_accessible_name(control, format!("{label}, {device}: {key}"));
                if ctx.ui.binding(control) != binding.as_ref() {
                    ctx.ui.set_binding(control, binding);
                }
            }
        }
    }

    fn label(&self, ctx: &Ctx, what: &What) -> String {
        match what {
            What::Heading(Heading::Looking) => ctx.word("options.looking", "Looking around"),
            What::Heading(Heading::Keys) => ctx.word("options.keys", "Keys"),
            What::Volume(bus) => {
                let english = match bus.as_str() {
                    "master" => "Everything".to_string(),
                    "sfx" => "Sound effects".to_string(),
                    "ui" => "Menus".to_string(),
                    other => pretty(other),
                };
                ctx.word(&format!("options.volume.{bus}"), &english)
            }
            What::WindowMode => ctx.word("options.window_mode", "Window"),
            What::Vsync => ctx.word("options.vsync", "V-sync"),
            What::FrameRate => ctx.word("options.frame_rate", "Frames per second"),
            #[cfg(feature = "3d")]
            What::Quality => ctx.word("options.quality", "Graphics"),
            What::MouseSpeed => ctx.word("options.mouse_speed", "Mouse speed"),
            What::StickSpeed => ctx.word("options.stick_speed", "Stick speed"),
            What::TouchSpeed => ctx.word("options.touch_speed", "Finger speed"),
            What::InvertMouse => ctx.word("options.invert_mouse", "Mouse up looks down"),
            What::InvertStick => ctx.word("options.invert_stick", "Stick up looks down"),
            What::Keys(action, part) => self.key_label(ctx, action, *part),
            What::Language => ctx.word("options.language", "Language"),
            What::TextSize => ctx.word("options.text_size", "Text size"),
            What::Captions => ctx.word("options.captions", "Captions for sounds"),
            What::Held(action) => self.action_label(ctx, action),
            What::ReducedMotion => ctx.word("options.reduced_motion", "Less movement on the screen"),
            What::Own(i) => ctx.told(&self.page.rows[*i].label),
        }
    }

    fn action_label(&self, ctx: &Ctx, action: &str) -> String {
        match self.page.actions.iter().find(|(name, _)| name == action) {
            Some((_, label)) => ctx.told(label),
            None => ctx.word(&format!("action.{action}"), &pretty(action)),
        }
    }

    fn key_label(&self, ctx: &Ctx, action: &str, part: BindingPart) -> String {
        let label = self.action_label(ctx, action);
        let (key, english) = match part {
            BindingPart::Whole => return label,
            BindingPart::Negative => ("options.key.less", "{action}: less"),
            BindingPart::Positive => ("options.key.more", "{action}: more"),
            BindingPart::Up => ("options.key.up", "{action}: up"),
            BindingPart::Left => ("options.key.left", "{action}: left"),
            BindingPart::Down => ("options.key.down", "{action}: down"),
            BindingPart::Right => ("options.key.right", "{action}: right"),
        };
        filled(ctx.word(key, english), &[("action", &label)])
    }

    /// Where a row stands: a share for a slider, 0 or 1 for a box, a place in
    /// the list. What a slider says beside it, and the list.
    fn value(&self, ctx: &mut Ctx, what: &What) -> (f32, String, Vec<String>) {
        let on = |on: bool| (f32::from(u8::from(on)), String::new(), Vec::new());
        let one_of = |at: usize, items: Vec<String>| (at as f32, String::new(), items);
        let speed = |speed: f32| (share(speed, &LOOK_SPEEDS), format!("{speed:.1}"), Vec::new());
        let look = ctx.input.look;
        match what {
            What::Volume(bus) => {
                let volume = ctx.settings.volume(bus);
                (volume, percent(volume), Vec::new())
            }
            What::WindowMode => {
                let full = ctx.window.settings().mode != WindowMode::Windowed;
                let items = vec![
                    ctx.word("options.windowed", "In a window"),
                    ctx.word("options.full_screen", "Full screen"),
                ];
                one_of(usize::from(full), items)
            }
            What::Vsync => on(ctx.gfx.vsync()),
            What::FrameRate => {
                let rates = frame_rates(ctx);
                let now = ctx.gfx.frame_limit();
                let name = |rate: &Option<f32>| match rate {
                    Some(rate) => format!("{rate:.0}"),
                    None => ctx.word("options.no_limit", "No limit"),
                };
                let at = rates.iter().position(|r| *r == now).unwrap_or(0);
                one_of(at, rates.iter().map(name).collect())
            }
            #[cfg(feature = "3d")]
            What::Quality => {
                use crate::render::GraphicsQuality;
                let name = |q: GraphicsQuality| {
                    let english = pretty(q.name());
                    ctx.word(&format!("options.quality.{}", q.name()), &english)
                };
                let auto = ctx.word("options.quality.automatic", "Automatic");
                let items = std::iter::once(auto).chain(GraphicsQuality::ALL.map(name)).collect();
                let chosen = ctx.settings.quality();
                let at = GraphicsQuality::ALL.iter().position(|q| Some(*q) == chosen);
                one_of(at.map_or(0, |at| at + 1), items)
            }
            What::MouseSpeed => speed(look.mouse),
            What::StickSpeed => speed(look.stick),
            What::TouchSpeed => speed(look.touch),
            What::InvertMouse => on(look.invert_mouse_y),
            What::InvertStick => on(look.invert_stick_y),
            What::Language => {
                let Some(strings) = ctx.world.get_resource::<Strings>() else {
                    return one_of(0, Vec::new());
                };
                let codes = languages(strings);
                let at = codes.iter().position(|l| l == strings.language()).unwrap_or(0);
                let name = |code: &String| strings.table(code).map_or(code.clone(), |t| t.name().to_string());
                one_of(at, codes.iter().map(name).collect())
            }
            What::TextSize => {
                let (at, sizes) = text_sizes(ctx.settings.text_size());
                one_of(at, sizes.into_iter().map(percent).collect())
            }
            What::Captions => on(ctx.settings.captions()),
            What::Held(action) => {
                let items = vec![
                    ctx.word("options.hold", "While the button is held"),
                    ctx.word("options.press_once", "Press to start, press to stop"),
                ];
                one_of(usize::from(ctx.settings.press_once(action)), items)
            }
            What::ReducedMotion => on(ctx.ui.reduced_motion()),
            What::Own(i) => match &self.page.rows[*i].control {
                Control::Toggle(field) => ((field.get)(&mut ctx.settings), String::new(), Vec::new()),
                Control::Slider(range, field) => {
                    let value = (field.get)(&mut ctx.settings);
                    let decimals = if range.end() - range.start() > 10.0 { 0 } else { 1 };
                    let number = if *range == (0.0..=1.0) {
                        percent(value)
                    } else {
                        format!("{value:.decimals$}")
                    };
                    (share(value, range), number, Vec::new())
                }
                Control::Choice(items, field) => {
                    let items = items.iter().map(|item| ctx.told(item)).collect();
                    one_of((field.get)(&mut ctx.settings) as usize, items)
                }
                Control::Button(_) => on(false),
            },
            What::Heading(_) | What::Keys(..) => on(false),
        }
    }
}

/// How far along `range` a value is, and the value at a share of it.
fn share(value: f32, range: &RangeInclusive<f32>) -> f32 {
    let long = range.end() - range.start();
    if long > 0.0 {
        ((value - range.start()) / long).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn along(share: f32, range: &RangeInclusive<f32>) -> f32 {
    range.start() + share.clamp(0.0, 1.0) * (range.end() - range.start())
}

/// No limit, those that every game has, and the game's own.
fn frame_rates(ctx: &Ctx) -> Vec<Option<f32>> {
    let mut rates: Vec<f32> = FRAME_RATES.to_vec();
    if let Some(now) = ctx.gfx.frame_limit().filter(|now| !rates.contains(now)) {
        rates.push(now);
        rates.sort_by(f32::total_cmp);
    }
    std::iter::once(None).chain(rates.into_iter().map(Some)).collect()
}

/// The sizes to choose from, with the one there is now, and its place.
fn text_sizes(now: f32) -> (usize, Vec<f32>) {
    let mut sizes = TEXT_SIZES.to_vec();
    if !sizes.contains(&now) {
        sizes.push(now);
        sizes.sort_by(f32::total_cmp);
    }
    (sizes.iter().position(|s| *s == now).unwrap_or(0), sizes)
}

/// What the player does.
impl Open {
    /// `false` when the page was closed.
    fn drive(&mut self, ctx: &mut Ctx) -> bool {
        if !ctx.ui.is_screen(self.screen) {
            self.end_ask(ctx, false);
            ctx.save_settings();
            return false;
        }
        if self.made_for != made_for(ctx) || self.rows.iter().any(|row| ctx.ui.widget(row.file).is_none()) {
            self.make(ctx);
        }
        if let Some(tabs) = self.tabs {
            let was = self.chosen;
            self.chosen = ctx.ui.selected(tabs).unwrap_or(0);
            if was != self.chosen {
                self.message.clear();
                self.lead_back(ctx);
            }
        }
        if self.ask.is_some() {
            self.answer(ctx);
        } else {
            self.turn_tabs(ctx);
            if ctx.ui.action(self.screen, "defaults") {
                self.message.clear();
                let words = ctx.word(
                    "options.ask_defaults",
                    "Set everything here back to how it was at the start?",
                );
                self.put_question(
                    ctx,
                    words,
                    ["options.yes", "options.cancel"],
                    About::Defaults(self.tab()),
                );
            }
            for i in 0..self.rows.len() {
                self.used(ctx, i);
            }
        }
        self.listening = self
            .rows
            .iter()
            .flat_map(|r| r.controls)
            .flatten()
            .any(|c| ctx.ui.is_capturing(c));
        self.show(ctx);
        true
    }

    /// The shoulder buttons of a controller go from tab to tab.
    fn turn_tabs(&mut self, ctx: &mut Ctx) {
        let Some(tabs) = self.tabs.filter(|_| !self.listening) else {
            return;
        };
        let pads = ctx.input.gamepads();
        let pressed = |button| pads.iter().any(|&pad| ctx.input.gamepad_pressed(pad, button));
        let step = i32::from(pressed(GamepadButton::RightBumper)) - i32::from(pressed(GamepadButton::LeftBumper));
        let to = (self.chosen as i32 + step).clamp(0, self.strip.len() as i32 - 1) as usize;
        if step == 0 || to == self.chosen {
            return;
        }
        ctx.ui.set_selected(tabs, Some(to));
        self.chosen = to;
        self.message.clear();
        self.lead_back(ctx);
        if let Some(button) = ctx.ui.tab_button(tabs, to) {
            ctx.ui.set_focus(button);
        }
    }

    /// Row `i`, if the player used it.
    fn used(&mut self, ctx: &mut Ctx, i: usize) {
        let Row {
            what, file, controls, ..
        } = &self.rows[i];
        let (what, file, controls) = (what.clone(), *file, *controls);
        if let What::Keys(action, part) = &what {
            for (name, control) in ["first", "second"].into_iter().zip(controls) {
                if ctx.ui.action(file, name)
                    && let Some(input) = control.and_then(|c| ctx.ui.binding(c)).cloned()
                {
                    self.rebind(ctx, action, *part, input);
                }
            }
            return;
        }
        if !ctx.ui.action(file, "change") {
            return;
        }
        self.message.clear();
        let Some(control) = controls[0] else { return };
        let value = ctx.ui.value(control).unwrap_or(0.0);
        let at = ctx.ui.selected(control).unwrap_or(0);
        self.change(ctx, &what, value, at);
    }

    /// The player set `what` to `value`, or chose number `at`.
    fn change(&mut self, ctx: &mut Ctx, what: &What, value: f32, at: usize) {
        let speed = || (along(value, &LOOK_SPEEDS) * 20.0).round() / 20.0;
        let look = |ctx: &mut Ctx, change: &dyn Fn(&mut LookSettings)| {
            let mut look = ctx.input.look;
            change(&mut look);
            ctx.settings.set_look(look);
            ctx.follow_settings();
        };
        match what {
            What::Volume(bus) => ctx.settings.set_volume(bus, value),
            What::WindowMode => self.change_mode(ctx, at),
            What::Vsync => ctx.settings.set_vsync(value > 0.5),
            What::FrameRate => {
                let rate = frame_rates(ctx).get(at).copied().flatten();
                ctx.settings.set_frame_limit(rate);
            }
            #[cfg(feature = "3d")]
            What::Quality => {
                let quality = at
                    .checked_sub(1)
                    .and_then(|at| crate::render::GraphicsQuality::ALL.get(at));
                ctx.settings.set_quality(quality.copied());
            }
            What::MouseSpeed => look(ctx, &|l| l.mouse = speed()),
            What::StickSpeed => look(ctx, &|l| l.stick = speed()),
            What::TouchSpeed => look(ctx, &|l| l.touch = speed()),
            What::InvertMouse => look(ctx, &|l| l.invert_mouse_y = value > 0.5),
            What::InvertStick => look(ctx, &|l| l.invert_stick_y = value > 0.5),
            What::Language => {
                let codes = ctx.world.get_resource::<Strings>().map(languages);
                if let Some(code) = codes.and_then(|codes| codes.get(at).cloned()) {
                    ctx.settings.set_language(code);
                }
            }
            What::TextSize => {
                if let Some(size) = text_sizes(ctx.settings.text_size()).1.get(at) {
                    ctx.settings.set_text_size(*size);
                }
            }
            What::Captions => ctx.settings.set_captions(value > 0.5),
            What::Held(action) => ctx.settings.set_press_once(action, at == 1),
            What::ReducedMotion => ctx.settings.set_reduced_motion(Some(value > 0.5)),
            What::Own(i) => match &self.page.rows[*i].control {
                Control::Toggle(field) => (field.set)(&mut ctx.settings, value),
                Control::Slider(range, field) => (field.set)(&mut ctx.settings, along(value, range)),
                Control::Choice(_, field) => (field.set)(&mut ctx.settings, at as f32),
                Control::Button(pressed) => pressed.clone()(ctx),
            },
            What::Heading(_) | What::Keys(..) => {}
        }
        // What the page shows next is how it is now.
        ctx.follow_settings();
    }

    fn change_mode(&mut self, ctx: &mut Ctx, at: usize) {
        let before = ctx.window.settings().mode.clone();
        let mode = if at == 0 {
            WindowMode::Windowed
        } else {
            WindowMode::Borderless(None)
        };
        if before == mode || at == 1 && before != WindowMode::Windowed {
            return;
        }
        match ctx.set_window_mode(mode) {
            Ok(()) => {
                let until = ctx.time.elapsed() + KEEP_SECONDS;
                let about = About::Keep { before, until };
                self.put_question(ctx, String::new(), ["options.keep", "options.go_back"], about);
            }
            Err(_) => self.message = ctx.word("options.no_mode", "This isn't possible on this screen."),
        }
    }

    fn rebind(&mut self, ctx: &mut Ctx, action: &str, part: BindingPart, input: ButtonBinding) {
        self.message.clear();
        let error = match ctx.settings.rebind_part(action, part, input) {
            Ok(()) => return ctx.follow_settings(),
            Err(error) => error,
        };
        match error {
            RebindError::Taken { input, by } => {
                let names: Vec<String> = by.iter().map(|name| self.action_label(ctx, name)).collect();
                let key = ctx.binding_label(input.clone());
                let words = ctx.word(
                    "options.taken",
                    "{key} is already used for “{action}”. Let the two change places?",
                );
                let words = filled(words, &[("key", &key), ("action", &names.join(", "))]);
                let about = About::Swap {
                    action: action.to_string(),
                    part,
                    input,
                    by,
                };
                self.put_question(ctx, words, ["options.swap", "options.cancel"], about);
            }
            RebindError::Reserved(input) | RebindError::WrongKind(input) => {
                let words = ctx.word("options.refused", "{key} can't be used for this.");
                self.message = filled(words, &[("key", &ctx.binding_label(input))]);
            }
            other => self.message = other.to_string(),
        }
    }

    fn put_question(&mut self, ctx: &mut Ctx, question: String, answers: [&str; 2], about: About) {
        let screen = ctx.ui.open(ASK, ScreenMode::Modal);
        ctx.ui.set(screen, "question", question);
        for (name, key) in ["yes", "no"].into_iter().zip(answers) {
            let english = match key {
                "options.keep" => "Keep it",
                "options.go_back" => "Go back",
                "options.swap" => "Change places",
                "options.yes" => "Set back",
                _ => "Cancel",
            };
            let word = ctx.word(key, english);
            ctx.ui.set(screen, name, word);
        }
        // Someone who sees nothing may press anything.
        if matches!(about, About::Keep { .. })
            && let Some(no) = ctx.ui.find_in(screen, "no")
        {
            ctx.ui.set_focus(no);
        }
        self.ask = Some(Ask { screen, about });
        self.count_down(ctx);
    }

    /// How long the player still has. `false` when there is no time left.
    fn count_down(&self, ctx: &mut Ctx) -> bool {
        let Some(Ask {
            screen,
            about: About::Keep { until, .. },
        }) = &self.ask
        else {
            return true;
        };
        let left = (until - ctx.time.elapsed()).max(0.0).ceil();
        let words = ctx.word(
            "options.ask_keep",
            "Keep this picture? It goes back in {seconds} seconds.",
        );
        let words = filled(words, &[("seconds", &format!("{left:.0}"))]);
        ctx.ui.set(*screen, "question", words);
        left > 0.0
    }

    /// Waits for the answer to the open question.
    fn answer(&mut self, ctx: &mut Ctx) {
        let Some(screen) = self.ask.as_ref().map(|ask| ask.screen) else {
            return;
        };
        if ctx.ui.action(screen, "yes") {
            self.end_ask(ctx, true);
        } else if ctx.ui.action(screen, "no") || !ctx.ui.is_screen(screen) || !self.count_down(ctx) {
            self.end_ask(ctx, false);
        }
    }

    fn end_ask(&mut self, ctx: &mut Ctx, yes: bool) {
        let Some(Ask { screen, about }) = self.ask.take() else {
            return;
        };
        ctx.ui.close(screen);
        match about {
            About::Keep { before, .. } if !yes => {
                // It was there a moment ago.
                let _ = ctx.set_window_mode(before);
            }
            About::Swap {
                action,
                part,
                input,
                by,
            } if yes => {
                let done = ctx.settings.rebind_and_swap(&action, part, input);
                if done.is_ok() {
                    let mut names = vec![self.action_label(ctx, &action)];
                    names.extend(by.iter().map(|name| self.action_label(ctx, name)));
                    let words = ctx.word("options.swapped", "Changed: {actions}.");
                    self.message = filled(words, &[("actions", &names.join(", "))]);
                }
            }
            About::Defaults(tab) if yes => self.set_back(ctx, tab.as_ref()),
            _ => {}
        }
        ctx.follow_settings();
    }

    /// Everything in `tab` as the game has it, or everything on the page.
    fn set_back(&self, ctx: &mut Ctx, tab: Option<&OptionsTab>) {
        let has = |other: OptionsTab| tab.is_none_or(|tab| *tab == other);
        if has(OptionsTab::Sound) {
            ctx.settings.reset_volumes();
        }
        if has(OptionsTab::Video) {
            ctx.settings.reset_device();
        }
        if has(OptionsTab::Controls) {
            ctx.settings.reset_bindings();
            ctx.settings.reset_look();
            for action in &self.page.held {
                ctx.settings.set_press_once(action, false);
            }
        }
        if has(OptionsTab::Language) {
            // Not the language: the player may not read the game's own.
            ctx.settings.set_text_size(1.0);
        }
        if has(OptionsTab::Accessibility) {
            ctx.settings.set_reduced_motion(None);
            ctx.settings.set_captions(true);
        }
        for row in self
            .page
            .rows
            .iter()
            .filter(|row| tab.is_none_or(|tab| *tab == row.tab))
        {
            if let Control::Toggle(field) | Control::Slider(_, field) | Control::Choice(_, field) = &row.control {
                (field.reset)(&mut ctx.settings);
            }
        }
    }

    fn close(mut self: Box<Self>, ctx: &mut Ctx) {
        self.end_ask(ctx, false);
        ctx.ui.close(self.screen);
        ctx.save_settings();
    }
}
