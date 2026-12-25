//! The tool that builds with blocks in the view.

use eframe::egui::{Color32, CursorIcon, Key, Mesh, Stroke, Ui};
use ponko::blocks::{Block, BlockMap};
use ponko::prelude::*;

use super::plan::{self, Put};
use super::{BLOCKS, Builder, Mode, Target};
use crate::editor::Editor;
use crate::tools::gizmo::Ray;
use crate::tools::{self, Tool, ToolDef, View, pick};
use crate::{icons, overlay, placing, widgets};

inventory::submit! {
    ToolDef {
        id: BLOCKS,
        name: "Build with Blocks",
        icon: icons::WALL,
        key: Key::B,
        order: 21,
        basic: false,
        make: || Box::new(Build::default()),
    }
}

/// Steps of one stroke join into one.
const STROKE: u64 = 0x626C_6F63_6B73_0001;
/// The most blocks that are drawn under the pointer before they are built.
const GHOSTS: usize = 150;
/// How far the grid goes around the pointer, in cells.
const AROUND: i32 = 7;

/// What the pointer means: a cell, and the flat on which the drag goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Aim {
    cell: IVec3,
    /// How high that is, in the map.
    height: f32,
    /// From a point there to one in the cell.
    shift: Vec3,
    /// It is about what is there: to take it away, or to change it.
    itself: Option<bool>,
    /// The wall of it that is pointed at, as a turn.
    side: Option<i32>,
}

#[derive(Debug, Clone, PartialEq)]
enum Drag {
    Stroke { from: Aim, last: IVec3, erase: bool },
    Area { from: Aim, erase: bool },
}

#[derive(Default)]
struct Build {
    drag: Option<Drag>,
}

/// The pointer's ray in the map's own space, and what it meets there.
struct Look {
    ray: Ray,
    met: Option<(Vec3, Vec3)>,
}

impl Look {
    fn at(view: &View, target: &Target, at: Vec2) -> Self {
        let ray = view.ray(at);
        let matrix = target.at.matrix();
        let back = matrix.inverse();
        let body = target.id.and_then(|id| view.stage.spot(id)?.body.as_ref());
        let hit = body.and_then(|body| body.shape.hit(&body.at, ray.from, ray.dir));
        let met = hit.map(|hit| {
            let normal = matrix.transpose().transform_vector3(hit.normal);
            (
                back.transform_point3(ray.at(hit.distance)),
                normal.normalize_or(Vec3::Y),
            )
        });
        Self {
            ray: Ray::new(back.transform_point3(ray.from), back.transform_vector3(ray.dir)),
            met,
        }
    }

    /// Where it goes through the flat at `height`.
    fn on(&self, height: f32) -> Option<Vec3> {
        self.ray.plane(Vec3::Y * height, Vec3::Y)
    }

    /// The block or floor itself that is under the pointer.
    fn itself(&self, map: &BlockMap) -> Option<Aim> {
        let (point, normal) = self.met?;
        let (floor, cell) = plan::met(map, point, normal)?;
        let inside = point - normal * 0.01 * map.cell_size().min_element();
        let mut shift = inside - point;
        // A floor lies under its cell.
        shift.y = 0.0;
        Some(Aim {
            cell,
            height: point.y,
            shift,
            itself: Some(floor),
            side: plan::side_at(map, cell, inside).filter(|_| !floor),
        })
    }

    /// The cell to build in: on the level, or on what stands there.
    fn free(&self, map: &BlockMap, b: &Builder) -> Option<Aim> {
        let size = map.cell_size();
        let up = self.met.and_then(|(point, normal)| plan::stands_on(map, point, normal));
        let level = up.filter(|up| *up > b.level && !b.cut).unwrap_or(b.level);
        let height = level as f32 * size.y;
        let point = self.on(height)?;
        // Far away it would be anywhere.
        let far = point.distance(self.ray.from) > 400.0 * size.max_element();
        let mut cell = map.cell_at(point);
        cell.y = level;
        (!far).then_some(Aim {
            cell,
            height,
            shift: Vec3::ZERO,
            itself: None,
            side: None,
        })
    }
}

impl Aim {
    /// The cell a drag from here has come to.
    fn drag_to(&self, map: &BlockMap, look: &Look) -> IVec3 {
        let Some(point) = look.on(self.height) else {
            return self.cell;
        };
        let mut cell = map.cell_at(point + self.shift);
        cell.y = self.cell.y;
        // One that goes to the horizon has an end.
        let most = IVec3::splat(200);
        cell.clamp(self.cell - most, self.cell + most)
    }
}

