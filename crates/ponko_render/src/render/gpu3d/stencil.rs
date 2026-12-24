//! Materials with a stencil state ([`crate::render::Stencil`]).
//!
//! A stencil state is part of a render pipeline, so each stencil material
//! draws its color with pipelines of its own, built from its shader's
//! [`SideBuilder`](super::shaders::SideBuilder) the first time a frame
//! needs them (like the shader's own crossfade and shared variants). Only
//! the color roles have them: opaque (over the prepass or writing its own
//! depth), opaque with alpha to coverage, and transparent, the last one
//! also read-only for the split transparent pass while it samples the
//! depth it tests against, and so can't write the stencil beside it. Once
//! a see-through material writes the stencil, that pass samples a copy of
//! the depth instead and writes the stencil (`settle_stencil_pass`; the GL
//! backend keeps its read-only pass). First-person held items
//! (`view_model.rs`) draw with the solid role and, when cut out, with a
//! view-model cut-out pipeline of their own, both with the stencil. Every
//! other pass draws stencil materials with their shader's ordinary
//! pipelines.
//!
//! The scene depth gets stencil bits ([`STENCIL_FORMAT`]) only once a
//! material has a stencil state: until then every pipeline and target is
//! as it was. The switch rebuilds what draws into the scene depth, as a
//! change of sample count does, and stays for the renderer's life.

use std::sync::{Arc, OnceLock, Weak};

use super::shaders::{ShaderPipelines, Shaders};
use super::variants::Pass;
use super::{Instancing, PipelineRole, ShaderVariant, Sides};
use crate::render::{Stencil, StencilCompare, StencilFace, StencilOp};

/// The scene depth with stencil: 24-bit (or more) depth and 8-bit stencil,
/// on every backend including WebGL2.
#[doc(hidden)]
pub const STENCIL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;

/// The roles with stencil pipelines, in the order of a set's slots.
const ROLES: [PipelineRole; 4] = [
    PipelineRole::Opaque,
    PipelineRole::OpaqueSolid,
    PipelineRole::OpaqueCoverage,
    PipelineRole::Transparent,
];
const INSTANCING: [Instancing; 4] = [
    Instancing::Plain,
    Instancing::Crossfade,
    Instancing::Shared,
    Instancing::Custom,
];
/// Pipelines per set: every instancing and role, writing and read-only,
/// then the view model's cut-out pipeline for every instancing; then all of
/// them again for mirrored draws.
const SLOTS: usize = FACING_SLOTS * 2;
const FACING_SLOTS: usize = ROLE_SLOTS + INSTANCING.len();
const ROLE_SLOTS: usize = ROLES.len() * INSTANCING.len() * 2;

/// One stencil material's pipelines.
struct StencilSet {
    /// The shader set they are built from; a different one in the shader's
    /// slot (a reload, a new sample count or depth format) makes them stale.
    shader: Arc<ShaderPipelines>,
    slot: u32,
    sides: Sides,
    state: wgpu::StencilState,
    /// [`Stencil::order`] and [`Stencil::reference`].
    order: i32,
    reference: u32,
    /// A see-through material whose stencil can change the stored value:
    /// the transparent pass must be able to write the stencil for it.
    blended_writer: bool,
    /// Shared by every material with the same shader set, sides and
    /// stencil state (the reference and order are set per draw): a new
    /// such material builds nothing.
    pipelines: Arc<[OnceLock<Option<wgpu::RenderPipeline>>; SLOTS]>,
}

/// A set of unbuilt stencil pipelines.
fn unbuilt() -> Arc<[OnceLock<Option<wgpu::RenderPipeline>>; SLOTS]> {
    // wgpu objects aren't `Send` on wasm (one thread): the `Arc` only shares them.
    #[allow(clippy::arc_with_non_send_sync)]
    let pipelines = Arc::new(std::array::from_fn(|_| OnceLock::new()));
    pipelines
}

