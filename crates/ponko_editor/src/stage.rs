//! The world the views draw, made from a document: the engine in one of
//! the editor's textures. The stage follows the document, never the other
//! way round, and applies only what changed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use egui_wgpu::wgpu;
use ponko::anim::Skeleton;
use ponko::assets::{AssetGroup, AssetSource, GroupId, GroupState};
use ponko::embed::{self, Embedded};
use ponko::prelude::*;
use ponko::render::MeshData;
use ponko::{d2, d3};
use serde_json::{Value, json};

use crate::document::{self, Document, Id};
use crate::transform;
use crate::view::{Camera, Kind};

/// The window's GPU device, shared by egui and every stage.
#[derive(Clone)]
pub struct Gpu {
    engine: embed::Gpu,
    pub device: wgpu::Device,
    pub renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
}

impl Gpu {
    pub fn new(
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    ) -> Self {
        Self {
            engine: embed::Gpu::new(adapter, device.clone(), queue),
            device,
            renderer,
        }
    }
}

/// A project's assets folder, read by the engine's loading threads.
struct Folder(PathBuf);

impl AssetSource for Folder {
    fn id(&self) -> &str {
        "project"
    }

    fn contains(&self, name: &str) -> bool {
        self.path(name).is_ok_and(|path| path.is_file())
    }

    fn size(&self, name: &str) -> Option<u64> {
        self.path(name).ok()?.metadata().ok().map(|m| m.len())
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, ponko::error::Error> {
        let bytes = self.path(name).and_then(std::fs::read);
        bytes.map_err(|e| ponko::error::Error::from(e).with_path(name))
    }
}

impl Folder {
    /// Names stay inside the folder, whatever a level file says.
    fn path(&self, name: &str) -> std::io::Result<PathBuf> {
        let rel = Path::new(name);
        let inside = rel
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir));
        if inside && !name.contains(':') {
            Ok(self.0.join(rel))
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    }
}

/// The components of the engine itself, physics included.
pub fn components() -> Value {
    let game = Game::new("Components", 1, 1).physics(Vec2::ZERO).physics3d(Vec3::ZERO);
    let mut world = game.run_headless(0);
    let mut list = ponko::reflect::component_list(&mut world);
    for item in list["components"].as_array_mut().into_iter().flatten() {
        if item["default"].is_null()
            && let Some(name) = item["name"].as_str()
        {
            item["default"] = defaults(&mut world, name, &item["schema"]).unwrap_or_default();
        }
    }
    list
}

/// What the fields of component `name` are when they are left out, for one
/// that has no default as a whole because some can't be: a collider has a
/// friction, but no shape until it is given one.
fn defaults(world: &mut World, name: &str, schema: &Value) -> Option<Value> {
    let mut least = crate::schema::blank(schema);
    let entity = world.spawn((OnStage,));
    world.set_json(entity, name, least.clone()).ok()?;
    let fields: Vec<String> = least.as_object()?.keys().cloned().collect();
    for field in fields {
        let value = least.as_object_mut()?.remove(&field)?;
        // What is there already would lend its fields.
        let _ = world.remove_json(entity, name);
        if world.set_json(entity, name, least.clone()).is_err() {
            least.as_object_mut()?.insert(field, value);
        }
    }
    let _ = world.remove_json(entity, name);
    world.set_json(entity, name, least.clone()).ok()?;
    let mut whole: Value = world.get_json(entity, name).ok()?.into();
    whole.as_object_mut()?.retain(|field, _| least.get(field).is_none());
    Some(whole)
}

/// Marks the stage's entities, so one without components can be there.
#[derive(Component)]
struct OnStage;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum AssetKind {
    Texture,
    Mesh,
}

enum Loading {
    Running(GroupId),
    Done,
}

/// The shape of a mesh, for picking and boxes.
pub struct Shape {
    pub min: Vec3,
    pub max: Vec3,
    data: MeshData,
}

