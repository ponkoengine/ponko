//! The inspector's scene editing beyond selecting and dragging in 2D: the
//! hierarchy panel (parenting by drag and drop), the asset browser (drag a
//! mesh, prefab or material into the world), multi-selection, and in 3D
//! picking with the mouse ray, the move / rotate / scale gizmo with
//! snapping, and a fly camera.
//!
//! Every change goes through the shared editor (`crate::editor`), so it can
//! be undone and redone, and the control endpoint's `editor.*` methods make
//! the same ones. The math lives in `crate::edit3d`, tested without egui.

use egui::{Color32, Key, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui};
use glam::Vec2;
use ponko_ecs::Entity;

use super::Panels;
use crate::ctx::Ctx;
use crate::editor::{self, AssetList};
use crate::hierarchy::{Disabled, Hidden};
use crate::reflect::WorldReflect;

/// Where Ctrl+D puts a 3D copy, from the original (world units).
#[cfg(feature = "3d")]
pub(super) const DUPLICATE_OFFSET3: glam::Vec3 = glam::Vec3::new(1.0, 0.0, 1.0);
/// Fly camera speed, world units per second (Shift: four times that).
#[cfg(feature = "3d")]
const FLY_SPEED: f32 = 8.0;
/// Height of one hierarchy row (the list scrolls).
const ROW_HEIGHT: f32 = 18.0;
/// Worlds bigger than this open with the hierarchy closed: building the
/// tree walks every entity each frame it's open.
pub(super) const HIERARCHY_OPEN_UP_TO: usize = 2000;

/// Something dragged from the asset browser.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AssetDrag {
    /// A glTF file: dropped, it becomes a model.
    Mesh(String),
    /// A prefab file: dropped, it's spawned.
    Prefab(String),
    /// A material of a loaded mesh file: dropped on a model, it paints it.
    Material { mesh: String, index: usize },
    /// An image: dropped in the 2D view, it becomes a sprite; dropped on a
    /// model in the 3D view, it paints it.
    #[cfg_attr(not(feature = "editor"), allow(dead_code))]
    Texture(String),
}

/// What a hierarchy row asks for.
#[derive(Debug, Clone, PartialEq)]
enum RowAction {
    StartRename(Entity),
    CancelRename,
    Rename(Entity, String),
    Duplicate(Entity),
    Delete(Entity),
    NewChild(Entity),
    Detach(Entity),
    /// Switches it (or the selection it is in) with this component.
    Switch(Entity, &'static str, bool),
}

/// An entity dragged in the hierarchy, to be dropped on its new parent.
#[derive(Debug, Clone, Copy, PartialEq)]
struct HierarchyDrag(Entity);

/// One hierarchy row: a single widget that senses clicks and drags, and
/// carries [`HierarchyDrag`] while it is dragged, drawn at the pointer.
///
/// Not `Ui::dnd_drag_source` around a selectable label: that lays a
/// drag-only area over the label, and egui gives a click to nothing where
/// a drag-only widget lies on top of a click-only one, so no click on a
/// row ever selected it.
///
/// `weak`: hidden or disabled, so drawn fainter.
fn hierarchy_row(ui: &mut Ui, e: Entity, selected: bool, text: &str, weak: bool) -> egui::Response {
    let shown = RichText::new(text);
    let shown = if weak { shown.weak() } else { shown };
    let row = ui.add(egui::Button::selectable(selected, shown).sense(Sense::click_and_drag()));
    if row.dragged() {
        egui::DragAndDrop::set_payload(ui.ctx(), HierarchyDrag(e));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some(at) = ui.ctx().pointer_interact_pos() {
            let layer = egui::LayerId::new(egui::Order::Tooltip, row.id);
            ui.ctx().layer_painter(layer).text(
                at + egui::vec2(12.0, 0.0),
                egui::Align2::LEFT_CENTER,
                text,
                egui::TextStyle::Button.resolve(ui.style()),
                ui.visuals().strong_text_color(),
            );
        }
    }
    row
}

/// The scene editing state of the panels.
#[derive(Default)]
pub(crate) struct SceneEdit {
    /// Edit in 3D (`Some(true)`) or 2D; `None` decides from the world:
    /// 3D when any entity has a 3D transform.
    pub view3d: Option<bool>,
    /// The view this frame (`view3d` decided).
    pub active3d: bool,
    /// The right mouse button is held in the world: the 3D camera flies.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    pub flying: bool,
    #[cfg(feature = "3d")]
    pub gizmo: Gizmo,
    /// The 2D gizmo.
    pub gizmo2: Gizmo2,
    /// The entity being renamed in the hierarchy, and the name typed so far.
    pub renaming: Option<(Entity, String)>,
    /// What the hierarchy is searched for (empty: every row).
    pub search: String,
    /// The hierarchy's search field takes the keyboard next frame.
    pub(super) focus_search: bool,
    /// The hierarchy's search field had the keyboard last frame.
    search_focused: bool,
    /// The asset browser's list, until refreshed.
    pub(super) assets: Option<AssetList>,
}

/// The 2D gizmo's settings and the drag in progress (a handle, or the
/// selection dragged by what was clicked).
pub(crate) struct Gizmo2 {
    pub mode: crate::edit2d::Mode,
    pub space: crate::edit2d::Space,
    pub snap: crate::edit2d::Snap,
    pub drag: Option<(crate::edit2d::Drag, editor::Before)>,
    /// The handle under the mouse, drawn highlighted.
    pub hover: Option<crate::edit2d::Handle>,
    /// A selection box being dragged in the 2D view (see
    /// `inspector_box.rs`).
    pub boxing: Option<super::select_box::Boxing>,
    /// Where the move being dragged lined up with another entity: the x
    /// of a vertical guide and the y of a horizontal one (world units).
    pub guides: [Option<f32>; 2],
}

impl Default for Gizmo2 {
    fn default() -> Self {
        Self {
            mode: Default::default(),
            space: Default::default(),
            snap: crate::edit2d::Snap::pixels(),
            drag: None,
            hover: None,
            boxing: None,
            guides: [None; 2],
        }
    }
}

/// How close (screen pixels) a moved entity's line comes to another
/// entity's before the move lines them up.
pub(super) const ALIGN_PIXELS: f32 = 8.0;

/// Where entity `e`'s lines are with world transform `t`: its position,
/// and its sprite's rectangle (unturned) if it has one.
pub(super) fn shape2d(ctx: &Ctx, e: Entity, t: crate::d2::Transform) -> crate::edit2d::align::Shape {
    use crate::edit2d::align::Shape;
    match ctx.world.get::<crate::ecs::Sprite>(e) {
        Some(s) => {
            let slice = ctx.world.get::<crate::d2::SpriteSlice>(e);
            let size = crate::sprite_slice::sprite_size(&ctx.gfx.resized, s, slice) * t.scale.abs();
            let min = t.position - size * s.pivot;
            Shape {
                position: t.position,
                min,
                max: min + size,
            }
        }
        None => Shape::point(t.position),
    }
}

/// The lines of every 2D entity a move of `moved` can line up with: all
/// but those moved and what hangs off them.
fn others2d(ctx: &mut Ctx, moved: &[(Entity, crate::d2::Transform)]) -> Vec<crate::edit2d::align::Shape> {
    let roots: Vec<Entity> = moved.iter().map(|&(e, _)| e).collect();
    let carried: std::collections::HashSet<Entity> = editor::tree(&ctx.world, &roots).into_iter().collect();
    let placed: Vec<(Entity, crate::d2::Transform)> = ctx
        .world
        .query::<(Entity, &crate::d2::Transform)>()
        .iter()
        .filter(|(e, _)| !carried.contains(e))
        .map(|(e, t)| (e, *t))
        .collect();
    placed.into_iter().map(|(e, t)| shape2d(ctx, e, t)).collect()
}

/// The 3D gizmo's settings and the drag in progress.
#[cfg(feature = "3d")]
#[derive(Default)]
pub(crate) struct Gizmo {
    pub mode: crate::edit3d::Mode,
    pub space: crate::edit3d::Space,
    pub snap: crate::edit3d::Snap,
    pub drag: Option<(crate::edit3d::Drag, editor::Before)>,
    /// The handle under the mouse, drawn highlighted.
    hover: Option<crate::edit3d::Handle>,
}

impl SceneEdit {
    /// Drops a gizmo drag in progress without recording it (a scene load
    /// replaced the entities it moves).
    pub fn forget_drag(&mut self) {
        self.gizmo2.drag = None;
        #[cfg(feature = "3d")]
        {
            self.gizmo.drag = None;
        }
    }

    /// The asset browser's list, read once until [`forget_assets`](Self::forget_assets).
    #[cfg_attr(not(feature = "editor"), allow(dead_code))]
    pub fn asset_list(&mut self, ctx: &Ctx) -> AssetList {
        self.assets.get_or_insert_with(|| editor::browse(ctx)).clone()
    }

    /// Lists the assets again next time the browser is drawn.
    pub fn forget_assets(&mut self) {
        self.assets = None;
    }

