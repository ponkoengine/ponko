//! What floats over the view of a level: the tools and what the view
//! shows, the axes, questions about the level, and where things are.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, Ui,
};
use ponko::locale::Strings;
use ponko::prelude::*;

use crate::commands;
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::options::{Options, Shading};
use crate::panels::{self, hierarchy};
use crate::theme::{self, size, space, theme};
use crate::view::{Camera, Kind};
use crate::{
    blocks, effects, entities, icons, keys, land, level_view, overrides, painter, settings, stage, texts, tools,
    widgets,
};

/// What floats over the view: a press on it, on a button or between two,
/// doesn't go through to the level. The buttons alone take only clicks, and
/// what drags in the view would hear of the press.
fn floating() -> egui::UiBuilder {
    egui::UiBuilder::new().sense(Sense::click_and_drag())
}

/// A group of buttons that floats over the view.
pub fn island(ui: &mut Ui, at: Rect, right: bool, add: impl FnOnce(&mut Ui)) -> Rect {
    let t = theme(ui);
    let layout = if right {
        egui::Layout::right_to_left(egui::Align::Min)
    } else {
        egui::Layout::left_to_right(egui::Align::Min)
    };
    let mut child = ui.new_child(floating().max_rect(at).layout(layout));
    let frame = Frame::new()
        .fill(t.panel.gamma_multiply(0.94))
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(space::ROUND_LARGE - 1))
        .inner_margin(Margin::same(3));
    shield(ui, child.scope_id().with(("island", right, at.top() as i32)), |_| {
        frame.show(&mut child, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                add(ui);
            });
        })
    })
    .response
    .rect
}

/// Shows something over the level, and keeps clicks and drags on it from going
/// through: also one on a button, which would leave a drag to what is below.
fn shield<R>(ui: &mut Ui, id: egui::Id, add: impl FnOnce(&mut Ui) -> egui::InnerResponse<R>) -> egui::InnerResponse<R> {
    // It has to be there before the buttons, so where it was a frame ago.
    if let Some(was) = ui.data(|data| data.get_temp::<Rect>(id)) {
        ui.interact(was, id, Sense::click_and_drag());
    }
    let shown = add(ui);
    ui.data_mut(|data| data.insert_temp(id, shown.response.rect));
    shown
}

/// What an island adds around its buttons, and a line between them.
const FRAME: f32 = 8.0;
const LINE: f32 = 1.0 + 2.0 * (space::S + space::XS);

/// Draws a group of buttons and notes how wide it is.
fn measured(ui: &mut Ui, wide: &mut f32, add: impl FnOnce(&mut Ui)) {
    *wide = ui.scope(add).response.rect.width();
}

