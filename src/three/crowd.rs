//! What `src/three/crowd.rs` in `crates/ponko_render` leaves to the engine.

use crate::error::OrPanic as _;
#[allow(unused_imports)]
pub use ponko_render::three::crowd::*;
use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};

use super::AnimationClip;
use super::skin::{MeshSkin, Skeleton, SkeletonJoint};
use crate::color::Color;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;

/// Whether `instances` can be the characters of a crowd with `clips` clips
/// (see [`Graphics::try_update_crowd`]).
fn check_instances(instances: &[CrowdInstance], clips: u32) -> Result<(), Error> {
    let invalid = |message: String| Err(Error::new(ErrorKind::Invalid, message));
    if instances.len() > MAX_CROWD_INSTANCES {
        return invalid(format!(
            "crowd: {} characters, more than {MAX_CROWD_INSTANCES}; split them into several crowds",
            instances.len()
        ));
    }
    for (n, i) in instances.iter().enumerate() {
        if !i.transform.is_finite() || i.transform.row(3) != glam::Vec4::W {
            return invalid(format!("crowd: character {n} needs a finite affine transform"));
        }
        if u32::from(i.clip) >= clips || u32::from(i.blend_clip) >= clips {
            return invalid(format!(
                "crowd: character {n} plays clip {} or {}, past the animation's {clips} clips; use CrowdAnimation::clip for an index",
                i.clip, i.blend_clip
            ));
        }
        if !(i.time.is_finite() && i.blend_time.is_finite() && i.speed.is_finite() && i.blend.is_finite()) {
            return invalid(format!("crowd: character {n}'s times, blend and speed must be finite"));
        }
        if !i.custom.is_finite() {
            return invalid(format!("crowd: character {n}'s custom value must be finite"));
        }
    }
    Ok(())
}

/// # Instances and crowds: animated crowds
impl Graphics {
    /// A crowd of skinned characters, one per instance, drawn in few draws:
    /// culled per view (on the GPU where the device can), each [`CrowdLevel`]
    /// one indirect draw per mesh part and view, every vertex skinned in
    /// the vertex shader from `animation` (a storage buffer the crowd
    /// keeps). Shadows and motion vectors (temporal antialiasing) work as
    /// for models. Devices without compute culling (WebGL2) pose the baked
    /// frames once here, on the CPU, and draw each character in the frame
    /// nearest its time, in one draw per frame shown and view; they draw no
    /// motion vectors for crowds. Update the characters with
    /// [`update_crowd`](Self::update_crowd) (a whole new list, as often as
    /// every frame).
    ///
    /// Meshes made for another skeleton follow `animation`'s joints by
    /// name; a joint it doesn't have stays at rest. Morph targets are not
    /// drawn. See the guide's "Crowds" for the costs.
    ///
    /// # Panics
    ///
    /// For no levels or more than [`MAX_CROWD_LEVELS`], a level whose mesh
    /// is freed or not skinned, a distance band that is not finite,
    /// nonnegative and ordered, influences outside 1 to 4, a bake larger
    /// than a crowd holds (2,097,152 rows: three per mesh joint and frame,
    /// per level), and for the characters
    /// [`update_crowd`](Self::update_crowd) rejects.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::{AnimationClip, SkeletonJoint, Skeleton};
    /// use ponko::render::{CrowdAnimation, CrowdInstance, CrowdLevel, CrowdOptions, MeshData};
    /// Game::new("crowd", 1, 1).run_headless_with(0, |ctx| {
    ///     let skeleton = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
    ///     let mut body = MeshData::cube(1.0);
    ///     body.joints = vec![[0; 4]; body.positions.len()];
    ///     body.weights = vec![[1.0, 0.0, 0.0, 0.0]; body.positions.len()];
    ///     let material = ctx.gfx.default_material();
    ///     let mesh = ctx.gfx.create_skinned_mesh(&body, material, &skeleton);
    ///     let idle = AnimationClip::new("idle", &skeleton, vec![]);
    ///     let animation = CrowdAnimation::bake(&skeleton, &[idle.into()], 30.0);
    ///     let people: Vec<CrowdInstance> = (0..100)
    ///         .map(|i| CrowdInstance::new(Mat4::from_translation(vec3(i as f32, 0.0, 0.0))))
    ///         .collect();
    ///     let levels = [CrowdLevel::new(mesh, 0.0, f32::INFINITY)];
    ///     let crowd = ctx.gfx.create_crowd(&animation, &levels, &people, CrowdOptions::default());
    ///     assert_eq!(ctx.gfx.crowd_len(crowd), Some(100));
    ///     ctx.free(crowd);
    /// });
    /// ```
    #[track_caller]
    pub fn create_crowd(
        &mut self,
        animation: &CrowdAnimation,
        levels: &[CrowdLevel],
        instances: &[CrowdInstance],
        options: CrowdOptions,
    ) -> Crowd {
        self.try_create_crowd(animation, levels, instances, options).or_panic()
    }

