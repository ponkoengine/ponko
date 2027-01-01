//! Local, axis-aligned reflection volumes. Captures are explicit
//! (`Graphics::bake_reflection_probe`) or follow a probe's
//! [`ReflectionRefresh3D`]: then the engine captures it again by itself, a
//! step per frame, and blends the new capture in over the old one.

use crate::texture::Texture;
use glam::Vec3;
use ponko_ecs::{Component, Entity};

/// A local environment at an entity's `Transform3D::position`.
///
/// Rotation and scale are ignored. Four environments can be there at a time,
/// and a probe that goes gives its one back; one without shows the sky.
/// Capture excludes transparent objects.
/// ```
/// use ponko::prelude::*;
/// let probe = ponko::d3::ReflectionProbe { size: vec3(12.0, 4.0, 8.0), ..Default::default() };
/// assert_eq!(probe.intensity, 1.0);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct ReflectionProbe3D {
    /// Full axis-aligned box size in world units. Default 10 on each axis.
    #[field(range = 0.0.., unit = "m", handle = "box")]
    pub size: Vec3,
    /// Fade width inside the box. Default 1; zero gives a hard boundary.
    #[field(range = 0.0..=10.0, unit = "m")]
    pub blend_distance: f32,
    /// Multiplier on captured linear radiance. Default 1.
    #[field(range = 0.0..=4.0)]
    pub intensity: f32,
    /// Opaque environment index assigned by the context; zero means unbaked.
    /// One from a saved world, or of a copied entity, is captured again.
    #[field(read_only)]
    pub content: u32,
    /// Correct reflections for the box's walls. Default true.
    pub box_projection: bool,
}
impl Default for ReflectionProbe3D {
    fn default() -> Self {
        Self {
            size: Vec3::splat(10.0),
            blend_distance: 1.0,
            intensity: 1.0,
            content: 0,
            box_projection: true,
        }
    }
}
impl ReflectionProbe3D {
    /// Influence at `point`, fading to zero at the boundary.
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::d3::ReflectionProbe::default().weight(Vec3::ZERO, Vec3::ZERO), 1.0);
    /// ```
    pub fn weight(&self, center: Vec3, point: Vec3) -> f32 {
        if !self.size.is_finite()
            || self.size.min_element() <= 0.0
            || !self.blend_distance.is_finite()
            || !self.intensity.is_finite()
            || self.intensity <= 0.0
            || !center.is_finite()
            || !point.is_finite()
        {
            return 0.0;
        }
        let edge = (self.size * 0.5 - (point - center).abs()).min_element();
        if edge <= 0.0 {
            0.0
        } else if self.blend_distance <= 0.0 {
            1.0
        } else {
            (edge / self.blend_distance).min(1.0)
        }
    }
    /// Direction from the capture center to the ray's exit from this box.
    /// Returns the input direction outside the box or when correction is off.
    /// ```
    /// use ponko::prelude::*;
    /// let p = ponko::d3::ReflectionProbe::default();
    /// assert_eq!(p.project(Vec3::ZERO, Vec3::ZERO, Vec3::Z), Vec3::Z * 5.0);
    /// ```
    pub fn project(&self, center: Vec3, point: Vec3, direction: Vec3) -> Vec3 {
        if !self.box_projection || self.weight(center, point) == 0.0 || !direction.is_finite() {
            return direction;
        }
        let local = point - center;
        let mut distance = f32::INFINITY;
        for axis in 0..3 {
            let d = direction[axis];
            if d.abs() > 1e-7 {
                distance = distance.min((self.size[axis] * 0.5 * d.signum() - local[axis]) / d);
            }
        }
        if distance.is_finite() {
            local + direction * distance
        } else {
            direction
        }
    }
}

