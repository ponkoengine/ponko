//! Decorations in the Tiles panel: rules like "a flower on one in ten grass
//! tiles, never beside water".

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2};
use ponko::tilemap::{Decoration, Near};

use super::sheet::Tiles as Drawn;
use super::terrain::color;
use super::{Target, tile::row};
use crate::editor::Editor;
use crate::maps::sets::Set;
use crate::maps::{cells, decor, terrain};
use crate::panels::sections;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// Changes of one rule by a slider or by typing join.
const RULE: u64 = 0x7469_6C65_7300_0006;

/// A cell of the grid that says what is where.
const CELL: f32 = 38.0;

#[derive(Default)]
pub struct Decorations {
    /// The rule that is looked at: the tileset, and which.
    open: Option<(usize, usize)>,
    named: bool,
    /// What the slider says while it is dragged.
    chance: Option<f32>,
}

/// The number that a tile of a rule has in the map.
fn number(sets: &[Set], tile: &(String, u32)) -> Option<u32> {
    let set = sets.iter().find(|set| set.name() == tile.0)?;
    Some(set.first + tile.1)
}

fn change(editor: &mut Editor, target: &Target, set: &Set, label: &str, merge: bool, rules: &[Decoration]) {
    let Some(level) = editor.level_mut() else { return };
    let edit = |tx: &mut crate::document::Tx| decor::change(tx, set, &target.file, rules);
    if merge {
        level.doc.edit_merged(label, RULE, edit);
    } else {
        level.doc.edit(label, edit);
    }
}