    /// Whether `code` (with Ctrl/⌘ held: `command`) is a key the 3D editor
    /// uses, so the game doesn't get it while editing.
    pub fn claims_key(&self, code: winit::keyboard::KeyCode, command: bool) -> bool {
        use winit::keyboard::KeyCode;
        match code {
            KeyCode::KeyY => command,
            KeyCode::KeyW | KeyCode::KeyE | KeyCode::KeyR => !command,
            KeyCode::KeyF
            | KeyCode::KeyA
            | KeyCode::KeyS
            | KeyCode::KeyD
            | KeyCode::KeyQ
            | KeyCode::ShiftLeft
            | KeyCode::ShiftRight => self.active3d,
            _ => false,
        }
    }
}

/// Whether any entity has a 3D transform.
fn world_is_3d(ctx: &Ctx) -> bool {
    #[cfg(feature = "3d")]
    {
        let world = &ctx.world;
        let Some(id) = world
            .raw_ref()
            .component_by_name(std::any::type_name::<crate::d3::Transform>())
        else {
            return false;
        };
        world.raw_ref().archetypes().iter().any(|a| !a.is_empty() && a.has(id))
    }
    #[cfg(not(feature = "3d"))]
    {
        let _ = ctx;
        false
    }
}

/// A short name for `e` in the hierarchy: its mesh file, else its
/// components (without the transform and links).
/// What the hierarchy puts before a prefab instance's name (a glyph egui's
/// built-in fonts have).
const PREFAB_MARK: char = '◊';

pub(super) fn label(ctx: &Ctx, e: Entity) -> String {
    if let Some(name) = ctx.world.get::<crate::hierarchy::EntityName>(e)
        && !name.0.is_empty()
    {
        return name.0.clone();
    }
    // A glTF scene's node: its name in the file.
    #[cfg(feature = "3d")]
    if let Some(node) = ctx.world.get::<crate::d3::GltfNode>(e)
        && !node.name.is_empty()
    {
        return node.name.clone();
    }
    if let Ok(model) = ctx.world.get_json(e, "Model")
        && let Some(mesh) = model["mesh"].as_str()
    {
        let file = mesh.rsplit('/').next().unwrap_or(mesh);
        return file.to_string();
    }
    let names: Vec<String> = ctx
        .world
        .components_of(e)
        .map(|ids| {
            ids.iter()
                .map(|&id| crate::reflect::name_of(&ctx.world, id))
                .filter(|n| {
                    !matches!(
                        n.as_str(),
                        "Transform2D"
                            | "Transform3D"
                            | "Attached"
                            | "Attached3D"
                            | "PrefabParts"
                            | "PrefabInstance"
                            | "Children"
                            | "EntityName"
                            | "Hidden"
                            | "Disabled"
                    )
                })
                .take(3)
                .collect()
        })
        .unwrap_or_default();
    if names.is_empty() {
        "entity".into()
    } else {
        names.join(", ")
    }
}

impl Panels {
    /// The entity under window point `at`: along the mouse ray in 3D,
    /// else the 2D pick.
    pub(super) fn pick_any(&self, ctx: &mut Ctx, at: Vec2) -> Option<Entity> {
        #[cfg(feature = "3d")]
        if self.scene.active3d {
            let ray = crate::edit3d::Ray::from_screen(ctx.scene3d.camera_at(at), at);
            return crate::edit3d::pick(&ctx.world, &ctx.gfx.assets3d, &ray, &[]).map(|h| h.entity);
        }
        super::pick(ctx, at)
    }

    /// Saves the world to scene file `path`, which becomes the one Save
    /// writes by default.
    pub(super) fn save_scene(&mut self, ctx: &mut Ctx, path: &str) {
        self.save_as(ctx, path, editor::DocKind::Scene);
    }

    /// Saves the world as `kind` to `path`, which becomes the document's
    /// file (see `crate::editor`'s document).
    pub(crate) fn save_as(&mut self, ctx: &mut Ctx, path: &str, kind: editor::DocKind) {
        let saved = ctx
            .edit(|ed, ctx| ed.save_as(ctx, path, kind))
            .map_err(String::from)
            .map(|()| format!("saved {path}"));
        if let Some(done) = self.report(saved) {
            self.status = Some(done);
            self.scene.assets = None;
            self.prefabs = None;
        }
    }

    /// Opens scene or prefab file `path` as the document.
    pub(crate) fn open_file(&mut self, ctx: &mut Ctx, path: &str) {
        let opened = ctx
            .edit(|ed, ctx| ed.open(ctx, path))
            .map_err(String::from)
            .map(|kind| format!("opened {} {path}", kind.name()));
        if let Some(done) = self.report(opened) {
            self.opened(ctx, done);
            self.scene_path = path.to_string();
            self.select(None, false);
            self.scene.forget_drag();
        }
    }

    /// After the document was opened: `done` in the status line, and in
    /// the error line the glTF scenes it names that didn't load, by file
    /// (otherwise only the console would say).
    pub(crate) fn opened(&mut self, ctx: &Ctx, done: String) {
        self.status = Some(done);
        if let Some(line) = unloaded_line(&ctx.editor.doc.unloaded) {
            self.error = Some(line);
        }
    }

    /// The glTF scenes the document names that didn't load, one row each:
    /// **Retry**, the file and why. A retry that loads it spawns the scene
    /// where it was saved, with its overrides, and hangs the nodes of other
    /// scenes saved on its nodes off them again; one that fails says why
    /// in its row. Shows nothing when they all loaded.
    #[cfg(feature = "editor")]
    pub(crate) fn unloaded_panel(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let unloaded = ctx.editor.doc.unloaded.clone();
        if unloaded.is_empty() {
            crate::editor::web::publish_retry_places(&[]);
            return;
        }
        let mut retry = None;
        let mut places = Vec::new();
        let window = ui.ctx().content_rect().size().max(egui::vec2(1.0, 1.0));
        ui.label(
            RichText::new(match unloaded.len() {
                1 => {
                    "A glTF scene didn't load: it is left out of the world, and the scene keeps its record".to_string()
                }
                n => format!(
                    "{n} glTF scenes didn't load: they are left out of the world, and the scene keeps their records"
                ),
            })
            .color(Color32::LIGHT_RED),
        );
        egui::Grid::new("ponko-unloaded-scenes").striped(true).show(ui, |ui| {
            for (i, u) in unloaded.iter().enumerate() {
                let button = ui
                    .push_id(i, |ui| ui.button(UNLOADED_RETRY))
                    .inner
                    .on_hover_text("Load the file again: the scene is spawned where it was saved");
                let at = button.rect.center();
                places.push([at.x / window.x, at.y / window.y]);
                if button.clicked() {
                    retry = Some(u.file.clone());
                }
                ui.label(RichText::new(&u.file).monospace());
                ui.label(RichText::new(&u.why).weak());
                ui.end_row();
            }
        });
        // Where the buttons are, for a browser test that clicks one.
        crate::editor::web::publish_retry_places(&places);
        if let Some(file) = retry {
            self.retry_unloaded(ctx, &file);
        }
    }

    /// Retry for glTF scene file `file` that didn't load (see
    /// [`unloaded_panel`](Self::unloaded_panel)): the status line says it
    /// loaded, and the error line naming the scenes that didn't load names
    /// only those left.
    #[cfg(feature = "editor")]
    pub(crate) fn retry_unloaded(&mut self, ctx: &mut Ctx, file: &str) {
        let before = unloaded_line(&ctx.editor.doc.unloaded);
        let still = format!("{file} still doesn't load: ");
        match ctx.edit(|ed, ctx| ed.retry_unloaded(ctx, file)) {
            Ok(()) => {
                // The error line was about the scenes that didn't load, or
                // an earlier retry of this one: it names those left now.
                if self.error.is_some()
                    && (self.error == before || self.error.as_deref().is_some_and(|e| e.starts_with(&still)))
                {
                    self.error = unloaded_line(&ctx.editor.doc.unloaded);
                }
                self.status = Some(format!("loaded {file}"));
            }
            Err(e) => self.error = Some(format!("{still}{}", e.message())),
        }
    }

