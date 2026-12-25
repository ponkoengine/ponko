//! The running game where the level is otherwise: the Hierarchy's page of
//! what is in it now, the Inspector of one thing there, graphs, and the
//! list of what was changed by hand. Everything here has an orange frame,
//! so nobody takes one for the other. What it shows is kept in
//! `running.rs`.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Pos2, RichText, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2, pos2,
};
use serde_json::{Map, Value, json};

use super::inspector::{heading, line_under, rank, search_words};
use super::sections::{body, note};
use crate::about;
use crate::document::Entity;
use crate::editor::{Editor, Request};
use crate::fields::{self, Ask, Env, Field};
use crate::running::{Change, Home, PAST, VIEWS, Watch};
use crate::schema::guess;
use crate::theme::{self, Theme, size, space, theme};
use crate::{entities, icons, widgets};

const ROW: f32 = 23.0;
const STEP: f32 = 14.0;
const SPEEDS: [f64; 7] = [0.1, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0];

/// The line around a panel that shows the game.
fn frame(ui: &Ui, live: bool) {
    let t = theme(ui);
    let color = if live { t.accent } else { t.text_faint };
    let rect = ui.max_rect().expand(1.0).intersect(ui.clip_rect());
    ui.painter()
        .rect_stroke(rect, CornerRadius::ZERO, Stroke::new(2.0, color), StrokeKind::Inside);
}

/// The Hierarchy's two pages, while there is a game. Whether the game's is
/// in front, and shown.
pub fn page(ui: &mut Ui, editor: &mut Editor) -> bool {
    let live = editor.running.is_live();
    if !live && !editor.running.shown {
        return false;
    }
    let area = ui.max_rect();
    clicked_in(ui, editor, area);
    tabs(ui, editor, live);
    if !editor.running.shown {
        return false;
    }
    tools(ui, editor, live);
    if !live {
        note(
            ui,
            icons::INFO,
            theme(ui).text_dim,
            "The game has ended. This is how it was last.",
        );
        ui.add_space(space::S);
    }
    rows(ui, editor, live);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
    ui.set_clip_rect(area.expand(2.0));
    frame(&ui, live);
    true
}

/// Notes whether the last click was on the running game's lists or anywhere
/// else.
fn clicked_in(ui: &Ui, editor: &mut Editor, area: egui::Rect) {
    let pressed = ui.input(|i| i.pointer.any_pressed());
    if pressed && ui.rect_contains_pointer(area) {
        editor.running.keys = true;
    }
}

fn tabs(ui: &mut Ui, editor: &mut Editor, live: bool) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, t.raised);
    let (left, right) = rect.split_left_right_at_fraction(0.5);
    for (rect, name, game) in [(left, "Level", false), (right, "Running", true)] {
        let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
        let on = editor.running.shown == game;
        let info = egui::WidgetInfo::selected(egui::Role::Tab, true, on, name);
        response.widget_info(|| info.clone());
        let inside = rect.shrink(3.0);
        if on || response.hovered() || response.has_focus() {
            let fill = if on { t.active } else { t.hover };
            ui.painter().rect_filled(inside, CornerRadius::same(space::ROUND), fill);
        }
        let color = if on { t.text } else { t.text_dim };
        let font = theme::medium(size::BODY);
        let text = ui
            .painter()
            .text(rect.center(), Align2::CENTER_CENTER, name, font, color);
        if game {
            let color = if live { t.accent } else { t.text_faint };
            ui.painter()
                .circle_filled(text.left_center() - Vec2::new(10.0, 0.0), 3.5, color);
        }
        if response.clicked() {
            editor.running.shown = game;
        }
    }
}

