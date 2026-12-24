//! The Game tab: the running game among the levels, with a bar for where it
//! plays and at which size. What is behind it is in `game_view.rs` and
//! `router.rs`.

use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use super::{Panel, PanelDef, Place};
use crate::commands;
use crate::editor::{Editor, Request};
use crate::game_view::{self, Look, SILENT, Size};
use crate::router::Seat;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: "game",
        title: "Game",
        icon: icons::GAME_CONTROLLER,
        place: Place::Middle,
        order: 0,
        open_by_default: false,
        make: || Box::new(Game),
    }
}

struct Game;

impl Panel for Game {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        bar(ui, editor);
        let room = ui.available_rect_before_wrap();
        ui.painter().rect_filled(room, CornerRadius::ZERO, theme(ui).base);
        if editor.game.games.is_empty() {
            nothing(ui, editor);
            return;
        }
        games(ui, editor, room.shrink(space::S));
    }
}

/// The game over the whole window.
pub fn full(ui: &mut Ui, editor: &mut Editor) {
    let room = ui.max_rect();
    ui.painter().rect_filled(room, CornerRadius::ZERO, Color32::BLACK);
    games(ui, editor, room);
    // Said once, where nobody plays yet.
    const SAID: Duration = Duration::from_secs(4);
    let since = editor.game.full.map_or(SAID, |since| since.elapsed());
    if since < SAID {
        let keys = commands::find("play.full").and_then(commands::Command::shortcut);
        let keys = keys.map_or_else(String::new, |keys| commands::keys_text(ui.ctx(), &keys));
        let at = room.center_top() + Vec2::new(0.0, 28.0);
        pill(
            ui,
            at,
            Align2::CENTER_CENTER,
            &format!("{keys}  goes back to the editor"),
        );
        ui.ctx().request_repaint_after(SAID - since);
    }
}

fn nothing(ui: &mut Ui, editor: &mut Editor) {
    let attached = editor.runner.attached().is_some();
    let away = editor.runner.game().is_some() && !attached;
    let (title, text) = if attached {
        (
            "The game was started elsewhere",
            "Its picture is there. The Running page shows what is in it.",
        )
    } else if away {
        ("The game has a window of its own", "It can play in here as well.")
    } else {
        ("No game runs", "It plays in here, beside the level.")
    };
    widgets::empty(ui, icons::GAME_CONTROLLER, title, text, |ui| {
        if away {
            if widgets::main_button(ui, icons::GAME_CONTROLLER, "Play in here").clicked() {
                editor.play_where(false);
            }
        } else if widgets::main_button(ui, icons::PLAY, "Play").clicked() {
            editor.request(Request::Command("play.start"));
        }
    });
}

// The bar ----------------------------------------------------------------

fn bar(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    widgets::toolbar(ui, |ui| {
        where_it_plays(ui, editor);
        ui.add_space(space::S);
        sizes(ui, editor);
        ui.add_space(space::S);
        let quiet = editor.workspace.play.quiet;
        let (icon, hint) = if quiet {
            (icons::SPEAKER_SLASH, "Let the game be heard")
        } else {
            (icons::SPEAKER_HIGH, "Turn the game's sound off")
        };
        if widgets::icon_button(ui, icon, quiet, hint).clicked() {
            editor.workspace.play.quiet = !quiet;
        }
        widgets::command_button(ui, editor, "play.shoot", false);
        let picking = editor.running.picking;
        let hint = "Pick something in the game: Alt and a click does the same";
        let live = editor.running.is_live();
        let pick = ui.add_enabled_ui(live, |ui| widgets::icon_button(ui, icons::CROSSHAIR, picking, hint));
        if pick.inner.clicked() {
            editor.request(Request::Command("play.pick"));
        }
        widgets::command_button(ui, editor, "play.full", false);
        let layout = Layout::right_to_left(Align::Center);
        ui.with_layout(layout, |ui| {
            speed(ui, editor);
            if !editor.game.is_live() {
                return;
            }
            ui.add_space(space::S);
            let (icon, long, short, color) = match editor.game.focus() {
                Some(_) if editor.game.router.borrow().waits_for_click() => {
                    let long = "Click into the game: it wants the mouse".to_string();
                    (icons::CURSOR, long, "Click into it".to_string(), t.accent)
                }
                Some(_) => {
                    let keys = commands::find("play.leave").and_then(commands::Command::shortcut);
                    let keys = keys.map_or_else(String::new, |keys| commands::keys_text(ui.ctx(), &keys));
                    let long = format!("In the game, {keys} to leave");
                    (icons::KEYBOARD, long, keys, t.accent)
                }
                None => {
                    let long = "Click into the game to play".to_string();
                    (icons::CURSOR, long, "Click to play".to_string(), t.text_dim)
                }
            };
            // As much of it as there is room for.
            let room = ui.available_width();
            for text in [&long, &short] {
                let text = format!("{icon}  {text}");
                let font = theme::regular(size::SMALL);
                let galley = ui.painter().layout_no_wrap(text, font, color);
                if galley.size().x < room {
                    ui.label(galley).on_hover_text(&long);
                    break;
                }
            }
        });
    });
}