/// The cells on the way from `a` to `b`, without the first.
fn way(a: IVec3, b: IVec3) -> impl Iterator<Item = IVec3> {
    let by = b - a;
    let steps = by.abs().max_element();
    (1..=steps).map(move |i| a + (by.as_vec3() * i as f32 / steps as f32).round().as_ivec3())
}

fn held(view: &View) -> (bool, bool) {
    view.ui.input(|i| (i.modifiers.command, i.modifiers.shift))
}

impl Build {
    /// What the pointer at `at` means before a button is pressed.
    fn aim(view: &View, b: &Builder, target: &Target, look: &Look) -> Option<Aim> {
        let map = &target.map;
        let (command, shift) = held(view);
        let itself = look.itself(map);
        if b.mode == Mode::Eraser || command {
            return itself.or_else(|| look.free(map, b));
        }
        if b.mode == Mode::Room {
            return look.free(map, b);
        }
        let there = itself.filter(|aim| aim.itself == Some(false));
        let there = there.and_then(|aim| Some((aim, map.get(aim.cell)?)));
        // A door goes into the wall that is pointed at.
        let name = b.block.name();
        let corner = |old: &Block, aim: &Aim| aim.side.is_some() && name != "wall" && !plan::is_wall(old.name());
        let swaps = |old: &Block, aim: &Aim| {
            plan::is_wall(name) && old.name() != name && (plan::is_wall(old.name()) || corner(old, aim))
        };
        if let Some((aim, _)) = there.filter(|(aim, old)| swaps(old, aim) || shift && !plan::is_floor(name)) {
            return Some(aim);
        }
        look.free(map, b)
    }

    /// What building at `cell` changes.
    fn puts(b: &Builder, map: &BlockMap, aim: &Aim, cell: IVec3, erase: bool) -> Vec<Put> {
        if erase {
            // An empty cell loses its floor.
            let floor = aim.itself.unwrap_or_else(|| map.get(cell).is_none());
            return vec![Put {
                floor,
                cell,
                block: None,
            }];
        }
        let old = map.get(cell);
        if aim.itself == Some(false) && plan::is_wall(b.block.name()) {
            // Only along the wall, and the way that stands. Of a corner the
            // side that is pointed at.
            let corner = old.as_ref().is_some_and(|old| !plan::is_wall(old.name()));
            if let Some(side) = aim.side.filter(|_| corner && cell == aim.cell) {
                return plan::one(map, cell, &Block::new(b.block.name()).turned(side));
            }
            let old = old.filter(|old| plan::is_wall(old.name()));
            return old
                .map(|old| Put {
                    floor: false,
                    cell,
                    block: Some(Block::new(b.block.name()).turned(i32::from(old.turns()))),
                })
                .into_iter()
                .collect();
        }
        plan::one(map, cell, &b.block)
    }

    /// What a drag from `from` to `to` changes once it ends.
    fn area(b: &Builder, map: &BlockMap, from: &Aim, to: IVec3, erase: bool) -> Vec<Put> {
        if b.mode == Mode::Room {
            return plan::room(map, from.cell, to);
        }
        let floor = if erase {
            from.itself.unwrap_or(false)
        } else {
            plan::is_floor(b.block.name())
        };
        plan::rectangle(map, floor, from.cell, to, (!erase).then_some(&b.block))
    }

    /// Builds; `joins` makes it a part of the stroke.
    fn put(view: &mut View, target: &Target, label: &str, joins: bool, puts: &[Put]) {
        let mut map = (*target.map).clone();
        if !plan::build(&mut map, puts) {
            return;
        }
        let edit = |tx: &mut crate::document::Tx| super::change(tx, target, &map);
        let id = if joins {
            view.doc.edit_merged(label, STROKE, edit)
        } else {
            view.doc.edit(label, edit)
        };
        view.selection.set([id]);
        view.ui.ctx().request_repaint();
    }