fn tools(ui: &mut Ui, editor: &mut Editor, live: bool) {
    let paused = editor.running.now["paused"] == true;
    widgets::toolbar(ui, |ui| {
        ui.add_enabled_ui(live, |ui| {
            let picking = editor.running.picking;
            let hint = if picking {
                "Click something in the game's window"
            } else {
                "Pick something: click it in the game's window. Alt and a click there does the same."
            };
            if widgets::icon_button(ui, icons::CROSSHAIR, picking, hint).clicked() {
                editor.running.picking = !picking;
            }
            widgets::command_button(ui, editor, "play.pause", paused);
            widgets::command_button(ui, editor, "play.step", false);
            speed(ui, editor);
            language(ui, editor);
            let on = !editor.running.apart;
            let hint = if on {
                "Changes in the level go into the game at once"
            } else {
                "Changes in the level don't go into the game"
            };
            if widgets::icon_button(ui, icons::LINK, on, hint).clicked() {
                editor.running.apart = on;
            }
            players(ui, editor);
        });
    });
    widgets::toolbar(ui, |ui| {
        let width = ui.available_width();
        widgets::search(ui, &mut editor.running.search, "Search the game", width);
    });
}

fn speed(ui: &mut Ui, editor: &mut Editor) {
    let now = editor.running.now["speed"].as_f64().unwrap_or(1.0);
    let name = |speed: f64| format!("{speed}×");
    let button = widgets::small_button(ui, &name(now)).on_hover_text("How fast the game goes");
    egui::Popup::menu(&button).width(110.0).show(|ui| {
        for speed in SPEEDS {
            if ui.selectable_label(speed == now, name(speed)).clicked() {
                editor
                    .runner
                    .call(editor.running.player, "sim.speed", json!({ "speed": speed }));
                ui.close();
            }
        }
    });
}

/// The language of the game, which it may have started in another than the
/// levels are shown in.
fn language(ui: &mut Ui, editor: &mut Editor) {
    if editor.texts.book.tables.len() < 2 {
        return;
    }
    let button = widgets::icon_button(ui, icons::TRANSLATE, false, "Show the game in another language");
    egui::Popup::menu(&button).show(|ui| {
        crate::overlay::languages(ui, editor);
    });
}

/// Whose game is shown, of several.
fn players(ui: &mut Ui, editor: &mut Editor) {
    let players: Vec<usize> = editor.runner.games().map(|g| g.player).collect();
    if players.len() < 2 {
        return;
    }
    let now = editor.running.player;
    let button = widgets::small_button(ui, &format!("Player {}", now + 1)).on_hover_text("Whose game this is");
    egui::Popup::menu(&button).width(110.0).show(|ui| {
        for player in players {
            if ui
                .selectable_label(player == now, format!("Player {}", player + 1))
                .clicked()
            {
                editor.running.player = player;
                editor.running.now = Value::Null;
                editor.running.look_at(None);
                editor.running.watches.clear();
                ui.close();
            }
        }
    });
}