/// When the engine captures a [`ReflectionProbe3D`] again by itself.
///
/// ```
/// use ponko::d3::ProbeRefresh;
/// let every = ProbeRefresh::Every(2.0); // seconds
/// assert_ne!(every, ProbeRefresh::default());
/// ```
#[derive(ponko_macros::Describe, Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum ProbeRefresh {
    /// Never: the probe holds what the game baked or loaded.
    #[default]
    Never,
    /// Once when the probe has no content yet, then on each
    /// `Graphics::refresh_reflection_probe`.
    OnDemand,
    /// Again every this many seconds of frame time, counted from the start
    /// of the previous capture.
    Every(f32),
    /// Again when the sun or the sky's light has changed by more than this
    /// share since the previous capture (0.02 is about one degree of sun or
    /// two percent of a light's color).
    ///
    /// A sky shader counts as the sky's light: switching
    /// [`Sky::shader`](crate::render::Sky::shader), or a change of its
    /// [`shader_params`](crate::render::Sky::shader_params), refreshes the
    /// probe too.
    LightingChanged(f32),
}

/// Keeps the [`ReflectionProbe3D`] on the same entity up to date by itself.
///
/// A refresh is spread over frames: each frame does at most one step for
/// every probe together (renders one of the six 128² faces, filters one
/// face of the new environment, or makes its diffuse light in two steps:
/// [`REFRESH_STEPS`](Self::REFRESH_STEPS) in all), into a copy the probe
/// doesn't show yet. Then the probe blends from its old capture to the new
/// one over [`blend_seconds`](Self::blend_seconds), easing in and out, so a
/// changing sky never pops. A probe with no content gets a slot on the next
/// frame drawn and starts from the sky's environment. With more such probes
/// than the four slots, the nearest to the camera have them: as it moves on, a
/// probe far behind fades out and a near one in. Each refreshing probe keeps a
/// 2.5 MiB copy of its maps on the GPU.
/// `Graphics::bake_reflection_probe` and
/// `load_reflection_probe` still replace
/// the content at once, cancelling a refresh in progress.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::{ProbeRefresh, ReflectionProbe, ReflectionRefresh, Transform};
/// Game::new("probe", 1, 1).run_headless_with(0, |ctx| {
///     ctx.world.spawn((
///         Transform::default(),
///         ReflectionProbe::default(),
///         ReflectionRefresh { when: ProbeRefresh::LightingChanged(0.02), ..Default::default() },
///     ));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Component)]
#[serde(default)]
pub struct ReflectionRefresh3D {
    /// When to capture again. Default [`ProbeRefresh::OnDemand`].
    pub when: ProbeRefresh,
    /// Seconds the probe takes to blend from its old capture to a new one.
    /// Default 1; zero switches at once.
    #[field(range = 0.0..=5.0, unit = "s")]
    pub blend_seconds: f32,
}

impl Default for ReflectionRefresh3D {
    fn default() -> Self {
        Self {
            when: ProbeRefresh::OnDemand,
            blend_seconds: 1.0,
        }
    }
}

impl ReflectionRefresh3D {
    /// Frames one refresh's capture takes before it starts blending in:
    /// six faces rendered, six filtered, one for the spherical harmonics and
    /// one for the diffuse light from them.
    /// Every frame does at most one such step for all probes together.
    pub const REFRESH_STEPS: u32 = 14;
}

/// Frames of a refresh that render a face, then those that filter one.
const CAPTURE_STEPS: u8 = 6;

/// The sun and sky values a [`ProbeRefresh::LightingChanged`] probe watches.
/// The sun, the sky's light and colors, then a sky shader (its id plus one,
/// 0 for none), its authored-ambient flag and its sixteen parameters, then
/// how much color the sky's light keeps, and the land below the horizon.
#[doc(hidden)]
pub type LightingKey = [f32; 43];

/// What a probe's capture depends on in `lighting` and `sky`.
#[doc(hidden)]
pub fn lighting_key(lighting: &super::Lighting, sky: &super::Sky) -> LightingKey {
    let rgb = |c| {
        let [r, g, b, _] = super::linear(c);
        [r, g, b]
    };
    let d = lighting.sun_direction.normalize_or_zero();
    let sun = rgb(lighting.sun_color).map(|c| c * lighting.sun_intensity);
    let [sr, sg, sb] = rgb(sky.sky_color);
    let [gr, gg, gb] = rgb(sky.ground_color);
    let [er, eg, eb] = sky.equator_color.map_or([0.0; 3], rgb);
    let [nr, ng, nb] = rgb(sky.night_light);
    let mut key = [0.0; 43];
    key[39] = lighting.ambient_saturation();
    key[40..].copy_from_slice(&rgb(sky.land_color));
    let lit = [
        d.x,
        d.y,
        d.z,
        sun[0],
        sun[1],
        sun[2],
        lighting.ambient_intensity,
        sr,
        sg,
        sb,
        gr,
        gg,
        gb,
        er,
        eg,
        eb,
        nr,
        ng,
        nb,
        sky.haze,
        f32::from(sky.atmosphere),
    ];
    key[..lit.len()].copy_from_slice(&lit);
    // A sky shader's sky is what a probe captures behind its scene: a new
    // shader, or new parameters, change it as the sun does.
    if let Some(shader) = sky.shader {
        key[21] = shader.id as f32 + 1.0;
        key[22] = f32::from(sky.authored_ambient);
        for (k, v) in key[23..39]
            .iter_mut()
            .zip(sky.shader_params.iter().flat_map(|p| p.to_array()))
        {
            *k = v;
        }
    }
    key
}