    /// [`create_crowd`](Self::create_crowd) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadHandle`] for a level whose mesh is freed or from
    /// another game; [`ErrorKind::Invalid`] for everything else
    /// `create_crowd` panics on.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::{AnimationClip, SkeletonJoint, Skeleton};
    /// use ponko::render::{CrowdAnimation, CrowdInstance, CrowdLevel, CrowdOptions, MeshData};
    /// Game::new("crowd", 1, 1).run_headless_with(0, |ctx| {
    ///     let skeleton = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
    ///     let idle = AnimationClip::new("idle", &skeleton, vec![]);
    ///     let animation = CrowdAnimation::bake(&skeleton, &[idle.into()], 30.0);
    ///     let material = ctx.gfx.default_material();
    ///     let plain = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    ///     let levels = [CrowdLevel::new(plain, 0.0, f32::INFINITY)];
    ///     let people = [CrowdInstance::new(Mat4::IDENTITY)];
    ///     let error = ctx.gfx.try_create_crowd(&animation, &levels, &people, CrowdOptions::default()).unwrap_err();
    ///     assert_eq!(error.kind(), ErrorKind::Invalid); // the cube isn't skinned
    /// });
    /// ```
    pub fn try_create_crowd(
        &mut self,
        animation: &CrowdAnimation,
        levels: &[CrowdLevel],
        instances: &[CrowdInstance],
        options: CrowdOptions,
    ) -> Result<Crowd, Error> {
        let mut data = self.crowd_data(animation, levels, options)?;
        check_instances(instances, data.clips)?;
        data.set_instances(instances);
        let id = self.assets3d.crowds.len() as u32;
        if let Some(r) = self.renderer.as_mut() {
            r.set_crowd(id, Some(&data));
        }
        self.assets3d.crowds.push(Some(data));
        Ok(Crowd { id })
    }

    /// Bakes again the crowds that show one of `meshes` or play one of
    /// `clips` (their file changed while the game runs), with `skeleton` for
    /// crowds baked on joints `old`. Their characters stay as they are; one
    /// that can't be made any more keeps its old look. What went wrong.
    pub(super) fn rebake_crowds(
        &mut self,
        meshes: &[super::Mesh],
        clips: &[AnimationClip],
        old: Option<&Skeleton>,
        skeleton: Option<&Skeleton>,
    ) -> Result<(), Error> {
        let mut result = Ok(());
        for id in 0..self.assets3d.crowds.len() {
            let Some(crowd) = &self.assets3d.crowds[id] else {
                continue;
            };
            let baked = &crowd.animation.0;
            let plays = baked.source.iter().any(|c| clips.iter().any(|clip| clip.is(&c.clip)));
            if !plays && !crowd.levels.iter().any(|l| meshes.contains(&l.mesh)) {
                continue;
            }
            let joints = match (old, skeleton) {
                (Some(old), Some(new)) if old.shares_joints(&baked.joints) => new.clone(),
                _ => Skeleton::from_shared(baked.joints.clone()),
            };
            let animation = CrowdAnimation::bake(&joints, &baked.source, baked.fps);
            match self.crowd_data(&animation, &crowd.levels, crowd.options) {
                Ok(mut data) => {
                    let Some(crowd) = &mut self.assets3d.crowds[id] else {
                        continue;
                    };
                    data.take_characters(crowd);
                    *crowd = data;
                    if !crowd.suspended
                        && let Some(r) = self.renderer.as_mut()
                    {
                        r.set_crowd(id as u32, Some(crowd));
                    }
                }
                Err(e) => result = Err(e),
            }
        }
        result
    }

