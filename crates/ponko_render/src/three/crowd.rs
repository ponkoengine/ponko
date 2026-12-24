//! Crowds: thousands of skinned characters drawn as one batch.
//!
//! A [`Crowd`] is the skinned sibling of an
//! [`InstanceBatch`](crate::render::InstanceBatch): one record per
//! character (where it stands, its tint, which clip it plays and how far
//! in, and a second clip it blends to), culled per view on the GPU and
//! drawn with one indirect draw per level of detail and mesh part. Nothing
//! is posed on the CPU each frame: the clips are baked once into a
//! [`CrowdAnimation`] (each joint's matrix at a fixed rate), kept in a
//! storage buffer, and every vertex is skinned in the vertex shader from
//! it, between the two nearest baked frames. Devices without compute
//! culling (WebGL2) take a CPU path instead: the baked frames are posed
//! once when the crowd is made, and each frame the characters are culled
//! on the CPU and drawn in groups that show the same frame (see the
//! guide's "Crowds").

use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};

use super::collect::Instance3D;
use super::skin::{Skeleton, SkeletonJoint};
use super::{AnimationClip, Mesh};
use crate::color::Color;

/// The most vec4s a crowd's baked animation takes on the GPU (32 MiB):
/// three per mesh joint and frame, per level, after the clip table.
#[doc(hidden)]
pub const MAX_ANIMATION_ROWS: usize = 1 << 21;
/// The most levels of detail a crowd has.
pub const MAX_CROWD_LEVELS: usize = 8;
/// The most characters in one crowd.
pub const MAX_CROWD_INSTANCES: usize = 1 << 22;

/// A clip to bake into a [`CrowdAnimation`], and whether it loops.
///
/// ```
/// use ponko::anim::{AnimationClip, Skeleton};
/// use ponko::render::CrowdClip;
/// let s = Skeleton::new(vec![]);
/// let walk = CrowdClip::looping(AnimationClip::new("walk", &s, vec![]));
/// let fall = CrowdClip::once(AnimationClip::new("fall", &s, vec![]));
/// assert!(walk.looping && !fall.looping);
/// ```
///
/// New fields may be added in any release: build one with
/// [`looping`](Self::looping) or [`once`](Self::once).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct CrowdClip {
    /// The clip.
    pub clip: AnimationClip,
    /// Past its end it starts again (`true`), or holds its last pose.
    pub looping: bool,
}

impl CrowdClip {
    /// `clip`, starting again past its end.
    #[must_use]
    pub fn looping(clip: AnimationClip) -> Self {
        Self { clip, looping: true }
    }

    /// `clip`, holding its last pose past its end.
    #[must_use]
    pub fn once(clip: AnimationClip) -> Self {
        Self { clip, looping: false }
    }
}

impl From<AnimationClip> for CrowdClip {
    fn from(clip: AnimationClip) -> Self {
        Self::looping(clip)
    }
}

/// One baked clip: its name, its first frame in the bake, how many frames
/// (the last at its end), its length and whether it loops.
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct BakedClip {
    pub name: String,
    pub first: u32,
    pub frames: u32,
    pub duration: f32,
    pub looping: bool,
}

#[derive(Debug)]
#[doc(hidden)]
pub struct Baked {
    /// The skeleton's joints (meshes made for another skeleton are matched by name).
    pub joints: Arc<[SkeletonJoint]>,
    pub fps: f32,
    pub clips: Vec<BakedClip>,
    /// Frame after frame, every joint's matrix in the model's space.
    pub matrices: Vec<Mat4>,
    /// The clips it was baked from, to bake them again when their file
    /// changes while the game runs.
    pub source: Vec<CrowdClip>,
}

