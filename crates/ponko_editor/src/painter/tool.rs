//! The tool that paints: what the buttons of the mouse and the keys do over
//! a tile map, and what is drawn there for it.

use std::collections::HashMap;

use eframe::egui::{self, Color32, CursorIcon, Event, Key, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2};
use ponko::prelude::*;
use ponko::tilemap::TileShape;

use super::sheet::Tiles as Drawn;
use super::{Mode, Painter, TILES, Target, areas, painted};
use crate::editor::Editor;
use crate::maps::cells::{self, Stamp};
use crate::maps::sets::Set;
use crate::maps::shape::Lay;
use crate::maps::{self, Layer, Map};
use crate::tools::{Tool, ToolDef, View};
use crate::{icons, overlay, placing, widgets};

inventory::submit! {
    ToolDef {
        id: TILES,
        name: "Paint Tiles",
        icon: icons::GRID_NINE,
        key: Key::Tab,
        order: 20,
        basic: false,
        make: || Box::new(Paint::default()),
    }
}

/// Steps of one stroke join into one.
const STROKE: u64 = 0x7469_6C65_7300_0001;

/// The most tiles that are drawn under the pointer.
const GHOSTS: usize = 4096;

#[derive(Default)]
struct Paint {
    drag: Option<Drag>,
    /// Where the right button went down.
    right: Option<IVec2>,
    /// Another for every stroke, for the dice.
    seed: u64,
    /// Only the cells under the pointer change, not the borders around.
    alone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// Cell after cell, from the first one on.
    Stroke {
        from: IVec2,
        last: IVec2,
        erase: bool,
    },
    /// A rectangle or a line, painted in the end.
    Shape {
        from: IVec2,
        line: bool,
        erase: bool,
    },
    /// Cells to select, or to add or take away.
    Area {
        from: IVec2,
        how: How,
    },
    Move {
        from: IVec2,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    New,
    Add,
    Take,
}

/// Where the painted layer is in the view.
struct Lie {
    origin: Vec2,
    lay: Lay,
}

impl Lie {
    fn of(view: &View, target: &Target, map: &Map, layer: Option<&Layer>) -> Self {
        let mut origin = target.at;
        if let Some(layer) = layer {
            let num = |key: &str| map.head[key].as_f64().unwrap_or(0.0) as f32;
            let from = target.at + vec2(num("parallaxoriginx"), num("parallaxoriginy"));
            origin += layer.offset + (view.camera.center - from) * (Vec2::ONE - layer.parallax);
        }
        Self { origin, lay: map.lay() }
    }

    fn is_square(&self) -> bool {
        self.lay.shape.is_square()
    }

    fn cell(&self, view: &View, at: Vec2) -> IVec2 {
        self.lay.cell_at(view.world_2d(at) - self.origin)
    }

    /// A place in the map on the screen.
    fn on(&self, view: &View, at: Vec2) -> Pos2 {
        view.on_screen(view.camera.to_view(self.origin + at, view.size()))
    }

    /// The box around the cells from `lo` to `hi` on the screen.
    fn rect(&self, view: &View, lo: IVec2, hi: IVec2) -> Rect {
        let [min, max] = self.lay.bounds(lo, hi);
        Rect::from_min_max(self.on(view, min), self.on(view, max))
    }

    fn outline(&self, view: &View, cell: IVec2) -> Vec<Pos2> {
        self.lay.outline(cell).map(|at| self.on(view, at)).collect()
    }

    /// The first and the last of the cells that may be in sight.
    fn seen(&self, view: &View) -> [IVec2; 2] {
        let size = view.size();
        if self.is_square() {
            return [self.cell(view, Vec2::ZERO), self.cell(view, size)];
        }
        let corners = [Vec2::ZERO, vec2(size.x, 0.0), size, vec2(0.0, size.y)].map(|at| self.cell(view, at));
        let lo = corners.into_iter().fold(IVec2::MAX, IVec2::min);
        let hi = corners.into_iter().fold(IVec2::MIN, IVec2::max);
        [lo - 1, hi + 1]
    }

    /// How wide a cell is on the screen.
    fn width(&self, view: &View) -> f32 {
        self.rect(view, IVec2::ZERO, IVec2::ZERO).width()
    }

    /// Where the picture of tile `gid` is in `cell`: it stands on the lower
    /// edge if it is larger.
    fn picture(&self, view: &View, sets: &[Set], cell: IVec2, gid: u32) -> Rect {
        let set = sets.iter().rfind(|set| set.first <= cells::tile(gid));
        let (corner, size) = (self.lay.corner(cell), self.lay.cell);
        let (min, max) = match set {
            Some(set) if set.json["tilerendersize"] != "grid" => {
                let num = |key: &str| set.json["tileoffset"][key].as_f64().unwrap_or(0.0) as f32;
                let mut tile = set.tile().as_vec2();
                if gid & cells::FLIP_D != 0 && !self.lay.hexagons() {
                    tile = vec2(tile.y, tile.x);
                }
                let min = corner + vec2(num("x"), size.y - tile.y + num("y"));
                (min, min + tile)
            }
            _ => (corner, corner + size),
        };
        Rect::from_min_max(self.on(view, min), self.on(view, max))
    }

