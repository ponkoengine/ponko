//! Each frame: the visible [`Model`]s, as GPU instances grouped by mesh, and
//! the models that cast shadows into the sun's shadow map.

use glam::{Mat4, Vec3, Vec4};

use super::lights::{LightShadows, MAX_LIGHT_SHADOW_VIEWS};
use super::retained::{self, Lists, Tracked, Transients};
use super::{
    Assets3D, Camera3D, Lighting, LodFadeTime, LodGroup, LodHysteresis, LodPick, LodRenderer, LodSettings, LodShadow,
    Model, ModelMaterial, ModelMaterials, ReceivesDecals, ShadowMesh, ShadowOnly, SkinFrame, TerrainTile, Transform3D,
    linear,
};
use crate::hierarchy::Hidden;
use ponko_ecs::{Changed, Or, QueryFilter, Tick, With, Without, World};
use std::sync::Arc;

/// Default width and height of each of the sun's shadow maps, in texels.
#[doc(hidden)]
pub const SHADOW_MAP_SIZE: u32 = 2048;
/// Smallest and largest sun shadow map a game may ask for.
#[doc(hidden)]
pub const MIN_SHADOW_RESOLUTION: u32 = 256;
#[doc(hidden)]
pub const MAX_SHADOW_RESOLUTION: u32 = 4096;

/// The most shadow cascades: shadow maps, each covering a stretch of the
/// view further out than the one before.
#[doc(hidden)]
pub const MAX_CASCADES: usize = 4;
/// Shadow views: the sun's cascades in `0..MAX_CASCADES`, then point and
/// spot lights' views.
#[doc(hidden)]
pub const MAX_SHADOW_VIEWS: usize = MAX_CASCADES + super::lights::MAX_LIGHT_SHADOW_VIEWS;

/// One drawn model, as the GPU reads it: the model matrix's columns, and the
/// tint in linear color.
///
/// The model matrix is affine, so its fourth row is always (0, 0, 0, 1):
/// its first slot holds the decal layers the model takes, its second
/// the instance's crossfade (see [`Instance3D::with_fade`]), its third
/// the model's [`Lightmapped`](super::Lightmapped) entry plus one (0: none)
/// and its fourth the instance's emissive strength (see
/// [`Instance3D::emissive`]; 1, as an affine matrix has it, unless a game
/// set one), which costs no more instance data.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct Instance3D {
    pub model: [[f32; 4]; 4],
    pub color: [f32; 4],
}

impl Instance3D {
    /// The same, dithered for a crossfade: `fade` is 0 for none (drawn
    /// whole), else the share of pixels kept (0 to 1): positive for the
    /// level fading in, and negative for the one fading out, which keeps the
    /// pixels the other doesn't (`-(1 - fade)` for a level that is `fade`
    /// of the way to the other). The shader reads it from the second column's `w`.
    #[doc(hidden)]
    pub fn with_fade(mut self, fade: f32) -> Self {
        self.model[1][3] = fade;
        self
    }

    /// The crossfade set by [`with_fade`](Self::with_fade).
    #[doc(hidden)]
    pub fn fade(&self) -> f32 {
        self.model[1][3]
    }

    /// Whether the transform mirrors the mesh (one or three negative
    /// scales, its parents' included): every triangle is then turned
    /// around, and its outside faces the camera clockwise.
    #[inline]
    #[doc(hidden)]
    pub fn mirrored(&self) -> bool {
        let axis = |c: usize| Vec3::new(self.model[c][0], self.model[c][1], self.model[c][2]);
        axis(0).cross(axis(1)).dot(axis(2)) < 0.0
    }

    /// What the shader multiplies the material's emissive color and map
    /// by for this instance ([`ModelEmissive`](super::ModelEmissive), an
    /// instance batch's per-instance emissive): the matrix's fourth column's
    /// `w`, which an affine matrix has at 1, so an instance nobody set one
    /// for glows as its material says.
    #[doc(hidden)]
    pub fn emissive(&self) -> f32 {
        self.model[3][3]
    }

    /// The same, with the emissive strength set (see [`emissive`](Self::emissive)).
    #[doc(hidden)]
    pub fn with_emissive(mut self, emissive: f32) -> Self {
        self.model[3][3] = emissive;
        self
    }
}

/// The renderer uploads the instances that changed since the frame before;
/// two of them with up to this many unchanged ones between go in one write.
#[doc(hidden)]
pub const INSTANCE_BRIDGE: usize = 15;

/// Set in the mesh id of a run whose instances are crossfading (dithered):
/// their depth and shadow passes run a fragment shader for the dither.
#[doc(hidden)]
pub const FADED: u32 = 1 << 31;
/// Set in the mesh id of a run whose instances' transforms mirror the mesh
/// (see [`Instance3D::mirrored`]): they draw with the pipelines that take
/// the other winding as the front.
#[doc(hidden)]
pub const MIRRORED: u32 = 1 << 30;
/// Every flag a run's mesh id may carry: `id & !RUN_FLAGS` is the mesh.
#[doc(hidden)]
pub const RUN_FLAGS: u32 = FADED | MIRRORED;
/// The grid camera-relative rendering's render origin snaps to, in metres:
/// it moves only when the camera crosses a line of it, and any position
/// near the camera minus it is exact in `f32`.
pub(crate) const RENDER_ORIGIN_GRID: f32 = 1024.0;

/// The render origin for a camera at `camera`: its x and z on the
/// [`RENDER_ORIGIN_GRID`], y 0 (heights stay absolute).
#[doc(hidden)]
pub fn render_origin_of(camera: Vec3) -> Vec3 {
    let snap = |v: f32| (v / RENDER_ORIGIN_GRID).round() * RENDER_ORIGIN_GRID;
    Vec3::new(snap(camera.x), 0.0, snap(camera.z))
}

/// `camera` measured from `origin`: its position less `origin` (exact for
/// a camera near a render origin), the rest as it is.
#[doc(hidden)]
pub fn camera_from(camera: &Camera3D, origin: Vec3) -> Camera3D {
    let mut near = *camera;
    near.position -= origin;
    near
}

/// `t` measured from `origin`: its position less `origin`, before it is
/// turned and scaled, so what it places near `origin` keeps `f32`'s
/// precision there.
#[doc(hidden)]
pub fn transform_from(t: &Transform3D, origin: Vec3) -> Transform3D {
    Transform3D {
        position: t.position - origin,
        ..*t
    }
}

/// What a world's models are drawn with besides their materials' plain
/// pipelines. Once set it stays: what was there may come back.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub struct DrawNeeds {
    /// It has groups with levels of detail, which can crossfade.
    pub crossfade: bool,
    /// A model fades by itself ([`ModelFade`](super::ModelFade)).
    pub model_fade: bool,
    /// A model's transform mirrors its mesh.
    pub mirrored: bool,
}

impl DrawNeeds {
    pub fn add(&mut self, other: Self) {
        self.crossfade |= other.crossfade;
        self.model_fade |= other.model_fade;
        self.mirrored |= other.mirrored;
    }
}

/// A model that is no entity's: a scattered piece taken out of its instance
/// batch while something is seen through it.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub struct LooseModel {
    /// The same from frame to frame, and no other's.
    pub key: u64,
    pub mesh: super::Mesh,
    pub transform: Mat4,
    pub color: crate::color::Color,
    /// The share of its pixels the main camera draws.
    pub fade: super::ModelFade,
    pub cast_shadows: bool,
}

/// How a view draws the [`LooseModel`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub enum DrawLoose {
    /// Not at all: they aren't in its world.
    #[default]
    None,
    /// Whole, as if they were still in their batch.
    Whole,
    /// With their fade: the main camera's view. Their shadows stay whole.
    Faded,
}

/// [`DrawNeeds`] noted from the tasks that work the models out.
#[derive(Default)]
#[doc(hidden)]
pub struct NotedNeeds {
    model_fade: std::sync::atomic::AtomicBool,
    mirrored: std::sync::atomic::AtomicBool,
}

impl NotedNeeds {
    /// Notes a model with this scale and dither.
    #[inline]
    pub fn note(&self, scale: Vec3, fade: f32) {
        use std::sync::atomic::Ordering::Relaxed;
        if scale.x * scale.y * scale.z < 0.0 {
            self.mirrored.store(true, Relaxed);
        }
        if fade != 0.0 {
            self.model_fade.store(true, Relaxed);
        }
    }

    pub fn get(&self) -> DrawNeeds {
        use std::sync::atomic::Ordering::Relaxed;
        DrawNeeds {
            crossfade: false,
            model_fade: self.model_fade.load(Relaxed),
            mirrored: self.mirrored.load(Relaxed),
        }
    }
}

/// This frame's 3D drawing. `instances` holds the models each view draws
/// (the camera, then every shadow view), each mesh's in a block of their
/// own; `runs` and `shadow_runs` say where each mesh's instances are. Kept
/// between frames: a model keeps its place in `instances` while a view
/// draws it, and a frame only works out what changed (see
/// [`retained`](super::retained)), without allocating once warm.
#[derive(Default)]
#[doc(hidden)]
pub struct Frame3D {
    /// The renderer was last prepared with a scene that had something to
    /// draw. Until a frame prepares it with an empty scene, it draws that
    /// frame's passes, views and models again (`Ctx::prepare_3d`).
    pub prepared_content: bool,
    /// The mesh slots that cast no shadow, ascending (instance batches
    /// look them up per level and view).
    pub static_shadowless: Vec<u32>,
    /// The instances the runs point into. Between the blocks (and past a
    /// block's instances, where it has room to grow) are instances no run
    /// draws.
    pub instances: Vec<Instance3D>,
    pub environment: Option<super::EnvironmentMap>,
    pub probes: [super::probe::ProbeUniform; 4],
    pub probe_uploads: Vec<(u32, std::sync::Arc<Vec<u16>>)>,
    pub probe_bakes: Vec<(u32, [u32; 6])>,
    /// This frame's steps of automatic probe refreshes.
    pub probe_refresh: Vec<super::probe::RefreshStep>,
    pub particles: super::particles::ParticleFrame,
    /// The rain or snow round this frame's camera
    /// (`SceneSettings::precipitation`): the main view's, a window view's
    /// or a target camera's own.
    pub precipitation: Option<super::PrecipitationDraw>,
    /// What material shaders read as `ponko_weather()` (`Weather::shader_values`).
    pub weather: [f32; 4],
    /// The part of the precipitation's map round this frame's camera
    /// (`ponko_weather_amount` in material shaders).
    pub weather_map: super::MapWindow,
    /// What keeps wetness and snow off the surfaces round this frame's camera.
    pub shelter: Option<super::Shelter>,
    pub lights: super::lights::LightGrid,
    /// Projected decals, in the lights' grid.
    pub decals: super::projected::DecalGrid,
    /// The decal texture array's id, when the game set one.
    pub decal_array: Option<u32>,
    /// (mesh id, first instance, count) for the camera, in mesh order.
    pub runs: Vec<(u32, u32, u32)>,
    /// The same for each shadow view (see [`MAX_SHADOW_VIEWS`]); empty
    /// without shadows.
    pub shadow_runs: [Vec<(u32, u32, u32)>; MAX_SHADOW_VIEWS],
    pub view_proj: Mat4,
    /// Draw this frame camera-relative (`Graphics::set_camera_relative`):
    /// set before [`collect`](Self::collect), for the main view only.
    pub camera_relative: bool,
    /// Camera-relative rendering's render origin, worked out by
    /// [`collect`](Self::collect): the camera's position on a
    /// [`RENDER_ORIGIN_GRID`] grid across the ground (y stays 0), or zero.
    pub render_origin: Vec3,
    /// The camera's view-projection measured from `render_origin`, built
    /// from the camera's position minus it (exact), not from `view_proj`.
    pub relative_view_proj: Mat4,
    /// A target camera's culling box `(min, max)`: only what reaches into
    /// it is drawn for the camera (`TargetCamera::cull_box`). Set before
    /// [`collect`](Self::collect); `None` for the main view.
    pub cull_box: Option<(Vec3, Vec3)>,
    /// A target camera's culling rectangle in its normalized view: the
    /// camera's culling frustum is cropped to it (`TargetCamera::cull_rect`).
    /// Set before [`collect`](Self::collect); `None` for the main view.
    pub cull_rect: Option<(glam::Vec2, glam::Vec2)>,
    /// A target camera's mesh swaps (`TargetCamera::mesh_swaps`) as mesh
    /// ids `(from, to)`, sorted by `from`, `to` [`SWAPPED_OUT`] for none.
    /// Set before [`collect`](Self::collect); empty for the main view.
    pub mesh_swaps: Vec<(u32, u32)>,
    /// A target camera's layer reach (`TargetCamera::layer_reach`): layer
    /// bits and distance. Set before [`collect`](Self::collect); `None`
    /// for the main view.
    pub layer_reach: Option<(u32, f32)>,
    /// The main view's entities around the camera
    /// (`SceneSettings::around_camera`), sorted: drawn only into the shadow
    /// maps. Set before [`collect`](Self::collect); empty for other views.
    pub unseen: Vec<ponko_ecs::Entity>,
    /// How this view draws the loose models (`Assets3D::loose`). Set before
    /// [`collect`](Self::collect).
    pub loose: DrawLoose,
    /// A collect-only target camera's frame (`TargetCamera::collect_only`):
    /// set before [`collect`](Self::collect), which then brings only the
    /// plain models (what it keeps between frames) up to date with the
    /// world. What a frame works out from scratch whenever it draws (level
    /// of detail groups, terrain tiles, skinned models, shadow-only casters,
    /// particles, lights, decals) is left as it was until the camera draws.
    pub models_only: bool,
    /// Whether the models of particles ([`ParticleSettings3D::mesh`](super::ParticleSettings3D::mesh))
    /// on the camera's layers are drawn one by one: the view model's frame.
    pub model_particles: bool,
    /// The camera's near and far planes, for turning depth into distance
    /// (depth of field). Zero until a camera sets them: the renderer then
    /// uses a default camera's.
    pub camera_planes: (f32, f32),
    /// The camera's vertical field of view in radians (frame generation
    /// reads it); 0 until a camera sets it.
    pub camera_fov_y: f32,
    /// How many cascades are drawn: 0 without shadows.
    pub cascades: usize,
    /// The sun's shadow map size, the largest light shadow view's and the
    /// lights' shadow atlas's this frame, in texels: what `Lighting` asks
    /// for, within the GPU's limit.
    pub shadow_size: u32,
    pub light_shadow_size: u32,
    pub light_atlas: u32,
    /// How many point and spot light shadow views `Lighting` allows (0 with
    /// shadows off).
    pub light_budget: usize,
    /// The largest texture the GPU makes (0: not known yet).
    pub size_limit: u32,
    /// How many point and spot light shadow views are drawn (their matrices
    /// are `lights.shadow_views`).
    pub light_views: usize,
    /// Each cascade's view-projection, from the sun.
    pub sun_view_proj: [Mat4; MAX_CASCADES],
    /// Each cascade's size, in world units per shadow-map texel.
    pub cascade_texel: [f32; MAX_CASCADES],
    /// Which cascades were fitted to the camera anew this frame, one bit
    /// each: the rest hold the box an earlier frame drew them in (see
    /// `Lighting::shadow_refresh`). Every cascade lists its casters either
    /// way; the renderer keeps a cascade's map while it is placed the same
    /// and its casters are unchanged (see `shadow_generations`).
    pub redrawn: u32,
    /// `Lighting::shadow_lag` with far cascades held (`shadow_refresh`
    /// above 1): the renderer keeps a held cascade's map whatever its
    /// casters do (the cascades not in `redrawn`).
    pub shadow_lag: bool,
    /// Per shadow view, a number that changes whenever the casters it lists
    /// change (another instance, mesh or material override) and never comes
    /// back: the renderer keeps a view whose number is the one it drew it
    /// with without comparing its casters again.
    pub shadow_generations: [u64; MAX_SHADOW_VIEWS],
    /// What the world's models are drawn with, seen or not.
    pub needs: DrawNeeds,
    /// The [`Overrides::numbering`] of the last frame: when it differs, what an
    /// override id stands for may have changed, so every shadow view counts
    /// as changed.
    last_numbering: u64,
    /// What each far cascade's shadow map holds, from the frame that drew it.
    cascade_cache: [Option<CachedCascade>; MAX_CASCADES],
    /// Counts frames, for taking turns redrawing the far cascades.
    frame_number: u32,
    /// The sun direction the cascades were last drawn from and the
    /// `Lighting::shadow_sun_step` it was held with (see [`hold_sun`]);
    /// `None` without a step or shadows.
    held_sun: Option<(Vec3, f32)>,
    /// The screen effects to run, in order: (effect, material).
    pub effects: Vec<(u32, u32)>,
    /// The target effects to run, in order: (effect, target texture, material).
    pub target_effects: Vec<(u32, u32, u32)>,
    /// The compute passes to run, in order: (compute, target texture, material).
    pub computes: Vec<(u32, u32, u32)>,
    /// The scene compute passes to run, in order, after the lit frame is
    /// settled: as `computes`.
    pub scene_computes: Vec<(u32, u32, u32)>,
    /// How many instances the camera draws.
    pub visible: usize,
    /// How many instances the camera and this frame's shadow views draw.
    pub drawn: usize,
    /// How many models some view holds (the camera's, or a shadow view's,
    /// whether this frame draws it again or keeps its map), each once.
    pub models: usize,
    /// An earlier frame's depth to cull hidden models with, when the camera
    /// has [`occlusion_culling`](Camera3D::occlusion_culling) on.
    pub occlusion: Option<super::occlusion::OcclusionGrid>,
    /// How many models (and shadow-only casters) in view were culled as
    /// hidden this frame.
    pub occluded: usize,
    /// What each target camera draws, in `RenderPasses::target_cameras` order (only
    /// the main frame has these).
    pub views: Vec<ViewFrame>,
    /// Target cameras' frames not drawn this frame, kept with what they
    /// collected so a camera that draws every few frames (a reflection on
    /// a cadence) doesn't start from nothing each time.
    pub spare_views: Vec<ViewFrame>,
    /// The other window views' cameras (`SceneSettings::views`): the sun's
    /// cascades are fitted around their views too, and shadow casters are
    /// kept for all of them, so every view reads this frame's shadow maps.
    /// Empty with one view (only the main frame has these).
    pub shadow_views: Vec<Camera3D>,
    /// What each window view (`SceneSettings::views`) draws, in order: a
    /// frame of its own camera, kept between frames as this one is (only
    /// the main frame has these).
    pub window_views: Vec<Frame3D>,
    /// What the view-model camera draws (`SceneSettings::view_model`):
    /// the held items, without shadow casters. `None` without a view model
    /// (only the main frame has this).
    pub view_model: Option<Box<Frame3D>>,
    /// The light the sky gave last, and what it was worked out from.
    pub sky_light: Option<(Lighting, super::Sky, super::SkyLight)>,
    /// This frame's skinned models (only the main frame has these; target
    /// cameras draw the same). In `runs`, skinned model `k` is mesh id
    /// `assets.bounds.len() + k`.
    pub skins: SkinFrame,
    /// The global LOD settings to select with (set by the engine each frame).
    pub lod: LodSettings,
    /// The wind this frame (set by the engine each frame).
    pub wind: super::WindNow,
    /// Which models moved since last frame (when temporal antialiasing is on).
    pub motion: super::motion::Motion,
    /// Global illumination's probes and what they draw, when it's on (only
    /// the main frame has this).
    pub gi: Option<Box<super::gi::GiFrame>>,
    /// Tests: what the probes' views leave out, as they did before they
    /// saw it (for before/after images).
    #[cfg(any(test, feature = "test-support"))]
    pub gi_leave_out: super::gi::GiLeaveOut,
    /// The meshes drawn with other materials than their own (a
    /// [`ModelMaterial`], [`ModelMaterials`] or both), each combination
    /// once. In `runs`, entry `k` is mesh id `override_base + k`. Every
    /// frame collected with the same [`SkinFrame`] has the same table.
    pub material_overrides: Arc<Overrides>,
    /// The first mesh id of `material_overrides`: past the meshes and the
    /// skinned models.
    pub override_base: u32,
    /// `ctx.debug`'s 3D lines this frame (only the main frame has these).
    pub debug_lines: crate::render::line_lists::GpuLines,
    /// Each view's instances, and what they were collected from.
    lists: Lists,
    tracked: Tracked,
    transients: Transients,
    /// Per shadow-only caster, which passes see it (see `collect`), kept
    /// between frames.
    flags: Vec<u32>,
    /// Per LOD group: what the camera picked, which passes see any of it,
    /// and how many of its renderers the occlusion grid hid.
    lod_picks: Vec<(LodPick, u32, u32)>,
    /// Per LOD group, in query order: the entity and the pick it showed
    /// last frame, for [`LodHysteresis`]. Each frame (main camera, render
    /// target) keeps its own.
    lod_held: Vec<(Option<ponko_ecs::Entity>, LodPick)>,
    /// Seconds since this frame was last collected, for groups with a
    /// [`LodFadeTime`] and light shadows that pass from one light to another
    /// (set by the engine each frame). `None`: no clock, so they switch at
    /// once.
    pub lod_dt: Option<f32>,
}

