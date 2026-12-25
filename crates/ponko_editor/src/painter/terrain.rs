//! Terrains in the Tiles panel: the list to paint with, and the page where
//! their borders are marked on the tiles.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2};
use ponko::prelude::{IVec2, ivec2};
use ponko::tilemap::{TerrainCell, TerrainKind, TerrainMarks, TerrainSet};
use serde_json::Value;

use super::sheet::Tiles as Drawn;
use super::{Ground, decor, panel, start, tile::row};
use crate::editor::Editor;
use crate::maps::cells::Stamp;
use crate::maps::sets::Set;
use crate::maps::{block, look, terrain};
use crate::panels::sections;
use crate::theme::{self, size, theme};
use crate::{icons, live, widgets};

/// Marks of one stroke, and a name that is typed, join.
const MARK: u64 = 0x7469_6C65_7300_0004;
const NAME: u64 = 0x7469_6C65_7300_0005;

/// The field to try a terrain in, in cells.
const FIELD: IVec2 = ivec2(11, 7);

#[derive(Default)]
pub struct Terrains {
    /// Where the pointer was in the picture while marking.
    last: Option<egui::Pos2>,
    /// The tiles whose marks the drag has changed.
    stroke: HashSet<u32>,
    /// What was painted in the field.
    tried: HashMap<IVec2, u8>,
    /// The terrain that was tried last.
    trying: Option<Ground>,
    /// The name of a new one is to be typed.
    named: bool,
    /// What is missing in a state of a tileset's set.
    missing: Option<(Arc<Value>, usize, Rc<Vec<TerrainMarks>>)>,
    /// What came of looking at the picture or of a drag, and the state of the
    /// tileset it is about.
    said: Option<(String, Option<Arc<Value>>)>,
}

/// The color of a terrain on the tiles.
pub fn color(set: &TerrainSet, mark: u8) -> Color32 {
    let terrain = usize::from(mark).checked_sub(1).and_then(|at| set.terrains.get(at));
    terrain.map_or(Color32::TRANSPARENT, |terrain| {
        let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color32::from_rgb(part(terrain.color.r), part(terrain.color.g), part(terrain.color.b))
    })
}

/// Where place `i` of [`TerrainMarks::around`] is in a tile at `rect`, or
/// its middle.
fn zone(kind: TerrainKind, rect: Rect, i: Option<usize>) -> Option<Rect> {
    let cut = if kind == TerrainKind::Corners {
        [0.0, 0.5, 0.5, 1.0]
    } else {
        [0.0, 0.3, 0.7, 1.0]
    };
    let by = match i {
        None if kind == TerrainKind::Corners => return None,
        None => IVec2::ZERO,
        Some(i) if (i % 2 == 1) == (kind == TerrainKind::Edges) && kind != TerrainKind::Both => return None,
        Some(i) => TerrainMarks::PLACES[i],
    };
    let part = |by: i32| {
        let at = (by + 1) as usize;
        cut[at]..=cut[at + 1]
    };
    let (x, y) = (part(by.x), part(by.y));
    Some(Rect::from_min_max(
        rect.lerp_inside(Vec2::new(*x.start(), *y.start())),
        rect.lerp_inside(Vec2::new(*x.end(), *y.end())),
    ))
}

/// Which place of a tile a point in it is at; `Some(None)` is the middle.
fn place_at(kind: TerrainKind, rect: Rect, at: egui::Pos2) -> Option<Option<usize>> {
    let part = (at - rect.min) / rect.size();
    if !(0.0..1.0).contains(&part.x) || !(0.0..1.0).contains(&part.y) {
        return None;
    }
    let of = |v: f32, lo: f32, hi: f32| i32::from(v >= hi) - i32::from(v < lo);
    let mut by = match kind {
        TerrainKind::Corners => ivec2(of(part.x, 0.5, 0.5), of(part.y, 0.5, 0.5)),
        _ => ivec2(of(part.x, 0.3, 0.7), of(part.y, 0.3, 0.7)),
    };
    if kind == TerrainKind::Edges && by.x != 0 && by.y != 0 {
        // The nearer side.
        let far = (part - Vec2::splat(0.5)).abs();
        if far.x > far.y { by.y = 0 } else { by.x = 0 }
    }
    Some(TerrainMarks::PLACES.iter().position(|place| *place == by))
}