impl Decorations {
    /// The rules there are, and what the open one says.
    pub fn ui(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, sets: &[Set], set: &Set) {
        let t = theme(ui);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 0)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                for of in sets {
                    for (at, rule) in decor::rules(of).iter().enumerate() {
                        let on = self.open == Some((of.index, at));
                        let text = format!("{}  {:.0} %", rule.name, rule.chance * 100.0);
                        let tile = rule.tiles.first().and_then(|tile| number(sets, tile));
                        let response = chip(ui, sets, on, &text, tile);
                        if response.clicked() {
                            self.open = (!on).then_some((of.index, at));
                        }
                    }
                }
                let hint = "Flowers on grass, grass on top of walls: tiles that come by themselves, on a layer of their own";
                if set.is_ours()
                    && widgets::button(ui, icons::PLUS, "New Decoration")
                        .on_hover_text(hint)
                        .clicked()
                {
                    self.add(editor, target, sets, set);
                }
            });
        });
        ui.add_space(6.0);
        let Some((of, at)) = self.open else { return };
        let Some(own) = sets.iter().find(|set| set.index == of) else {
            self.open = None;
            return;
        };
        // It may be new, or have changed just now.
        let own = &own.now();
        let rules = decor::rules(own);
        if at >= rules.len() {
            self.open = None;
            return;
        }
        ui.painter()
            .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.line));
        sections::body(ui, |ui| self.rule(ui, editor, target, sets, own, rules, at));
    }

    /// A rule for the tiles in hand, on the terrain there is.
    fn add(&mut self, editor: &mut Editor, target: &Target, sets: &[Set], set: &Set) {
        let (tiles, ground) = super::with(|p| (p.terrain.is_none().then(|| p.stamp.clone()), p.had));
        let on = ground.and_then(|ground| {
            let of = sets.iter().find(|set| set.index == ground.tileset)?;
            let terrains = terrain::of(of);
            let own = terrains
                .get(ground.set)?
                .terrains
                .get(usize::from(ground.terrain) - 1)?;
            Some(own.name.clone())
        });
        let first = || {
            let all = sets.iter().flat_map(|set| terrain::of(set).as_ref().clone());
            all.flat_map(|set| set.terrains).next().map(|terrain| terrain.name)
        };
        let mut rule = Decoration {
            chance: 0.1,
            ..Decoration::default()
        };
        rule.near[4] = on.or_else(first).map_or(Near::Any, Near::Is);
        rule.tiles = tiles.map(|stamp| in_hand(sets, &stamp)).unwrap_or_default();
        let mut rules = decor::rules(set);
        rule.name = (1..)
            .map(|n| {
                if n == 1 {
                    "Flowers".to_string()
                } else {
                    format!("Flowers {n}")
                }
            })
            .find(|name| rules.iter().all(|rule| rule.name != *name))
            .unwrap_or_default();
        rules.push(rule);
        change(editor, target, set, "New Decoration", false, &rules);
        self.open = Some((set.index, rules.len() - 1));
        self.named = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn rule(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        target: &Target,
        sets: &[Set],
        set: &Set,
        mut rules: Vec<Decoration>,
        at: usize,
    ) {
        let t = theme(ui);
        let rule = &mut rules[at];
        // The label of the step, and whether it joins the one before.
        let mut done: Option<(&str, bool)> = None;
        row(ui, "Name", |ui| {
            let field = ui.add(TextEdit::singleline(&mut rule.name).desired_width(f32::INFINITY));
            if std::mem::take(&mut self.named) {
                field.request_focus();
                widgets::go_to(ui, &field, &rule.name);
            }
            if field.changed() {
                done = Some(("Rename Decoration", true));
            }
        });
        row(ui, "Tiles", |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut out = None;
            for (i, tile) in rule.tiles.iter().enumerate().take(6) {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                crate::fields::color::checkers(ui, rect);
                let mut drawn = Drawn::new(ui.ctx(), sets);
                if let Some(gid) = number(sets, tile) {
                    drawn.add(gid, rect, Color32::WHITE);
                }
                drawn.paint(ui.painter());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, t.panel.gamma_multiply(0.6));
                    let font = theme::regular(size::ICON);
                    ui.painter()
                        .text(rect.center(), Align2::CENTER_CENTER, icons::X, font, t.text);
                }
                if response.on_hover_text("Leave it out").clicked() {
                    out = Some(i);
                }
            }
            if let Some(i) = out {
                rule.tiles.remove(i);
                done = Some(("Change Decoration", false));
            }
            let stamp = super::with(|p| p.terrain.is_none().then(|| p.stamp.clone()));
            let mut new = stamp.map(|stamp| in_hand(sets, &stamp)).unwrap_or_default();
            new.retain(|tile| !rule.tiles.contains(tile));
            ui.add_enabled_ui(!new.is_empty(), |ui| {
                let hint = "Adds the tiles that are chosen in the picture below. One of all comes at a time";
                if widgets::small_button(ui, "Add the Chosen")
                    .on_hover_text(hint)
                    .on_disabled_hover_text("Choose tiles in the picture below first")
                    .clicked()
                {
                    rule.tiles.extend(new);
                    done = Some(("Change Decoration", false));
                }
            });
        });
        row(ui, "How Often", |ui| {
            let mut part = self.chance.unwrap_or(rule.chance) * 100.0;
            ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(40.0);
            let slider = egui::Slider::new(&mut part, 1.0..=100.0)
                .logarithmic(true)
                .max_decimals(0)
                .suffix(" %");
            let response = ui.add(slider);
            if response.changed() {
                self.chance = Some(part / 100.0);
            }
            // A large map is gone over only once.
            if !response.dragged()
                && let Some(chance) = self.chance.take()
            {
                rule.chance = chance;
                done = Some(("Change Decoration", true));
            }
        });
        row(ui, "Where", |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            egui::Grid::new("near").spacing(Vec2::splat(3.0)).show(ui, |ui| {
                for (i, wants) in rule.near.iter_mut().enumerate() {
                    if let Some(new) = near(ui, sets, wants, i == 4) {
                        *wants = new;
                        done = Some(("Change Decoration", false));
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
            let hint = "Says it for the eight around the middle at once";
            let all = widgets::small_button(ui, "All Around").on_hover_text(hint);
            if let Some(new) = ask(&all, sets, &rule.near[0]) {
                for i in (0..9).filter(|i| *i != 4) {
                    rule.near[i] = new.clone();
                }
                done = Some(("Change Decoration", false));
            }
        });
        sections::hint(
            ui,
            "The one in the middle gets a tile if all around it is as shown. Press one to say what it has to be.",
        );
        ui.add_space(4.0);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            close |= widgets::button(ui, icons::CHECK, "Done").clicked();
            if widgets::button(ui, icons::TRASH, "Remove").clicked() {
                done = Some(("Remove Decoration", false));
                close = true;
            }
        });
        if let Some((label, merge)) = done {
            if label == "Remove Decoration" {
                rules.remove(at);
            }
            change(editor, target, set, label, merge, &rules);
        }
        if close {
            self.open = None;
        }
    }
}

/// The tiles in hand, as rules name them.
fn in_hand(sets: &[Set], stamp: &cells::Stamp) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for (_, gid) in stamp.tiles() {
        if let Some(set) = sets.iter().find(|set| set.has(gid)) {
            let tile = (set.name(), cells::tile(gid) - set.first);
            if !out.contains(&tile) {
                out.push(tile);
            }
        }
    }
    out
}