/// A mesh drawn with other materials than its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub struct MaterialOverride {
    pub mesh: u32,
    /// The material of every part ([`ModelMaterial`]), or `u32::MAX`: each
    /// part's own.
    pub material: u32,
    /// Its per-part materials ([`ModelMaterials`]), which win over
    /// `material`: where they start in [`Overrides::parts`], and how many.
    pub parts: (u32, u32),
}

impl MaterialOverride {
    /// No override: every part's own material.
    pub const NONE: (u32, (u32, u32)) = (u32::MAX, (0, 0));

    /// The material `part` is drawn with: its entry in `parts` (this
    /// override's slice of the per-part list, sorted by part), else the
    /// whole-mesh `material`, else its `own`. An id that isn't one of the
    /// game made falls through the same way.
    pub fn resolve(material: u32, parts: &[(u32, u32)], part: usize, own: u32, was_made: impl Fn(u32) -> bool) -> u32 {
        let listed = parts
            .binary_search_by_key(&(part as u32), |&(p, _)| p)
            .ok()
            .map(|at| parts[at].1);
        [listed, Some(material)]
            .into_iter()
            .flatten()
            .find(|&m| was_made(m))
            .unwrap_or(own)
    }
}

/// The [`MaterialOverride`]s of a world. An entry keeps its place (and with
/// it the mesh id its models are drawn with) for as long as a model uses it,
/// whatever is added or goes. Kept by an [`OverrideKeeper`].
#[derive(Default, Clone)]
#[doc(hidden)]
pub struct Overrides {
    pub list: Vec<MaterialOverride>,
    /// `(part, material)` of every distinct per-part list, each sorted by
    /// part, and what those with names are in the meshes that have them.
    pub parts: Vec<(u32, u32)>,
    /// The first mesh id past the meshes and the skinned models: entry `k`
    /// is drawn as mesh `base + k`. With room to spare, so another mesh or
    /// character doesn't move it.
    pub base: u32,
    /// Another number whenever an id that a model may still use stands for
    /// something else. No other table has it.
    pub numbering: u64,
    /// Each distinct per-part list's place in `parts`.
    sets: Vec<(u32, u32)>,
    /// A list's hash to its number in `sets` (a clash takes the next hash).
    set_index: std::collections::HashMap<u64, u32, super::far_cells::Fast>,
    /// (mesh, material, list number) to its place in `list`. Looked up for
    /// every changed model with an override, so with a fast hash.
    index: std::collections::HashMap<(u32, u32, u32), u32, super::far_cells::Fast>,
}

/// Keeps a world's [`Overrides`] from frame to frame, looking only at the
/// models that changed. One for every frame collected with the same
/// [`SkinFrame`], so their ids are the same.
pub(crate) struct OverrideKeeper {
    /// What the last frames draw with: changed in place once they let go.
    table: Arc<Overrides>,
    /// The meshes of the lists with names, and a hash of the names of their
    /// parts when the lists were numbered.
    named: Vec<(u32, u64)>,
    /// Entries no model used at the last full look, to give out again.
    free: Vec<u32>,
    /// Per entry: whether a model used it (only during a full look).
    used: Vec<bool>,
    /// How many entries were in use at the last full look.
    kept: usize,
    /// The world it follows, and up to which change tick; `None`: the next
    /// frame looks at every model.
    since: Option<(u64, Tick)>,
    /// The world whose changes are recorded for it.
    tracking: u64,
}

impl Default for OverrideKeeper {
    /// Allocates nothing: a frame takes its [`SkinFrame`] out and leaves a
    /// new one in its place.
    fn default() -> Self {
        static EMPTY: std::sync::LazyLock<Arc<Overrides>> = std::sync::LazyLock::new(Default::default);
        Self {
            table: Arc::clone(&EMPTY),
            named: Vec::new(),
            free: Vec::new(),
            used: Vec::new(),
            kept: 0,
            since: None,
            tracking: 0,
        }
    }
}

/// Entries that may be added before every model is looked at for the ones that
/// nothing uses any more.
const OVERRIDES_SPARE: usize = 256;
/// Per-part materials kept at most before the table is made anew.
const OVERRIDE_PARTS: usize = 1 << 16;

/// Calls `each` with the mesh slot and overrides of every model, LOD renderer
/// and terrain level that has one, of those that `M`, `G` and `T` let through.
fn each_override<M: QueryFilter, G: QueryFilter, T: QueryFilter>(
    world: &mut World,
    since: Tick,
    mut each: impl FnMut(u32, Option<&ModelMaterial>, Option<&ModelMaterials>),
) {
    type Overridden = Or<(With<ModelMaterial>, With<ModelMaterials>)>;
    // Switched off or not: it may be switched on again unchanged.
    world
        .query::<(&Model, Option<&ModelMaterial>, Option<&ModelMaterials>)>()
        .filter::<Overridden>()
        .filter::<M>()
        .include_disabled()
        .since(since)
        .for_each(|(m, o, parts)| each(m.mesh.slot(), o, parts));
    world
        .query::<(&LodGroup, Option<&ModelMaterial>, Option<&ModelMaterials>)>()
        .filter::<Overridden>()
        .filter::<G>()
        .include_disabled()
        .since(since)
        .for_each(|(g, o, parts)| {
            for r in g.levels.iter().flat_map(|l| &l.renderers) {
                each(r.mesh.slot(), o, parts);
            }
        });
    world
        .query::<(&TerrainTile, Option<&ModelMaterial>, Option<&ModelMaterials>)>()
        .filter::<Overridden>()
        .filter::<T>()
        .include_disabled()
        .since(since)
        .for_each(|(tile, o, parts)| {
            for lod in tile.lods {
                each(lod.slot(), o, parts);
            }
        });
}