pub fn ui(ui: &mut Ui, editor: &mut Editor, name: &str, response: &Response, rect: Rect) {
    let inner = rect.shrink(10.0);
    // What doesn't fit beside the tools goes under them, by how wide it was
    // when it was drawn last.
    let id = ui.scope_id().with("islands");
    let before: [f32; 3] = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let mut wide = before;
    let has_bar = level_view::with_tool(editor.tool, |tool| tool.has_bar()).unwrap_or(false);
    let [tools, bar, view] = before;
    let both = tools + view + 2.0 * FRAME + space::M;
    let beside = both <= inner.width();
    let whole = !has_bar || both + LINE + bar <= inner.width();
    let row = |top: f32| Rect::from_min_size(egui::pos2(inner.left(), top), egui::vec2(inner.width(), 34.0));
    let mut now = editor.tool;
    let mut kind = editor.level_named(name).map_or(Kind::Flat, |level| level.camera.kind);
    let mut left = island(ui, row(inner.top()), false, |ui| {
        measured(ui, &mut wide[0], |ui| {
            for def in tools::all().into_iter().filter(|def| def.fits(kind)) {
                let hint = format!("{}   {}", def.name, keys::text(ui.ctx(), &format!("tool.{}", def.id)));
                if widgets::icon_button(ui, def.icon, now == def.id, hint.trim_end()).clicked() {
                    now = def.id;
                }
            }
        });
        if has_bar && whole {
            line(ui);
            measured(ui, &mut wide[1], |ui| {
                level_view::with_tool(editor.tool, |tool| tool.bar(ui, editor));
            });
        }
    });
    if !whole {
        left = island(ui, row(left.bottom() + space::S), false, |ui| {
            let bar = |ui: &mut Ui| {
                level_view::with_tool(editor.tool, |tool| tool.bar(ui, editor));
            };
            if before[1] + FRAME > inner.width() {
                ui.set_max_width(inner.width() - FRAME);
                ui.horizontal_wrapped(bar);
            } else {
                measured(ui, &mut wide[1], bar);
            }
        });
    }
    editor.tool = now;
    let top = if beside { inner.top() } else { left.bottom() + space::S };
    let right = island(ui, row(top), true, |ui| {
        measured(ui, &mut wide[2], |ui| {
            widgets::command_button(ui, editor, "view.frame_all", false);
            show_menu(ui, editor, kind);
            if kind == Kind::Solid {
                look_menu(ui, editor);
                let inside = editor.workspace.options.inside;
                widgets::command_button(ui, editor, "view.inside", inside)
                    .on_hover_text("Without the ceilings and walls that are before them");
            }
            language_menu(ui, editor);
            line(ui);
            for (of, name) in [(Kind::Solid, "3D"), (Kind::Flat, "2D")] {
                if word_button(ui, name, kind == of).clicked() {
                    kind = of;
                }
            }
        });
    });
    if wide != before {
        ui.data_mut(|d| d.insert_temp(id, wide));
        ui.ctx().request_discard("the buttons over the view got another width");
    }
    let Some(mut level) = editor.take_level(name) else {
        return;
    };
    if level.camera.kind != kind {
        level.camera.kind = kind;
        level.framing = Some(crate::level::Framing::Reveal);
    }
    if kind == Kind::Solid {
        // Lower if the row under the buttons comes this far.
        let under = left.right() > right.right() - 38.0 * 2.0 - space::M;
        let top = if under {
            left.bottom().max(right.bottom())
        } else {
            right.bottom()
        };
        let at = egui::pos2(right.right() - 38.0, top + 50.0);
        compass(ui, at, &mut level.camera);
    }
    let mut under = left.bottom().max(right.bottom());
    if level.within.is_some() {
        let top = if beside { left.bottom() } else { under };
        under = under.max(way(ui, editor, &level, row(top + space::S)).bottom());
    }
    ui.data_mut(|data| data.insert_temp(under_bars(), under));
    let free = Rect::from_min_max(egui::pos2(inner.left(), under), inner.max);
    questions(ui, editor, &mut level, free);
    status(ui, editor, &level, response, rect);
    effects::bar::ui(ui, editor, &mut level, response.id, rect);
    if editor.shows_keys {
        keys_card(ui, editor, kind, free);
    }
    editor.put_level(level);
}

/// Where the height is kept at which the buttons over the view end.
pub fn under_bars() -> egui::Id {
    egui::Id::unique("under the bars of the view")
}

