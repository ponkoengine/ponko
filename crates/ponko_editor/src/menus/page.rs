//! The page of a menu: its tools, the picture in the middle with everything
//! that can be done in it, and a way to begin when nothing is in it yet.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use super::canvas::{self, Canvas, Map};
use super::preview::{Look, Preview};
use super::{change, context_menu, kinds, state, tree};
use crate::editor::{Editor, Request};
use crate::editors::{AssetEditor, EditorDef};
use crate::project::{AssetKind, Project};
use crate::theme::{self, size, space, theme};
use crate::{icons, overlay, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Menu,
        make: |name| Box::new(Page::new(name)),
    }
}

/// A window a game may have.
pub struct Screen {
    pub name: &'static str,
    /// Its size in points, 0 for that of the game's own window.
    pub size: [f32; 2],
    pub touch: bool,
    /// What its corners and camera cover: top, right, bottom, left.
    pub insets: [f32; 4],
}

const fn screen(name: &'static str, w: f32, h: f32) -> Screen {
    Screen {
        name,
        size: [w, h],
        touch: false,
        insets: [0.0; 4],
    }
}

pub const SCREENS: [Screen; 7] = [
    screen("The Game's Window", 0.0, 0.0),
    Screen {
        name: "Phone",
        size: [844.0, 390.0],
        touch: true,
        insets: [0.0, 47.0, 21.0, 47.0],
    },
    Screen {
        name: "Phone, Upright",
        size: [390.0, 844.0],
        touch: true,
        insets: [47.0, 0.0, 34.0, 0.0],
    },
    Screen {
        name: "Tablet",
        size: [1180.0, 820.0],
        touch: true,
        insets: [24.0, 0.0, 20.0, 0.0],
    },
    screen("Steam Deck", 1280.0, 800.0),
    screen("Full HD", 1920.0, 1080.0),
    screen("Wide Screen", 2560.0, 1080.0),
];

/// Behind the menu, as the game may be.
const BEHIND: [(&str, Color32); 3] = [
    ("Dark Game", Color32::from_rgb(0x2b, 0x30, 0x3a)),
    ("Bright Game", Color32::from_rgb(0xb9, 0xd3, 0xe6)),
    ("Grey", Color32::from_rgb(0x80, 0x80, 0x80)),
];

struct Page {
    name: String,
    canvas: Canvas,
    preview: Option<Result<Preview, String>>,
    screen: usize,
    behind: usize,
    /// How large the picture is drawn; as it fits without one.
    zoom: Option<f32>,
    pan: Vec2,
    adder: Option<Adder>,
}

/// The list that is opened with a key, at the mouse.
struct Adder {
    typed: String,
    at: Pos2,
    now: usize,
    new: bool,
}

/// The size of a screen, for a project whose window has `own`.
pub fn size_of(screen: &Screen, project: Option<&Project>) -> [f32; 2] {
    if screen.size[0] > 0.0 {
        return screen.size;
    }
    project.and_then(|p| p.window).unwrap_or([1280.0, 720.0])
}