/// Animation clips baked for crowds: every joint's matrix at a fixed rate,
/// clip after clip. Baked once on the CPU, shared by every crowd made from
/// it (cloning is cheap). Characters play its clips by index (see
/// [`clip`](Self::clip)); between two baked frames the pose is blended, so
/// 30 frames a second is plenty for walking people.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::anim::{AnimationClip, AnimationTrack, Interpolation, SkeletonJoint, JointAnimation, Skeleton};
/// use ponko::render::CrowdAnimation;
/// let skeleton = Skeleton::new(vec![SkeletonJoint::new("hips", None)]);
/// let mut bob = JointAnimation::new(0, "hips");
/// bob.translation = Some(AnimationTrack::new(
///     vec![0.0, 0.5, 1.0],
///     vec![Vec4::ZERO, Vec4::new(0.0, 0.1, 0.0, 0.0), Vec4::ZERO],
///     Interpolation::Linear,
/// ));
/// let walk = AnimationClip::new("walk", &skeleton, vec![bob]);
/// let animation = CrowdAnimation::bake(&skeleton, &[walk.into()], 30.0);
/// assert_eq!(animation.clip("walk"), Some(0));
/// assert_eq!(animation.frames(), 31); // one second at 30 frames, both ends
/// ```
#[derive(Clone, Debug)]
pub struct CrowdAnimation(#[doc(hidden)] pub Arc<Baked>);

impl CrowdAnimation {
    /// Samples every clip of `clips` on `skeleton` at `fps` frames a second,
    /// from 0 to its duration (both ends: a one-second clip at 30 fps is 31
    /// frames). Joints a clip doesn't move stay at rest.
    ///
    /// # Panics
    ///
    /// If `fps` is not finite and positive. A crowd holds at most 2,097,152
    /// rows of the bake (three per mesh joint and frame, per level of
    /// detail); `Graphics::create_crowd` says so if one needs more.
    #[must_use]
    pub fn bake(skeleton: &Skeleton, clips: &[CrowdClip], fps: f32) -> Self {
        assert!(
            fps.is_finite() && fps > 0.0,
            "CrowdAnimation::bake: fps must be finite and > 0; 30 suits most clips"
        );
        let joints = skeleton.shared_joints().clone();
        let mut pose = Skeleton::from_shared(joints.clone());
        let mut baked = Vec::new();
        let mut matrices = Vec::new();
        let mut first = 0u32;
        for c in clips {
            // Finite and nonnegative: the last key time of tracks that
            // `AnimationTrack::try_new` checked.
            let duration = c.clip.duration();
            let frames = (duration * fps).round() as u32 + 1;
            for f in 0..frames {
                let t = (f as f32 / fps).min(duration);
                pose.reset_pose();
                c.clip.sample(t, &mut pose);
                pose.update();
                matrices.extend_from_slice(pose.matrices());
            }
            baked.push(BakedClip {
                name: c.clip.name().to_owned(),
                first,
                frames,
                duration,
                looping: c.looping,
            });
            first += frames;
        }
        Self(Arc::new(Baked {
            joints,
            fps,
            clips: baked,
            matrices,
            source: clips.to_vec(),
        }))
    }

    /// The index of the first clip called `name`: what
    /// [`CrowdInstance::playing`] takes.
    #[must_use]
    pub fn clip(&self, name: &str) -> Option<u16> {
        self.0.clips.iter().position(|c| c.name == name).map(|i| i as u16)
    }

    /// [`clip`](Self::clip) for a name that must be there: resolve it once
    /// and keep the index.
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) for a name
    /// no clip has; its message lists the clips.
    /// ```
    /// # use ponko::anim::{AnimationClip, Skeleton};
    /// # use ponko::render::CrowdAnimation;
    /// let s = Skeleton::new(vec![]);
    /// let a = CrowdAnimation::bake(&s, &[AnimationClip::new("idle", &s, vec![]).into()], 30.0);
    /// assert_eq!(a.try_clip("idle").unwrap(), 0);
    /// let err = a.try_clip("walk").unwrap_err();
    /// assert_eq!(err.to_string(), r#"ponko: unknown animation clip "walk" (known: idle)"#);
    /// ```
    pub fn try_clip(&self, name: &str) -> Result<u16, crate::error::Error> {
        self.clip(name).ok_or_else(|| {
            crate::error::Error::unknown_name("animation clip", name, self.0.clips.iter().map(|c| &*c.name))
        })
    }

    /// How many clips it has.
    #[must_use]
    pub fn clip_count(&self) -> usize {
        self.0.clips.len()
    }

    /// Clip `clip`'s length in seconds, or `None` past the last clip.
    ///
    /// ```
    /// # use ponko::anim::{AnimationClip, Skeleton};
    /// # use ponko::render::CrowdAnimation;
    /// let s = Skeleton::new(vec![]);
    /// let a = CrowdAnimation::bake(&s, &[AnimationClip::new("idle", &s, vec![]).into()], 30.0);
    /// assert_eq!(a.duration(0), Some(0.0));
    /// assert_eq!(a.duration(1), None);
    /// ```
    #[must_use]
    pub fn duration(&self, clip: u16) -> Option<f32> {
        self.0.clips.get(usize::from(clip)).map(|c| c.duration)
    }

    /// Frames a second it was baked at.
    #[must_use]
    pub fn fps(&self) -> f32 {
        self.0.fps
    }

    /// Frames baked, over every clip.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.0.clips.iter().map(|c| c.frames as usize).sum()
    }
}