    /// The selection: the primary entity first, then the others.
    pub(crate) fn selection(&self) -> Vec<Entity> {
        let mut out: Vec<Entity> = self.selected.into_iter().collect();
        for &e in &self.others {
            if !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }

    /// Selects `e` alone, or with `add` toggles it in the selection.
    pub(crate) fn select(&mut self, e: Option<Entity>, add: bool) {
        match (e, add) {
            (Some(e), true) => {
                if self.selected == Some(e) {
                    self.selected = self.others.pop();
                } else if let Some(at) = self.others.iter().position(|&o| o == e) {
                    self.others.remove(at);
                } else {
                    if let Some(old) = self.selected {
                        self.others.push(old);
                    }
                    self.selected = Some(e);
                }
            }
            (e, _) => {
                self.selected = e;
                self.others.clear();
            }
        }
    }

    /// Drops dead entities from the selection and decides the view.
    pub(crate) fn scene_frame(&mut self, ctx: &Ctx) {
        self.others
            .retain(|&e| ctx.world.is_alive(e) && Some(e) != self.selected);
        if self.selected.is_none() && !self.others.is_empty() {
            self.selected = Some(self.others.remove(0));
        }
        self.scene.active3d = self.scene.view3d.unwrap_or_else(|| world_is_3d(ctx));
    }

    /// Undo, redo, the view and, in 3D, the gizmo's settings.
    pub(crate) fn scene_tools(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ctx.editor.can_redo(), egui::Button::new("Redo"))
                .on_hover_text(self.key_hint(super::keys::Action::Redo))
                .clicked()
            {
                let redone = ctx.edit(|ed, ctx| ed.redo(ctx));
                self.report(redone);
            }
            self.view_toggle(ui);
        });
        self.gizmo_tools(ui);
        use super::keys::Action;
        let help = if self.scene.active3d {
            format!(
                "Click picks (Shift adds), drag a handle, right-drag looks, WASD/QE fly, wheel moves, {} frames.",
                self.key_hint(Action::Frame)
            )
        } else {
            format!(
                "{}, {}, {}: move, rotate, scale gizmo. Drag a handle, or what you clicked.",
                self.key_hint(Action::Move),
                self.key_hint(Action::Rotate),
                self.key_hint(Action::Scale)
            )
        };
        ui.label(RichText::new(help).weak());
    }

    /// The 2D / 3D view switch.
    pub(crate) fn view_toggle(&mut self, ui: &mut Ui) {
        ui.label("View");
        let mut three = self.scene.active3d;
        ui.selectable_value(&mut three, false, "2D");
        ui.add_enabled_ui(cfg!(feature = "3d"), |ui| {
            ui.selectable_value(&mut three, true, "3D")
                .on_disabled_hover_text("This game is built without the engine's `3d` feature")
        });
        if three != self.scene.active3d {
            self.scene.view3d = Some(three);
            self.scene.active3d = three;
        }
    }

    /// The gizmo's mode, space and snapping, for the view in use.
    pub(crate) fn gizmo_tools(&mut self, ui: &mut Ui) {
        use crate::edit2d::{Mode, Snap, Space};
        /// The mode, space and snap rows, with the move step's unit.
        /// `hints`: the move, rotate and scale keys, as bound now.
        fn rows(
            ui: &mut Ui,
            (mode, space, snap): (&mut Mode, &mut Space, &mut Snap),
            hints: &[String; 3],
            step_max: f32,
            unit: &str,
            align: bool,
        ) {
            ui.horizontal(|ui| {
                ui.selectable_value(mode, Mode::Translate, "Move")
                    .on_hover_text(&hints[0]);
                ui.selectable_value(mode, Mode::Rotate, "Rotate")
                    .on_hover_text(&hints[1]);
                ui.selectable_value(mode, Mode::Scale, "Scale").on_hover_text(&hints[2]);
                ui.separator();
                ui.selectable_value(space, Space::World, "World");
                ui.selectable_value(space, Space::Local, "Local")
                    .on_hover_text("The selected entity's own axes (scaling always uses them)");
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut snap.on, "Snap");
                if align {
                    ui.checkbox(&mut snap.to_entities, "To entities").on_hover_text(
                        "Moves line up with other entities' centres and sprite edges when they come close",
                    );
                }
                ui.add(
                    egui::DragValue::new(&mut snap.step)
                        .range(0.01..=step_max)
                        .speed(step_max * 0.0005)
                        .prefix("move ")
                        .suffix(unit),
                );
                let mut degrees = snap.angle.to_degrees();
                if ui
                    .add(
                        egui::DragValue::new(&mut degrees)
                            .range(1.0..=180.0)
                            .speed(1.0)
                            .suffix("°"),
                    )
                    .changed()
                {
                    snap.angle = degrees.to_radians();
                }
                ui.add(
                    egui::DragValue::new(&mut snap.scale)
                        .range(0.01..=10.0)
                        .speed(0.01)
                        .prefix("scale "),
                );
            });
        }
        use super::keys::Action;
        let hints = [Action::Move, Action::Rotate, Action::Scale].map(|a| self.key_hint(a));
        #[cfg(feature = "3d")]
        if self.scene.active3d {
            let g = &mut self.scene.gizmo;
            rows(ui, (&mut g.mode, &mut g.space, &mut g.snap), &hints, 100.0, "", false);
            return;
        }
        let g = &mut self.scene.gizmo2;
        rows(
            ui,
            (&mut g.mode, &mut g.space, &mut g.snap),
            &hints,
            1000.0,
            " px",
            true,
        );
    }

    /// The hierarchy: every entity under what it hangs off. Drag a row onto
    /// another to make it follow that one, or onto the top line to detach it.
    pub(crate) fn hierarchy_panel(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        self.hierarchy_rows(ui, ctx, 260.0);
    }

    /// The hierarchy's rows, at most `max_height` tall (they scroll). Click
    /// selects (Shift or Ctrl adds), double-click or F2 renames, a drag
    /// onto another row parents (the whole selection, if the dragged row
    /// is in it), and the right button opens a menu.
    pub(crate) fn hierarchy_rows(&mut self, ui: &mut Ui, ctx: &mut Ctx, max_height: f32) {
        let nodes = editor::hierarchy(&ctx.world);
        let (rows, matches) = self.hierarchy_search(ui, ctx, &nodes);
        let labels = {
            use super::keys::Action;
            [
                self.labelled("Rename", Action::Rename),
                self.labelled("Duplicate", Action::Duplicate),
                self.labelled("Delete", Action::Delete),
            ]
        };
        let detach = ui
            .add(egui::Label::new(RichText::new("drop here to detach").weak()).sense(Sense::hover()))
            .on_hover_text("Drag an entity from the list here to make it follow nothing");
        if let Some(dragged) = detach.dnd_release_payload::<HierarchyDrag>() {
            let moved = self.dragged_with_selection(dragged.0);
            self.reparent_many(ctx, &moved, None);
        }
        let mut depth: std::collections::HashMap<Entity, usize> = std::collections::HashMap::new();
        for n in &nodes {
            let d = n.parent.and_then(|(p, _)| depth.get(&p)).map_or(0, |d| d + 1);
            depth.insert(n.entity, d);
        }
        if self.scene.renaming.is_none()
            && let Some(e) = self.selected
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| self.keys.pressed(i, super::keys::Action::Rename))
        {
            self.start_rename(ctx, e);
        }
        let mut clicked = None;
        let mut dropped = None;
        let mut action = None;
        let shift = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let selection = self.selection();
        ScrollArea::vertical()
            .id_salt("inspector-hierarchy")
            .max_height(max_height)
            .auto_shrink([false, true])
            .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
                for n in rows[range].iter().map(|&i| &nodes[i]) {
                    let e = n.entity;
                    let indent = depth[&e] as f32 * 14.0;
                    if let Some((renamed, text)) = &mut self.scene.renaming
                        && *renamed == e
                    {
                        ui.horizontal(|ui| {
                            ui.add_space(indent);
                            let field = ui.add(TextEdit::singleline(text).desired_width(160.0));
                            if !field.has_focus() && !field.lost_focus() {
                                field.request_focus();
                            }
                            if ui.input(|i| i.key_pressed(Key::Escape)) {
                                action = Some(RowAction::CancelRename);
                            } else if field.lost_focus() {
                                action = Some(RowAction::Rename(e, text.clone()));
                            }
                        });
                        continue;
                    }
                    let mut text = label(ctx, e);
                    if n.prefab {
                        text = format!("{PREFAB_MARK} {text}");
                    }
                    if let Some((_, link)) = n.parent
                        && link != editor::Link::Attached
                        && link != editor::Link::Attached3D
                    {
                        text = format!("{text}  ({})", link.name().replace('_', " "));
                    }
                    let hidden = ctx.world.get::<Hidden>(e).copied();
                    let disabled = ctx.world.get::<Disabled>(e).copied();
                    if disabled.is_some() {
                        text.push_str("  (disabled)");
                    } else if hidden.is_some() {
                        text.push_str("  (hidden)");
                    }
                    let weak = hidden.is_some() || disabled.is_some();
                    let selected = selection.contains(&e);
                    let found = matches.contains(&e);
                    ui.horizontal(|ui| {
                        let shown = !hidden.is_some_and(|h| h.itself);
                        let eye = RichText::new("👁");
                        let eye = if hidden.is_some() { eye.weak() } else { eye };
                        if ui
                            .add(egui::Button::new(eye).frame(false))
                            .on_hover_text("Shown. Off: not drawn, with what hangs off it, but still simulated")
                            .clicked()
                        {
                            action = Some(RowAction::Switch(e, "Hidden", shown));
                        }
                        let mut enabled = !disabled.is_some_and(|d| d.itself);
                        if ui
                            .checkbox(&mut enabled, "")
                            .on_hover_text("Enabled. Off: out of the game with what hangs off it, until it is enabled")
                            .changed()
                        {
                            action = Some(RowAction::Switch(e, "Disabled", !enabled));
                        }
                        ui.add_space(indent);
                        let row = hierarchy_row(ui, e, selected, &format!("{text}  #{}", e.to_bits()), weak);
                        if found {
                            ui.painter().rect_stroke(
                                row.rect,
                                2.0,
                                Stroke::new(1.0, Color32::from_rgb(120, 190, 255)),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if row.double_clicked() {
                            action = Some(RowAction::StartRename(e));
                        } else if row.clicked() {
                            clicked = Some(e);
                        }
                        if let Some(dragged) = row.dnd_release_payload::<HierarchyDrag>() {
                            dropped = Some((dragged.0, e));
                        }
                        if row.dnd_hover_payload::<HierarchyDrag>().is_some() {
                            ui.painter().rect_stroke(
                                row.rect,
                                2.0,
                                Stroke::new(1.5, Color32::YELLOW),
                                egui::StrokeKind::Outside,
                            );
                        }
                        row.context_menu(|ui| {
                            let mut pick = |ui: &mut Ui, text: &str, a: RowAction| {
                                if ui.button(text).clicked() {
                                    action = Some(a);
                                    ui.close();
                                }
                            };
                            pick(ui, &labels[0], RowAction::StartRename(e));
                            pick(ui, &labels[1], RowAction::Duplicate(e));
                            pick(ui, &labels[2], RowAction::Delete(e));
                            pick(ui, "New child", RowAction::NewChild(e));
                            if n.parent.is_some() {
                                pick(ui, "Detach", RowAction::Detach(e));
                            }
                            let hide = !hidden.is_some_and(|h| h.itself);
                            let text = if hide { "Hide" } else { "Show" };
                            pick(ui, text, RowAction::Switch(e, "Hidden", hide));
                            let disable = !disabled.is_some_and(|d| d.itself);
                            let text = if disable { "Disable" } else { "Enable" };
                            pick(ui, text, RowAction::Switch(e, "Disabled", disable));
                        });
                    });
                }
            });
        if let Some(e) = clicked {
            self.select(Some(e), shift);
        }
        if let Some((child, parent)) = dropped
            && child != parent
        {
            let moved: Vec<Entity> = self
                .dragged_with_selection(child)
                .into_iter()
                .filter(|&c| c != parent)
                .collect();
            self.reparent_many(ctx, &moved, Some(parent));
        }
        if let Some(action) = action {
            self.row_action(ctx, action);
        }
    }

    /// The hierarchy's search field, and the rows it leaves (indices into
    /// `nodes`, the matches with the rows above them) and the matches.
    /// **Select all** selects the matches; Esc in the field clears it.
    fn hierarchy_search(&mut self, ui: &mut Ui, ctx: &Ctx, nodes: &[editor::Node]) -> (Vec<usize>, Vec<Entity>) {
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| self.keys.pressed(i, super::keys::Action::FindEntities))
        {
            self.scene.focus_search = true;
        }
        let mut select_all = false;
        let mut found = (Vec::new(), Vec::new());
        ui.horizontal(|ui| {
            let field = ui.add(
                TextEdit::singleline(&mut self.scene.search)
                    .id_salt("hierarchy-search")
                    .hint_text("Search name or component")
                    .desired_width(170.0),
            );
            if std::mem::take(&mut self.scene.focus_search) {
                field.request_focus();
            }
            // The field lets the keyboard go on Esc itself: it had it
            // last frame.
            if self.scene.search_focused && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.scene.search.clear();
                field.surrender_focus();
            }
            self.scene.search_focused = field.has_focus();
            // After the field, so what was typed this frame counts.
            found = editor::find::filter_hierarchy(&ctx.world, nodes, &self.scene.search, |e| label(ctx, e));
            if !self.scene.search.trim().is_empty() {
                let n = found.1.len();
                ui.label(RichText::new(format!("{n} found")).weak());
                select_all = ui
                    .add_enabled(n > 0, egui::Button::new("Select all").small())
                    .on_hover_text("Select every entity found")
                    .clicked();
            }
        });
        if select_all {
            self.select(None, false);
            for &e in &found.1 {
                self.select(Some(e), true);
            }
        }
        found
    }

    /// What a drag of `e` in the hierarchy moves: the selection if `e` is
    /// in it, else `e` alone.
    fn dragged_with_selection(&self, e: Entity) -> Vec<Entity> {
        let selection = self.selection();
        if selection.contains(&e) { selection } else { vec![e] }
    }

    /// Starts renaming `e` in its hierarchy row.
    pub(crate) fn start_rename(&mut self, ctx: &Ctx, e: Entity) {
        let name = ctx
            .world
            .get::<crate::hierarchy::EntityName>(e)
            .map(|n| n.0.clone())
            .unwrap_or_default();
        self.scene.renaming = Some((e, name));
    }

    /// Does what a hierarchy row asked for.
    fn row_action(&mut self, ctx: &mut Ctx, action: RowAction) {
        match action {
            RowAction::StartRename(e) => self.start_rename(ctx, e),
            RowAction::CancelRename => self.scene.renaming = None,
            RowAction::Rename(e, name) => {
                self.scene.renaming = None;
                let renamed = ctx.edit(|ed, ctx| ed.rename(ctx, e, &name));
                self.report(renamed);
            }
            RowAction::Duplicate(e) => self.duplicate(ctx, &[e]),
            RowAction::Delete(e) => {
                let deleted = ctx.edit(|ed, ctx| ed.delete_many(ctx, &[e]));
                self.report(deleted);
                self.select(None, false);
            }
            RowAction::NewChild(parent) => {
                let child = ctx.edit(|ed, ctx| ed.spawn_child(ctx, parent));
                if let Some(child) = self.report(child) {
                    self.select(Some(child), false);
                }
            }
            RowAction::Detach(e) => self.reparent(ctx, e, None),
            RowAction::Switch(e, name, on) => {
                let entities = self.dragged_with_selection(e);
                let switched = ctx.edit(|ed, ctx| ed.switch(ctx, &entities, name, on));
                self.report(switched);
            }
        }
    }

    /// Makes `child` follow `parent` (or nothing), with undo.
    pub(crate) fn reparent(&mut self, ctx: &mut Ctx, child: Entity, parent: Option<Entity>) {
        let linked = ctx.edit(|ed, ctx| ed.set_parent(ctx, child, parent));
        self.report(linked);
    }

    /// Makes `children` follow `parent` (or nothing), as one undo step.
    pub(crate) fn reparent_many(&mut self, ctx: &mut Ctx, children: &[Entity], parent: Option<Entity>) {
        let linked = ctx.edit(|ed, ctx| ed.set_parents(ctx, children, parent));
        self.report(linked);
    }

    /// The asset browser: meshes, prefabs and materials to drag into the
    /// world, scenes to open.
    pub(crate) fn asset_browser(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        if ui
            .small_button("⟳ list again")
            .on_hover_text("Read assets/ again, and the materials of the meshes loaded since")
            .clicked()
        {
            self.scene.assets = None;
        }
        let assets = self.scene.assets.get_or_insert_with(|| editor::browse(ctx)).clone();
        let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
        let source = |ui: &mut Ui, id: (&str, &str), payload: AssetDrag, text: String, tip: &str| {
            ui.dnd_drag_source(egui::Id::unique(id), payload, |ui| {
                ui.add(egui::Label::new(text).sense(Sense::click_and_drag()))
            })
            .inner
            .on_hover_text(tip.to_string());
        };
        if cfg!(feature = "3d") {
            ui.label(RichText::new("Meshes").strong());
            ui.horizontal_wrapped(|ui| {
                for path in &assets.meshes {
                    source(ui, ("mesh", path), AssetDrag::Mesh(path.clone()), name(path), path);
                }
            });
        }
        ui.label(RichText::new("Prefabs").strong());
        ui.horizontal_wrapped(|ui| {
            for path in &assets.prefabs {
                source(ui, ("prefab", path), AssetDrag::Prefab(path.clone()), name(path), path);
            }
        });
        if !assets.materials.is_empty() {
            ui.label(RichText::new("Materials").strong())
                .on_hover_text("Of the mesh files loaded so far: drop one on a model to paint it");
            ui.horizontal_wrapped(|ui| {
                for (mesh, index, material) in &assets.materials {
                    let text = if material.is_empty() {
                        format!("{} #{index}", name(mesh))
                    } else {
                        material.clone()
                    };
                    let payload = AssetDrag::Material {
                        mesh: mesh.clone(),
                        index: *index,
                    };
                    let id = format!("{mesh}#{index}");
                    source(ui, ("material", &id), payload, text, mesh);
                }
            });
        }
        ui.label(RichText::new("Scenes").strong());
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            for path in &assets.scenes {
                if ui
                    .small_button(name(path))
                    .on_hover_text(format!("Open {path}: replaces the world"))
                    .clicked()
                {
                    open = Some(path.clone());
                }
            }
        });
        if let Some(path) = open {
            self.open_file(ctx, &path);
        }
    }

    /// An asset dropped over the world at window point `at`, if one was
    /// released there this frame. Returns whether one was.
    pub(crate) fn drop_asset(&mut self, ui: &Ui, ctx: &mut Ctx, at: Vec2) -> bool {
        let released = ui.input(|i| i.pointer.primary_released());
        if !released || ui.ctx().is_pointer_over_egui() {
            return false;
        }
        let Some(asset) = egui::DragAndDrop::take_payload::<AssetDrag>(ui.ctx()) else {
            return false;
        };
        let placed = self.place_asset(ctx, &asset, at);
        if let Some(e) = self.report(placed) {
            self.select(Some(e), false);
        }
        true
    }

    /// Places `asset` where window point `at` points: in 3D on the ground
    /// (y = 0, snapped when snapping is on), in 2D at that world point.
    /// A material paints the model under the point.
    pub(crate) fn place_asset(
        &mut self,
        ctx: &mut Ctx,
        asset: &AssetDrag,
        at: Vec2,
    ) -> Result<Entity, crate::error::Error> {
        #[cfg(feature = "3d")]
        if self.scene.active3d || matches!(asset, AssetDrag::Mesh(_) | AssetDrag::Material { .. }) {
            use crate::edit3d::{Ray, ground_point, pick, snap};
            let ray = Ray::from_screen(&ctx.scene3d.camera, at);
            let mut point = ground_point(&ray, 0.0, 10.0);
            let s = self.scene.gizmo.snap;
            if s.on {
                point = point.map(|v| snap(v, s.step));
            }
            let model_under = |ctx: &Ctx, what: &str| {
                pick(&ctx.world, &ctx.gfx.assets3d, &ray, &[])
                    .map(|h| h.entity)
                    .filter(|&e| ctx.world.get::<crate::render::Model>(e).is_some())
                    .ok_or_else(|| {
                        crate::error::Error::new(
                            crate::error::ErrorKind::NotFound,
                            format!("drop {what} on a model to paint it"),
                        )
                    })
            };
            return match asset {
                AssetDrag::Mesh(path) => ctx.edit(|ed, ctx| ed.spawn_model(ctx, path, crate::d3::Transform::at(point))),
                AssetDrag::Prefab(path) => ctx.edit(|ed, ctx| ed.spawn_prefab(ctx, path, point)),
                AssetDrag::Material { mesh, index } => {
                    let target = model_under(ctx, "a material")?;
                    let value = serde_json::json!({ "mesh": mesh, "material": index });
                    ctx.edit(|ed, ctx| ed.set(ctx, target, "ModelMaterial", value))?;
                    Ok(target)
                }
                // An image on a model: the model drawn with a material of
                // that image (saved as `{ "texture": .. }`).
                AssetDrag::Texture(path) => {
                    let target = model_under(ctx, "an image")?;
                    let value = serde_json::json!({ "texture": path });
                    ctx.load_scene_assets(&serde_json::json!({ "ModelMaterial": value.clone() }))
                        .map_err(|e| e.with_path(path))?;
                    ctx.edit(|ed, ctx| ed.set(ctx, target, "ModelMaterial", value))?;
                    Ok(target)
                }
            };
        }
        match asset {
            AssetDrag::Prefab(path) => {
                let world_at = ctx.camera.screen_to_world(at);
                ctx.edit(|ed, ctx| ed.spawn_prefab(ctx, path, world_at))
            }
            #[cfg(feature = "editor")]
            AssetDrag::Texture(path) => {
                let world_at = ctx.camera.screen_to_world(at);
                ctx.edit(|ed, ctx| ed.spawn_sprite(ctx, path, world_at))
            }
            _ => Err(crate::error::Error::new(
                crate::error::ErrorKind::Unsupported,
                "meshes and materials need the `3d` feature",
            )),
        }
    }

    /// Delete and duplicate for the whole selection; redo.
    pub(crate) fn selection_keys(&mut self, ui: &Ui, ctx: &mut Ctx) -> bool {
        let (redo, delete, duplicate) = ui.input(|i| {
            use super::keys::Action;
            (
                self.keys.pressed(i, Action::Redo),
                self.keys.pressed(i, Action::Delete),
                self.keys.pressed(i, Action::Duplicate),
            )
        });
        if redo {
            let redone = ctx.edit(|ed, ctx| ed.redo(ctx));
            self.report(redone);
            return true;
        }
        let selection = self.selection();
        if selection.len() < 2 && !(self.scene.active3d && duplicate) {
            return false;
        }
        if delete {
            let deleted = ctx.edit(|ed, ctx| ed.delete_many(ctx, &selection));
            self.report(deleted);
            self.select(None, false);
            return true;
        }
        if duplicate {
            self.duplicate_selection(ctx);
            return true;
        }
        false
    }

    pub(crate) fn duplicate_selection(&mut self, ctx: &mut Ctx) {
        let selection = self.selection();
        self.duplicate(ctx, &selection);
    }
}