/// The theme file that the game's code loads, else the only one there is.
pub fn theme_of(project: &Project) -> Option<String> {
    let all = project.of_kind(AssetKind::Theme);
    let in_code = |name: &&String| project.index.uses(name).iter().any(|u| u.file.ends_with(".rs"));
    let used = all.iter().find(in_code).cloned();
    used.or_else(|| all.into_iter().next())
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            canvas: Canvas::default(),
            preview: None,
            screen: 0,
            behind: 0,
            zoom: None,
            pan: Vec2::ZERO,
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
            let own = size_of(&SCREENS[0], editor.project.as_ref());
            let size = |i: usize| if i == 0 { own } else { SCREENS[i].size };
            let [w, h] = size(self.screen);
            let button = ui.button(format!("{}  {w} \u{d7} {h}  {}", icons::MONITOR, icons::CARET_DOWN));
            let button = button.on_hover_text("How large the game's window is");
            egui::Popup::menu(&button).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, screen) in SCREENS.iter().enumerate() {
                    let [w, h] = size(i);
                    let icon = match (i == self.screen, screen.touch) {
                        (true, _) => icons::CHECK,
                        (false, true) => icons::DEVICE_MOBILE,
                        (false, false) => icons::MONITOR,
                    };
                    if widgets::menu_item(ui, icon, &format!("{}  {w} \u{d7} {h}", screen.name), None, true).clicked() {
                        (self.screen, self.zoom, self.pan) = (i, None, Vec2::ZERO);
                        ui.close();
                    }
                }
            });
            language_button(ui, editor);
            let button = widgets::icon_button(ui, icons::IMAGE, false, "What is behind the menu");
            egui::Popup::menu(&button).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, (name, _)) in BEHIND.iter().enumerate() {
                    let icon = if i == self.behind { icons::CHECK } else { icons::SQUARE };
                    if widgets::menu_item(ui, icon, name, None, true).clicked() {
                        self.behind = i;
                        ui.close();
                    }
                }
            });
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
                let zoom = self
                    .zoom
                    .map_or_else(|| "Fit".to_string(), |z| format!("{:.0} %", z * 100.0));
                let button = ui
                    .button(RichText::new(zoom).size(size::SMALL))
                    .on_hover_text("How large it is drawn");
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
            });
        });
    }

    fn try_it(&mut self, editor: &mut Editor, on: bool) {
        let state = state(editor, &self.name);
        state.tried = on;
        state.pose = None;
        if let Some(Ok(preview)) = &mut self.preview {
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
        if tried || self.canvas.is_busy() {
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

    /// The picture and everything over it.
    fn picture(&mut self, ui: &mut Ui, editor: &mut Editor, json: &Value) {
        let t = theme(ui);
        let whole = ui.available_rect_before_wrap();
        ui.allocate_rect(whole, Sense::hover());
        ui.set_clip_rect(whole.intersect(ui.clip_rect()));
        ui.painter().rect_filled(whole, 0.0, t.view_2d);
        let screen = &SCREENS[self.screen];
        let size = size_of(screen, editor.project.as_ref());
        let room = whole.shrink2(vec2(28.0, 26.0));
        let fit = (room.width() / size[0]).min(room.height() / size[1]).clamp(0.05, 2.0);
        let response = canvas::sense(ui, &self.name, whole);
        self.move_view(ui, whole, fit, size);
        self.frame(editor, whole, fit, size);
        let zoom = self.zoom.unwrap_or(fit);
        let window = Rect::from_center_size(whole.center() + self.pan, vec2(size[0], size[1]) * zoom);
        // On whole pixels it is as sharp as in the game.
        let ppp = ui.ctx().pixels_per_point();
        let window = Rect::from_min_size(
            pos2((window.left() * ppp).round() / ppp, (window.top() * ppp).round() / ppp),
            window.size(),
        );
        let old = match &self.preview {
            Some(Ok(preview)) => preview.is_old(editor),
            Some(Err(_)) => false,
            None => true,
        };
        let tried = state(editor, &self.name).tried;
        let pose = {
            let state = state(editor, &self.name);
            state.pose.and_then(|pose| Some((state.primary()?.clone(), pose)))
        };
        let look = Look {
            scale: zoom * ppp,
            theme: editor.project.as_ref().and_then(theme_of),
            language: editor.texts.language().to_string(),
            pose,
            behind: BEHIND[self.behind].1,
            touch: screen.touch,
            insets: screen.insets,
            ..Look::new(&self.name, size)
        };
        if old {
            self.preview = Some(Preview::new(editor, look.clone()));
        }
        let map = Map {
            origin: window.min,
            zoom,
        };
        let preview = match &mut self.preview {
            Some(Ok(preview)) => preview,
            Some(Err(why)) => {
                let why = why.clone();
                widgets::empty(ui, icons::WARNING, "It can't be shown", &why, |_| {});
                return;
            }
            None => return,
        };
        if tried {
            let at = ui.input(|i| i.pointer.latest_pos()).filter(|at| window.contains(*at));
            preview.feed(ui, at.map(|at| map.back(at)));
        }
        let texture = preview.show(editor, look);
        editor.menus.busy |= preview.is_busy() && !preview.tried;
        let state = state(editor, &self.name);
        state.placed.clone_from(&preview.placed);
        state.problems.clone_from(&preview.problems);
        state.colors.clone_from(&preview.colors);
        state.window = Some(Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1])));
        let shade = egui::Shadow {
            offset: [0, 4],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(70),
        };
        ui.painter().add(shade.as_shape(window, CornerRadius::ZERO));
        if let Some(texture) = texture {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture, window, uv, Color32::WHITE);
        }
        let line = Stroke::new(1.0, t.line);
        ui.painter().rect_stroke(window, 0.0, line, StrokeKind::Outside);
        covered(ui, screen, map, size);
        let [w, h] = size;
        let text = format!("{}  {w} \u{d7} {h}", screen.name);
        let at = window.right_top() - vec2(0.0, 5.0);
        ui.painter().text(
            at,
            Align2::RIGHT_BOTTOM,
            text,
            theme::regular(size::SMALL),
            t.text_faint,
        );
        if tried {
            let said = preview.said.clone();
            let text = said.unwrap_or_else(|| "Use it as a player does. Escape goes back.".into());
            let at = pos2(whole.center().x, whole.bottom() - 16.0);
            canvas::label(ui.painter(), &t, at, &text, t.accent);
            return;
        }
        if is_blank(json)
            && ui.ctx().dragged_id().is_none()
            && egui::DragAndDrop::payload::<super::Adding>(ui.ctx()).is_none()
        {
            self.begin(ui, editor, window.intersect(whole));
        }
        self.canvas
            .ui(ui, editor, &self.name, json, whole, window, map, &response);
        let name = self.name.clone();
        response.context_menu(|ui| context_menu(ui, editor, &name));
        self.adding(ui, editor, whole);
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
                    "There is no \"root\" in it: the box that holds everything",
                    &text,
                );
                return;
            }
            Err((why, text)) => {
                broken(ui, editor, &self.name, &why, &text);
                return;
            }
        };
        super::tidy(editor, &self.name, &json);
        ui.spacing_mut().item_spacing.y = 0.0;
        self.tools(ui, editor);
        self.keys(ui, editor, &json);
        self.picture(ui, editor, &json);
    }
}

/// A file that can't be read: its text, with the line that is wrong.
fn broken(ui: &mut Ui, editor: &mut Editor, name: &str, why: &str, text: &str) {
    let t = theme(ui);
    let line: Option<usize> = why
        .split("line ")
        .nth(1)
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
    egui::Frame::new().inner_margin(egui::Margin::same(16)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::WARNING).size(18.0).color(t.warn));
            let title = RichText::new("This menu can't be read").font(theme::medium(size::TITLE));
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