/// One level of detail of a [`Crowd`]: a skinned mesh drawn for characters
/// whose origin is in a half-open distance band, as an
/// [`InstanceLevel`](crate::render::InstanceLevel) does for static batches
/// (overlapping bands draw both; sun cascades measure from the main camera,
/// light shadows from the light). Far levels can be cheaper twice over:
/// a mesh with fewer triangles, made for a skeleton with fewer joints, and
/// fewer joints moving each corner ([`with_influences`](Self::with_influences)).
///
/// ```
/// # use ponko::prelude::*;
/// # use ponko::render::CrowdLevel;
/// # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
/// # let mesh = ponko::render::Mesh::NONE;
/// // Up to 30 m with every joint; beyond, one joint a corner and no shadow.
/// let near = CrowdLevel::new(mesh, 0.0, 30.0);
/// let far = CrowdLevel::new(mesh, 30.0, f32::INFINITY).with_influences(1).with_shadows(false);
/// assert_eq!((near.influences, far.influences), (4, 1));
/// # });
/// ```
///
/// New fields may be added in any release: build one with
/// [`new`](Self::new) and the `with_*` methods.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CrowdLevel {
    /// A skinned mesh (made with
    /// `create_skinned_mesh` or
    /// loaded from a skinned glTF file). Must outlive the crowd: while it is
    /// freed, the whole crowd draws nothing.
    pub mesh: Mesh,
    /// Inclusive, finite, nonnegative lower distance.
    pub min_distance: f32,
    /// Exclusive upper distance; positive infinity is allowed.
    pub max_distance: f32,
    /// Drawn in the main camera and target cameras.
    pub camera: bool,
    /// Casts sun and local-light shadows (also needs
    /// [`CrowdOptions::cast_shadows`]).
    pub shadows: bool,
    /// Joints moving each corner, 1 to 4: the strongest ones, their
    /// weights scaled back to a whole. 4 keeps the mesh as made; 1 moves
    /// each corner rigidly with its main joint, the cheapest.
    pub influences: u8,
    /// How far before [`max_distance`](Self::max_distance) this level
    /// starts to crossfade, in world units: over that stretch it dithers
    /// out while the level whose band starts at its `max_distance` dithers
    /// in (or, if none does, it fades out to nothing), so characters
    /// don't pop from one mesh to the next. 0 (the default) switches at
    /// once. Finite, at most the band's width; a level whose
    /// `max_distance` is infinite never fades.
    pub fade: f32,
}

impl CrowdLevel {
    /// `mesh` between `min_distance` and `max_distance`, in cameras and
    /// shadows, with every joint of each corner.
    #[must_use]
    pub fn new(mesh: Mesh, min_distance: f32, max_distance: f32) -> Self {
        Self {
            mesh,
            min_distance,
            max_distance,
            camera: true,
            shadows: true,
            influences: 4,
            fade: 0.0,
        }
    }

    with_fields! {
        /// Sets [`camera`](Self::camera).
        camera: bool => with_camera;
        /// Sets [`shadows`](Self::shadows).
        shadows: bool => with_shadows;
        /// Sets [`influences`](Self::influences), 1 to 4.
        influences: u8 => with_influences;
        /// Sets [`fade`](Self::fade), the crossfade into the next level.
        fade: f32 => with_fade;
    }
}

/// One character of a [`Crowd`]: where it stands, its tint, a value of
/// the game's own for the material shader, the clip it plays and how far
/// in, and a second clip it blends to (a walk turning into a run). Between
/// updates its clips play on by themselves at [`speed`](Self::speed), on
/// the GPU: a crowd standing in place costs no upload at all.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::render::CrowdInstance;
/// let walker = CrowdInstance::new(Mat4::from_translation(vec3(2.0, 0.0, 0.0)))
///     .playing(0, 0.25)
///     .blending(1, 0.1, 0.5) // half way to clip 1
///     .with_speed(1.2)
///     .with_color(Color::rgb(0.9, 0.2, 0.2))
///     .with_custom(vec4(3.0, 0.0, 0.0, 0.0)); // palette entry 3, say
/// assert_eq!((walker.clip, walker.blend_clip, walker.blend), (0, 1, 0.5));
/// ```
///
/// New fields may be added in any release: build one with
/// [`new`](Self::new) and the builder methods.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CrowdInstance {
    /// Model to world. Must be finite and affine.
    pub transform: Mat4,
    /// Tint, in sRGB like [`Model::with_color`](crate::render::Model::with_color).
    /// Change it later without an update with
    /// `Graphics::set_crowd_colors`.
    pub color: Color,
    /// A value of the game's own that the level's material shader reads
    /// with `ponko_instance_custom()` (a `vec4<f32>`, in `vertex` and in
    /// `surface`): a palette index, how worn or wet it is, a phase. Zero
    /// unless set; must be finite. Change it later without an update with
    /// `Graphics::set_crowd_custom`. Devices that draw crowds on the CPU
    /// (WebGL2) read zero.
    pub custom: Vec4,
    /// The clip it plays, an index into its [`CrowdAnimation`].
    pub clip: u16,
    /// Seconds into [`clip`](Self::clip) at this update.
    pub time: f32,
    /// The clip it blends to.
    pub blend_clip: u16,
    /// Seconds into [`blend_clip`](Self::blend_clip) at this update.
    pub blend_time: f32,
    /// How much of [`blend_clip`](Self::blend_clip) it shows, 0 to 1
    /// (stored to 1/65535).
    pub blend: f32,
    /// How fast both clips play on until the next update, 1 for their own
    /// pace, 0 to hold (stored to 1/256, -127 to 127).
    pub speed: f32,
}

impl CrowdInstance {
    /// A white character at `transform` playing clip 0 from its start at
    /// its own pace.
    #[must_use]
    pub fn new(transform: Mat4) -> Self {
        Self {
            transform,
            color: Color::WHITE,
            custom: Vec4::ZERO,
            clip: 0,
            time: 0.0,
            blend_clip: 0,
            blend_time: 0.0,
            blend: 0.0,
            speed: 1.0,
        }
    }