fn where_it_plays(ui: &mut Ui, editor: &mut Editor) {
    let own = editor.workspace.play.own_window;
    let running = editor.runner.is_playing();
    ui.spacing_mut().item_spacing.x = 1.0;
    let choices = [
        (false, icons::SQUARE_HALF, "In here", "The game plays in this tab"),
        (
            true,
            icons::APP_WINDOW,
            "Own window",
            "The game plays in a window of its own",
        ),
    ];
    for (to, icon, name, hint) in choices {
        let button = Button::selectable(own == to, format!("{icon}  {name}")).min_size(Vec2::new(0.0, space::ROW));
        let hint = if running && own != to {
            format!("{hint}. It starts again there.")
        } else {
            hint.to_string()
        };
        if ui.add(button).on_hover_text(hint).clicked() && own != to {
            editor.play_where(to);
        }
    }
    ui.spacing_mut().item_spacing.x = space::S;
}

fn sizes(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    let now = editor.workspace.play.size;
    let pixels = editor.game.games.first().and_then(|shown| shown.size());
    let pixels = pixels.map_or_else(String::new, |(w, h)| format!("  {w} × {h}"));
    let icon = if now.is_phone() {
        icons::DEVICE_MOBILE
    } else {
        icons::MONITOR
    };
    let text = format!("{icon}  {}{pixels}  {}", now.name(), icons::CARET_DOWN);
    let button = ui
        .add(Button::new(text).min_size(Vec2::new(0.0, space::ROW)))
        .on_hover_text("The size of the game's screen");
    egui::Popup::menu(&button).width(230.0).show(|ui| {
        for choice in Size::ALL {
            let on = choice == now;
            let screen = choice.screen([0, 0], 1.0);
            let hint = if choice == Size::Free {
                String::new()
            } else {
                format!("{} × {}", screen.width, screen.height)
            };
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW + 1.0), Sense::click());
            let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, choice.name());
            response.widget_info(|| info.clone());
            if response.hovered() || response.has_focus() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(space::ROUND), t.active);
            }
            let color = if on { t.accent } else { t.text };
            let left = rect.left_center() + Vec2::new(8.0, 0.0);
            ui.painter().text(
                left,
                Align2::LEFT_CENTER,
                choice.name(),
                theme::regular(size::BODY),
                color,
            );
            let right = rect.right_center() - Vec2::new(8.0, 0.0);
            let font = theme::regular(size::SMALL);
            ui.painter().text(right, Align2::RIGHT_CENTER, hint, font, t.text_faint);
            if response.clicked() {
                editor.workspace.play.size = choice;
                ui.close();
            }
        }
    });
    if now == Size::Free {
        return;
    }
    let exact = editor.workspace.play.true_pixels;
    let hint = if exact {
        "Each pixel of the game is one of the screen"
    } else {
        "The picture is as large as the tab"
    };
    let name = if exact { "Pixels" } else { "Fit" };
    let button =
        Button::selectable(false, format!("{}  {name}", icons::ARROWS_OUT)).min_size(Vec2::new(0.0, space::ROW));
    if ui.add(button).on_hover_text(hint).clicked() {
        editor.workspace.play.true_pixels = !exact;
    }
}