/// Draws what is marked on a tile over `rect`.
fn draw_marks(painter: &egui::Painter, set: &TerrainSet, marks: &TerrainMarks, rect: Rect, strong: f32) {
    let zones = (0..8).map(|i| (Some(i), marks.around[i])).chain([(None, marks.middle)]);
    for (i, mark) in zones.filter(|(_, mark)| *mark != 0 && *mark != u8::MAX) {
        if let Some(zone) = zone(set.kind, rect, i) {
            painter.rect_filled(zone, 0.0, color(set, mark).gamma_multiply(strong));
        }
    }
}

/// Changes the terrain sets of a tileset, as a step.
fn edit(editor: &mut Editor, set: &Set, label: &str, merge: Option<u64>, with: impl FnOnce(&mut Value)) {
    let (Some(change), Some(level)) = (set.change(with), editor.level_mut()) else {
        return;
    };
    match merge {
        Some(key) => level.doc.edit_merged(label, key, |tx| tx.map(change)),
        None => level.doc.edit(label, |tx| tx.map(change)),
    }
}

fn take(set: &Set, ground: Ground) {
    let terrains = terrain::of(set);
    let shown = terrains.get(ground.set).and_then(|of| {
        let own = of.terrains.get(usize::from(ground.terrain) - 1)?;
        own.tile
            .or_else(|| Some(*of.tiles.iter().find(|(_, marks)| marks.middle == ground.terrain)?.0))
    });
    let stamp = shown.map_or_else(Stamp::default, |id| Stamp::one(set.first + id));
    super::with(|p| p.take_ground(ground, stamp));
}

/// Has the tiles of `ground` marked in the picture, or lets it be one to
/// choose from again.
fn set_marked(ground: Option<Ground>) {
    super::with(|p| p.marked = ground);
}

impl Terrains {
    /// The one that is marked, if it is of `set`.
    fn of(&self, set: &Set) -> Option<(Ground, Rc<Vec<TerrainSet>>)> {
        let ground = super::with(|p| p.marked).filter(|ground| ground.tileset == set.index)?;
        let sets = terrain::of(set);
        let there = sets.get(ground.set)?.terrains.len() >= usize::from(ground.terrain);
        there.then_some((ground, sets))
    }

    pub fn is_marking(&self, set: &Set) -> bool {
        self.of(set).is_some()
    }