    /// Plays `clip`, `time` seconds in.
    #[must_use]
    pub fn playing(mut self, clip: u16, time: f32) -> Self {
        self.clip = clip;
        self.time = time;
        self
    }

    /// Shows `weight` (0 to 1) of `clip` at `time` seconds over the clip it plays.
    #[must_use]
    pub fn blending(mut self, clip: u16, time: f32, weight: f32) -> Self {
        self.blend_clip = clip;
        self.blend_time = time;
        self.blend = weight;
        self
    }

    with_fields! {
        /// Sets [`color`](Self::color).
        color: Color => with_color;
        /// Sets [`custom`](Self::custom).
        custom: Vec4 => with_custom;
        /// Sets [`speed`](Self::speed).
        speed: f32 => with_speed;
    }
}

/// Settings for a crowd.
///
/// ```
/// let options = ponko::render::CrowdOptions::default().with_cast_shadows(false);
/// assert!(!options.cast_shadows);
/// ```
///
/// New fields may be added in any release: start from [`Default`] and use
/// the `with_*` methods.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CrowdOptions {
    /// Whether its levels with [`CrowdLevel::shadows`] cast sun and light
    /// shadows. A crowd that casts redraws the shadow views it reaches every
    /// frame (it moves). Default true.
    pub cast_shadows: bool,
}

impl Default for CrowdOptions {
    fn default() -> Self {
        Self { cast_shadows: true }
    }
}

impl CrowdOptions {
    with_fields! {
        /// Sets [`cast_shadows`](Self::cast_shadows).
        cast_shadows: bool => with_cast_shadows;
    }
}

/// A crowd of skinned characters: see `Graphics::create_crowd`. Free it
/// with `Ctx::free` before the meshes it draws.
/// Handles are never recycled; freeing twice is harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(C)]
pub struct Crowd {
    #[doc(hidden)]
    pub id: u32,
}

/// One character as the GPU reads it: its instance record (model matrix,
/// decal layers, tint) and its animation (clips, times, blend and speed).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct CrowdRecord {
    pub instance: Instance3D,
    /// Clip | blend clip << 16, the two times' bits, then the blend in
    /// unorm16 | the speed in signed 8.8 fixed point << 16.
    pub anim: [u32; 4],
}

/// One character's look as the GPU path's vertex shader reads it: its tint
/// (linear) and its custom value, side by side after the bake (see
/// `crowd_vertex.wgsl`), so a run of characters' looks is one write.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[doc(hidden)]
pub struct CrowdLook {
    pub color: [f32; 4],
    pub custom: [f32; 4],
}

/// sRGB to linear tints, remembering the last one: members of a crowd
/// mostly share a few tints, and the conversion (three `powf`) is most of
/// what making a record costs.
#[derive(Default)]
#[doc(hidden)]
pub struct Tints(Option<(Color, [f32; 4])>);

impl Tints {
    #[doc(hidden)]
    pub fn linear(&mut self, color: Color) -> [f32; 4] {
        match self.0 {
            Some((last, linear)) if last == color => linear,
            _ => {
                let linear = super::linear(color);
                self.0 = Some((color, linear));
                linear
            }
        }
    }
}

impl CrowdRecord {
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn new(i: &CrowdInstance) -> Self {
        Self::with_tint(i, super::linear(i.color))
    }

    /// The record of `i`, its tint already linear.
    fn with_tint(i: &CrowdInstance, color: [f32; 4]) -> Self {
        let mut model = i.transform.to_cols_array_2d();
        model[0][3] = super::projected::receiver_mask(None);
        model[1][3] = 0.0;
        // Its emissive strength: the material's, whatever the transform.
        model[3][3] = 1.0;
        let blend = (i.blend.clamp(0.0, 1.0) * 65535.0).round() as u32;
        let speed = (i.speed.clamp(-127.0, 127.0) * 256.0).round() as i32 as i16 as u16;
        Self {
            instance: Instance3D { model, color },
            anim: [
                u32::from(i.clip) | u32::from(i.blend_clip) << 16,
                i.time.to_bits(),
                i.blend_time.to_bits(),
                blend | u32::from(speed) << 16,
            ],
        }
    }
}

/// A character's culling box in the world: a model-space box (the frame
/// range's it shows, see [`CrowdData::range_bounds`], or its whole clips'
/// for the crowd's own bounds) under its transform, a center and three
/// half axes (orthogonal unless the transform shears). The GPU path's cull
/// pass works out the same box (`crowd_cull.wgsl`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[doc(hidden)]
pub struct CullBox {
    pub center: Vec3,
    pub axes: [Vec3; 3],
}

impl CullBox {
    /// The model-space box `(lo, hi)` under `transform`.
    pub fn new(transform: &Mat4, (lo, hi): (Vec3, Vec3)) -> Self {
        let half = (hi - lo) * 0.5;
        Self {
            center: transform.transform_point3((lo + hi) * 0.5),
            axes: [
                transform.x_axis.truncate() * half.x,
                transform.y_axis.truncate() * half.y,
                transform.z_axis.truncate() * half.z,
            ],
        }
    }