/// How fast the pictures come, and that they came through here.
fn speed(ui: &mut Ui, editor: &Editor) {
    let player = editor.game.focus().unwrap_or(0);
    let Some(shown) = editor.game.games.get(player).filter(|shown| shown.connected()) else {
        return;
    };
    let timing = shown.timing();
    if timing.fps < 1.0 {
        return;
    }
    let text = format!("{:.0} fps", timing.fps);
    let label = ui.label(RichText::new(text).size(size::SMALL).color(theme(ui).text_dim));
    label.on_hover_ui(|ui| {
        ui.label("Seen through the editor");
        let mut lines = vec![format!("A frame of the game takes {:.1} ms", timing.frame_ms)];
        if timing.delay_ms > 0.0 {
            lines.push(format!("What you do is in the picture after {:.1} ms", timing.delay_ms));
        }
        lines.push("Measure in a window of its own.".into());
        for line in lines {
            ui.label(RichText::new(line).size(size::SMALL).color(theme(ui).text_dim));
        }
    });
}

// The pictures -----------------------------------------------------------

fn games(ui: &mut Ui, editor: &mut Editor, room: Rect) {
    let play = &editor.workspace.play;
    let (chosen, exact) = (play.size, play.true_pixels && play.size != Size::Free);
    let per_point = ui.ctx().pixels_per_point();
    let scale = ui.ctx().native_pixels_per_point().unwrap_or(per_point);
    let n = editor.game.games.len();
    let screen = chosen.screen([16, 9], 1.0);
    let shape = if chosen == Size::Free {
        Vec2::new(16.0, 9.0)
    } else {
        Vec2::new(screen.width as f32, screen.height as f32)
    };
    let (columns, rows) = game_view::grid(n, shape, room.size());
    let gap = if n > 1 { space::S } else { 0.0 };
    let cell = Vec2::new(
        (room.width() - gap * (columns - 1) as f32) / columns as f32,
        (room.height() - gap * (rows - 1) as f32) / rows as f32,
    );
    let pixels = [cell.x, cell.y].map(|points| (points * per_point).floor().max(16.0) as u32);
    editor.game.has_room(pixels);
    for player in 0..n {
        let (column, row) = (player % columns, player / columns);
        let corner = room.min + Vec2::new(column as f32 * (cell.x + gap), row as f32 * (cell.y + gap));
        let cell = Rect::from_min_size(corner, cell);
        editor.game.fit(ui.ctx(), player, chosen.screen(pixels, scale));
        let mut inside = ui.new_child(UiBuilder::new().max_rect(cell).id_salt(player));
        // With room for the line around the one that is played.
        inside.set_clip_rect(cell.expand(2.0).intersect(ui.clip_rect()));
        if !exact {
            game(&mut inside, editor, player, cell, false);
            continue;
        }
        // Larger than the tab, it can be moved.
        let shown = editor.game.games[player].size().map_or(cell.size(), |(width, height)| {
            Vec2::new(width as f32, height as f32) / per_point
        });
        ScrollArea::both().auto_shrink(false).show(&mut inside, |ui| {
            let (all, _) = ui.allocate_exact_size(shown.max(ui.available_size()), Sense::hover());
            game(ui, editor, player, all, true);
        });
    }
}