/// Components that name an asset, with the field.
const ASSET_FIELDS: [(&str, &str, AssetKind); 6] = [
    ("Sprite", "texture", AssetKind::Texture),
    ("ParticleEmitter2D", "texture", AssetKind::Texture),
    ("Animation", "texture", AssetKind::Texture),
    ("ModelMaterial", "texture", AssetKind::Texture),
    ("Model", "mesh", AssetKind::Mesh),
    ("ShadowMesh", "mesh", AssetKind::Mesh),
];

/// Components that change nothing in the drawn world.
const NOT_DRAWN: [&str; 4] = ["Children", "PrefabInstance", "PrefabParts", "EntityName"];

pub struct Stage {
    game: Embedded,
    gpu: Gpu,
    /// What the engine knows how to hold.
    reflected: HashSet<String>,
    /// Each entity as last applied.
    applied: HashMap<Id, Arc<document::Entity>>,
    loading: BTreeMap<(AssetKind, String), Loading>,
    /// Entities with a component whose asset is still loading.
    waiting: HashSet<Id>,
    /// What couldn't be shown: per entity and component, why.
    problems: BTreeMap<(Id, String), String>,
    shapes: HashMap<String, Option<Arc<Shape>>>,
    texture: Option<egui::TextureId>,
    drawn: Option<(Camera, [u32; 2], f32, bool)>,
    /// Frames still to draw although nothing changes.
    frames: u32,
    /// The sound that plays, and its file.
    heard: Option<(String, Sound, Playing)>,
}

impl Stage {
    /// An empty stage with the assets of the project whose folder is given.
    pub fn new(gpu: &Gpu, assets: Option<&Path>) -> Result<Self, String> {
        let mut game = Game::new("Level", 64, 64)
            .hot_reload(false)
            .debug_draw(true)
            .embed(&gpu.engine, 64, 64)
            .map_err(|e| e.to_string())?;
        let ctx = game.ctx();
        if let Some(assets) = assets {
            ctx.assets.add_background_source(Folder(assets.to_path_buf()));
        }
        ctx.assets.set_group_frame_budget(6.0);
        let reflected = ctx.world.reflected_components();
        let reflected = reflected.into_iter().map(str::to_string).collect();
        Ok(Self {
            game,
            gpu: gpu.clone(),
            reflected,
            applied: HashMap::new(),
            loading: BTreeMap::new(),
            waiting: HashSet::new(),
            problems: BTreeMap::new(),
            shapes: HashMap::new(),
            texture: None,
            drawn: None,
            frames: 0,
        })
    }

    /// Why component `name` of `id` isn't shown, if something is wrong.
    pub fn problem(&self, id: Id, name: &str) -> Option<&str> {
        self.problems.get(&(id, name.to_string())).map(String::as_str)
    }

    /// Component `name` of `id` as the engine holds it, with every field.
    pub fn value(&mut self, id: Id, name: &str) -> Option<Value> {
        let world = &mut self.game.ctx().world;
        world.get_json(Entity::from_bits(id), name).ok()?.into()
    }

    pub fn problems(&self) -> impl Iterator<Item = (Id, &str, &str)> {
        self.problems
            .iter()
            .map(|((id, component), why)| (*id, component.as_str(), why.as_str()))
    }