    fn press(&mut self, view: &mut View, b: &mut Builder, target: &Target, aim: Aim) {
        let (command, _) = held(view);
        let erase = command || b.mode == Mode::Eraser;
        match b.mode {
            Mode::Rectangle | Mode::Room => {
                let erase = command && b.mode == Mode::Rectangle;
                self.drag = Some(Drag::Area { from: aim, erase });
            }
            Mode::Fill => {
                let puts = Self::filled(b, target, &aim, erase);
                Self::put(view, target, if erase { "Erase Blocks" } else { "Fill" }, false, &puts);
            }
            Mode::Brush | Mode::Eraser => {
                let puts = Self::puts(b, &target.map, &aim, aim.cell, erase);
                Self::put(view, target, Self::label(erase), true, &puts);
                self.drag = Some(Drag::Stroke {
                    from: aim,
                    last: aim.cell,
                    erase,
                });
            }
        }
    }

    fn label(erase: bool) -> &'static str {
        if erase { "Erase Blocks" } else { "Build Blocks" }
    }

    /// What filling at `aim` changes; nothing where nothing ends it.
    fn filled(b: &Builder, target: &Target, aim: &Aim, erase: bool) -> Vec<Put> {
        let floor = aim.itself.unwrap_or_else(|| plan::is_floor(b.block.name()));
        let cells = plan::alike(&target.map, floor, aim.cell).unwrap_or_default();
        let put = |cell| Put {
            floor,
            cell,
            block: (!erase).then(|| b.block.clone()),
        };
        cells.into_iter().map(put).collect()
    }

    fn keys(view: &View, b: &mut Builder) {
        let turned = i32::from(b.block.turns());
        view.ui.input(|i| {
            if !view.keys || i.modifiers.command || i.modifiers.alt || i.pointer.secondary_down() {
                return;
            }
            let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5];
            for (key, (mode, ..)) in digits.into_iter().zip(Mode::ALL) {
                if i.key_pressed(key) {
                    b.mode = mode;
                }
            }
            if i.key_pressed(Key::R) {
                b.turn(if i.modifiers.shift { turned - 1 } else { turned + 1 });
            }
            if i.key_pressed(Key::E) || i.key_pressed(Key::PageUp) {
                b.level += 1;
            }
            if i.key_pressed(Key::Q) || i.key_pressed(Key::PageDown) {
                b.level -= 1;
            }
            if i.key_pressed(Key::H) {
                b.cut = !b.cut;
            }
        });
    }

    /// Goes on with what is under the pointer.
    fn pick(b: &mut Builder, target: &Target, look: &Look) {
        let Some(aim) = look.itself(&target.map) else { return };
        let floor = aim.itself == Some(true);
        if let Some(block) = plan::there(&target.map, floor, aim.cell) {
            b.block = block;
            b.level = aim.cell.y;
            if matches!(b.mode, Mode::Eraser | Mode::Room) {
                b.mode = Mode::Brush;
            }
        }
    }
}

impl Tool for Build {
    fn ui(&mut self, view: &mut View) {
        *view.hover = None;
        if view.active && view.is_solid() {
            super::with(|b| self.run(view, b));
        }
    }

    fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    fn cancel(&mut self, view: &mut View) {
        if matches!(self.drag.take(), Some(Drag::Stroke { .. })) {
            view.doc.take_back(STROKE);
        }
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
        super::with(|b| {
            for (mode, icon, name, key) in Mode::ALL {
                if widgets::icon_button(ui, icon, b.mode == mode, &format!("{name}   {key}")).clicked() {
                    b.mode = mode;
                }
            }
            overlay::line(ui);
            let hint = "Turn   R, and Shift+R the other way";
            if widgets::icon_button(ui, icons::ARROW_COUNTER_CLOCKWISE, false, hint).clicked() {
                b.turn(i32::from(b.block.turns()) + 1);
            }
            overlay::line(ui);
            if widgets::icon_button(ui, icons::CARET_DOWN, false, "One level down   Q").clicked() {
                b.level -= 1;
            }
            let text = format!("Level {}", b.level);
            let hint = "The level that is built on. On top of a block it is the next one by itself";
            if overlay::word_button(ui, &text, b.level != 0)
                .on_hover_text(hint)
                .clicked()
            {
                b.level = 0;
            }
            if widgets::icon_button(ui, icons::CARET_UP, false, "One level up   E").clicked() {
                b.level += 1;
            }
            let hint = "Hide what is over this level, to see inside   H";
            if widgets::icon_button(ui, icons::EYE_SLASH, b.cut, hint).clicked() {
                b.cut = !b.cut;
            }
        });
    }
}