    /// A crowd of no characters yet: its bake laid out for the GPU.
    fn crowd_data(
        &self,
        animation: &CrowdAnimation,
        levels: &[CrowdLevel],
        options: CrowdOptions,
    ) -> Result<CrowdData, Error> {
        let invalid = |message: String| Err(Error::new(ErrorKind::Invalid, message));
        if levels.is_empty() || levels.len() > MAX_CROWD_LEVELS {
            return invalid(format!(
                "crowd: give 1 to {MAX_CROWD_LEVELS} levels, not {}",
                levels.len()
            ));
        }
        let baked = &animation.0;
        let clips = baked.clips.len() as u32;
        if clips == 0 {
            return invalid("crowd: the animation has no clips; bake at least one".into());
        }
        let mut skins = Vec::with_capacity(levels.len());
        for level in levels {
            if !(level.min_distance.is_finite() && level.min_distance >= 0.0 && level.max_distance > level.min_distance)
            {
                return invalid("crowd level: use finite min_distance >= 0 and max_distance > min_distance".into());
            }
            if !(level.fade.is_finite() && level.fade >= 0.0 && level.fade <= level.max_distance - level.min_distance) {
                return invalid(format!(
                    "crowd level: fade must be finite, >= 0 and at most the band's width (max_distance - min_distance), not {}",
                    level.fade
                ));
            }
            if !(1..=4).contains(&level.influences) {
                return invalid(format!(
                    "crowd level: influences must be 1 to 4, not {}",
                    level.influences
                ));
            }
            if self.assets3d.live_bounds(level.mesh.id).is_none() {
                return Err(Error::new(
                    ErrorKind::BadHandle,
                    "crowd level: mesh is freed or foreign; create a live mesh in this game",
                ));
            }
            let Some(skin) = self
                .assets3d
                .skins
                .get(level.mesh.slot() as usize)
                .and_then(Option::as_ref)
            else {
                return invalid(
                    "crowd level: the mesh isn't skinned; make it with create_skinned_mesh or load a skinned glTF mesh"
                        .into(),
                );
            };
            skins.push(skin.clone());
        }
        let frames = baked.clips.iter().map(|c| c.frames).sum::<u32>() as usize;
        let rows = baked.clips.len() + skins.iter().map(|s| frames * s.slots.len() * 3).sum::<usize>();
        if rows > MAX_ANIMATION_ROWS {
            return invalid(format!(
                "crowd: its baked animation needs {rows} rows, more than one crowd holds ({MAX_ANIMATION_ROWS}); bake fewer frames (a lower fps) or fewer clips, or give far levels meshes with fewer joints"
            ));
        }
        let mut texels: Vec<[f32; 4]> = baked
            .clips
            .iter()
            .map(|c| {
                [
                    c.first as f32,
                    c.frames as f32,
                    baked.fps,
                    if c.looping { 1.0 } else { 0.0 },
                ]
            })
            .collect();
        let joints = baked.joints.len();
        let mut sections = Vec::with_capacity(levels.len());
        // Per baked frame, a box around every level's slots (each a sphere
        // around the corners it moves): skinning blends two frames'
        // matrices, so every pose shown between them lies inside both
        // frames' boxes joined.
        let empty = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        let mut frame_bounds = vec![empty; frames];
        for skin in &skins {
            let slots = skin.slots.len();
            let start = texels.len() as u32;
            let joint_of: Vec<Option<usize>> = (0..slots).map(|s| joint_in(skin, &baked.joints, s)).collect();
            texels.reserve(frames * slots * 3);
            // The clips' frames follow each other: frame after frame, as `matrices`.
            // `g` and `s` index several parallel tables at once.
            #[allow(clippy::needless_range_loop)]
            for clip in baked.clips.iter() {
                for g in clip.first as usize..(clip.first + clip.frames) as usize {
                    let pose = &baked.matrices[g * joints..(g + 1) * joints];
                    let (lo, hi) = &mut frame_bounds[g];
                    for s in 0..slots {
                        let m = joint_of[s].map_or(Mat4::IDENTITY, |j| pose[j] * skin.inverse_binds[s]);
                        texels.extend([m.row(0).to_array(), m.row(1).to_array(), m.row(2).to_array()]);
                        let (c, r) = skin.bounds[s];
                        if r >= 0.0 {
                            let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
                            let p = m.transform_point3(c);
                            *lo = lo.min(p - r * scale);
                            *hi = hi.max(p + r * scale);
                        }
                    }
                }
            }
            sections.push(Section {
                start,
                slots: slots as u32,
            });
        }
        let join = |frames: std::ops::RangeInclusive<u32>, first: u32| {
            let (lo, hi) = frames.fold(empty, |(lo, hi), f| {
                let (a, b) = frame_bounds[(first + f) as usize];
                (lo.min(a), hi.max(b))
            });
            if lo.cmple(hi).all() {
                (lo, hi)
            } else {
                (Vec3::ZERO, Vec3::ZERO)
            }
        };
        let mut clip_bounds = Vec::with_capacity(baked.clips.len());
        let mut range_first = Vec::with_capacity(baked.clips.len());
        let mut range_bounds = Vec::new();
        for clip in baked.clips.iter() {
            clip_bounds.push(join(0..=clip.frames.saturating_sub(1), clip.first));
            range_first.push(range_bounds.len() as u32);
            for range in 0..ranges_of(clip.frames) {
                range_bounds.push(join(range_frames(range, clip.frames), clip.first));
            }
        }
        Ok(CrowdData {
            levels: levels.to_vec(),
            animation: animation.clone(),
            options,
            texels: texels.into(),
            sections,
            clips,
            clip_bounds,
            range_first,
            range_bounds,
            records: Vec::new(),
            looks: Vec::new(),
            boxes: Vec::new(),
            min: Vec3::ZERO,
            max: Vec3::ZERO,
            suspended: false,
        })
    }