/// The way into the prefab that is edited: each step goes back there.
fn way(ui: &mut Ui, editor: &mut Editor, level: &Level, at: Rect) -> Rect {
    let t = theme(ui);
    let mut names = Vec::new();
    let mut outer = level.within.as_ref().map(|within| within.outer.clone());
    while let Some(name) = outer.filter(|_| names.len() < 16) {
        outer = editor
            .level_named(&name)
            .and_then(|l| Some(l.within.as_ref()?.outer.clone()));
        names.push(name);
    }
    names.reverse();
    island(ui, at, false, |ui| {
        let step = |text: String, color| RichText::new(text).font(theme::medium(size::BODY)).color(color);
        for name in &names {
            let button = egui::Button::new(step(overrides::title(name), t.text_dim)).fill(Color32::TRANSPARENT);
            let button = button.stroke(Stroke::NONE).min_size(egui::vec2(0.0, space::ROW + 2.0));
            if ui.add(button).on_hover_text(format!("Back to {name}")).clicked() {
                editor.request(Request::Back(name.clone()));
            }
            ui.label(widgets::icon(icons::CARET_RIGHT).size(size::SMALL).color(t.text_faint));
        }
        ui.add_space(space::S);
        ui.label(widgets::icon(icons::PACKAGE).color(t.kind_group));
        ui.add_space(space::XS);
        ui.label(step(overrides::title(&level.name), t.text));
        line(ui);
        let hint = format!("Back from the prefab   {}", keys::text(ui.ctx(), "prefab.back"));
        let back = word_button(ui, &format!("{}  Back", icons::ARROW_LEFT), false);
        if back.on_hover_text(hint.trim_end()).clicked() {
            editor.request(Request::Command("prefab.back"));
        }
    })
}

/// The keys of the tool in use, in a card under the tools.
fn keys_card(ui: &mut Ui, editor: &mut Editor, kind: Kind, free: Rect) {
    let t = theme(ui);
    let Some(tool) = tools::all().into_iter().find(|def| def.id == editor.tool) else {
        return;
    };
    let rows = keys::of_tool(ui.ctx(), tool.id, kind == Kind::Solid);
    let size = egui::vec2(free.width().min(280.0), free.height() - space::S);
    let place = Rect::from_min_size(free.min + egui::vec2(0.0, space::S), size);
    let mut child = ui.new_child(floating().max_rect(place));
    let frame = Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(space::ROUND_LARGE - 1))
        .inner_margin(Margin::symmetric(12, 8));
    let id = child.scope_id().with("keys");
    let card = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            ui.label(widgets::icon(tool.icon).color(t.accent));
            ui.label(RichText::new(tool.name).font(theme::medium(size::BODY)).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                let hint = format!("Close   {}", keys::text(ui.ctx(), "help.keys"));
                if widgets::icon_button(ui, icons::X, false, hint.trim_end()).clicked() {
                    editor.shows_keys = false;
                }
                let hint = format!("All keys   {}", keys::text(ui.ctx(), "settings.open"));
                if widgets::icon_button(ui, icons::KEYBOARD, false, hint.trim_end()).clicked() {
                    editor.request(Request::Command("settings.open"));
                }
            });
        });
        let small = |text: &str, color| egui::Label::new(RichText::new(text).size(size::SMALL).color(color));
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.spacing_mut().interact_size.y = 15.0;
            for (keys, does) in &rows {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(92.0, 15.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(92.0);
                            ui.add(small(keys, t.text));
                        },
                    );
                    ui.add(small(does, t.text_dim).truncate());
                });
            }
        });
    };
    shield(ui, id, |_| frame.show(&mut child, card));
}

/// A line between two groups of buttons.
pub fn line(ui: &mut Ui) {
    let t = theme(ui);
    ui.add_space(space::S);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, space::ROW + 2.0), Sense::hover());
    ui.painter()
        .vline(rect.center().x, rect.y_range().shrink(5.0), Stroke::new(1.0, t.line));
    ui.add_space(space::S);
}

/// A button with a short word on it.
pub fn word_button(ui: &mut Ui, text: &str, on: bool) -> Response {
    let t = theme(ui);
    let text = RichText::new(text).font(theme::medium(size::BODY));
    let button = egui::Button::new(text.color(if on { t.accent } else { t.text_dim }))
        .fill(if on { t.selected } else { Color32::TRANSPARENT })
        .stroke(Stroke::NONE)
        .min_size(egui::vec2(32.0, space::ROW + 2.0));
    ui.add(button)
}

/// How wide the menus over the view are.
const MENU: f32 = 220.0;