fn rows(ui: &mut Ui, editor: &mut Editor, live: bool) {
    let total = editor.running.now["total"].as_u64().unwrap_or(0) as usize;
    if total == 0 {
        if editor.running.search.trim().is_empty() {
            widgets::empty(ui, icons::GAME_CONTROLLER, "Nothing in the game yet", "", |_| {});
        } else {
            let text = "Nothing in the game has this name.";
            widgets::empty(ui, icons::MAGNIFYING_GLASS, "Nothing found", text, |_| {});
        }
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = ScrollArea::vertical().auto_shrink(false);
    area.show_rows(ui, ROW, total, |ui, range| {
        // Some more on both sides, for the time until the game answers.
        editor.running.first = range.start.saturating_sub(20);
        editor.running.count = range.len() + 40;
        let first = editor.running.now["first"].as_u64().unwrap_or(0) as usize;
        for i in range {
            let row = i.checked_sub(first).map(|i| editor.running.now["rows"][i].clone());
            line(ui, editor, &row.unwrap_or_default(), live);
        }
    });
}

fn line(ui: &mut Ui, editor: &mut Editor, row: &Value, live: bool) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
    if row.is_null() {
        return;
    }
    let middle = rect.center().y;
    if let Some(made) = row["made"].as_u64() {
        let font = theme::medium(size::SMALL);
        let left = pos2(rect.left() + 10.0, middle);
        let text = "Made by the game".to_string();
        ui.painter()
            .text(left, Align2::LEFT_CENTER, text, font.clone(), t.text_faint);
        let right = pos2(rect.right() - 10.0, middle);
        ui.painter()
            .text(right, Align2::RIGHT_CENTER, made.to_string(), font, t.text_faint);
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, t.line));
        return;
    }
    let group = row["group"].as_str();
    let key = if group.is_some() { &row["group"] } else { &row["entity"] };
    let response = ui.interact(rect, ui.scope_id().with(("live row", key.to_string())), Sense::click());
    let id = row["entity"].as_u64();
    let picked = id.is_some() && id == editor.running.entity;
    let open = row["open"] == true;
    let parent = group.is_some() || row["under"].as_u64().unwrap_or(0) > 0;
    let name = match group {
        Some(name) => format!("{name}  × {}", row["count"]),
        None => row["name"].as_str().unwrap_or("Entity").to_string(),
    };
    let info = egui::WidgetInfo::selected(egui::Role::Button, true, picked, &name);
    response.widget_info(|| info.clone());
    if picked {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, t.selected);
    } else if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, t.hover);
    }
    let left = rect.left() + 8.0 + row["depth"].as_u64().unwrap_or(0) as f32 * STEP;
    if parent {
        let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let font = theme::regular(size::SMALL - 1.0);
        ui.painter().text(
            pos2(left + 6.0, middle),
            Align2::CENTER_CENTER,
            caret,
            font,
            t.text_faint,
        );
    }
    let (icon, color) = if group.is_some() {
        (icons::STACK, t.kind_group)
    } else {
        let names = row["components"].as_array().into_iter().flatten();
        let components: Map<String, Value> = names
            .filter_map(|name| Some((name.as_str()?.to_string(), json!({}))))
            .collect();
        let (icon, look) = entities::icon(&Entity::new(Value::Object(components)));
        (icon, look.color(&t))
    };
    let faded = |color: Color32| if live { color } else { color.gamma_multiply(0.6) };
    let font = theme::regular(size::ICON);
    ui.painter().text(
        pos2(left + 21.0, middle),
        Align2::CENTER_CENTER,
        icon,
        font,
        faded(color),
    );
    let at = pos2(left + 34.0, middle);
    let room = rect.right() - 8.0 - at.x;
    let font = theme::regular(size::BODY);
    let text = egui::text::LayoutJob::simple_singleline(name, font, faded(t.text));
    let galley = ui.fonts_mut(|f| {
        let mut text = text;
        text.wrap = egui::text::TextWrapping::truncate_at_width(room.max(10.0));
        f.layout_job(text)
    });
    let top = at - Vec2::new(0.0, galley.size().y / 2.0);
    ui.painter().galley(top, galley, t.text);
    let on_caret = response
        .interact_pointer_pos()
        .is_some_and(|at| at.x < left + 13.0 && at.x > left - 2.0);
    if response.clicked() && parent && (group.is_some() || on_caret) || response.double_clicked() && parent {
        editor.running.toggle_open(key);
    } else if response.clicked() {
        editor.running.look_at(id);
        editor.request(Request::Panel("inspector"));
    }
}

// The Inspector ----------------------------------------------------------

/// The Inspector while the game is looked into; whether it is.
pub fn inspect(ui: &mut Ui, editor: &mut Editor) -> bool {
    if !editor.running.shown {
        return false;
    }
    let live = editor.running.is_live();
    let area = ui.max_rect();
    clicked_in(ui, editor, area);
    if editor.running.entity.is_some() {
        thing(ui, editor, live);
    } else {
        overview(ui, editor, live);
    }
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
    ui.set_clip_rect(area.expand(2.0));
    frame(&ui, live);
    true
}