    /// Fills the cells that `is` picks of `cells`, and draws a line around
    /// them.
    fn mark(
        &self,
        view: &View,
        cells: impl Iterator<Item = IVec2>,
        is: impl Fn(IVec2) -> bool,
        fill: Color32,
        line: Stroke,
    ) {
        let painter = view.painter();
        let mut mesh = egui::Mesh::default();
        let mut lines = Vec::new();
        for cell in cells {
            let corners = self.outline(view, cell);
            if fill != Color32::TRANSPARENT {
                let start = mesh.vertices.len() as u32;
                corners.iter().for_each(|at| mesh.colored_vertex(*at, fill));
                for i in 2..corners.len() as u32 {
                    mesh.add_triangle(start, start + i - 1, start + i);
                }
            }
            for (side, a) in corners.iter().enumerate() {
                if !is(self.lay.over(cell, side)) {
                    lines.push(Shape::line_segment([*a, corners[(side + 1) % corners.len()]], line));
                }
            }
        }
        painter.add(Shape::mesh(mesh));
        painter.extend(lines);
    }

    /// The same for all the cells from `lo` to `hi`.
    fn mark_area(&self, view: &View, [lo, hi]: [IVec2; 2], fill: Color32, line: Stroke) {
        if self.is_square() {
            let rect = self.rect(view, lo, hi);
            view.painter().rect(rect, 0.0, fill, line, StrokeKind::Inside);
            return;
        }
        let inside = |cell: IVec2| cell.cmpge(lo).all() && cell.cmple(hi).all();
        let count = (hi - lo + 1).as_i64vec2().element_product();
        if count <= GHOSTS as i64 {
            self.mark(view, cells::area(lo, hi), inside, fill, line);
            return;
        }
        // Of a large one the edge is enough.
        let edge = |cell: &IVec2| cell.cmpeq(lo).any() || cell.cmpeq(hi).any();
        let rows = [lo.y, hi.y]
            .into_iter()
            .flat_map(|y| (lo.x..=hi.x).map(move |x| ivec2(x, y)));
        let columns = [lo.x, hi.x]
            .into_iter()
            .flat_map(|x| (lo.y + 1..hi.y).map(move |y| ivec2(x, y)));
        self.mark(
            view,
            rows.chain(columns).filter(edge),
            inside,
            Color32::TRANSPARENT,
            line,
        );
    }

    /// The lines between the cells.
    fn grid(&self, view: &View, line: Stroke) {
        let (painter, [lo, hi]) = (view.painter(), self.seen(view));
        let width = self.width(view);
        match self.lay.shape {
            TileShape::Square if width >= 7.0 => {
                for x in lo.x..=hi.x + 1 {
                    let x = self.rect(view, ivec2(x, lo.y), ivec2(x, lo.y)).left();
                    painter.vline(x, view.rect.y_range(), line);
                }
                for y in lo.y..=hi.y + 1 {
                    let y = self.rect(view, ivec2(lo.x, y), ivec2(lo.x, y)).top();
                    painter.hline(view.rect.x_range(), y, line);
                }
            }
            TileShape::Hexagon { .. } if width >= 12.0 => {
                for cell in cells::area(lo, hi) {
                    // The other three are of those before it.
                    painter.add(Shape::line(self.outline(view, cell)[..4].to_vec(), line));
                }
            }
            TileShape::Isometric | TileShape::Staggered { .. } if width >= 10.0 => {
                // Straight lines both ways, wherever the cells begin.
                let shape = self.lay.shape;
                let size = view.size();
                let corners = [Vec2::ZERO, vec2(size.x, 0.0), size, vec2(0.0, size.y)];
                let corners = corners.map(|at| shape.straight(self.cell(view, at)));
                let lo = corners.into_iter().fold(IVec2::MAX, IVec2::min) - 1;
                let hi = corners.into_iter().fold(IVec2::MIN, IVec2::max) + 2;
                let top = |x: i32, y: i32| {
                    let corner = self.lay.corner(shape.bent(ivec2(x, y)));
                    self.on(view, corner + vec2(self.lay.cell.x * 0.5, 0.0))
                };
                for x in lo.x..=hi.x {
                    painter.line_segment([top(x, lo.y), top(x, hi.y)], line);
                }
                for y in lo.y..=hi.y {
                    painter.line_segment([top(lo.x, y), top(hi.x, y)], line);
                }
            }
            _ => {}
        }
    }
}

impl Tool for Paint {
    fn ui(&mut self, view: &mut View) {
        *view.hover = None;
        if view.active {
            super::with(|p| self.run(view, p));
        }
    }

    fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    fn cancel(&mut self, view: &mut View) {
        if matches!(self.drag.take(), Some(Drag::Stroke { .. })) {
            view.doc.cancel();
        } else {
            super::with(|p| {
                if p.marked.take().is_none() {
                    p.chosen.clear();
                }
            });
        }
        self.right = None;
    }