    /// All terrains there are, and a new one for `set`.
    pub fn list(&mut self, ui: &mut Ui, editor: &mut Editor, sets: &[Set], set: &Set, chosen: &[u32]) {
        let now = super::with(|p| p.terrain);
        let margin = egui::Margin::symmetric(6, 0);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| self.chips(ui, editor, sets, set, chosen, now));
        });
        ui.add_space(6.0);
    }

    fn chips(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        sets: &[Set],
        set: &Set,
        chosen: &[u32],
        now: Option<Ground>,
    ) {
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        for tileset in sets {
            for (at, of) in terrain::of(tileset).iter().enumerate() {
                for (n, own) in of.terrains.iter().enumerate() {
                    let ground = Ground {
                        tileset: tileset.index,
                        set: at,
                        terrain: n as u8 + 1,
                    };
                    let on = now == Some(ground);
                    let tile = own.tile.map(|id| tileset.first + id);
                    let response = decor::chip(ui, sets, on, &own.name, tile);
                    if response.clicked() {
                        take(tileset, ground);
                        if super::with(|p| p.marked.is_some()) {
                            set_marked(Some(ground));
                        }
                    }
                    if response.double_clicked() {
                        set_marked(Some(ground));
                    }
                    response
                        .on_hover_text("Paint with it: borders come by themselves")
                        .context_menu(|ui| {
                            if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Mark Its Tiles", None, tileset.is_ours())
                                .clicked()
                            {
                                take(tileset, ground);
                                set_marked(Some(ground));
                            }
                            if widgets::menu_item(ui, icons::TRASH, "Remove", None, tileset.is_ours()).clicked() {
                                set_marked(None);
                                super::with(|p| p.terrain = None);
                                edit(editor, tileset, "Remove Terrain", None, |json| {
                                    terrain::remove(json, ground.set, ground.terrain);
                                });
                            }
                        });
                }
            }
        }
        let marking = self.is_marking(set);
        if set.is_ours() {
            if let Some(ground) = now.filter(|ground| ground.tileset == set.index && !marking)
                && widgets::icon_button(ui, icons::PENCIL_SIMPLE, false, "Mark its tiles").clicked()
            {
                set_marked(Some(ground));
            }
            let hint = "Grass, walls or roads whose borders come by themselves. Choose their tiles first, or have all looked at";
            if widgets::button(ui, icons::PLUS, "New Terrain")
                .on_hover_text(hint)
                .clicked()
            {
                self.add(editor, set, chosen);
            }
            if marking {
                return;
            }
            let places: Vec<IVec2> = chosen.iter().map(|&id| set.at(id)).collect();
            if let Some(from) = block::is_one(&places).and_then(|at| set.id_at(at))
                && set.spacing() == 0
            {
                let hint = "Makes a picture with all 47 tiles of these two by three, as RPG Maker does while it paints";
                if widgets::button(ui, icons::PLUS, "From an RPG Maker Block")
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.block(editor, set, from);
                }
            }
        }
    }

    /// Makes a terrain of the tiles that were chosen, or of all that no
    /// terrain has yet.
    fn add(&mut self, editor: &mut Editor, set: &Set, chosen: &[u32]) {
        let at = terrain::of(set).len();
        let seen = see(set, chosen);
        edit(editor, set, "New Terrain", None, |json| {
            if seen.is_empty() {
                let name = terrain::free_name(&TerrainSet::from_tiled(json), "Terrain");
                terrain::add(json, &name, TerrainKind::Both);
            }
            for seen in &seen {
                add_seen(json, seen);
            }
        });
        let ground = Ground {
            tileset: set.index,
            set: at,
            terrain: 1,
        };
        self.said = Some((said(&seen), None));
        set_marked(Some(ground));
        self.named = true;
        self.tried.clear();
        take(&set.now(), ground);
    }

    /// Makes one of a block of RPG Maker's.
    fn block(&mut self, editor: &mut Editor, set: &Set, from: u32) {
        let Some(target) = panel::target(editor) else { return };
        if let Err(why) = start::add_block(editor, &target, set, from) {
            editor.toast(crate::log::Level::Warn, format!("No terrain was made: {why}"));
            return;
        }
        let sets = crate::maps::get(&target.file).map(|map| crate::maps::sets(&map, &target.file));
        if let Some(set) = sets.ok().and_then(|mut sets| sets.pop()) {
            let ground = Ground {
                tileset: set.index,
                set: 0,
                terrain: 1,
            };
            take(&set, ground);
        }
    }

    /// The page of the terrain that is marked.
    pub fn page(&mut self, ui: &mut Ui, editor: &mut Editor, sets: &[Set], set: &Set, chosen: &[u32]) {
        let Some((ground, all)) = self.of(set) else { return };
        let of = &all[ground.set];
        let own = &of.terrains[usize::from(ground.terrain) - 1];
        let t = theme(ui);
        row(ui, "Name", |ui| {
            let mut name = own.name.clone();
            let field = ui.add(TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
            if std::mem::take(&mut self.named) {
                field.request_focus();
                widgets::go_to(ui, &field, &name);
            }
            if field.changed() {
                edit(editor, set, "Rename Terrain", Some(NAME), |json| {
                    terrain::rename(json, ground.set, ground.terrain, &name);
                });
            }
        });
        // The others of its set, which it blends into.
        row(ui, "Mark", |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (n, other) in of.terrains.iter().enumerate() {
                let mark = n as u8 + 1;
                let on = mark == ground.terrain;
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                ui.painter().rect_filled(rect.shrink(3.0), 3.0, color(of, mark));
                if on || response.hovered() {
                    let line = Stroke::new(1.5, if on { t.accent } else { t.line });
                    ui.painter().rect_stroke(rect, 4.0, line, StrokeKind::Inside);
                }
                if response.on_hover_text(&other.name).clicked() {
                    let ground = Ground {
                        terrain: mark,
                        ..ground
                    };
                    set_marked(Some(ground));
                    take(set, ground);
                }
            }
            let hint = "Another ground that this one goes over into, like sand beside grass";
            if widgets::icon_button(ui, icons::PLUS, false, hint).clicked() {
                let name = terrain::free_name(&all, "Terrain");
                edit(editor, set, "New Terrain", None, |json| {
                    terrain::add_terrain(json, ground.set, &name);
                });
                set_marked(Some(Ground {
                    terrain: of.terrains.len() as u8 + 1,
                    ..ground
                }));
                self.named = true;
            }
        });
        sections::hint(ui, MARKING);
        ui.add_space(6.0);
        if self.trying.replace(ground) != Some(ground) {
            self.tried.clear();
        }
        self.field(ui, sets, set, of, ground.terrain);
        self.lacks(ui, set, of, ground.set);
        row(ui, "Joins At", |ui| {
            let names: Vec<(String, String)> = terrain::KINDS
                .iter()
                .map(|k| (k.2.to_string(), k.3.to_string()))
                .collect();
            let now = terrain::KINDS.iter().position(|k| k.0 == of.kind);
            if let Some(at) = sections::chips(ui, now, &names) {
                edit(editor, set, "Change Terrain", None, |json| {
                    terrain::set_kind(json, ground.set, terrain::KINDS[at].0);
                });
            }
        });
        let mut goes_on = of.goes_on;
        row(ui, "Map's Edge", |ui| {
            let hint = "Without a border at the edge of the map";
            if ui
                .checkbox(&mut goes_on, "It goes on there")
                .on_hover_text(hint)
                .changed()
            {
                edit(editor, set, "Change Terrain", None, |json| {
                    terrain::set_edge(json, ground.set, goes_on)
                });
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let hint = "Compares the borders of the tiles. Choose some first to have only these looked at";
            if widgets::button(ui, icons::MAGIC_WAND, "Guess from the Picture")
                .on_hover_text(hint)
                .clicked()
            {
                let seen = see(set, chosen);
                self.said = Some((said(&seen), None));
                if let Some((first, more)) = seen.split_first() {
                    self.put(editor, set, ground, first, more);
                }
            }
            let usual = terrain::usual(chosen.len());
            if !usual.is_empty() {
                let more = widgets::icon_button(ui, icons::GRID_FOUR, false, "The chosen tiles are in a usual order");
                egui::Popup::menu(&more).show(|ui| {
                    for (name, kind, marks) in usual {
                        if widgets::menu_item(ui, icons::GRID_FOUR, name, None, true).clicked() {
                            let mut chosen = chosen.to_vec();
                            chosen.sort_unstable();
                            let marks = chosen.into_iter().zip(marks).collect();
                            let names = Vec::new();
                            self.put(editor, set, ground, &look::Seen { kind, marks, names }, &[]);
                        }
                    }
                });
            }
        });
    }

    /// Marks what was seen as terrain `ground`; `more` get terrains of their
    /// own.
    fn put(&mut self, editor: &mut Editor, set: &Set, ground: Ground, seen: &look::Seen, more: &[look::Seen]) {
        edit(editor, set, "Mark Tiles", None, |json| {
            let count = json["wangsets"][ground.set]["colors"].as_array().map_or(0, Vec::len);
            let mut own = vec![0, ground.terrain];
            own.extend((1..=count as u8).filter(|n| *n != ground.terrain));
            while own.len() <= seen.names.len() {
                own.push(terrain::add_terrain(json, ground.set, seen.names[own.len() - 1]));
            }
            let to = |mark: u8| own.get(usize::from(mark)).copied().unwrap_or(0);
            let mut marks = terrain::marks(json, ground.set);
            marks.retain(|id, _| !more.iter().any(|seen| seen.marks.contains_key(id)));
            for (id, own) in &seen.marks {
                let (middle, around) = (to(own.middle), own.around.map(to));
                marks.insert(*id, TerrainMarks { middle, around });
            }
            json["wangsets"][ground.set]["type"] = terrain::KINDS
                .iter()
                .find(|k| k.0 == seen.kind)
                .map_or("mixed", |k| k.1)
                .into();
            terrain::set_marks(json, ground.set, &marks);
            for seen in more {
                add_seen(json, seen);
            }
        });
    }

    /// Above the picture while it is marked: says so, and leads out.
    pub fn bar(&mut self, ui: &mut Ui, set: &Set) {
        let Some((ground, all)) = self.of(set) else {
            // One that was just made is there in the next frame.
            if super::with(|p| p.marked.is_none()) {
                self.said = None;
            }
            return;
        };
        let of = &all[ground.set];
        let t = theme(ui);
        let margin = egui::Margin::symmetric(8, 4);
        egui::Frame::new().fill(t.selected).inner_margin(margin).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().rect_filled(dot, 3.0, color(of, ground.terrain));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hint = "Choose tiles to paint with again   Escape";
                    if widgets::button(ui, icons::CHECK, "Done").on_hover_text(hint).clicked() {
                        set_marked(None);
                    }
                    let name = &of.terrains[usize::from(ground.terrain) - 1].name;
                    let text = RichText::new(format!("Marking the tiles of {name}")).color(t.text);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(text).truncate());
                    });
                });
            });
        });
        // Another step, or an undone one: it isn't so any more.
        self.said = self
            .said
            .take()
            .filter(|(_, of)| of.as_ref().is_none_or(|of| Arc::ptr_eq(of, &set.json)));
        if let Some((said, of)) = &mut self.said {
            of.get_or_insert_with(|| set.json.clone());
            ui.add_space(4.0);
            sections::note(ui, icons::INFO, t.text_dim, said);
        }
        ui.add_space(4.0);
    }

    /// A small map to try the terrain in.
    fn field(&mut self, ui: &mut Ui, sets: &[Set], set: &Set, of: &TerrainSet, own: u8) {
        if self.tried.is_empty() {
            let shape = [
                "...........",
                ".####..###.",
                ".#####.#.#.",
                ".##.##.###.",
                ".#####.....",
                "...######..",
                "...........",
            ];
            for (y, row) in shape.iter().enumerate() {
                for (x, _) in row.bytes().enumerate().filter(|(_, c)| *c == b'#') {
                    self.tried.insert(ivec2(x as i32, y as i32), own);
                }
            }
        }
        let wide = ((ui.available_width() - 16.0) / FIELD.x as f32)
            .clamp(8.0, 32.0)
            .floor();
        let aspect = set.tile().y as f32 / set.tile().x as f32;
        let cell = Vec2::new(wide, (wide * aspect).max(4.0));
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let room = Vec2::new(cell.x * FIELD.x as f32, cell.y * FIELD.y as f32);
            let (rect, response) = ui.allocate_exact_size(room, Sense::click_and_drag());
            crate::fields::color::checkers(ui, rect);
            let (left, right) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
            if let Some(at) = response.interact_pointer_pos().filter(|_| left || right) {
                let at = (at - rect.min) / cell;
                let at = ivec2(at.x.floor() as i32, at.y.floor() as i32);
                if at.cmpge(IVec2::ZERO).all() && at.cmplt(FIELD).all() {
                    self.tried.insert(at, if left { own } else { 0 });
                }
            }
            let mut map: HashMap<IVec2, (u32, u8)> = HashMap::new();
            let mut bad = Vec::new();
            let mut paint = |cells: &[IVec2], terrain: u8| {
                let changes = of.paint(cells, terrain, false, |at| match map.get(&at) {
                    Some((id, flip)) => TerrainCell::Tile(*id, *flip),
                    None => TerrainCell::Empty,
                });
                for change in changes {
                    bad.retain(|cell| *cell != change.cell);
                    if !change.fits {
                        bad.push(change.cell);
                    }
                    match change.tile {
                        Some(tile) => map.insert(change.cell, tile),
                        None => map.remove(&change.cell),
                    };
                }
            };
            // Grounds that blend need something to do it with.
            let other = (1..=of.terrains.len() as u8).find(|n| *n != own);
            if let Some(other) = other.filter(|_| of.kind == TerrainKind::Corners) {
                let all: Vec<IVec2> = crate::maps::cells::area(IVec2::splat(-1), FIELD).collect();
                paint(&all, other);
            }
            for terrain in 1..=of.terrains.len() as u8 {
                let cells: Vec<IVec2> = self
                    .tried
                    .iter()
                    .filter(|(_, t)| **t == terrain)
                    .map(|(at, _)| *at)
                    .collect();
                if !cells.is_empty() {
                    paint(&cells, terrain);
                }
            }
            let place = |at: IVec2| {
                let from = rect.min + Vec2::new(at.x as f32 * cell.x, at.y as f32 * cell.y);
                Rect::from_min_size(from, cell)
            };
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let mut drawn = Drawn::new(ui.ctx(), sets);
            for (at, (id, flip)) in &map {
                drawn.add((set.first + id) | super::map_flips(*flip), place(*at), Color32::WHITE);
            }
            drawn.paint(&painter);
            for at in bad {
                unfit(&painter, &theme(ui), place(at));
            }
            response.on_hover_text("Try it: paint here, and take away with the right button");
        });
        ui.add_space(6.0);
    }

    /// The tiles that would be needed and aren't marked.
    fn lacks(&mut self, ui: &mut Ui, set: &Set, of: &TerrainSet, at: usize) {
        let t = theme(ui);
        let known = self
            .missing
            .as_ref()
            .filter(|(json, set_at, _)| Arc::ptr_eq(json, &set.json) && *set_at == at);
        let missing = known.map(|(.., missing)| missing.clone()).unwrap_or_else(|| {
            let missing = Rc::new(of.missing());
            self.missing = Some((set.json.clone(), at, missing.clone()));
            missing
        });
        if of.tiles.is_empty() {
            return;
        }
        if missing.is_empty() {
            sections::note(ui, icons::CHECK, t.ok, "No tile is missing.");
            return;
        }
        let text = match missing.len() {
            1 => "One tile is missing:".to_string(),
            n => format!("{n} tiles are missing. The nearest ones stand in for them:"),
        };
        sections::note(ui, icons::WARNING, t.warn, &text);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(5.0);
            ui.add_space(8.0);
            for marks in missing.iter().take(24) {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, t.field);
                draw_marks(ui.painter(), of, marks, rect, 1.0);
                ui.painter()
                    .rect_stroke(rect, 0.0, Stroke::new(1.0, t.line), StrokeKind::Outside);
                response.on_hover_text(terrain::named(of, marks));
            }
            if missing.len() > 24 {
                ui.label(
                    RichText::new(format!("and {} more", missing.len() - 24))
                        .size(size::SMALL)
                        .color(t.text_faint),
                );
            }
        });
        ui.add_space(6.0);
    }

    /// Shows the marks on the tiles of the sheet, and changes them.
    pub fn mark(&mut self, ui: &Ui, editor: &mut Editor, set: &Set, response: &egui::Response, tiles: &[(u32, Rect)]) {
        let Some((ground, all)) = self.of(set) else { return };
        let of = &all[ground.set];
        let under = |at| tiles.iter().copied().find(|(_, rect)| rect.contains(at));
        for &(id, rect) in tiles {
            if let Some(marks) = of.tiles.get(&id) {
                draw_marks(ui.painter(), of, marks, rect, 0.6);
                let line = Stroke::new(1.0, Color32::from_black_alpha(150));
                ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Middle);
            }
        }
        let pointer = response.hover_pos().or(response.interact_pointer_pos());
        let (left, right, held) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down(), i.modifiers));
        let hot = pointer.and_then(|at| {
            let (_, rect) = under(at)?;
            Some((rect, place_at(of.kind, rect, at)?))
        });
        if let Some((tile, zone_at)) = hot {
            let rect = if held.shift {
                Some(tile)
            } else {
                zone(of.kind, tile, zone_at)
            };
            if let Some(rect) = rect {
                let line = Stroke::new(1.5, theme(ui).text);
                ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside);
            }
        }
        let marks_now = (left && response.is_pointer_button_down_on()) || (right && response.contains_pointer());
        let Some(to) = pointer.filter(|_| marks_now) else {
            if self.last.take().is_some()
                && let Some(level) = editor.level_mut()
            {
                level.doc.seal();
                let name = &of.terrains[usize::from(ground.terrain) - 1].name;
                self.said = match std::mem::take(&mut self.stroke).len() {
                    0 | 1 => None,
                    n => Some((
                        format!("That drag changed the marks of {n} tiles, for {name}. Undo takes it back."),
                        None,
                    )),
                };
            }
            return;
        };
        let from = self.last.replace(to).unwrap_or(to);
        let value = if left && !held.alt { ground.terrain } else { 0 };
        let mut marks = of.tiles.clone();
        // A quick drag leaves no gaps.
        let steps = ((to - from).length() / 3.0).ceil().clamp(1.0, 400.0) as usize;
        for step in 1..=steps {
            let at = from + (to - from) * (step as f32 / steps as f32);
            let Some((id, tile)) = under(at) else { continue };
            let Some(zone_at) = place_at(of.kind, tile, at) else {
                continue;
            };
            let own = marks.entry(id).or_default();
            let derived = own.middle == of.kind.middle(&own.around);
            if held.shift {
                for i in (0..8).filter(|&i| zone(of.kind, tile, Some(i)).is_some()) {
                    own.around[i] = value;
                }
                own.middle = value;
            } else if let Some(i) = zone_at {
                own.around[i] = value;
                if derived || own.middle == 0 {
                    own.middle = of.kind.middle(&own.around);
                }
            } else {
                own.middle = value;
            }
        }
        marks.retain(|_, marks| *marks != TerrainMarks::default());
        if marks != of.tiles {
            let other = |id: &&u32| marks.get(id) != of.tiles.get(id);
            self.stroke.extend(marks.keys().chain(of.tiles.keys()).filter(other));
            edit(editor, set, "Mark Tiles", Some(MARK), |json| {
                terrain::set_marks(json, ground.set, &marks);
            });
        }
    }
}