/// A button that opens a menu.
pub fn menu_button(ui: &mut Ui, text: &str, add: impl FnOnce(&mut Ui)) {
    let button = word_button(ui, &format!("{text} {}", icons::CARET_DOWN), false);
    egui::Popup::menu(&button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_max_width(MENU);
        add(ui);
    });
}

/// A command in a menu that is on or off; the menu stays open.
fn switch(ui: &mut Ui, editor: &mut Editor, id: &str, on: bool) {
    let Some(command) = commands::find(id) else { return };
    let icon = if on { icons::CHECK } else { "" };
    if widgets::menu_item(ui, icon, command.name, command.shortcut().as_ref(), true).clicked() {
        editor.request(Request::Command(command.id));
    }
}

fn look_menu(ui: &mut Ui, editor: &mut Editor) {
    let Options { shading, sun, .. } = editor.workspace.options;
    menu_button(ui, "Look", |ui| {
        switch(ui, editor, "view.lit", shading == Shading::Lit);
        switch(ui, editor, "view.unlit", shading == Shading::Unlit);
        switch(ui, editor, "view.wireframe", shading == Shading::Wireframe);
        ui.separator();
        switch(ui, editor, "view.sun", sun);
    });
}

/// Which language the levels are shown in, and the running game.
fn language_menu(ui: &mut Ui, editor: &mut Editor) {
    if editor.texts.book.tables.is_empty() {
        return;
    }
    // Which one it is only says something once it isn't the usual one.
    let first = editor.texts.book.tables[0].code == editor.texts.language();
    let short = if first {
        "Language".to_string()
    } else {
        language(editor)
    };
    menu_button(ui, &short, |ui| languages(ui, editor));
}

/// What the language that is shown is called.
pub fn language(editor: &Editor) -> String {
    match editor.texts.language() {
        Strings::PSEUDO => "Longer".into(),
        Strings::PSEUDO_RTL => "Right to left".into(),
        code => texts::names::english(code).unwrap_or(code).to_string(),
    }
}

/// The languages to choose from, in a menu.
pub fn languages(ui: &mut Ui, editor: &mut Editor) {
    let now = editor.texts.language().to_string();
    let mut chosen = None;
    let mut item = |ui: &mut Ui, code: &str, name: &str| {
        let icon = if code == now { icons::CHECK } else { "" };
        if widgets::menu_item(ui, icon, name, None, true).clicked() {
            chosen = Some(code.to_string());
        }
    };
    for table in &editor.texts.book.tables {
        let name = panels::texts::plain(&table.title, &table.code);
        item(ui, &table.code, &name);
    }
    ui.separator();
    item(ui, Strings::PSEUDO, "Longer Texts (Test)");
    item(ui, Strings::PSEUDO_RTL, "Right to Left (Test)");
    ui.separator();
    widgets::command_item(ui, editor, "texts.open");
    if let Some(code) = chosen {
        texts::Texts::show(editor, &code);
    }
}

fn show_menu(ui: &mut Ui, editor: &mut Editor, kind: Kind) {
    let options = editor.workspace.options;
    menu_button(ui, "Show", |ui| {
        switch(ui, editor, "view.grid", options.grid);
        switch(ui, editor, "view.names", options.names);
        switch(ui, editor, "view.sounds", options.sounds);
        if kind == Kind::Flat {
            switch(ui, editor, "view.backdrops", options.backdrops);
        }
        if kind == Kind::Solid {
            switch(ui, editor, "view.lights", options.lights);
            switch(ui, editor, "view.navigation", options.navigation);
        }
        switch(ui, editor, "view.colliders", options.colliders);
        switch(ui, editor, "view.start_camera", options.camera);
        ui.separator();
        widgets::command_item(ui, editor, "view.show_all");
        widgets::command_item(ui, editor, "view.unlock_all");
    });
}

