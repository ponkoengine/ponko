//! The page of a menu: its tools, the picture in the middle with everything
//! that can be done in it, and a way to begin when nothing is in it yet.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use super::canvas::{self, Canvas, Map};
use super::frames::{self, Frame, Screen, View};
use super::preview::{Amount, Look, Preview, WAYS};
use super::route::Walk;
use super::{change, checks, context_menu, kinds, rules, state, tree};
use crate::editor::{Editor, Request};
use crate::editors::{AssetEditor, EditorDef, said};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, overlay, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Menu,
        make: |name| Box::new(Page::new(name)),
    }
}

/// Behind the menu, as the game may be.
const BEHIND: [(&str, Color32); 3] = [
    ("Dark Game", Color32::from_rgb(0x2b, 0x30, 0x3a)),
    ("Bright Game", Color32::from_rgb(0xb9, 0xd3, 0xe6)),
    ("Grey", Color32::from_rgb(0x80, 0x80, 0x80)),
];

/// Menus in which several things are chosen.
const STAYS: egui::PopupCloseBehavior = egui::PopupCloseBehavior::CloseOnClickOutside;

struct Page {
    name: String,
    canvas: Canvas,
    walk: Walk,
    view: View,
    /// The pictures of the view, and the one that the mouse is in.
    frames: Vec<Frame>,
    active: usize,
    /// The one whose picture is brought up to date next.
    turn: usize,
    /// The one screen of a view that has one, and the one before a rule
    /// that isn't seen on it was chosen.
    screen: &'static str,
    before: Option<&'static str>,
    behind: usize,
    /// How large the player wants the text.
    text: f32,
    amount: Amount,
    /// How large the picture is drawn; as it fits without one.
    zoom: Option<f32>,
    pan: Vec2,
    /// With several pictures: how much larger they are than fits, and how
    /// far they are scrolled.
    larger: f32,
    scrolled: f32,
    adder: Option<Adder>,
}