/// "● Running game" at the right of a line.
fn badge(ui: &mut Ui, live: bool) {
    let t = theme(ui);
    let (text, color) = if live {
        ("Running game", t.accent)
    } else {
        ("The game has ended", t.text_dim)
    };
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.label(RichText::new(text).size(size::SMALL).color(color));
        ui.label(RichText::new("●").size(9.0).color(color));
    });
}

fn thing(ui: &mut Ui, editor: &mut Editor, live: bool) {
    let t = theme(ui);
    let entity = editor.running.looked().cloned().unwrap_or_default();
    let alive = entity["alive"] == true;
    let name = entity["name"].as_str().unwrap_or("Gone").to_string();
    let network = editor.running.network().map(str::to_string);
    Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            if widgets::icon_button(ui, icons::ARROW_LEFT, false, "The whole game").clicked() {
                editor.running.look_at(None);
            }
            ui.label(RichText::new(&name).font(theme::medium(14.0)));
            badge(ui, live);
        });
        if alive {
            ui.label(RichText::new(from_text(editor)).size(size::SMALL).color(t.text_dim));
        }
        let search = &mut editor.running.fields;
        let width = ui.available_width();
        widgets::search(ui, search, "Search fields", width);
    });
    line_under(ui);
    if !alive {
        // What it was stays to be read.
        let text = match (live, entity.is_null()) {
            (true, false) => "It isn't in the game any more. These are its last values.",
            (true, true) => "Waiting for the game…",
            _ => "",
        };
        if !text.is_empty() {
            ui.add_space(space::M);
            note(ui, icons::INFO, t.text_dim, text);
        }
    }
    let replicated = entity["replicated"] == true;
    let fixed = !live || !alive || network.as_deref() == Some("lockstep");
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        graphs(ui, editor);
        if network.as_deref() == Some("lockstep") {
            ui.add_space(space::M);
            let text = "Every player's computer works the game out by itself. A change here alone would drive them \
                        apart, so nothing can be changed.";
            note(ui, icons::LOCK, t.text_dim, text);
            ui.add_space(space::M);
        } else if network.as_deref() == Some("client") && replicated {
            ui.add_space(space::M);
            let text = "The server says what this is, and takes back what is changed here. Look into the server's \
                        game to change it.";
            note(ui, icons::GLOBE, t.warn, text);
            ui.add_space(space::M);
        }
        // The name is at the top, the rest is the engine's own bookkeeping.
        let shown =
            |name: &&String| !["EntityName", "Children", "PrefabInstance", "PrefabParts"].contains(&name.as_str());
        let mut names: Vec<String> = editor.running.values.keys().filter(shown).cloned().collect();
        names.sort_by_key(|name| rank(&editor.catalog, name));
        let words = search_words(&editor.running.fields);
        for name in names {
            section(ui, editor, &name, fixed, &words);
        }
        closed(ui, &entity["closed"]);
        ui.add_space(space::XL);
    });
}

/// Where what is looked at is from.
fn from_text(editor: &Editor) -> String {
    let from = editor.running.origin();
    match (&from.level, &from.prefab) {
        (_, Some((file, Some(_)))) => format!("A part of {}", crate::overrides::title(file)),
        (Some(level), Some((file, None))) => format!("{} in {level}", crate::overrides::title(file)),
        (Some(level), None) => format!("From {level}"),
        (None, Some((file, None))) => format!("Made by the game, from {file}"),
        (None, None) => "Made by the game".into(),
    }
}