impl Panels {
    /// Copies `entities` (with what hangs off them) a little to the side, as
    /// one undo step, and selects the copies.
    pub(super) fn duplicate(&mut self, ctx: &mut Ctx, entities: &[Entity]) {
        #[cfg(feature = "3d")]
        let offset3 = editor::Offset3(DUPLICATE_OFFSET3);
        #[cfg(not(feature = "3d"))]
        let offset3 = editor::Offset3::ZERO;
        let copies = ctx.edit(|ed, ctx| ed.duplicate_many(ctx, entities, super::DUPLICATE_OFFSET, offset3));
        if let Some(copies) = self.report(copies) {
            self.select(None, false);
            for c in copies {
                self.select(Some(c), true);
            }
        }
    }
}

/// The 2D gizmo.
impl Panels {
    /// The 2D camera under window point `at`, as the world is drawn there.
    fn camera2d_at(ctx: &Ctx, at: Vec2) -> crate::camera2d::Camera2D {
        *crate::d2::View::camera_at(&ctx.camera, &ctx.views2d, at)
    }

    /// The selected entities the 2D gizmo moves: those with a 2D
    /// transform, without any whose parent is selected too (it carries
    /// them), with their world transforms, the primary one first.
    pub(super) fn gizmo_targets2(&self, ctx: &Ctx) -> Vec<(Entity, crate::d2::Transform)> {
        let selection = self.selection();
        selection
            .iter()
            .filter(|&&e| !editor::ancestors(&ctx.world, e).iter().any(|a| selection.contains(a)))
            .filter_map(|&e| ctx.world.get::<crate::d2::Transform>(e).map(|t| (e, *t)))
            .collect()
    }