/// The largest change between two lighting keys, relative to the values
/// (or to 1, for values below 1). NaN counts as a full change.
pub(crate) fn lighting_change(a: &LightingKey, b: &LightingKey) -> f32 {
    a.iter().zip(b).fold(0.0, |most: f32, (a, b)| {
        let change = (a - b).abs() / a.abs().max(b.abs()).max(1.0);
        if change.is_nan() {
            f32::INFINITY
        } else {
            most.max(change)
        }
    })
}

/// One piece of an automatic refresh, for the renderer (slots count from 1).
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub enum RefreshStep {
    /// A new slot: the sky's maps become its content (no work counted).
    Seed(u32),
    /// Face `face` is rendered into render target `target` (the capture
    /// camera is a target camera of this frame).
    Capture { slot: u32, face: u32, target: u32 },
    /// Face `face` of the new maps is filtered; face 0 first lays the six
    /// captured faces (render targets `faces`) out as the probe's cube.
    Filter { slot: u32, face: u32, faces: [u32; 6] },
    /// The new capture's spherical harmonics.
    Harmonics(u32),
    /// The new maps' diffuse light, from the harmonics.
    Finish(u32),
    /// The shown maps move `weight` of the way to the new ones.
    Blend { slot: u32, weight: f32 },
}

/// A slot's automatic refresh.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc(hidden)]
pub struct Refreshing {
    /// Steps done of the refresh in progress.
    pub step: Option<u8>,
    /// Where the refresh in progress captures from.
    pub center: Vec3,
    /// Seconds of blending left; zero when not blending.
    pub blend_left: f32,
    /// Seconds the blend in progress takes in all.
    pub blend_total: f32,
    /// Seconds since the last refresh started.
    pub since: f32,
    /// The lighting the last refresh started under.
    pub lighting: Option<LightingKey>,
    /// A refresh is due.
    pub requested: bool,
    /// The slot's maps hold something (baked, loaded or seeded).
    pub filled: bool,
}

/// The scheduler's state, copied before a frame so a frame that isn't
/// drawn can be undone.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc(hidden)]
pub struct RefreshState {
    pub slots: [Refreshing; 4],
    /// The slot whose refresh is in progress.
    pub active: Option<u32>,
    /// Where the search for the next due refresh starts (round robin).
    pub next: u32,
}

/// One probe as the scheduler sees it this frame.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct ProbeSeen {
    pub slot: u32,
    pub center: Vec3,
    pub refresh: Option<ReflectionRefresh3D>,
}