    /// Half the size of the world-axis box around it.
    pub fn extent(&self) -> Vec3 {
        self.axes[0].abs() + self.axes[1].abs() + self.axes[2].abs()
    }

    /// Half its diagonal (its size, for global illumination's probe cut).
    pub fn radius(&self) -> f32 {
        self.axes.iter().map(|a| a.length_squared()).sum::<f32>().sqrt()
    }

    /// Whether it lies wholly behind `plane` (normal xyz, offset w).
    pub fn behind(&self, plane: glam::Vec4) -> bool {
        let n = plane.truncate();
        let reach: f32 = self.axes.iter().map(|a| n.dot(*a).abs()).sum();
        n.dot(self.center) + plane.w < -reach
    }
}

/// The model-space box of a character playing the clips of `anim` (its
/// record's animation words): its clip's, its blend clip's, or both
/// joined while it blends between them. `clip_bounds` has at least one clip.
pub(crate) fn character_bounds(clip_bounds: &[(Vec3, Vec3)], anim: [u32; 4]) -> (Vec3, Vec3) {
    let last = clip_bounds.len().saturating_sub(1);
    let of = |clip: u32| clip_bounds[(clip as usize).min(last)];
    let blend = anim[3] & 0xffff;
    match blend {
        0 => of(anim[0] & 0xffff),
        0xffff => of(anim[0] >> 16),
        _ => {
            let (a, b) = (of(anim[0] & 0xffff), of(anim[0] >> 16));
            (a.0.min(b.0), a.1.max(b.1))
        }
    }
}

/// Frames of a clip that share a culling box: a character is culled by the
/// box of the range its frame is in (see [`range_frames`]), not by one
/// around its whole clip. The cull shader has the same number
/// (`crowd_cull.wgsl`). At 30 frames a second a range is 0.13 s of the
/// clip; its box costs 32 bytes.
pub(crate) const RANGE_FRAMES: u32 = 4;

/// The frame ranges of a clip of `frames` frames.
#[doc(hidden)]
pub fn ranges_of(frames: u32) -> u32 {
    frames.saturating_sub(1) / RANGE_FRAMES + 1
}

/// The frames of a clip of `frames` frames that range `range`'s box holds:
/// those a character whose first frame (of the two the vertex shader
/// blends) is in the range can show: from `range * RANGE_FRAMES` to the
/// next range's first frame, which skinning blends with the range's last.
/// A time the cull pass rounds a hair differently from the vertex shader
/// moves the pose by that hair's share of a frame's movement, far below a
/// pixel (the slots' spheres around the corners give more room than that).
#[doc(hidden)]
pub fn range_frames(range: u32, frames: u32) -> std::ops::RangeInclusive<u32> {
    let last = frames.saturating_sub(1);
    let first = (range * RANGE_FRAMES).min(last);
    first..=((range + 1) * RANGE_FRAMES).min(last)
}

/// The frame range of a character `t` seconds into a clip (its row of the
/// clip table: first frame, frames, fps, looping): the range of the first
/// of the two frames the vertex shader blends (`crowd_frames` in
/// `crowd_vertex.wgsl`). The cull pass does the same (`crowd_cull.wgsl`);
/// this mirror of it is for the tests.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn range_at(clip: [f32; 4], t: f32) -> u32 {
    let last = (clip[1] - 1.0).max(0.0);
    let mut p = t * clip[2];
    if clip[3] > 0.5 && last > 0.0 {
        p -= (p / last).floor() * last;
    } else {
        p = p.clamp(0.0, last);
    }
    let first = p.floor().min(last).max(0.0) as u32;
    (first / RANGE_FRAMES).min(last as u32 / RANGE_FRAMES)
}

/// Where one level's skin matrices start in the bake, and
/// how many the mesh has a frame (one per joint it binds).
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub struct Section {
    pub start: u32,
    pub slots: u32,
}

/// A crowd as the engine keeps it, and hands the renderer.
#[doc(hidden)]
pub struct CrowdData {
    pub levels: Vec<CrowdLevel>,
    pub animation: CrowdAnimation,
    pub options: CrowdOptions,
    /// The bake as the GPU reads it, a vec4 each: the clip table (first frame, frames, fps,
    /// looping per clip), then each level's skin matrices (three rows a
    /// joint, joints of a frame together, frame after frame). Made anew only
    /// when the crowd is.
    pub texels: Arc<[[f32; 4]]>,
    pub sections: Vec<Section>,
    pub clips: u32,
    /// Per clip: a box (lowest and highest corner) around every level's
    /// mesh in every frame baked of it, in model space.
    pub clip_bounds: Vec<(Vec3, Vec3)>,
    /// Per clip: where its frame ranges' boxes start in `range_bounds`.
    pub range_first: Vec<u32>,
    /// Per clip, per range of [`RANGE_FRAMES`] frames: a box around every
    /// level's mesh in the frames a character in the range can show (see
    /// [`range_frames`]). What culling tests a character with.
    pub range_bounds: Vec<(Vec3, Vec3)>,
    pub records: Vec<CrowdRecord>,
    /// Per character: its tint and custom value, as the GPU path reads them
    /// (the tint is in its record too, for the CPU path).
    pub looks: Vec<CrowdLook>,
    /// Per character: the box of its whole clips in the world (see
    /// [`CullBox`]), whatever frame it shows: what `min` and `max` hold.
    pub boxes: Vec<CullBox>,
    /// A box around every character's culling box and origin.
    pub min: Vec3,
    pub max: Vec3,
    /// Withdrawn from the renderer because a level's mesh was freed.
    pub suspended: bool,
}