    /// The 2D gizmo's middle (in the world) and axes for the selection.
    fn gizmo_frame2(&self, ctx: &Ctx) -> Option<(Vec2, [Vec2; 2])> {
        use crate::edit2d::{Mode, Space, axes};
        let targets = self.gizmo_targets2(ctx);
        let first = targets.first()?.1;
        let pivot = targets.iter().map(|(_, t)| t.position).sum::<Vec2>() / targets.len() as f32;
        let g = &self.scene.gizmo2;
        let space = if g.mode == Mode::Scale { Space::Local } else { g.space };
        Some((pivot, axes(space, first.rotation)))
    }

    /// The 2D gizmo laid out on screen.
    fn gizmo_layout2(&self, ctx: &Ctx) -> Option<crate::edit2d::Layout> {
        let (pivot, axes) = self.gizmo_frame2(ctx)?;
        let center = ctx.camera.world_to_screen(pivot);
        Some(crate::edit2d::layout(center, axes))
    }

    /// The 2D gizmo's handle under window point `at`.
    pub(super) fn gizmo_hit2(&self, ctx: &Ctx, at: Vec2) -> Option<crate::edit2d::Handle> {
        let layout = self.gizmo_layout2(ctx)?;
        crate::edit2d::hit(&layout, self.scene.gizmo2.mode, at)
    }

    /// Starts dragging `handle` of the selection's gizmo in `mode`, grabbed
    /// at window point `at`.
    pub(super) fn begin_gizmo_drag2(
        &mut self,
        ctx: &mut Ctx,
        mode: crate::edit2d::Mode,
        handle: crate::edit2d::Handle,
        at: Vec2,
    ) {
        let targets = self.gizmo_targets2(ctx);
        let entities: Vec<Entity> = targets.iter().map(|&(e, _)| e).collect();
        let camera = Self::camera2d_at(ctx, at);
        let size = crate::edit2d::GIZMO_PIXELS / camera.zoom.max(1e-6);
        let g = &self.scene.gizmo2;
        if let Some(drag) = crate::edit2d::Drag::begin(mode, handle, g.space, targets, camera.screen_to_world(at), size)
        {
            let before = editor::Before::of2d(&ctx.world, &entities);
            self.scene.gizmo2.drag = Some((drag, before));
        }
    }

    /// Moves what the drag holds to follow the mouse at window point `at`.
    pub(super) fn update_gizmo_drag2(&mut self, ctx: &mut Ctx, at: Vec2) {
        let Some((drag, _)) = &self.scene.gizmo2.drag else {
            return;
        };
        let camera = Self::camera2d_at(ctx, at);
        let world_at = camera.screen_to_world(at);
        let mut moved = drag.update(world_at, self.scene.gizmo2.snap);
        self.scene.gizmo2.guides = [None; 2];
        if self.scene.gizmo2.snap.to_entities
            && let Some(axes) = drag.align_axes()
            && let Some(&(first, t)) = moved.first()
        {
            let reach = ALIGN_PIXELS / camera.zoom.max(1e-6);
            let lined = crate::edit2d::align::align(shape2d(ctx, first, t), &others2d(ctx, &moved), reach, axes);
            for (_, t) in &mut moved {
                t.position += lined.shift;
            }
            self.scene.gizmo2.guides = lined.guides;
        }
        for (e, t) in moved {
            editor::place_world2d(&mut ctx.world, e, t);
        }
        editor::settle(&mut ctx.world);
    }

    /// Ends a 2D drag: one undo step for everything it changed (none if
    /// nothing moved).
    pub(super) fn end_gizmo_drag2(&mut self, ctx: &mut Ctx) {
        self.scene.gizmo2.guides = [None; 2];
        if let Some((_, before)) = self.scene.gizmo2.drag.take() {
            ctx.edit(|ed, ctx| ed.changed(&ctx.world, before));
        }
    }

    /// Move, Rotate and Scale (W, E, R) pick the 2D gizmo.
    pub(super) fn keys_2d(&mut self, ui: &Ui) {
        use crate::edit2d::Mode;
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (w, e, r) = ui.input(|i| {
            use super::keys::Action;
            (
                self.keys.pressed(i, Action::Move),
                self.keys.pressed(i, Action::Rotate),
                self.keys.pressed(i, Action::Scale),
            )
        });
        let g = &mut self.scene.gizmo2;
        if w {
            g.mode = Mode::Translate;
        } else if e {
            g.mode = Mode::Rotate;
        } else if r {
            g.mode = Mode::Scale;
        }
    }