impl RefreshState {
    /// One frame: decides which refreshes are due, advances the one in
    /// progress by one step, and the blends by `dt`. Appends the frame's
    /// steps to `steps`; `faces` gives a slot's six capture targets.
    pub fn frame(
        &mut self,
        dt: f32,
        lighting: &LightingKey,
        probes: &[ProbeSeen],
        faces: impl Fn(u32) -> [u32; 6],
        steps: &mut Vec<RefreshStep>,
    ) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        for probe in probes {
            let Some(state) = self.slots.get_mut(probe.slot as usize - 1) else {
                continue;
            };
            state.since += dt;
            let Some(refresh) = probe.refresh else {
                continue;
            };
            let due = match refresh.when {
                ProbeRefresh::Never => false,
                ProbeRefresh::OnDemand => !state.filled,
                ProbeRefresh::Every(seconds) => !state.filled || state.since >= seconds * 0.999,
                ProbeRefresh::LightingChanged(threshold) => {
                    !state.filled
                        || state
                            .lighting
                            .is_none_or(|before| lighting_change(&before, lighting) > threshold)
                }
            };
            state.requested |= due && state.step.is_none();
        }
        for probe in probes {
            let Some(state) = self.slots.get_mut(probe.slot as usize - 1) else {
                continue;
            };
            if !state.filled && state.requested {
                steps.push(RefreshStep::Seed(probe.slot));
                state.filled = true;
            }
        }
        if self.active.is_none() {
            let start = self.next;
            for i in 0..4 {
                let slot = (start + i) % 4 + 1;
                let Some(probe) = probes.iter().find(|p| p.slot == slot) else {
                    continue;
                };
                let state = &mut self.slots[slot as usize - 1];
                // A blend may still be running: the faces are captured
                // meanwhile, and filtering waits for it (below).
                if state.requested {
                    *state = Refreshing {
                        step: Some(0),
                        center: probe.center,
                        since: 0.0,
                        lighting: Some(*lighting),
                        requested: false,
                        filled: true,
                        ..*state
                    };
                    self.active = Some(slot);
                    self.next = slot % 4;
                    break;
                }
            }
        }
        if let Some(slot) = self.active {
            let blend = probes
                .iter()
                .find(|p| p.slot == slot)
                .map_or(1.0, |p| p.refresh.unwrap_or_default().blend_seconds);
            let state = &mut self.slots[slot as usize - 1];
            let step = state.step.unwrap_or(0);
            // Filtering writes the copy the slot's blend reads: it waits
            // for the blend to end (no work this frame).
            let stalled = step >= CAPTURE_STEPS && state.blend_left > 0.0;
            if !stalled {
                steps.push(match step {
                    s if s < CAPTURE_STEPS => RefreshStep::Capture {
                        slot,
                        face: u32::from(s),
                        target: faces(slot)[usize::from(s)],
                    },
                    s if s < 2 * CAPTURE_STEPS => RefreshStep::Filter {
                        slot,
                        face: u32::from(s - CAPTURE_STEPS),
                        faces: faces(slot),
                    },
                    s if s == 2 * CAPTURE_STEPS => RefreshStep::Harmonics(slot),
                    _ => RefreshStep::Finish(slot),
                });
                if u32::from(step) + 1 < ReflectionRefresh3D::REFRESH_STEPS {
                    state.step = Some(step + 1);
                } else {
                    state.step = None;
                    self.active = None;
                    if blend.is_finite() && blend > 0.0 {
                        state.blend_left = blend;
                        state.blend_total = blend;
                    } else {
                        steps.push(RefreshStep::Blend { slot, weight: 1.0 });
                    }
                }
            }
        }
        for (i, state) in self.slots.iter_mut().enumerate() {
            if state.blend_left > 0.0 {
                // The shown share of the new maps eases in and out over the
                // blend (a smoothstep of the time): no sudden start or stop,
                // which a linear blend has where a colour leaves or reaches
                // black. Each frame moves the rest of the way by as much as
                // the share grows. (Within a thousandth: sums of frame
                // times drift.)
                let total = state.blend_total.max(state.blend_left);
                let ease = |t: f32| {
                    let t = t.clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                let before = ease(1.0 - state.blend_left / total);
                let weight = if dt >= state.blend_left * 0.999 {
                    1.0
                } else {
                    let after = ease(1.0 - (state.blend_left - dt) / total);
                    (after - before) / (1.0 - before)
                };
                state.blend_left = if weight >= 1.0 { 0.0 } else { state.blend_left - dt };
                if weight > 0.0 {
                    steps.push(RefreshStep::Blend {
                        slot: i as u32 + 1,
                        weight,
                    });
                }
            }
        }
    }

    /// The game asked for a refresh of `slot`.
    pub fn request(&mut self, slot: u32) {
        if let Some(state) = self.slots.get_mut(slot as usize - 1) {
            state.requested = true;
        }
    }

    /// `slot` was baked or loaded at once: a refresh or blend in progress
    /// would bring back older content.
    pub fn replaced(&mut self, slot: u32) {
        if let Some(state) = self.slots.get_mut(slot as usize - 1) {
            state.step = None;
            state.blend_left = 0.0;
            state.blend_total = 0.0;
            state.filled = true;
            if self.active == Some(slot) {
                self.active = None;
            }
        }
    }
}