/// A thing to choose, with a tile before its name.
pub fn chip(ui: &mut Ui, sets: &[Set], on: bool, name: &str, tile: Option<u32>) -> egui::Response {
    let t = theme(ui);
    let font = theme::regular(size::SMALL);
    let text = ui
        .painter()
        .layout_no_wrap(name.to_string(), font, if on { t.text } else { t.text_dim });
    let room = Vec2::new(text.size().x + 38.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(room, Sense::click());
    let info = egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name);
    response.widget_info(|| info.clone());
    let fill = if on {
        t.selected
    } else if response.hovered() {
        t.hover
    } else {
        t.field
    };
    let line = Stroke::new(1.0, if on { t.accent } else { t.line });
    let round = CornerRadius::same(space::ROUND);
    ui.painter().rect(rect, round, fill, line, StrokeKind::Inside);
    let picture = Rect::from_min_size(rect.min + Vec2::splat(4.0), Vec2::splat(20.0));
    let mut drawn = Drawn::new(ui.ctx(), sets);
    if let Some(gid) = tile {
        drawn.add(gid, picture, Color32::WHITE);
    }
    drawn.paint(ui.painter());
    let at = pos2(rect.left() + 30.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, t.text);
    response
}

/// What a cell without a terrain is called.
fn say(name: &str) -> &str {
    if name.is_empty() { "empty" } else { name }
}

/// One cell of the grid; what was chosen for it.
fn near(ui: &mut Ui, sets: &[Set], now: &Near, middle: bool) -> Option<Near> {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CELL), Sense::click());
    let painter = ui.painter();
    let line = if middle {
        Stroke::new(1.5, t.accent)
    } else {
        Stroke::new(1.0, t.line)
    };
    let fill = if response.hovered() { t.hover } else { t.field };
    painter.rect(rect, 3.0, fill, line, StrokeKind::Inside);
    let inside = rect.shrink(4.0);
    let picture = |ui: &Ui, name: &str, at: Rect| {
        for set in sets {
            for of in terrain::of(set).iter() {
                let Some(own) = of.terrain(name) else { continue };
                ui.painter().rect_filled(at, 2.0, color(of, own));
                if let Some(tile) = of.terrains[usize::from(own) - 1].tile {
                    let mut drawn = Drawn::new(ui.ctx(), sets);
                    drawn.add(set.first + tile, at, Color32::WHITE);
                    drawn.paint(ui.painter());
                }
                return;
            }
        }
        // Nothing there, or a terrain that is no more.
        crate::fields::color::checkers(ui, at);
    };
    let text = match now {
        Near::Any => {
            painter.circle_filled(rect.center(), 2.5, t.text_faint);
            "Anything".to_string()
        }
        Near::Is(name) => {
            picture(ui, name, inside);
            format!("It is {}", say(name))
        }
        Near::Not(name) => {
            picture(ui, name, inside);
            ui.painter().rect_filled(inside, 2.0, t.panel.gamma_multiply(0.35));
            let cross = Stroke::new(2.5, t.error);
            ui.painter()
                .line_segment([inside.left_top(), inside.right_bottom()], cross);
            ui.painter()
                .line_segment([inside.right_top(), inside.left_bottom()], cross);
            format!("It isn't {}", say(name))
        }
    };
    ask(&response.on_hover_text(text), sets, now)
}

/// The menu of what a cell can be; what was chosen.
fn ask(response: &egui::Response, sets: &[Set], now: &Near) -> Option<Near> {
    let mut picked = None;
    egui::Popup::menu(response).show(|ui| {
        let mut item = |ui: &mut Ui, near: Near, icon: &str, text: String| {
            let icon = if near == *now { icons::CHECK } else { icon };
            if widgets::menu_item(ui, icon, &text, None, true).clicked() {
                picked = Some(near);
            }
        };
        item(ui, Near::Any, icons::DOTS_THREE, "Anything".into());
        let names: Vec<String> = sets
            .iter()
            .flat_map(|set| terrain::of(set).as_ref().clone())
            .flat_map(|set| set.terrains.into_iter().map(|terrain| terrain.name))
            .chain([String::new()])
            .collect();
        ui.separator();
        for name in &names {
            item(
                ui,
                Near::Is(name.clone()),
                icons::SQUARE,
                format!("It is {}", say(name)),
            );
        }
        ui.separator();
        for name in &names {
            item(ui, Near::Not(name.clone()), icons::X, format!("It isn't {}", say(name)));
        }
    });
    picked
}