/// How the move, turn and scale tools work, beside the tools.
pub fn transform_bar(ui: &mut Ui, editor: &mut Editor) {
    let options = editor.workspace.options;
    let kind = editor.level().map_or(Kind::Flat, |level| level.camera.kind);
    let axes = if options.own_axes { "Own" } else { "World" };
    choice(
        ui,
        editor,
        axes,
        "view.local",
        options.own_axes,
        ["Along the World", "Along Own Axes"],
    );
    let points = if options.own_points { "Each" } else { "Middle" };
    let ways = ["About the Middle of All", "Each about Its Own Point"];
    choice(ui, editor, points, "view.own_points", options.own_points, ways);
    line(ui);
    widgets::command_button(ui, editor, "view.snap", options.snap);
    let step = match (editor.tool, kind) {
        ("rotate", _) => format!("{}°", options.angle),
        ("scale", Kind::Solid) => format!("{}x", options.scale),
        // In 2D the edges of the frame go in steps.
        (_, Kind::Flat) => format!("{} px", options.step_2d),
        (_, Kind::Solid) => format!("{} m", options.step_3d),
    };
    menu_button(ui, &step, |ui| steps_menu(ui, editor, kind));
    if kind == Kind::Solid {
        widgets::command_button(ui, editor, "view.surface", options.surface);
    } else {
        menu_button(ui, "Arrange", |ui| {
            for id in ["arrange.left", "arrange.center", "arrange.right"] {
                widgets::command_item(ui, editor, id);
            }
            ui.separator();
            for id in ["arrange.top", "arrange.middle", "arrange.bottom"] {
                widgets::command_item(ui, editor, id);
            }
            ui.separator();
            for id in ["arrange.gaps_x", "arrange.gaps_y"] {
                widgets::command_item(ui, editor, id);
            }
            ui.separator();
            for id in ["order.forward", "order.back", "order.front", "order.last"] {
                widgets::command_item(ui, editor, id);
            }
            if widgets::menu_item(ui, icons::STACK, "Layers…", None, true).clicked() {
                editor.request(Request::Panel("layers"));
            }
        });
    }
}

/// A menu with the two sides of a switch, each by its name.
fn choice(ui: &mut Ui, editor: &mut Editor, text: &str, id: &str, on: bool, names: [&str; 2]) {
    let Some(command) = commands::find(id) else { return };
    menu_button(ui, text, |ui| {
        for (name, is) in names.into_iter().zip([false, true]) {
            let icon = if is == on { icons::CHECK } else { "" };
            // The shortcut goes to the other one.
            let keys = command.shortcut().filter(|_| is != on);
            if widgets::menu_item(ui, icon, name, keys.as_ref(), true).clicked() && is != on {
                editor.request(Request::Command(command.id));
            }
        }
    });
}

/// How long a step is, and what it counts from.
fn steps_menu(ui: &mut Ui, editor: &mut Editor, kind: Kind) {
    // As wide as the rows of steps are.
    ui.set_max_width(310.0);
    let tile = editor.level().and_then(|level| level.stage_now()?.tile_size());
    let options = &mut editor.workspace.options;
    if let Some(tile) = tile.filter(|_| kind == Kind::Flat) {
        let on = (options.step_2d - tile.x).abs() < 1e-4;
        if word_button(ui, &format!("As Large as a Tile, {}", tile.x), on).clicked() {
            options.step_2d = tile.x;
        }
    }
    match kind {
        Kind::Flat => row(ui, "Move", &mut options.step_2d, &[1.0, 4.0, 8.0, 16.0, 32.0, 64.0], ""),
        Kind::Solid => row(ui, "Move", &mut options.step_3d, &[0.1, 0.25, 0.5, 1.0, 2.0, 5.0], ""),
    }
    row(ui, "Turn", &mut options.angle, &[1.0, 5.0, 15.0, 30.0, 45.0, 90.0], "°");
    row(ui, "Scale", &mut options.scale, &[0.01, 0.05, 0.1, 0.25, 0.5, 1.0], "");
    ui.separator();
    let options = editor.workspace.options;
    switch(ui, editor, "view.from_here", options.from_here);
    if kind == Kind::Solid {
        switch(ui, editor, "view.surface", options.surface);
        switch(ui, editor, "view.lean", options.lean);
    } else {
        switch(ui, editor, "view.guides", options.guides);
    }
}