/// The list that is opened with a key, at the mouse.
struct Adder {
    typed: String,
    at: Pos2,
    now: usize,
    new: bool,
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            canvas: Canvas::default(),
            walk: Walk::default(),
            view: View::Edit,
            frames: Vec::new(),
            active: 0,
            turn: 0,
            screen: "Game's Window",
            before: None,
            behind: 0,
            text: 1.0,
            amount: Amount::Set,
            zoom: None,
            pan: Vec2::ZERO,
            larger: 1.0,
            scrolled: 0.0,
            adder: None,
        }
    }

    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let tried = state(editor, &self.name).tried;
        widgets::toolbar(ui, |ui| {
            if widgets::icon_button(ui, icons::PLUS, false, "Add something   A").clicked() {
                state(editor, &self.name).adds = true;
            }
            if let Some(from) = state(editor, &self.name).from.clone() {
                let title = from.rsplit('/').next().unwrap_or(&from).trim_end_matches(".json");
                let back = widgets::small_button(ui, &format!("{}  {title}", icons::ARROW_LEFT));
                if back
                    .on_hover_text("Back to the menu that this is a part of   Escape")
                    .clicked()
                {
                    editor.request(Request::Open(from.clone()));
                }
            }
            widgets::command_button(ui, editor, "edit.undo", false);
            widgets::command_button(ui, editor, "edit.redo", false);
            ui.separator();
            self.views(ui);
            ui.separator();
            if self.view == View::Sizes {
                self.sizes_button(ui, editor);
            } else {
                self.screen_button(ui, editor);
            }
            if self.view != View::Languages {
                language_button(ui, editor);
            }
            if rules::button(ui, editor, &self.name) {
                self.suit(editor);
            }
            self.look_button(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (icon, text) = if tried {
                    (icons::STOP, "Back to Editing")
                } else {
                    (icons::PLAY, "Try It")
                };
                let hint = "Use the menu as a player does, with its example values   F6";
                if ui
                    .selectable_label(tried, format!("{icon}  {text}"))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.try_it(editor, !tried);
                }
                self.zoom_button(ui);
            });
        });
    }

    /// The ways to look at the menu.
    fn views(&mut self, ui: &mut Ui) {
        let all = [
            (View::Edit, icons::PENCIL_SIMPLE, "Edit", "One picture of the menu"),
            (
                View::Sizes,
                icons::SQUARES_FOUR,
                "Sizes",
                "On several screens side by side. Each can be edited",
            ),
            (
                View::Languages,
                icons::TRANSLATE,
                "Languages",
                "In every language, with longer texts and from right to left",
            ),
            (
                View::Controller,
                icons::GAME_CONTROLLER,
                "Controller",
                "Where the arrow keys and a controller lead",
            ),
        ];
        // Words where there is room for them.
        let words = ui.available_width() > 760.0;
        for (view, icon, name, help) in all {
            let on = self.view == view;
            let picked = if words {
                let button = ui.selectable_label(on, format!("{icon}  {name}"));
                button.on_hover_text(help).clicked()
            } else {
                widgets::icon_button(ui, icon, on, &format!("{name}: {help}")).clicked()
            };
            if picked && !on {
                (self.view, self.active, self.scrolled, self.larger) = (view, 0, 0.0, 1.0);
                (self.zoom, self.pan) = (None, Vec2::ZERO);
            }
        }
    }

    /// Which screen the menu is on, in a view with one.
    fn screen_button(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let all = frames::screens(editor);
        let now = self.screen(&all);
        let [w, h] = now.size;
        let button = ui.button(format!("{}  {w} \u{d7} {h}  {}", icons::MONITOR, icons::CARET_DOWN));
        let button = button.on_hover_text(format!("{}: how large the game's window is", now.name));
        egui::Popup::menu(&button).close_behavior(STAYS).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for screen in &all {
                let icon = match (screen.name == self.screen, screen.touch) {
                    (true, _) => icons::CHECK,
                    (false, true) => icons::DEVICE_MOBILE,
                    (false, false) => icons::MONITOR,
                };
                if widgets::menu_item(ui, icon, &titled(screen), None, true).clicked() {
                    (self.screen, self.zoom, self.pan) = (screen.name, None, Vec2::ZERO);
                    ui.close();
                }
            }
            if own_size(ui, editor) {
                self.screen = frames::OWN;
            }
        });
    }

    /// Which screens are shown side by side.
    fn sizes_button(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let all = frames::screens(editor);
        let shown = &editor.settings.screens.shown;
        let count = all.iter().filter(|s| shown.iter().any(|name| name == s.name)).count();
        let what = if count == 1 { "Screen" } else { "Screens" };
        let button = ui.button(format!("{}  {count} {what}  {}", icons::MONITOR, icons::CARET_DOWN));
        let button = button.on_hover_text("Which screens are shown side by side");
        egui::Popup::menu(&button).close_behavior(STAYS).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for screen in &all {
                let shown = &mut editor.settings.screens.shown;
                let at = shown.iter().position(|name| name == screen.name);
                let icon = if at.is_some() { icons::CHECK } else { "" };
                // One of them stays.
                let free = at.is_none() || count > 1;
                if widgets::menu_item(ui, icon, &titled(screen), None, free).clicked() {
                    match at {
                        Some(at) => drop(shown.remove(at)),
                        None => shown.push(screen.name.to_string()),
                    }
                    editor.settings.save();
                }
            }
            if own_size(ui, editor) {
                let shown = &mut editor.settings.screens.shown;
                if !shown.iter().any(|name| name == frames::OWN) {
                    shown.push(frames::OWN.to_string());
                }
            }
        });
    }

    /// What is behind the menu, how large its text is and what it is filled
    /// with.
    fn look_button(&mut self, ui: &mut Ui) {
        let usual = self.text == 1.0 && self.amount == Amount::Set;
        let hint = "What it is shown with: the text's size, the values, what is behind it";
        let button = widgets::icon_button(ui, icons::EYE, !usual, hint);
        egui::Popup::menu(&button).close_behavior(STAYS).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let group = |ui: &mut Ui, title: &str, names: &[&str], now: Option<usize>, help: &str| {
                ui.add_space(space::S);
                ui.label(RichText::new(title).size(size::SMALL).color(theme(ui).text_dim));
                ui.add_space(2.0);
                ui.set_width(270.0);
                let picked = ui.scope(|ui| said::segments(ui, names, now));
                picked.response.on_hover_text(help);
                ui.add_space(space::S);
                picked.inner
            };
            let sizes = [1.0, 1.25, 1.5, 2.0];
            let now = sizes.iter().position(|size| *size == self.text);
            let help = "As a player chooses it who can't read small letters";
            let names = ["100 %", "125 %", "150 %", "200 %"];
            if let Some(i) = group(ui, "Size of the Text", &names, now, help) {
                self.text = sizes[i];
            }
            let amounts = [Amount::Least, Amount::Set, Amount::Most];
            let now = amounts.iter().position(|amount| *amount == self.amount);
            let help = "The values of the game: 0, no name and no rows; the examples; or 9,999,999, long names \
                        and 500 rows";
            if let Some(i) = group(ui, "Values", &["Nothing", "Examples", "The Most"], now, help) {
                self.amount = amounts[i];
            }
            let names = BEHIND.map(|(name, _)| name);
            if let Some(i) = group(ui, "Behind It", &names, Some(self.behind), "What is seen of the game") {
                self.behind = i;
            }
        });
    }

    fn zoom_button(&mut self, ui: &mut Ui) {
        let single = self.is_single();
        let now = if single {
            self.zoom
        } else {
            Some(self.larger).filter(|n| *n != 1.0)
        };
        let title = now.map_or_else(|| "Fit".to_string(), |z| format!("{:.0} %", z * 100.0));
        let button = ui
            .button(RichText::new(title).size(size::SMALL))
            .on_hover_text("How large it is drawn");
        if !single {
            // All of them, as they fit.
            if button.clicked() {
                (self.larger, self.scrolled) = (1.0, 0.0);
            }
            return;
        }
        egui::Popup::menu(&button).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (name, zoom) in [
                ("Fit", None),
                ("50 %", Some(0.5)),
                ("100 %", Some(1.0)),
                ("200 %", Some(2.0)),
            ] {
                let icon = if self.zoom == zoom {
                    icons::CHECK
                } else {
                    icons::MAGNIFYING_GLASS
                };
                if widgets::menu_item(ui, icon, name, None, true).clicked() {
                    (self.zoom, self.pan) = (zoom, Vec2::ZERO);
                    ui.close();
                }
            }
        });
    }

    /// Shows the menu on a screen where the chosen rule applies, and on the
    /// one it was on once none is.
    fn suit(&mut self, editor: &mut Editor) {
        let screens = frames::screens(editor);
        let rule = self.rule(editor);
        let Some(rule) = rule else {
            if let Some(before) = self.before.take() {
                (self.screen, self.zoom, self.pan) = (before, None, Vec2::ZERO);
            }
            return;
        };
        if !self.is_single() || self.shows(&rule, &self.screen(&screens)) {
            return;
        }
        self.before.get_or_insert(self.screen);
        self.screen = match rules::screen_for(&rule, &screens, self.text) {
            Ok(name) => name,
            Err(size) => {
                editor.settings.screens.own = size;
                editor.settings.save();
                frames::OWN
            }
        };
        (self.zoom, self.pan) = (None, Vec2::ZERO);
    }

    /// The rule that is chosen.
    fn rule(&self, editor: &mut Editor) -> Option<Value> {
        let at = state(editor, &self.name).rule?;
        let sheet = editor.sheet(&self.name).ok()?;
        rules::all(sheet.value()).get(at).cloned()
    }

    /// Whether `rule` applies on `screen`: the page takes the device for it.
    fn shows(&self, rule: &Value, screen: &Screen) -> bool {
        let size = screen.size.map(|n| n / self.text);
        let (touch, controller) = self.device(Some(rule), screen);
        rules::applies(rule, size, touch, controller)
    }

    /// Whether the menu is used with fingers, and with a controller.
    fn device(&self, rule: Option<&Value>, screen: &Screen) -> (bool, bool) {
        let said = |key: &str| rule.and_then(|rule| rule[key].as_bool());
        let controller = said("controller").unwrap_or(self.view == View::Controller && said("touch") != Some(true));
        (said("touch").unwrap_or(screen.touch) && !controller, controller)
    }

    fn is_single(&self) -> bool {
        matches!(self.view, View::Edit | View::Controller)
    }

    fn screen(&self, all: &[Screen]) -> Screen {
        *all.iter().find(|s| s.name == self.screen).unwrap_or(&all[0])
    }

    fn try_it(&mut self, editor: &mut Editor, on: bool) {
        let state = state(editor, &self.name);
        state.tried = on;
        state.pose = None;
        if let Some(Some(Ok(preview))) = self.frames.get_mut(self.active).map(|f| &mut f.preview) {
            preview.try_it(on);
        }
    }

    /// The keys that mean something only here.
    fn keys(&mut self, ui: &Ui, editor: &mut Editor, json: &Value) {
        let front = super::front(editor).as_deref() == Some(self.name.as_str());
        let quiet = !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx());
        if !front || !quiet || editor.panel_has_keys() || editor.is_covered() || self.adder.is_some() {
            return;
        }
        let tried = state(editor, &self.name).tried;
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::F6) || (tried && pressed(Key::Escape)) {
            self.try_it(editor, !tried);
            return;
        }
        if tried || self.canvas.is_busy() || self.walk.is_busy() {
            return;
        }
        if state(editor, &self.name).picked.is_empty()
            && state(editor, &self.name).rule.is_some()
            && pressed(Key::Escape)
        {
            state(editor, &self.name).rule = None;
            self.suit(editor);
            return;
        }
        // Out of a part, once nothing in it is picked.
        if state(editor, &self.name).picked.is_empty()
            && let Some(from) = state(editor, &self.name).from.clone()
            && pressed(Key::Escape)
        {
            editor.request(Request::Open(from));
        }
        if pressed(Key::A) {
            state(editor, &self.name).adds = true;
        }
        if pressed(Key::Enter)
            && let Some(path) = state(editor, &self.name).primary().cloned()
            && tree::node(json, &path).is_some_and(|n| kinds::has_text(tree::kind(n)))
        {
            state(editor, &self.name).writing = Some(path);
        }
        if self.view == View::Controller {
            let route = self.frames.first().and_then(|f| Some(f.ready()?.route.clone()));
            for (key, way) in [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight]
                .into_iter()
                .zip(WAYS)
            {
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key))
                    && let Some(route) = &route
                {
                    Walk::step(editor, &self.name, route, way);
                }
            }
            return;
        }
        for (key, by) in [
            (Key::ArrowLeft, vec2(-1.0, 0.0)),
            (Key::ArrowRight, vec2(1.0, 0.0)),
            (Key::ArrowUp, vec2(0.0, -1.0)),
            (Key::ArrowDown, vec2(0.0, 1.0)),
        ] {
            for (modifiers, far) in [(Modifiers::NONE, false), (Modifiers::SHIFT, true)] {
                if ui.input_mut(|i| i.consume_key(modifiers, key)) {
                    canvas::nudge(editor, &self.name, json, by, far);
                }
            }
        }
    }

    /// Makes `frames` those of the view, and puts them into `room`. How large
    /// a point of the screen is in the one that is worked in.
    fn arrange(&mut self, ui: &Ui, editor: &mut Editor, whole: Rect) {
        let screens = frames::screens(editor);
        let mut wanted = frames::wanted(editor, self.view, &self.screen(&screens));
        for frame in &mut wanted {
            if let Some(old) = self.frames.iter_mut().find(|old| old.is(frame)) {
                frame.preview = old.preview.take();
            }
        }
        self.frames = wanted;
        self.active = self.active.min(self.frames.len().saturating_sub(1));
        let ppp = ui.ctx().pixels_per_point();
        if self.is_single() {
            let size = self.frames[0].screen.size;
            let room = whole.shrink2(vec2(28.0, 26.0));
            let fit = (room.width() / size[0]).min(room.height() / size[1]).clamp(0.05, 2.0);
            self.move_view(ui, whole, fit, size);
            self.frame(editor, whole, fit, size);
            let zoom = self.zoom.unwrap_or(fit);
            let rect = Rect::from_center_size(whole.center() + self.pan, vec2(size[0], size[1]) * zoom);
            self.frames[0].rect = frames::sharp(rect, ppp);
            return;
        }
        let sizes: Vec<[f32; 2]> = self.frames.iter().map(|f| f.screen.size).collect();
        let room = whole.shrink2(vec2(18.0, 10.0));
        if ui.rect_contains_pointer(whole) && !ui.ctx().any_popup_open() {
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().y));
            self.larger = (self.larger * zoom).clamp(0.3, 4.0);
            self.scrolled -= scroll;
        }
        let (rects, tall) = frames::side_by_side(&sizes, room.size(), self.larger);
        if std::mem::take(&mut state(editor, &self.name).framing).is_some() {
            // The one that is worked in, wherever it is.
            let rect = rects[self.active];
            self.scrolled = self
                .scrolled
                .clamp(rect.bottom() - room.height(), (rect.top() - 30.0).max(0.0));
        }
        self.scrolled = self.scrolled.clamp(0.0, (tall - room.height()).max(0.0));
        for (frame, rect) in self.frames.iter_mut().zip(rects) {
            let rect = rect.translate(room.min.to_vec2() - vec2(0.0, self.scrolled));
            frame.rect = frames::sharp(rect, ppp);
        }
        let tried = state(editor, &self.name).tried;
        let free = !self.canvas.is_busy() && state(editor, &self.name).writing.is_none() && !tried;
        if free
            && ui.rect_contains_pointer(whole)
            && !ui.ctx().any_popup_open()
            && let Some(at) = ui.input(|i| i.pointer.latest_pos())
            && let Some(over) = self.frames.iter().position(|f| f.rect.expand(8.0).contains(at))
        {
            self.active = over;
        }
    }

    /// The pictures and everything over them.
    fn picture(&mut self, ui: &mut Ui, editor: &mut Editor, json: &Value) {
        let t = theme(ui);
        let mut whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        let below = whole.split_top_bottom_at_y(whole.bottom() - checks::HIGH).1;
        whole.max.y = below.top();
        let clip = ui.clip_rect();
        ui.set_clip_rect(whole.intersect(clip));
        ui.painter().rect_filled(whole, 0.0, t.view_2d);
        let response = canvas::sense(ui, &self.name, whole);
        self.arrange(ui, editor, whole);
        let tried = state(editor, &self.name).tried;
        let poses: Vec<_> = {
            let state = state(editor, &self.name);
            let pose = state.pose.and_then(|pose| Some((state.primary()?.clone(), pose)));
            pose.into_iter().collect()
        };
        let ppp = ui.ctx().pixels_per_point();
        let active = self.active;
        let zoom = self.frames[active].rect.width() / self.frames[active].screen.size[0];
        let map = Map {
            origin: self.frames[active].rect.min,
            zoom,
        };
        let window = self.frames[active].rect;
        if tried && let Some(Ok(preview)) = &mut self.frames[active].preview {
            let at = ui.input(|i| i.pointer.latest_pos()).filter(|at| window.contains(*at));
            preview.feed(ui, at.map(|at| map.back(at)));
        }
        let theme_file = editor.project.as_ref().and_then(frames::theme_of);
        let (name, behind, text) = (self.name.clone(), BEHIND[self.behind].1, self.text);
        let (amount, route) = (self.amount, self.view == View::Controller);
        let rule = self.rule(editor);
        let device = |screen: &Screen| self.device(rule.as_ref(), screen);
        let look = |frame: &Frame| Look {
            scale: frame.rect.width() / frame.screen.size[0] * ppp,
            theme: theme_file.clone(),
            language: frame.language.clone(),
            poses: poses.clone(),
            seen: true,
            behind,
            touch: device(&frame.screen).0,
            controller: device(&frame.screen).1,
            insets: frame.screen.insets,
            text,
            amount,
            route,
            ..Look::new(&name, frame.screen.size)
        };
        let late = frames::show(editor, &mut self.frames, active, &mut self.turn, whole, &look);
        if let Some(Err(why)) = &self.frames[active].preview {
            let why = why.clone();
            widgets::empty(ui, icons::WARNING, "It can't be shown", &why, |_| {});
            return;
        }
        let Some(preview) = self.frames[active].ready() else {
            return;
        };
        editor.menus.busy |= (late || self.frames.iter().filter_map(Frame::ready).any(Preview::is_busy)) && !tried;
        let size = self.frames[active].screen.size;
        let state = state(editor, &self.name);
        state.placed.clone_from(&preview.placed);
        state.problems.clone_from(&preview.problems);
        state.colors.clone_from(&preview.colors);
        state.seen.clone_from(&preview.seen);
        state.window = Some(Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1])));
        let picked = state.picked.clone();
        for i in 0..self.frames.len() {
            if self.frames[i].rect.expand(30.0).intersects(whole) {
                self.one(ui, i, &picked, tried);
                self.ruled(ui, i, json, rule.as_ref());
            }
        }
        if tried {
            let said = self.frames[active].ready().and_then(|p| p.said.clone());
            let text = said.unwrap_or_else(|| "Use it as a player does. Escape goes back.".into());
            let at = pos2(whole.center().x, whole.bottom() - 16.0);
            canvas::label(ui.painter(), &t, at, &text, t.accent);
        } else if self.view == View::Controller {
            let route = self.frames[active].ready().map(|p| p.route.clone()).unwrap_or_default();
            self.walk
                .ui(ui, editor, &self.name, json, whole, map, &route, &response);
        } else {
            if is_blank(json)
                && self.is_single()
                && ui.ctx().dragged_id().is_none()
                && egui::DragAndDrop::payload::<super::Adding>(ui.ctx()).is_none()
            {
                self.begin(ui, editor, window.intersect(whole));
            }
            let room = if self.is_single() {
                whole
            } else {
                window.expand(10.0).intersect(whole)
            };
            self.canvas
                .ui(ui, editor, &self.name, json, room, window, map, &response);
            let name = self.name.clone();
            response.context_menu(|ui| context_menu(ui, editor, &name));
        }
        self.adding(ui, editor, whole);
        ui.set_clip_rect(clip);
        let lines = checks::gather(&self.frames, json, self.view);
        if let Some(to) = checks::bar(ui, editor, &self.name, json, below, &self.frames, &lines) {
            self.active = to;
            super::state(editor, &self.name).framing = Some(true);
        }
    }

    /// Frame `i` with its name.
    fn one(&self, ui: &Ui, i: usize, picked: &[tree::Path], tried: bool) {
        let t = theme(ui);
        let frame = &self.frames[i];
        let (window, on) = (frame.rect, i == self.active);
        let [w, h] = frame.screen.size;
        let shade = egui::Shadow {
            offset: [0, 4],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(70),
        };
        ui.painter().add(shade.as_shape(window, CornerRadius::ZERO));
        match frame.ready().and_then(Preview::texture) {
            Some(texture) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(texture, window, uv, Color32::WHITE);
            }
            None => drop(ui.painter().rect_filled(window, 0.0, BEHIND[self.behind].1)),
        }
        let single = self.is_single();
        let line = if on && !single { t.accent } else { t.line };
        ui.painter()
            .rect_stroke(window, 0.0, Stroke::new(1.0, line), StrokeKind::Outside);
        let map = Map {
            origin: window.min,
            zoom: window.width() / w,
        };
        covered(ui, &frame.screen, map, frame.screen.size);
        if !on && !tried {
            // The same thing here.
            for placed in frame.ready().into_iter().flat_map(|p| &p.placed) {
                if picked.contains(&placed.path) {
                    let line = Stroke::new(1.0, t.accent.gamma_multiply(0.75));
                    let rect = map.rect(placed.rect).intersect(window);
                    ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Outside);
                }
            }
        }
        let font = theme::regular(size::SMALL);
        let y = window.top() - 5.0;
        if single {
            let text = format!("{}  {w} \u{d7} {h}", frame.title);
            ui.painter()
                .text(pos2(window.right(), y), Align2::RIGHT_BOTTOM, text, font, t.text_faint);
            return;
        }
        let color = if on { t.text } else { t.text_dim };
        let name = pos2(window.left(), y);
        let name = ui.painter().text(
            name,
            Align2::LEFT_BOTTOM,
            &frame.title,
            theme::medium(size::SMALL),
            color,
        );
        let mut left = name.right() + 8.0;
        let flaws = frame.ready().map_or(0, |p| p.flaws.len());
        if flaws > 0 && !tried {
            let text = format!("{} {flaws}", icons::WARNING);
            let shown = ui
                .painter()
                .text(pos2(left, y), Align2::LEFT_BOTTOM, text, font.clone(), t.warn);
            left = shown.right() + 8.0;
        }
        let text = format!("{w} \u{d7} {h}");
        let galley = ui.painter().layout_no_wrap(text, font, t.text_faint);
        if self.view == View::Sizes && left + galley.size().x < window.right() {
            let at = pos2(window.right() - galley.size().x, y - galley.size().y);
            ui.painter().galley(at, galley, t.text_faint);
        }
    }

    /// Says which rules of the menu apply in frame `i`.
    fn ruled(&self, ui: &Ui, i: usize, json: &Value, rule: Option<&Value>) {
        let t = theme(ui);
        let frame = &self.frames[i];
        let size = frame.screen.size.map(|n| n / self.text);
        let (touch, controller) = self.device(rule, &frame.screen);
        if self.is_single() && rule.is_some_and(|rule| !self.shows(rule, &frame.screen)) {
            rules::elsewhere(ui, frame.rect);
        }
        let Some(on) = rules::on(json, size, touch, controller) else {
            return;
        };
        let text = format!("{}  {on}", icons::ARROWS_OUT_LINE_HORIZONTAL);
        let galley = ui.painter().layout_no_wrap(text, theme::regular(size::SMALL), t.guide);
        let below = pos2(frame.rect.left(), frame.rect.bottom() + 4.0);
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(Rect::from_x_y_ranges(
            frame.rect.x_range(),
            f32::NEG_INFINITY..=f32::INFINITY,
        )));
        painter.galley(below, galley, t.guide);
    }

    /// Moves and zooms the view with the mouse.
    fn move_view(&mut self, ui: &Ui, whole: Rect, fit: f32, size: [f32; 2]) {
        if !ui.rect_contains_pointer(whole) || ui.ctx().any_popup_open() {
            return;
        }
        let (zoom, scroll, middle, space, by, at) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta(),
                i.pointer.middle_down(),
                i.key_down(Key::Space) && i.pointer.primary_down(),
                i.pointer.delta(),
                i.pointer.latest_pos(),
            )
        });
        if zoom != 1.0
            && let Some(at) = at
        {
            let old = self.zoom.unwrap_or(fit);
            let new = (old * zoom).clamp(0.05, 8.0);
            // What is under the mouse stays there.
            let from = at - whole.center() - self.pan;
            self.pan -= from * (new / old - 1.0);
            self.zoom = Some(new);
        } else if scroll != Vec2::ZERO && self.zoom.is_some() {
            self.pan += scroll;
        }
        if middle || space {
            self.zoom.get_or_insert(fit);
            self.pan += by;
        }
        if let Some(zoom) = self.zoom {
            let most = (vec2(size[0], size[1]) * zoom + whole.size()) / 2.0 - Vec2::splat(40.0);
            self.pan = self.pan.clamp(-most, most);
        }
    }

    /// Shows what is picked large, or all of it.
    fn frame(&mut self, editor: &mut Editor, whole: Rect, fit: f32, size: [f32; 2]) {
        let state = state(editor, &self.name);
        let Some(picked) = state.framing.take() else { return };
        let rects = state.picked.iter().filter_map(|p| Some(state.placed(p)?.rect));
        let around = rects.reduce(|a, b| a.union(b)).filter(|r| picked && r.is_positive());
        let Some(around) = around else {
            (self.zoom, self.pan) = (None, Vec2::ZERO);
            return;
        };
        let zoom = ((whole.width() * 0.6) / around.width()).min((whole.height() * 0.6) / around.height());
        let zoom = zoom.clamp(fit, 4.0);
        let middle = pos2(size[0] / 2.0, size[1] / 2.0);
        self.zoom = Some(zoom);
        self.pan = (middle - around.center()) * zoom;
    }

    // Beginning -----------------------------------------------------------

    /// Ready screens to begin with, while nothing is in the menu.
    fn begin(&self, ui: &mut Ui, editor: &mut Editor, room: Rect) {
        let t = theme(ui);
        let columns = if room.width() > 520.0 { 3 } else { 2 };
        let card = vec2(
            ((room.width() - 60.0) / columns as f32 - 10.0).clamp(110.0, 210.0),
            88.0,
        );
        let rows = kinds::STARTS.len().div_ceil(columns);
        let size = vec2(
            card.x * columns as f32 + 10.0 * (columns as f32 - 1.0),
            (card.y + 10.0) * rows as f32 + 62.0,
        );
        let around = Rect::from_center_size(room.center(), size + vec2(40.0, 28.0));
        ui.painter().rect(
            around,
            CornerRadius::same(space::ROUND_LARGE),
            t.panel,
            Stroke::new(1.0, t.line),
            StrokeKind::Inside,
        );
        let place = Rect::from_center_size(room.center(), size);
        let title = place.center_top() + vec2(0.0, 8.0);
        let painter = ui.painter();
        painter.text(
            title,
            Align2::CENTER_CENTER,
            "Begin With",
            theme::semibold(size::TITLE),
            t.text,
        );
        for (i, start) in kinds::STARTS.iter().enumerate() {
            let at = vec2(
                (i % columns) as f32 * (card.x + 10.0),
                28.0 + (i / columns) as f32 * (card.y + 10.0),
            );
            let rect = Rect::from_min_size(place.min + at, card);
            let response = ui.interact(rect, ui.scope_id().with(("start", i)), Sense::click());
            let info = egui::WidgetInfo::labeled(egui::Role::Button, true, start.name);
            response.widget_info(|| info.clone());
            let hot = response.hovered() || response.has_focus();
            let line = Stroke::new(1.0, if hot { t.accent } else { t.line });
            let fill = if hot { t.hover } else { t.raised };
            let painter = ui.painter().with_clip_rect(rect.expand(1.0).intersect(ui.clip_rect()));
            painter.rect(rect, CornerRadius::same(space::ROUND), fill, line, StrokeKind::Inside);
            let color = if hot { t.accent } else { t.text_dim };
            let left = rect.left() + 12.0;
            let top = rect.top() + 18.0;
            painter.text(
                pos2(left, top),
                Align2::LEFT_CENTER,
                start.icon,
                theme::regular(18.0),
                color,
            );
            let name = theme::medium(size::BODY);
            painter.text(pos2(left + 26.0, top), Align2::LEFT_CENTER, start.name, name, t.text);
            let help = painter.layout(
                start.help.into(),
                theme::regular(size::SMALL),
                t.text_dim,
                card.x - 22.0,
            );
            painter.galley(pos2(left, top + 16.0), help, t.text_dim);
            if response.clicked() {
                let name = format!("Begin with {}", start.name);
                change(editor, &self.name, &name, None, |json| {
                    let whole = kinds::whole((start.file)());
                    let map = json.as_object_mut()?;
                    map.extend(whole.as_object()?.clone());
                    Some(Vec::new())
                });
            }
        }
        let text = "or press A, or drag something in from the left";
        let at = place.center_bottom() - vec2(0.0, 10.0);
        ui.painter().text(
            at,
            Align2::CENTER_CENTER,
            text,
            theme::regular(size::SMALL),
            t.text_faint,
        );
    }

    // The list at the mouse -----------------------------------------------

    fn adding(&mut self, ui: &mut Ui, editor: &mut Editor, whole: Rect) {
        if std::mem::take(&mut state(editor, &self.name).adds) {
            let at = ui.input(|i| i.pointer.latest_pos()).filter(|at| whole.contains(*at));
            self.adder = Some(Adder {
                typed: String::new(),
                at: at.unwrap_or(whole.left_top() + vec2(12.0, 12.0)),
                now: 0,
                new: true,
            });
        }
        let Some(adder) = &mut self.adder else { return };
        let t = theme(ui);
        let size = vec2(250.0, 330.0);
        let most = whole.max - size - vec2(8.0, 8.0);
        let at = pos2(
            adder.at.x.min(most.x).max(whole.left()),
            adder.at.y.min(most.y).max(whole.top()),
        );
        let mut picked = None;
        let area = egui::Area::new(egui::Id::unique(("menu adder", &self.name)))
            .order(egui::Order::Foreground)
            .fixed_pos(at);
        let shown = area.show(ui.ctx(), |ui| {
            let frame = egui::Frame::new()
                .fill(t.raised)
                .stroke(Stroke::new(1.0, t.active))
                .corner_radius(CornerRadius::same(space::ROUND_LARGE))
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(egui::Margin::same(8));
            frame.show(ui, |ui| {
                ui.set_width(size.x - 16.0);
                let edit = widgets::search(ui, &mut adder.typed, "Add\u{2026}", size.x - 16.0);
                if adder.new {
                    edit.request_focus();
                    adder.new = false;
                }
                if edit.changed() {
                    adder.now = 0;
                }
                let found = kinds::search(&adder.typed);
                let step = ui.input_mut(|i| {
                    let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
                    count(Key::ArrowDown) - count(Key::ArrowUp)
                });
                if !found.is_empty() {
                    adder.now = (adder.now as isize + step).rem_euclid(found.len() as isize) as usize;
                }
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                    picked = found.get(adder.now).copied();
                }
                ui.add_space(space::S);
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().max_height(size.y - 50.0).show(ui, |ui| {
                    ui.set_width(size.x - 16.0);
                    for (i, kind) in found.iter().enumerate() {
                        let (rect, line) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::click());
                        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, kind.name);
                        line.widget_info(|| info.clone());
                        if line.hovered() && ui.input(|i| i.pointer.is_moving()) {
                            adder.now = i;
                        }
                        if i == adder.now {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::same(space::ROUND), t.active);
                            if step != 0 {
                                line.scroll_to_me(None);
                            }
                        }
                        let font = theme::regular(size::ICON);
                        let (left, y) = (rect.left() + 14.0, rect.center().y);
                        ui.painter()
                            .text(pos2(left, y), Align2::CENTER_CENTER, kind.icon, font, t.text_dim);
                        let font = theme::regular(size::BODY);
                        ui.painter()
                            .text(pos2(left + 16.0, y), Align2::LEFT_CENTER, kind.name, font, t.text);
                        if line.on_hover_text(kind.help).clicked() {
                            picked = Some(*kind);
                        }
                    }
                    if found.is_empty() {
                        ui.label(RichText::new("Nothing is called that").color(t.text_faint));
                    }
                });
            });
        });
        let away = ui.input(|i| {
            let at = i.pointer.interact_pos();
            i.pointer.any_pressed() && at.is_some_and(|at| !shown.response.rect.contains(at))
        });
        let escaped = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if let Some(kind) = picked {
            super::add(editor, &self.name, kinds::new(kind.kind));
        }
        if away || escaped || picked.is_some() {
            self.adder = None;
        }
    }
}