fn section(ui: &mut Ui, editor: &mut Editor, name: &str, fixed: bool, search: &[String]) {
    let Some(value) = editor.running.values.get(name).cloned() else {
        return;
    };
    let known = editor.catalog.get(name);
    let from_game = known.is_some_and(|c| c.from_game);
    let schema = known.and_then(|c| c.schema.clone()).unwrap_or_else(|| guess(&value));
    let title = about::title(name);
    let low = title.to_lowercase();
    let by_name = search.iter().all(|word| low.contains(word));
    if !by_name && !fields::inside(&schema, &value, search, 0) {
        return;
    }
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let mut open = *kept.open.get(name).unwrap_or(&true);
    if head(ui, name, &title, from_game, open || !search.is_empty()) {
        open = !open;
        kept.open.insert(name.to_string(), open);
    }
    if !open && search.is_empty() {
        editor.workspace.fields = kept;
        return;
    }
    let base = editor.running.base(name);
    let mut now = value.clone();
    let mut asks = Vec::new();
    let mut changed = false;
    body(ui, |ui| {
        let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
        env.running = true;
        env.code = from_game;
        if !by_name {
            env.search = search.to_vec();
        }
        env.line_up(ui);
        let mut field = Field::new(name, &schema, base.as_ref(), &mut env);
        field.fixed = fixed;
        changed = ui
            .push_id(("live", name), |ui| fields::component(ui, &mut field, &mut now))
            .inner;
        asks = std::mem::take(&mut env.asks);
    });
    editor.workspace.fields = kept;
    if changed && !fixed {
        editor.change_running(name, &value, &now);
    }
    changes(ui, editor, Some(name));
    for ask in asks {
        match ask {
            Ask::Watch(component, path) => editor.running.watch(&component, &path),
            Ask::Go(id) => editor.running.look_at(Some(id)),
            Ask::Code(name) => editor.open_type(&name),
            Ask::Say(text) => editor.toast(crate::log::Level::Info, text),
            Ask::Show(name) => {
                editor.show_in_files = Some(name);
                editor.request(Request::Panel("files"));
            }
            Ask::Hear(_) | Ask::Copy | Ask::Draw | Ask::Give(..) | Ask::Key(..) | Ask::Translate(..) | Ask::Text(_) => {
            }
        }
    }
}

/// The head of a component; whether it was clicked.
fn head(ui: &mut Ui, name: &str, title: &str, from_game: bool, open: bool) -> bool {
    let t = theme(ui);
    let size = Vec2::new(ui.available_width(), 30.0);
    let (rect, head) = ui.allocate_exact_size(size, Sense::click());
    let info = egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, title);
    head.widget_info(|| info.clone());
    let fill = if head.hovered() || head.has_focus() {
        t.hover
    } else {
        t.raised
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.panel));
    let at = |x: f32| pos2(rect.left() + x, rect.center().y);
    let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    let (small, icon) = (theme::regular(size::SMALL), theme::regular(size::ICON));
    let color = if from_game { t.accent } else { t.text_dim };
    let middle = Align2::CENTER_CENTER;
    ui.painter().text(at(14.0), middle, caret, small, t.text_faint);
    ui.painter()
        .text(at(33.0), middle, about::icon(name, from_game), icon, color);
    let font = theme::medium(size::BODY);
    ui.painter().text(at(48.0), Align2::LEFT_CENTER, title, font, t.text);
    head.clicked()
}

/// The components that can't be read.
fn closed(ui: &mut Ui, names: &Value) {
    let names: Vec<&str> = names
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if names.is_empty() {
        return;
    }
    let t = theme(ui);
    ui.add_space(space::M);
    let which = names.join(", ");
    let text =
        format!("Can't be shown: {which}. Of your own components, those with Serialize and Deserialize derived can.");
    note(ui, icons::LOCK, t.text_dim, &text);
}