#[derive(Default)]
#[doc(hidden)]
pub struct ProbeAssets {
    pub captures: Vec<[Texture; 6]>,
    pub pending: Vec<(u32, Vec3)>,
    pub uploads: Vec<(u32, std::sync::Arc<Vec<u16>>)>,
    /// What the frame being drawn took from the two lists above, kept until
    /// it is known to have been drawn.
    pub in_flight: Vec<(u32, Vec3)>,
    pub in_flight_uploads: Vec<(u32, std::sync::Arc<Vec<u16>>)>,
    /// Automatic refreshes ([`ReflectionRefresh3D`]).
    pub refresh: RefreshState,
    /// `refresh` before the frame being drawn, to undo it if it isn't.
    pub refresh_before: Option<RefreshState>,
    /// Whose each of the `captures` is.
    pub slots: [ProbeSlot; 4],
    /// Which world the owners are of: its
    /// [`id`](ponko_ecs::World::id) and how often it was
    /// [emptied](ponko_ecs::World::clears).
    pub world: (u64, u64),
    /// Reused each frame: the probes the scheduler sees, the ones that want a
    /// slot and how far away they are, and the baked ones that lost theirs.
    pub seen: Vec<ProbeSeen>,
    pub wanting: Vec<(f32, Entity)>,
    pub lost: Vec<Entity>,
}

/// Who has a slot, and how it is passed on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc(hidden)]
pub struct ProbeSlot {
    pub owner: Option<Entity>,
    /// Where its owner was at the last look.
    pub at: Vec3,
    /// What it holds is from a file: nothing captures that again.
    pub loaded: bool,
    /// How far from the cameras its owner's box is, if it can do without the
    /// slot and take one again later: it captures by itself.
    pub away: Option<f32>,
    /// A nearer probe is to have it.
    pub leaves: bool,
    /// How much of it gives way to the sky, 0 to 1: it fades out for that.
    pub hidden: f32,
}

/// Seconds in which a probe fades out of a slot, and the next one in.
const PASS_ON: f32 = 0.5;

impl ProbeAssets {
    /// The slot of `e`, from 1, if it has one.
    pub fn slot_of(&self, e: Entity) -> Option<u32> {
        let at = self.slots.iter().position(|s| s.owner == Some(e))?;
        Some(at as u32 + 1)
    }

    /// Takes `slot` (from 1) from its owner; nothing of its content is shown
    /// again.
    pub fn free(&mut self, slot: u32) {
        let hidden = self.slots[slot as usize - 1].hidden;
        self.slots[slot as usize - 1] = ProbeSlot {
            hidden,
            ..Default::default()
        };
        self.refresh.slots[slot as usize - 1] = Refreshing::default();
        if self.refresh.active == Some(slot) {
            self.refresh.active = None;
        }
        self.pending.retain(|&(s, _)| s != slot);
        self.uploads.retain(|(s, _)| *s != slot);
    }