impl StencilSet {
    fn new(shaders: &Shaders, slot: u32, sides: Sides, stencil: &Stencil) -> Self {
        Self {
            shader: shaders.sets[slot as usize].clone(),
            slot,
            sides,
            state: state(stencil),
            order: stencil.order,
            reference: u32::from(stencil.reference),
            blended_writer: false,
            pipelines: unbuilt(),
        }
    }
}

/// Every stencil material's pipelines, by material id.
#[derive(Default)]
#[doc(hidden)]
pub struct StencilPipelines {
    by_material: Vec<Option<StencilSet>>,
    /// The ids with a set, so a frame checks only those.
    ids: Vec<u32>,
    /// Whether some material ever had a stencil: the scene depth then has
    /// stencil bits.
    #[doc(hidden)]
    pub wanted: bool,
    /// The pipelines of shader sets replaced by a composition with other
    /// parts (see [`StencilPipelines::adopt`]), while those sets are kept:
    /// switching back takes them instead of building them again.
    kept: Vec<(Weak<ShaderPipelines>, Sides, wgpu::StencilState, Pipelines)>,
}

type Pipelines = Arc<[OnceLock<Option<wgpu::RenderPipeline>>; SLOTS]>;

impl StencilPipelines {
    /// Material `id` now draws with `stencil` (or none), shader `slot` and
    /// `double_sided`; `transparent`: it draws in the transparent pass.
    pub(super) fn assign(
        &mut self,
        shaders: &Shaders,
        id: u32,
        stencil: Option<&Stencil>,
        slot: u32,
        double_sided: bool,
        transparent: bool,
    ) {
        let i = id as usize;
        match stencil {
            Some(stencil) => {
                self.wanted = true;
                if self.by_material.len() <= i {
                    self.by_material.resize_with(i + 1, || None);
                }
                let state = state(stencil);
                let sides = Sides::of(double_sided);
                let same = self.by_material[i]
                    .as_ref()
                    .is_some_and(|s| s.state == state && s.slot == slot && s.sides == sides);
                if !same {
                    let mut set = StencilSet::new(shaders, slot, sides, stencil);
                    // Another material drawing the same way: its pipelines.
                    if let Some(other) =
                        self.by_material.iter().flatten().find(|o| {
                            Arc::ptr_eq(&o.shader, &set.shader) && o.sides == set.sides && o.state == set.state
                        })
                    {
                        set.pipelines = other.pipelines.clone();
                    }
                    self.by_material[i] = Some(set);
                }
                if let Some(set) = self.by_material[i].as_mut() {
                    set.order = stencil.order;
                    set.reference = u32::from(stencil.reference);
                    set.blended_writer = transparent && stencil.writes();
                }
                if !self.ids.contains(&id) {
                    self.ids.push(id);
                }
            }
            None => {
                if let Some(set) = self.by_material.get_mut(i) {
                    *set = None;
                }
                self.ids.retain(|&m| m != id);
            }
        }
    }

    /// Drops the pipelines whose shader set changed (a reload, a freed
    /// shader, a new sample count or depth format): they are built again
    /// from the current one when drawn.
    #[doc(hidden)]
    pub fn refresh(&mut self, shaders: &Shaders) {
        for &id in &self.ids {
            let Some(set) = self.by_material[id as usize].as_mut() else {
                continue;
            };
            let current = &shaders.sets[(set.slot as usize).min(shaders.sets.len() - 1)];
            if !Arc::ptr_eq(&set.shader, current) {
                set.shader = current.clone();
                set.pipelines = self
                    .kept
                    .iter()
                    .find(|(s, sides, state, _)| {
                        std::ptr::eq(s.as_ptr(), Arc::as_ptr(current)) && *sides == set.sides && *state == set.state
                    })
                    .map_or_else(unbuilt, |(.., pipelines)| pipelines.clone());
            }
        }
        self.kept.retain(|(s, ..)| s.strong_count() > 0);
        self.share();
    }