/// Steps to choose from, and a field for any other.
fn row(ui: &mut Ui, name: &str, value: &mut f32, steps: &[f32], unit: &str) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let label = RichText::new(name).size(size::SMALL).color(t.text_faint);
        ui.add_sized([42.0, space::ROW], egui::Label::new(label));
        for step in steps {
            let on = (*step - *value).abs() < 1e-6;
            if word_button(ui, &format!("{step}{unit}"), on).clicked() {
                *value = *step;
            }
        }
        let field = egui::DragValue::new(value)
            .speed(0.01)
            .range(0.001..=10_000.0)
            // As it is written in the row beside it: 15, not 15.00.
            .custom_formatter(|n, _| ((n * 1000.0).round() / 1000.0).to_string());
        ui.add_sized([52.0, space::ROW], field.suffix(unit));
    });
}

/// The menu of the right mouse button: what can be done with the
/// selection, or with Alt everything under the pointer.
pub fn context_menu(ui: &mut Ui, editor: &mut Editor, name: &str) {
    let level = editor.level_named(name);
    let listed = level.map_or_else(Vec::new, |level| {
        let line = |&id: &u64| {
            let icon = level.doc.entity(id).map_or("", |e| entities::icon(e).0);
            let icon = if level.locked.contains(&id) { icons::LOCK } else { icon };
            (id, icon, level.doc.label(id))
        };
        level.listed.iter().map(line).collect()
    });
    if listed.is_empty() {
        let place = editor.level_named(name).and_then(|level| level.clicked);
        hierarchy::menu(ui, editor, place);
        return;
    }
    let t = theme(ui);
    ui.set_max_width(260.0);
    ui.label(RichText::new("Under the pointer").size(size::SMALL).color(t.text_faint));
    for (id, icon, label) in listed.iter().take(24) {
        if widgets::menu_item(ui, icon, label, None, true).clicked() {
            if let Some(level) = editor.level_mut() {
                level.selection.set([*id]);
            }
            ui.close();
        }
    }
    if listed.len() > 24 {
        let more = format!("and {} more", listed.len() - 24);
        ui.label(RichText::new(more).size(size::SMALL).color(t.text_faint));
    }
}

/// News about the level that wants an answer, or what to do first.
fn questions(ui: &mut Ui, editor: &mut Editor, level: &mut Level, free: Rect) {
    let t = theme(ui);
    if level.outside.is_some() {
        let text = format!("Another program changed {}.", level.title());
        let answers = ["Take the file's", "Keep mine"];
        match notice(ui, free, icons::WARNING, t.warn, &text, &answers) {
            Some(0) => {
                if let Err(error) = level.take_outside() {
                    editor.toast(Weight::Error, format!("The file can't be read as a level: {error}"));
                }
            }
            Some(_) => level.keep_mine(),
            None => {}
        }
    } else if let Some(offer) = level.offers.first() {
        let text = format!("Unsaved work from {} was kept.", settings::ago(offer.when));
        let icon = icons::CLOCK_COUNTER_CLOCKWISE;
        if let Some(answer) = notice(ui, free, icon, t.accent, &text, &["Restore", "Discard"])
            && let Err(error) = level.recover(answer == 0)
        {
            editor.toast(Weight::Error, format!("Can't restore it: {error}"));
        }
    } else if level.doc.is_empty() && ![blocks::BLOCKS, land::TERRAIN].contains(&editor.tool) {
        let at = free.center();
        let title = theme::medium(size::TITLE);
        ui.painter()
            .text(at, Align2::CENTER_CENTER, "An empty level", title, t.text_dim);
        let keys = keys::text(ui.ctx(), "entity.add");
        let text = if keys.is_empty() {
            "Right click".into()
        } else {
            format!("Press {keys}")
        };
        ui.painter().text(
            at + egui::vec2(0.0, 24.0),
            Align2::CENTER_CENTER,
            format!("{text} to add an entity, or drag a file here"),
            theme::regular(size::BODY),
            t.text_faint,
        );
    }
}