    fn keeps_escape(&self) -> bool {
        super::with(|p| !p.chosen.is_empty() || p.marked.is_some())
    }

    fn has_keys(&self) -> bool {
        true
    }

    fn takes_right(&self) -> bool {
        true
    }

    fn has_bar(&self) -> bool {
        true
    }

    fn bar(&mut self, ui: &mut Ui, _editor: &mut Editor) {
        super::with(|p| {
            for (mode, icon, name, key) in Mode::ALL {
                if widgets::icon_button(ui, icon, p.mode == mode, &format!("{name}   {key}")).clicked() {
                    p.mode = mode;
                }
            }
            overlay::line(ui);
            if p.mode == Mode::Select {
                let hint = "Select all equal tiles that touch, with a click   W";
                if widgets::icon_button(ui, icons::MAGIC_WAND, p.wand, hint).clicked() {
                    p.wand = !p.wand;
                }
                return;
            }
            for (icon, hint, key) in [
                (icons::FLIP_HORIZONTAL, "Flip Left to Right   X", Key::X),
                (icons::FLIP_VERTICAL, "Flip Top to Bottom   Y", Key::Y),
                (icons::ARROW_CLOCKWISE, "Turn   Z, and Shift+Z the other way", Key::Z),
            ] {
                if widgets::icon_button(ui, icon, false, hint).clicked() {
                    turn(p, key, false);
                }
            }
            let hint = "Any of the chosen tiles, whichever comes   D";
            if widgets::icon_button(ui, icons::DICE_FIVE, p.dice, hint).clicked() {
                p.dice = !p.dice;
            }
        });
    }
}

/// Flips or turns the tiles in hand.
fn turn(p: &mut Painter, key: Key, back: bool) {
    if p.hexagons {
        p.stamp = match key {
            Key::X => p.stamp.hexagons_flipped(cells::FLIP_X),
            Key::Y => p.stamp.hexagons_flipped(cells::FLIP_Y),
            _ => p.stamp.hexagons_turned(!back),
        };
        return;
    }
    p.stamp = match key {
        Key::X => p.stamp.flipped_x(),
        Key::Y => p.stamp.flipped_y(),
        _ => p.stamp.turned(!back),
    };
}

/// What one frame works with.
struct At<'a> {
    target: &'a Target,
    lie: Lie,
    layer: Option<Layer>,
    /// The cell under the pointer.
    cell: Option<IVec2>,
    now: f64,
}

impl Paint {
    fn run(&mut self, view: &mut View, p: &mut Painter) {
        let Some(target) = p.target(view.doc, view.selection, view.stage) else {
            p.over = None;
            placing::note(view, "Add a tilemap first: right-click, Add, Tilemap", true);
            return;
        };
        if target.name.is_empty() {
            p.over = None;
            placing::note(view, "Choose a picture with tiles in the Tiles panel", true);
            return;
        }
        let map = match maps::get(&target.file) {
            Ok(map) => map,
            Err(why) => {
                placing::note(view, &format!("{} can't be read: {why}", target.name), false);
                return;
            }
        };
        view.stage.focus_on(Some(p.focus(&target, &map)));
        let layer = p.layer(&target.file, &map);
        let lie = Lie::of(view, &target, &map, layer.as_ref());
        p.hexagons = lie.lay.hexagons();
        let cell = view.pointer().map(|at| lie.cell(view, at));
        let here = view.response.contains_pointer() || self.drag.is_some() || self.right.is_some();
        p.over = cell.filter(|_| here);
        let at = At {
            target: &target,
            lie,
            layer,
            cell: p.over,
            now: view.ui.input(|i| i.time),
        };
        let paints = maps::can_paint(&target.name);
        // Changing a map copies the cells somebody else still holds.
        drop(map);
        if view.keys {
            self.keys(view, p, &at, paints);
        }
        self.wheel(view, p, &at);
        if paints {
            self.left(view, p, &at);
        } else if view.response.clicked() {
            let text = "This map is only shown. The Tiles panel makes a copy that can be painted";
            p.say(at.now, text);
        }
        self.right(view, p, &at);
        self.draw(view, p, &at);
    }

    /// The layer to paint; says why there is none.
    fn open(p: &mut Painter, at: &At) -> Option<u32> {
        let Some(layer) = &at.layer else {
            p.say(at.now, "Add a layer first, in the Tiles panel");
            return None;
        };
        let file = &at.target.file;
        if p.is_locked(file, layer.id) || p.is_hidden(file, layer.id) {
            let how = if p.is_locked(file, layer.id) {
                "locked"
            } else {
                "hidden"
            };
            p.say(
                at.now,
                format!("{} is {how}: change that in the Tiles panel", layer.name),
            );
            return None;
        }
        Some(layer.id)
    }