    /// Materials drawing the same way (shader set, sides, stencil state)
    /// take the first one's pipelines, where theirs are unbuilt.
    fn share(&mut self) {
        for (n, &id) in self.ids.iter().enumerate() {
            let Some(set) = self.by_material[id as usize].as_ref() else {
                continue;
            };
            if set.pipelines.iter().any(|p| p.get().is_some()) {
                continue;
            }
            let found = self.ids[..n].iter().find_map(|&other| {
                let o = self.by_material[other as usize].as_ref()?;
                (Arc::ptr_eq(&o.shader, &set.shader) && o.sides == set.sides && o.state == set.state)
                    .then(|| o.pipelines.clone())
            });
            if let Some(pipelines) = found
                && let Some(set) = self.by_material[id as usize].as_mut()
            {
                set.pipelines = pipelines;
            }
        }
    }

    /// A freed shader's materials keep their stencil state with the built-in shader.
    pub(super) fn use_builtin_shader(&mut self, shaders: &Shaders, material: usize) {
        if let Some(Some(set)) = self.by_material.get_mut(material) {
            set.slot = 0;
            set.shader = shaders.sets[0].clone();
            set.pipelines = unbuilt();
        }
    }

    /// Whether material `id` has a stencil state.
    #[doc(hidden)]
    pub fn has(&self, id: u32) -> bool {
        self.by_material.get(id as usize).is_some_and(Option::is_some)
    }

    /// Material `id`'s stencil reference, if it has a stencil state.
    #[doc(hidden)]
    pub fn reference(&self, id: u32) -> Option<u32> {
        self.by_material.get(id as usize)?.as_ref().map(|s| s.reference)
    }

    /// Whether any live material has a stencil state.
    #[doc(hidden)]
    pub fn any(&self) -> bool {
        !self.ids.is_empty()
    }

    /// Whether any live see-through material writes the stencil (blending
    /// each covered pixel once, say).
    pub(super) fn blended_writer(&self) -> bool {
        self.ids
            .iter()
            .any(|&id| self.by_material[id as usize].as_ref().is_some_and(|s| s.blended_writer))
    }

    /// Builds every stencil material's pipelines a frame would otherwise
    /// build when it first draws one (all roles and instancing, stencil
    /// writes on and off; not the view model's, nor mirrored draws'):
    /// (built, total) slots.
    #[doc(hidden)]
    pub fn warm(&self) -> (usize, usize) {
        for &id in &self.ids {
            let Some(Some(set)) = self.by_material.get(id as usize) else {
                continue;
            };
            for instancing in INSTANCING
                .into_iter()
                .filter(|&i| set.shader.has_own_set(ShaderVariant::new(set.sides, i)))
            {
                for role in ROLES {
                    for read_only in [false, true] {
                        let _ = self.pipeline(id, ShaderVariant::new(set.sides, instancing), role, read_only);
                    }
                }
            }
        }
        // A shader that doesn't read the custom value has no Custom
        // pipelines of its own (see `ShaderPipelines::has_own_set`).
        let slots = ROLE_SLOTS;
        let (mut built, mut total) = (0, 0);
        for set in self
            .ids
            .iter()
            .filter_map(|&id| self.by_material.get(id as usize)?.as_ref())
        {
            let own = |slot: &usize| {
                let instancing = INSTANCING[slot / (ROLES.len() * 2)];
                set.shader.has_own_set(ShaderVariant::new(set.sides, instancing))
            };
            built += (0..slots)
                .filter(own)
                .filter(|&s| set.pipelines[s].get().is_some())
                .count();
            total += (0..slots).filter(own).count();
        }
        (built, total)
    }