    /// The 2D gizmo, over the world.
    /// The lines a dragged move lined up on (see
    /// [`Gizmo2::guides`]), across the view.
    pub(super) fn draw_guides2(&self, painter: &egui::Painter, ctx: &Ctx) {
        let [x, y] = self.scene.gizmo2.guides;
        let clip = painter.clip_rect();
        let stroke = Stroke::new(1.0, Color32::from_rgb(255, 80, 200));
        if let Some(x) = x {
            let at = ctx.camera.world_to_screen(Vec2::new(x, 0.0)).x;
            painter.line_segment([egui::pos2(at, clip.top()), egui::pos2(at, clip.bottom())], stroke);
        }
        if let Some(y) = y {
            let at = ctx.camera.world_to_screen(Vec2::new(0.0, y)).y;
            painter.line_segment([egui::pos2(clip.left(), at), egui::pos2(clip.right(), at)], stroke);
        }
    }

    pub(super) fn draw_gizmo2(&self, painter: &egui::Painter, ctx: &Ctx) {
        use crate::edit2d::{Handle, Mode};
        let Some(l) = self.gizmo_layout2(ctx) else {
            return;
        };
        let g = &self.scene.gizmo2;
        let active = g.drag.as_ref().map(|(d, _)| d.handle).or(g.hover);
        let mode = g.drag.as_ref().map_or(g.mode, |(d, _)| d.mode);
        let tint = |handle: Handle, base: Color32| {
            if active == Some(handle) { Color32::YELLOW } else { base }
        };
        let pos = |p: Vec2| egui::pos2(p.x, p.y);
        let center = pos(l.center);
        if mode == Mode::Rotate {
            painter.circle_stroke(
                center,
                l.radius,
                Stroke::new(2.5, tint(Handle::Ring, Color32::from_rgb(80, 130, 240))),
            );
            return;
        }
        let colors = [Color32::from_rgb(230, 70, 70), Color32::from_rgb(90, 200, 90)];
        for (i, &base) in colors.iter().enumerate() {
            let color = tint(Handle::Axis(i), base);
            let tip = pos(l.tips[i]);
            painter.line_segment([center, tip], Stroke::new(2.5, color));
            if mode == Mode::Translate {
                painter.circle_filled(tip, 5.0, color);
            } else {
                painter.rect_filled(egui::Rect::from_center_size(tip, egui::vec2(9.0, 9.0)), 0.0, color);
            }
        }
        painter.circle_filled(center, 6.0, tint(Handle::Center, Color32::WHITE));
    }
}

#[cfg(feature = "3d")]
impl Panels {
    /// The selected entities the gizmo moves: those with a 3D transform,
    /// without any whose parent is selected too (it carries them), with
    /// their world transforms, the primary one first.
    fn gizmo_targets(&self, ctx: &Ctx) -> Vec<(Entity, crate::d3::Transform)> {
        let selection = self.selection();
        selection
            .iter()
            .filter(|&&e| !editor::ancestors(&ctx.world, e).iter().any(|a| selection.contains(a)))
            .filter_map(|&e| ctx.world.get::<crate::d3::Transform>(e).map(|t| (e, *t)))
            .collect()
    }

    /// The gizmo's pivot and axes for the selection.
    fn gizmo_frame(&self, ctx: &Ctx) -> Option<(glam::Vec3, [glam::Vec3; 3])> {
        use crate::edit3d::{Mode, Space, axes};
        let targets = self.gizmo_targets(ctx);
        let first = targets.first()?.1;
        let pivot = targets.iter().map(|(_, t)| t.position).sum::<glam::Vec3>() / targets.len() as f32;
        let g = &self.scene.gizmo;
        let space = if g.mode == Mode::Scale { Space::Local } else { g.space };
        Some((pivot, axes(space, first.rotation)))
    }

    /// The mouse and keys in the world while editing in 3D: picking, gizmo
    /// drags, the fly camera, dropped assets, the gizmo and focus keys.
    pub(super) fn world_input_3d(&mut self, ui: &Ui, ctx: &mut Ctx) {
        use crate::edit3d::{Drag, Ray, fly, hit, layout};
        let input = ui.input(|i| {
            let p = &i.pointer;
            let key = |k| if i.key_down(k) { 1.0 } else { 0.0 };
            let step = glam::Vec3::new(
                key(Key::D) - key(Key::A),
                key(Key::E) - key(Key::Q),
                key(Key::W) - key(Key::S),
            );
            (
                p.latest_pos().map(|p| Vec2::new(p.x, p.y)),
                p.primary_pressed(),
                p.primary_down(),
                p.secondary_down(),
                p.middle_down(),
                Vec2::new(p.delta().x, p.delta().y),
                i.smooth_scroll_delta.y,
                (i.modifiers.shift, i.modifiers.command),
                step,
                i.stable_dt.min(0.1),
            )
        });
        let (pos, pressed, down, look, pan, delta, scroll, (shift, command), step, dt) = input;
        let Some(pos) = pos else { return };
        if self.drop_asset(ui, ctx, pos) {
            return;
        }
        let over_ui = ui.ctx().is_pointer_over_egui();
        let camera = &mut ctx.scene3d.camera;

        // The camera: right-drag looks and WASD/QE fly, middle-drag pans,
        // the wheel moves forward.
        self.scene.flying = look && (self.scene.flying || !over_ui);
        if self.scene.flying {
            let speed = if shift { FLY_SPEED * 4.0 } else { FLY_SPEED };
            fly(camera, delta, step * speed * dt);
        } else if pan && !over_ui {
            let px = crate::edit3d::pixel_size(camera, camera.position + camera.forward() * 10.0);
            fly(camera, Vec2::ZERO, glam::Vec3::new(-delta.x * px, delta.y * px, 0.0));
        }
        if scroll != 0.0 && !over_ui {
            fly(camera, Vec2::ZERO, glam::Vec3::new(0.0, 0.0, scroll * 0.02));
        }
        // A brush of an authoring window (terrain) paints instead.
        #[cfg(feature = "editor")]
        if !self.scene.flying && self.author_viewport(ui, ctx, pos) {
            return;
        }
        let camera = ctx.scene3d.camera;
        let ray = Ray::from_screen(&camera, pos);

        // A drag in progress follows the mouse until the button goes up.
        if let Some((drag, _)) = &self.scene.gizmo.drag {
            if down {
                // Terrain tiles from files settle when the drag ends.
                ctx.gfx.assets3d.terrain_files.held = Some(ctx.gfx.frame);
                if let Some(moved) = drag.update(&ray, self.scene.gizmo.snap) {
                    for (e, t) in moved {
                        editor::place_world3d(&mut ctx.world, e, t);
                    }
                    editor::settle(&mut ctx.world);
                }
                return;
            }
            self.end_gizmo_drag(ctx);
        }

        // The handle under the mouse.
        let g = &self.scene.gizmo;
        let frame = self.gizmo_frame(ctx);
        let hovered = frame
            .and_then(|(pivot, axes)| layout(&camera, g.mode, pivot, axes))
            .and_then(|l| hit(&l, g.mode, pos));
        self.scene.gizmo.hover = if over_ui { None } else { hovered };
        if !pressed || over_ui || self.scene.flying {
            return;
        }
        if let Some(handle) = self.scene.gizmo.hover {
            let targets = self.gizmo_targets(ctx);
            let entities: Vec<Entity> = targets.iter().map(|&(e, _)| e).collect();
            let g = &self.scene.gizmo;
            if let Some(drag) = Drag::begin(g.mode, handle, g.space, targets, camera.forward(), &ray) {
                let before = editor::Before::of3d(&ctx.world, &entities);
                self.scene.gizmo.drag = Some((drag, before));
                return;
            }
        }
        if let Some(path) = self.placing.clone() {
            let placed = self.place_asset(ctx, &AssetDrag::Prefab(path), pos);
            if let Some(e) = self.report(placed) {
                self.select(Some(e), false);
            }
            if !shift {
                self.placing = None;
            }
            return;
        }
        let picked = crate::edit3d::pick(&ctx.world, &ctx.gfx.assets3d, &ray, &[]).map(|h| h.entity);
        self.select(picked, shift || command);
    }

    /// Ends a gizmo drag: one undo step for everything it moved.
    pub(super) fn end_gizmo_drag(&mut self, ctx: &mut Ctx) {
        if let Some((_, before)) = self.scene.gizmo.drag.take() {
            ctx.edit(|ed, ctx| ed.changed(&ctx.world, before));
        }
        // Terrain tiles it moved settle now.
        ctx.gfx.assets3d.terrain_files.held = None;
    }

    /// Move, Rotate and Scale (W, E, R) pick the gizmo; Frame (F) frames
    /// the selection.
    pub(super) fn keys_3d(&mut self, ui: &Ui, ctx: &mut Ctx) {
        use crate::edit3d::Mode;
        if self.scene.flying || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (w, e, r, f) = ui.input(|i| {
            use super::keys::Action;
            (
                self.keys.pressed(i, Action::Move),
                self.keys.pressed(i, Action::Rotate),
                self.keys.pressed(i, Action::Scale),
                self.keys.pressed(i, Action::Frame),
            )
        });
        let g = &mut self.scene.gizmo;
        if w {
            g.mode = Mode::Translate;
        } else if e {
            g.mode = Mode::Rotate;
        } else if r {
            g.mode = Mode::Scale;
        }
        if f {
            self.focus(ctx);
        }
    }