/// What is selected and where the pointer is; how fine the grid is and how
/// large things are.
fn status(ui: &Ui, editor: &Editor, level: &Level, response: &Response, rect: Rect) {
    let t = theme(ui);
    let (camera, size) = (&level.camera, vec2(rect.width(), rect.height()));
    let place = |id| {
        let spot = level.stage_now()?.spot(id)?;
        Some(match camera.kind {
            Kind::Flat => {
                let at = spot.flat?.position;
                format!("{:.1}, {:.1}", at.x, at.y)
            }
            Kind::Solid => {
                let at = spot.solid?.position;
                format!("{:.2}, {:.2}, {:.2} m", at.x, at.y, at.z)
            }
        })
    };
    let mut left = Vec::new();
    match level.selection.len() {
        0 => {}
        1 => left.extend(level.selection.primary().and_then(place)),
        n => {
            left.push(format!("{n} selected"));
            left.extend(level.selection.primary().and_then(place));
        }
    }
    if level.is_following() {
        left.push("following".into());
    }
    if let (Kind::Flat, Some(at)) = (camera.kind, response.hover_pos()) {
        let at = camera.to_world(vec2(at.x - rect.left(), at.y - rect.top()), size);
        match painter::with(|p| p.over).filter(|_| editor.tool == painter::TILES) {
            Some(cell) => left.push(format!("cell {}, {}", cell.x, cell.y)),
            None => left.push(format!("pointer {:.0}, {:.0}", at.x, at.y)),
        }
    }
    if let Some(cell) = blocks::with(|b| b.over).filter(|_| editor.tool == blocks::BLOCKS) {
        left.push(format!("cell {}, {}, {}", cell.x, cell.y, cell.z));
    }
    if let Some(height) = land::with(|land| land.over).filter(|_| editor.tool == land::TERRAIN) {
        left.push(format!("height {height:.1} m"));
    }
    let step = stage::grid_step(camera, &editor.workspace.options);
    let right = match camera.kind {
        Kind::Flat => format!("grid {step} · {:.0} %", camera.zoom * 100.0),
        Kind::Solid => format!("grid {step} m · {:.1}x", camera.speed),
    };
    // Without a look the game's code may light it in another way.
    let own = level.stage_now().is_none_or(|stage| stage.mood().is_own());
    let right = if own || camera.kind == Kind::Flat || level.doc.is_prefab() {
        right
    } else {
        format!("preview light · {right}")
    };
    let inner = rect.shrink(8.0);
    for (at, align, text) in [
        (inner.left_bottom(), Align2::LEFT_BOTTOM, left.join(" · ")),
        (inner.right_bottom(), Align2::RIGHT_BOTTOM, right),
    ] {
        if text.is_empty() {
            continue;
        }
        let painter = ui.painter();
        let galley = painter.layout_no_wrap(text, theme::mono(size::SMALL), t.text_dim);
        let card = align.anchor_size(at, galley.size() + egui::vec2(12.0, 6.0));
        painter.rect_filled(card, CornerRadius::same(5), t.panel.gamma_multiply(0.7));
        painter.galley(card.min + egui::vec2(6.0, 3.0), galley, t.text_dim);
    }
}