impl Build {
    fn run(&mut self, view: &mut View, b: &mut Builder) {
        let target = match b.target(view.doc, view.selection) {
            Ok(target) => target,
            Err(why) => {
                placing::note(view, &format!("These blocks can't be read: {why}"), false);
                return;
            }
        };
        if self.drag.is_none() {
            Self::keys(view, b);
        }
        view.stage
            .cut_blocks(target.id.filter(|_| b.cut).map(|id| (id, b.level)));
        b.over = None;
        let Some(at) = view.pointer() else { return };
        let look = Look::at(view, &target, at);
        // Held, the button is for looking around.
        if self.drag.is_none() && view.response.secondary_clicked() {
            Self::pick(b, &target, &look);
        }
        if self.drag.is_none() && !view.response.contains_pointer() {
            return;
        }
        view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        if target.id.is_some_and(|id| view.locked.contains(&id)) {
            placing::note(view, "The blocks are locked: the Hierarchy opens them", false);
            return;
        }
        let map = target.map.clone();
        let (pressed, down) = view
            .ui
            .input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down()));
        let shift = held(view).1;
        match self.drag.take() {
            None => {
                let Some(aim) = Self::aim(view, b, &target, &look) else {
                    let above = b.level as f32 * map.cell_size().y > look.ray.from.y;
                    if above && look.ray.dir.y < 0.0 {
                        let text = format!("Level {} is above the camera: go higher, or press Q", b.level);
                        placing::note(view, &text, true);
                    }
                    return;
                };
                b.over = Some(aim.cell);
                if pressed && view.response.is_pointer_button_down_on() {
                    self.press(view, b, &target, aim);
                }
                if self.drag.is_none() {
                    self.show(view, b, &target, &aim, at);
                } else {
                    grid(view, &target, aim.cell);
                }
            }
            Some(Drag::Stroke { from, last, erase }) => {
                let mut to = from.drag_to(&map, &look);
                if shift {
                    to = straight(from.cell, to);
                }
                b.over = Some(to);
                let mut puts: Vec<Put> = Vec::new();
                for cell in way(last, to) {
                    puts.extend(Self::puts(b, &map, &from, cell, erase));
                }
                Self::put(view, &target, Self::label(erase), true, &puts);
                grid(view, &target, to);
                if down {
                    self.drag = Some(Drag::Stroke { from, last: to, erase });
                } else {
                    view.doc.seal();
                }
            }
            Some(Drag::Area { from, erase }) => {
                let mut to = from.drag_to(&map, &look);
                if shift {
                    let by = (to - from.cell) * ivec3(1, 0, 1);
                    let side = by.abs().max_element();
                    to = from.cell + ivec3(by.x.signum() * side, 0, by.z.signum() * side);
                }
                b.over = Some(to);
                let puts = Self::area(b, &map, &from, to, erase);
                if down {
                    grid(view, &target, to);
                    let color = if erase { view.theme.error } else { view.theme.accent };
                    outline(view, &target, from.cell, to, color, 2.0);
                    ghosts(view, b, &target, &puts);
                    let size = (to - from.cell).abs() + 1;
                    let far = size.as_vec3() * map.cell_size();
                    let text = format!("{} × {}   {} × {} m", size.x, size.z, far.x, far.z);
                    let over = over_ground(view, &target, from.cell, to).filter(|_| !erase);
                    tools::readout(view, at, &text, over.as_deref());
                    self.drag = Some(Drag::Area { from, erase });
                } else {
                    let label = match (erase, b.mode) {
                        (true, _) => "Erase Blocks",
                        (_, Mode::Room) => "Build a Room",
                        _ => "Build Blocks",
                    };
                    Self::put(view, &target, label, false, &puts);
                }
            }
        }
    }

    /// What a click would do.
    fn show(&self, view: &mut View, b: &mut Builder, target: &Target, aim: &Aim, at: Vec2) {
        let erase = b.mode == Mode::Eraser || held(view).0;
        grid(view, target, aim.cell);
        if b.mode == Mode::Fill {
            let puts = Self::filled(b, target, aim, erase);
            if puts.is_empty() {
                placing::note(view, "Nothing ends it here: build a room first", true);
                return;
            }
            let color = if erase { view.theme.error } else { view.theme.accent };
            for put in puts.iter().take(2000) {
                tile(view, target, put.cell, color.gamma_multiply(0.3));
            }
            return;
        }
        if erase {
            let puts = Self::puts(b, &target.map, aim, aim.cell, true);
            if puts.iter().any(|p| plan::there(&target.map, p.floor, p.cell).is_some()) {
                let (floor, color) = (puts[0].floor, view.theme.error);
                if floor {
                    tile(view, target, aim.cell, color.gamma_multiply(0.35));
                } else if let Some(block) = target.map.get(aim.cell) {
                    ghost(view, b, target, (aim.cell, &block), color, 2.0, true);
                }
            }
            return;
        }
        let puts = if b.mode == Mode::Room {
            plan::room(&target.map, aim.cell, aim.cell + ivec3(1, 0, 1))
        } else {
            Self::puts(b, &target.map, aim, aim.cell, false)
        };
        if puts.is_empty() {
            placing::note(
                view,
                "No room for it: something stands on both sides of this corner",
                false,
            );
        } else if b.mode != Mode::Room {
            ghosts(view, b, target, &puts);
            if aim.itself.is_none()
                && let Some(text) = over_ground(view, target, aim.cell, aim.cell)
            {
                tools::readout(view, at, &text, None);
            }
        } else {
            tile(view, target, aim.cell, view.theme.accent.gamma_multiply(0.3));
        }
        if target.id.is_none() {
            let text = if b.mode == Mode::Room {
                "Drag from corner to corner of the room"
            } else {
                "Click, or drag, to build here"
            };
            placing::note(view, text, true);
        }
    }
}