fn titled(screen: &Screen) -> String {
    let [w, h] = screen.size;
    format!("{}  {w} \u{d7} {h}", screen.name)
}

/// Asks for the size of the screen that is the person's own; whether it was
/// changed.
fn own_size(ui: &mut Ui, editor: &mut Editor) -> bool {
    let mut size = editor.settings.screens.own;
    let mut done = false;
    let changed = ui.horizontal(|ui| {
        ui.add_space(30.0);
        ui.spacing_mut().item_spacing.x = space::S;
        let mut changed = false;
        for (i, n) in size.iter_mut().enumerate() {
            if i == 1 {
                ui.label("\u{d7}");
            }
            let field = egui::DragValue::new(n).range(100.0..=8000.0).max_decimals(0).speed(4.0);
            let field = ui.add(field).on_hover_text("Type or drag a size of your own");
            changed |= field.changed();
            done |= field.drag_stopped() || field.lost_focus();
        }
        changed
    });
    if changed.inner {
        editor.settings.screens.own = size;
    }
    if done {
        editor.settings.save();
    }
    changed.inner
}

/// The language that menus and levels are shown in.
fn language_button(ui: &mut Ui, editor: &mut Editor) {
    if editor.texts.book.tables.is_empty() {
        return;
    }
    let name = overlay::language(editor);
    let button = ui.button(format!("{}  {name}  {}", icons::TRANSLATE, icons::CARET_DOWN));
    let button = button.on_hover_text("The language it is shown in");
    egui::Popup::menu(&button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        overlay::languages(ui, editor);
    });
}