    /// Replaces a crowd's characters (any number, up to
    /// [`MAX_CROWD_INSTANCES`]): as often as every frame for a walking
    /// crowd. Returns false for a freed crowd.
    ///
    /// In a frame that updates it, the motion vectors run from each
    /// character's last record to its new one (by index); in one that
    /// doesn't, from its clips' last frame.
    ///
    /// # Panics
    ///
    /// For a transform that is not finite and affine, a clip past the
    /// animation's clips, a time, blend or speed that is not finite, or
    /// more than [`MAX_CROWD_INSTANCES`] characters.
    ///
    /// See [`create_crowd`](Self::create_crowd) for an example.
    #[track_caller]
    pub fn update_crowd(&mut self, crowd: Crowd, instances: &[CrowdInstance]) -> bool {
        self.try_update_crowd(crowd, instances).or_panic()
    }

    /// [`update_crowd`](Self::update_crowd) with errors as values: `Ok(false)`
    /// for a freed crowd. On an error the crowd keeps its characters.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`] for the characters `update_crowd` panics on.
    pub fn try_update_crowd(&mut self, crowd: Crowd, instances: &[CrowdInstance]) -> Result<bool, Error> {
        let Some(Some(data)) = self.assets3d.crowds.get_mut(crowd.id as usize) else {
            return Ok(false);
        };
        check_instances(instances, data.clips)?;
        data.set_instances(instances);
        if !data.suspended
            && let Some(r) = self.renderer.as_mut()
        {
            r.set_crowd(crowd.id, Some(data));
        }
        Ok(true)
    }

    /// How many characters a crowd has, or `None` for a freed one.
    ///
    /// See [`create_crowd`](Self::create_crowd) for an example.
    #[must_use]
    pub fn crowd_len(&self, crowd: Crowd) -> Option<usize> {
        let data = self.assets3d.crowds.get(crowd.id as usize)?.as_ref()?;
        Some(data.records.len())
    }