/// `to` along one side only.
fn straight(from: IVec3, to: IVec3) -> IVec3 {
    let by = to - from;
    if by.x.abs() >= by.z.abs() {
        from + IVec3::X * by.x
    } else {
        from + IVec3::Z * by.z
    }
}

/// A line of the map's space.
fn line(view: &View, target: &Target, a: Vec3, b: Vec3, stroke: Stroke) {
    let matrix = target.at.matrix();
    let on = |p: Vec3| {
        let p = view.project_point(matrix.transform_point3(p))?;
        Some(view.on_screen(p))
    };
    if let (Some(a), Some(b)) = (on(a), on(b)) {
        view.painter().line_segment([a, b], stroke);
    }
}

/// The cells around `cell`, on its floor.
fn grid(view: &View, target: &Target, cell: IVec3) {
    let size = target.map.cell_size();
    let color = view.theme.text;
    let height = cell.y as f32 * size.y;
    let at = |x: i32, z: i32| vec3((cell.x + x) as f32 * size.x, height, (cell.z + z) as f32 * size.z);
    for i in -AROUND..=AROUND + 1 {
        for j in -AROUND..=AROUND {
            // Fainter further away.
            let far = vec2(i as f32 - 0.5, j as f32).length() / (AROUND as f32 + 0.5);
            let faint = color.gamma_multiply(0.30 * (1.0 - far).max(0.0));
            if faint.a() > 2 {
                let stroke = Stroke::new(1.0, faint);
                line(view, target, at(i, j), at(i, j + 1), stroke);
                line(view, target, at(j, i), at(j + 1, i), stroke);
            }
        }
    }
}

/// Lines from the corners of the cells from `a` to `b` down to the terrain,
/// and in words how far that is from their floor; `None` if they lie on it,
/// or on other blocks.
fn over_ground(view: &View, target: &Target, a: IVec3, b: IVec3) -> Option<String> {
    let (lo, hi) = (a.min(b), a.max(b) + 1);
    if target.map.bounds().is_some_and(|(lowest, _)| lo.y > lowest.y) {
        return None;
    }
    let (matrix, size) = (target.at.matrix(), target.map.cell_size());
    let mut most = 0.0f32;
    for (x, z) in [(lo.x, lo.z), (hi.x, lo.z), (hi.x, hi.z), (lo.x, hi.z)] {
        let own = ivec3(x, lo.y, z).as_vec3() * size;
        let at = matrix.transform_point3(own);
        let Some(ground) = pick::terrain(view.doc, view.stage, at, |id| !view.locked.contains(&id)) else {
            continue;
        };
        let by = at.y - ground;
        if by.abs() > 0.1 {
            let (a, b) = (view.project_point(at), view.project_point(at.with_y(ground)));
            if let (Some(a), Some(b)) = (a, b) {
                let stroke = Stroke::new(1.5, view.theme.warn);
                view.painter()
                    .line_segment([view.on_screen(a), view.on_screen(b)], stroke);
            }
        }
        if by.abs() > most.abs() {
            most = by;
        }
    }
    let way = if most > 0.0 { "over the ground" } else { "in the ground" };
    (most.abs() > 0.1).then(|| format!("{:.1} m {way}", most.abs()))
}