    /// Passes slots on, in a frame of `dt` seconds: with a probe waiting that
    /// is clearly nearer than the furthest one that has a slot, that one fades
    /// out, and is done when this gives its slot. `next` is how far away the
    /// nearest waiting probe is.
    pub fn pass_on(&mut self, dt: f32, next: Option<f32>) -> Option<u32> {
        let step = if dt.is_finite() { dt.max(0.0) / PASS_ON } else { 0.0 };
        let leaving = self.slots.iter().position(|s| s.leaves);
        let furthest = leaving.or_else(|| {
            let away = |i: usize| self.slots[i].away.unwrap_or(-1.0);
            (0..4)
                .filter(|&i| self.slots[i].owner.is_some() && self.slots[i].away.is_some())
                .max_by(|&a, &b| away(a).total_cmp(&away(b)))
        });
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let away = slot.away.filter(|_| furthest == Some(i));
            slot.leaves = match (away, next) {
                // Once it goes it only comes back if it is the nearer one.
                (Some(away), Some(next)) if slot.leaves => next < away,
                (Some(away), Some(next)) => next * 1.25 + 0.5 < away,
                _ => false,
            };
            slot.hidden = if slot.leaves {
                (slot.hidden + step).min(1.0)
            } else {
                (slot.hidden - step).max(0.0)
            };
        }
        let done = self.slots.iter().position(|s| s.leaves && s.hidden >= 1.0)?;
        Some(done as u32 + 1)
    }

    /// Takes this frame's requests (see `Ctx::collect_views`).
    pub fn take_requests(&mut self) {
        self.in_flight.clear();
        self.in_flight_uploads.clear();
        self.in_flight.append(&mut self.pending);
        self.in_flight_uploads.append(&mut self.uploads);
    }
    /// After a frame: if it was drawn the requests are done; if not (hidden
    /// window), ask again next frame, unless the game has asked for that
    /// environment again since.
    pub fn settle(&mut self, drawn: bool) {
        if let Some(before) = self.refresh_before.take()
            && !drawn
        {
            self.refresh = before;
        }
        if drawn {
            self.in_flight.clear();
            self.in_flight_uploads.clear();
            return;
        }
        for (slot, center) in std::mem::take(&mut self.in_flight) {
            let asked = self.pending.iter().any(|&(s, _)| s == slot) || self.uploads.iter().any(|(s, _)| *s == slot);
            if !asked {
                self.pending.push((slot, center));
            }
        }
        for (slot, data) in std::mem::take(&mut self.in_flight_uploads) {
            let asked = self.pending.iter().any(|&(s, _)| s == slot) || self.uploads.iter().any(|(s, _)| *s == slot);
            if !asked {
                self.uploads.push((slot, data));
            }
        }
    }
}

/// Packed frame metadata; also the shader uniform layout. `params`: the
/// intensity, whether it has walls, and how much of it gives way to the sky.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct ProbeUniform {
    pub center: [f32; 4],
    pub size: [f32; 4],
    pub params: [f32; 4],
}