    /// How many assets are loaded and asked for, while some are missing.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let done = self.loading.values().filter(|l| matches!(l, Loading::Done)).count();
        (done < self.loading.len()).then_some((done, self.loading.len()))
    }

    /// Brings the world up to date with `doc`, leaving out `hidden`.
    pub fn sync(&mut self, doc: &mut Document, hidden: &HashSet<Id>) {
        let changed = doc.take_changes();
        let settled = self.pump_assets();
        if changed.is_empty() && (self.waiting.is_empty() || !settled) {
            return;
        }
        let mut ids: Vec<Id> = changed.into_iter().collect();
        if settled {
            ids.extend(self.waiting.drain());
        }
        ids.sort_unstable();
        ids.dedup();
        self.frames = self.frames.max(2);
        // All of them first: they may refer to each other.
        let ctx = self.game.ctx();
        for &id in &ids {
            let entity = Entity::from_bits(id);
            if doc.entity(id).is_some() && !ctx.world.is_alive(entity) && !ctx.world.spawn_at(entity, (OnStage,)) {
                let why = "the engine can't give it its id".to_string();
                self.problems.insert((id, "EntityName".into()), why);
            }
        }
        for id in ids {
            self.apply(id, doc.entity(id).filter(|_| !hidden.contains(&id)));
        }
        self.game.ctx().world.update_hierarchy();
    }

    /// Makes entity `id` of the world what `now` says. A removed or hidden
    /// one stays without components: its id must be free to come back.
    fn apply(&mut self, id: Id, now: Option<&Arc<document::Entity>>) {
        let entity = Entity::from_bits(id);
        let before = self.applied.remove(&id).unwrap_or_default();
        let empty = Arc::default();
        let after = now.unwrap_or(&empty);
        self.problems.retain(|(of, _), _| *of != id);
        let ctx = self.game.ctx();
        if !ctx.world.is_alive(entity) {
            return;
        }
        for name in before.components.keys() {
            if !after.has(name) && self.reflected.contains(name) {
                let _ = ctx.world.remove_json(entity, name);
            }
        }
        let mut held_back = Vec::new();
        for (name, value) in &after.components {
            if !self.reflected.contains(name) || NOT_DRAWN.contains(&name.as_str()) {
                continue;
            }
            if before.get(name) == Some(value) {
                continue;
            }
            // One that names no file yet: loading nothing would only fail.
            if value.get("path").is_some_and(|path| path == "") {
                let _ = self.game.ctx().world.remove_json(entity, name);
                continue;
            }
            if self.wants_asset(name, value) {
                self.waiting.insert(id);
                held_back.push(name.clone());
                continue;
            }
            let ctx = self.game.ctx();
            // Fields the new value leaves out go back to their defaults.
            let _ = ctx.world.remove_json(entity, name);
            let mut named = serde_json::Map::new();
            named.insert(name.clone(), value.clone());
            let loaded = ctx.load_scene_assets(&Value::Object(named)).map_err(|e| e.to_string());
            let set = |ctx: &mut Ctx| {
                ctx.world
                    .set_json(entity, name, value.clone())
                    .map_err(|e| e.to_string())
            };
            if let Err(why) = loaded.and_then(|()| set(ctx)) {
                self.problems.insert((id, name.clone()), why);
            } else if name == "Model" {
                // A game poses its figures by itself; here they stand still.
                let mesh = value.get("mesh").and_then(Value::as_str);
                match mesh.and_then(|mesh| ctx.gfx.try_load_skeleton(mesh).ok()) {
                    Some(skeleton) => {
                        ctx.world.insert(entity, skeleton);
                    }
                    None => {
                        ctx.world.remove::<Skeleton>(entity);
                    }
                }
            }
        }
        if now.is_some() {
            let mut applied = after.clone();
            if !held_back.is_empty() {
                let applied = Arc::make_mut(&mut applied);
                applied.components.retain(|name, _| !held_back.contains(name));
            }
            self.applied.insert(id, applied);
        }
    }

    /// Whether `component` must wait for an asset; starts loading it.
    fn wants_asset(&mut self, component: &str, value: &Value) -> bool {
        let mut waits = false;
        for (of, field, kind) in ASSET_FIELDS {
            let Some(name) = value.get(field).and_then(Value::as_str).filter(|_| of == component) else {
                continue;
            };
            let key = (kind, name.to_string());
            match self.loading.get(&key) {
                Some(Loading::Done) => {}
                Some(Loading::Running(_)) => waits = true,
                None => {
                    let group = AssetGroup::new(format!("{kind:?} {name}"));
                    let group = match kind {
                        AssetKind::Texture => group.texture(name),
                        AssetKind::Mesh => group.mesh(name),
                    };
                    let id = self.game.ctx().assets.start_group(group);
                    self.loading.insert(key, Loading::Running(id));
                    waits = true;
                }
            }
        }
        waits
    }

    /// Goes on loading; whether something finished (or failed) just now.
    fn pump_assets(&mut self) -> bool {
        if self.progress().is_none() {
            return false;
        }
        let ctx = self.game.ctx();
        ctx.pump_asset_groups();
        let mut settled = false;
        for state in self.loading.values_mut() {
            if let Loading::Running(group) = state
                && !matches!(ctx.assets.group_state(*group), GroupState::Loading)
            {
                // A failed one is reported when its component is applied.
                *state = Loading::Done;
                settled = true;
            }
        }
        settled
    }

    /// Whether [`draw`](Self::draw) has something to do by itself.
    pub fn is_busy(&self) -> bool {
        self.frames > 0 || self.progress().is_some()
    }

    /// Draws the world through `camera` at `size` pixels, if anything
    /// changed since the last time, and returns the picture.
    pub fn draw(&mut self, camera: &Camera, size: [u32; 2], scale: f32, look: &Look) -> Option<egui::TextureId> {
        let now = (*camera, size, scale, look.grid);
        if self.drawn != Some(now) {
            self.frames = self.frames.max(1);
            self.drawn = Some(now);
        }
        if self.frames == 0 {
            return self.texture;
        }
        self.frames -= 1;
        self.game.resize(size[0], size[1], scale);
        let ctx = self.game.ctx();
        ctx.gfx.clear(look.background);
        camera.apply(ctx);
        // With lamps in a 2D level, what they don't reach would be black.
        let lamps = ctx.world.query::<&d2::PointLight>().count()
            + ctx.world.query::<&d2::SpotLight>().count()
            + ctx.world.query::<&d2::DirectionalLight>().count();
        let ambient = (lamps > 0).then_some(Color::rgb(0.45, 0.45, 0.5));
        ctx.gfx.set_ambient_light2d(ambient);
        if camera.kind == Kind::Solid && look.grid {
            grid_3d(ctx, camera, look);
        }
        self.game.frame(0.0);
        let view = self.game.view()?;
        let mut renderer = self.gpu.renderer.write();
        let filter = wgpu::FilterMode::Linear;
        match self.texture {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(&self.gpu.device, &view, filter, id),
            None => self.texture = Some(renderer.register_native_texture(&self.gpu.device, &view, filter)),
        }
        self.texture
    }

    /// Plays the sound of file `name`, or stops it if it is what plays.
    pub fn hear(&mut self, name: &str) -> Result<(), String> {
        let ctx = self.game.ctx();
        if let Some((before, sound, playing)) = self.heard.take() {
            let on = ctx.audio.is_playing(playing);
            ctx.audio.stop(playing);
            // Read again next time: the file may have changed.
            ctx.free(sound);
            if on && before == name {
                return Ok(());
            }
        }
        self.game.open_audio();
        let audio = &mut self.game.ctx().audio;
        let sound = audio.try_load_stream(name).map_err(|e| e.to_string())?;
        let playing = audio.play(sound);
        self.heard = Some((name.to_string(), sound, playing));
        Ok(())
    }

    /// The file of the sound that plays.
    pub fn heard(&mut self) -> Option<&str> {
        let (name, _, playing) = self.heard.as_ref()?;
        if !self.game.ctx().audio.is_playing(*playing) {
            return None;
        }
        // The mixer notices the end with a frame.
        self.frames = self.frames.max(1);
        Some(name)
    }

    /// The engine's 3D camera as last drawn with, for rays and projections
    /// in points from the view's corner.
    pub fn camera_3d(&mut self) -> &d3::Camera {
        &self.game.ctx().scene3d.camera
    }

    /// The corners of what `id` draws in 2D, in the world; `None` if it
    /// draws nothing the editor can measure.
    pub fn quad_2d(&mut self, doc: &Document, id: Id) -> Option<[Vec2; 4]> {
        let at = transform::world_2d(doc, id)?;
        let sprite = doc.component(id, "Sprite")?;
        let size = self.sprite_size(sprite)?;
        let pivot = sprite.get("pivot").and_then(Value::as_array);
        let pivot = |i: usize| pivot.and_then(|p| p.get(i)?.as_f64()).unwrap_or(0.5) as f32;
        let pivot = vec2(pivot(0), pivot(1));
        let turn = Vec2::from_angle(at.rotation);
        let corners = [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)];
        Some(corners.map(|c| at.position + turn.rotate((c - pivot) * size * at.scale)))
    }

    fn sprite_size(&mut self, sprite: &Value) -> Option<Vec2> {
        if let Some(region) = sprite.get("region").filter(|r| r.is_object()) {
            let corner = |name: &str, i: usize| region.get(name)?.get(i)?.as_f64().map(|v| v as f32);
            let min = vec2(corner("min", 0)?, corner("min", 1)?);
            return Some(vec2(corner("max", 0)?, corner("max", 1)?) - min);
        }
        let name = sprite.get("texture")?.as_str()?;
        let key = (AssetKind::Texture, name.to_string());
        if !matches!(self.loading.get(&key), Some(Loading::Done)) {
            return None;
        }
        let texture = self.game.ctx().gfx.try_load_texture(name).ok()?;
        Some(vec2(texture.width() as f32, texture.height() as f32))
    }

    /// The shape of the mesh `id` shows.
    pub fn shape(&mut self, doc: &Document, id: Id) -> Option<Arc<Shape>> {
        let name = doc.component(id, "Model")?.get("mesh")?.as_str()?;
        let key = (AssetKind::Mesh, name.to_string());
        if !matches!(self.loading.get(&key), Some(Loading::Done)) {
            return None;
        }
        if let Some(known) = self.shapes.get(name) {
            return known.clone();
        }
        let gfx = &mut self.game.ctx().gfx;
        if let Ok(skeleton) = gfx.try_load_skeleton(name) {
            // Its corners are placed by its joints: a box around these.
            let shape = figure(&skeleton).map(Arc::new);
            self.shapes.insert(name.to_string(), shape.clone());
            return shape;
        }
        let data = gfx.try_load_mesh_data(name).ok();
        let shape = data.filter(|d| !d.positions.is_empty()).map(|data| {
            let min = data.positions.iter().copied().fold(Vec3::INFINITY, Vec3::min);
            let max = data.positions.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
            Arc::new(Shape { min, max, data })
        });
        self.shapes.insert(name.to_string(), shape.clone());
        shape
    }

    /// The sphere around what `id` draws in 3D: center and radius.
    pub fn sphere(&mut self, doc: &Document, id: Id) -> Option<(Vec3, f32)> {
        let at = transform::world_3d(doc, id)?;
        let placed = |center: Vec3, radius: f32| {
            (
                at.matrix().transform_point3(center),
                radius * at.scale.abs().max_element(),
            )
        };
        let name = doc.component(id, "Model")?.get("mesh")?.as_str()?;
        let key = (AssetKind::Mesh, name.to_string());
        if !matches!(self.loading.get(&key), Some(Loading::Done)) {
            return None;
        }
        let gfx = &mut self.game.ctx().gfx;
        if gfx.try_load_skeleton(name).is_ok() {
            let shape = self.shape(doc, id)?;
            return Some(placed(
                (shape.min + shape.max) / 2.0,
                (shape.max - shape.min).length() / 2.0,
            ));
        }
        let mesh = gfx.try_load_mesh(name).ok()?;
        let (center, radius) = gfx.mesh_bounds(mesh)?;
        Some(placed(center, radius))
    }
}