/// One player's game in `cell`.
fn game(ui: &mut Ui, editor: &mut Editor, player: usize, cell: Rect, exact: bool) {
    let t = theme(ui);
    let shown = editor.game.games[player].clone();
    let per_point = ui.ctx().pixels_per_point();
    let chosen = editor.workspace.play.size;
    let [width, height] = [cell.width(), cell.height()].map(|points| (points * per_point) as u32);
    let scale = ui.ctx().native_pixels_per_point().unwrap_or(per_point);
    let mut screen = chosen.screen([width, height], scale);
    if let Some((width, height)) = shown.size() {
        // What there is, until the game has pictures of the new size.
        (screen.width, screen.height) = (width, height);
    }
    let pixels = Vec2::new(screen.width as f32, screen.height as f32);
    let rect = game_view::place(pixels, cell, per_point, exact);
    // Nothing behind it gets what is meant for the game.
    let response = ui.interact(rect, ui.scope_id().with("picture"), Sense::click_and_drag());
    let label = egui::WidgetInfo::labeled(egui::Role::Image, true, "The running game");
    response.widget_info(|| label.clone());

    let there = shown.size().is_some();
    let ended = shown.ended();
    let stuck = shown.connected() && there && shown.silent_for() > SILENT;
    let round = if chosen.is_phone() {
        0.12 * rect.width().min(rect.height())
    } else {
        0.0
    };
    if let Some(gpu) = editor.gpu.as_ref().filter(|_| there) {
        let light = if ended || stuck { 0.4 } else { 1.0 };
        game_view::paint(ui, gpu, &shown, Look { rect, light, round });
    } else {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(round as u8), t.view_2d);
    }
    if chosen.is_phone() && there {
        notch(ui, rect, rect.width() / screen.points().x);
    }
    let focused = editor.game.focus() == Some(player);
    if focused && editor.game.full.is_none() {
        let line = Stroke::new(1.5, t.accent);
        let corner = CornerRadius::same(round.min(255.0) as u8);
        ui.painter().rect_stroke(rect, corner, line, StrokeKind::Outside);
    }
    let paused = editor.runner.games().any(|g| g.player == player && g.paused);
    if paused && !ended && editor.running.shown && editor.running.player == player {
        // While the game goes on it would lag behind.
        outline(ui, rect, screen.points(), &editor.running.corners);
    }
    if paused && !ended {
        let at = rect.center_top() + Vec2::new(0.0, space::M);
        pill(ui, at, Align2::CENTER_TOP, &format!("{}  Paused", icons::PAUSE));
    }
    let over = if ended {
        over_ended(ui, editor, player, rect)
    } else if stuck {
        over_stuck(ui, editor, rect, shown.silent_for())
    } else if there {
        Rect::NOTHING
    } else {
        ui.put(
            Rect::from_center_size(rect.center() - Vec2::new(0.0, 14.0), Vec2::splat(20.0)),
            egui::Spinner::new().size(18.0).color(t.accent),
        );
        let at = rect.center() + Vec2::new(0.0, 14.0);
        ui.painter().text(
            at,
            Align2::CENTER_CENTER,
            "Starting",
            theme::regular(size::BODY),
            t.text_dim,
        );
        Rect::NOTHING
    };
    let seat = Seat {
        player,
        placed: game_view::placed(ui.ctx(), rect, &screen),
        layer: ui.layer_id(),
        sight: rect.intersect(ui.clip_rect()),
        over,
        alive: shown.connected() && !stuck,
        shown,
    };
    editor.game.seat(ui.ctx(), seat);
}

/// A line around what the inspector shows of the game.
fn outline(ui: &Ui, rect: Rect, screen: ponko::prelude::Vec2, corners: &[Option<[f32; 2]>]) {
    let at = |i: usize| {
        let [x, y] = corners[i]?;
        Some(rect.min + Vec2::new(x / screen.x, y / screen.y) * rect.size())
    };
    let sides: Vec<(usize, usize)> = match corners.len() {
        4 => (0..4).map(|i| (i, (i + 1) % 4)).collect(),
        // Two corners of a box have a side between them if one bit differs.
        8 => (0..8_usize)
            .flat_map(|i| [1, 2, 4].map(|bit| (i, i | bit)))
            .filter(|(a, b)| a != b)
            .collect(),
        _ => return,
    };
    let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
    let sides: Vec<[Pos2; 2]> = sides.into_iter().filter_map(|(a, b)| Some([at(a)?, at(b)?])).collect();
    // The dark one keeps it visible on what has the same colour.
    for line in [
        Stroke::new(3.5, Color32::from_black_alpha(150)),
        Stroke::new(1.5, theme(ui).accent),
    ] {
        for side in &sides {
            painter.line_segment(*side, line);
        }
    }
}

