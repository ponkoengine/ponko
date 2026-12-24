//! The page of a theme: its colours, the picked style in all its states
//! beside each other, the picture that is its frame, and the menus that have
//! it, all as the game draws them.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Popup, PopupCloseBehavior, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use serde_json::{Value, json};

use super::board::{Board, Cell, posed};
use super::inspect::states_of;
use super::look::{self, STATES, contrast, title};
use super::{Asking, change, count, sample, shown_on, slice, state, uses};
use crate::document::words;
use crate::editor::Editor;
use crate::editors::said::segments;
use crate::editors::{AssetEditor, EditorDef};
use crate::fields::Env;
use crate::menus::preview::{Look, Preview, Seen, WORDS};
use crate::menus::{frames, ink, tree};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Theme,
        make: |name| Box::new(Page::new(name)),
    }
}

/// What the styles are seen on.
const BEHIND: [&str; 3] = ["Box", "Dark Game", "Bright Game"];
const DARK: Color32 = Color32::from_rgb(0x2b, 0x30, 0x3a);
/// Room for the name of a state over a widget, and for a number below it.
const HEAD: f32 = 26.0;
const FOOT: f32 = 24.0;
/// Menus shown at once.
const MENUS: usize = 4;
/// Longer than this, in seconds, new pictures don't take in one frame.
const PATIENCE: f32 = 0.012;

struct Page {
    name: String,
    behind: usize,
    states: Board,
    frame: Board,
    menus: Vec<(String, Result<Preview, String>)>,
}

/// One widget on the board.
struct Spot {
    /// With the names over and below it.
    whole: Rect,
    node: Value,
    title: String,
    /// The state that it is in.
    state: Option<usize>,
    /// The style that it shows, among all of them.
    style: Option<String>,
}

/// How much room a widget of `kind` needs.
fn room(kind: &str) -> Vec2 {
    match kind {
        "panel" | "scroll" | "column" | "row" | "grid" => vec2(196.0, 150.0),
        "list" => vec2(220.0, 280.0),
        "tabs" => vec2(560.0, 130.0),
        "radio_group" => vec2(200.0, 270.0),
        "table" | "chart" => vec2(280.0, 220.0),
        "split" => vec2(260.0, 220.0),
        "window" => vec2(260.0, 200.0),
        "color_picker" => vec2(290.0, 330.0),
        "image" => vec2(150.0, 120.0),
        "key_binding" | "text_input" | "dropdown" | "number_field" | "slider" => vec2(164.0, 100.0),
        _ => vec2(150.0, 108.0),
    }
}

/// Puts what is as large as `sizes` side by side into rows as wide as
/// `width`, and how high all are. One that says so ends its row.
fn in_rows(sizes: &[(Vec2, bool)], width: f32) -> (Vec<Rect>, f32) {
    let (mut at, mut high) = (Vec2::ZERO, 0.0_f32);
    let mut all = Vec::new();
    for (size, ends) in sizes {
        let size = vec2(size.x.min(width), size.y);
        if at.x > 0.0 && at.x + size.x > width {
            at = vec2(0.0, at.y + high);
            high = 0.0;
        }
        all.push(Rect::from_min_size(at.to_pos2(), size));
        at.x += if *ends { width + 1.0 } else { size.x };
        high = high.max(size.y);
    }
    (all, at.y + high)
}

/// What is seen through a colour that lets something through.
fn over(color: Color32, behind: Color32) -> Color32 {
    behind.blend(color)
}

/// The picture of a board, or why there is none.
pub fn picture(ui: &Ui, rect: Rect, board: &Board, behind: Color32) {
    let round = CornerRadius::same(space::ROUND);
    ui.painter().rect_filled(rect, round, behind);
    if let Some(texture) = board.ready().and_then(Preview::texture) {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let shape = egui::epaint::RectShape::filled(rect, round, Color32::WHITE).with_texture(texture, uv);
        ui.painter().add(shape);
    } else if let Some(why) = board.wrong() {
        let font = theme::regular(size::BODY);
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, why, font, Color32::GRAY);
    }
    let line = Stroke::new(1.0, theme(ui).line);
    ui.painter().rect_stroke(rect, round, line, StrokeKind::Inside);
}