/// A box around a figure at rest, from where its joints are.
fn figure(skeleton: &Skeleton) -> Option<Shape> {
    let joints = 0..skeleton.joints().len();
    let points: Vec<Vec3> = joints
        .map(|i| skeleton.joint_matrix(i).transform_point3(Vec3::ZERO))
        .collect();
    let min = points.iter().copied().reduce(Vec3::min)?;
    let max = points.iter().copied().reduce(Vec3::max)?;
    // Skin and clothes are around the joints.
    let skin = Vec3::splat((max - min).max_element() * 0.08);
    let (min, max) = (min - skin, max + skin);
    let mut data = MeshData::cube(1.0);
    for point in &mut data.positions {
        *point = min + (*point + Vec3::splat(0.5)) * (max - min);
    }
    Some(Shape { min, max, data })
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(id) = self.texture {
            self.gpu.renderer.write().free_texture(&id);
        }
    }
}

impl Shape {
    /// How far along the ray it meets the shape placed at `at`.
    pub fn hit(&self, at: &d3::Transform, from: Vec3, dir: Vec3) -> Option<f32> {
        let to_local = at.matrix().inverse();
        let (from, dir) = (to_local.transform_point3(from), to_local.transform_vector3(dir));
        let corner = |i: u32| self.data.positions.get(i as usize).copied();
        let mut best: Option<f32> = None;
        for face in self.data.indices.as_chunks::<3>().0 {
            let [Some(a), Some(b), Some(c)] = face.map(corner) else {
                continue;
            };
            if let Some(t) = ray_triangle(from, dir, a, b, c)
                && best.is_none_or(|best| t < best)
            {
                best = Some(t);
            }
        }
        best
    }