fn name_hash(keys: &[u32]) -> u64 {
    keys.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &k| {
        (h ^ u64::from(k)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl OverrideKeeper {
    /// The table brought up to date with `world`, in which mesh ids below
    /// `ids` are taken. `track`: have the world record changes, so that later
    /// calls look only at them.
    pub fn follow(&mut self, world: &mut World, assets: &Assets3D, ids: u32, track: bool) -> Arc<Overrides> {
        self.catch_up(world, assets, ids, track);
        Arc::clone(&self.table)
    }

    fn catch_up(&mut self, world: &mut World, assets: &Assets3D, ids: u32, track: bool) {
        if ids > self.table.base || self.table.numbering == 0 {
            let table = Arc::make_mut(&mut self.table);
            table.base = (ids + ids / 4 + 1).next_multiple_of(256);
            table.renumbered();
        }
        if track && self.tracking != world.id() {
            world.track_changes::<Model>();
            world.track_changes::<ModelMaterial>();
            world.track_changes::<ModelMaterials>();
            world.track_changes::<LodGroup>();
            world.track_changes::<TerrainTile>();
            self.tracking = world.id();
            self.since = None;
        }
        // The names of a mesh's parts changed: its lists mean other parts.
        let renamed = |&(mesh, keys): &(u32, u64)| name_hash(assets.part_keys(mesh)) != keys;
        let crowded = self.table.parts.len() > OVERRIDE_PARTS;
        if self.since.is_some_and(|(id, _)| id != world.id()) || crowded || self.named.iter().any(renamed) {
            self.clear();
        }
        // The tick ends before the models are looked at: what is written from
        // here on is seen by the next frame.
        let tracked = self.tracking == world.id();
        let look = tracked.then(|| (world.id(), world.advance_change_tick()));
        let since = self.since.filter(|&(_, tick)| tick >= world.history_start());
        self.since = look;
        if since.is_none() && tracked {
            self.look_at_all(world, assets);
            return;
        }
        if let Some((_, since)) = since {
            self.look_at_changed(world, assets, since);
        } else {
            each_override::<(), (), ()>(world, Tick::default(), |mesh, o, parts| {
                self.add(assets, mesh, o, parts);
            });
        }
        if self.table.list.len() - self.free.len() > self.kept * 2 + OVERRIDES_SPARE {
            self.look_at_all(world, assets);
        }
    }

    /// Adds what the models written since `since` use.
    fn look_at_changed(&mut self, world: &mut World, assets: &Assets3D, since: Tick) {
        type Written<T> = Or<(Changed<T>, Changed<ModelMaterial>, Changed<ModelMaterials>)>;
        each_override::<Written<Model>, Written<LodGroup>, Written<TerrainTile>>(world, since, |mesh, o, parts| {
            self.add(assets, mesh, o, parts);
        });
        // One of two overrides taken off leaves the other alone.
        let removed = world.removed_since::<ModelMaterial>(since);
        for &e in removed.iter().chain(world.removed_since::<ModelMaterials>(since)) {
            let (o, parts) = (world.get::<ModelMaterial>(e), world.get::<ModelMaterials>(e));
            if o.is_none() && parts.is_none() {
                continue;
            }
            if let Some(m) = world.get::<Model>(e) {
                self.add(assets, m.mesh.slot(), o, parts);
            }
            for r in (world.get::<LodGroup>(e).into_iter()).flat_map(|g| g.levels.iter().flat_map(|l| &l.renderers)) {
                self.add(assets, r.mesh.slot(), o, parts);
            }
            for lod in world.get::<TerrainTile>(e).into_iter().flat_map(|t| t.lods) {
                self.add(assets, lod.slot(), o, parts);
            }
        }
    }

    /// Adds what any model uses, and frees what none does.
    fn look_at_all(&mut self, world: &mut World, assets: &Assets3D) {
        self.used.clear();
        self.used.resize(self.table.list.len(), false);
        each_override::<(), (), ()>(world, Tick::default(), |mesh, o, parts| {
            if let Some(k) = self.add(assets, mesh, o, parts) {
                if self.used.len() <= k as usize {
                    self.used.resize(k as usize + 1, false);
                }
                self.used[k as usize] = true;
            }
        });
        let used = &self.used;
        self.free.clear();
        self.kept = used.iter().filter(|used| **used).count();
        if self.kept == used.len() {
            return;
        }
        let table = Arc::make_mut(&mut self.table);
        table.index.retain(|_, k| used[*k as usize]);
        self.free
            .extend((0..used.len() as u32).rev().filter(|&k| !used[k as usize]));
        for &k in &self.free {
            table.list[k as usize] = MaterialOverride {
                mesh: 0,
                material: MaterialOverride::NONE.0,
                parts: MaterialOverride::NONE.1,
            };
        }
    }

    fn clear(&mut self) {
        let table = Arc::make_mut(&mut self.table);
        table.list.clear();
        table.parts.clear();
        table.sets.clear();
        table.set_index.clear();
        table.index.clear();
        table.renumbered();
        self.named.clear();
        self.free.clear();
        self.kept = 0;
        self.since = None;
    }

    /// Notes that `mesh` is drawn with these overrides: their place in
    /// `list`, if there is one.
    fn add(
        &mut self,
        assets: &Assets3D,
        mesh: u32,
        material: Option<&ModelMaterial>,
        listed: Option<&ModelMaterials>,
    ) -> Option<u32> {
        let parts = listed.map(ModelMaterials::raw).filter(|p| !p.is_empty());
        if material.is_none() && parts.is_none() {
            return None;
        }
        let material = material.map_or(u32::MAX, |m| m.0.id);
        if let Some(k) = self.table.find_ids(mesh, material, listed) {
            return Some(k); // as nearly always
        }
        let table = Arc::make_mut(&mut self.table);
        let set = parts.map_or(u32::MAX, |p| table.add_set(p));
        let parts = match listed {
            _ if set == u32::MAX => (0, 0),
            // Names are other numbers in every mesh.
            Some(listed) if listed.has_names() => {
                let keys = assets.part_keys(mesh);
                if self.named.iter().all(|n| n.0 != mesh) {
                    self.named.push((mesh, name_hash(keys)));
                }
                listed.numbered(keys, &mut table.parts)
            }
            _ => table.sets[set as usize],
        };
        let entry = MaterialOverride { mesh, material, parts };
        let k = if let Some(k) = self.free.pop() {
            table.list[k as usize] = entry;
            k
        } else {
            table.list.push(entry);
            table.list.len() as u32 - 1
        };
        table.index.insert((mesh, material, set), k);
        Some(k)
    }

    /// The change tick up to which it has read `world`'s removals.
    pub fn changes_seen(&self, world: &World) -> Option<Tick> {
        self.since.filter(|&(id, _)| id == world.id()).map(|(_, tick)| tick)
    }
}

impl Overrides {
    fn renumbered(&mut self) {
        static NUMBERINGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.numbering = NUMBERINGS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    #[doc(hidden)]
    pub fn hash(parts: &[(u32, crate::render::Material)]) -> u64 {
        // FNV-1a: the lists are a few entries long.
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &(part, material) in parts {
            for v in [part, material.id] {
                h = (h ^ u64::from(v)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    }

    fn same(&self, set: u32, parts: &[(u32, crate::render::Material)]) -> bool {
        let (start, len) = self.sets[set as usize];
        let mine = &self.parts[start as usize..(start + len) as usize];
        mine.len() == parts.len() && mine.iter().zip(parts).all(|(a, b)| *a == (b.0, b.1.id))
    }

    /// The number of per-part list `parts`, if it was added.
    fn set_of(&self, parts: &[(u32, crate::render::Material)]) -> Option<u32> {
        let mut h = Self::hash(parts);
        loop {
            let &set = self.set_index.get(&h)?;
            if self.same(set, parts) {
                return Some(set);
            }
            h = h.wrapping_add(1);
        }
    }

    /// Its number, adding it if it's new.
    fn add_set(&mut self, parts: &[(u32, crate::render::Material)]) -> u32 {
        let mut h = Self::hash(parts);
        while let Some(&set) = self.set_index.get(&h) {
            if self.same(set, parts) {
                return set;
            }
            h = h.wrapping_add(1);
        }
        let set = self.sets.len() as u32;
        self.sets.push((self.parts.len() as u32, parts.len() as u32));
        self.parts.extend(parts.iter().map(|&(part, m)| (part, m.id)));
        self.set_index.insert(h, set);
        set
    }

    /// Where `mesh` with these overrides is in `list`, if it has any.
    fn find(&self, mesh: u32, material: Option<&ModelMaterial>, parts: Option<&ModelMaterials>) -> Option<u32> {
        self.find_ids(mesh, material.map_or(u32::MAX, |m| m.0.id), parts)
    }

    /// [`find`](Self::find) with the whole-mesh material by its id
    /// (`u32::MAX`: none).
    pub(crate) fn find_ids(&self, mesh: u32, material: u32, parts: Option<&ModelMaterials>) -> Option<u32> {
        let parts = parts.map(ModelMaterials::raw).filter(|p| !p.is_empty());
        if material == u32::MAX && parts.is_none() {
            return None;
        }
        let set = match parts {
            Some(p) => self.set_of(p)?,
            None => u32::MAX,
        };
        self.index.get(&(mesh, material, set)).copied()
    }

    /// The per-part list of entry `o`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn parts_of(&self, o: &MaterialOverride) -> &[(u32, u32)] {
        &self.parts[o.parts.0 as usize..(o.parts.0 + o.parts.1) as usize]
    }
}

/// What one target camera draws this frame.
#[derive(Default)]
#[doc(hidden)]
pub struct ViewFrame {
    /// The render target's texture id and size.
    pub target: u32,
    pub size: (u32, u32),
    pub camera: Vec3,
    /// Whether it draws particles, trails and lines.
    pub particles: bool,
    /// Whether it draws `ctx.debug`'s 3D lines and labels (its camera's
    /// `debug_draw`, see `Camera3D::draws_debug`).
    pub debug: bool,
    /// The camera as it draws (its viewport the target's size), which its
    /// 3D text faces; `None` until collected.
    pub eye: Option<Camera3D>,
    /// What it draws with: the camera's, tilted onto the clip plane.
    pub view_proj: Mat4,
    /// The same measured from its frame's render origin
    /// (`Frame3D::render_origin`, camera-relative rendering), built from
    /// the camera's position less it; `view_proj` with it off.
    pub relative_view_proj: Mat4,
    /// Only what reaches into this world box `(min, max)` is drawn
    /// (`TargetCamera::cull_box`).
    pub cull_box: Option<(Vec3, Vec3)>,
    /// Its background colour instead of the main view's clear colour and
    /// sky (`TargetCamera::clear`).
    pub clear: Option<crate::color::Color>,
    /// Its screen effects, in order: (effect, material).
    pub effects: Vec<(u32, u32)>,
    /// An item icon's view (`Graphics::render_icon`) draws a world of its own.
    /// It leaves out the game's batches and crowds, and the main view's sun
    /// shadows, fog, cloud shadows, reflection probes and global illumination.
    pub isolated: bool,
    /// Its models, without shadow casters (it uses the main view's).
    pub frame: Frame3D,
}

impl Frame3D {
    /// The world origin moved by `delta` (see `origin::shift`): what
    /// this frame keeps from earlier frames in world space (the far
    /// cascades' boxes, the occlusion grid, the motion's last matrices)
    /// is restated in the moved world, here and in every view frame it
    /// keeps.
    #[doc(hidden)]
    pub fn shift_origin(&mut self, delta: Vec3) {
        let back = Mat4::from_translation(delta);
        for cache in self.cascade_cache.iter_mut().flatten() {
            cache.view_proj *= back;
            cache.center -= delta;
        }
        if let Some(grid) = &mut self.occlusion {
            grid.shift_origin(delta);
        }
        self.motion.shift_origin(delta);
        for frame in self.window_views.iter_mut().chain(self.view_model.as_deref_mut()) {
            frame.shift_origin(delta);
        }
        for view in self.views.iter_mut().chain(&mut self.spare_views) {
            view.frame.shift_origin(delta);
        }
    }

    /// Lines up one view frame per target camera drawing this frame, in
    /// order of `targets` (their render targets' texture ids): each gets
    /// the frame its target had when it last drew, so what that frame
    /// collected and keeps between frames carries over. A camera that draws
    /// every few frames (a reflection on a cadence) would otherwise collect
    /// its whole view from nothing each time. A target drawing for the first
    /// time gets a fresh frame, never another target's: that one may have
    /// collected another world (an icon's) or another camera. Frames of
    /// cameras not drawing now wait in `spare_views` while `live` says
    /// their target still exists.
    #[doc(hidden)]
    pub fn reuse_views(&mut self, targets: impl Iterator<Item = u32>, live: impl Fn(u32) -> bool) {
        self.spare_views.append(&mut self.views);
        for target in targets {
            let view = match self.spare_views.iter().position(|v| v.target == target) {
                Some(at) => self.spare_views.swap_remove(at),
                None => ViewFrame::default(),
            };
            self.views.push(view);
        }
        self.spare_views.retain(|v| live(v.target));
    }

    /// Fills the frame with what the camera sees and, with shadows on,
    /// what's inside the sun's shadow box.
    pub fn collect(
        &mut self,
        world: &mut World,
        assets: &Assets3D,
        skins: &SkinFrame,
        camera: &Camera3D,
        lighting: &Lighting,
    ) {
        self.static_shadowless.clear();
        self.static_shadowless.extend(
            assets
                .shadowless
                .iter()
                .enumerate()
                .filter_map(|(i, &off)| off.then_some(i as u32)),
        );
        self.view_proj = camera.view_proj();
        self.render_origin = if self.camera_relative {
            render_origin_of(camera.position)
        } else {
            Vec3::ZERO
        };
        self.relative_view_proj = if self.render_origin == Vec3::ZERO {
            self.view_proj
        } else {
            camera_from(camera, self.render_origin).view_proj()
        };
        // Particles, trails and 3D text are built measured from it.
        self.particles.origin = self.render_origin;
        self.camera_planes = (camera.near, camera.far);
        self.camera_fov_y = camera.fov_y;
        if camera.particles && !self.models_only {
            self.particles.collect(world, camera);
        } else {
            self.particles.clear();
            self.particles.set_camera(camera);
        }
        self.shadow_size = lighting.shadow_size(self.size_limit);
        self.light_shadow_size = lighting.light_shadow_size(self.size_limit);
        self.light_atlas = lighting.light_shadow_atlas_size(self.size_limit);
        self.light_budget = if lighting.shadows {
            lighting.light_shadow_budget()
        } else {
            0
        };
        if !self.models_only {
            let shadows = LightShadows {
                budget: self.light_budget,
                size: self.light_shadow_size,
                atlas: self.light_atlas,
                dt: self.lod_dt,
                probes: (assets.gi_supported && lighting.gi.active()).then(|| lighting.gi.seen_box(camera.position)),
            };
            self.lights.collect_for(world, camera, &self.shadow_views, shadows);
        }
        self.decals.records.clear();
        self.decals.lists.clear();
        self.decal_array = assets.decal_array.map(|a| a.id & ponko_base::slots::INDEX_MASK);
        if assets.decals_supported && !self.models_only {
            self.decals.collect(
                world,
                camera,
                self.lights.depth,
                assets.decal_array.map_or(0, |a| a.layers),
                self.lights.lists.len(),
                self.lights.lights.len(),
            );
        }
        self.light_views = self.lights.shadow_views.len();
        self.cascades = if lighting.shadows && lighting.shadow_distance > 0.0 {
            (lighting.shadow_cascades as usize).clamp(1, MAX_CASCADES)
        } else {
            0
        };
        // The direction the cascades are drawn from: the exact one, or one
        // held until the sun turns past `shadow_sun_step`.
        let step = lighting.shadow_sun_step;
        let shadow_sun = if self.cascades > 0 && step > 0.0 && step.is_finite() {
            let held = self.held_sun.filter(|&(_, s)| s == step).map(|(d, _)| d);
            let sun = hold_sun(held, lighting.sun_direction, step);
            self.held_sun = Some((sun, step));
            sun
        } else {
            self.held_sun = None;
            lighting.sun_direction
        };
        let splits = lighting
            .shadow_splits
            .and_then(|f| fixed_splits(camera.near, lighting.shadow_distance, self.cascades, f))
            .unwrap_or_else(|| cascade_splits(camera.near, lighting.shadow_distance, self.cascades));
        // Each cascade's box reaches far towards the sun: casters above what
        // the camera sees still shade it, so its near plane isn't tested.
        let sun_reach = SUN_REACH * lighting.shadow_distance;
        // Far cascades can keep an earlier frame's shadow map: each is drawn
        // into a box a little bigger than it needs, and the box is held
        // while what the camera sees of that stretch stays inside it, the
        // sun stays put and its turn hasn't come (see
        // `Lighting::shadow_refresh`). A held box lists its casters as any
        // other: the renderer keeps its map only while they are unchanged.
        let refresh = lighting.shadow_refresh.clamp(1, MAX_SHADOW_REFRESH);
        let first_far = if refresh > 1 {
            far_cascades(self.cascades)
        } else {
            self.cascades
        };
        self.frame_number = self.frame_number.wrapping_add(1);
        self.redrawn = 0;
        self.shadow_lag = lighting.shadow_lag && refresh > 1;
        let mut sun_planes = [[Vec4::ZERO; 5]; MAX_CASCADES];
        for i in 0..self.cascades {
            let near = if i == 0 { camera.near } else { splits[i - 1] };
            // The slice of every view this cascade covers, in one sphere.
            let sphere = cover_sphere(camera, &self.shadow_views, near, splits[i]);
            if i >= first_far {
                let (center, radius) = sphere;
                let turn = (self.frame_number + i as u32).is_multiple_of(refresh);
                let kept = self.cascade_cache[i].filter(|c| {
                    !turn
                        && c.size == self.shadow_size
                        && c.cascades == self.cascades
                        && c.sun == shadow_sun
                        && center.distance(c.center) + radius <= c.reach
                });
                if let Some(c) = kept {
                    // Its casters are culled against the box its map was
                    // drawn with.
                    self.sun_view_proj[i] = c.view_proj;
                    self.cascade_texel[i] = c.texel;
                } else {
                    let (m, texel, reach) =
                        sun_box(sphere, shadow_sun, self.shadow_size, 1.0 + CACHE_MARGIN, sun_reach);
                    self.cascade_cache[i] = Some(CachedCascade {
                        view_proj: m,
                        texel,
                        center,
                        reach,
                        sun: shadow_sun,
                        size: self.shadow_size,
                        cascades: self.cascades,
                    });
                    self.sun_view_proj[i] = m;
                    self.cascade_texel[i] = texel;
                    self.redrawn |= 1 << i;
                }
            } else {
                self.cascade_cache[i] = None;
                let (m, texel, _) = sun_box(sphere, shadow_sun, self.shadow_size, 1.0, sun_reach);
                self.sun_view_proj[i] = m;
                self.cascade_texel[i] = texel;
                self.redrawn |= 1 << i;
            }
            let [l, r, b, t, _, f] = frustum_planes(self.sun_view_proj[i]);
            sun_planes[i] = [l, r, b, t, f];
        }
        for cache in &mut self.cascade_cache[self.cascades..] {
            *cache = None;
        }
        let mut light_planes = [[Vec4::ZERO; 6]; MAX_LIGHT_SHADOW_VIEWS];
        for (planes, m) in light_planes.iter_mut().zip(&self.lights.shadow_views) {
            *planes = frustum_planes(*m);
        }
        // Nothing past a light's range casts into its views: the segment from
        // the light to a lit point stays inside that sphere. A view without
        // a usable range is culled by its planes alone.
        let mut light_spheres = [Vec4::new(0.0, 0.0, 0.0, f32::INFINITY); MAX_LIGHT_SHADOW_VIEWS];
        let lights = self.lights.shadow_positions.iter().zip(&self.lights.shadow_ranges);
        for (sphere, (at, range)) in light_spheres.iter_mut().zip(lights) {
            *sphere = at.extend(if range.is_finite() && *range > 0.0 {
                *range
            } else {
                f32::INFINITY
            });
        }
        // What the sun's shadows can fall on: the view out to the shadow
        // distance. A caster is drawn into the cascades only if its shadow,
        // swept along the sunlight, can reach that (Unity's caster sweep).
        // With other views, every caster in the cascades is kept: their
        // views' receivers aren't this camera's.
        let receivers = if self.shadow_views.is_empty() {
            frustum_planes(
                Camera3D {
                    far: lighting
                        .shadow_distance
                        .clamp(camera.near * 2.0, camera.far.max(camera.near * 2.0)),
                    ..*camera
                }
                .view_proj(),
            )
        } else {
            [Vec4::W; 6]
        };
        // Interval culling: a point the camera sees closer than the depth
        // where an earlier cascade's box stops holding the whole view takes
        // its shadow from that cascade (the shader picks the first box that
        // holds a point), so a caster whose shadow falls only there isn't
        // drawn into the later ones. A held cascade keeps its map while the
        // camera moves within its box's margin: its start comes that much
        // closer, so a caster it left out can't come into its reach.
        let mut receivers_from = [Vec4::W; MAX_CASCADES];
        if self.shadow_views.is_empty() {
            let mut sealed = 0.0f32;
            for i in 1..self.cascades {
                sealed = sealed.max(sealed_depth(camera, self.sun_view_proj[i - 1], SEALED_EDGE));
                let slack = match &self.cascade_cache[i] {
                    Some(c) => c.reach - cover_sphere(camera, &self.shadow_views, splits[i - 1], splits[i]).1,
                    None => 0.0,
                };
                let from = sealed - slack.max(0.0);
                if from > camera.near {
                    let forward = camera.forward();
                    receivers_from[i] = forward.extend(-forward.dot(camera.position) - from);
                }
            }
        }
        // Which passes see a model: bit 0 the camera, bit 1 + i shadow view
        // i (cascades, then light views from MAX_CASCADES on).
        let culler = Culler {
            planes: frustum_planes(cropped(self.view_proj, self.cull_rect)),
            receivers,
            camera: camera.position,
            sunlight: shadow_sun.try_normalize().unwrap_or(Vec3::NEG_Y),
            sweep: lighting.shadow_distance * 2.0,
            sun_planes,
            receivers_from,
            cascades: self.cascades,
            texels: self.cascade_texel,
            light_planes,
            light_spheres,
            light_views: self.light_views,
            // Hidden behind what an earlier frame drew: still casts shadows.
            occlusion: self.occlusion.as_ref().filter(|_| camera.occlusion_culling),
            occluded: std::sync::atomic::AtomicUsize::new(0),
            layers: camera.layers.0,
            cull_box: self.cull_box,
            mesh_swaps: &self.mesh_swaps,
            layer_reach: self.layer_reach.filter(|&(bits, d)| bits != 0 && !d.is_nan()),
            unseen: &self.unseen,
        };
        // `bounds`: the camera mesh's, and the shadow mesh's (`None`: no
        // shadow), as (center, radius) in model space.
        let classify_at = |matrix: Mat4, scale: f32, bounds: (Vec3, f32), shadow_bounds: Option<(Vec3, f32)>| -> u32 {
            culler.classify(
                matrix.transform_point3(bounds.0),
                bounds.1 * scale,
                shadow_bounds.map(|(center, radius)| (matrix.transform_point3(center), radius * scale)),
            )
        };
        let classify = |t: &Transform3D, bounds: (Vec3, f32), shadow_bounds: Option<(Vec3, f32)>| -> u32 {
            classify_at(t.matrix(), t.scale.abs().max_element(), bounds, shadow_bounds)
        };
        // The same, not counted (see `Culler::classify_uncounted`).
        let classify_uncounted = |matrix: Mat4, scale: f32, bounds: (Vec3, f32), shadow_bounds: Option<(Vec3, f32)>| {
            culler.classify_uncounted(
                matrix.transform_point3(bounds.0),
                bounds.1 * scale,
                shadow_bounds.map(|(center, radius)| (matrix.transform_point3(center), radius * scale)),
            )
        };
        // A shadow-only caster's mesh and bounds.
        let shadow_only = |shadow: &ShadowMesh| {
            let mesh = shadow.0.filter(|c| assets.casts_shadows(c.id))?;
            Some((mesh.slot(), assets.live_bounds(mesh.id)?))
        };
        // The matrix's fourth row is always (0, 0, 0, 1): its first three
        // slots carry what the shader needs per model; the first holds the
        // decal layers the model takes.
        let instance = |t: &Transform3D, color: [f32; 4], receives: f32| {
            let mut model = t.matrix().to_cols_array_2d();
            model[0][3] = receives;
            Instance3D { model, color }
        };
        // What the views drew last frame, to bring up to date.
        let mut lists = std::mem::take(&mut self.lists);
        let mut transients = std::mem::take(&mut self.transients);
        let mut arena = std::mem::take(&mut self.instances);
        let mut motion = std::mem::take(&mut self.motion);
        lists.begin(&mut arena);
        if !self.models_only {
            transients.begin();
        }
        motion.begin();
        let all_decals = super::projected::receiver_mask(None);
        let real_meshes = assets.bounds.len() as u32;
        // Posed models whose pose changed have motion of their own.
        motion.posed(real_meshes, skins.draws.iter().map(|d| d.posed_motion));
        // Material overrides: each mesh with its overriding materials
        // gets a mesh id of its own past the skinned models, so its models
        // batch together and the rest keep the plain per-mesh path.
        let ids = real_meshes + skins.draws.len() as u32;
        self.material_overrides = skins.follow_overrides(world, assets, ids, self.tracked.follows());
        let overrides = Arc::clone(&self.material_overrides);
        let override_base = overrides.base;
        self.override_base = override_base;
        // A mesh id as the entity draws it: its override's, if it has one.
        let overridden = |mesh: u32, o: Option<&ModelMaterial>, parts: Option<&ModelMaterials>| {
            overrides.find(mesh, o, parts).map_or(mesh, |k| override_base + k)
        };
        // Models: each compared with what it was last frame, culled again
        // when it or the views changed (on all cores), and only then are its
        // instances written again.
        let models_scope = crate::perf::ProfileScope::enter(&MODELS_SCOPE);
        self.tracked
            .sync(world, assets, &culler, &overrides, &mut lists, &mut arena, &mut motion);
        drop(models_scope);
        if self.models_only {
            // Nothing else is kept up to date: the transients keep what they
            // drew (the frame that draws next works them out again, and drops
            // what it doesn't draw), and the level of detail picks forget
            // their history, as a pick that is several frames old would be.
            self.lod_held.clear();
            motion.finish();
            lists.finish(&mut arena);
            // The counts follow (the transients' as they last drew).
            self.visible = lists.count(0);
            self.models = lists.things();
            self.drawn = self.visible;
            self.lists = lists;
            self.transients = transients;
            self.instances = arena;
            self.motion = motion;
            return;
        }
        // The rest is worked out every frame: what a view draws keeps the
        // place it had (found by its key), what none draws any more leaves.
        // `meshes`: what the camera draws, then what each cascade's shadow
        // map draws (the same for models; coarser for distant terrain).
        let mut touch = |key: retained::Key, motion_key: u64, meshes: retained::Meshes, instance: Instance3D, flags| {
            transients.touch(
                &mut lists,
                &mut arena,
                &mut motion,
                key,
                motion_key,
                &meshes,
                flags,
                &instance,
            );
        };
        let flags = &mut self.flags;
        // Shadows with no model: only the cascades that see them.
        world
            .query::<(&Transform3D, &ShadowMesh)>()
            .filter::<(Without<Model>, Without<Hidden>)>()
            .par_collect_into(flags, |(t, shadow)| {
                // Never drawn for the camera: not counted as hidden from it.
                shadow_only(shadow).map_or(0, |(_, bounds)| {
                    classify_uncounted(t.matrix(), t.scale.abs().max_element(), bounds, Some(bounds)) & !(1 | OCCLUDED)
                })
            });
        let mut at = 0;
        world
            .query::<(ponko_ecs::Entity, &Transform3D, &ShadowMesh)>()
            .filter::<(Without<Model>, Without<Hidden>)>()
            .for_each(|(e, t, shadow)| {
                let f = flags[at];
                at += 1;
                if f != 0
                    && let Some((mesh, _)) = shadow_only(shadow)
                {
                    touch(
                        (e.to_bits(), retained::SHADOW_ONLY),
                        super::motion::NO_KEY,
                        [mesh; 1 + MAX_CASCADES],
                        instance(t, [1.0; 4], all_decals),
                        f,
                    );
                }
            });
        // Skinned models: each its own mesh, skinned on the GPU this frame.
        for (k, d) in skins.draws.iter().enumerate() {
            // A level-of-detail group's are drawn with the group, below.
            if d.bounds.1 < 0.0 || d.lod != super::skin::NOT_LOD {
                continue;
            }
            let e = ponko_ecs::Entity::from_bits(d.entity);
            // `ShadowMesh(None)` turns its shadow off, as on any model (a
            // stand-in mesh can't follow the pose: the posed mesh casts).
            let shadow_off = matches!(world.get::<ShadowMesh>(e), Some(ShadowMesh(None)));
            let caster = (!shadow_off && assets.casts_shadows(d.mesh)).then_some(d.bounds);
            // A `ShadowOnly` model: only the shadow maps (not counted as
            // hidden from the camera, which never draws it).
            // On none of the camera's layers: only its shadows are drawn.
            let off_layers = !world
                .get::<crate::camera::RenderLayers>(e)
                .copied()
                .unwrap_or_default()
                .intersects(camera.layers);
            let f = if off_layers || world.has::<ShadowOnly>(e) || culler.leaves_out(e) {
                classify_uncounted(d.matrix, d.scale, d.bounds, caster) & !(1 | OCCLUDED)
            } else {
                classify_at(d.matrix, d.scale, d.bounds, caster)
            };
            if f != 0 {
                touch(
                    (d.entity, retained::SKINNED),
                    d.entity,
                    [real_meshes + k as u32; 1 + MAX_CASCADES],
                    d.instance,
                    f,
                );
            }
        }
        // LOD groups: the level (or two, in a crossfade) the camera picks
        // for each, which the shadow maps draw too. Picking and culling the
        // renderers is parallel; the few that are seen are added in order.
        let lod = self.lod;
        let lod_flags = |t: &Transform3D, r: &LodRenderer, drawn: bool, casts: bool| -> Option<(Mat4, u32)> {
            let bounds = assets.live_bounds(r.mesh.id)?;
            let matrix = t.matrix() * r.offset.matrix();
            let scale = t.scale.abs().max_element() * r.offset.scale.abs().max_element();
            let shadow = (casts && assets.casts_shadows(r.mesh.id)).then_some(bounds);
            // Counted once per group, below: a group is classified again
            // after its pick changes or when it is seen.
            let seen = classify_uncounted(matrix, scale, bounds, shadow);
            Some((matrix, if drawn { seen } else { seen & !(1 | OCCLUDED) }))
        };
        // A skinned renderer of a group with a skeleton: its posed draw
        // (see `SkinFrame::lod_draws`), mesh id and flags.
        let skinned = |posed: (u32, &[super::skin::SkinDraw]), ordinal: u32, drawn: bool, casts: bool| {
            let (first, draws) = posed;
            let k = draws.iter().position(|d| d.lod == ordinal)?;
            let d = draws[k];
            if d.bounds.1 < 0.0 {
                return None;
            }
            let shadow = (casts && assets.casts_shadows(d.mesh)).then_some(d.bounds);
            let seen = classify_uncounted(d.matrix, d.scale, d.bounds, shadow);
            Some((
                d,
                real_meshes + first + k as u32,
                if drawn { seen } else { seen & !(1 | OCCLUDED) },
            ))
        };
        let picks = &mut self.lod_picks;
        world
            .query::<(&Transform3D, &LodGroup)>()
            .filter::<Without<Hidden>>()
            .par_collect_into(picks, |(t, g)| {
                let pick = g.pick_for(t, camera, &lod);
                let (mut seen, mut hidden) = (0, 0);
                lod_draws(g, pick, false, |r, drawn, casts, _, _| {
                    let f = lod_flags(t, r, drawn, casts).map_or(0, |(_, f)| f);
                    seen |= f & !OCCLUDED;
                    hidden += u32::from(f & OCCLUDED != 0);
                });
                (pick, seen, hidden)
            });
        let mut at = 0;
        let held = &mut self.lod_held;
        let lod_dt = self.lod_dt;
        // Most frames have no posed group: no lookup per group then.
        let any_posed = skins.any_lod_draws();
        held.resize(picks.len(), (None, LodPick::Culled));
        world
            .query::<(
                ponko_ecs::Entity,
                &Transform3D,
                &LodGroup,
                Option<&ReceivesDecals>,
                (Option<&LodHysteresis>, Option<&LodFadeTime>),
                Option<&ModelMaterial>,
                Option<&ModelMaterials>,
                Option<&crate::camera::RenderLayers>,
                (
                    Option<&super::Lightmapped>,
                    Option<&super::ModelEmissive>,
                    Option<&super::ModelFade>,
                ),
            )>()
            .filter::<Without<Hidden>>()
            .for_each(
                |(
                    entity,
                    t,
                    g,
                    decals,
                    (hysteresis, fade_time),
                    material,
                    parts,
                    layers,
                    (lightmap, emissive, own_fade),
                )| {
                    // A `ModelFade` dithers the levels that aren't crossfading.
                    let own_fade = own_fade.map_or(0.0, super::ModelFade::dither);
                    assets.draw_needs.note(t.scale, own_fade);
                    // On none of the camera's layers: only its shadows are drawn.
                    let off_layers = layers.copied().unwrap_or_default().0 & camera.layers.0 == 0;
                    let keep = if off_layers || culler.leaves_out(entity) {
                        !1
                    } else {
                        !0
                    };
                    // `hidden`: the renderers of the pick the occlusion grid
                    // hid from the camera, counted once whatever else sees them.
                    let (mut pick, mut seen, mut hidden) = picks[at];
                    // Hysteresis: when the pick changes, hold last frame's
                    // instead while near its thresholds (the same entity at the
                    // same place in the query, else it's new or the query
                    // changed: no history this frame).
                    // Timed crossfades: from last frame's pick on this
                    // frame's clock (none: the level at once, as with no
                    // history).
                    if let Some(&LodFadeTime(seconds)) = fade_time {
                        let (e, previous) = held[at];
                        let band = hysteresis.map_or(0.0, |h| h.0);
                        let (previous, dt) = if e == Some(entity) {
                            (previous, lod_dt.unwrap_or(f32::INFINITY))
                        } else {
                            (LodPick::Culled, f32::INFINITY)
                        };
                        let timed = g.pick_timed(g.screen_height(t, camera), &lod, (seconds, dt), band, previous);
                        if timed != pick {
                            pick = timed;
                            (seen, hidden) = (0, 0);
                            lod_draws(g, pick, false, |r, drawn, casts, _, _| {
                                let f = lod_flags(t, r, drawn, casts).map_or(0, |(_, f)| f);
                                seen |= f & !OCCLUDED;
                                hidden += u32::from(f & OCCLUDED != 0);
                            });
                        }
                        held[at] = (Some(entity), pick);
                    } else if let Some(&LodHysteresis(band)) = hysteresis {
                        let (e, previous) = held[at];
                        if e == Some(entity) && previous != pick {
                            let kept = g.pick_held(g.screen_height(t, camera), &lod, band, previous);
                            if kept != pick {
                                pick = kept;
                                (seen, hidden) = (0, 0);
                                lod_draws(g, pick, false, |r, drawn, casts, _, _| {
                                    let f = lod_flags(t, r, drawn, casts).map_or(0, |(_, f)| f);
                                    seen |= f & !OCCLUDED;
                                    hidden += u32::from(f & OCCLUDED != 0);
                                });
                            }
                        }
                        held[at] = (Some(entity), pick);
                    }
                    at += 1;
                    // Posed renderers move past their rest bounds: test them
                    // with their posed bounds, below, whatever `seen` says.
                    let posed = if any_posed {
                        skins.lod_draws(entity)
                    } else {
                        (0, &[][..])
                    };
                    if seen != 0 || !posed.1.is_empty() {
                        // Counted again as they are drawn (skinned ones with
                        // their posed bounds).
                        hidden = 0;
                        let receives = super::projected::receiver_mask(decals);
                        // Which of the group's renderers this is, in the order
                        // the pick draws them.
                        let mut renderer = retained::LOD;
                        // A lightmapped group: the first level's renderer k
                        // reads entry `first + k` (as a bake of the group lays
                        // them out); the other levels take the probes' light.
                        let lightmapped =
                            lightmap.map(|l| (l.0, g.levels.first().map_or(0, |l| l.renderers.len() as u32)));
                        let ordinals = !posed.1.is_empty() || lightmapped.is_some();
                        lod_draws(g, pick, ordinals, |r, drawn, casts, fade, ordinal| {
                            renderer += 1;
                            let fade = if fade == 0.0 { own_fade } else { fade };
                            if !posed.1.is_empty() && assets.skin(r.mesh.id).is_some() {
                                // Its materials come with the skinned draw.
                                let found = skinned(posed, ordinal, drawn, casts);
                                hidden += found.map_or(0, |(_, _, f)| u32::from(f & OCCLUDED != 0));
                                if let Some((d, mesh, f)) = found.map(|(d, mesh, f)| (d, mesh, f & !OCCLUDED & keep))
                                    && f != 0
                                {
                                    let mut instance = d.instance;
                                    instance.model[0][3] = receives;
                                    // Characters move: motion vectors of
                                    // their own, as skinned models have.
                                    touch(
                                        (entity.to_bits(), renderer),
                                        d.entity,
                                        [mesh; 1 + MAX_CASCADES],
                                        instance.with_fade(fade),
                                        f,
                                    );
                                }
                            } else if let Some((matrix, f)) = lod_flags(t, r, drawn, casts).map(|(m, f)| {
                                hidden += u32::from(f & OCCLUDED != 0);
                                (m, f & !OCCLUDED & keep)
                            }) && f != 0
                            {
                                let mut model = matrix.to_cols_array_2d();
                                model[0][3] = receives;
                                model[3][3] = emissive.map_or(1.0, super::ModelEmissive::strength);
                                if let Some((first, level_0)) = lightmapped
                                    && drawn
                                    && ordinal < level_0
                                {
                                    model[2][3] = retained::lightmap_slot(Some(&super::Lightmapped(first + ordinal)));
                                }
                                let instance = Instance3D {
                                    model,
                                    color: linear(r.color),
                                };
                                // The group's renderers take its override; a
                                // level's separate shadow casters keep theirs.
                                // (The cheap test first: most groups have no override.)
                                let mesh = if drawn && (material.is_some() || parts.is_some()) {
                                    overridden(r.mesh.slot(), material, parts)
                                } else {
                                    r.mesh.slot()
                                };
                                // No motion of their own for temporal antialiasing: they
                                // reproject with the camera (scenery stays put).
                                touch(
                                    (entity.to_bits(), renderer),
                                    super::motion::NO_KEY,
                                    [mesh; 1 + MAX_CASCADES],
                                    instance.with_fade(fade),
                                    f,
                                );
                            }
                        });
                    }
                    if hidden != 0 {
                        culler.count_occluded(hidden as usize);
                    }
                },
            );
        // Terrain: the detail level for how far the camera is from the
        // tile's bounds (the finest level's, which hold every coarser one).
        // Every shadow cascade draws the level the camera sees: a coarser one
        // spans dips of the ground it is above, and would shade them.
        // A `ShadowMesh(None)` on the tile turns its shadow off; a tile on
        // none of the camera's layers casts its shadow only, as a model.
        world
            .query::<(
                ponko_ecs::Entity,
                &Transform3D,
                &TerrainTile,
                Option<&ShadowMesh>,
                Option<&ModelMaterial>,
                Option<&ModelMaterials>,
                Option<&crate::camera::RenderLayers>,
            )>()
            .filter::<Without<Hidden>>()
            .for_each(|(e, t, tile, shadow, material, parts, layers)| {
                let Some((center, radius)) = assets.live_bounds(tile.lods[0].id) else {
                    return;
                };
                let scale = t.scale.abs().max_element();
                let away = t.matrix().transform_point3(center).distance(camera.position) - radius * scale;
                let level = tile.lod(away.max(0.0));
                let meshes = [tile.lods[level].id; 1 + MAX_CASCADES];
                if meshes.iter().all(|&m| assets.live_bounds(m).is_some()) {
                    let meshes = meshes.map(|m| m & super::SLOT_MASK);
                    let casts = !matches!(shadow, Some(ShadowMesh(None)));
                    let caster = casts.then_some((center, radius));
                    let f = if layers.copied().unwrap_or_default().intersects(camera.layers) {
                        classify(t, (center, radius), caster)
                    } else {
                        classify_uncounted(t.matrix(), scale, (center, radius), caster) & !(1 | OCCLUDED)
                    };
                    if f != 0 {
                        // Most tiles have no override: skip the lookup.
                        let meshes = if material.is_some() || parts.is_some() {
                            meshes.map(|mesh| overridden(mesh, material, parts))
                        } else {
                            meshes
                        };
                        touch(
                            (e.to_bits(), retained::TERRAIN),
                            e.to_bits(),
                            meshes,
                            instance(t, [1.0; 4], all_decals),
                            f,
                        );
                    }
                }
            });
        // The models of particles on what is held. All others are in a batch,
        // which every camera of the world draws and this one doesn't.
        if self.model_particles {
            world
                .query::<(
                    ponko_ecs::Entity,
                    &Transform3D,
                    &super::ParticleEmitter3D,
                    Option<&crate::camera::RenderLayers>,
                )>()
                .filter::<Without<Hidden>>()
                .for_each(|(e, t, emitter, layers)| {
                    let Some(mesh) = emitter.settings.mesh.filter(|_| camera.draws(layers)) else {
                        return;
                    };
                    let Some(bounds) = assets.live_bounds(mesh.id).filter(|_| assets.skin(mesh.id).is_none()) else {
                        return;
                    };
                    for (k, p) in (retained::PARTICLE..).zip(&emitter.particles) {
                        let (matrix, color) = emitter.model_at(p, t);
                        let scale = matrix.x_axis.length().max(matrix.y_axis.length());
                        let f = classify_at(matrix, scale, bounds, None) & !OCCLUDED;
                        if f == 0 {
                            continue;
                        }
                        let mut model = matrix.to_cols_array_2d();
                        model[0][3] = all_decals;
                        let color = linear(color);
                        touch(
                            (e.to_bits(), k),
                            // Its own from frame to frame; no entity has this index.
                            u64::from(p.salt) << 32 | u64::from(u32::MAX - 1),
                            [mesh.slot(); 1 + MAX_CASCADES],
                            Instance3D { model, color },
                            f,
                        );
                    }
                });
        }
        let loose = if self.loose == DrawLoose::None {
            &[][..]
        } else {
            &assets.loose
        };
        for piece in loose {
            let Some(bounds) = assets.live_bounds(piece.mesh.id) else {
                continue;
            };
            let scale = [piece.transform.x_axis, piece.transform.y_axis, piece.transform.z_axis]
                .map(|axis| axis.truncate().length());
            let scale = scale[0].max(scale[1]).max(scale[2]);
            let caster = (piece.cast_shadows && assets.casts_shadows(piece.mesh.id)).then_some(bounds);
            let f = classify_at(piece.transform, scale, bounds, caster) & !OCCLUDED;
            let mut model = piece.transform.to_cols_array_2d();
            model[0][3] = all_decals;
            let color = linear(piece.color);
            let instance = Instance3D { model, color };
            let fade = match self.loose {
                DrawLoose::Faded => piece.fade.dither(),
                _ => 0.0,
            };
            assets.draw_needs.note(Vec3::ONE, fade);
            // The camera's and the shadow maps' apart: only the first fades.
            for (k, f, instance) in [(0, f & 1, instance.with_fade(fade)), (1, f & !1, instance)] {
                if f != 0 {
                    touch(
                        (piece.key, retained::LOOSE + k),
                        super::motion::NO_KEY,
                        [piece.mesh.slot(); 1 + MAX_CASCADES],
                        instance,
                        f,
                    );
                }
            }
        }
        transients.finish(&mut lists, &mut arena);
        motion.finish();
        self.needs.add(DrawNeeds {
            crossfade: !self.lod_picks.is_empty(),
            ..assets.draw_needs.get()
        });
        // What an override id stands for may have changed: every shadow
        // view's casters count as changed.
        // Without overrides there are no such ids, whichever table says so.
        let numbering = if overrides.list.is_empty() {
            0
        } else {
            overrides.numbering
        };
        if self.last_numbering != numbering {
            lists.touch(!1);
            self.last_numbering = numbering;
        }
        lists.finish(&mut arena);
        self.occluded = culler.occluded.into_inner();
        lists.runs(0, &mut self.runs);
        self.visible = lists.count(0);
        self.models = lists.things();
        self.drawn = self.visible;
        for (i, runs) in self.shadow_runs.iter_mut().enumerate() {
            self.shadow_generations[i] = lists.generation(1 + i);
            let drawn = if i < MAX_CASCADES {
                i < self.cascades
            } else {
                i - MAX_CASCADES < self.light_views
            };
            if drawn {
                lists.runs(1 + i, runs);
                self.drawn += lists.count(1 + i);
            } else {
                runs.clear();
            }
        }
        self.lists = lists;
        self.transients = transients;
        self.instances = arena;
        self.motion = motion;
        crate::profile_scope!("render/collect/gi");
        self.collect_gi(world, assets, skins, camera, lighting);
    }
}

impl Frame3D {
    /// How many times the instance array was packed again.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn repacks(&self) -> u32 {
        self.lists.repacks
    }

    /// Whether the models are worked out without comparing them (see
    /// `Tracked::rush`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn rushing(&self) -> bool {
        self.tracked.rushing()
    }

    /// Lets the model collection look only at the models whose components
    /// were written since the last frame (on several cores), and at the
    /// entities that lost one, rather than compare every model. It reads
    /// the world's change ticks and removal logs, so it is for the frames
    /// of the game's world (the main view's and the target cameras'): the
    /// game loop keeps the logs they need (see
    /// [`changes_seen`](Self::changes_seen)). Other frames (an icon's
    /// world) compare every model each frame, as with this off.
    #[doc(hidden)]
    pub fn follow_changes(&mut self, on: bool) {
        self.tracked.follow = on;
    }

    /// For how many of the game loop's asks without a frame in between
    /// ([`changes_seen`](Self::changes_seen)) the collection still holds
    /// the removal logs back: 0 (the main view) lets go at the first frame
    /// it skips; a target camera drawn every few frames holds them across.
    #[doc(hidden)]
    pub fn hold_changes(&mut self, asks: u32) {
        self.tracked.hold = asks;
    }

    /// The change tick up to which the model collection has read the
    /// world's removals (see `Tracked::changes_seen`), for the game loop's
    /// [`forget_removed`](ponko_ecs::World::forget_removed): the oldest of
    /// this frame's and its target cameras' views' (those waiting to draw
    /// again too).
    #[doc(hidden)]
    pub fn changes_seen(&mut self, world: &ponko_ecs::World) -> Option<ponko_ecs::Tick> {
        // The overrides' table is as old as the oldest of them, or a little
        // older.
        let own = self.tracked.changes_seen(world);
        let own = own.map(|seen| self.skins.overrides_seen(world).map_or(seen, |t| t.min(seen)));
        let views = self.views.iter_mut().chain(&mut self.spare_views);
        views.fold(own, |seen, view| match (seen, view.frame.changes_seen(world)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        })
    }

    /// What the model collection's last frame did.
    #[cfg(any(test, feature = "test-support", feature = "bench-internals"))]
    #[doc(hidden)]
    pub fn model_stats(&self) -> retained::Stats {
        self.tracked.stats()
    }

    /// How many plain models (not LOD groups, terrain, skinned models or
    /// static instance batches) were outside the camera's view in the last
    /// frame, tested as the culler tests them, from what is kept per model.
    /// Worked out when asked; `None` while what is kept is stale (see
    /// `Tracked::count_spheres`).
    #[doc(hidden)]
    pub fn frustum_culled_models(&self) -> Option<usize> {
        let planes = frustum_planes(self.view_proj);
        (self.tracked).count_spheres(|[x, y, z, r]| !sphere_visible(&planes, Vec3::new(x, y, z), r))
    }

    /// Bytes the model collection keeps between frames: its buffers'
    /// capacity (instances, lists and what is remembered per model).
    #[cfg(any(test, feature = "test-support", feature = "bench-internals"))]
    #[doc(hidden)]
    pub fn extraction_bytes(&self) -> usize {
        let runs = self.runs.capacity() + self.shadow_runs.iter().map(Vec::capacity).sum::<usize>();
        self.instances.capacity() * size_of::<Instance3D>()
            + self.lists.bytes()
            + self.tracked.bytes()
            + self.transients.bytes()
            + self.flags.capacity() * size_of::<u32>()
            + runs * size_of::<(u32, u32, u32)>()
    }
}

/// What a frame culls with: the camera's and the shadow views' planes.
static MODELS_SCOPE: crate::perf::ProfileScope = crate::perf::ProfileScope::new("render/collect/models");

#[doc(hidden)]
pub struct Culler<'a> {
    planes: [Vec4; 6],
    /// What the sun's shadows can fall on.
    receivers: [Vec4; 6],
    camera: Vec3,
    sunlight: Vec3,
    /// How far past the camera a caster's shadow is followed.
    sweep: f32,
    /// Each cascade's box, open towards the sun.
    sun_planes: [[Vec4; 5]; MAX_CASCADES],
    /// Where each cascade's receivers start: a plane across the view at
    /// the depth before which every point the camera sees takes its shadow
    /// from an earlier cascade (see [`sealed_depth`]); `Vec4::W` (no limit)
    /// for the first cascade and with other views.
    receivers_from: [Vec4; MAX_CASCADES],
    cascades: usize,
    texels: [f32; MAX_CASCADES],
    light_planes: [[Vec4; 6]; MAX_LIGHT_SHADOW_VIEWS],
    /// Each light view's light: its position and range (`w`). A caster
    /// out of its reach is out of all its views, tested first.
    light_spheres: [Vec4; MAX_LIGHT_SHADOW_VIEWS],
    light_views: usize,
    occlusion: Option<&'a super::occlusion::OcclusionGrid>,
    /// How many spheres in view were culled as hidden.
    occluded: std::sync::atomic::AtomicUsize,
    /// The camera's [`RenderLayers`](crate::camera::RenderLayers) bits:
    /// a model on none of them is drawn only into the shadow maps.
    layers: u32,
    /// Only spheres touching this box `(min, max)` are seen by the camera
    /// (a target camera's `cull_box`).
    cull_box: Option<(Vec3, Vec3)>,
    /// A target camera's mesh swaps (see [`Frame3D::mesh_swaps`]).
    mesh_swaps: &'a [(u32, u32)],
    /// A target camera's layer reach (see [`Frame3D::layer_reach`]).
    layer_reach: Option<(u32, f32)>,
    /// Drawn only into the shadow maps (see [`Frame3D::unseen`]).
    unseen: &'a [ponko_ecs::Entity],
}

/// A mesh swap's `to` that leaves the model out of the camera.
#[doc(hidden)]
pub const SWAPPED_OUT: u32 = u32::MAX;

/// Set by [`Culler::classify_uncounted`] when the occlusion grid hid the
/// sphere from the camera (past every view bit).
const OCCLUDED: u32 = 1 << 31;
const _: () = assert!(1 + MAX_SHADOW_VIEWS < 31, "the view bits stay clear of OCCLUDED");

impl Culler<'_> {
    /// Which passes see a sphere in the world (bit 0 the camera) and its
    /// shadow caster's (`None`: no shadow; bit 1 + i shadow view i).
    pub fn classify(&self, center: Vec3, radius: f32, caster: Option<(Vec3, f32)>) -> u32 {
        let flags = self.classify_uncounted(center, radius, caster);
        if flags & OCCLUDED != 0 {
            self.count_occluded(1);
        }
        flags & !OCCLUDED
    }

    /// [`classify`](Self::classify) without counting the sphere in
    /// `occluded`: [`OCCLUDED`] is set instead when the occlusion grid hid
    /// it from the camera. For things classified more than once a frame, or
    /// whose camera bit is dropped, which count themselves once.
    pub fn classify_uncounted(&self, center: Vec3, radius: f32, caster: Option<(Vec3, f32)>) -> u32 {
        self.classify_swept(center, radius, caster, 0.0)
    }

    /// The views that could draw something whose spheres (its own and its
    /// shadow caster's) lie inside the sphere at `center` with `radius`:
    /// every bit any of them would get from [`classify_uncounted`]
    /// (`Self::classify_uncounted`) is set, so 0 means none would get any.
    pub fn classify_bound(&self, center: Vec3, radius: f32) -> u32 {
        // A caster inside reaches as far as `radius` further from the camera.
        self.classify_swept(center, radius, Some((center, radius)), radius) & !OCCLUDED
    }

    /// [`classify_uncounted`](Self::classify_uncounted), the caster's
    /// shadow followed `extra` further.
    fn classify_swept(&self, center: Vec3, radius: f32, caster: Option<(Vec3, f32)>, extra: f32) -> u32 {
        let mut seen = sphere_visible(&self.planes, center, radius)
            && self
                .cull_box
                .is_none_or(|(min, max)| sphere_touches_box(center, radius, min, max));
        let mut flags = 0;
        if seen
            && let Some(grid) = self.occlusion
            && grid.hides(center - radius, center + radius, self.camera)
        {
            flags = OCCLUDED;
            seen = false;
        }
        flags |= u32::from(seen);
        if let Some((world_center, world_radius)) = caster {
            // How far the shadow can reach: down through the whole view.
            let reach = world_center.distance(self.camera) + self.sweep + extra;
            let shadow_end = world_center + self.sunlight * reach;
            if capsule_visible(&self.receivers, world_center, shadow_end, world_radius) {
                for (i, p) in self.sun_planes[..self.cascades].iter().enumerate() {
                    // Smaller than a texel: its shadow wouldn't show. And
                    // only if its shadow reaches a receiver past where this
                    // cascade's receivers start: the swept shadow clipped
                    // to the view and that depth together.
                    if world_radius * 2.0 >= self.texels[i]
                        && sphere_visible(p, world_center, world_radius)
                        && (i == 0
                            || capsule_crosses(
                                self.receivers.iter().chain(&self.receivers_from[i..=i]),
                                world_center,
                                shadow_end,
                                world_radius,
                            ))
                    {
                        flags |= 2 << i;
                    }
                }
            }
            let lights = self.light_planes[..self.light_views].iter().zip(&self.light_spheres);
            for (i, (p, light)) in lights.enumerate() {
                let reach = light.w + world_radius;
                if world_center.distance_squared(light.truncate()) <= reach * reach
                    && sphere_visible(p, world_center, world_radius)
                {
                    flags |= 2 << (MAX_CASCADES + i);
                }
            }
        }
        flags
    }

    /// Adds `n` models the occlusion grid hid to this frame's count.
    pub fn count_occluded(&self, n: usize) {
        if n > 0 {
            self.occluded.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// [`classify`](Self::classify) for spheres kept as `xyz` center and
    /// `w` radius; a negative radius is no sphere (the first: nothing is
    /// seen at all).
    pub fn classify_spheres(&self, sphere: [f32; 4], caster: [f32; 4]) -> u32 {
        if sphere[3] < 0.0 {
            return 0;
        }
        let center = |s: [f32; 4]| Vec3::new(s[0], s[1], s[2]);
        self.classify(
            center(sphere),
            sphere[3],
            (caster[3] >= 0.0).then(|| (center(caster), caster[3])),
        )
    }

    /// [`classify_spheres`](Self::classify_spheres) for something only the
    /// shadow maps draw ([`ShadowOnly`]): just the shadow views' bits, and
    /// never counted in `occluded`, since no camera would have drawn it.
    pub fn classify_spheres_shadow_only(&self, sphere: [f32; 4], caster: [f32; 4]) -> u32 {
        if sphere[3] < 0.0 {
            return 0;
        }
        let center = |s: [f32; 4]| Vec3::new(s[0], s[1], s[2]);
        let flags = self.classify_uncounted(
            center(sphere),
            sphere[3],
            (caster[3] >= 0.0).then(|| (center(caster), caster[3])),
        );
        flags & !(1 | OCCLUDED)
    }

    /// The mesh the camera draws for a model showing `mesh`: its swap's
    /// (`Some(SWAPPED_OUT)` to leave it out), `None` without one.
    pub fn swap(&self, mesh: u32) -> Option<u32> {
        if self.mesh_swaps.is_empty() {
            return None;
        }
        let k = self.mesh_swaps.binary_search_by_key(&mesh, |s| s.0).ok()?;
        Some(self.mesh_swaps[k].1)
    }

    /// The camera's mesh swaps (see [`Frame3D::mesh_swaps`]).
    pub fn mesh_swaps(&self) -> &[(u32, u32)] {
        self.mesh_swaps
    }

    /// Whether the camera doesn't draw `e` (see [`Frame3D::unseen`]).
    #[inline]
    pub fn leaves_out(&self, e: ponko_ecs::Entity) -> bool {
        !self.unseen.is_empty() && self.unseen.binary_search(&e).is_ok()
    }

    /// Everything [`leaves_out`](Self::leaves_out) is true for.
    pub fn unseen(&self) -> &[ponko_ecs::Entity] {
        self.unseen
    }

    /// The camera's layer reach (see [`Frame3D::layer_reach`]).
    pub fn layer_reach(&self) -> Option<(u32, f32)> {
        self.layer_reach
    }

    /// How far from the camera a model on layers `bits` is drawn (its
    /// bounds' nearest point): infinite unless the camera's layer reach
    /// names one of them.
    pub fn reach(&self, bits: u32) -> f32 {
        match self.layer_reach {
            Some((layers, distance)) if layers & bits != 0 => distance,
            _ => f32::INFINITY,
        }
    }

    /// [`classify_spheres`](Self::classify_spheres) for a model drawn out
    /// to `reach` (see [`reach`](Self::reach)), or only into the shadow
    /// maps (`shadow_only`, or past its reach).
    pub fn classify_model(&self, shadow_only: bool, reach: f32, sphere: [f32; 4], caster: [f32; 4]) -> u32 {
        let beyond = reach.is_finite()
            && sphere[3] >= 0.0
            && Vec3::new(sphere[0], sphere[1], sphere[2]).distance(self.camera) - sphere[3] > reach;
        if shadow_only || beyond {
            self.classify_spheres_shadow_only(sphere, caster)
        } else {
            self.classify_spheres(sphere, caster)
        }
    }

    /// Whether an occlusion grid hides spheres (it is new every frame).
    pub fn occludes(&self) -> bool {
        self.occlusion.is_some()
    }

    /// The camera's layer bits (see [`Culler::layers`]'s field).
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// Whether culling gives other answers than with the views in `key`
    /// (those of the frame before), which become these. An occlusion grid
    /// is new every frame.
    pub fn changed_since(&self, key: &mut Vec<f32>) -> bool {
        let mut changed = self.occlusion.is_some();
        let mut n = 0;
        let mut put = |v: f32| {
            if n == key.len() {
                key.push(v);
                changed = true;
            } else if key[n].to_bits() != v.to_bits() {
                key[n] = v;
                changed = true;
            }
            n += 1;
        };
        put(f32::from(u8::from(self.occlusion.is_some())));
        put(f32::from_bits(self.layers));
        let (bits, reach) = self.layer_reach.unwrap_or((0, f32::INFINITY));
        put(f32::from_bits(bits));
        put(reach);
        let (min, max) = self.cull_box.unwrap_or((Vec3::NAN, Vec3::NAN));
        min.to_array().into_iter().chain(max.to_array()).for_each(&mut put);
        put(self.cascades as f32);
        put(self.light_views as f32);
        // The sun's direction, its sweep and the receivers only place the
        // casters in the cascades: without cascades (a target camera, which
        // uses the main view's shadow maps) they change nothing, and the
        // sun turning with the time of day must not cull every model again.
        let sun = self.cascades > 0;
        put(if sun { self.sweep } else { 0.0 });
        let sunlight = if sun { self.sunlight } else { Vec3::ZERO };
        for v in [self.camera, sunlight] {
            v.to_array().into_iter().for_each(&mut put);
        }
        let receivers = if sun { &self.receivers[..] } else { &[] };
        let planes = (self.planes.iter().chain(receivers))
            .chain(self.sun_planes[..self.cascades].iter().flatten())
            .chain(&self.receivers_from[..self.cascades])
            .chain(self.light_planes[..self.light_views].iter().flatten());
        for p in planes {
            p.to_array().into_iter().for_each(&mut put);
        }
        self.texels[..self.cascades].iter().copied().for_each(&mut put);
        if n < key.len() {
            key.truncate(n);
            changed = true;
        }
        changed
    }
}

/// The shadow views drawn this frame: the sun's cascades, then the light views.
#[doc(hidden)]
pub fn shadow_views(cascades: usize, light_views: usize) -> impl Iterator<Item = usize> + Clone {
    (0..cascades).chain(MAX_CASCADES..MAX_CASCADES + light_views)
}

/// Calls `f(renderer, drawn, casts, fade, ordinal)` for each renderer that
/// `pick` shows: whether the camera draws it, whether it casts a shadow,
/// its dither (see [`Instance3D::with_fade`]) and, with `ordinals`, its
/// place in the group (only posed renderers need it; else counted from 0).
fn lod_draws(group: &LodGroup, pick: LodPick, ordinals: bool, mut f: impl FnMut(&LodRenderer, bool, bool, f32, u32)) {
    for (index, level, fade) in group.drawn(pick).into_iter().flatten() {
        // The renderer's place in the group (`LodGroup::first_renderer`).
        let mut ordinal = if ordinals { group.first_renderer(index) } else { 0 };
        let own_shadow = matches!(level.shadow, LodShadow::Same);
        for r in &level.renderers {
            f(r, true, own_shadow, fade, ordinal);
            ordinal += 1;
        }
        if let LodShadow::Casters(casters) = &level.shadow {
            for r in casters {
                f(r, false, true, fade, ordinal);
                ordinal += 1;
            }
        }
    }
}

/// Where each of `count` cascades ends, as distances from the camera, up to
/// `distance`: a blend of even steps and steps growing by the same factor
/// (the "practical" split), so the near cascades are small and sharp.
pub(crate) fn cascade_splits(near: f32, distance: f32, count: usize) -> [f32; MAX_CASCADES] {
    const LOG_SHARE: f32 = 0.75;
    let near = near.max(1e-3);
    let distance = distance.max(near * 2.0);
    let mut splits = [distance; MAX_CASCADES];
    for (i, split) in splits.iter_mut().enumerate().take(count.saturating_sub(1)) {
        let k = (i + 1) as f32 / count as f32;
        let even = near + (distance - near) * k;
        let log = near * (distance / near).powf(k);
        *split = even + (log - even) * LOG_SHARE;
    }
    splits
}

/// The cascades' far ends for `fractions` of the shadow `distance` (see
/// `Lighting::shadow_splits`), or `None` when they aren't increasing,
/// inside 0 to 1 and past the near plane.
pub(crate) fn fixed_splits(near: f32, distance: f32, count: usize, fractions: [f32; 3]) -> Option<[f32; MAX_CASCADES]> {
    let distance = distance.max(near.max(1e-3) * 2.0);
    let mut splits = [distance; MAX_CASCADES];
    let mut last = near.max(1e-3);
    for (split, f) in splits.iter_mut().zip(fractions).take(count.saturating_sub(1)) {
        let at = f * distance;
        if !(f.is_finite() && f < 1.0 && at > last) {
            return None;
        }
        *split = at;
        last = at;
    }
    Some(splits)
}

/// The sun's view-projection for a shadow map covering what the camera sees
/// from `near` to `far` away, and its size in world units per texel: an
/// orthographic box around that part of the view, facing along the
/// sunlight, moved in whole shadow-map texels so shadow edges don't shimmer
/// as the camera moves.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn sun_view_proj(camera: &Camera3D, sun_direction: Vec3, near: f32, far: f32, size: u32) -> (Mat4, f32) {
    let back = SUN_REACH * far;
    let (m, texel, _) = sun_box(slice_sphere(camera, near, far), sun_direction, size, 1.0, back);
    (m, texel)
}

/// The smallest sphere (nearly) holding `camera`'s slice from `near` to
/// `far` and that of every camera in `others`: what a cascade shared by
/// several views covers. Just `camera`'s slice without others.
fn cover_sphere(camera: &Camera3D, others: &[Camera3D], near: f32, far: f32) -> (Vec3, f32) {
    let mut sphere = slice_sphere(camera, near, far);
    for other in others {
        let (c, r) = slice_sphere(other, near.max(other.near), far);
        let (center, radius) = sphere;
        let gap = c.distance(center);
        if gap + r <= radius {
            continue; // inside already
        }
        if gap + radius <= r {
            sphere = (c, r);
            continue;
        }
        let grown = (gap + radius + r) * 0.5;
        sphere = (
            center + (c - center) * ((grown - radius) / gap.max(f32::MIN_POSITIVE)),
            grown,
        );
    }
    sphere
}

/// The bounding sphere of what the camera sees from `near` to `far` away:
/// its center and radius. It doesn't change size as the camera turns.
fn slice_sphere(camera: &Camera3D, near: f32, far: f32) -> (Vec3, f32) {
    let far = far.max(camera.near * 2.0);
    // Compute in camera space: inverting a translated view-projection
    // made the radius wobble at rounding boundaries even during tiny moves.
    let near = near.clamp(camera.near, far * 0.5);
    let middle = (near + far) * 0.5;
    let size = camera.viewport();
    let aspect = (size.x / size.y.max(1.0)).max(1e-3);
    let height = far * (camera.fov_y * 0.5).tan();
    let radius = Vec3::new(height * aspect, height, far - middle).length();
    let center = camera.position + camera.forward() * middle;
    (center, radius)
}

/// How much of a cascade box's half-width the views may fill before the
/// shader fades into the next cascade (it starts at 0.85 of what is inside
/// its filter's reach): a little less, for the filter's texels and the
/// normal offset.
const SEALED_EDGE: f32 = 0.8;

/// How deep into the view (distance along the camera's forward axis) every
/// point the camera sees lies within `edge` of the half-width of the sun
/// cascade box `m` and before its far side: points closer than that take
/// their shadow from this cascade or an earlier one, never a later one (the
/// shader picks the first box holding a point). 0 when even the camera's
/// near plane isn't.
///
/// The view up to a depth is the convex hull of its corners, the box is
/// convex and orthographic: checking the four corner rays is enough, and
/// along each the box coordinates change linearly with the depth.
fn sealed_depth(camera: &Camera3D, m: Mat4, edge: f32) -> f32 {
    let size = camera.viewport();
    let aspect = (size.x / size.y.max(1.0)).max(1e-3);
    let up = (camera.fov_y * 0.5).tan();
    let (forward, right, top) = (
        camera.forward(),
        camera.rotation * Vec3::X * up * aspect,
        camera.rotation * Vec3::Y * up,
    );
    let start = m.transform_point3(camera.position);
    let mut deepest = f32::INFINITY;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let step = m.transform_vector3(forward + right * sx + top * sy);
        // The box's sides at +-edge across, its far side at 1 deep (a
        // little before, for rounding).
        let limits = [
            (start.x, step.x, -edge, edge),
            (start.y, step.y, -edge, edge),
            (start.z, step.z, f32::NEG_INFINITY, 0.999),
        ];
        for (at, rate, low, high) in limits {
            let near = at + rate * camera.near;
            if near < low || near > high {
                return 0.0;
            }
            if rate > 0.0 {
                deepest = deepest.min((high - at) / rate);
            } else if rate < 0.0 {
                deepest = deepest.min((low - at) / rate);
            }
        }
    }
    deepest.max(0.0)
}

/// How far towards the sun every cascade's box reaches, in shadow distances:
/// what is further up than that throws no shadow. The same for all cascades,
/// however small: a low sun throws the shadow of a tree far behind the first
/// cascade into it. The maps hold 32-bit floats along the sunlight, so this
/// costs no precision that shows.
const SUN_REACH: f32 = 8.0;

/// [`sun_view_proj`] for a slice of the views (see [`cover_sphere`]) with
/// the box `grow` times as wide as it needs and reaching `back` towards the
/// sun, and how far from the slice's center the box reaches
/// (anything within that distance of it is inside the box).
fn sun_box(slice: (Vec3, f32), sun_direction: Vec3, size: u32, grow: f32, back: f32) -> (Mat4, f32, f32) {
    let light = sun_direction.try_normalize().unwrap_or(Vec3::NEG_Y);
    let (center, radius) = slice;
    let radius = (radius * grow * 16.0).ceil() / 16.0;

    let up = if light.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let rotation = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, light, up);
    // Snap the center to whole texels in the light's view.
    let texel = 2.0 * radius / size.max(1) as f32;
    let snapped = (rotation.transform_point3(center) / texel).round() * texel;
    // Construct the translation directly in light space. A world-space
    // round trip and another look_to introduced non-identical matrices for
    // identical snapped centers (especially along an oblique sun).
    let back = back.max(radius);
    let view = Mat4::from_translation(-snapped - Vec3::Z * back) * rotation;
    let projection =
        glam::camera::rh::proj::directx::orthographic(-radius, radius, -radius, radius, 0.0, back + radius);
    // Snapping moved the box by up to a texel in each direction.
    (projection * view, texel, radius - texel * 2.0)
}

/// The sun direction to draw the cascades from, given the one they were
/// last drawn from (`held`, `None` to start over), the true `sun` and
/// `Lighting::shadow_sun_step` (above 0): `held` while the true direction
/// is within `step` radians of it, otherwise the true direction
/// (normalized), which is held from then on. Holding, rather than snapping
/// to a fixed grid of directions, gives hysteresis for free: after a jump
/// the sun must turn a whole step again, so one wobbling across a boundary
/// can't flip the shadows back and forth, and the steps come every `step`
/// radians whatever axis the sun turns about (a grid's cells shrink
/// towards its poles).
pub(crate) fn hold_sun(held: Option<Vec3>, sun: Vec3, step: f32) -> Vec3 {
    let sun = sun.try_normalize().unwrap_or(Vec3::NEG_Y);
    match held {
        Some(held) if held.dot(sun) >= step.min(std::f32::consts::PI).cos() => held,
        _ => sun,
    }
}

/// The first of `cascades` cascades that can be kept between frames: the
/// far half (cascades 2 and 3 of 4, 1 of 2).
pub(crate) fn far_cascades(cascades: usize) -> usize {
    cascades.div_ceil(2).max(1)
}

/// What a far cascade's shadow map holds (see `Frame3D::cascade_cache`).
#[derive(Clone, Copy, Debug)]
struct CachedCascade {
    view_proj: Mat4,
    texel: f32,
    /// The center of the view's slice it was drawn for, and how far from
    /// there its box reaches.
    center: Vec3,
    reach: f32,
    /// What it was drawn with: a change to any of them draws it again.
    sun: Vec3,
    size: u32,
    cascades: usize,
}

/// How much bigger a far cascade's box is than it needs to be, so the
/// camera can move a while before it must be drawn again.
const CACHE_MARGIN: f32 = 0.2;

/// The most frames a far cascade may be kept for.
pub(crate) const MAX_SHADOW_REFRESH: u32 = 8;

/// `m` with its view cropped to the rectangle `(min, max)` of its
/// normalized view (`-1..1` on both axes): what was inside the rectangle
/// fills the whole view, so the planes of the result bound only that part.
fn cropped(m: Mat4, rect: Option<(glam::Vec2, glam::Vec2)>) -> Mat4 {
    let Some((min, max)) = rect else {
        return m;
    };
    let scale = 2.0 / (max - min).max(glam::Vec2::splat(1e-6));
    let centre = (max + min) * 0.5;
    // x' = (x - centre.x * w) * scale.x, and the same for y.
    let crop = Mat4::from_cols(
        Vec4::new(scale.x, 0.0, 0.0, 0.0),
        Vec4::new(0.0, scale.y, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(-centre.x * scale.x, -centre.y * scale.y, 0.0, 1.0),
    );
    crop * m
}

/// The six planes of a view volume (`xyz` normal pointing in, `w`
/// distance), from a projection-times-view matrix with 0..1 depth: left,
/// right, bottom, top, near, far.
#[doc(hidden)]
pub fn frustum_planes(m: Mat4) -> [Vec4; 6] {
    let r = [m.row(0), m.row(1), m.row(2), m.row(3)];
    let planes = [r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1], r[2], r[3] - r[2]];
    planes.map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE))
}