    /// Adds what is not built yet of the pipelines frames draw the stencil
    /// materials with to `jobs`. `blend`: whether a material is cut out,
    /// see-through; `want`: whether something draws the shader in a slot as
    /// a variant; whether the frame multisamples, has a full depth prepass.
    pub(super) fn unbuilt(
        &self,
        jobs: &mut Vec<super::shaders::AheadJob>,
        blend: impl Fn(u32) -> (bool, bool),
        want: impl Fn(u32, ShaderVariant) -> bool,
        (coverage, full_prepass): (bool, bool),
    ) {
        for &id in &self.ids {
            let Some(set) = self.by_material[id as usize].as_ref() else {
                continue;
            };
            let (cutout, transparent) = blend(id);
            let pass = if transparent { Pass::Transparent } else { Pass::Opaque };
            // Solid ones write their own depth (see `draw_role`).
            let full = full_prepass && (cutout || transparent);
            let Some(role) = PipelineRole::for_pass(pass, cutout, transparent, coverage, full) else {
                continue;
            };
            let Some(r) = ROLES.iter().position(|&x| x == role) else {
                continue;
            };
            for variant in ShaderVariant::ALL {
                if variant.sides != set.sides || !want(set.slot, variant) || !set.shader.has_own_set(variant) {
                    continue;
                }
                let Some(n) = INSTANCING.iter().position(|&x| x == variant.instancing) else {
                    continue;
                };
                // A see-through one also without writing the stencil.
                for read_only in 0..1 + usize::from(transparent) {
                    let slot = facing(variant) + (n * ROLES.len() + r) * 2 + read_only;
                    if set.pipelines[slot].get().is_none() {
                        jobs.push(super::shaders::AheadJob::Stencil(StencilJob {
                            shader: set.shader.clone(),
                            sides: set.sides,
                            state: set.state.clone(),
                            pipelines: set.pipelines.clone(),
                            slot,
                        }));
                    }
                }
            }
        }
    }

    /// Material `id`'s pipeline of `role` for a draw of `variant`, built
    /// now if needed; `read_only`: its stencil writes off. `None` when it has no
    /// stencil or `role` no stencil pipeline (the caller then uses the
    /// shader's own).
    #[doc(hidden)]
    pub fn pipeline(
        &self,
        id: u32,
        variant: ShaderVariant,
        role: PipelineRole,
        read_only: bool,
    ) -> Option<&wgpu::RenderPipeline> {
        let set = self.by_material.get(id as usize)?.as_ref()?;
        let r = ROLES.iter().position(|&x| x == role)?;
        let n = INSTANCING.iter().position(|&x| x == variant.instancing)?;
        let slot = facing(variant) + (n * ROLES.len() + r) * 2 + usize::from(read_only);
        drawn(set, slot)
    }

    /// Material `id`'s view-model cut-out pipeline for `variant` (see
    /// `ShaderPipelines::view_model_cutout`), with its stencil, built now
    /// if needed; `None` when it has no stencil.
    pub(super) fn view_model_cutout(&self, id: u32, variant: ShaderVariant) -> Option<&wgpu::RenderPipeline> {
        let set = self.by_material.get(id as usize)?.as_ref()?;
        let n = INSTANCING.iter().position(|&x| x == variant.instancing)?;
        let slot = facing(variant) + ROLE_SLOTS + n;
        drawn(set, slot)
    }

    /// The stencil pipeline sets drawn now and which of their pipelines are
    /// built, for a composition built off the frame (see
    /// `Shaders::set_parts`); `None` without stencil materials.
    #[doc(hidden)]
    pub fn parts(&self) -> Option<StencilParts> {
        let mut drawn: Vec<StencilDrawn> = Vec::new();
        for &id in &self.ids {
            let Some(set) = self.by_material[id as usize].as_ref() else {
                continue;
            };
            if drawn.iter().any(|d| {
                std::ptr::eq(d.shader.as_ptr(), Arc::as_ptr(&set.shader))
                    && d.sides == set.sides
                    && d.state == set.state
            }) {
                continue;
            }
            drawn.push(StencilDrawn {
                shader: Arc::downgrade(&set.shader),
                sides: set.sides,
                state: set.state.clone(),
                built: std::array::from_fn(|i| set.pipelines[i].get().is_some()),
            });
        }
        (!drawn.is_empty()).then_some(StencilParts { drawn })
    }