    fn left(&mut self, view: &mut View, p: &mut Painter, at: &At) {
        let Some(cell) = at.cell else { return };
        let (held, pressed, down) = view
            .ui
            .input(|i| (i.modifiers, i.pointer.primary_pressed(), i.pointer.primary_down()));
        if pressed && self.drag.is_none() && view.response.is_pointer_button_down_on() {
            self.press(view, p, at, cell, held);
        }
        if let Some(Drag::Stroke { from, last, erase }) = self.drag
            && last != cell
            && let Some(layer) = at.layer.as_ref().map(|layer| layer.id)
        {
            let way = at.lie.lay.line(last, cell).into_iter().skip(1);
            self.stroke(view, p, at, layer, way.collect(), from, erase);
            self.drag = Some(Drag::Stroke {
                from,
                last: cell,
                erase,
            });
        }
        if !down && let Some(drag) = self.drag.take() {
            self.release(view, p, at, cell, drag, held);
        }
    }

    fn press(&mut self, view: &mut View, p: &mut Painter, at: &At, cell: IVec2, held: egui::Modifiers) {
        self.seed = self.seed.wrapping_add(1);
        self.alone = held.command && !held.shift;
        let erase = p.mode == Mode::Eraser;
        if p.mode == Mode::Select && !(held.command && held.shift) {
            let how = match (held.shift, held.alt) {
                (_, true) => How::Take,
                (true, _) => How::Add,
                _ => How::New,
            };
            if how == How::New && p.chosen.contains(&cell) && !p.wand {
                self.drag = Self::open(p, at).map(|_| Drag::Move { from: cell });
            } else if p.wand {
                select(p, how, equal(view, p, at, cell).0);
            } else {
                self.drag = Some(Drag::Area { from: cell, how });
            }
            return;
        }
        let Some(layer) = Self::open(p, at) else { return };
        if !erase && p.stamp.is_empty() && p.terrain.is_none() {
            p.say(
                at.now,
                "Choose tiles in the Tiles panel, or pick some here with the right button",
            );
            return;
        }
        if p.terrain.is_some() && at.lie.lay.hexagons() {
            p.say(
                at.now,
                "Terrains choose tiles with four sides. Hexagons are painted one by one",
            );
            return;
        }
        let shape = |line| {
            Some(Drag::Shape {
                from: cell,
                line,
                erase,
            })
        };
        if held.command && held.shift || p.mode == Mode::Rectangle {
            self.drag = shape(false);
        } else if p.mode == Mode::Line {
            self.drag = shape(true);
        } else if p.mode == Mode::Fill {
            self.fill(view, p, at, layer, cell);
        } else {
            let from = p.last.filter(|_| held.shift).unwrap_or(cell);
            let origin = if from == cell { cell } else { from };
            self.stroke(view, p, at, layer, at.lie.lay.line(from, cell), origin, erase);
            self.drag = Some(Drag::Stroke {
                from: origin,
                last: cell,
                erase,
            });
        }
    }

    /// Paints with the tiles in hand at each of `way`, as one step with the
    /// rest of the stroke.
    #[allow(clippy::too_many_arguments)]
    fn stroke(&self, view: &mut View, p: &mut Painter, at: &At, layer: u32, way: Vec<IVec2>, from: IVec2, erase: bool) {
        let size = if p.dice || erase { IVec2::ONE } else { p.stamp.size };
        let first = |cell: IVec2| first_of(&at.lie.lay, cell, size);
        let corner = first(from);
        let under = way
            .iter()
            .flat_map(|&cell| cells::area(first(cell), first(cell) + size - 1));
        self.put(view, p, at, layer, under, corner, erase, true);
        p.last = way.last().copied().or(p.last);
    }

    /// Gives `under` the tiles in hand, which begin at `corner`.
    #[allow(clippy::too_many_arguments)]
    fn put(
        &self,
        view: &mut View,
        p: &mut Painter,
        at: &At,
        layer: u32,
        under: impl Iterator<Item = IVec2>,
        corner: IVec2,
        erase: bool,
        merge: bool,
    ) {
        let file = &at.target.file;
        let Ok(map) = maps::get(file) else { return };
        let sets = maps::sets(&map, file);
        let under: Vec<IVec2> = under.collect();
        let ground = p.grounded(&map, &sets, layer, &under, erase, self.alone);
        let mut bad = false;
        if let Some(list) = &ground {
            let unfit = p.unfit.entry((file.clone(), layer)).or_default();
            for (cell, gid, fits) in list {
                bad |= !fits;
                if *fits {
                    unfit.remove(cell);
                } else {
                    unfit.insert(*cell, *gid);
                }
            }
        }
        let past = |cell: &IVec2| !map.is_infinite() && map.grids.get(&layer).is_some_and(|grid| !grid.contains(*cell));
        let past = ground.is_some() && under.iter().any(past);
        let ground = ground.map(|list| list.into_iter().map(|(cell, gid, _)| (cell, gid)).collect::<Vec<_>>());
        let tiles = under.into_iter().filter(|_| ground.is_none()).filter_map(|cell| {
            let gid = if erase {
                0
            } else {
                p.tile_for(cell, corner, &sets, self.seed)
            };
            // A hole in a stamp leaves what is there.
            (erase || gid != 0).then_some((cell, gid))
        });
        let (change, lost) = painted(&map, file, layer, tiles.chain(ground.iter().flatten().copied()));
        drop(map);
        if bad {
            p.say(
                at.now,
                "Some borders have no tile that fits. The terrain's page shows which",
            );
        }
        if lost || past {
            let text = "The map ends here. It can be made to grow in the Tiles panel";
            p.say(at.now, text);
        }
        let Some(change) = change else { return };
        let label = if erase { "Erase Tiles" } else { "Paint Tiles" };
        let edit = |tx: &mut crate::document::Tx| super::put(tx, change);
        if merge {
            view.doc.edit_merged(label, STROKE, edit);
        } else {
            view.doc.edit(label, edit);
        }
        view.ui.ctx().request_repaint();
    }

