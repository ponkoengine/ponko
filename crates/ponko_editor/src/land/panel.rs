//! The Terrain panel: the brush, and the layers of the ground with the
//! rules by which they lie down by themselves.

use std::collections::BTreeMap;
use std::path::PathBuf;

use eframe::egui::{self, Align2, CornerRadius, Rect, RichText, ScrollArea, Sense, Ui, Vec2, pos2};
use ponko::terrain::{TerrainLayer, TerrainMap, TerrainRule};

use super::field::Tile;
use super::form::Heights;
use super::fresh::{self, Asking, For, Fresh};
use super::new;
use super::{Mode, TERRAIN, store};
use crate::editor::Editor;
use crate::fields::number::{self, Number};
use crate::fields::pick::{self, List};
use crate::fields::{Env, Kept};
use crate::log::Level as Weight;
use crate::panels::{Panel, PanelDef, Place, sections};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::view::Kind;
use crate::{icons, maps, widgets};

inventory::submit! {
    PanelDef {
        id: TERRAIN,
        title: "Terrain",
        icon: icons::MOUNTAINS,
        place: Place::Right,
        order: 7,
        open_by_default: false,
        make: || Box::new(TerrainPanel::default()),
    }
}

/// Changes of a layer's numbers join while they are dragged.
const NUMBERS: u64 = 0x6C61_6E64_0000_0001;
/// Up to this many weight points along a side, the ground follows a rule
/// while its numbers are dragged; a larger one when they are let go.
const LIVE: usize = 700;

#[derive(Default)]
struct TerrainPanel {
    open: BTreeMap<String, bool>,
    kept: Kept,
    fresh: Fresh,
    asking: Option<Asking>,
    /// Numbers of the terrain are dragged.
    pulls: bool,
    /// A layer while its numbers are dragged.
    draft: Option<(PathBuf, usize, TerrainLayer)>,
}

/// The terrain that is shaped: the selected one, the one shaped last, or the
/// level's first.
fn target(editor: &mut Editor) -> Option<Tile> {
    let parts = editor.level_mut()?.at_hand();
    let stage = parts.stage?;
    let doc = parts.doc;
    let known = parts
        .selection
        .primary()
        .into_iter()
        .chain(super::with(|land| land.last));
    let all = known.chain(doc.ids().iter().copied());
    all.filter(|&id| super::is_land(doc, id))
        .find_map(|id| Tile::of(doc, stage, id))
}

impl Panel for TerrainPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if editor.level().is_none_or(|level| level.camera.kind != Kind::Solid) {
            let text = "Hills, valleys and coasts are shaped in 3D levels.";
            widgets::empty(ui, icons::MOUNTAINS, "No 3D level open", text, |_| {});
            return;
        }
        let Some(tile) = target(editor) else {
            self.answer(editor, None);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(space::S);
                sections::hint(ui, "No ground here yet. How should it begin?");
                if self.fresh.ui(ui, editor, &mut self.kept) {
                    self.asking = Asking::new(ui.ctx(), For::New);
                }
            });
            return;
        };
        self.answer(editor, Some(&tile));
        let Ok(layers) = store::with(&tile.file, |map| map.layers().to_vec()) else {
            return;
        };
        widgets::toolbar(ui, |ui| {
            if editor.tool != TERRAIN
                && widgets::button(ui, icons::MOUNTAINS, "Shape")
                    .on_hover_text("Tab in the view")
                    .clicked()
            {
                editor.tool = TERRAIN;
            }
            let t = theme(ui);
            let title = tile.name.rsplit('/').next().unwrap_or(&tile.name);
            let text = RichText::new(title).font(theme::medium(size::BODY)).color(t.text);
            ui.add(egui::Label::new(text).truncate()).on_hover_text(&tile.name);
        });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.brush(ui, editor);
            self.layers(ui, editor, &tile, &layers);
            self.ground(ui, editor, &tile);
            self.more(ui, editor);
        });
    }
}

/// A row with a name before a field.
pub fn row<R>(ui: &mut Ui, name: &str, hint: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let t = theme(ui);
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(8.0);
        let left = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(Vec2::new(82.0, space::ROW), left, |ui| {
            ui.set_min_width(82.0);
            let name = ui.label(RichText::new(name).color(t.text_dim));
            if !hint.is_empty() {
                name.on_hover_text(hint);
            }
        });
        // Its own name for what is in it: the fields are alike.
        ui.push_id(name, add).inner
    })
    .inner
}