/// The changes made to the entity in `component`, or all of them without
/// one: what each was and is, to keep or to take back.
fn changes(ui: &mut Ui, editor: &mut Editor, component: Option<&str>) {
    let mine =
        |c: &&Change| component.is_none_or(|name| Some(c.entity) == editor.running.entity && c.component == name);
    let list: Vec<Change> = editor.running.changes.iter().filter(mine).cloned().collect();
    if list.is_empty() {
        return;
    }
    let t = theme(ui);
    let live = editor.running.is_live();
    let mut keep = None;
    let mut undo = None;
    let margin = Margin {
        left: 14,
        right: 10,
        top: 4,
        bottom: 6,
    };
    Frame::new()
        .fill(t.selected.gamma_multiply(0.5))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::S;
            for (i, change) in list.iter().enumerate() {
                let what = match component {
                    Some(_) => change.what(),
                    None => format!("{}  {}", change.who, change.what()),
                };
                ui.push_id(i, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(space::S);
                        ui.label(RichText::new(what).size(size::SMALL));
                        let was = format!("{} {}", short(&change.before), icons::ARROW_RIGHT);
                        ui.label(RichText::new(was).size(size::SMALL).color(t.text_dim));
                        ui.label(RichText::new(short(&change.after)).size(size::SMALL).color(t.accent));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(space::S);
                        let homes = change.from.homes();
                        for home in &homes {
                            let button = widgets::small_button(ui, &format!("Keep in {}", home.title()));
                            if button.on_hover_text(home_hint(home)).clicked() {
                                keep = Some((change.clone(), home.clone()));
                            }
                        }
                        if homes.is_empty() {
                            let text = "Made by the game: there is no file to keep it in";
                            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
                        }
                        if live && widgets::small_button(ui, "Undo").clicked() {
                            undo = Some(change.clone());
                        }
                    });
                });
            }
        });
    if let Some((change, home)) = keep {
        editor.keep(&[change], &home);
    }
    if let Some(change) = undo {
        editor.undo_running(&change);
    }
}

fn home_hint(home: &Home) -> String {
    match home {
        Home::Level(name) => format!("Writes it into {name}, as a step to undo"),
        Home::Prefab(file, _) => format!("Writes it into {file}: all its instances have it then"),
    }
}

/// A value in a few letters.
fn short(value: &Value) -> String {
    let number = |v: &Value| v.as_f64().map(fields::number::short);
    match value {
        Value::Number(_) => number(value).unwrap_or_default(),
        Value::Bool(on) => if *on { "on" } else { "off" }.into(),
        Value::String(text) => text.clone(),
        Value::Null => "nothing".into(),
        Value::Array(items) if items.len() <= 4 && items.iter().all(Value::is_number) => {
            items.iter().filter_map(number).collect::<Vec<_>>().join(", ")
        }
        Value::Array(items) => format!("{} in the list", items.len()),
        value if value.get("r").is_some() => fields::color::hex(fields::color::read(value)),
        value => {
            let text = value.to_string();
            let mut cut: String = text.chars().take(24).collect();
            if cut.len() < text.len() {
                cut.push('…');
            }
            cut
        }
    }
}

// The whole game ---------------------------------------------------------

fn overview(ui: &mut Ui, editor: &mut Editor, live: bool) {
    let t = theme(ui);
    Frame::new().inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = space::S;
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::GAME_CONTROLLER).size(18.0).color(t.text_dim));
            let name = editor.running.now["level"].as_str().unwrap_or("The game");
            ui.label(RichText::new(name).font(theme::medium(14.0)));
            badge(ui, live);
        });
        let text = "Click something in the list, or hold Alt and click it in the game's window. Its values can be \
                    changed here while the game runs, and kept.";
        ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(t.text_dim)).wrap());
    });
    line_under(ui);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        graphs(ui, editor);
        if !editor.running.changes.is_empty() {
            heading(ui, icons::PENCIL_SIMPLE, "Changed by hand");
            changes(ui, editor, None);
        }
        heading(ui, icons::EYE, "Show in the game");
        body(ui, |ui| {
            ui.add_enabled_ui(live, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(space::S);
                    ui.add_space(8.0);
                    for (view, name, help) in VIEWS {
                        let on = editor.running.views.contains(&view);
                        if ui.selectable_label(on, name).on_hover_text(help).clicked() {
                            editor.toggle_view(view);
                        }
                    }
                });
            });
        });
        if editor.running.frames.len() > 1 {
            heading(ui, icons::GAUGE, "Frames a second");
            body(ui, |ui| {
                let values: Vec<_> = editor.running.frames.iter().copied().collect();
                plot(ui, &[(values, t.accent)], Some(0.0));
            });
        }
        if !editor.running.systems.is_empty() {
            heading(ui, icons::CLOCK, "What takes the time");
            body(ui, |ui| systems(ui, &editor.running.systems));
        }
        ui.add_space(space::XL);
    });
}