    fn release(&self, view: &mut View, p: &mut Painter, at: &At, cell: IVec2, drag: Drag, held: egui::Modifiers) {
        match drag {
            Drag::Stroke { .. } => view.doc.seal(),
            Drag::Shape { from, line, erase } => {
                let Some(layer) = Self::open(p, at) else { return };
                if line {
                    self.put(
                        view,
                        p,
                        at,
                        layer,
                        at.lie.lay.line(from, cell).into_iter(),
                        from,
                        erase,
                        false,
                    );
                } else {
                    let [lo, _] = cells::corners(from, cell);
                    let lo = at.lie.lay.even(lo);
                    self.put(view, p, at, layer, areas::between(from, cell), lo, erase, false);
                }
                p.last = Some(cell);
            }
            Drag::Area { from, how } => {
                if from == cell && how == How::New && !view.response.dragged() && p.chosen.len() > 1 {
                    // A click beside what is selected lets go of it.
                    p.chosen.clear();
                } else {
                    select(p, how, areas::between(from, cell).collect());
                }
            }
            Drag::Move { from } => {
                if let Some(layer) = Self::open(p, at).filter(|_| from != cell) {
                    p.move_chosen(view.doc, at.target, layer, [from, cell], held.alt);
                    view.ui.ctx().request_repaint();
                }
            }
        }
    }

    fn fill(&self, view: &mut View, p: &mut Painter, at: &At, layer: u32, cell: IVec2) {
        let (cells, open) = if p.chosen.contains(&cell) {
            (p.chosen.iter().copied().collect(), false)
        } else {
            equal(view, p, at, cell)
        };
        let corner = at
            .lie
            .lay
            .even(cells.iter().copied().reduce(IVec2::min).unwrap_or(cell));
        self.put(view, p, at, layer, cells.into_iter(), corner, false, false);
        if open {
            p.say(
                at.now,
                "Filled as far as the map goes and the view shows: there was no edge",
            );
        }
    }

    /// Picks tiles: one with a click, an area with a drag.
    fn right(&mut self, view: &View, p: &mut Painter, at: &At) {
        let (pressed, down) = view
            .ui
            .input(|i| (i.pointer.secondary_pressed(), i.pointer.secondary_down()));
        let Some(cell) = at.cell else { return };
        if pressed && view.response.is_pointer_button_down_on() && self.drag.is_none() {
            self.right = Some(cell);
        }
        if down {
            return;
        }
        let Some(from) = self.right.take() else { return };
        let Ok(map) = maps::get(&at.target.file) else { return };
        let own = at.layer.as_ref().and_then(|layer| map.grids.get(&layer.id));
        let stamp = if from == cell {
            let own = own.map_or(0, |grid| grid.get(cell));
            // Of the others what is seen: the highest.
            let mut seen = map.layers();
            seen.retain(|layer| layer.visible && !p.is_hidden(&at.target.file, layer.id));
            let other = || {
                let mut under = seen.iter().rev().filter_map(|layer| map.grids.get(&layer.id));
                under.find_map(|grid| Some(grid.get(cell)).filter(|gid| *gid != 0))
            };
            Stamp::one(if own == 0 { other().unwrap_or(0) } else { own })
        } else {
            let [lo, hi] = cells::corners(from, cell);
            let even = at.lie.lay.even(lo);
            own.map(|grid| {
                let mut part = grid.part(even, hi);
                // What wasn't picked, only added for the rows to fit.
                let wide = part.size.x;
                for (i, gid) in part.cells.iter_mut().enumerate() {
                    let cell = even + ivec2(i as i32 % wide, i as i32 / wide);
                    if cell.cmplt(lo).any() {
                        *gid = 0;
                    }
                }
                part
            })
            .unwrap_or_default()
        };
        if stamp.is_empty() {
            p.say(at.now, "There is no tile here to pick");
        } else {
            p.take(stamp);
        }
    }

    /// With Alt the wheel goes through the layers.
    fn wheel(&self, view: &View, p: &mut Painter, at: &At) {
        if !view.response.contains_pointer() || self.is_busy() {
            return;
        }
        let up = view.ui.input(|i| {
            if !i.modifiers.alt {
                return 0.0;
            }
            let by = |event: &Event| match event {
                Event::MouseWheel { delta, .. } => Some(delta.y + delta.x),
                _ => None,
            };
            i.events.iter().filter_map(by).sum::<f32>()
        });
        if up == 0.0 {
            return;
        }
        let Ok(map) = maps::get(&at.target.file) else { return };
        if let Some(name) = p.step_layer(&at.target.file, &map, up > 0.0) {
            p.say(at.now, name);
        }
    }