/// What a number can be, and what its slider goes over.
pub struct Span<'s> {
    pub unit: &'s str,
    pub slides: Option<(f64, f64)>,
    pub ends: [f64; 2],
}

/// A number field as in the inspector; whether `value` changed.
pub fn number(ui: &mut Ui, env: &mut Env, value: &mut f32, wide: f32, span: Span) -> bool {
    let number = Number {
        range: span.slides,
        unit: span.unit.into(),
        ..Number::between(span.ends[0], span.ends[1])
    };
    let mut now = f64::from(*value);
    let changed = number::edit(ui, 0, wide, &number, env, &mut now);
    if changed {
        *value = now as f32;
    }
    changed
}

pub fn part(ui: &mut Ui, env: &mut Env, name: &str, hint: &str, value: &mut f32) {
    row(ui, name, hint, |ui| {
        let mut part = (*value * 100.0).round();
        let wide = ui.available_width();
        let span = Span {
            unit: "%",
            slides: Some((0.0, 100.0)),
            ends: [0.0, 100.0],
        };
        if number(ui, env, &mut part, wide, span) {
            *value = part / 100.0;
        }
    });
}

impl TerrainPanel {
    /// Takes the picture that was chosen in the system's window.
    fn answer(&mut self, editor: &mut Editor, tile: Option<&Tile>) {
        let Some((what, file)) = self.asking.as_ref().and_then(Asking::answer) else {
            return;
        };
        self.asking = None;
        let done = match (what, tile) {
            (For::New, _) => self.fresh.take(&file),
            (For::Stamp, _) => fresh::take_stamp(&file),
            (For::Ground, Some(tile)) => Heights::read(&file).map(|picture| {
                apply(editor, tile, "Take Heights from a Picture", None, |map| {
                    let all = map.all_weights();
                    let before = map.rules_over(all);
                    let limits = map.limits();
                    let (low, span) = (*limits.start(), limits.end() - limits.start());
                    new::shape(map, |at| low + picture.at(at) * span);
                    map.follow_rules(all, &before);
                    Ok(())
                });
            }),
            (For::Ground, None) => Ok(()),
        };
        if let Err(why) = done {
            editor.toast(Weight::Error, why);
        }
    }

    /// The form for more ground.
    fn more(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let head = sections::Part {
            key: "terrain.new",
            icon: icons::PLUS,
            title: "New Ground",
            about: "",
            reset: None,
            open: false,
        };
        if sections::head(ui, &mut self.open, &head).open && self.fresh.ui(ui, editor, &mut self.kept) {
            self.asking = Asking::new(ui.ctx(), For::New);
        }
    }