/// A question or a note about the level in a bar over the view: which of
/// its buttons was clicked.
fn notice(ui: &mut Ui, over: Rect, icon: &str, color: Color32, text: &str, answers: &[&str]) -> Option<usize> {
    let id = ui.scope_id().with(("notice", text));
    let width = ui.data(|d| d.get_temp(id)).unwrap_or(430.0);
    let at = egui::pos2(over.center().x, over.top() + 28.0);
    let bar = Rect::from_center_size(at, egui::vec2(width, 36.0));
    let mut answer = None;
    let shown = island(ui, bar, false, |ui| {
        ui.add_space(space::S);
        ui.label(RichText::new(icon).color(color));
        ui.label(text);
        ui.add_space(space::S);
        for (i, name) in answers.iter().enumerate() {
            let button = if i == 0 && answers.len() > 1 {
                widgets::main_button(ui, "", name)
            } else {
                ui.button(*name)
            };
            if button.clicked() {
                answer = Some(i);
            }
        }
    });
    if (shown.width() - width).abs() > 0.5 {
        // Known now: in the middle from the next frame on.
        ui.data_mut(|d| d.insert_temp(id, shown.width()));
        ui.ctx().request_repaint();
    }
    answer
}

/// The three axes as the camera sees them. A click on one looks along it, a
/// click in the middle switches between perspective and none.
fn compass(ui: &mut Ui, center: Pos2, camera: &mut Camera) {
    let t = theme(ui);
    let turn = camera.rotation().inverse();
    let mut ends: Vec<(Vec3, usize, bool)> = Vec::new();
    for i in 0..3 {
        let mut axis = Vec3::ZERO;
        axis[i] = 1.0;
        ends.push((turn * axis, i, true));
        ends.push((turn * -axis, i, false));
    }
    ends.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
    let painter = ui.painter().clone();
    // A press between the axes doesn't go through to the level.
    let whole = Rect::from_center_size(center, egui::Vec2::splat(74.0));
    ui.interact(whole, ui.scope_id().with("compass"), Sense::click_and_drag());
    painter.circle_filled(center, 37.0, t.panel.gamma_multiply(0.45));
    let round = Rect::from_center_size(center, egui::Vec2::splat(18.0));
    let middle = ui.interact(round, ui.scope_id().with("compass middle"), Sense::click());
    let hint = if camera.parallel {
        "Without perspective. Click for perspective"
    } else {
        "With perspective. Click for none"
    };
    let middle = middle.on_hover_text(hint);
    if middle.clicked() {
        camera.parallel = !camera.parallel;
    }
    for (at, i, positive) in ends {
        let end = center + egui::vec2(at.x, -at.y) * 27.0;
        // What points away is fainter.
        let color = t.axes[i].gamma_multiply(0.55 + 0.45 * (at.z * 0.5 + 0.5));
        let spot = ui.interact(
            Rect::from_center_size(end, egui::Vec2::splat(17.0)),
            ui.scope_id().with(("compass", i, positive)),
            Sense::click(),
        );
        if positive {
            painter.line_segment([center, end], Stroke::new(2.0, color));
            painter.circle_filled(end, 8.5, if spot.hovered() { t.text } else { color });
            let name = ["X", "Y", "Z"][i];
            painter.text(end, Align2::CENTER_CENTER, name, theme::semibold(10.5), t.base);
        } else {
            let fill = if spot.hovered() { t.text } else { t.panel };
            painter.circle(end, 6.0, fill, Stroke::new(1.5, color));
        }
        if spot.clicked() {
            let pivot = camera.pivot();
            let side = if positive { 0.0 } else { std::f32::consts::PI };
            (camera.yaw, camera.pitch) = match i {
                0 => (std::f32::consts::FRAC_PI_2 + side, 0.0),
                1 if positive => (camera.yaw, -std::f32::consts::FRAC_PI_2 + 0.0001),
                1 => (camera.yaw, std::f32::consts::FRAC_PI_2 - 0.0001),
                _ => (side, 0.0),
            };
            camera.look_at(pivot);
        }
    }
    let fill = if middle.hovered() { t.text } else { t.text_dim };
    if camera.parallel {
        painter.rect_filled(
            Rect::from_center_size(center, egui::Vec2::splat(7.0)),
            CornerRadius::same(1),
            fill,
        );
    } else {
        painter.circle_filled(center, 4.0, fill);
    }
}