    fn keys(&mut self, view: &mut View, p: &mut Painter, at: &At, paints: bool) {
        let asked = std::mem::take(&mut p.asked).into_iter().map(|key| {
            let plain = key == Key::Delete;
            (
                key,
                if plain {
                    egui::Modifiers::NONE
                } else {
                    egui::Modifiers::COMMAND
                },
            )
        });
        let mut pressed: Vec<_> = asked.collect();
        view.ui.input_mut(|i| {
            i.events.retain(|event| match event {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    pressed.push((*key, *modifiers));
                    true
                }
                Event::Copy => {
                    pressed.push((Key::C, egui::Modifiers::COMMAND));
                    false
                }
                Event::Cut => {
                    pressed.push((Key::X, egui::Modifiers::COMMAND));
                    false
                }
                Event::Paste(_) => {
                    pressed.push((Key::V, egui::Modifiers::COMMAND));
                    false
                }
                _ => true,
            });
        });
        for (key, held) in pressed {
            if held.command {
                self.command(view, p, at, paints, key);
                continue;
            }
            if let Some((mode, ..)) = Mode::ALL
                .iter()
                .find(|(.., letter)| Key::from_name(letter) == Some(key))
            {
                p.mode = *mode;
                continue;
            }
            match key {
                Key::X | Key::Y | Key::Z => turn(p, key, held.shift),
                Key::D => p.dice = !p.dice,
                Key::H => p.bright = !p.bright,
                Key::W => {
                    p.wand = p.mode != Mode::Select || !p.wand;
                    p.mode = Mode::Select;
                }
                Key::Delete | Key::Backspace if paints => {
                    if let Some(layer) = Self::open(p, at).filter(|_| !p.chosen.is_empty()) {
                        p.clear_chosen(view.doc, at.target, layer);
                    }
                }
                key => {
                    if let Some((stamp, ground)) = digit(key).and_then(|key| p.kept.get(&key).cloned()) {
                        p.take(stamp);
                        p.terrain = ground;
                    }
                }
            }
        }
    }

    fn command(&self, view: &mut View, p: &mut Painter, at: &At, paints: bool, key: Key) {
        let layer = at.layer.as_ref().map(|layer| layer.id);
        match (key, layer) {
            (Key::A, Some(layer)) => {
                let Ok(map) = maps::get(&at.target.file) else { return };
                if let Some(grid) = map.grids.get(&layer) {
                    p.chosen = grid.tiles().map(|(cell, _)| cell).collect();
                    p.mode = Mode::Select;
                }
            }
            (Key::C | Key::X, Some(layer)) => {
                if p.chosen.is_empty() {
                    p.say(at.now, "Select cells to copy first, with S");
                } else if !p.copy(at.target, layer) {
                    p.say(at.now, "There are no tiles in what is selected");
                } else if key == Key::X && paints && Self::open(p, at).is_some() {
                    p.clear_chosen(view.doc, at.target, layer);
                }
            }
            (Key::V, _) if paints => {
                if !p.paste(view.doc, at.target) {
                    p.say(at.now, "No tiles were copied yet");
                }
            }
            _ => {
                if let Some(key) = digit(key).filter(|_| !p.stamp.is_empty()) {
                    p.kept.insert(key, (p.stamp.clone(), p.terrain));
                    p.say(at.now, format!("Kept: {key} takes these tiles in hand again"));
                }
            }
        }
    }

    fn draw(&self, view: &mut View, p: &mut Painter, at: &At) {
        let Ok(map) = maps::get(&at.target.file) else { return };
        let (t, lie, painter) = (view.theme, &at.lie, view.painter());
        let [lo, hi] = lie.seen(view);
        if !map.is_infinite() {
            let line = Stroke::new(1.5, t.accent.gamma_multiply(0.7));
            if lie.is_square() || lie.width(view) < 3.0 {
                let edge = lie.rect(view, IVec2::ZERO, map.size() - 1);
                painter.rect_stroke(edge, 0.0, line, StrokeKind::Outside);
            } else {
                let all = [IVec2::ZERO, map.size() - 1];
                lie.mark_area(view, all, Color32::TRANSPARENT, line);
            }
        }
        lie.grid(view, Stroke::new(1.0, t.grid.gamma_multiply(0.3)));
        let by = match self.drag {
            Some(Drag::Move { from }) => [from, at.cell.unwrap_or(from)],
            _ => [IVec2::ZERO; 2],
        };
        self.draw_chosen(view, p, lie, by, [lo, hi]);
        let sets = maps::sets(&map, &at.target.file);
        self.draw_unfit(view, p, at, &map, [lo, hi]);
        self.draw_ghost(view, p, at, &map, &sets, by);
        if let Some((text, until)) = &p.note {
            if at.now < *until {
                placing::note(view, text, true);
                view.ui.ctx().request_repaint_after_secs(0.2);
            } else {
                p.note = None;
            }
        }
        if at.cell.is_some() && view.response.hovered() {
            view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
    }

    /// The selected cells, as far from where they are as it is from the first
    /// cell of `by` to the other.
    fn draw_chosen(&self, view: &View, p: &Painter, lie: &Lie, by: [IVec2; 2], [lo, hi]: [IVec2; 2]) {
        let (t, painter) = (view.theme, view.painter());
        let to = |cell: IVec2| lie.lay.moved(cell, by);
        let mut list: Vec<IVec2> = p.chosen.iter().copied().collect();
        list.retain(|&cell| to(cell).cmpge(lo).all() && to(cell).cmple(hi).all());
        if list.is_empty() {
            return;
        }
        let line = Stroke::new(1.5, t.accent);
        let copies = view.ui.input(|i| i.modifiers.alt);
        if lie.width(view) < 3.0 {
            let [a, b] = [
                list.iter().copied().reduce(IVec2::min),
                list.iter().copied().reduce(IVec2::max),
            ];
            let rect = lie.rect(view, to(a.unwrap_or(lo)), to(b.unwrap_or(hi)));
            painter.rect(rect, 0.0, t.accent.gamma_multiply(0.14), line, StrokeKind::Inside);
            return;
        }
        if !lie.is_square() {
            if by[0] != by[1] && !copies {
                // They won't be here any more.
                let gone = t.view_2d.gamma_multiply(0.75);
                lie.mark(view, list.iter().copied(), |_| true, gone, line);
            }
            let back = [by[1], by[0]];
            let is = |cell| p.chosen.contains(&lie.lay.moved(cell, back));
            lie.mark(view, list.into_iter().map(to), is, t.accent.gamma_multiply(0.16), line);
            return;
        }
        let by = by[1] - by[0];
        let mut fill = egui::Mesh::default();
        for cell in list {
            let rect = lie.rect(view, cell + by, cell + by);
            if by != IVec2::ZERO && !copies {
                // They won't be here any more.
                fill.add_colored_rect(lie.rect(view, cell, cell), t.view_2d.gamma_multiply(0.75));
            }
            fill.add_colored_rect(rect, t.accent.gamma_multiply(0.16));
            for (side, a, b) in [
                (IVec2::NEG_Y, rect.left_top(), rect.right_top()),
                (IVec2::Y, rect.left_bottom(), rect.right_bottom()),
                (IVec2::NEG_X, rect.left_top(), rect.left_bottom()),
                (IVec2::X, rect.right_top(), rect.right_bottom()),
            ] {
                if !p.chosen.contains(&(cell + side)) {
                    painter.line_segment([a, b], line);
                }
            }
        }
        painter.add(Shape::mesh(fill));
    }

    /// Marks the cells whose terrain has no tile for its border.
    fn draw_unfit(&self, view: &View, p: &mut Painter, at: &At, map: &Map, [lo, hi]: [IVec2; 2]) {
        let Some(layer) = &at.layer else { return };
        let Some(unfit) = p.unfit.get_mut(&(at.target.file.clone(), layer.id)) else {
            return;
        };
        let Some(grid) = map.grids.get(&layer.id) else { return };
        // Undone or painted over meanwhile.
        unfit.retain(|cell, gid| grid.get(*cell) == *gid);
        let painter = view.painter();
        for cell in unfit
            .keys()
            .filter(|cell| cell.cmpge(lo).all() && cell.cmple(hi).all())
            .take(GHOSTS)
        {
            let mut rect = at.lie.rect(view, *cell, *cell);
            if !at.lie.is_square() {
                // Inside of the cell, not in a corner of its box.
                rect = Rect::from_center_size(rect.center(), rect.size() * 0.5);
            }
            super::terrain::unfit(&painter, &view.theme, rect);
        }
    }

    /// The tiles that a click would leave.
    fn draw_ghost(&self, view: &View, p: &Painter, at: &At, map: &Map, sets: &[Set], by: [IVec2; 2]) {
        let Some(cell) = at.cell else { return };
        let (t, painter, lie) = (view.theme, view.painter(), &at.lie);
        let mut tiles: HashMap<IVec2, u32> = HashMap::new();
        let box_of = cells::corners;
        let mut around = None;
        let mut color = t.accent;
        if let Some(from) = self.right {
            around = Some(box_of(from, cell));
            color = t.guide;
        } else {
            match self.drag {
                Some(Drag::Shape { from, line, erase }) => {
                    let [lo, _] = cells::corners(from, cell);
                    let lo = lie.lay.even(lo);
                    if line {
                        for cell in lie.lay.line(from, cell) {
                            let gid = if erase {
                                0
                            } else {
                                p.tile_for(cell, from, sets, self.seed)
                            };
                            tiles.insert(cell, gid);
                        }
                    } else {
                        let cells = areas::between(from, cell).take(GHOSTS).filter(|_| !erase);
                        tiles.extend(cells.map(|cell| (cell, p.tile_for(cell, lo, sets, self.seed))));
                        around = Some(box_of(from, cell));
                    }
                    if erase {
                        color = t.error;
                    }
                }
                Some(Drag::Area { from, .. }) => around = Some(box_of(from, cell)),
                Some(Drag::Move { .. }) => {
                    let layer = at.layer.as_ref().and_then(|layer| map.grids.get(&layer.id));
                    if let Some(grid) = layer {
                        let chosen = p.chosen.iter().take(GHOSTS);
                        tiles.extend(chosen.map(|&cell| (lie.lay.moved(cell, by), grid.get(cell))));
                    }
                }
                Some(Drag::Stroke { .. }) | None => match p.mode {
                    Mode::Select => {}
                    Mode::Eraser => {
                        around = Some([cell, cell]);
                        color = t.error;
                    }
                    Mode::Fill | Mode::Brush | Mode::Rectangle | Mode::Line => {
                        let single = p.mode != Mode::Brush || p.dice;
                        let size = if single {
                            IVec2::ONE
                        } else {
                            p.stamp.size.max(IVec2::ONE)
                        };
                        let lo = first_of(&lie.lay, cell, size);
                        // While painting, what is painted is there already.
                        if self.drag.is_none() {
                            let under = cells::area(lo, lo + size - 1).take(GHOSTS);
                            // What dice will do isn't known before.
                            let tile = |cell: IVec2| match p.dice {
                                true => p.tile_for(cell, lo, sets, self.seed + 1),
                                false => p.stamp.repeated(cell - lo),
                            };
                            tiles.extend(under.map(|cell| (cell, tile(cell))));
                        }
                        around = Some([lo, lo + size - 1]);
                    }
                },
            }
        }
        let moves = matches!(self.drag, Some(Drag::Move { .. }));
        if let Some(layer) = at
            .layer
            .as_ref()
            .filter(|_| p.terrain.is_some() && !moves && !tiles.is_empty())
        {
            let cells: Vec<IVec2> = tiles.keys().copied().collect();
            let alone = view.ui.input(|i| i.modifiers.command && !i.modifiers.shift);
            if let Some(list) = p.grounded(map, sets, layer.id, &cells, false, alone) {
                tiles = list.into_iter().map(|(cell, gid, _)| (cell, gid)).collect();
            }
        }
        let mut drawn = Drawn::new(view.ui.ctx(), sets);
        // Those further down cover what is behind them.
        let mut tiles: Vec<(IVec2, u32)> = tiles.into_iter().filter(|(_, gid)| *gid != 0).collect();
        let place = |cell: IVec2| (lie.lay.corner(cell).y, cell.x);
        tiles.sort_by(|a, b| place(a.0).partial_cmp(&place(b.0)).unwrap_or(std::cmp::Ordering::Equal));
        for (cell, gid) in tiles {
            let at = lie.picture(view, sets, cell, gid);
            drawn.add_lying(gid, at, Color32::from_white_alpha(190), lie.lay.hexagons());
        }
        drawn.paint(&painter);
        if let Some([lo, hi]) = around {
            let (rect, size) = (lie.rect(view, lo, hi), hi - lo + 1);
            lie.mark_area(view, [lo, hi], color.gamma_multiply(0.1), Stroke::new(1.5, color));
            if size != IVec2::ONE && (self.drag.is_some() || self.right.is_some()) {
                let text = format!("{} × {}", size.x, size.y);
                let place = view.local(pos2(rect.right(), rect.bottom()));
                crate::tools::readout(view, place, &text, None);
            }
        }
    }
}