impl CrowdData {
    /// Whether the baked poses of `section`'s level mirror its mesh (a
    /// mirrored armature): most of its joints' matrices in the first frame.
    #[cfg(feature = "window")]
    pub(crate) fn bake_mirrors(&self, section: &Section) -> bool {
        let rows = &self.texels[section.start as usize..][..section.slots as usize * 3];
        let sign = |[x, y, z]: &[[f32; 4]; 3]| {
            let [x, y, z] = [x, y, z].map(|r| Vec3::from_slice(r));
            match x.cross(y).dot(z) {
                d if d < 0.0 => 1,
                d if d > 0.0 => -1,
                _ => 0,
            }
        };
        rows.as_chunks::<3>().0.iter().map(sign).sum::<i32>() > 0
    }

    /// Moves every character by `-delta`, for a world origin shift (see
    /// `Graphics::shift_origin`): its record's translation and culling box,
    /// and the crowd's box. The animation words stay as they are.
    #[doc(hidden)]
    pub fn shift_origin(&mut self, delta: Vec3) {
        for r in &mut self.records {
            let t = &mut r.instance.model[3];
            t[0] -= delta.x;
            t[1] -= delta.y;
            t[2] -= delta.z;
        }
        for b in &mut self.boxes {
            b.center -= delta;
        }
        self.min -= delta;
        self.max -= delta;
    }

    /// Clip `clip`'s row of the clip table (first frame, frames, fps,
    /// looping), the last clip's past the end, as the shaders read it.
    pub(crate) fn clip_row(&self, clip: u32) -> [f32; 4] {
        self.texels[clip.min(self.clips.saturating_sub(1)) as usize]
    }

    /// The box of clip `clip`'s frame range `range` (clamped to its last).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn range_box(&self, clip: u32, range: u32) -> (Vec3, Vec3) {
        let clip = clip.min(self.clips.saturating_sub(1));
        let first = self.range_first[clip as usize];
        let next = self
            .range_first
            .get(clip as usize + 1)
            .copied()
            .unwrap_or(self.range_bounds.len() as u32);
        self.range_bounds[(first + range).min(next - 1) as usize]
    }

    /// The model-space box of a character with animation words `anim`
    /// (its record's), `elapsed` seconds after its times: the boxes of the
    /// frame ranges its clip and its blend clip show then (one alone, or
    /// both joined while it blends), as the cull pass picks them (a
    /// mirror of `crowd_cull.wgsl` for the tests).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn character_bounds_at(&self, anim: [u32; 4], elapsed: f32) -> (Vec3, Vec3) {
        let speed = f32::from((anim[3] >> 16) as u16 as i16) / 256.0;
        let of = |clip: u32, time: u32| {
            let t = f32::from_bits(time) + speed * elapsed;
            self.range_box(clip, range_at(self.clip_row(clip), t))
        };
        match anim[3] & 0xffff {
            0 => of(anim[0] & 0xffff, anim[1]),
            0xffff => of(anim[0] >> 16, anim[2]),
            _ => {
                let (a, b) = (of(anim[0] & 0xffff, anim[1]), of(anim[0] >> 16, anim[2]));
                (a.0.min(b.0), a.1.max(b.1))
            }
        }
    }

    /// What the GPU cull pass reads of the bake, a vec4 each: per clip its
    /// frames, fps, looping (1 or 0) and first range, then per frame range
    /// its box's lowest and highest corner.
    pub(crate) fn cull_table(&self) -> Vec<[f32; 4]> {
        let mut table: Vec<[f32; 4]> = (0..self.clips)
            .map(|c| {
                let row = self.clip_row(c);
                [row[1], row[2], row[3], self.range_first[c as usize] as f32]
            })
            .collect();
        for (lo, hi) in &self.range_bounds {
            table.extend([lo.extend(0.0).to_array(), hi.extend(0.0).to_array()]);
        }
        table
    }

    /// Takes over the characters of `old`, a crowd of as many clips.
    #[doc(hidden)]
    pub fn take_characters(&mut self, old: &mut CrowdData) {
        self.records = std::mem::take(&mut old.records);
        self.looks = std::mem::take(&mut old.looks);
        self.suspended = old.suspended;
        self.min = Vec3::splat(f32::INFINITY);
        self.max = Vec3::splat(f32::NEG_INFINITY);
        for record in &self.records {
            let m = Mat4::from_cols_array_2d(&record.instance.model);
            let b = CullBox::new(&m, character_bounds(&self.clip_bounds, record.anim));
            let (e, origin) = (b.extent(), m.w_axis.truncate());
            self.boxes.push(b);
            self.min = self.min.min(b.center - e).min(origin);
            self.max = self.max.max(b.center + e).max(origin);
        }
    }

    /// Makes `instances` (checked) the crowd's characters.
    #[doc(hidden)]
    pub fn set_instances(&mut self, instances: &[CrowdInstance]) {
        self.records.clear();
        self.looks.clear();
        self.boxes.clear();
        self.min = Vec3::splat(f32::INFINITY);
        self.max = Vec3::splat(f32::NEG_INFINITY);
        let mut tints = Tints::default();
        for i in instances {
            let m = i.transform;
            let color = tints.linear(i.color);
            let record = CrowdRecord::with_tint(i, color);
            let b = CullBox::new(&m, character_bounds(&self.clip_bounds, record.anim));
            self.records.push(record);
            self.looks.push(CrowdLook {
                color,
                custom: i.custom.to_array(),
            });
            self.boxes.push(b);
            let (e, origin) = (b.extent(), m.w_axis.truncate());
            self.min = self.min.min(b.center - e).min(origin);
            self.max = self.max.max(b.center + e).max(origin);
        }
    }
}