/// The floor of `cell`, filled.
fn tile(view: &View, target: &Target, cell: IVec3, color: Color32) {
    let size = target.map.cell_size();
    let matrix = target.at.matrix();
    let corner = |x: f32, z: f32| {
        let p = (cell.as_vec3() + vec3(x, 0.0, z)) * size;
        let p = view.project_point(matrix.transform_point3(p))?;
        Some(view.on_screen(p))
    };
    let all: Option<Vec<_>> = [(0.03, 0.03), (0.97, 0.03), (0.97, 0.97), (0.03, 0.97)]
        .into_iter()
        .map(|(x, z)| corner(x, z))
        .collect();
    if let Some(all) = all {
        view.painter()
            .add(eframe::egui::Shape::convex_polygon(all, color, Stroke::NONE));
    }
}

/// A box around the cells from `a` to `b`.
fn outline(view: &View, target: &Target, a: IVec3, b: IVec3, color: Color32, wide: f32) {
    let size = target.map.cell_size();
    let (lo, hi) = (a.min(b).as_vec3() * size, (a.max(b) + 1).as_vec3() * size);
    let corner = |i: usize| {
        let pick = |bit: usize, lo: f32, hi: f32| if i & bit == 0 { lo } else { hi };
        vec3(pick(1, lo.x, hi.x), pick(2, lo.y, hi.y), pick(4, lo.z, hi.z))
    };
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit == 0 {
                let strong = i & 2 == 0 && bit != 2;
                let color = color.gamma_multiply(if strong { 1.0 } else { 0.4 });
                line(view, target, corner(i), corner(i | bit), Stroke::new(wide, color));
            }
        }
    }
}

/// What would be built, see-through.
fn ghosts(view: &mut View, b: &mut Builder, target: &Target, puts: &[Put]) {
    let color = view.theme.accent;
    let many = puts.len() > GHOSTS;
    for put in puts {
        let Some(block) = &put.block else { continue };
        if many || put.floor {
            if puts.len() <= 3000 {
                tile(view, target, put.cell, color.gamma_multiply(0.22));
            }
            continue;
        }
        let wide = if puts.len() > 1 { 1.0 } else { 1.5 };
        ghost(view, b, target, (put.cell, block), color, wide, puts.len() <= 40);
    }
}

/// `block` in its cell, see-through.
fn ghost(
    view: &mut View,
    b: &mut Builder,
    target: &Target,
    (cell, block): (IVec3, &Block),
    color: Color32,
    wide: f32,
    filled: bool,
) {
    let piece = b.piece(view.stage, &target.map, block.name());
    let own = ponko::d3::Transform::at(target.map.floor_of(cell)).rotated(block.rotation());
    let at = target.at.to_world(&own);
    if filled && piece.mesh.indices.len() <= 3 * super::look::MOST {
        fill(view, &piece.mesh, &at.matrix(), color.gamma_multiply(0.22));
    }
    let Some(shape) = &piece.shape else { return };
    shape.creases(&at, |a, b| {
        if let (Some(a), Some(b)) = (view.project_point(a), view.project_point(b)) {
            view.painter()
                .line_segment([view.on_screen(a), view.on_screen(b)], Stroke::new(wide, color));
        }
    });
}

/// The sides of `mesh` that face the camera, filled.
fn fill(view: &View, mesh: &ponko::render::MeshData, at: &Mat4, color: Color32) {
    let eye = view.lens.position;
    let mut all = Mesh::default();
    for face in mesh.indices.as_chunks::<3>().0 {
        let corners = face.map(|i| at.transform_point3(mesh.positions[i as usize]));
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        if normal.dot(eye - corners[0]) <= 0.0 {
            continue;
        }
        let [Some(a), Some(b), Some(c)] = corners.map(|p| view.project_point(p)) else {
            continue;
        };
        let first = all.vertices.len() as u32;
        for p in [a, b, c] {
            all.colored_vertex(view.on_screen(p), color);
        }
        all.add_triangle(first, first + 1, first + 2);
    }
    view.painter().add(all);
}