/// The first of `size` cells around `cell`.
fn first_of(lay: &Lay, cell: IVec2, size: IVec2) -> IVec2 {
    let first = cell - size / 2;
    if size == IVec2::ONE { first } else { lay.even(first) }
}

/// The number key `key` is.
fn digit(key: Key) -> Option<u8> {
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    keys.iter().position(|k| *k == key).map(|at| at as u8 + 1)
}

fn select(p: &mut Painter, how: How, cells: Vec<IVec2>) {
    match how {
        How::New => p.chosen = cells.into_iter().collect(),
        How::Add => p.chosen.extend(cells),
        How::Take => {
            for cell in &cells {
                p.chosen.remove(cell);
            }
        }
    }
}

/// The cells with the same tile that are joined to `cell`, and whether
/// nothing ends them. A map without an edge counts as far as it is painted
/// or seen.
fn equal(view: &View, _p: &Painter, at: &At, cell: IVec2) -> (Vec<IVec2>, bool) {
    let Ok(map) = maps::get(&at.target.file) else {
        return (Vec::new(), false);
    };
    let Some(grid) = at.layer.as_ref().and_then(|layer| map.grids.get(&layer.id)) else {
        return (Vec::new(), false);
    };
    let (lo, hi) = if map.is_infinite() {
        let [a, b] = at.lie.seen(view);
        grid.used().map_or((a, b), |[lo, hi]| (lo.min(a), hi.max(b)))
    } else {
        (IVec2::ZERO, map.size() - 1)
    };
    let gid = grid.get(cell);
    let (cells, reached) = cells::joined(at.lie.lay.shape, cell, [lo, hi], |cell| grid.get(cell) == gid);
    (cells, reached && map.is_infinite() && gid == 0)
}