/// The parts of a phone's screen that its corners and camera cover.
fn covered(ui: &Ui, screen: &Screen, map: Map, size: [f32; 2]) {
    let [top, right, bottom, left] = screen.insets;
    if screen.insets == [0.0; 4] {
        return;
    }
    let safe = Rect::from_min_max(pos2(left, top), pos2(size[0] - right, size[1] - bottom));
    let line = Stroke::new(1.0, theme(ui).warn.gamma_multiply(0.7));
    let safe = map.rect(safe);
    let corners = [
        safe.left_top(),
        safe.right_top(),
        safe.right_bottom(),
        safe.left_bottom(),
        safe.left_top(),
    ];
    ui.painter().extend(egui::Shape::dashed_line(&corners, line, 5.0, 4.0));
}

/// Whether nothing is in the menu yet.
fn is_blank(json: &Value) -> bool {
    tree::node(json, &[]).is_some_and(|root| {
        tree::children(root).is_empty() && matches!(tree::kind(root), "row" | "column" | "grid" | "panel")
    })
}

impl AssetEditor for Page {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let read = match editor.sheet(&self.name) {
            Ok(sheet) => match &sheet.broken {
                Some(why) => Err((why.clone(), sheet.text().to_string())),
                None => Ok(sheet.value().clone()),
            },
            Err(why) => Err((why, String::new())),
        };
        let json = match read {
            Ok(json) if json["root"].is_object() => json,
            Ok(json) => {
                let text = crate::json::write(&json);
                broken(
                    ui,
                    editor,
                    &self.name,
                    "This menu can't be read",
                    "There is no \"root\" in it: the box that holds everything",
                    &text,
                );
                return;
            }
            Err((why, text)) => {
                broken(ui, editor, &self.name, "This menu can't be read", &why, &text);
                return;
            }
        };
        super::tidy(editor, &self.name, &json);
        ui.spacing_mut().item_spacing.y = 0.0;
        self.tools(ui, editor);
        if rules::bar(ui, editor, &self.name) {
            self.suit(editor);
        }
        let json = super::json(editor, &self.name);
        self.keys(ui, editor, &json);
        self.picture(ui, editor, &json);
    }
}