    /// Gives characters of `crowd` new tints: `colors[i]` for the character
    /// at index `first + i` (in the order of the last
    /// [`update_crowd`](Self::update_crowd) or [`create_crowd`](Self::create_crowd)),
    /// in sRGB like [`CrowdInstance::color`]. Nothing else about them
    /// changes: their clips play on, their motion vectors and culling boxes
    /// stay, and only their looks (32 bytes a character) are uploaded
    /// again, as one write. The next [`update_crowd`](Self::update_crowd)
    /// replaces them with its own. Returns false for a freed crowd.
    ///
    /// # Panics
    ///
    /// If `first + colors.len()` is more than the crowd's characters.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::anim::{AnimationClip, SkeletonJoint, Skeleton};
    /// use ponko::render::{CrowdAnimation, CrowdInstance, CrowdLevel, CrowdOptions, MeshData};
    /// Game::new("crowd", 1, 1).run_headless_with(0, |ctx| {
    ///     let skeleton = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
    ///     let mut body = MeshData::cube(1.0);
    ///     body.joints = vec![[0; 4]; body.positions.len()];
    ///     body.weights = vec![[1.0, 0.0, 0.0, 0.0]; body.positions.len()];
    ///     let material = ctx.gfx.default_material();
    ///     let mesh = ctx.gfx.create_skinned_mesh(&body, material, &skeleton);
    ///     let idle = AnimationClip::new("idle", &skeleton, vec![]);
    ///     let animation = CrowdAnimation::bake(&skeleton, &[idle.into()], 30.0);
    ///     let sheep: Vec<CrowdInstance> = (0..10)
    ///         .map(|i| CrowdInstance::new(Mat4::from_translation(vec3(i as f32, 0.0, 0.0))))
    ///         .collect();
    ///     let levels = [CrowdLevel::new(mesh, 0.0, f32::INFINITY)];
    ///     let flock = ctx.gfx.create_crowd(&animation, &levels, &sheep, CrowdOptions::default());
    ///     // Two of them rolled in mud, and one is marked for the shader.
    ///     let mud = Color::rgb(0.4, 0.3, 0.2);
    ///     assert!(ctx.gfx.set_crowd_colors(flock, 3, &[mud, mud]));
    ///     assert!(ctx.gfx.set_crowd_custom(flock, 7, &[vec4(1.0, 0.0, 0.0, 0.0)]));
    ///     assert_eq!(ctx.gfx.crowd_custom(flock, 7), Some(vec4(1.0, 0.0, 0.0, 0.0)));
    ///     assert_eq!(ctx.gfx.crowd_custom(flock, 6), Some(Vec4::ZERO));
    /// });
    /// ```
    pub fn set_crowd_colors(&mut self, crowd: Crowd, first: usize, colors: &[Color]) -> bool {
        let mut tints = Tints::default();
        self.set_crowd_looks(crowd, first, colors.len(), "colors", |k, look| {
            look.color = tints.linear(colors[k]);
        })
    }

    /// Gives characters of `crowd` new custom values for the material
    /// shader (see [`CrowdInstance::custom`]): `values[i]` for the
    /// character at index `first + i`. As with
    /// [`set_crowd_colors`](Self::set_crowd_colors), nothing else about them
    /// changes and only their looks are uploaded again. A shader reads the
    /// value with `ponko_instance_custom()`, as it reads an instance
    /// batch's. Returns false for a freed crowd.
    ///
    /// # Panics
    ///
    /// If `first + values.len()` is more than the crowd's characters, or a
    /// value is not finite.
    ///
    /// See [`set_crowd_colors`](Self::set_crowd_colors) for an example.
    pub fn set_crowd_custom(&mut self, crowd: Crowd, first: usize, values: &[Vec4]) -> bool {
        if let Some(i) = values.iter().position(|v| !v.is_finite()) {
            panic!(
                "set_crowd_custom: values must be finite, and value {i} is {}; give it a finite value",
                values[i]
            );
        }
        self.set_crowd_looks(crowd, first, values.len(), "custom", |k, look| {
            look.custom = values[k].to_array();
        })
    }

    /// The custom value of `crowd`'s character at `index`, as
    /// [`CrowdInstance::custom`] or [`set_crowd_custom`](Self::set_crowd_custom)
    /// last set it. `None` for a freed crowd or an index past its
    /// characters.
    ///
    /// See [`set_crowd_colors`](Self::set_crowd_colors) for an example.
    #[must_use]
    pub fn crowd_custom(&self, crowd: Crowd, index: usize) -> Option<Vec4> {
        let data = self.assets3d.crowds.get(crowd.id as usize)?.as_ref()?;
        data.looks.get(index).map(|l| Vec4::from_array(l.custom))
    }