impl super::Assets3D {
    /// Checks every crowd's level meshes against the mesh table, as
    /// [`validate_instance_batches`](Self::validate_instance_batches) does
    /// for batches: a crowd with a freed one is withdrawn (`send(id,
    /// None)`), and handed back once they are all live again.
    #[doc(hidden)]
    pub fn validate_crowds(&mut self, mut send: impl FnMut(u32, Option<&CrowdData>)) {
        for id in 0..self.crowds.len() {
            let Some(crowd) = &self.crowds[id] else {
                continue;
            };
            let live = crowd.levels.iter().all(|l| self.live_bounds(l.mesh.id).is_some());
            if live != crowd.suspended {
                continue;
            }
            if let Some(crowd) = self.crowds[id].as_mut() {
                crowd.suspended = !live;
                send(id as u32, live.then_some(&*crowd));
            }
        }
    }
}

/// The `n` strongest of a corner's four influences, their weights scaled
/// back to a whole (all zero if it has none): a level's
/// [`influences`](CrowdLevel::influences). The crowd vertex shader does the
/// same (`crowd_vertex.wgsl`).
#[doc(hidden)]
pub fn top_influences(joints: [u16; 4], weights: [f32; 4], n: u8) -> ([u16; 4], [f32; 4]) {
    let mut order = [0usize, 1, 2, 3];
    // The same stable order as the shader's sorting network: ties keep their place.
    for round in 0..3 {
        for k in 0..3 - round {
            if weights[order[k + 1]] > weights[order[k]] {
                order.swap(k, k + 1);
            }
        }
    }
    let mut j = [0u16; 4];
    let mut w = [0f32; 4];
    for (k, &o) in order.iter().enumerate().take(usize::from(n.min(4))) {
        j[k] = joints[o];
        w[k] = weights[o];
    }
    let total: f32 = w.iter().sum();
    if total > 0.0 {
        w = w.map(|x| x / total);
    }
    (j, w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimationTrack, Interpolation, JointAnimation};
    use crate::d3::Transform as Transform3D;
    use glam::{Quat, Vec4, vec3};

    /// A bar on two joints, the top one turning a quarter turn about z over a second.
    #[doc(hidden)]
    pub fn bend() -> (Skeleton, AnimationClip) {
        let skeleton = Skeleton::new(vec![
            SkeletonJoint::new("base", None),
            SkeletonJoint::new("top", 0).with_rest(Transform3D::at(vec3(0.0, 1.0, 0.0))),
        ]);
        let mut turn = JointAnimation::new(1, "top");
        let q = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        turn.rotation = Some(AnimationTrack::new(
            vec![0.0, 1.0],
            vec![Vec4::new(0.0, 0.0, 0.0, 1.0), Vec4::from(q)],
            Interpolation::Linear,
        ));
        let clip = AnimationClip::new("bend", &skeleton, vec![turn]);
        (skeleton, clip)
    }

    #[test]
    fn a_character_is_culled_by_the_box_of_the_clips_it_plays() {
        let boxes = [
            (Vec3::ZERO, vec3(1.0, 2.0, 1.0)),
            (vec3(-1.0, 0.0, 0.0), vec3(1.0, 4.0, 1.0)),
        ];
        let record = |clip: u16, blend_clip: u16, blend: f32| {
            CrowdRecord::new(
                &CrowdInstance::new(Mat4::IDENTITY)
                    .playing(clip, 0.0)
                    .blending(blend_clip, 0.0, blend),
            )
            .anim
        };
        assert_eq!(character_bounds(&boxes, record(0, 1, 0.0)), boxes[0], "its clip alone");
        assert_eq!(
            character_bounds(&boxes, record(0, 1, 1.0)),
            boxes[1],
            "the blend clip alone"
        );
        assert_eq!(
            character_bounds(&boxes, record(0, 1, 0.5)),
            (vec3(-1.0, 0.0, 0.0), vec3(1.0, 4.0, 1.0)),
            "both while blending"
        );
    }

    #[test]
    fn a_cull_box_follows_the_transform() {
        // A box 2 x 4 x 2 turned a quarter turn about z, twice the size.
        let m = Mat4::from_scale_rotation_translation(
            Vec3::splat(2.0),
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            vec3(10.0, 0.0, 0.0),
        );
        let b = CullBox::new(&m, (vec3(-1.0, 0.0, -1.0), vec3(1.0, 4.0, 1.0)));
        assert!(b.center.distance(vec3(6.0, 0.0, 0.0)) < 1e-4, "{}", b.center);
        assert!(
            b.extent().distance(vec3(4.0, 2.0, 2.0)) < 1e-4,
            "lying down: {}",
            b.extent()
        );
        assert!((b.radius() - vec3(4.0, 2.0, 2.0).length()).abs() < 1e-4);
        // Planes facing +x: behind one at x 11, not at x 9.
        assert!(b.behind(Vec4::new(1.0, 0.0, 0.0, -11.0)));
        assert!(!b.behind(Vec4::new(1.0, 0.0, 0.0, -9.0)));
    }

    #[test]
    fn baking_samples_both_ends_of_every_clip() {
        let (skeleton, clip) = bend();
        let idle = AnimationClip::new("idle", &skeleton, vec![]);
        let a = CrowdAnimation::bake(&skeleton, &[clip.into(), CrowdClip::once(idle)], 10.0);
        assert_eq!(a.frames(), 11 + 1);
        assert_eq!((a.0.clips[1].first, a.0.clips[1].frames), (11, 1));
        assert!(!a.0.clips[1].looping && a.0.clips[0].looping);
        // The top joint at the end: turned a quarter, still 1 above the base.
        let end = a.0.matrices[10 * 2 + 1];
        assert!((end.transform_point3(Vec3::X) - vec3(0.0, 2.0, 0.0)).length() < 1e-4);
        assert_eq!(a.0.matrices[1], Mat4::from_translation(Vec3::Y), "starts at rest");
    }

    #[test]
    fn records_pack_clips_times_blend_and_speed() {
        let i = CrowdInstance::new(Mat4::IDENTITY)
            .playing(3, 1.5)
            .blending(2, 0.25, 0.5)
            .with_speed(-1.5);
        let r = CrowdRecord::new(&i);
        assert_eq!(r.anim[0], 3 | 2 << 16);
        assert_eq!(f32::from_bits(r.anim[1]), 1.5);
        assert_eq!(f32::from_bits(r.anim[2]), 0.25);
        assert_eq!(r.anim[3] & 0xffff, 32768);
        assert_eq!((r.anim[3] >> 16) as u16 as i16, -384);
        assert_eq!(size_of::<CrowdRecord>(), 96, "six vec4s, as the shaders read them");
        let held = CrowdRecord::new(&i.with_speed(500.0));
        assert_eq!((held.anim[3] >> 16) as u16 as i16, 127 * 256, "clamped");
    }

    #[test]
    fn both_frames_a_character_blends_are_in_the_box_of_its_frame_range() {
        for frames in [1, 2, 3, 4, 5, 8, 9, 31, 64] {
            for looping in [true, false] {
                let row = [0.0, frames as f32, 30.0, if looping { 1.0 } else { 0.0 }];
                let last = (frames - 1) as f32;
                for step in -200..400 {
                    let t = step as f32 * 0.0123;
                    // As `crowd_frames` in `crowd_vertex.wgsl`.
                    let mut p = t * 30.0;
                    if looping && last > 0.0 {
                        p -= (p / last).floor() * last;
                    } else {
                        p = p.clamp(0.0, last);
                    }
                    let f0 = p.floor().min(last) as u32;
                    let f1 = (f0 + 1).min(last as u32);
                    let range = range_at(row, t);
                    assert!(range < ranges_of(frames), "{frames} frames: range {range}");
                    let held = range_frames(range, frames);
                    assert!(
                        held.contains(&f0) && held.contains(&f1),
                        "{frames} frames, looping {looping}, {t} s: frames {f0} and {f1} outside range {range} ({held:?})"
                    );
                }
            }
        }
    }

    #[test]
    fn fewer_influences_keep_the_strongest_joints_as_a_whole() {
        let (j, w) = top_influences([4, 5, 6, 7], [0.1, 0.5, 0.15, 0.25], 2);
        assert_eq!(j[..2], [5, 7]);
        assert!((w[0] - 0.5 / 0.75).abs() < 1e-6 && (w[1] - 0.25 / 0.75).abs() < 1e-6);
        assert_eq!(w[2..], [0.0, 0.0]);
        let (j, w) = top_influences([1, 2, 3, 4], [0.5, 0.5, 0.0, 0.0], 1);
        assert_eq!((j[0], w[0]), (1, 1.0), "ties keep their order");
        assert_eq!(top_influences([0; 4], [0.0; 4], 4).1, [0.0; 4], "no weights stay none");
    }

    #[test]
    #[should_panic(expected = "fps must be finite and > 0")]
    fn baking_needs_a_positive_rate() {
        let (skeleton, clip) = bend();
        let _ = CrowdAnimation::bake(&skeleton, &[clip.into()], 0.0);
    }
}