/// A file that can't be read: its text, with the line that is wrong.
pub(super) fn broken(ui: &mut Ui, editor: &mut Editor, name: &str, title: &str, why: &str, text: &str) {
    let t = theme(ui);
    let line: Option<usize> = why
        .split("line ")
        .nth(1)
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
    egui::Frame::new().inner_margin(egui::Margin::same(16)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::WARNING).size(18.0).color(t.warn));
            let title = RichText::new(title).font(theme::medium(size::TITLE));
            ui.label(title);
            if widgets::button(ui, icons::APP_WINDOW, "Open It as Text").clicked() {
                crate::files::open_outside(editor, &format!("assets/{name}"));
            }
        });
        ui.label(RichText::new(why).color(t.text_dim));
        ui.label(RichText::new("It is shown again as soon as the file is right.").color(t.text_faint));
        ui.add_space(space::M);
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, words) in text.lines().enumerate() {
                let wrong = Some(i + 1) == line;
                let color = if wrong { t.error } else { t.text_dim };
                let words = RichText::new(format!("{:>4}  {words}", i + 1))
                    .font(theme::mono(size::BODY))
                    .color(color);
                let shown = ui.add(egui::Label::new(words).extend());
                if wrong {
                    let across = Rect::from_x_y_ranges(ui.max_rect().x_range(), shown.rect.y_range());
                    ui.painter().rect_filled(across, 0.0, t.error.gamma_multiply(0.15));
                }
            }
        });
    });
}

/// Opens the file of a part, or shows it among the files.
pub fn open(editor: &mut Editor, name: &str, file: &str) {
    let file = super::file_from(name, file);
    super::state(editor, &file).from = Some(name.to_string());
    editor.request(Request::Open(file));
}

/// A new, empty menu.
pub fn blank() -> Vec<u8> {
    let text = crate::json::write(&json!({}));
    ponko::ui::patched_text(&text, &kinds::blank())
        .unwrap_or(text)
        .into_bytes()
}