    /// Moves the camera to frame the selection.
    pub(crate) fn focus(&self, ctx: &mut Ctx) {
        let spheres: Vec<(glam::Vec3, f32)> = self
            .selection()
            .iter()
            .filter_map(|&e| crate::edit3d::world_sphere(&ctx.world, &ctx.gfx.assets3d, e))
            .collect();
        let Some(&(first, _)) = spheres.first() else { return };
        let (lo, hi) = spheres.iter().fold((first, first), |(lo, hi), &(c, r)| {
            (lo.min(c - glam::Vec3::splat(r)), hi.max(c + glam::Vec3::splat(r)))
        });
        crate::edit3d::focus(&mut ctx.scene3d.camera, (lo + hi) * 0.5, (hi - lo).length() * 0.5);
    }

    /// Rings around the selected entities and the gizmo, drawn over the world.
    pub(super) fn highlight_3d(&self, ui: &Ui, ctx: &Ctx) {
        use crate::edit3d::{Handle, Mode, layout, pixel_size, world_sphere, world_to_screen};
        let camera = &ctx.scene3d.camera;
        let painter = ui
            .ctx()
            .layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::unique("inspector-gizmo"),
            ))
            // Only over the world: never over the panels around it.
            .with_clip_rect(ui.available_rect_before_wrap());
        let pos = |p: Vec2| egui::pos2(p.x, p.y);
        for (i, e) in self.selection().into_iter().enumerate() {
            let Some((center, radius)) = world_sphere(&ctx.world, &ctx.gfx.assets3d, e) else {
                continue;
            };
            let Some(at) = world_to_screen(camera, center) else {
                continue;
            };
            let r = (radius / pixel_size(camera, center)).clamp(6.0, 2000.0);
            let color = if i == 0 {
                Color32::from_rgb(255, 200, 40)
            } else {
                Color32::from_rgb(255, 230, 140)
            };
            painter.circle_stroke(pos(at), r, Stroke::new(1.5, color));
        }
        let Some((pivot, axes)) = self.gizmo_frame(ctx) else {
            return;
        };
        let g = &self.scene.gizmo;
        let Some(l) = layout(camera, g.mode, pivot, axes) else {
            return;
        };
        let active = g.drag.as_ref().map(|(d, _)| d.handle).or(g.hover);
        let colors = [
            Color32::from_rgb(230, 70, 70),
            Color32::from_rgb(90, 200, 90),
            Color32::from_rgb(80, 130, 240),
        ];
        let tint = |handle: Handle, base: Color32| {
            if active == Some(handle) { Color32::YELLOW } else { base }
        };
        let center = pos(l.center);
        match g.mode {
            Mode::Rotate => {
                for (i, ring) in l.rings.iter().enumerate() {
                    let points: Vec<egui::Pos2> = ring.iter().map(|&p| pos(p)).collect();
                    painter.add(egui::Shape::line(
                        points,
                        Stroke::new(2.0, tint(Handle::Axis(i), colors[i])),
                    ));
                }
            }
            Mode::Translate | Mode::Scale => {
                for (i, &base) in colors.iter().enumerate() {
                    let Some(tip) = l.tips[i] else { continue };
                    let color = tint(Handle::Axis(i), base);
                    painter.line_segment([center, pos(tip)], Stroke::new(2.5, color));
                    if g.mode == Mode::Translate {
                        painter.circle_filled(pos(tip), 5.0, color);
                    } else {
                        painter.rect_filled(egui::Rect::from_center_size(pos(tip), egui::vec2(9.0, 9.0)), 0.0, color);
                    }
                    if let Some(p) = l.planes[i] {
                        let c = tint(Handle::Plane(i), base.gamma_multiply(0.7));
                        painter.rect_filled(egui::Rect::from_center_size(pos(p), egui::vec2(10.0, 10.0)), 1.0, c);
                    }
                }
                painter.circle_filled(center, 6.0, tint(Handle::Center, Color32::WHITE));
            }
        }
    }
}

/// Without the `3d` feature there is no 3D view: these never run.
#[cfg(not(feature = "3d"))]
impl Panels {
    pub(super) fn world_input_3d(&mut self, _: &Ui, _: &mut Ctx) {}
    pub(super) fn keys_3d(&mut self, _: &Ui, _: &mut Ctx) {}
    pub(super) fn highlight_3d(&self, _: &Ui, _: &Ctx) {}
    pub(super) fn end_gizmo_drag(&mut self, _: &mut Ctx) {}
}

/// The button that tries a glTF scene that didn't load again.
#[cfg(feature = "editor")]
pub(crate) const UNLOADED_RETRY: &str = "Retry";