fn systems(ui: &mut Ui, systems: &[(String, f64)]) {
    let t = theme(ui);
    let most = systems.first().map_or(1.0, |(_, ms)| ms.max(1e-6));
    for (name, ms) in systems.iter().take(8) {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
        let mut bar = rect.shrink2(Vec2::new(8.0, 2.0));
        bar.set_width((bar.width() * (ms / most) as f32).max(1.0));
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), t.accent.gamma_multiply(0.22));
        let at = |x: f32| pos2(x, rect.center().y);
        let font = theme::regular(size::SMALL);
        let mut parts = name.rsplit("::");
        let last = parts.next().unwrap_or(name);
        let short = parts
            .next()
            .map_or_else(|| last.to_string(), |module| format!("{module}::{last}"));
        ui.painter()
            .text(at(rect.left() + 14.0), Align2::LEFT_CENTER, short, font.clone(), t.text);
        let time = format!("{ms:.3} ms");
        ui.painter()
            .text(at(rect.right() - 10.0), Align2::RIGHT_CENTER, time, font, t.text_dim);
        response.on_hover_text(name);
    }
}

// Graphs -----------------------------------------------------------------

fn color_of(t: &Theme, i: usize) -> Color32 {
    let colors = [t.accent, t.axes[2], t.ok, t.guide, t.kind_light];
    colors[i % colors.len()]
}

/// The numbers that are watched, all in one graph.
fn graphs(ui: &mut Ui, editor: &mut Editor) {
    if editor.running.watches.is_empty() {
        return;
    }
    let t = theme(ui);
    heading(ui, icons::ACTIVITY, "Watched");
    let mut gone = None;
    body(ui, |ui| {
        let line = |(i, watch): (usize, &Watch)| (watch.values.iter().copied().collect(), color_of(&t, i));
        let lines: Vec<_> = editor.running.watches.iter().enumerate().map(line).collect();
        plot(ui, &lines, None);
        for (i, watch) in editor.running.watches.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(8.0);
                ui.label(RichText::new("●").size(9.0).color(color_of(&t, i)));
                ui.label(RichText::new(&watch.label).size(size::SMALL));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, icons::X, false, "Don't watch it any more").clicked() {
                        gone = Some(i);
                    }
                    if let Some((_, value)) = watch.values.back() {
                        ui.label(RichText::new(fields::number::short(*value)).size(size::SMALL));
                    }
                });
            });
        }
    });
    if let Some(i) = gone {
        editor.running.watches.remove(i);
    }
}

type Points = Vec<(std::time::Instant, f64)>;

/// The last ten seconds of some numbers, on one scale that is written at
/// its ends. `from` is a number the scale has in any case.
fn plot(ui: &mut Ui, lines: &[(Points, Color32)], from: Option<f64>) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 84.0), Sense::hover());
    let rect = rect.shrink2(Vec2::new(8.0, 2.0));
    ui.painter()
        .rect_filled(rect, CornerRadius::same(space::ROUND), t.field);
    let all = || lines.iter().flat_map(|(points, _)| points);
    let ends = all().map(|(_, v)| *v).chain(from);
    let (low, high) = ends.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let Some(last) = all().map(|(at, _)| *at).max() else {
        return;
    };
    // One that stands still is a line in the middle.
    let (low, high) = if high - low < 1e-9 {
        (low - 1.0, high + 1.0)
    } else {
        (low, high)
    };
    let inside = rect.shrink2(Vec2::new(0.0, 6.0));
    let place = |(at, value): &(std::time::Instant, f64)| -> Pos2 {
        let ago = last.duration_since(*at).as_secs_f32() / PAST.as_secs_f32();
        let up = ((value - low) / (high - low)) as f32;
        pos2(
            inside.right() - ago * inside.width(),
            inside.bottom() - up * inside.height(),
        )
    };
    for (points, color) in lines {
        let points: Vec<Pos2> = points.iter().map(place).collect();
        ui.painter().add(Shape::line(points, Stroke::new(1.5, *color)));
    }
    let font = theme::regular(size::SMALL - 1.0);
    for (value, at, align) in [
        (high, rect.left_top(), Align2::LEFT_TOP),
        (low, rect.left_bottom(), Align2::LEFT_BOTTOM),
    ] {
        let inward = if align == Align2::LEFT_TOP { 2.0 } else { -2.0 };
        let text = fields::number::short(value);
        ui.painter()
            .text(at + Vec2::new(5.0, inward), align, text, font.clone(), t.text_faint);
    }
}