    /// Sets `count` characters' looks from `first` on with `set` (given
    /// each one's position in the run) and hands them to the renderer.
    fn set_crowd_looks(
        &mut self,
        crowd: Crowd,
        first: usize,
        count: usize,
        what: &str,
        mut set: impl FnMut(usize, &mut CrowdLook),
    ) -> bool {
        let Some(Some(data)) = self.assets3d.crowds.get_mut(crowd.id as usize) else {
            return false;
        };
        let characters = data.looks.len();
        assert!(
            first.checked_add(count).is_some_and(|end| end <= characters),
            "set_crowd_{what}: first {first} + {count} values is past the crowd's {characters} characters; set the ones it has"
        );
        let run = first..first + count;
        for (k, look) in data.looks[run.clone()].iter_mut().enumerate() {
            set(k, look);
        }
        for (record, look) in data.records[run.clone()].iter_mut().zip(&data.looks[run.clone()]) {
            record.instance.color = look.color;
        }
        if count > 0
            && !data.suspended
            && let Some(r) = self.renderer.as_mut()
        {
            r.set_crowd_looks(crowd.id, first as u32, &data.looks[run]);
        }
        true
    }

    /// Frees crowd `id`: the engine side of [`Graphics::free`].
    pub(crate) fn free_crowd_id(&mut self, id: u32) {
        if let Some(slot) = self.assets3d.crowds.get_mut(id as usize)
            && slot.take().is_some()
            && let Some(r) = self.renderer.as_mut()
        {
            r.set_crowd(id, None);
        }
    }

    /// Withdraws crowds whose level meshes were freed from the renderer,
    /// and hands back those whose meshes are live again. Runs before each
    /// frame's 3D scene is collected.
    pub(crate) fn validate_crowds(&mut self) {
        let renderer = &mut self.renderer;
        self.assets3d.validate_crowds(|id, crowd| {
            if let Some(r) = renderer.as_mut() {
                r.set_crowd(id, crowd);
            }
        });
    }
}