/// The error line for glTF scenes that didn't load when the document was
/// opened or that didn't spawn again at Stop, naming each file; `None`
/// when they all loaded.
pub(super) fn unloaded_line(unloaded: &[crate::editor::Unloaded]) -> Option<String> {
    let files: Vec<String> = unloaded.iter().map(|u| format!("{} ({})", u.file, u.why)).collect();
    match files.len() {
        0 => None,
        1 => Some(format!("a glTF scene didn't load and is left out: {}", files[0])),
        n => Some(format!(
            "{n} glTF scenes didn't load and are left out: {}",
            files.join("; ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prefab_mark_is_a_glyph_the_built_in_fonts_have() {
        let egui = egui::Context::default();
        egui.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        assert!(egui.fonts_mut(|f| f.has_glyph(&font, PREFAB_MARK)));
        assert!(
            !egui.fonts_mut(|f| f.has_glyph(&font, '▣')),
            "the control: a box the fonts lack"
        );
    }

    /// Runs one frame of `p` on a lasting egui context with these events.
    /// Held Ctrl/Shift come from the key events, as egui wants them.
    fn frame(egui: &egui::Context, p: &mut Panels, ctx: &mut Ctx, mut events: Vec<egui::Event>) {
        let held = events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .fold(egui::Modifiers::NONE, |a, b| a | b);
        events.insert(0, egui::Event::ModifiersChanged(held));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0))),
            events,
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| p.show(ui, ctx));
        out.textures_delta.clear();
    }
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    fn pointer(at: egui::Pos2) -> egui::Event {
        egui::Event::PointerMoved(at)
    }
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    fn button(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }
    fn key(key: Key, command: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: if command {
                egui::Modifiers::COMMAND
            } else {
                Default::default()
            },
        }
    }

    #[test]
    fn shift_clicks_build_a_selection_and_a_plain_click_replaces_it() {
        let mut p = Panels::default();
        let (a, b, c) = (Entity::from_bits(1), Entity::from_bits(2), Entity::from_bits(3));
        p.select(Some(a), false);
        p.select(Some(b), true);
        p.select(Some(c), true);
        assert_eq!(p.selection(), vec![c, a, b], "the last one added is the primary");
        p.select(Some(a), true);
        assert_eq!(p.selection(), vec![c, b], "adding a selected one takes it out");
        p.select(Some(b), false);
        assert_eq!(p.selection(), vec![b]);
        p.select(None, false);
        assert!(p.selection().is_empty());
    }

    #[test]
    fn several_selected_entities_are_deleted_and_undone_together() {
        let egui = egui::Context::default();
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        ctx.time.pause();
        let a = ctx.world.spawn((crate::d2::Transform::default(),));
        let b = ctx.world.spawn((crate::d2::Transform::at(Vec2::new(50.0, 0.0)),));
        let mut p = Panels::default();
        p.select(Some(a), false);
        p.select(Some(b), true);
        frame(&egui, &mut p, &mut ctx, vec![key(Key::Delete, false)]);
        assert_eq!(ctx.world.len(), 0);
        frame(&egui, &mut p, &mut ctx, vec![key(Key::Z, true)]);
        assert_eq!(ctx.world.len(), 2, "one undo brings both back");
        let shift_z = egui::Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        };
        frame(&egui, &mut p, &mut ctx, vec![shift_z]);
        assert_eq!(ctx.world.len(), 0, "Ctrl+Shift+Z redoes");
    }

    #[test]
    fn reparenting_from_the_hierarchy_refuses_loops_and_detaching_makes_a_root() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        let parent = ctx.world.spawn((crate::d2::Transform::default(),));
        let child = ctx.world.spawn((crate::d2::Transform::at(Vec2::new(4.0, 0.0)),));
        let mut p = Panels::default();
        p.reparent(&mut ctx, child, Some(parent));
        let nodes = editor::hierarchy(&ctx.world);
        assert_eq!(nodes[1].parent.map(|(e, _)| e), Some(parent));
        p.reparent(&mut ctx, parent, Some(child));
        assert!(p.error.as_deref().is_some_and(|e| e.contains("loop")), "{:?}", p.error);
        p.reparent(&mut ctx, child, None);
        assert!(editor::hierarchy(&ctx.world)[1].parent.is_none());
    }

    #[test]
    fn a_parents_label_leaves_out_its_children_list() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        let parent = ctx.world.spawn((crate::d2::Transform::default(),));
        let child = ctx.world.spawn((crate::d2::Transform::default(),));
        Panels::default().reparent(&mut ctx, child, Some(parent));
        assert!(ctx.world.get::<crate::hierarchy::Children>(parent).is_some());
        assert_eq!(label(&ctx, parent), "entity");
    }

    #[test]
    fn a_sprites_edges_are_lines_a_move_lines_up_with() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        // A 16 by 16 sprite (the texture is never drawn here).
        let tile = |_: &mut Ctx| {
            let mut s = crate::ecs::Sprite::new(crate::texture::Texture::new(0, 64, 64));
            s.region = Some(crate::camera::Rect {
                min: Vec2::ZERO,
                max: Vec2::new(16.0, 16.0),
            });
            s
        };
        let (a, b) = (tile(&mut ctx), tile(&mut ctx));
        let left = ctx.world.spawn((crate::d2::Transform::at(Vec2::new(0.0, 0.0)), a));
        let right = ctx.world.spawn((crate::d2::Transform::at(Vec2::new(19.0, 2.0)), b));
        let t = *ctx.world.get::<crate::d2::Transform>(right).unwrap();
        let shape = shape2d(&ctx, right, t);
        assert_eq!((shape.min, shape.max), (Vec2::new(11.0, -6.0), Vec2::new(27.0, 10.0)));
        let others = others2d(&mut ctx, &[(right, t)]);
        assert_eq!(others.len(), 1, "not itself");
        let lined = crate::edit2d::align::align(shape, &others, 4.0, [true; 2]);
        // Its left edge meets the other's right edge; the centres line up.
        assert_eq!(lined.shift, Vec2::new(-3.0, -2.0));
        let _ = left;
    }

    #[cfg(feature = "3d")]
    mod three {
        use super::*;
        use crate::d3::Transform as T3;
        use glam::{Vec3, vec3};

        /// A paused 3D world seen from (0, 6, 10) looking at the origin.
        fn scene() -> (egui::Context, Panels, Ctx) {
            let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
            ctx.time.pause();
            ctx.scene3d.camera.position = vec3(0.0, 6.0, 10.0);
            ctx.scene3d.camera.look_at(Vec3::ZERO);
            let egui = egui::Context::default();
            let mut panels = Panels::default();
            panels.scene.view3d = Some(true);
            frame(&egui, &mut panels, &mut ctx, vec![]);
            (egui, panels, ctx)
        }

        fn screen(ctx: &Ctx, p: Vec3) -> egui::Pos2 {
            let s = crate::edit3d::world_to_screen(&ctx.scene3d.camera, p).unwrap();
            egui::pos2(s.x, s.y)
        }

        /// Presses at `from`, moves to `to` and releases, a frame each.
        fn drag(egui: &egui::Context, p: &mut Panels, ctx: &mut Ctx, from: egui::Pos2, to: egui::Pos2) {
            frame(egui, p, ctx, vec![pointer(from)]);
            frame(egui, p, ctx, vec![button(from, true)]);
            frame(egui, p, ctx, vec![pointer(to)]);
            frame(egui, p, ctx, vec![button(to, false)]);
        }

        #[test]
        fn a_level_is_assembled_saved_and_reloaded_with_the_editor_alone() {
            let (egui, mut p, mut ctx) = scene();
            let path = format!("ponko-test-inspector-level-{}.json", std::process::id());
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join(&path);

            // Drag a house from the asset browser onto the ground in the middle.
            let middle = screen(&ctx, Vec3::ZERO);
            egui::DragAndDrop::set_payload(&egui, AssetDrag::Mesh("models/house.glb".into()));
            frame(&egui, &mut p, &mut ctx, vec![pointer(middle), button(middle, true)]);
            egui::DragAndDrop::set_payload(&egui, AssetDrag::Mesh("models/house.glb".into()));
            frame(&egui, &mut p, &mut ctx, vec![button(middle, false)]);
            let house = p.selected.expect("the dropped house is selected");
            assert!(ctx.world.get::<crate::render::Model>(house).is_some());
            assert!(
                ctx.world.get::<T3>(house).unwrap().position.length() < 1e-3,
                "on the ground under the mouse"
            );

            // Drag its X arrow two units along, with snapping on.
            p.scene.gizmo.snap.on = true;
            p.scene.gizmo.snap.step = 1.0;
            frame(&egui, &mut p, &mut ctx, vec![]);
            let on_arrow = {
                let l = crate::edit3d::layout(
                    &ctx.scene3d.camera,
                    crate::edit3d::Mode::Translate,
                    Vec3::ZERO,
                    crate::edit3d::axes(crate::edit3d::Space::World, glam::Quat::IDENTITY),
                )
                .unwrap();
                let at = l.center.lerp(l.tips[0].unwrap(), 0.7);
                egui::pos2(at.x, at.y)
            };
            let along = crate::edit3d::closest_on_axis(
                &crate::edit3d::Ray::from_screen(&ctx.scene3d.camera, Vec2::new(on_arrow.x, on_arrow.y)),
                Vec3::ZERO,
                Vec3::X,
            )
            .unwrap();
            let target = screen(&ctx, vec3(along + 2.2, 0.0, 0.0));
            drag(&egui, &mut p, &mut ctx, on_arrow, target);
            assert_eq!(p.selected, Some(house), "a gizmo drag doesn't change the selection");
            let moved = ctx.world.get::<T3>(house).unwrap().position;
            assert!(
                (moved - vec3(2.0, 0.0, 0.0)).length() < 1e-3,
                "{moved}: snapped to the grid"
            );

            // A second house, made a child of the first in the hierarchy, then
            // the first turned a quarter with the rotate gizmo's keys and numbers.
            let second = p
                .place_asset(
                    &mut ctx,
                    &AssetDrag::Mesh("models/house.glb".into()),
                    Vec2::new(middle.x, middle.y),
                )
                .unwrap();
            p.reparent(&mut ctx, second, Some(house));
            ctx.edit(|ed, ctx| ed.set_transforms3d(ctx, &[(house, T3::at(vec3(2.0, 0.0, -3.0)))]));
            assert!((ctx.world.get::<T3>(second).unwrap().position - vec3(0.0, 0.0, -3.0)).length() < 1e-3);

            // Undo the last move, redo it, and save to a scene file.
            frame(&egui, &mut p, &mut ctx, vec![key(Key::Z, true)]);
            assert!(
                (ctx.world.get::<T3>(second).unwrap().position).length() < 1e-3,
                "undo moved both back"
            );
            frame(&egui, &mut p, &mut ctx, vec![key(Key::Y, true)]);
            p.save_scene(&mut ctx, &path);
            let before = ctx.world.save().unwrap();
            let reloaded = ctx.load_scene(&path);
            let _ = std::fs::remove_file(&file);
            assert_eq!(p.error, None);
            assert_eq!(
                ctx.scene_file.as_deref(),
                Some(path.as_str()),
                "Save now writes there by default"
            );
            reloaded.unwrap();
            assert_eq!(before["entities"], ctx.world.save().unwrap()["entities"]);
            frame(&egui, &mut p, &mut ctx, vec![]);
            assert_eq!(p.selected, None, "the load cleared the selection");
        }

        #[test]
        fn clicking_picks_the_model_under_the_mouse_and_f_frames_it() {
            let (egui, mut p, mut ctx) = scene();
            let near = ctx.world.spawn((T3::at(vec3(-2.0, 0.0, 0.0)),));
            let far = ctx.world.spawn((T3::at(vec3(3.0, 0.0, -4.0)),));
            let at = screen(&ctx, vec3(3.0, 0.0, -4.0));
            frame(&egui, &mut p, &mut ctx, vec![pointer(at), button(at, true)]);
            frame(&egui, &mut p, &mut ctx, vec![button(at, false)]);
            assert_eq!(p.selected, Some(far));
            let shift_click = |at| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::SHIFT,
            };
            let at = screen(&ctx, vec3(-2.0, 0.0, 0.0));
            frame(
                &egui,
                &mut p,
                &mut ctx,
                vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
                    pointer(at),
                    shift_click(at),
                ],
            );
            frame(&egui, &mut p, &mut ctx, vec![button(at, false)]);
            assert_eq!(p.selection(), vec![near, far]);
            frame(&egui, &mut p, &mut ctx, vec![key(Key::F, false)]);
            let mid = screen(&ctx, vec3(0.5, 0.0, -2.0));
            assert!(
                (mid.x - 640.0).abs() < 1.0 && (mid.y - 360.0).abs() < 1.0,
                "framed: {mid:?}"
            );
            frame(&egui, &mut p, &mut ctx, vec![key(Key::E, false)]);
            assert_eq!(p.scene.gizmo.mode, crate::edit3d::Mode::Rotate);
        }

        #[test]
        fn right_drag_and_keys_fly_the_camera_and_the_game_never_sees_them() {
            let (egui, mut p, mut ctx) = scene();
            let start = ctx.scene3d.camera;
            let at = egui::pos2(300.0, 300.0);
            let right = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Default::default(),
            };
            frame(&egui, &mut p, &mut ctx, vec![pointer(at), right(true)]);
            frame(&egui, &mut p, &mut ctx, vec![pointer(egui::pos2(400.0, 300.0))]);
            assert!(p.scene.flying);
            assert!(
                ctx.scene3d.camera.forward().angle_between(start.forward()) > 0.2,
                "it turned"
            );
            frame(&egui, &mut p, &mut ctx, vec![right(false)]);
            assert!(!p.scene.flying);
            assert!(p.scene.claims_key(winit::keyboard::KeyCode::KeyW, false));
            assert!(!p.scene.claims_key(winit::keyboard::KeyCode::KeyP, false));
        }
    }
}