#[doc(hidden)]
pub fn sphere_visible(planes: &[Vec4], center: Vec3, radius: f32) -> bool {
    planes.iter().all(|p| p.truncate().dot(center) + p.w >= -radius)
}

/// Whether a sphere touches the box from `min` to `max` (its nearest point
/// in the box is within `radius`).
pub(crate) fn sphere_touches_box(center: Vec3, radius: f32, min: Vec3, max: Vec3) -> bool {
    center.clamp(min, max).distance_squared(center) <= radius * radius
}

/// Whether a capsule (a sphere of `radius` swept from `a` to `b`) can be
/// inside the planes: false only when it is wholly outside one of them.
/// Whether some part of the capsule from `a` to `b` of `radius` lies inside
/// all of `planes` at once (normals toward the inside, unit length): the
/// segment is clipped plane by plane, each moved out by the radius. Tighter
/// than [`capsule_visible`], which asks each plane alone.
#[doc(hidden)]
pub fn capsule_crosses<'a>(planes: impl IntoIterator<Item = &'a Vec4>, a: Vec3, b: Vec3, radius: f32) -> bool {
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for p in planes {
        let at_a = p.truncate().dot(a) + p.w + radius;
        let at_b = p.truncate().dot(b) + p.w + radius;
        if at_a < 0.0 && at_b < 0.0 {
            return false;
        }
        if at_a < 0.0 {
            from = from.max(at_a / (at_a - at_b));
        } else if at_b < 0.0 {
            to = to.min(at_a / (at_a - at_b));
        }
        if from > to {
            return false;
        }
    }
    true
}