/// The joint of `joints` that slot `slot` of `skin` follows: by index when
/// the mesh was made for these joints, else by name.
fn joint_in(skin: &MeshSkin, joints: &Arc<[SkeletonJoint]>, slot: usize) -> Option<usize> {
    let own = usize::from(skin.slots[slot]);
    if Arc::ptr_eq(&skin.joints, joints) {
        return Some(own);
    }
    let name = &skin.joints[own].name;
    joints.iter().position(|j| &j.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimationTrack, Interpolation, JointAnimation};
    use crate::d3::Transform as Transform3D;
    use crate::render::MeshData;
    use glam::{Quat, Vec4, vec3};

    /// A bar on two joints, the top one turning a quarter turn about z over a second.
    pub(crate) fn bend() -> (Skeleton, AnimationClip) {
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
    fn a_crowd_bakes_each_level_with_its_own_joints_and_bounds_every_pose() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (skeleton, clip) = bend();
            let mut bar = MeshData::cube(1.0);
            for p in &mut bar.positions {
                *p = vec3(p.x * 0.2, (p.y + 0.5) * 2.0, p.z * 0.2);
            }
            bar.joints = bar.positions.iter().map(|p| [u16::from(p.y > 1.0), 0, 0, 0]).collect();
            bar.weights = vec![[1.0, 0.0, 0.0, 0.0]; bar.positions.len()];
            let material = ctx.gfx.default_material();
            let near = ctx.gfx.create_skinned_mesh(&bar, material, &skeleton);
            // A far mesh made for a skeleton of the base joint alone.
            let base = Skeleton::new(vec![SkeletonJoint::new("base", None)]);
            let mut far = bar.clone();
            far.joints = vec![[0; 4]; far.positions.len()];
            let far = ctx.gfx.create_skinned_mesh(&far, material, &base);
            let animation = CrowdAnimation::bake(&skeleton, &[clip.into()], 4.0);
            let levels = [
                CrowdLevel::new(near, 0.0, 10.0),
                CrowdLevel::new(far, 10.0, f32::INFINITY),
            ];
            let crowd = ctx.gfx.create_crowd(
                &animation,
                &levels,
                &[CrowdInstance::new(Mat4::IDENTITY)],
                CrowdOptions::default(),
            );
            let data = ctx.gfx.assets3d.crowds[crowd.id as usize].as_ref().unwrap();
            assert_eq!(data.sections[0].start, 1, "after the clip table");
            assert_eq!(data.sections[0].slots, 2);
            assert_eq!(data.sections[1].slots, 1);
            assert_eq!(data.sections[1].start, 1 + 5 * 2 * 3);
            assert_eq!(data.texels.len(), 1 + 5 * 2 * 3 + 5 * 3);
            assert_eq!(data.texels[0], [0.0, 5.0, 4.0, 1.0]);
            // The top's tip, at (0, 2) at rest, turns to (-1, 1) at the end:
            // both inside the clip's box, which reaches little further
            // (each slot's sphere around its corners, under its matrix).
            let (lo, hi) = data.clip_bounds[0];
            for p in [vec3(-1.0, 1.0, 0.0), vec3(0.0, 2.0, 0.0), Vec3::ZERO] {
                assert!(p.cmpge(lo).all() && p.cmple(hi).all(), "{p} outside {lo} {hi}");
            }
            assert!(lo.x > -1.5 && hi.y < 2.5, "a tight box: {lo} {hi}");
            // The last frame's top slot: rows of a quarter turn about (0, 1).
            let last = data.sections[0].start as usize + (4 * 2 + 1) * 3;
            let row0 = Vec4::from(data.texels[last]);
            assert!((row0 - Vec4::new(0.0, -1.0, 0.0, 1.0)).length() < 1e-4, "{row0}");
        });
    }

    #[test]
    fn a_crowd_keeps_a_box_per_frame_range_that_holds_every_pose_shown_in_it() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (skeleton, clip) = bend();
            let mut bar = MeshData::cube(1.0);
            for p in &mut bar.positions {
                *p = vec3(p.x * 0.2, (p.y + 0.5) * 2.0, p.z * 0.2);
            }
            bar.joints = bar.positions.iter().map(|p| [u16::from(p.y > 1.0), 0, 0, 0]).collect();
            bar.weights = vec![[1.0, 0.0, 0.0, 0.0]; bar.positions.len()];
            let material = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_skinned_mesh(&bar, material, &skeleton);
            let idle = AnimationClip::new("idle", &skeleton, vec![]);
            // 31 frames of the bend (8 ranges), then one of standing still.
            let animation = CrowdAnimation::bake(&skeleton, &[CrowdClip::once(clip), idle.into()], 30.0);
            let crowd = ctx.gfx.create_crowd(
                &animation,
                &[CrowdLevel::new(mesh, 0.0, f32::INFINITY)],
                &[CrowdInstance::new(Mat4::IDENTITY)],
                CrowdOptions::default(),
            );
            let data = ctx.gfx.assets3d.crowds[crowd.id as usize].as_ref().unwrap();
            assert_eq!(data.range_first, [0, 8]);
            assert_eq!(data.range_bounds.len(), 9);
            let (clip_lo, clip_hi) = data.clip_bounds[0];
            for &(lo, hi) in &data.range_bounds[..8] {
                assert!(
                    lo.cmpge(clip_lo).all() && hi.cmple(clip_hi).all(),
                    "inside the clip's box"
                );
            }
            assert_eq!(data.range_bounds[8], data.clip_bounds[1], "one frame: one range");
            // The top's tip, (0, 2) at rest, turns about (0, 1) to (-1, 1).
            let tip = |t: f32| {
                let a = std::f32::consts::FRAC_PI_2 * t.clamp(0.0, 1.0);
                vec3(-a.sin(), 1.0 + a.cos(), 0.0)
            };
            let inside = |p: Vec3, (lo, hi): (Vec3, Vec3)| p.cmpge(lo).all() && p.cmple(hi).all();
            for step in 0..=100 {
                let t = step as f32 / 100.0;
                // Held at t, and played up to t from the start.
                for (time, speed, elapsed) in [(t, 0.0, 0.0), (0.0, 1.0, t), (t / 2.0, 0.5, t)] {
                    let record =
                        CrowdRecord::new(&CrowdInstance::new(Mat4::IDENTITY).playing(0, time).with_speed(speed));
                    let b = data.character_bounds_at(record.anim, elapsed);
                    assert!(inside(tip(t), b), "the tip at {t} s outside {b:?}");
                    assert!(inside(Vec3::ZERO, b), "the base at {t} s outside {b:?}");
                }
            }
            // Tighter than the clip's box: the start's range leaves out the
            // end's tip, the end's range the start's.
            let start = data.character_bounds_at(CrowdRecord::new(&CrowdInstance::new(Mat4::IDENTITY)).anim, 0.0);
            assert!(!inside(tip(1.0), start), "{start:?}");
            let end = data.range_box(0, 7);
            assert!(!inside(tip(0.0), end), "{end:?}");
            assert!(inside(tip(1.0), data.clip_bounds[0]) && inside(tip(0.0), data.clip_bounds[0]));
        });
    }

    #[test]
    #[should_panic(expected = "the mesh isn't skinned")]
    fn crowd_levels_must_be_skinned() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (skeleton, clip) = bend();
            let material = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            let animation = CrowdAnimation::bake(&skeleton, &[clip.into()], 4.0);
            ctx.gfx.create_crowd(
                &animation,
                &[CrowdLevel::new(mesh, 0.0, 1.0)],
                &[],
                CrowdOptions::default(),
            );
        });
    }

    #[test]
    #[should_panic(expected = "past the animation's 1 clips")]
    fn characters_play_only_baked_clips() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (skeleton, clip) = bend();
            let mut bar = MeshData::cube(1.0);
            bar.joints = vec![[0; 4]; bar.positions.len()];
            bar.weights = vec![[1.0, 0.0, 0.0, 0.0]; bar.positions.len()];
            let material = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_skinned_mesh(&bar, material, &skeleton);
            let animation = CrowdAnimation::bake(&skeleton, &[clip.into()], 4.0);
            let levels = [CrowdLevel::new(mesh, 0.0, 1.0)];
            ctx.gfx.create_crowd(
                &animation,
                &levels,
                &[CrowdInstance::new(Mat4::IDENTITY).playing(1, 0.0)],
                CrowdOptions::default(),
            );
        });
    }

    #[test]
    fn changing_looks_and_updating_the_same_number_of_characters_allocate_nothing() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (skeleton, clip) = bend();
            let mut bar = MeshData::cube(1.0);
            bar.joints = vec![[0; 4]; bar.positions.len()];
            bar.weights = vec![[1.0, 0.0, 0.0, 0.0]; bar.positions.len()];
            let material = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_skinned_mesh(&bar, material, &skeleton);
            let animation = CrowdAnimation::bake(&skeleton, &[clip.into()], 4.0);
            let mut people: Vec<CrowdInstance> = (0..500)
                .map(|i| CrowdInstance::new(Mat4::from_translation(Vec3::X * i as f32)))
                .collect();
            let levels = [CrowdLevel::new(mesh, 0.0, f32::INFINITY)];
            let c = ctx
                .gfx
                .create_crowd(&animation, &levels, &people, CrowdOptions::default());
            let values = [Vec4::ONE; 100];
            let tints = [Color::rgb(0.2, 0.4, 0.6); 100];
            let ((), allocations) = crate::three::test_alloc::count_allocations(|| {
                for frame in 0..10 {
                    assert!(ctx.gfx.set_crowd_custom(c, frame * 10, &values));
                    assert!(ctx.gfx.set_crowd_colors(c, frame * 20, &tints));
                    for p in &mut people {
                        p.transform.w_axis.y += 0.01;
                        p.time += 1.0 / 60.0;
                    }
                    assert!(ctx.gfx.update_crowd(c, &people));
                }
            });
            assert_eq!(allocations, 0, "steady frames of a crowd's game side allocate nothing");
        });
    }

    #[test]
    fn a_freed_mesh_withdraws_its_crowd_and_the_handle_stays_live() {
        crate::game::Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let (skeleton, clip) = bend();
            let mut bar = MeshData::cube(1.0);
            bar.joints = vec![[0; 4]; bar.positions.len()];
            bar.weights = vec![[1.0, 0.0, 0.0, 0.0]; bar.positions.len()];
            let material = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_skinned_mesh(&bar, material, &skeleton);
            let animation = CrowdAnimation::bake(&skeleton, &[clip.into()], 4.0);
            let crowd = ctx.gfx.create_crowd(
                &animation,
                &[CrowdLevel::new(mesh, 0.0, 1.0)],
                &[CrowdInstance::new(Mat4::IDENTITY)],
                CrowdOptions::default(),
            );
            let mut sent = Vec::new();
            ctx.gfx.assets3d.validate_crowds(|id, c| sent.push((id, c.is_some())));
            assert!(sent.is_empty(), "live meshes: nothing to do");
            ctx.gfx.free(mesh);
            ctx.gfx.assets3d.validate_crowds(|id, c| sent.push((id, c.is_some())));
            assert_eq!(sent, [(crowd.id, false)]);
            assert!(ctx.is_live(crowd), "the handle stays live");
            ctx.free(crowd);
            assert!(!ctx.is_live(crowd));
            assert!(!ctx.gfx.update_crowd(crowd, &[]), "a freed crowd isn't updated");
        });
    }
}