/// What a phone has in its screen, at `scale` points to each of its own.
fn notch(ui: &Ui, rect: Rect, scale: f32) {
    let (long, thick, away) = (126.0 * scale, 37.0 * scale, 11.0 * scale);
    let upright = rect.height() > rect.width();
    let (at, size) = if upright {
        (
            rect.center_top() + Vec2::new(0.0, away + thick / 2.0),
            Vec2::new(long, thick),
        )
    } else {
        (
            rect.left_center() + Vec2::new(away + thick / 2.0, 0.0),
            Vec2::new(thick, long),
        )
    };
    let hole = Rect::from_center_size(at, size);
    ui.painter()
        .rect_filled(hole, CornerRadius::same((thick / 2.0) as u8), Color32::BLACK);
}

/// A short word over the picture.
fn pill(ui: &Ui, at: Pos2, align: Align2, text: &str) {
    let t = theme(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), theme::regular(size::SMALL), t.text);
    let rect = align.anchor_size(at, galley.size() + Vec2::new(18.0, 8.0));
    let round = CornerRadius::same((rect.height() / 2.0) as u8);
    let stroke = Stroke::new(1.0, t.active);
    ui.painter().rect(rect, round, t.raised, stroke, StrokeKind::Inside);
    ui.painter().galley(rect.min + Vec2::new(9.0, 4.0), galley, t.text);
}

fn over_ended(ui: &mut Ui, editor: &mut Editor, player: usize, rect: Rect) -> Rect {
    let crashed = editor.game.crashed.clone().filter(|c| c.player == player);
    let Some(crashed) = crashed else {
        // One of several has left; the others go on.
        pill(
            ui,
            rect.center(),
            Align2::CENTER_CENTER,
            &format!("Player {} has left", player + 1),
        );
        return Rect::NOTHING;
    };
    let color = theme(ui).error;
    card(
        ui,
        rect,
        (icons::WARNING_CIRCLE, color),
        "The game crashed",
        &crashed.text,
        |ui| {
            if widgets::main_button(ui, icons::PLAY, "Play again").clicked() {
                editor.request(Request::Command("play.start"));
            }
            if widgets::button(ui, icons::LIST_BULLETS, "What happened").clicked() {
                editor.request(Request::Panel("log"));
            }
            if ui.button("Close").clicked() {
                editor.stop_playing();
            }
        },
    )
}

fn over_stuck(ui: &mut Ui, editor: &mut Editor, rect: Rect, silent: Duration) -> Rect {
    let text = format!(
        "It has said nothing for {} s: it is busy with something long, or stuck.",
        silent.as_secs()
    );
    let color = theme(ui).warn;
    card(
        ui,
        rect,
        (icons::CLOCK, color),
        "The game doesn't answer",
        &text,
        |ui| {
            if widgets::button(ui, icons::STOP, "Stop").clicked() {
                editor.request(Request::Command("play.stop"));
            }
        },
    )
}

/// A card in the middle of `rect`; where it is.
fn card(ui: &mut Ui, rect: Rect, icon: (&str, Color32), title: &str, text: &str, add: impl FnOnce(&mut Ui)) -> Rect {
    let t = theme(ui);
    let width = (rect.width() - 24.0).clamp(160.0, 400.0);
    let id = ui.scope_id().with(("card", title));
    // As high as it was in the last frame.
    let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(120.0);
    let place = Rect::from_center_size(rect.center(), Vec2::new(width, height));
    let mut inside = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Min)));
    let frame = Frame::new()
        .fill(t.raised)
        .stroke(Stroke::new(1.0, t.active))
        .corner_radius(CornerRadius::same(space::ROUND_LARGE))
        .shadow(ui.visuals().popup_shadow)
        .inner_margin(Margin::same(14));
    let shown = frame.show(&mut inside, |ui| {
        ui.set_width(width - 28.0);
        ui.horizontal(|ui| {
            ui.label(widgets::icon(icon.0).color(icon.1));
            ui.label(RichText::new(title).font(theme::medium(size::BODY)));
        });
        ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        ui.add_space(space::S);
        ui.horizontal_wrapped(add);
    });
    let now = shown.response.rect;
    if (now.height() - height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, now.height()));
        ui.ctx().request_repaint();
    }
    now
}