fn capsule_visible(planes: &[Vec4], a: Vec3, b: Vec3, radius: f32) -> bool {
    planes
        .iter()
        .all(|p| (p.truncate().dot(a) + p.w).max(p.truncate().dot(b) + p.w) >= -radius)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_sphere_touches_a_box_when_its_nearest_point_is_within_reach() {
        use super::{Vec3, sphere_touches_box};
        let (min, max) = (Vec3::ZERO, Vec3::ONE);
        assert!(sphere_touches_box(Vec3::splat(0.5), 0.1, min, max), "inside");
        assert!(
            sphere_touches_box(Vec3::new(1.5, 0.5, 0.5), 0.6, min, max),
            "overlapping a face"
        );
        assert!(
            !sphere_touches_box(Vec3::new(1.5, 0.5, 0.5), 0.4, min, max),
            "short of a face"
        );
        // Near a corner the box is round-cornered for the test, not square.
        assert!(
            !sphere_touches_box(Vec3::splat(1.5), 0.8, min, max),
            "0.87 from the corner"
        );
        assert!(sphere_touches_box(Vec3::splat(1.5), 0.9, min, max));
    }

    #[test]
    fn a_shared_cascade_covers_every_views_slice() {
        let window = glam::Vec2::new(640.0, 360.0);
        let mut a = Camera3D::new(window);
        a.position = Vec3::new(-40.0, 2.0, 0.0);
        a.look_at(Vec3::new(-40.0, 2.0, -10.0));
        let mut b = a;
        b.position = Vec3::new(40.0, 2.0, 0.0);
        b.look_at(Vec3::new(40.0, 2.0, 10.0));
        assert_eq!(
            cover_sphere(&a, &[], 0.1, 20.0),
            slice_sphere(&a, 0.1, 20.0),
            "one view: its own slice"
        );
        let (center, radius) = cover_sphere(&a, &[b], 0.1, 20.0);
        for (c, r) in [slice_sphere(&a, 0.1, 20.0), slice_sphere(&b, 0.1, 20.0)] {
            assert!(
                center.distance(c) + r <= radius * 1.0001,
                "{c} {r} outside {center} {radius}"
            );
        }
        // Nearly as small as it can be: the two slices side by side.
        let (_, ra) = slice_sphere(&a, 0.1, 20.0);
        let (ca, _) = slice_sphere(&a, 0.1, 20.0);
        let (cb, _) = slice_sphere(&b, 0.1, 20.0);
        assert!(radius <= (ca.distance(cb) + 2.0 * ra) * 0.5 + 1e-3);
        // A view inside another's slice changes nothing.
        let mut inside = a;
        inside.position += a.forward() * 5.0;
        let near = cover_sphere(&a, &[inside], 5.0, 20.0);
        assert!(near.1 >= slice_sphere(&a, 5.0, 20.0).1);
    }
    use super::super::TERRAIN_LODS;
    use super::*;
    use crate::color::Color;
    use crate::render::Mesh;
    use glam::Vec2;

    fn camera() -> Camera3D {
        let mut camera = Camera3D::new(Vec2::new(800.0, 800.0));
        camera.position = Vec3::new(0.0, 0.0, 10.0);
        camera.look_at(Vec3::ZERO);
        camera.far = 100.0;
        camera
    }

    #[test]
    fn spheres_outside_the_view_are_culled() {
        let planes = frustum_planes(camera().view_proj());
        let seen = |at: Vec3| sphere_visible(&planes, at, 1.0);
        assert!(seen(Vec3::ZERO));
        assert!(!seen(Vec3::new(0.0, 0.0, 20.0)), "behind");
        assert!(!seen(Vec3::new(0.0, 0.0, -200.0)), "past far");
        assert!(!seen(Vec3::new(50.0, 0.0, 0.0)), "far right");
        assert!(seen(Vec3::new(5.0, 0.0, 0.0)), "just in");
        assert!(seen(Vec3::new(0.0, 0.0, 10.5)), "big enough to reach in");
    }

    #[test]
    fn visible_models_are_grouped_by_mesh() {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); 3],
            ..Default::default()
        };
        let model = |id| Model::new(Mesh { id }).with_color(Color::WHITE);
        for (i, mesh) in [2, 0, 2, 2, 0].into_iter().enumerate() {
            world.spawn((Transform3D::at(Vec3::new(i as f32, 0.0, 0.0)), model(mesh)));
        }
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, 50.0)), model(1))); // behind the camera
        let mut frame = Frame3D::default();
        let lighting = Lighting {
            shadows: false,
            ..Default::default()
        };
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera(), &lighting);
        assert_eq!(frame.runs, vec![(0, 0, 2), (2, 2, 3)]);
        assert_eq!(frame.cascades, 0);
        assert!(frame.shadow_runs.iter().all(Vec::is_empty));
        let xs: Vec<f32> = frame.instances.iter().map(|i| i.model[3][0]).collect();
        assert_eq!(xs, vec![1.0, 4.0, 0.0, 2.0, 3.0]);
    }

    #[test]
    fn groups_with_a_fade_time_crossfade_over_frames_not_distance() {
        use crate::render::{LodFadeTime, LodLevel, LodRenderer};
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); 2],
            ..Default::default()
        };
        let level = |h, id| LodLevel::new(h, vec![LodRenderer::new(Mesh { id })]).with_fade(0.9);
        // Two levels: mesh 0 while 2 m covers 20% of the screen, then mesh 1.
        let group = LodGroup::new(2.0, vec![level(0.2, 0), level(0.01, 1)]);
        world.spawn((Transform3D::default(), group, LodFadeTime(0.5)));
        let lighting = Lighting {
            shadows: false,
            ..Default::default()
        };
        let mut frame = Frame3D {
            lod_dt: Some(0.25),
            ..Default::default()
        };
        let mut at = |frame: &mut Frame3D, z: f32| {
            let mut camera = camera();
            camera.position = Vec3::new(0.0, 0.0, z);
            camera.look_at(Vec3::ZERO);
            frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
            let mut meshes: Vec<(u32, bool)> = frame
                .runs
                .iter()
                .map(|r| (r.0 & !RUN_FLAGS, r.0 & FADED != 0))
                .collect();
            meshes.sort_unstable();
            meshes
        };
        // Near: level 0 alone (the band fade width is not used).
        assert_eq!(at(&mut frame, 4.0), [(0, false)]);
        // Past the threshold: both, dithered, for 0.5 s of frames...
        assert_eq!(at(&mut frame, 20.0), [(0, true), (1, true)]);
        // ... then level 1 alone, the camera having stayed put.
        assert_eq!(at(&mut frame, 20.0), [(1, false)]);
        // A frame without a clock switches at once.
        frame.lod_dt = None;
        assert_eq!(at(&mut frame, 4.0), [(0, false)]);
    }

    #[test]
    fn terrain_tiles_draw_coarser_further_away() {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); TERRAIN_LODS],
            ..Default::default()
        };
        let tile = TerrainTile {
            lods: std::array::from_fn(|id| Mesh { id: id as u32 }),
            lod_distance: 5.0,
        };
        // The camera is at z = 10, looking at the origin.
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, 7.0)), tile)); // 2 away: finest
        world.spawn((Transform3D::at(Vec3::ZERO), tile)); // 9 away: every 2nd height
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -30.0)), tile)); // 39 away: coarsest
        let lighting = Lighting {
            shadows: false,
            ..Default::default()
        };
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera(), &lighting);
        assert_eq!(frame.runs, vec![(0, 0, 1), (1, 1, 1), (3, 2, 1)]);
    }

    #[test]
    fn terrain_tiles_on_none_of_the_cameras_layers_are_left_out() {
        // A first-person view-model camera draws only its own layer: the
        // ground under the player must not be drawn over the world by it.
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); TERRAIN_LODS],
            ..Default::default()
        };
        let tile = TerrainTile {
            lods: std::array::from_fn(|id| Mesh { id: id as u32 }),
            lod_distance: 5.0,
        };
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, 7.0)), tile));
        let lighting = Lighting {
            shadows: false,
            ..Default::default()
        };
        let mut eye = camera();
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &eye, &lighting);
        assert_eq!(frame.visible, 1, "on the camera's layer: drawn");
        eye.layers = crate::camera::RenderLayers::layer(31);
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &eye, &lighting);
        assert_eq!(frame.visible, 0, "another layer's camera leaves it out");
        assert!(frame.runs.is_empty());
    }

    #[test]
    fn a_skinned_model_with_no_shadow_mesh_casts_no_shadow() {
        // A first-person arm: skinned, seen, and casting nothing.
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0)],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 5.0, 10.0);
        camera.look_at(Vec3::ZERO);
        let lighting = Lighting {
            sun_direction: Vec3::new(0.0, -1.0, -0.2),
            shadow_distance: 30.0,
            shadow_cascades: 1,
            ..Default::default()
        };
        let arm = world.spawn((ShadowMesh(None),));
        let mut skins = SkinFrame::default();
        let matrix = Mat4::IDENTITY;
        skins.draws.push(super::super::skin::SkinDraw {
            mesh: 0,
            instance: Instance3D {
                model: matrix.to_cols_array_2d(),
                color: [1.0; 4],
            },
            entity: arm.to_bits(),
            matrix,
            scale: 1.0,
            bounds: (Vec3::ZERO, 1.0),
            first: 0,
            morph_first: 0,
            morph_count: 0,
            material: u32::MAX,
            parts: (0, 0),
            lod: super::super::skin::NOT_LOD,
            posed_motion: false,
        });
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &skins, &camera, &lighting);
        assert_eq!(frame.visible, 1, "the camera draws it");
        assert!(frame.shadow_runs[0].is_empty(), "no shadow: {:?}", frame.shadow_runs[0]);
        // Without the ShadowMesh it casts (the negative control).
        world.remove::<ShadowMesh>(arm);
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &skins, &camera, &lighting);
        assert!(!frame.shadow_runs[0].is_empty(), "its own posed mesh casts");
    }

    #[test]
    fn shadow_casters_include_models_outside_the_view() {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0)],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 5.0, 10.0);
        camera.look_at(Vec3::ZERO);
        let lighting = Lighting {
            sun_direction: Vec3::new(0.0, -1.0, -0.2),
            shadow_distance: 30.0,
            shadow_cascades: 1,
            ..Default::default()
        };
        let model = Model::new(Mesh { id: 0 });
        world.spawn((Transform3D::at(Vec3::ZERO), model)); // seen
        world.spawn((Transform3D::at(Vec3::new(0.0, 40.0, 2.0)), model)); // high above: casts, unseen
        world.spawn((Transform3D::at(Vec3::new(500.0, 0.0, 0.0)), model)); // far away: neither
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        assert_eq!(frame.visible, 1);
        assert_eq!(frame.runs, vec![(0, 0, 1)]);
        assert_eq!(frame.shadow_runs[0], vec![(0, 1, 2)]);
    }

    #[test]
    fn material_overrides_batch_by_mesh_and_material() {
        use crate::render::Material;
        use crate::render::ModelMaterial;
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); 2],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 5.0, 10.0);
        camera.look_at(Vec3::ZERO);
        let lighting = Lighting {
            sun_direction: Vec3::new(0.0, -1.0, -0.2),
            shadow_distance: 30.0,
            shadow_cascades: 1,
            ..Default::default()
        };
        let (wet, dry) = (ModelMaterial(Material { id: 7 }), ModelMaterial(Material { id: 3 }));
        let rock = Model::new(Mesh { id: 0 });
        let at = |x: f32| Transform3D::at(Vec3::new(x, 0.0, 0.0));
        world.spawn((at(0.0), rock)); // its own material
        world.spawn((at(1.0), rock, wet));
        world.spawn((at(2.0), rock, dry));
        world.spawn((at(-1.0), rock, wet));
        world.spawn((at(-2.0), Model::new(Mesh { id: 1 }))); // another mesh
        // Its own shadow mesh keeps that mesh's materials.
        world.spawn((at(3.0), rock, wet, ShadowMesh(Some(Mesh { id: 1 }))));
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        // Past the two meshes, with room for more: one id per pair, in the
        // world's order (archetypes as made: wet, dry, then wet with a shadow mesh).
        let base = frame.override_base;
        assert!(base > 2);
        let pair = |mesh, material| MaterialOverride {
            mesh,
            material,
            parts: (0, 0),
        };
        assert_eq!(frame.material_overrides.list, vec![pair(0, 7), pair(0, 3)]);
        assert_eq!(frame.visible, 6);
        // Wet rocks batch into one run, apart from the plain and dry ones.
        assert_eq!(frame.runs, vec![(0, 0, 1), (1, 1, 1), (base, 2, 3), (base + 1, 5, 1)]);
        // Shadows: the plain rock, the two wet and the dry one, plus the
        // two mesh-1 casters (the other mesh and the shadow mesh).
        assert_eq!(
            frame.shadow_runs[0],
            vec![(0, 6, 1), (1, 7, 2), (base, 9, 2), (base + 1, 11, 1)]
        );
        // Another frame of the same world numbers the pairs alike.
        let mut view = Frame3D::default();
        view.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        assert_eq!(
            (view.override_base, &view.material_overrides.list),
            (base, &frame.material_overrides.list)
        );
    }

    #[test]
    fn part_lists_lod_groups_and_terrain_get_override_ids() {
        use crate::render::LodLevel;
        use crate::render::LodRenderer;
        use crate::render::Material;
        use crate::render::ModelMaterial;
        use crate::render::ModelMaterials;
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); 4],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 5.0, 10.0);
        camera.look_at(Vec3::ZERO);
        let lighting = Lighting {
            shadows: false,
            ..Default::default()
        };
        let m = |id| Material { id };
        let rock = Model::new(Mesh { id: 0 });
        let at = |x: f32| Transform3D::at(Vec3::new(x, 0.0, 0.0));
        // The same list written two ways is one entry; with a whole-mesh
        // material as well it's another.
        world.spawn((at(0.0), rock, ModelMaterials::new(&[(1, m(5)), (0, m(6))])));
        world.spawn((at(1.0), rock, ModelMaterials::new(&[(0, m(6)), (1, m(4)), (1, m(5))])));
        world.spawn((at(2.0), rock, ModelMaterials::new(&[(1, m(5))]), ModelMaterial(m(9))));
        // An empty list is no override.
        world.spawn((at(3.0), rock, ModelMaterials::default()));
        // A group's renderers and a tile's levels take theirs.
        let group = LodGroup::new(1.0, vec![LodLevel::new(0.0, vec![LodRenderer::new(Mesh { id: 1 })])]);
        world.spawn((at(-1.0), group.clone(), ModelMaterial(m(9))));
        world.spawn((at(-2.0), group));
        let tile = TerrainTile {
            lods: [Mesh { id: 2 }, Mesh { id: 3 }, Mesh { id: 3 }, Mesh { id: 3 }],
            lod_distance: 1000.0,
        };
        world.spawn((at(-3.0), tile, ModelMaterials::new(&[(0, m(8))])));
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        let o = &frame.material_overrides;
        let listed: Vec<_> = (o.list.iter())
            .map(|e| (e.mesh, e.material, o.parts_of(e).to_vec()))
            .collect();
        let none = u32::MAX;
        assert_eq!(
            listed,
            vec![
                (0, none, vec![(0, 6), (1, 5)]),
                (0, 9, vec![(1, 5)]),
                (1, 9, vec![]),
                (2, none, vec![(0, 8)]),
                (3, none, vec![(0, 8)]),
            ]
        );
        // The plain rock and the plain group keep their meshes; the tile
        // draws its finest level.
        let base = frame.override_base;
        let meshes: Vec<_> = frame.runs.iter().map(|&(mesh, _, count)| (mesh, count)).collect();
        assert_eq!(
            meshes,
            vec![(0, 1), (1, 1), (base, 2), (base + 1, 1), (base + 2, 1), (base + 3, 1)]
        );
        // Another table of the same world has the same entries.
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        assert_eq!(frame.material_overrides.list.len(), 5);
        // Three distinct lists: the tile's two meshes share theirs.
        assert_eq!(frame.material_overrides.parts.len(), 4);
    }

    #[test]
    fn a_part_resolves_to_its_listed_material_then_the_whole_mesh_one_then_its_own() {
        let parts = [(1, 5), (3, 99)];
        let r = |material, part| MaterialOverride::resolve(material, &parts, part, 2, |id| id < 10);
        assert_eq!(r(u32::MAX, 0), 2); // not listed, no whole-mesh material
        assert_eq!(r(7, 0), 7); // the whole-mesh material
        assert_eq!(r(7, 1), 5); // listed
        assert_eq!(r(7, 3), 7); // listed with a material that doesn't exist
        assert_eq!(r(50, 3), 2); // neither exists
    }

    #[test]
    fn shadowless_meshes_cast_no_shadow() {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0); 2],
            shadowless: vec![false, true],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 5.0, 10.0);
        camera.look_at(Vec3::ZERO);
        let lighting = Lighting {
            sun_direction: Vec3::new(0.0, -1.0, -0.2),
            shadow_distance: 30.0,
            shadow_cascades: 1,
            ..Default::default()
        };
        world.spawn((Transform3D::at(Vec3::ZERO), Model::new(Mesh { id: 0 })));
        world.spawn((Transform3D::at(Vec3::X), Model::new(Mesh { id: 1 }))); // seen, casts nothing
        world.spawn((Transform3D::at(Vec3::new(0.0, 40.0, 2.0)), Model::new(Mesh { id: 1 }))); // neither
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        assert_eq!(frame.visible, 2);
        assert_eq!(frame.runs, vec![(0, 0, 1), (1, 1, 1)]);
        assert_eq!(frame.shadow_runs[0], vec![(0, 2, 1)]);
    }

    #[test]
    fn terrain_casts_the_shadow_of_the_level_the_camera_sees() {
        let mut world = World::new();
        // Bounds big enough to reach into every cascade.
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 500.0); TERRAIN_LODS],
            ..Default::default()
        };
        let tile = TerrainTile {
            lods: std::array::from_fn(|id| Mesh { id: id as u32 }),
            lod_distance: 5.0,
        };
        world.spawn((Transform3D::default(), tile));
        let lighting = Lighting {
            shadow_distance: 100.0,
            shadow_cascades: 4,
            ..Default::default()
        };
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera(), &lighting);
        assert_eq!(frame.runs.iter().map(|r| r.0).collect::<Vec<_>>(), vec![0]);
        let meshes: Vec<Vec<u32>> = frame
            .shadow_runs
            .iter()
            .take(MAX_CASCADES)
            .map(|c| c.iter().map(|r| r.0).collect())
            .collect();
        assert_eq!(meshes, vec![vec![0]; MAX_CASCADES]);
    }

    #[test]
    fn the_shadow_box_holds_the_near_view_and_snaps_to_texels() {
        let camera = camera();
        let sun_dir = Vec3::new(-0.3, -1.0, -0.2);
        let (sun, _) = sun_view_proj(&camera, sun_dir, camera.near, 20.0, SHADOW_MAP_SIZE);
        let in_box = |p: Vec3| {
            let c = sun * p.extend(1.0);
            let n = c.truncate() / c.w;
            n.x.abs() <= 1.0 && n.y.abs() <= 1.0 && (0.0..=1.0).contains(&n.z)
        };
        assert!(in_box(Vec3::ZERO), "what the camera looks at");
        assert!(in_box(camera.position + camera.forward() * 15.0));
        assert!(!in_box(Vec3::new(0.0, 0.0, -200.0)), "past the shadow distance");
        // A small camera move gives the same box, or one moved by whole texels.
        let mut moved = camera;
        moved.position.x += 0.013;
        let a = sun * Vec4::new(0.0, 0.0, 0.0, 1.0);
        let b = sun_view_proj(&moved, sun_dir, moved.near, 20.0, SHADOW_MAP_SIZE).0 * Vec4::new(0.0, 0.0, 0.0, 1.0);
        let texels = (a - b).truncate().truncate() * SHADOW_MAP_SIZE as f32 / 2.0;
        assert!((texels - texels.round()).length() < 2e-2, "{texels}");
    }

    #[test]
    fn cascades_grow_outwards_and_end_at_the_shadow_distance() {
        let s = cascade_splits(0.1, 900.0, 4);
        assert!(s[0] > 0.1 && s[0] < s[1] && s[1] < s[2] && s[2] < s[3], "{s:?}");
        assert_eq!(s[3], 900.0);
        assert!(
            s[0] < 900.0 / 8.0,
            "the first cascade is much smaller than even steps: {s:?}"
        );
        assert_eq!(cascade_splits(0.1, 60.0, 1)[0], 60.0);
    }

    #[test]
    fn fixed_splits_end_cascades_at_their_fractions_or_fall_back() {
        let s = fixed_splits(0.1, 900.0, 4, [0.0333, 0.0867, 0.1733]).expect("valid");
        assert!((s[0] - 29.97).abs() < 0.01 && (s[1] - 78.03).abs() < 0.01, "{s:?}");
        assert!((s[2] - 155.97).abs() < 0.01 && s[3] == 900.0, "{s:?}");
        // Two cascades read the first fraction only.
        assert_eq!(
            fixed_splits(0.1, 100.0, 2, [0.25, 0.0, 0.0]),
            Some([25.0, 100.0, 100.0, 100.0])
        );
        assert_eq!(fixed_splits(0.1, 900.0, 4, [0.2, 0.1, 0.3]), None, "out of order");
        assert_eq!(fixed_splits(0.1, 900.0, 4, [0.1, 0.2, 1.5]), None, "past the distance");
        assert_eq!(fixed_splits(0.1, 900.0, 4, [f32::NAN, 0.2, 0.3]), None);
        assert_eq!(
            fixed_splits(1.0, 900.0, 4, [0.0001, 0.2, 0.3]),
            None,
            "inside the near plane"
        );
    }

    #[test]
    fn near_models_cast_into_near_cascades_only() {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 0.5)],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 2.0, 0.0);
        camera.look_at(Vec3::new(0.0, 2.0, -1.0));
        camera.near = 0.1;
        camera.far = 1000.0;
        let lighting = Lighting {
            sun_direction: Vec3::new(0.0, -1.0, 0.0),
            shadow_distance: 400.0,
            ..Default::default()
        };
        let model = Model::new(Mesh { id: 0 });
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -3.0)), model)); // near
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -350.0)), model)); // far
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        assert_eq!(frame.cascades, 4);
        let counts = frame.shadow_runs.map(|r| r.iter().map(|r| r.2).sum::<u32>());
        assert_eq!(counts[0], 1, "only the near model is in the first cascade");
        // The last cascade's box reaches back to the camera, but the near
        // model's shadow falls straight down, where the first cascade's box
        // holds everything the camera sees: only the far model is drawn.
        assert_eq!(counts[3], 1, "only the far model is in the last cascade");
        assert!(
            frame.cascade_texel[0] < frame.cascade_texel[3] / 10.0,
            "near texels are much finer"
        );
    }

    #[test]
    fn a_capsule_crosses_planes_only_where_it_is_inside_all_at_once() {
        use super::{Vec3, Vec4, capsule_crosses, capsule_visible};
        // x >= 0 and y >= 0: a segment through the third quadrant's corner
        // reaches each half-space alone but never both together.
        let planes = [Vec4::new(1.0, 0.0, 0.0, 0.0), Vec4::new(0.0, 1.0, 0.0, 0.0)];
        let (a, b) = (Vec3::new(-4.0, 1.0, 0.0), Vec3::new(1.0, -4.0, 0.0));
        assert!(capsule_visible(&planes, a, b, 0.1), "each plane alone passes");
        assert!(!capsule_crosses(&planes, a, b, 0.1), "together they don't");
        // Wide enough to reach the corner region: it does.
        assert!(capsule_crosses(&planes, a, b, 2.0));
        // A segment entering the quadrant crosses.
        assert!(capsule_crosses(&planes, a, Vec3::new(4.0, 1.0, 0.0), 0.0));
    }

    #[test]
    fn a_near_caster_goes_into_later_cascades_only_where_its_shadow_can_reach_them() {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 0.5)],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 2.0, 0.0);
        camera.look_at(Vec3::new(0.0, 2.0, -1.0));
        camera.near = 0.1;
        camera.far = 1000.0;
        world.spawn((Transform3D::at(Vec3::new(0.0, 1.0, -3.0)), Model::new(Mesh { id: 0 })));
        let counts = |world: &mut World, sun: Vec3| {
            let lighting = Lighting {
                sun_direction: sun,
                shadow_distance: 400.0,
                shadow_refresh: 1,
                ..Default::default()
            };
            let mut frame = Frame3D::default();
            frame.collect(world, &assets, &SkinFrame::default(), &camera, &lighting);
            frame.shadow_runs.map(|r| r.iter().map(|r| r.2).sum::<u32>())
        };
        // A sun high and ahead throws the shadow back towards the camera:
        // the first cascade alone.
        assert_eq!(counts(&mut world, Vec3::new(0.0, -1.0, 0.3))[..4], [1, 0, 0, 0]);
        // A low sun behind the camera throws it far ahead, into every
        // cascade's stretch (the control: the caster isn't simply dropped).
        assert_eq!(counts(&mut world, Vec3::new(0.0, -0.1, -1.0))[..4], [1, 1, 1, 1]);
    }

    #[test]
    fn what_stands_far_towards_a_low_sun_is_in_every_cascades_box() {
        let mut world = World::new();
        let camera = camera(); // 10 from the origin
        let lighting = Lighting {
            sun_direction: Vec3::new(0.0, -0.1, 1.0),
            shadow_distance: 60.0,
            ..Default::default()
        };
        let mut frame = Frame3D::default();
        frame.collect(
            &mut world,
            &Assets3D::default(),
            &SkinFrame::default(),
            &camera,
            &lighting,
        );
        // The near cascades are a few units wide, and a tree 300 off still
        // throws its shadow into them.
        let sun = lighting.sun_direction.normalize();
        for (i, m) in frame.sun_view_proj.iter().enumerate() {
            let depth = m.transform_point3(camera.position - sun * 300.0).z;
            assert!((0.0..1.0).contains(&depth), "cascade {i}: {depth}");
        }
    }

    #[test]
    fn the_view_is_sealed_in_a_cascade_box_up_to_some_depth() {
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 2.0, 0.0);
        camera.look_at(Vec3::new(0.0, 2.0, -1.0));
        camera.near = 0.1;
        let sun = Vec3::new(0.2, -1.0, 0.1);
        let (m, _, _) = sun_box(slice_sphere(&camera, 0.1, 30.0), sun, 2048, 1.0, 120.0);
        let sealed = sealed_depth(&camera, m, SEALED_EDGE);
        assert!(sealed > 10.0 && sealed < 30.0, "{sealed}");
        // Every corner of the view at that depth is inside the edge, and a
        // little deeper one is not.
        let corner = |depth: f32| {
            let up = (camera.fov_y * 0.5).tan() * depth;
            let size = camera.viewport();
            let right = up * size.x / size.y;
            [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].map(|(sx, sy)| {
                let p = camera.position
                    + camera.forward() * depth
                    + camera.rotation * Vec3::X * right * sx
                    + camera.rotation * Vec3::Y * up * sy;
                let ndc = m.transform_point3(p);
                ndc.x.abs().max(ndc.y.abs())
            })
        };
        assert!(corner(sealed).iter().all(|&e| e <= SEALED_EDGE + 1e-3));
        assert!(corner(sealed * 1.05).iter().any(|&e| e > SEALED_EDGE));
        // A box that doesn't hold the camera seals nothing.
        let mut elsewhere = camera;
        elsewhere.position.x += 1000.0;
        let away = sun_box(slice_sphere(&elsewhere, 0.1, 30.0), sun, 2048, 1.0, 120.0).0;
        assert_eq!(sealed_depth(&camera, away, SEALED_EDGE), 0.0);
    }

    #[test]
    fn lod_instances_carry_their_decal_layers_and_fade_in_separate_slots() {
        use crate::render::LodGroup;
        use crate::render::LodLevel;
        use crate::render::LodRenderer;
        use crate::three::projected::ReceivesDecals;
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 0.5), (Vec3::ZERO, 0.5)],
            ..Default::default()
        };
        let camera = camera(); // 10 from the origin, 60 degree lens
        // A group 4 tall covers about 35% of the screen: inside level 0's
        // fade band (0.3 up to 0.65).
        let group = LodGroup::new(
            4.0,
            vec![
                LodLevel::new(0.3, vec![LodRenderer::new(Mesh { id: 0 })]).with_fade(0.5),
                LodLevel::new(0.05, vec![LodRenderer::new(Mesh { id: 1 })]),
            ],
        );
        world.spawn((Transform3D::default(), group, ReceivesDecals(0b101)));
        let mut frame = Frame3D::default();
        let lighting = Lighting {
            shadows: false,
            ..Default::default()
        };
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        let seen = &frame.instances[..frame.visible];
        assert_eq!(seen.len(), 2, "both levels draw during the fade");
        for i in seen {
            assert_eq!(i.model[0][3], 5.0, "the group's decal layers");
            assert!(i.fade() != 0.0 && i.fade().abs() < 1.0, "{}", i.fade());
        }
        assert!(seen[0].fade() * seen[1].fade() < 0.0, "complementary patterns");
    }

    /// A world with one model near the camera and one far, the camera and
    /// lighting for the shadow cache tests.
    fn cache_scene(refresh: u32) -> (World, Assets3D, Camera3D, Lighting) {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 0.5)],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 2.0, 0.0);
        camera.look_at(Vec3::new(0.0, 2.0, -1.0));
        camera.near = 0.1;
        camera.far = 1000.0;
        let lighting = Lighting {
            sun_direction: Vec3::new(0.2, -1.0, 0.1),
            shadow_distance: 400.0,
            shadow_refresh: refresh,
            ..Default::default()
        };
        let model = Model::new(Mesh { id: 0 });
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -3.0)), model));
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -350.0)), model));
        // One in each far cascade's own stretch too: a near model's shadow
        // falling straight down is only in the first cascade.
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -120.0)), model));
        world.spawn((Transform3D::at(Vec3::new(0.0, 0.0, -200.0)), model));
        (world, assets, camera, lighting)
    }

    #[test]
    fn far_cascades_take_turns_and_keep_their_maps_in_between() {
        let (mut world, assets, camera, lighting) = cache_scene(2);
        let mut frame = Frame3D::default();
        let skins = SkinFrame::default();
        let mut collect = |frame: &mut Frame3D, camera: &Camera3D, lighting: &Lighting| {
            frame.collect(&mut world, &assets, &skins, camera, lighting);
            (frame.redrawn, frame.sun_view_proj, frame.shadow_generations)
        };
        let (first, matrices, _) = collect(&mut frame, &camera, &lighting);
        assert_eq!(first, 0b1111, "the first frame draws every cascade");
        let (second, kept, generations) = collect(&mut frame, &camera, &lighting);
        let (third, _, _) = collect(&mut frame, &camera, &lighting);
        // Near cascades every frame; the far two (2 and 3) alternate.
        assert_eq!(second & 0b11, 0b11);
        assert_eq!(third & 0b11, 0b11);
        assert_eq!((second | third) & 0b1100, 0b1100);
        assert_eq!((second & third) & 0b1100, 0, "{second:b} {third:b}");
        let skipped = if second & 0b100 == 0 { 2 } else { 3 };
        assert_eq!(
            kept[skipped], matrices[skipped],
            "a kept cascade samples the map it drew"
        );
        assert!(
            frame.shadow_runs[2..4].iter().all(|r| !r.is_empty()),
            "held or not, the far cascades list their casters"
        );
        assert_eq!(
            frame.shadow_generations, generations,
            "unchanged: a renderer keeps both far maps"
        );
    }

    #[test]
    fn a_kept_cascade_is_drawn_again_when_the_camera_leaves_it_or_the_sun_moves() {
        let (mut world, assets, mut camera, mut lighting) = cache_scene(8);
        let mut frame = Frame3D::default();
        let mut redrawn = |camera: &Camera3D, lighting: &Lighting| {
            frame.collect(&mut world, &assets, &SkinFrame::default(), camera, lighting);
            frame.redrawn
        };
        redrawn(&camera, &lighting);
        // Still: at most one far cascade's turn comes up each frame.
        let still = redrawn(&camera, &lighting);
        assert!((still & 0b1100).count_ones() <= 1, "{still:b}");
        // A small step stays inside the bigger boxes.
        camera.position.x += 1.0;
        let step = redrawn(&camera, &lighting);
        assert!((step & 0b1100).count_ones() <= 1, "{step:b}");
        // A long way: every cascade is drawn again.
        camera.position.x += 500.0;
        assert_eq!(redrawn(&camera, &lighting), 0b1111);
        redrawn(&camera, &lighting);
        // The sun moves: the same.
        lighting.sun_direction.x += 0.01;
        assert_eq!(redrawn(&camera, &lighting), 0b1111);
        // So does a new shadow map size.
        lighting.shadow_resolution = 1024;
        assert_eq!(redrawn(&camera, &lighting), 0b1111);
    }

    /// The sun direction `degrees` around the Y axis from the start, tilted
    /// 50 degrees down.
    fn turned(degrees: f32) -> Vec3 {
        let (s, c) = degrees.to_radians().sin_cos();
        Vec3::new(c * 0.64, -0.77, s * 0.64)
    }

    #[test]
    fn a_held_sun_moves_only_past_the_step_and_does_not_flip_back() {
        let step = 2f32.to_radians();
        let start = hold_sun(None, turned(0.0), step);
        assert!(
            (start - turned(0.0).normalize()).length() < 1e-6,
            "starts at the true direction"
        );
        // Turning less than a step (0.64 of the yaw is the angle, tilted).
        let mut held = start;
        for d in [0.5, 1.0, 2.0, 3.0] {
            held = hold_sun(Some(held), turned(d), step);
            assert_eq!(held, start, "{d} degrees of yaw is less than a 2 degree step");
        }
        // Past the step: it jumps to the true direction.
        let past = hold_sun(Some(held), turned(3.4), step);
        assert_ne!(past, start);
        assert!(past.angle_between(turned(3.4)) < 1e-4);
        // Hysteresis: wobbling back across the boundary keeps the new one.
        for d in [3.2, 3.0, 3.4, 2.8, 3.6] {
            assert_eq!(hold_sun(Some(past), turned(d), step), past, "{d}");
        }
        // And the old one would have flipped back on the same wobble: it is
        // the true direction past the step, not a fixed boundary, that counts.
        assert_eq!(hold_sun(Some(start), turned(3.0), step), start);
        // Deterministic: the same frames give the same directions.
        let run = |frames: usize| {
            let mut held = None;
            (0..frames)
                .map(|i| {
                    let d = hold_sun(held, turned(i as f32 * 0.05), step);
                    held = Some(d);
                    d
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(run(400), run(400));
        let changes = run(400).windows(2).filter(|w| w[0] != w[1]).count();
        // 20 degrees of yaw, about 12.8 of turn: six 2-degree steps.
        assert_eq!(changes, 6);
    }

    #[test]
    fn a_held_sun_keeps_the_cascades_and_their_cache_until_the_step() {
        let (mut world, assets, camera, mut lighting) = cache_scene(8);
        lighting.shadow_sun_step = 2f32.to_radians();
        let mut frame = Frame3D::default();
        let mut far_draws = 0;
        let mut changes = 0;
        let mut last = None;
        for i in 0..120 {
            lighting.sun_direction = turned(i as f32 * 0.05);
            frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
            far_draws += (frame.redrawn & 0b1100).count_ones();
            if last.is_some_and(|m| m != frame.sun_view_proj) {
                changes += 1;
            }
            last = Some(frame.sun_view_proj);
        }
        // 6 degrees of yaw is about 3.8 of turn: one step, at frame 2/0.05.
        assert_eq!(changes, 1, "the cascades move once");
        // Far cascades: drawn on the first frame and at the step (2 each),
        // otherwise only when their turn comes, every 8 frames.
        let turns = 2 * 120 / 8;
        assert!(far_draws <= 4 + turns, "{far_draws} far draws");
        // Without the step, the moving sun draws them every frame.
        lighting.shadow_sun_step = 0.0;
        let mut exact = 0;
        for i in 0..120 {
            lighting.sun_direction = turned(i as f32 * 0.05);
            frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
            exact += (frame.redrawn & 0b1100).count_ones();
        }
        assert_eq!(exact, 240);
    }

    #[test]
    fn a_changed_step_or_no_shadows_starts_the_hold_over() {
        let (mut world, assets, camera, mut lighting) = cache_scene(1);
        let mut frame = Frame3D::default();
        let mut collect = |frame: &mut Frame3D, lighting: &Lighting| {
            frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, lighting);
            frame.sun_view_proj
        };
        lighting.shadow_sun_step = 0.1;
        lighting.sun_direction = turned(0.0);
        let held = collect(&mut frame, &lighting);
        lighting.sun_direction = turned(1.0);
        assert_eq!(collect(&mut frame, &lighting), held, "held within the step");
        let exact = {
            let mut fresh = Frame3D::default();
            collect(&mut fresh, &lighting)
        };
        assert_ne!(exact, held);
        lighting.shadow_sun_step = 0.2;
        assert_eq!(
            collect(&mut frame, &lighting),
            exact,
            "a new step starts at the true direction"
        );
        lighting.shadows = false;
        collect(&mut frame, &lighting);
        lighting.shadows = true;
        lighting.sun_direction = turned(2.0);
        let fresh = {
            let mut fresh = Frame3D::default();
            collect(&mut fresh, &lighting)
        };
        assert_eq!(collect(&mut frame, &lighting), fresh, "shadows back on: starts over");
        // A step of 0 is today's behaviour: the exact direction, bit for bit.
        lighting.shadow_sun_step = 0.0;
        let splits = cascade_splits(camera.near, lighting.shadow_distance, 4);
        let (m, _) = sun_view_proj(
            &camera,
            lighting.sun_direction,
            splits[2],
            splits[3],
            lighting.shadow_size(0),
        );
        assert_eq!(collect(&mut frame, &lighting)[3], m);
    }

    #[test]
    fn refresh_1_draws_every_cascade_every_frame_in_tight_boxes() {
        let (mut world, assets, camera, lighting) = cache_scene(1);
        let mut frame = Frame3D::default();
        for _ in 0..3 {
            frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
            assert_eq!(frame.redrawn, 0b1111);
        }
        let splits = cascade_splits(camera.near, lighting.shadow_distance, 4);
        let (tight, _) = sun_view_proj(
            &camera,
            lighting.sun_direction,
            splits[2],
            splits[3],
            lighting.shadow_size(0),
        );
        assert_eq!(frame.sun_view_proj[3], tight);
        // With caching on, the far boxes are a little bigger: coarser texels.
        let (mut world, assets, camera, lighting) = cache_scene(2);
        let mut cached = Frame3D::default();
        cached.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        assert!(cached.cascade_texel[3] > frame.cascade_texel[3] * 1.15);
        assert_eq!(cached.cascade_texel[0], frame.cascade_texel[0]);
    }

    #[test]
    fn the_far_half_of_the_cascades_can_be_kept() {
        assert_eq!((1..=4).map(far_cascades).collect::<Vec<_>>(), [1, 1, 2, 2]);
    }

    /// How many shadow instances each cascade draws, after one collect of
    /// `models` (position, radius of a unit-mesh model scaled to it).
    fn cascade_counts(models: &[(Vec3, f32)], sun: Vec3) -> [u32; MAX_CASCADES] {
        let mut world = World::new();
        let assets = Assets3D {
            bounds: vec![(Vec3::ZERO, 1.0)],
            ..Default::default()
        };
        let mut camera = camera();
        camera.position = Vec3::new(0.0, 2.0, 0.0);
        camera.look_at(Vec3::new(0.0, 2.0, -1.0)); // looking down -z
        camera.near = 0.1;
        camera.far = 1000.0;
        let lighting = Lighting {
            sun_direction: sun,
            shadow_distance: 200.0,
            shadow_refresh: 1,
            ..Default::default()
        };
        for &(at, radius) in models {
            let mut t = Transform3D::at(at);
            t.scale = Vec3::splat(radius);
            world.spawn((t, Model::new(Mesh { id: 0 })));
        }
        let mut frame = Frame3D::default();
        frame.collect(&mut world, &assets, &SkinFrame::default(), &camera, &lighting);
        let mut counts = [0; MAX_CASCADES];
        for (i, runs) in frame.shadow_runs.iter().take(MAX_CASCADES).enumerate() {
            counts[i] = runs.iter().map(|r| r.2).sum();
        }
        counts
    }

    #[test]
    fn casters_whose_shadow_cant_reach_the_view_are_skipped() {
        // A tree 15 m behind the camera. With the sun behind the camera the
        // shadow falls forwards into the view; with the sun in front it falls
        // away, behind the camera, where nothing it shades is seen.
        let tree = [(Vec3::new(0.0, 3.0, 15.0), 3.0)];
        let towards_view = cascade_counts(&tree, Vec3::new(0.0, -0.5, -1.0));
        let away = cascade_counts(&tree, Vec3::new(0.0, -0.5, 1.0));
        assert!(towards_view.iter().sum::<u32>() > 0, "{towards_view:?}");
        assert_eq!(away, [0; MAX_CASCADES]);
    }

    #[test]
    fn casters_smaller_than_a_texel_are_left_out_of_coarse_cascades() {
        let sun = Vec3::new(0.2, -1.0, 0.1);
        // Pebbles 150 m away, in the last cascade (texels of about 10 cm).
        let small = cascade_counts(&[(Vec3::new(0.0, 0.0, -150.0), 0.02)], sun);
        let big = cascade_counts(&[(Vec3::new(0.0, 0.0, -150.0), 0.5)], sun);
        assert_eq!(small[3], 0, "{small:?}");
        assert_eq!(big[3], 1, "{big:?}");
        // Near the camera (in view, at eye height) the same pebble still
        // casts: fine texels.
        let near = cascade_counts(&[(Vec3::new(0.0, 2.0, -3.0), 0.02)], sun);
        assert_eq!(near[0], 1, "{near:?}");
    }
}

#[cfg(test)]
mod stable_shadow_tests {
    use super::*;
    #[test]
    fn translated_and_rotated_cameras_keep_a_bit_stable_sphere_radius() {
        let mut camera = Camera3D::new(glam::Vec2::new(1280.0, 720.0));
        let (_, radius) = slice_sphere(&camera, 0.1, 50.0);
        let sun = Vec3::new(0.3, -0.8, 0.4);
        let mut reused = 0;
        let mut previous = sun_view_proj(&camera, sun, 0.1, 50.0, 1024).0;
        for i in 0..200 {
            camera.position.x += 0.0001;
            assert_eq!(slice_sphere(&camera, 0.1, 50.0).1, radius);
            let current = sun_view_proj(&camera, sun, 0.1, 50.0, 1024).0;
            reused += usize::from(current == previous);
            previous = current;
            camera.rotation = glam::Quat::from_rotation_y(i as f32 * 0.000001) * camera.rotation;
        }
        assert!(
            reused > 150,
            "small camera moves should preserve exact projections: {reused}"
        );
        camera.position = Vec3::splat(100_000.0);
        assert_eq!(slice_sphere(&camera, 0.1, 50.0).1, radius);
    }
}

#[cfg(test)]
mod view_reuse_tests {
    use super::Frame3D;

    fn targets(frame: &Frame3D) -> Vec<u32> {
        frame.views.iter().map(|v| v.target).collect()
    }

    /// A frame with views for `ids`, each marked with its own target.
    fn drawing(frame: &mut Frame3D, ids: &[u32], live: &[u32]) {
        frame.reuse_views(ids.iter().copied(), |id| live.contains(&id));
        for (view, &id) in frame.views.iter_mut().zip(ids) {
            view.target = id;
        }
    }

    #[test]
    fn a_camera_that_skips_frames_gets_its_frame_back() {
        let mut frame = Frame3D::default();
        drawing(&mut frame, &[7], &[7]);
        frame.views[0].size = (64, 32); // stands for what it collected
        drawing(&mut frame, &[], &[7]);
        assert!(frame.views.is_empty(), "not drawn this frame");
        assert_eq!(frame.spare_views.len(), 1, "kept for the next time");
        drawing(&mut frame, &[7], &[7]);
        assert_eq!(frame.views[0].size, (64, 32), "the same frame as before");
    }

    #[test]
    fn frames_follow_their_targets_when_cameras_reorder() {
        let mut frame = Frame3D::default();
        drawing(&mut frame, &[1, 2], &[1, 2]);
        frame.views[0].size = (1, 1);
        frame.views[1].size = (2, 2);
        drawing(&mut frame, &[2, 1], &[1, 2]);
        assert_eq!(targets(&frame), vec![2, 1]);
        assert_eq!(frame.views[0].size, (2, 2));
        assert_eq!(frame.views[1].size, (1, 1));
    }

    #[test]
    fn spares_of_freed_targets_are_dropped() {
        let mut frame = Frame3D::default();
        drawing(&mut frame, &[1, 2, 3], &[1, 2, 3]);
        // Targets 1 and 3 freed: only 2's frame is kept, whatever its place.
        drawing(&mut frame, &[], &[2]);
        let kept: Vec<u32> = frame.spare_views.iter().map(|v| v.target).collect();
        assert_eq!(kept, vec![2]);
    }

    #[test]
    fn a_new_target_never_takes_another_targets_frame() {
        // An icon (its own world) must not inherit what a reflection collected.
        let mut frame = Frame3D::default();
        drawing(&mut frame, &[1], &[1, 9]);
        frame.views[0].size = (64, 32);
        drawing(&mut frame, &[9], &[1, 9]);
        assert_eq!(frame.views[0].size, (0, 0), "a fresh frame");
        assert_eq!(frame.spare_views.len(), 1, "1's frame still waits for it");
    }
}