const MARKING: &str = "Paint in the picture above where this ground is on each tile, up to the border it goes on over. \
                       The right button takes marks away, Shift marks a whole tile.";

/// A mark on a cell whose tile doesn't fit.
pub fn unfit(painter: &egui::Painter, t: &theme::Theme, rect: Rect) {
    let side = (rect.width() * 0.35).clamp(4.0, 12.0);
    let corner = rect.right_top();
    let points = vec![corner, corner - Vec2::new(side, 0.0), corner + Vec2::new(0.0, side)];
    painter.add(egui::Shape::convex_polygon(points, t.warn, Stroke::NONE));
}

/// Adds the terrain that was seen, with those it goes over into.
fn add_seen(json: &mut Value, seen: &look::Seen) {
    let name = |json: &Value, name: &str| terrain::free_name(&TerrainSet::from_tiled(json), name);
    let first = name(json, seen.names.first().unwrap_or(&"Terrain"));
    let at = terrain::add(json, &first, seen.kind);
    for word in seen.names.iter().skip(1) {
        let name = name(json, word);
        terrain::add_terrain(json, at, &name);
    }
    terrain::set_marks(json, at, &seen.marks);
}

/// Looks at the picture of a tileset.
fn see(set: &Set, chosen: &[u32]) -> Vec<look::Seen> {
    let read = |file: std::path::PathBuf| image::load_from_memory(&live::read(&file).ok()?).ok();
    let Some(picture) = set.image().and_then(read) else {
        return Vec::new();
    };
    let ids: Vec<u32> = if chosen.len() > 4 {
        chosen.to_vec()
    } else {
        let marked: Vec<u32> = terrain::of(set)
            .iter()
            .flat_map(|set| set.tiles.keys().copied())
            .collect();
        (0..set.count()).filter(|id| !marked.contains(id)).take(256).collect()
    };
    look::guess(&picture.to_rgba8(), set, &ids)
}

fn said(seen: &[look::Seen]) -> String {
    match seen {
        [] => "The borders weren't clear from the picture. Choose just the tiles of one ground and guess again, or mark them yourself.".into(),
        [seen] if seen.is_double() => format!(
            "Saw {} tiles, with nearly every border twice. If they are two grounds, undo, choose the tiles of one and make a terrain of these.",
            seen.marks.len()
        ),
        [seen] => {
            let kind = match seen.kind {
                TerrainKind::Corners => "that blend at their corners",
                TerrainKind::Edges => "that join at their sides",
                TerrainKind::Both => "with sides and corners",
            };
            format!("Saw {} tiles {kind}. Look below whether it is right.", seen.marks.len())
        }
        all => {
            let list: Vec<String> = all
                .iter()
                .map(|seen| format!("{} ({} tiles)", seen.names.first().unwrap_or(&"Terrain"), seen.marks.len()))
                .collect();
            format!("Saw {} grounds with borders of their own: {}. Each is a terrain now.", all.len(), list.join(", "))
        }
    }
}