    /// The corners of its box placed at `at`: the lower four, then the
    /// upper four above them.
    pub fn corners(&self, at: &d3::Transform) -> [Vec3; 8] {
        let (a, b) = (self.min, self.max);
        [
            vec3(a.x, a.y, a.z),
            vec3(b.x, a.y, a.z),
            vec3(b.x, a.y, b.z),
            vec3(a.x, a.y, b.z),
            vec3(a.x, b.y, a.z),
            vec3(b.x, b.y, a.z),
            vec3(b.x, b.y, b.z),
            vec3(a.x, b.y, b.z),
        ]
        .map(|p| at.matrix().transform_point3(p))
    }
}

fn ray_triangle(from: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let p = dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = (from - a) / det;
    let u = s.dot(p);
    let q = s.cross(ab);
    let v = dir.dot(q);
    let t = ac.dot(q);
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0).then_some(t)
}

/// How the views look, from the theme.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub background: Color,
    pub grid: bool,
    pub line: Color,
    pub axes: [Color; 3],
}

/// The ground grid, one unit to a square near the camera and ten further
/// away, hidden by what stands on it.
fn grid_3d(ctx: &mut Ctx, camera: &Camera, look: &Look) {
    let far = camera.distance.max(1.0);
    let cell = 10f32.powf((far / 12.0).log10().ceil().max(0.0));
    let middle = camera.pivot();
    let center = (middle / (cell * 10.0)).round() * cell * 10.0;
    let half = 40;
    let faint = |alpha: f32| Color::rgba(look.line.r, look.line.g, look.line.b, alpha);
    let reach = half as f32 * cell;
    for i in -half..=half {
        let at = i as f32 * cell;
        // Fading out towards the edge of the grid.
        let near = 1.0 - (i as f32 / half as f32).abs();
        let strong = i % 10 == 0;
        let color = faint(if strong { 0.34 } else { 0.13 } * near.sqrt());
        let (x, z) = (center.x + at, center.z + at);
        if x.abs() > cell * 0.01 {
            ctx.debug
                .line(vec3(x, 0.0, center.z - reach), vec3(x, 0.0, center.z + reach), color)
                .depth_tested();
        }
        if z.abs() > cell * 0.01 {
            ctx.debug
                .line(vec3(center.x - reach, 0.0, z), vec3(center.x + reach, 0.0, z), color)
                .depth_tested();
        }
    }
    let axis = |c: Color| Color::rgba(c.r, c.g, c.b, 0.8);
    ctx.debug
        .line(
            vec3(center.x - reach, 0.0, 0.0),
            vec3(center.x + reach, 0.0, 0.0),
            axis(look.axes[0]),
        )
        .depth_tested();
    ctx.debug
        .line(
            vec3(0.0, 0.0, center.z - reach),
            vec3(0.0, 0.0, center.z + reach),
            axis(look.axes[2]),
        )
        .depth_tested();
}

/// A new entity showing asset `name` at a place, by the asset's kind.
pub fn entity_for_asset(name: &str, at: Place) -> Option<document::Entity> {
    let kind = crate::project::kind_of(name);
    let value = match (kind, at) {
        (crate::project::AssetKind::Image, Place::Flat(at)) => json!({
            "Transform2D": transform::write_2d(&d2::Transform::at(at)),
            "Sprite": { "texture": name },
        }),
        (crate::project::AssetKind::Model, Place::Solid(at)) => json!({
            "Transform3D": transform::write_3d(&d3::Transform::at(at)),
            "Model": { "mesh": name },
        }),
        _ => return None,
    };
    Some(document::Entity::new(value))
}

/// A point in a 2D or a 3D level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Flat(Vec2),
    Solid(Vec3),
}