    /// The pipelines built off the frame for `new`, the shader set that
    /// replaces `old`: the materials drawing with `old` take them.
    #[doc(hidden)]
    pub fn adopt(&mut self, old: &Arc<ShaderPipelines>, new: &Arc<ShaderPipelines>, built: Vec<StencilBuilt>) {
        for &id in &self.ids {
            let Some(set) = self.by_material[id as usize].as_mut() else {
                continue;
            };
            if !Arc::ptr_eq(&set.shader, old) {
                continue;
            }
            if let Some(b) = built.iter().find(|b| b.sides == set.sides && b.state == set.state) {
                if !self.kept.iter().any(|(s, sides, state, _)| {
                    std::ptr::eq(s.as_ptr(), Arc::as_ptr(old)) && *sides == set.sides && *state == set.state
                }) {
                    self.kept
                        .push((Arc::downgrade(old), set.sides, set.state.clone(), set.pipelines.clone()));
                }
                set.shader = new.clone();
                set.pipelines = b.pipelines.clone();
            }
        }
    }
}

/// One stencil pipeline set drawn when a composition started.
struct StencilDrawn {
    shader: Weak<ShaderPipelines>,
    sides: Sides,
    state: wgpu::StencilState,
    built: [bool; SLOTS],
}

/// What composing the material shaders again for new parts needs to build
/// their stencil pipelines off the frame (see `StencilPipelines::parts`).
#[doc(hidden)]
pub struct StencilParts {
    drawn: Vec<StencilDrawn>,
}

/// A stencil pipeline set built off the frame for a shader set composed
/// with new parts.
#[doc(hidden)]
pub struct StencilBuilt {
    sides: Sides,
    state: wgpu::StencilState,
    pipelines: Pipelines,
}

impl StencilParts {
    /// The stencil pipeline sets `old` had, built for `new` (the same
    /// shader composed with new parts) on the calling thread: the slots
    /// that were built.
    pub(super) fn build_for(&self, old: &ShaderPipelines, new: &ShaderPipelines) -> Vec<StencilBuilt> {
        self.drawn
            .iter()
            .filter(|d| std::ptr::eq(d.shader.as_ptr(), old))
            .map(|d| {
                let pipelines = unbuilt();
                for (slot, cell) in pipelines.iter().enumerate() {
                    if d.built[slot] {
                        let _ = cell.set(build_slot(new, d.sides, &d.state, slot));
                    }
                }
                StencilBuilt {
                    sides: d.sides,
                    state: d.state.clone(),
                    pipelines,
                }
            })
            .collect()
    }
}

/// A stencil pipeline to build ahead of the frame that draws with it.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the web has no thread that builds ahead
pub(super) struct StencilJob {
    shader: Arc<ShaderPipelines>,
    sides: Sides,
    state: wgpu::StencilState,
    pipelines: Pipelines,
    slot: usize,
}

impl StencilJob {
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run(&self) {
        self.pipelines[self.slot].get_or_init(|| build_slot(&self.shader, self.sides, &self.state, self.slot));
    }
}

/// Pipeline `slot` of `set` for a frame, built now if it isn't yet.
fn drawn(set: &StencilSet, slot: usize) -> Option<&wgpu::RenderPipeline> {
    let pipeline = &set.pipelines[slot];
    if pipeline.get().is_none() {
        set.shader.counters.missed();
    }
    pipeline
        .get_or_init(|| build_slot(&set.shader, set.sides, &set.state, slot))
        .as_ref()
}

/// Where the slots for `variant`'s facing start.
fn facing(variant: ShaderVariant) -> usize {
    if variant.mirrored { FACING_SLOTS } else { 0 }
}