// After the game ---------------------------------------------------------

/// Once the game has ended: what was changed in it and not kept.
pub fn left(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut left) = editor.running.left.take() else {
        return;
    };
    let t = theme::of(ctx);
    let mut keep = false;
    let mut close = false;
    // Escape or a click beside it is no answer: nothing is lost by accident.
    widgets::modal(ctx, "left changes", 520.0, |ui| {
        ui.label(RichText::new("Changed while playing").font(theme::medium(size::TITLE)));
        ui.add_space(space::S);
        let text = "Tick what the level or the prefab is to have from now on. The rest is let go.";
        ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        ui.add_space(space::M);
        for (i, (change, on)) in left.iter_mut().enumerate() {
            ui.push_id(i, |ui| tick(ui, &t, change, on));
        }
        ui.add_space(space::M);
        ui.horizontal(|ui| {
            let count = left.iter().filter(|(_, on)| *on).count();
            ui.add_enabled_ui(count > 0, |ui| {
                keep = widgets::main_button(ui, icons::CHECK, "Keep the ticked ones").clicked();
            });
            close = widgets::button(ui, icons::X, "Let them all go").clicked();
            let homes = left.iter().any(|(c, on)| !*on && !c.from.homes().is_empty());
            if homes && widgets::small_button(ui, "Tick all").clicked() {
                for (change, on) in &mut left {
                    *on = !change.from.homes().is_empty();
                }
            }
        });
    });
    if keep {
        let mut done: Vec<(Home, Vec<Change>)> = Vec::new();
        for (change, _) in left.into_iter().filter(|(_, on)| *on) {
            let Some(home) = change.from.homes().into_iter().next() else {
                continue;
            };
            match done.iter_mut().find(|(other, _)| *other == home) {
                Some((_, changes)) => changes.push(change),
                None => done.push((home, vec![change])),
            }
        }
        let mut failed = Vec::new();
        for (home, changes) in done {
            if !editor.keep(&changes, &home) {
                failed.extend(changes.into_iter().map(|change| (change, false)));
            }
        }
        editor.running.left = Some(failed).filter(|failed| !failed.is_empty());
    } else if !close {
        editor.running.left = Some(left);
    }
}

fn tick(ui: &mut Ui, t: &Theme, change: &Change, on: &mut bool) {
    let home = change.from.homes().into_iter().next();
    ui.horizontal(|ui| {
        ui.add_enabled_ui(home.is_some(), |ui| {
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, t.text_faint);
            ui.checkbox(on, format!("{}  {}", change.who, change.what()));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let small = |text: String, color| RichText::new(text).size(size::SMALL).color(color);
            let place = match &home {
                Some(home) => format!("in {}", home.title()),
                None => "made by the game".into(),
            };
            ui.label(small(place, t.text_dim));
            ui.label(small(short(&change.after), t.accent));
            let was = format!("{} {}", short(&change.before), icons::ARROW_RIGHT);
            ui.label(small(was, t.text_dim));
        });
    });
}