/// The ink for words on `behind`.
fn ink_on(behind: Color32, strong: bool) -> Color32 {
    let light = contrast(Color32::WHITE, behind) > contrast(Color32::BLACK, behind);
    let base = if light { Color32::WHITE } else { Color32::BLACK };
    base.gamma_multiply(if strong { 0.85 } else { 0.55 })
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            behind: 0,
            states: Board::new("states"),
            frame: Board::new("frame"),
            menus: Vec::new(),
        }
    }

    fn behind(&self, editor: &mut Editor) -> Color32 {
        match self.behind {
            0 => {
                ink::color_of(&state(editor, &self.name).colors, "panel").unwrap_or(Color32::from_rgb(0x24, 0x28, 0x32))
            }
            1 => DARK,
            _ => Color32::from_rgb(0xb9, 0xd3, 0xe6),
        }
    }

    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor) {
        widgets::toolbar(ui, |ui| {
            let picked = state(editor, &self.name).picked.clone();
            let add = widgets::icon_button(ui, icons::PLUS, false, "Add a style");
            Popup::menu(&add).show(|ui| super::outline::add_menu(ui, editor, &self.name, picked.as_deref()));
            widgets::command_button(ui, editor, "edit.undo", false);
            widgets::command_button(ui, editor, "edit.redo", false);
            ui.separator();
            if ui.available_width() > 560.0 {
                ui.label(RichText::new("Seen On").size(size::SMALL).color(theme(ui).text_dim));
            }
            let room = vec2(300.0_f32.min(ui.available_width() - 8.0), space::ROW);
            let on = ui.allocate_ui(room, |ui| segments(ui, &BEHIND, Some(self.behind)));
            if let Some(i) = on.inner {
                self.behind = i;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let used = editor.project.as_ref().is_none_or(|p| super::is_used(p, &self.name));
                let help = "The settings of the project say then that the game has this theme";
                if !used
                    && widgets::small_button(ui, "Use It in the Game")
                        .on_hover_text(help)
                        .clicked()
                {
                    super::use_it(editor, &self.name);
                }
            });
        });
    }

    // The colours --------------------------------------------------------

    fn colors(&self, ui: &mut Ui, editor: &mut Editor, json: &Value) {
        heading(ui, "Colors", "");
        let known = state(editor, &self.name).colors.clone();
        let own = json["colors"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, _)| name.as_str());
        let mut names: Vec<String> = WORDS.iter().map(ToString::to_string).collect();
        for name in own {
            if !names.iter().any(|known| known == name) {
                names.push(name.to_string());
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            for name in &names {
                self.color(ui, editor, json, &known, name);
            }
            self.new_color(ui, editor, &names);
        });
    }

    fn color(&self, ui: &mut Ui, editor: &mut Editor, json: &Value, known: &[(String, Color32)], name: &str) {
        let t = theme(ui);
        let set = json["colors"][name].is_string();
        let shown = ink::color_of(known, name);
        let font = theme::regular(size::BODY);
        let text = ui
            .painter()
            .layout_no_wrap(words(name), font, if set { t.text } else { t.text_dim });
        let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 50.0, 32.0), Sense::click());
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Color {}", words(name)));
        response.widget_info(|| info.clone());
        let hot = response.hovered()
            || response.has_focus()
            || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
        let line = Stroke::new(1.0, if hot { t.active } else { t.line });
        let fill = if hot { t.hover } else { t.raised };
        ui.painter()
            .rect(rect, CornerRadius::same(space::ROUND), fill, line, StrokeKind::Inside);
        let swatch = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(28.0, 20.0));
        ink::tile(ui, swatch, shown.unwrap_or(Color32::TRANSPARENT));
        let at = pos2(swatch.right() + 8.0, rect.center().y - text.size().y / 2.0);
        ui.painter().galley(at, text, t.text);
        let help = if set {
            "Everything that has it follows"
        } else {
            "As the engine has it. Press to choose your own"
        };
        let free = !WORDS.contains(&name);
        Popup::menu(&response.on_hover_text(help))
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(250.0)
            .show(|ui| {
                ui.set_width(236.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(words(name)).font(theme::medium(size::BODY)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if free {
                            if widgets::icon_button(ui, icons::TRASH, false, "Delete this color\u{2026}").clicked() {
                                editor.menus.styles.asking = Some(Asking::delete(editor, &self.name, name, true));
                                ui.close();
                            }
                            let help = "Give it another name, wherever it is used\u{2026}";
                            if widgets::icon_button(ui, icons::PENCIL_SIMPLE, false, help).clicked() {
                                editor.menus.styles.asking = Some(Asking::rename(editor, &self.name, name, true));
                                ui.close();
                            }
                        } else if set && widgets::small_button(ui, "As Usual").clicked() {
                            let label = format!("Reset the Color {}", words(name));
                            change(editor, &self.name, &label, None, |json| set_color(json, name, None));
                            ui.close();
                        }
                    });
                });
                ui.add_space(space::S);
                let mut kept = std::mem::take(&mut editor.workspace.fields);
                let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
                let new = ink::picker(ui, &mut env, shown.unwrap_or(Color32::WHITE));
                let cancel = env.cancel;
                drop(env);
                editor.workspace.fields = kept;
                if cancel && let Ok(sheet) = editor.sheet(&self.name) {
                    sheet.cancel();
                } else if let Some(new) = new {
                    let mut hasher = DefaultHasher::new();
                    ("theme color", name).hash(&mut hasher);
                    let label = format!("Change the Color {}", words(name));
                    change(editor, &self.name, &label, Some(hasher.finish()), |json| {
                        set_color(json, name, Some(new))
                    });
                }
            });
    }

    fn new_color(&self, ui: &mut Ui, editor: &mut Editor, names: &[String]) {
        let t = theme(ui);
        let button = egui::Button::new(RichText::new(icons::PLUS).color(t.text_dim)).min_size(vec2(32.0, 32.0));
        let button = ui
            .add(button)
            .on_hover_text("A color with a name of its own, such as danger");
        Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(220.0);
                let state = state(editor, &self.name);
                let began = state.naming.is_none();
                let typed = state.naming.get_or_insert_default();
                let field = egui::TextEdit::singleline(typed).hint_text("Name, such as danger");
                let field = ui.add(field.desired_width(f32::INFINITY));
                if began {
                    field.request_focus();
                }
                let name = tree::name_of_text(typed);
                let taken = names.contains(&name);
                if taken {
                    ui.label(
                        RichText::new("There is one with this name")
                            .size(size::SMALL)
                            .color(t.warn),
                    );
                }
                let free = !typed.trim().is_empty() && !taken;
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let add = ui.add_enabled(free, egui::Button::new("Add It"));
                if add.clicked() || (free && enter) {
                    state.naming = None;
                    let start = ink::color_of(&state.colors, "accent").unwrap_or(Color32::WHITE);
                    let code = crate::fields::color::hex(start.to_srgba_unmultiplied().map(|c| f32::from(c) / 255.0));
                    let label = format!("Add the Color {}", words(&name));
                    change(editor, &self.name, &label, None, |json| {
                        set_color(json, &name, Some(code.into()))
                    });
                    ui.close();
                }
            });
        if !Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button)) {
            state(editor, &self.name).naming = None;
        }
    }

    // The states ---------------------------------------------------------

    /// The widgets to show, each with its room; and whether the first one has
    /// parts that are in the states.
    fn spots(&self, editor: &mut Editor, width: f32) -> (Vec<Spot>, f32, bool) {
        let mut spots = Vec::new();
        let mut parts = false;
        let spot = |node: Value, title: String, state: Option<usize>, style: Option<String>| Spot {
            whole: Rect::ZERO,
            node,
            title,
            state,
            style,
        };
        let picked = state(editor, &self.name).picked.clone();
        let mut sizes = Vec::new();
        if let Some(style) = &picked {
            let kinds = shown_on(editor, &self.name, style);
            let states = states_of(editor, &self.name, style);
            for (row, kind) in kinds.iter().enumerate() {
                let node = sample(style, kind);
                let opened = matches!(style.as_str(), "menu" | "menu_item");
                if opened || matches!(kind.as_str(), "list" | "tabs" | "radio_group") {
                    parts |= row == 0;
                    sizes.push((if opened { vec2(220.0, 330.0) } else { room(kind) }, true));
                    spots.push(spot(node, String::new(), None, None));
                    continue;
                }
                // All states in one row if they can be, each kind in its own.
                let least = room(kind).x - 26.0;
                let in_row = ((width / least).floor() as usize).clamp(1, states.len());
                let each = (width / in_row as f32).min(least + 70.0).floor();
                for (i, at) in states.iter().enumerate() {
                    let (node, _) = posed(&node, *at);
                    let ends = (i + 1) % in_row == 0 || i + 1 == states.len();
                    sizes.push((vec2(each, room(kind).y), ends));
                    spots.push(spot(node, STATES[*at].1.to_string(), Some(*at), None));
                }
            }
        } else {
            let json = super::json(editor, &self.name);
            let rows = look::tree(&json).into_iter().map(|(name, _)| name);
            let own = rows.filter(|name| !look::is_widget(name));
            let plain = [
                "button",
                "toggle",
                "slider",
                "progress",
                "dropdown",
                "text_input",
                "number_field",
                "label",
            ];
            let large = ["panel", "radio_group", "list", "tabs"];
            // All as wide as one column, or as two.
            let column = (width / (width / 172.0).floor().max(1.0)).floor();
            let all: Vec<String> = own.chain(plain.into_iter().chain(large).map(str::to_string)).collect();
            for style in all {
                let kind = shown_on(editor, &self.name, &style).swap_remove(0);
                let mut node = sample(&style, &kind);
                if node["children"].as_array().is_some_and(|c| c.len() == STATES.len()) {
                    // Without the names of states.
                    node = crate::menus::kinds::new(&kind);
                }
                if kind == "list" {
                    node["items"] = json!(["First", "Second", "Third"]);
                    node["layout"]["height"] = json!(130);
                    node["selected"] = json!(0);
                }
                let size = match kind.as_str() {
                    "tabs" | "list" | "radio_group" | "panel" => vec2(2.0 * column, 190.0),
                    _ => vec2(column, room(&kind).y),
                };
                sizes.push((size, false));
                spots.push(spot(node, title(&style), None, Some(style)));
            }
        }
        let (rects, high) = in_rows(&sizes, width);
        for (spot, rect) in spots.iter_mut().zip(rects) {
            spot.whole = rect;
        }
        (spots, high, parts)
    }

    fn board(&mut self, ui: &mut Ui, editor: &mut Editor, json: &Value) {
        let name = self.name.clone();
        let width = ui.available_width().floor();
        let (spots, high, parts) = self.spots(editor, width);
        let behind = self.behind(editor);
        let cells: Vec<Cell> = spots
            .iter()
            .map(|spot| {
                let mut rect = spot.whole;
                rect.min.y += HEAD;
                rect.max.y -= FOOT;
                Cell {
                    rect,
                    on: (self.behind == 0 && matches!(tree::kind(&spot.node), "panel" | "window")).then_some(DARK),
                    pose: spot.state.and_then(|at| posed(&spot.node, at).1),
                    node: spot.node.clone(),
                }
            })
            .collect();
        let (rect, _) = ui.allocate_exact_size(vec2(width, high), Sense::hover());
        self.states.show(editor, &name, &cells, rect.size(), behind, parts);
        picture(ui, rect, &self.states, behind);
        let Some(preview) = self.states.ready() else { return };
        let state = state(editor, &name);
        state.colors.clone_from(&preview.colors);
        state.seen = Default::default();
        let t = theme(ui);
        for (i, (place, seen)) in preview.parts.iter().enumerate().take(STATES.len()) {
            state.seen[i] = Some(seen.clone());
            let place = place.translate(rect.min.to_vec2()).expand(2.0);
            let response = ui.interact(place, ui.scope_id().with(("part", i)), Sense::click());
            let info = egui::WidgetInfo::labeled(egui::Role::Button, true, STATES[i].1);
            response.widget_info(|| info.clone());
            if state.state == i || response.hovered() {
                let color = if state.state == i {
                    t.accent
                } else {
                    ink_on(behind, false)
                };
                let round = CornerRadius::same(space::ROUND);
                ui.painter()
                    .rect_stroke(place, round, Stroke::new(1.0, color), StrokeKind::Outside);
            }
            if response.clicked() {
                state.state = i;
            }
        }
        for (i, spot) in spots.iter().enumerate() {
            let whole = spot.whole.translate(rect.min.to_vec2());
            let seen = self.states.seen(i);
            if let Some(at) = spot.state.filter(|at| state.seen[*at].is_none()) {
                state.seen[at] = seen.cloned();
            }
            let response = ui.interact(whole.shrink(4.0), ui.scope_id().with(("spot", i)), Sense::click());
            if spot.state.is_some() || spot.style.is_some() {
                let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &spot.title);
                response.widget_info(|| info.clone());
                let on = spot.state == Some(state.state);
                let color = if on {
                    Some(t.accent)
                } else {
                    response.hovered().then(|| ink_on(behind, false))
                };
                if let Some(color) = color {
                    let round = CornerRadius::same(space::ROUND);
                    ui.painter()
                        .rect_stroke(whole.shrink(4.0), round, Stroke::new(1.0, color), StrokeKind::Inside);
                }
                if response.clicked() {
                    match &spot.style {
                        Some(style) => state.pick(Some(style.clone())),
                        None => state.state = spot.state.unwrap_or(0),
                    }
                }
            }
            let small = theme::regular(size::SMALL);
            let top = whole.center_top() + vec2(0.0, 16.0);
            let strong = spot.state == Some(state.state);
            ui.painter().text(
                top,
                Align2::CENTER_CENTER,
                &spot.title,
                small.clone(),
                ink_on(behind, strong),
            );
            let style = spot.style.as_ref().or(state.picked.as_ref());
            // Nobody can say it of a text on a picture.
            let pictured = style.is_some_and(|style| slice::is_pictured(json, style));
            if spot.state != Some(4)
                && !pictured
                && let Some(seen) = seen
                && let Some((text, low)) = readable(&spot.node, seen, behind)
            {
                let bottom = whole.center_bottom() - vec2(0.0, 15.0);
                let color = if low { t.warn } else { ink_on(behind, false) };
                let text = if low {
                    format!("{}  {text}", icons::WARNING)
                } else {
                    text
                };
                let shown = ui.painter().text(bottom, Align2::CENTER_CENTER, text, small, color);
                let help = if low {
                    "Many can't read this. Letters need 4.5 : 1, large ones 3 : 1"
                } else {
                    "How much the text stands out"
                };
                let id = ui.scope_id().with(("contrast", i));
                ui.interact(shown.expand(3.0), id, Sense::hover()).on_hover_text(help);
            }
        }
    }

    // The menus ----------------------------------------------------------

    /// Real menus that have the picked style, or the theme.
    fn used(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let picked = state(editor, &self.name).picked.clone();
        let all = uses(editor);
        let places: super::Places = match &picked {
            Some(style) => all.of(&self.name, style).to_vec(),
            None => all
                .menus(&self.name)
                .into_iter()
                .map(|menu| (menu, Vec::new()))
                .collect(),
        };
        let about = match (&picked, places.len()) {
            (_, 0) => String::new(),
            (Some(_), _) => count(&places),
            (None, 1) => "1 menu".to_string(),
            (None, n) => format!("{n} menus"),
        };
        heading(ui, "In Your Menus", &about);
        self.menus
            .retain(|(menu, _)| places.iter().any(|(place, _)| place == menu));
        if places.is_empty() {
            let text = match &picked {
                Some(style) if look::is_widget(style) => format!("No menu has a {} yet.", title(style)),
                Some(style) => format!("No menu has {} yet. Choose it for a node under Style.", title(style)),
                None => "No menu has this theme yet.".to_string(),
            };
            ui.label(RichText::new(text).color(theme(ui).text_dim));
            return;
        }
        let window = frames::screens(editor)[0].size;
        let gap = 14.0;
        let columns = ((ui.available_width() + gap) / (300.0 + gap)).floor().max(1.0);
        let wide = ((ui.available_width() + gap) / columns - gap).min(420.0).floor();
        let small = vec2(wide, wide * window[1] / window[0].max(1.0));
        let began = Instant::now();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for (menu, paths) in places.iter().take(MENUS) {
                self.menu(ui, editor, menu, paths, window, small, began);
            }
        });
        if places.len() > MENUS {
            let text = format!("and {} more", places.len() - MENUS);
            ui.label(RichText::new(text).size(size::SMALL).color(theme(ui).text_dim));
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one picture of several that have most in common"
    )]
    fn menu(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        menu: &str,
        paths: &[tree::Path],
        window: [f32; 2],
        small: Vec2,
        began: Instant,
    ) {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(small + vec2(0.0, 22.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open {menu}"));
        response.widget_info(|| info.clone());
        let picture = Rect::from_min_size(rect.min, small);
        let zoom = small.x / window[0].max(1.0);
        let at = self.menus.iter().position(|(known, _)| known == menu);
        let old = at.is_none_or(|at| self.menus[at].1.as_ref().is_ok_and(|p| p.is_old(editor)));
        if old && began.elapsed().as_secs_f32() < PATIENCE {
            let mut look = Look::new(menu, window);
            look.theme = Some(self.name.clone());
            look.scale = zoom * ui.ctx().pixels_per_point();
            let new = Preview::new(editor, look);
            self.menus.retain(|(known, _)| known != menu);
            self.menus.push((menu.to_string(), new));
        }
        let hot = response.hovered() || response.has_focus();
        let round = CornerRadius::same(space::ROUND);
        ui.painter().rect_filled(picture, round, t.field);
        if let Some((_, Ok(preview))) = self.menus.iter_mut().find(|(known, _)| known == menu) {
            let mut look = Look::new(menu, window);
            look.theme = Some(self.name.clone());
            look.scale = zoom * ui.ctx().pixels_per_point();
            preview.show(editor, look);
            if let Some(texture) = preview.texture() {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let shape = egui::epaint::RectShape::filled(picture, round, Color32::WHITE).with_texture(texture, uv);
                ui.painter().add(shape);
            }
            if hot {
                for placed in preview.placed.iter().filter(|p| paths.contains(&p.path)) {
                    let at = |p: egui::Pos2| picture.min + p.to_vec2() * zoom;
                    let around = Rect::from_min_max(at(placed.rect.min), at(placed.rect.max)).expand(2.0);
                    let line = Stroke::new(1.5, t.accent);
                    let painter = ui.painter().with_clip_rect(picture);
                    painter.rect_stroke(around, 3.0, line, StrokeKind::Outside);
                }
            }
        } else {
            ui.ctx().request_repaint();
        }
        let line = Stroke::new(1.0, if hot { t.accent } else { t.line });
        ui.painter().rect_stroke(picture, round, line, StrokeKind::Inside);
        let text = if paths.is_empty() {
            menu.to_string()
        } else {
            format!("{menu}   {}", paths.len())
        };
        let font = theme::regular(size::SMALL);
        let at = pos2(rect.left() + 2.0, rect.bottom() - 8.0);
        ui.painter().text(
            at,
            Align2::LEFT_CENTER,
            text,
            font,
            if hot { t.text } else { t.text_dim },
        );
        if response.on_hover_text("Open it").clicked() {
            super::outline::show(editor, menu, paths);
        }
    }
}

/// Sets colour `name` of a theme.
fn set_color(json: &mut Value, name: &str, value: Option<Value>) {
    let mut colors = json["colors"].as_object().cloned().unwrap_or_default();
    match value {
        Some(value) => drop(colors.insert(name.into(), value)),
        None => drop(colors.remove(name)),
    }
    if !colors.is_empty() {
        json["colors"] = Value::Object(colors);
    } else if let Some(json) = json.as_object_mut() {
        json.remove("colors");
    }
}

/// How much the text of a widget stands out, and whether that is too little
/// to read; `None` for one that nobody can say it of.
fn readable(node: &Value, seen: &Seen, behind: Color32) -> Option<(String, bool)> {
    let kind = tree::kind(node);
    let on_fill = matches!(kind, "button" | "dropdown" | "text_input" | "number_field");
    let on_board = matches!(kind, "label" | "title" | "toggle");
    if !on_fill && !on_board {
        return None;
    }
    let fill = if on_fill || seen.background.a() > 0 && kind != "toggle" {
        over(seen.background, behind)
    } else {
        behind
    };
    let much = contrast(over(seen.color, fill), fill);
    let least = if seen.text_size >= 24.0 { 3.0 } else { 4.5 };
    Some((format!("{much:.1} : 1"), much < least))
}

fn heading(ui: &mut Ui, text: &str, about: &str) {
    ui.add_space(space::L);
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).font(theme::semibold(size::TITLE)));
        ui.label(RichText::new(about).size(size::SMALL).color(theme(ui).text_dim));
    });
    ui.add_space(space::S);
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
            Ok(json) => json,
            Err((why, text)) => {
                crate::menus::broken(ui, editor, &self.name, "This theme can't be read", &why, &text);
                return;
            }
        };
        // Undone, or changed by another program.
        let picked = state(editor, &self.name).picked.clone();
        if picked.is_some_and(|style| !look::tree(&json).iter().any(|(name, _)| *name == style)) {
            state(editor, &self.name).pick(None);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.tools(ui, editor);
        ScrollArea::vertical()
            .id_salt("theme page")
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(18, 4))
                    .show(ui, |ui| {
                        self.colors(ui, editor, &json);
                        let picked = state(editor, &self.name).picked.clone();
                        let (text, about) = match &picked {
                            Some(style) => (title(style), "Press a state to change it"),
                            None => ("Styles".to_string(), "Press one to change it"),
                        };
                        heading(ui, &text, about);
                        self.board(ui, editor, &json);
                        if let Some(style) = picked.filter(|style| slice::of(&json, &self.name, style).is_some()) {
                            heading(ui, "Its Picture", "");
                            let kind = shown_on(editor, &self.name, &style).swap_remove(0);
                            let behind = self.behind(editor);
                            slice::show(ui, editor, &self.name, &style, &kind, &mut self.frame, behind);
                        }
                        self.used(ui, editor);
                        ui.add_space(space::XL);
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_goes_into_the_next_row() {
        let sizes = [
            vec2(100.0, 50.0),
            vec2(100.0, 80.0),
            vec2(100.0, 50.0),
            vec2(400.0, 20.0),
        ]
        .map(|s| (s, false));
        let (rects, high) = in_rows(&sizes, 220.0);
        assert_eq!(rects[2].min, pos2(0.0, 80.0));
        assert_eq!((rects[3].min, rects[3].width()), (pos2(0.0, 130.0), 220.0));
        assert_eq!(high, 150.0);
        let (rects, _) = in_rows(&[(vec2(50.0, 10.0), true), (vec2(50.0, 10.0), false)], 220.0);
        assert_eq!(rects[1].min, pos2(0.0, 10.0));
    }

    #[test]
    fn a_text_that_hardly_stands_out_is_marked() {
        let seen = |color, text_size| Seen {
            background: Color32::from_rgb(0x40, 0x44, 0x50),
            color,
            border: Color32::BLACK,
            border_width: 0.0,
            accent: Color32::RED,
            text_size,
            order: Vec::new(),
        };
        let node = json!({ "kind": "button" });
        let low = |color, size| readable(&node, &seen(color, size), Color32::BLACK).unwrap().1;
        assert!(!low(Color32::WHITE, 18.0));
        assert!(low(Color32::from_gray(150), 18.0));
        assert!(!low(Color32::from_gray(150), 24.0));
    }
}