    fn brush(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let about = super::with(|land| {
            let name = Mode::ALL.iter().find(|(mode, ..)| *mode == land.mode);
            name.map_or("", |(.., name)| name.split([',', ' ']).next().unwrap_or(name))
        });
        let head = sections::Part {
            key: "terrain.brush",
            icon: icons::PAINT_BRUSH,
            title: "Brush",
            about,
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        let mut env = Env::new(None, None, &mut editor.thumbnails, &mut self.kept);
        let mut asks = false;
        sections::body(ui, |ui| {
            super::with(|land| {
                if land.mode == Mode::Stamp {
                    asks = fresh::stamps(ui, land);
                }
                let (name, hint, value, most) = if land.mode == Mode::Ramp {
                    ("Width", "How wide the ramp is", &mut land.width, 30.0)
                } else {
                    let hint = "How far it reaches from its middle";
                    ("Size", hint, &mut land.brush.radius, 60.0)
                };
                row(ui, name, hint, |ui| {
                    let wide = ui.available_width();
                    let span = Span {
                        unit: "m",
                        slides: Some((0.5, most)),
                        ends: [0.5, 500.0],
                    };
                    number(ui, &mut env, value, wide, span);
                });
                if land.mode == Mode::Stamp {
                    row(ui, "Height", "How high the highest of it gets", |ui| {
                        let span = Span {
                            unit: "m",
                            slides: Some((0.5, 60.0)),
                            ends: [0.1, 1000.0],
                        };
                        let wide = ui.available_width();
                        number(ui, &mut env, &mut land.height, wide, span);
                    });
                }
                let brush = &mut land.brush;
                if !matches!(land.mode, Mode::Ramp | Mode::Stamp | Mode::Holes) {
                    part(ui, &mut env, "Strength", "How fast it works", &mut brush.strength);
                }
                let fades = land.mode != Mode::Stamp || land.press == super::form::Press::Picture;
                if fades && land.mode != Mode::Holes {
                    let hint = "How much of it fades out to the side";
                    part(ui, &mut env, "Edge", hint, &mut brush.edge);
                }
                if matches!(land.mode, Mode::Raise | Mode::Paint) {
                    let hint = "How uneven it works. Without it hills are as round as domes";
                    part(ui, &mut env, "Natural", hint, &mut brush.natural);
                }
            });
            ui.add_space(2.0);
            let text = super::with(|land| match land.mode {
                Mode::Raise => "Hold Shift to lower. The longer you hold, the higher it gets.",
                Mode::Flatten => "To the height where you begin. A right click takes another.",
                Mode::Smooth => "Takes the edges off. Also with the command key and any other tool.",
                Mode::Rough => "Makes it uneven, as weather does. Hold Shift to smooth.",
                Mode::Stamp => {
                    "Press and drag to its place: the wheel turns it meanwhile. Shift presses it into the ground."
                }
                Mode::Holes => "The ground is gone there, and one falls through: into a cave. Shift closes it.",
                Mode::Ramp => "Drag from the bottom to the top. The wheel sets how wide it is.",
                Mode::Paint => "Paints the chosen layer. With Shift it follows the rules again.",
            });
            sections::hint(ui, text);
        });
        if asks {
            self.asking = Asking::new(ui.ctx(), For::Stamp);
        }
    }

    fn layers(&mut self, ui: &mut Ui, editor: &mut Editor, tile: &Tile, layers: &[TerrainLayer]) {
        let about = match layers.len() {
            0 => String::new(),
            n => format!("{n} of {}", TerrainMap::MAX_LAYERS),
        };
        let head = sections::Part {
            key: "terrain.layers",
            icon: icons::STACK,
            title: "Layers",
            about: &about,
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        let chosen = super::with(|land| {
            land.brush.layer = land.brush.layer.min(layers.len().saturating_sub(1));
            land.brush.layer
        });
        let mut act = None;
        // The first lies at the bottom.
        for (i, layer) in layers.iter().enumerate().rev() {
            if layer_row(ui, editor, tile, layer, i, i == chosen) {
                act = Some(i);
            }
        }
        if let Some(i) = act {
            super::with(|land| (land.brush.layer, land.mode) = (i, Mode::Paint));
        }
        if layers.is_empty() {
            sections::body(ui, |ui| {
                sections::hint(
                    ui,
                    "A layer is a picture that repeats: grass, rock, sand. The first covers everything.",
                );
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add_space(6.0);
            let full = layers.len() >= TerrainMap::MAX_LAYERS;
            let hint = if full {
                format!("A terrain has at most {} layers", TerrainMap::MAX_LAYERS)
            } else if layers.len() == 4 {
                // Four fit into the colors of one picture of weights.
                let more = tile.side * tile.side * 4 / 1_000_000;
                format!(
                    "Add a layer. More than 4 take {more} MB more on the graphics card, and a little longer to draw"
                )
            } else {
                "Add a layer over the others".into()
            };
            let plus = ui.add_enabled_ui(!full, |ui| widgets::icon_button(ui, icons::PLUS, false, &hint));
            if let Some(name) = images(ui, editor, &plus.inner) {
                add_layer(editor, tile, layers, &name);
            }
            let button = |ui: &mut Ui, icon, hint, on| {
                ui.add_enabled_ui(on, |ui| widgets::icon_button(ui, icon, false, hint))
                    .inner
                    .clicked()
            };
            let last = layers.len().saturating_sub(1);
            let mut order: Vec<usize> = (0..layers.len()).collect();
            let mut label = None;
            if button(ui, icons::ARROW_UP, "Over the next one", chosen < last) {
                order.swap(chosen, chosen + 1);
                label = Some(("Move a Layer", chosen + 1));
            }
            if button(ui, icons::ARROW_DOWN, "Under the one below", chosen > 0) {
                order.swap(chosen, chosen - 1);
                label = Some(("Move a Layer", chosen - 1));
            }
            if button(ui, icons::TRASH, "Take the layer away", !layers.is_empty()) {
                order.remove(chosen);
                label = Some(("Remove a Layer", chosen.saturating_sub(1)));
            }
            if let Some((label, next)) = label {
                arrange(editor, tile, label, layers, &order);
                super::with(|land| land.brush.layer = next);
            }
        });
        ui.add_space(6.0);
        if let Some(layer) = layers.get(chosen) {
            self.layer(ui, editor, tile, layers, chosen, layer);
        }
    }

    /// The numbers and the rule of the chosen layer.
    fn layer(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        tile: &Tile,
        layers: &[TerrainLayer],
        i: usize,
        layer: &TerrainLayer,
    ) {
        let draft = self.draft.take().filter(|(file, at, _)| *file == tile.file && *at == i);
        let mut new = draft.map_or_else(|| layer.clone(), |(.., layer)| layer);
        let down = ui.input(|i| i.pointer.any_down());
        let mut changed = false;
        let mut done = !down && std::mem::take(&mut self.pulls);
        let limits = store::with(&tile.file, TerrainMap::limits).unwrap_or(0.0..=1.0);
        let heights = (f64::from(*limits.start()), f64::from(*limits.end()));
        sections::body(ui, |ui| {
            if let Some(name) = normal_row(ui, editor, tile, &new) {
                new.normal = name;
                changed = true;
            }
            let mut env = Env::new(None, None, &mut editor.thumbnails, &mut self.kept);
            let hint = "How many metres the picture covers before it repeats";
            row(ui, "Covers", hint, |ui| {
                let wide = ui.available_width();
                let span = Span {
                    unit: "m",
                    slides: Some((0.5, 20.0)),
                    ends: [0.1, 1000.0],
                };
                changed |= number(ui, &mut env, &mut new.size, wide, span);
            });
            let hint =
                "For paving and planks: its pieces line up. Other pictures are moved about so nobody sees them repeat";
            row(ui, "Is a pattern", hint, |ui| {
                changed |= ui.checkbox(&mut new.pattern, "").changed();
            });
            if i == 0 {
                sections::hint(ui, "The lowest layer lies wherever no other does.");
                return;
            }
            let mut rule = new.rule.unwrap_or_default();
            let half = (limits.start() + limits.end()) / 2.0;
            let of_height = "metres from the terrain's zero";
            for (name, hint, value, usual, unit) in [
                (
                    "Steeper than",
                    "It lies by itself where the ground is steeper",
                    &mut rule.min_slope,
                    40.0,
                    "°",
                ),
                (
                    "Flatter than",
                    "Only where the ground is flatter",
                    &mut rule.max_slope,
                    30.0,
                    "°",
                ),
                ("Higher than", of_height, &mut rule.min_height, half, "m"),
                ("Lower than", of_height, &mut rule.max_height, half, "m"),
            ] {
                row(ui, name, hint, |ui| {
                    let mut on = value.is_some();
                    if ui.checkbox(&mut on, "").changed() {
                        *value = on.then_some(usual);
                        changed = true;
                    }
                    if let Some(value) = value {
                        let degrees = unit == "°";
                        let wide = ui.available_width();
                        let span = Span {
                            unit,
                            slides: Some(if degrees { (0.0, 90.0) } else { heights }),
                            ends: if degrees { [0.0, 90.0] } else { [-10_000.0, 10_000.0] },
                        };
                        changed |= number(ui, &mut env, value, wide, span);
                    }
                });
            }
            new.rule = (rule != TerrainRule::default()).then_some(rule);
            if new.rule.is_some() {
                sections::hint(ui, "It follows while you shape the ground, but not where you painted.");
            }
        });
        self.pulls |= changed && down;
        // Typed, or a tick.
        done |= changed && !down;
        if new != *layer {
            if !(done || changed && tile.side <= LIVE) {
                self.draft = Some((tile.file.clone(), i, new));
                return;
            }
            let mut all = layers.to_vec();
            all[i] = new;
            let kept: Vec<_> = (0..all.len()).map(Some).collect();
            let change = |map: &mut TerrainMap| map.arrange_layers(all, &kept).map_err(|e| e.to_string());
            apply(editor, tile, "Change a Layer", Some(NUMBERS), change);
        }
        if done && let Some(level) = editor.level_mut() {
            level.doc.seal();
        }
    }

    fn ground(&mut self, ui: &mut Ui, editor: &mut Editor, tile: &Tile) {
        let about = format!("{} × {} m", tile.size, tile.size);
        let head = sections::Part {
            key: "terrain.ground",
            icon: icons::MOUNTAINS,
            title: "Ground",
            about: &about,
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        let Ok(limits) = store::with(&tile.file, TerrainMap::limits) else {
            return;
        };
        sections::body(ui, |ui| {
            let (mut low, mut high) = (*limits.start(), *limits.end());
            let mut changed = false;
            row(ui, "Heights", "How deep and how high this ground can go", |ui| {
                let mut env = Env::new(None, None, &mut editor.thumbnails, &mut self.kept);
                let wide = (ui.available_width() - 26.0) / 2.0;
                let mut field = |ui: &mut Ui, value: &mut f32| {
                    let span = Span {
                        unit: "m",
                        slides: None,
                        ends: [-10_000.0, 10_000.0],
                    };
                    changed |= number(ui, &mut env, value, wide, span);
                };
                ui.push_id("low", |ui| field(ui, &mut low));
                ui.label("to");
                ui.push_id("high", |ui| field(ui, &mut high));
            });
            if changed && high - low >= 0.5 {
                self.pulls = true;
                let change = |map: &mut TerrainMap| {
                    map.set_limits(low..=high);
                    Ok(())
                };
                apply(editor, tile, "Change the Heights", Some(NUMBERS), change);
            }
            let every = (f64::from(tile.spacing) * 100.0).round() / 100.0;
            let text = format!(
                "{0} × {0} heights, one every {every} m. The ground keeps its shape when these change; what is over them is cut off.",
                tile.points
            );
            sections::hint(ui, &text);
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let hint =
                    "A PNG with 16 bits or a RAW file from another program: black is the lowest, white the highest";
                if widgets::button(ui, icons::IMAGE, "Heights from a Picture…")
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.asking = Asking::new(ui.ctx(), For::Ground);
                }
            });
            let files = store::with(&tile.file, |map| map.file_names(&tile.name)).unwrap_or_default();
            let picture = files.first().map_or("", String::as_str);
            let text =
                format!("Other programs can open its heights too: {picture}. What they save there comes in here.");
            sections::hint(ui, &text);
        });
    }
}

/// A file as the terrain's own file calls it, as an asset; and back.
fn asset_of(tile: &Tile, name: &str) -> String {
    let path = maps::beside(std::path::Path::new(&tile.name), name);
    path.to_string_lossy().replace('\\', "/")
}

fn called_by(tile: &Tile, asset: &str) -> String {
    maps::called_from(std::path::Path::new(&tile.name), std::path::Path::new(asset))
}

/// One layer in the list; whether it was clicked.
fn layer_row(ui: &mut Ui, editor: &mut Editor, tile: &Tile, layer: &TerrainLayer, i: usize, chosen: bool) -> bool {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    let asset = asset_of(tile, &layer.texture);
    let title = crate::document::words(&title_of(&asset));
    let info = egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &title);
    response.widget_info(|| info.clone());
    let fill = match (chosen, response.hovered()) {
        (true, _) => t.selected,
        (_, true) => t.hover,
        _ => egui::Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    let room = Rect::from_min_size(rect.min + Vec2::new(10.0, 4.0), Vec2::splat(32.0));
    let picture = editor
        .project
        .as_ref()
        .and_then(|project| editor.thumbnails.get(ui.ctx(), project, &asset));
    ui.painter().rect_filled(room, CornerRadius::same(3), t.field);
    if let Some(picture) = picture {
        picture.paint(ui.painter(), room, t.text_dim);
    }
    let painter = ui.painter().with_clip_rect(rect.shrink(4.0).intersect(ui.clip_rect()));
    let color = if chosen { t.accent } else { t.text };
    let at = pos2(room.right() + 10.0, rect.center().y);
    let font = theme::regular(size::BODY);
    painter.text(at - Vec2::new(0.0, 8.0), Align2::LEFT_CENTER, title, font, color);
    let small = theme::regular(size::SMALL);
    painter.text(
        at + Vec2::new(0.0, 9.0),
        Align2::LEFT_CENTER,
        said(layer, i),
        small,
        t.text_faint,
    );
    response.on_hover_text(asset).clicked()
}

/// The name of a file without its folder and its ending, as words.
fn title_of(asset: &str) -> String {
    let name = asset.rsplit('/').next().unwrap_or(asset);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.replace(['_', '-'], " ")
}

/// Where a layer lies, in words.
fn said(layer: &TerrainLayer, i: usize) -> String {
    if i == 0 {
        return "wherever no other does".into();
    }
    let Some(rule) = layer.rule else {
        return "where it is painted".into();
    };
    let number = |v: f32| (f64::from(v) * 10.0).round() / 10.0;
    let mut parts = Vec::new();
    for (value, word, unit) in [
        (rule.min_slope, "steeper than", "°"),
        (rule.max_slope, "flatter than", "°"),
        (rule.min_height, "higher than", " m"),
        (rule.max_height, "lower than", " m"),
    ] {
        parts.extend(value.map(|value| format!("{word} {}{unit}", number(value))));
    }
    parts.join(", ")
}

/// A list of the project's pictures under `response`; the one picked.
fn images(ui: &Ui, editor: &mut Editor, response: &egui::Response) -> Option<String> {
    let mut names = editor.project.as_ref()?.of_kind(AssetKind::Image);
    let own = |name: &String| name.starts_with("shape:") || name.ends_with("-heights.png");
    names.retain(|name| !own(name));
    // Those that sound like ground first.
    let words = [
        "ground", "grass", "rock", "sand", "snow", "dirt", "terrain", "cliff", "path", "mud",
    ];
    names.sort_by_key(|name| {
        let name = name.to_lowercase();
        !words.iter().any(|word| name.contains(word))
    });
    let (project, thumbnails) = (editor.project.as_ref()?, &mut editor.thumbnails);
    let mut picture = |ui: &Ui, i: usize, room: Rect| {
        if let Some(picture) = thumbnails.get(ui.ctx(), project, &names[i]) {
            picture.paint(ui.painter(), room, theme(ui).text_dim);
        }
    };
    let picked = pick::list(
        ui,
        response,
        List {
            count: names.len(),
            now: None,
            name: &|i| names[i].rsplit('/').next().unwrap_or(&names[i]).to_string(),
            about: &|i| {
                names[i]
                    .rsplit_once('/')
                    .map_or_else(String::new, |(folder, _)| folder.to_string())
            },
            icon: Some(&mut picture),
        },
    );
    picked.map(|i| names[i].clone())
}

/// The field for the normal map; what was picked in it.
fn normal_row(ui: &mut Ui, editor: &mut Editor, tile: &Tile, layer: &TerrainLayer) -> Option<Option<String>> {
    let hint = "A picture of its bumps, for the light: a normal map. It can stay empty";
    row(ui, "Bumps", hint, |ui| {
        let title = layer
            .normal
            .as_deref()
            .map_or("None", |name| name.rsplit('/').next().unwrap_or(name));
        let wide = (ui.available_width() - 30.0).max(60.0);
        let button = egui::Button::new(title)
            .truncate()
            .min_size(Vec2::new(wide, space::ROW));
        let button = ui.add_sized([wide, space::ROW], button);
        let picked = images(ui, editor, &button).map(|name| Some(called_by(tile, &name)));
        if layer.normal.is_some() && widgets::icon_button(ui, icons::X, false, "Without").clicked() {
            return Some(None);
        }
        picked
    })
}

fn apply(
    editor: &mut Editor,
    tile: &Tile,
    label: &str,
    merge: Option<u64>,
    change: impl FnOnce(&mut TerrainMap) -> Result<(), String>,
) {
    let Some(level) = editor.level_mut() else { return };
    if let Err(why) = super::change(&mut level.doc, &tile.file, label, merge, change) {
        editor.toast(Weight::Error, why);
    }
}

fn add_layer(editor: &mut Editor, tile: &Tile, layers: &[TerrainLayer], asset: &str) {
    let mut all = layers.to_vec();
    all.push(TerrainLayer::new(called_by(tile, asset)));
    let kept: Vec<_> = (0..layers.len()).map(Some).chain([None]).collect();
    super::with(|land| (land.brush.layer, land.mode) = (layers.len(), Mode::Paint));
    apply(editor, tile, "Add a Layer", None, |map| {
        map.arrange_layers(all, &kept).map_err(|e| e.to_string())
    });
}

/// Has only the layers with these numbers, in this order.
fn arrange(editor: &mut Editor, tile: &Tile, label: &str, layers: &[TerrainLayer], order: &[usize]) {
    let all: Vec<_> = order.iter().map(|&i| layers[i].clone()).collect();
    let kept: Vec<_> = order.iter().copied().map(Some).collect();
    apply(editor, tile, label, None, |map| {
        map.arrange_layers(all, &kept).map_err(|e| e.to_string())
    });
}