/// Stencil pipeline `slot` of a material drawing with `shader`, `sides` and
/// `state` (see [`SLOTS`]), counted as a build.
fn build_slot(
    shader: &ShaderPipelines,
    sides: Sides,
    state: &wgpu::StencilState,
    slot: usize,
) -> Option<wgpu::RenderPipeline> {
    let start = crate::perf::Instant::now();
    let (mirrored, slot) = (slot >= FACING_SLOTS, slot % FACING_SLOTS);
    let built = crate::render::shader_code::apart(|| {
        if slot < ROLE_SLOTS {
            let instancing = INSTANCING[slot / (ROLES.len() * 2)];
            let role = ROLES[(slot / 2) % ROLES.len()];
            let mut state = state.clone();
            if slot % 2 == 1 {
                state.write_mask = 0;
            }
            shader
                .builder
                .build_stencil(ShaderVariant::new(sides, instancing).facing(mirrored), role, state)
        } else {
            let instancing = INSTANCING[slot - ROLE_SLOTS];
            Some(
                shader
                    .builder
                    .build_view_model_cutout(ShaderVariant::new(sides, instancing).facing(mirrored), state.clone()),
            )
        }
    });
    shader.counters.built(start.elapsed());
    built
}

impl StencilPipelines {
    /// Where material `id` draws among the solid ones: 0 without a stencil
    /// (first), otherwise after them by its [`Stencil::order`].
    #[doc(hidden)]
    pub fn rank(&self, id: u32) -> u64 {
        match self.by_material.get(id as usize) {
            Some(Some(set)) => 1 + (i64::from(set.order) - i64::from(i32::MIN)) as u64,
            _ => 0,
        }
    }
}

/// The stencil state of `stencil`.
#[doc(hidden)]
pub fn state(stencil: &Stencil) -> wgpu::StencilState {
    wgpu::StencilState {
        front: face(&stencil.front),
        back: face(&stencil.back),
        read_mask: u32::from(stencil.read_mask),
        write_mask: u32::from(stencil.write_mask),
    }
}

fn face(face: &StencilFace) -> wgpu::StencilFaceState {
    wgpu::StencilFaceState {
        compare: compare(face.compare),
        fail_op: op(face.fail),
        depth_fail_op: op(face.depth_fail),
        pass_op: op(face.pass),
    }
}

fn compare(c: StencilCompare) -> wgpu::CompareFunction {
    use wgpu::CompareFunction as C;
    match c {
        StencilCompare::Never => C::Never,
        StencilCompare::Less => C::Less,
        StencilCompare::Equal => C::Equal,
        StencilCompare::LessEqual => C::LessEqual,
        StencilCompare::Greater => C::Greater,
        StencilCompare::NotEqual => C::NotEqual,
        StencilCompare::GreaterEqual => C::GreaterEqual,
        StencilCompare::Always => C::Always,
    }
}

fn op(o: StencilOp) -> wgpu::StencilOperation {
    use wgpu::StencilOperation as O;
    match o {
        StencilOp::Keep => O::Keep,
        StencilOp::Zero => O::Zero,
        StencilOp::Replace => O::Replace,
        StencilOp::Invert => O::Invert,
        StencilOp::IncrementClamp => O::IncrementClamp,
        StencilOp::DecrementClamp => O::DecrementClamp,
        StencilOp::IncrementWrap => O::IncrementWrap,
        StencilOp::DecrementWrap => O::DecrementWrap,
    }
}

/// The stencil operations of a scene depth pass whose depth has
/// `depth_ops`: none without stencil bits, otherwise the same access as the
/// depth (cleared to 0 with it, read-only with it), so the two aspects
/// never disagree.
#[doc(hidden)]
pub fn ops(stencil: bool, depth_ops: Option<wgpu::Operations<f32>>) -> Option<wgpu::Operations<u32>> {
    let depth = depth_ops.filter(|_| stencil)?;
    Some(wgpu::Operations {
        load: match depth.load {
            wgpu::LoadOp::Clear(_) => wgpu::LoadOp::Clear(0),
            _ => wgpu::LoadOp::Load,
        },
        store: wgpu::StoreOp::Store,
    })
}