#[doc(hidden)]
pub fn cube_direction(face: u32, u: f32, v: f32) -> Vec3 {
    let x = u * 2.0 - 1.0;
    let y = v * 2.0 - 1.0;
    match face {
        0 => Vec3::new(1.0, -y, -x),
        1 => Vec3::new(-1.0, -y, x),
        2 => Vec3::new(x, 1.0, y),
        3 => Vec3::new(x, -1.0, -y),
        4 => Vec3::new(x, -y, 1.0),
        _ => Vec3::new(-x, -y, -1.0),
    }
    .normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(slot: u32, when: ProbeRefresh, blend_seconds: f32) -> ProbeSeen {
        ProbeSeen {
            slot,
            center: Vec3::ZERO,
            refresh: Some(ReflectionRefresh3D { when, blend_seconds }),
        }
    }

    fn faces(slot: u32) -> [u32; 6] {
        std::array::from_fn(|i| slot * 10 + i as u32)
    }

    /// Steps that cost a face's work (captures, filters, the finish).
    fn work(steps: &[RefreshStep]) -> usize {
        steps
            .iter()
            .filter(|s| !matches!(s, RefreshStep::Seed(_) | RefreshStep::Blend { .. }))
            .count()
    }

    /// Runs `frames` frames; returns each frame's steps.
    fn run(
        state: &mut RefreshState,
        frames: usize,
        dt: f32,
        key: &LightingKey,
        probes: &[ProbeSeen],
    ) -> Vec<Vec<RefreshStep>> {
        (0..frames)
            .map(|_| {
                let mut steps = Vec::new();
                state.frame(dt, key, probes, faces, &mut steps);
                steps
            })
            .collect()
    }

    #[test]
    fn a_refresh_renders_and_filters_one_face_a_frame_then_eases_in() {
        let mut state = RefreshState::default();
        let probes = [seen(1, ProbeRefresh::OnDemand, 0.5)];
        let frames = run(&mut state, 20, 0.1, &[0.0; 43], &probes);
        assert_eq!(frames[0][0], RefreshStep::Seed(1), "a new probe starts from the sky");
        for (face, frame) in frames[..6].iter().enumerate() {
            assert!(frame.contains(&RefreshStep::Capture {
                slot: 1,
                face: face as u32,
                target: 10 + face as u32
            }));
        }
        for (face, frame) in frames[6..12].iter().enumerate() {
            assert!(frame.contains(&RefreshStep::Filter {
                slot: 1,
                face: face as u32,
                faces: faces(1)
            }));
        }
        assert!(frames[12].contains(&RefreshStep::Harmonics(1)));
        assert!(frames[13].contains(&RefreshStep::Finish(1)));
        assert!(frames.iter().all(|f| work(f) <= 1), "at most one face's work a frame");
        // From the finish on, the shown share of the new capture follows a
        // smoothstep of the time over the 0.5 s blend (0.1 s frames):
        // slow at both ends, never a jump.
        let mut shown = 0.0;
        for (i, frame) in frames[13..18].iter().enumerate() {
            let RefreshStep::Blend { weight, .. } = *frame.last().unwrap() else {
                panic!("frame {i} blends: {frame:?}");
            };
            shown += (1.0 - shown) * weight;
            let t = 0.2 * (i + 1) as f32;
            let expected = t * t * (3.0 - 2.0 * t);
            assert!((shown - expected).abs() < 1e-4, "frame {i}: {shown} vs {expected}");
        }
        assert_eq!(shown, 1.0);
        assert!(
            frames[18..].iter().all(Vec::is_empty),
            "on demand: nothing more until asked"
        );
        state.request(1);
        let again = run(&mut state, 1, 0.1, &[0.0; 43], &probes);
        assert!(again[0].contains(&RefreshStep::Capture {
            slot: 1,
            face: 0,
            target: 10
        }));
    }

    #[test]
    fn never_captures_nothing_by_itself_but_a_request_still_refreshes() {
        let mut state = RefreshState::default();
        state.slots[0].filled = true;
        let probes = [seen(1, ProbeRefresh::Never, 1.0)];
        assert!(run(&mut state, 30, 0.1, &[0.0; 43], &probes).iter().all(Vec::is_empty));
        state.request(1);
        assert_eq!(work(&run(&mut state, 1, 0.1, &[0.0; 43], &probes)[0]), 1);
    }

    #[test]
    fn every_n_seconds_counts_from_the_start_of_the_last_capture() {
        let mut state = RefreshState::default();
        state.slots[0].filled = true;
        let probes = [seen(1, ProbeRefresh::Every(3.0), 0.0)];
        let frames = run(&mut state, 100, 0.1, &[0.0; 43], &probes);
        let starts: Vec<_> = frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.iter().any(|s| matches!(s, RefreshStep::Capture { face: 0, .. })))
            .map(|(i, _)| i)
            .collect();
        // Due once 3 s have passed: the 30th frame after the last start.
        assert_eq!(starts, [29, 59, 89]);
    }

    #[test]
    fn lighting_changed_refreshes_only_past_the_threshold() {
        let mut state = RefreshState::default();
        let probes = [seen(1, ProbeRefresh::LightingChanged(0.05), 0.0)];
        let mut key = [0.5; 43];
        let first = run(&mut state, 15, 0.1, &key, &probes);
        assert_eq!(
            first.iter().map(|f| work(f)).sum::<usize>(),
            14,
            "one capture to start with"
        );
        key[0] = 0.54; // the sun moved a little
        assert!(run(&mut state, 20, 0.1, &key, &probes).iter().all(Vec::is_empty));
        key[0] = 0.56;
        assert_eq!(work(&run(&mut state, 1, 0.1, &key, &probes)[0]), 1);
        assert!(lighting_change(&[0.0; 43], &[f32::NAN; 43]).is_infinite());
    }

    #[test]
    fn a_sky_shader_and_its_parameters_count_as_a_lighting_change() {
        let lighting = super::super::Lighting::default();
        let built_in = super::super::Sky::default();
        let shader = super::super::Sky {
            shader: Some(super::super::SkyShader { id: 0 }),
            ..built_in
        };
        let base = lighting_key(&lighting, &built_in);
        assert!(
            lighting_change(&base, &lighting_key(&lighting, &shader)) > 0.5,
            "a new sky"
        );
        let mut dimmer = shader;
        dimmer.shader_params[1].y = 0.5;
        assert!(
            lighting_change(&lighting_key(&lighting, &shader), &lighting_key(&lighting, &dimmer)) >= 0.5,
            "a parameter changed"
        );
        let other = super::super::Sky {
            shader: Some(super::super::SkyShader { id: 1 }),
            ..shader
        };
        assert!(lighting_change(&lighting_key(&lighting, &shader), &lighting_key(&lighting, &other)) > 0.3);
        // Negative control: the same sky is no change.
        assert_eq!(
            lighting_change(&lighting_key(&lighting, &dimmer), &lighting_key(&lighting, &dimmer)),
            0.0
        );
    }

    #[test]
    fn two_probes_share_the_one_step_a_frame_and_both_finish() {
        let mut state = RefreshState::default();
        let probes = [
            seen(1, ProbeRefresh::OnDemand, 0.0),
            seen(2, ProbeRefresh::OnDemand, 0.0),
        ];
        let frames = run(&mut state, 30, 0.1, &[0.0; 43], &probes);
        assert!(frames.iter().all(|f| work(f) <= 1));
        for slot in [1, 2] {
            assert!(frames.iter().flatten().any(|s| *s == RefreshStep::Finish(slot)));
            assert!(
                frames
                    .iter()
                    .flatten()
                    .any(|s| *s == RefreshStep::Blend { slot, weight: 1.0 })
            );
        }
    }

    #[test]
    fn a_new_capture_filters_only_after_the_blend_it_would_overwrite() {
        let mut state = RefreshState::default();
        let probes = [seen(1, ProbeRefresh::OnDemand, 1.0)];
        run(&mut state, 14, 0.1, &[0.0; 43], &probes);
        state.request(1);
        let frames = run(&mut state, 30, 0.1, &[0.0; 43], &probes);
        let capture = frames
            .iter()
            .position(|f| f.iter().any(|s| matches!(s, RefreshStep::Capture { .. })))
            .unwrap();
        let filter = frames
            .iter()
            .position(|f| f.iter().any(|s| matches!(s, RefreshStep::Filter { .. })))
            .unwrap();
        let last_blend = frames
            .iter()
            .position(|f| f.contains(&RefreshStep::Blend { slot: 1, weight: 1.0 }))
            .unwrap();
        assert_eq!(capture, 0, "the faces are captured while the blend runs");
        assert!(filter > last_blend, "filter at {filter}, blend until {last_blend}");
        assert!(frames.iter().all(|f| work(f) <= 1));
    }

    #[test]
    fn a_bake_cancels_the_refresh_in_progress() {
        let mut state = RefreshState::default();
        let probes = [seen(1, ProbeRefresh::OnDemand, 1.0)];
        run(&mut state, 3, 0.1, &[0.0; 43], &probes);
        state.replaced(1);
        assert_eq!(state.active, None);
        assert!(run(&mut state, 20, 0.1, &[0.0; 43], &probes).iter().all(Vec::is_empty));
    }

    #[test]
    fn a_frame_that_was_not_drawn_undoes_its_refresh_steps() {
        let mut probes = ProbeAssets::default();
        probes.refresh.request(1);
        probes.refresh_before = Some(probes.refresh);
        let mut steps = Vec::new();
        probes.refresh.frame(
            0.1,
            &[0.0; 43],
            &[seen(1, ProbeRefresh::OnDemand, 1.0)],
            faces,
            &mut steps,
        );
        assert_eq!(probes.refresh.active, Some(1));
        probes.settle(false);
        assert_eq!(probes.refresh.active, None);
        assert!(probes.refresh.slots[0].requested);
    }

    #[test]
    fn a_frame_that_was_not_drawn_hands_its_requests_to_the_next() {
        let mut probes = ProbeAssets::default();
        probes.pending.push((1, Vec3::X));
        probes.uploads.push((2, std::sync::Arc::new(vec![0])));
        probes.take_requests();
        assert!(probes.pending.is_empty() && probes.uploads.is_empty());
        probes.pending.push((1, Vec3::Y)); // asked again meanwhile
        probes.settle(false);
        assert_eq!(probes.pending, vec![(1, Vec3::Y)]);
        assert_eq!(probes.uploads.len(), 1);
        probes.take_requests();
        probes.settle(true);
        assert!(probes.in_flight.is_empty() && probes.in_flight_uploads.is_empty());
        probes.settle(false);
        assert!(probes.pending.is_empty());
    }
}
