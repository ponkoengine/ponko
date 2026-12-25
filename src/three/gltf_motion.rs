//! The animations of glTF files spawned as scenes: which clips move which
//! nodes ([`FileMotion`], once per file), what plays on a node
//! ([`GltfAnimation`]) and the ticks and frames that play it.
//!
//! Clips that move nodes run in the simulation, before its systems, since a
//! door has to push and a server needs to know where it is: an attached node
//! gets its new offset, a node with a collider is a kinematic body sent
//! there by its velocity. Skinned nodes are posed in the frame, as animators
//! pose theirs.

#![deny(missing_docs)]

use std::sync::Arc;

use glam::{Mat4, Vec3};
use ponko_ecs::{Component, Entity, Without, World};
use serde::{Deserialize, Serialize};

use super::{AnimationClip, Animator, MorphWeights, Skeleton, SkeletonJoint, Transform3D};
use crate::attach::{Attached3D, compose3d, relative3d};
use crate::ctx::Ctx;
use crate::hierarchy::{Disabled, Drawn, DrawnPoses, WorldHierarchy};

/// No entry of a scene, or no node.
const NONE: u32 = u32::MAX;

/// A clip's name and length.
#[derive(Debug)]
struct ClipInfo {
    name: String,
    duration: f32,
    looping: bool,
}

/// The animations of one file, shared by every scene spawned from it.
#[derive(Debug)]
pub(crate) struct FileMotion {
    /// Its clips, on joints that are the file's nodes, in their order.
    clips: Vec<AnimationClip>,
    infos: Arc<[ClipInfo]>,
    /// Per node: the clips with keys for it, each with its track.
    moves: Vec<Vec<(u32, u32)>>,
    /// Per node: the clips that move it, something below it or its skin.
    offered: Vec<Arc<[u32]>>,
    /// Every clip that moves anything.
    all: Arc<[u32]>,
    /// Per node with a skinned mesh: its skeleton.
    skins: Vec<Option<NodeSkin>>,
    /// Per node: whether it is a joint of a skin.
    bones: Vec<bool>,
    /// Per node whose mesh has shape keys that a clip plays: which.
    shapes: Vec<Option<NodeShapes>>,
}

/// The shape keys of one node's mesh, for the clips that play them. In a
/// scene's clips a morph track is called by its node too
/// ([`shape_track`]): two nodes may have shape keys of one name.
#[derive(Debug)]
pub(crate) struct NodeShapes {
    /// The weights the file gives the mesh.
    defaults: Vec<f32>,
    /// Per clip: its morph tracks and the mesh's targets they weigh.
    tracks: Vec<Vec<(u32, u32)>>,
}

/// What the track of node `node`'s shape key `name` is called.
pub(super) fn shape_track(node: usize, name: &str) -> String {
    format!("{node}/{name}")
}

impl NodeShapes {
    /// Those of node `node` with the mesh `targets`, if a clip plays any.
    pub(super) fn of(
        node: usize,
        targets: &[super::MorphTarget],
        defaults: &[f32],
        clips: &[AnimationClip],
    ) -> Option<Self> {
        let names: Vec<String> = targets.iter().map(|t| shape_track(node, &t.name)).collect();
        let target = |track: &super::MorphAnimation| names.iter().position(|n| **n == *track.name);
        let of_clip = |clip: &AnimationClip| {
            let tracks = clip.morph_tracks().iter().enumerate();
            tracks
                .filter_map(|(t, track)| Some((t as u32, target(track)? as u32)))
                .collect()
        };
        let tracks: Vec<Vec<(u32, u32)>> = clips.iter().map(of_clip).collect();
        let played = tracks.iter().any(|t| !t.is_empty());
        played.then(|| Self {
            defaults: defaults.to_vec(),
            tracks,
        })
    }

    /// Sets the shape keys that clip `index` plays, at `time`; those only
    /// the clip `before` played go back to the file's.
    fn weigh(&self, clip: &AnimationClip, index: usize, time: f32, before: Option<u32>, weights: &mut MorphWeights) {
        let of = |i: usize| self.tracks.get(i).map_or(&[][..], |t| &t[..]);
        for &(_, target) in before.map_or(&[][..], |b| of(b as usize)) {
            let target = target as usize;
            weights.set(target, self.defaults.get(target).copied().unwrap_or(0.0));
        }
        for &(t, target) in of(index) {
            if let Some(track) = clip.morph_tracks().get(t as usize) {
                weights.set(target as usize, track.track.sample(time, false).x);
            }
        }
    }
}

/// The skeleton of one skinned node: the joints of its skin, under joints
/// that take the node's own place out (a skinned mesh is where its joints
/// are, wherever its node is).
#[derive(Debug)]
pub(crate) struct NodeSkin {
    pub joints: Arc<[SkeletonJoint]>,
    /// The mesh's slots, as [`MeshSkin`](super::skin::MeshSkin) takes them.
    pub slots: Vec<u16>,
    pub inverse_binds: Vec<Mat4>,
    /// Per clip: its tracks and the joints they move.
    tracks: Vec<Vec<(u32, u32)>>,
    /// The first of the file's nodes in it.
    top: usize,
}

impl NodeSkin {
    /// The skeleton of mesh node `node`, whose skin binds the nodes `skin`
    /// with `inverse_binds`; `file` has every node of the file as a joint.
    pub(super) fn of(
        node: usize,
        skin: &[usize],
        inverse_binds: Vec<Mat4>,
        file: &[SkeletonJoint],
        clips: &[AnimationClip],
    ) -> Self {
        let above = |n: usize| std::iter::successors(file[n].parent, |&p| file[p].parent);
        // The closest place that holds the mesh and every joint.
        let shared = std::iter::once(node)
            .chain(above(node))
            .find(|&a| skin.iter().all(|&j| above(j).any(|p| p == a)));
        let mut joints: Vec<SkeletonJoint> = Vec::new();
        for n in std::iter::once(node)
            .chain(above(node))
            .take_while(|n| Some(*n) != shared)
        {
            for rest in inverse(&file[n].rest).into_iter().flatten() {
                let parent = joints.len().checked_sub(1);
                joints.push(SkeletonJoint::new(format!("(out of node {n})"), parent).with_rest(rest));
            }
        }
        let base = joints.len().checked_sub(1);
        let mut used: Vec<usize> = skin
            .iter()
            .flat_map(|&j| std::iter::once(j).chain(above(j).take_while(|p| Some(*p) != shared)))
            .collect();
        used.sort_unstable();
        used.dedup();
        let first = joints.len();
        // Nodes come after their parents, so `used` is in a skeleton's order.
        let joint_of = |n: usize| used.binary_search(&n).ok().map(|i| first + i);
        for &n in &used {
            let parent = file[n].parent.and_then(joint_of).or(base);
            joints.push(
                SkeletonJoint::new(file[n].name.clone(), parent)
                    .with_rest(file[n].rest)
                    .with_visible(file[n].visible),
            );
        }
        let tracks = clips
            .iter()
            .map(|c| {
                let tracks = c.tracks().iter().enumerate();
                tracks
                    .filter_map(|(t, track)| Some((t as u32, joint_of(track.joint)? as u32)))
                    .collect()
            })
            .collect();
        Self {
            slots: skin.iter().map(|&j| joint_of(j).unwrap_or(0) as u16).collect(),
            joints: joints.into(),
            inverse_binds,
            tracks,
            top: used.first().copied().unwrap_or(node),
        }
    }

    /// Poses `skeleton` (this one's) with `clip` at `time`.
    fn pose(&self, clip: &AnimationClip, index: usize, time: f32, skeleton: &mut Skeleton) {
        skeleton.reset_pose();
        let tracks = clip.tracks();
        for &(t, j) in self.tracks.get(index).into_iter().flatten() {
            if let (Some(track), Some(pose)) = (tracks.get(t as usize), skeleton.pose.get_mut(j as usize)) {
                track.write(time, pose);
            }
        }
    }
}

/// What undoes `t`, as up to two transforms one under the other: a scale
/// that isn't uniform comes before the rotation it undoes.
fn inverse(t: &Transform3D) -> [Option<Transform3D>; 2] {
    let one_over = |s: f32| if s == 0.0 { 1.0 } else { 1.0 / s };
    let scale = Vec3::new(one_over(t.scale.x), one_over(t.scale.y), one_over(t.scale.z));
    let rotation = t.rotation.inverse();
    let placed = Transform3D {
        position: rotation * -t.position,
        rotation,
        scale: Vec3::ONE,
    };
    let scaled = Transform3D {
        scale,
        ..Transform3D::default()
    };
    [scaled, placed].map(|t| (t != Transform3D::default()).then_some(t))
}

impl FileMotion {
    /// The motion of a file whose nodes hang from `parents`, with `clips`
    /// on joints that are those nodes, each skinned node's skeleton, the
    /// nodes that are joints of a skin and each node's shape keys.
    pub(super) fn new(
        parents: &[Option<usize>],
        clips: Vec<AnimationClip>,
        skins: Vec<Option<NodeSkin>>,
        bones: Vec<bool>,
        shapes: Vec<Option<NodeShapes>>,
    ) -> Self {
        let n = parents.len();
        let mut moves: Vec<Vec<(u32, u32)>> = vec![Vec::new(); n];
        let mut offered: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (c, clip) in clips.iter().enumerate() {
            for (t, track) in clip.tracks().iter().enumerate() {
                if let Some(of_node) = moves.get_mut(track.joint) {
                    of_node.push((c as u32, t as u32));
                }
            }
        }
        for i in 0..n {
            offered[i].extend(moves[i].iter().map(|m| m.0));
            if let Some(skin) = skins.get(i).and_then(Option::as_ref) {
                let posed = skin.tracks.iter().enumerate().filter(|(_, t)| !t.is_empty());
                offered[i].extend(posed.map(|(c, _)| c as u32));
            }
            if let Some(shapes) = shapes.get(i).and_then(Option::as_ref) {
                let played = shapes.tracks.iter().enumerate().filter(|(_, t)| !t.is_empty());
                offered[i].extend(played.map(|(c, _)| c as u32));
            }
        }
        let mut all: Vec<u32> = Vec::new();
        // Children come after their parents: from the last up.
        for i in (0..n).rev() {
            offered[i].sort_unstable();
            offered[i].dedup();
            let own = offered[i].clone();
            match parents[i] {
                Some(p) => offered[p].extend(own),
                None => all.extend(own),
            }
        }
        all.sort_unstable();
        all.dedup();
        let infos = clips
            .iter()
            .map(|c| ClipInfo {
                name: c.name().to_string(),
                duration: c.duration(),
                looping: c.is_looping(),
            })
            .collect();
        Self {
            clips,
            infos,
            moves,
            offered: offered.into_iter().map(Arc::from).collect(),
            all: all.into(),
            skins,
            bones,
            shapes,
        }
    }

    /// The shape keys of node `i` that clips play.
    pub(super) fn shapes(&self, i: usize) -> Option<&NodeShapes> {
        self.shapes.get(i)?.as_ref()
    }

    /// The skeleton of node `i`, if its mesh is skinned.
    pub(crate) fn skin(&self, i: usize) -> Option<&NodeSkin> {
        self.skins.get(i)?.as_ref()
    }

    /// Whether a clip has keys for node `i` itself.
    pub(super) fn moves(&self, i: usize) -> bool {
        self.moves.get(i).is_some_and(|m| !m.is_empty())
    }

    /// The names of the clips that move node `i`, something below it, its
    /// skin or its shape keys.
    pub(super) fn names(&self, i: usize) -> Vec<&str> {
        let offered = self.offered.get(i).map_or(&[][..], |o| &o[..]);
        offered.iter().map(|&c| self.infos[c as usize].name.as_str()).collect()
    }

    /// The names of node `i`'s own clips, for messages.
    pub(super) fn moved_by(&self, i: usize) -> Vec<&str> {
        let moves = self.moves.get(i).into_iter().flatten();
        moves.map(|&(c, _)| self.infos[c as usize].name.as_str()).collect()
    }

    /// The keys clip `clip` has for node `node`.
    fn track(&self, clip: u32, node: u32) -> Option<&super::JointAnimation> {
        let moves = self.moves.get(node as usize)?;
        let &(_, t) = moves.iter().find(|m| m.0 == clip)?;
        self.clips[clip as usize].tracks().get(t as usize)
    }
}

/// The clips of a glTF file that move a node spawned from it
/// ([`GltfRoot::spawn`](crate::d3::GltfRoot::spawn)) or something below it,
/// and what it plays. Every node that a clip moves, that holds such nodes or
/// that has a skinned mesh has one, and so has the scene's root. Nothing
/// plays unless the file (`ponko:play`, `ponko:play_once`) or code says so.
///
/// A clip played on a node moves that node and everything below it that the
/// clip has keys for: one door, or on its parent every door. A clip that
/// runs on a node closer by comes first. Nodes move in the simulation, so a
/// moving node with a collider (a kinematic body then) pushes and carries;
/// skinned meshes are posed and shape keys weighed
/// ([`MorphWeights`](crate::anim::MorphWeights)) each frame.
///
/// While a clip runs it sets what it has keys for: place, rotation and scale
/// in the node's offset from its parent, and the weights of shape keys; what
/// you write there is overwritten.
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::d3::{GltfAnimation, GltfRoot};
///
/// fn open_the_gate(ctx: &mut Ctx, level: Entity) {
///     let door = ctx.world.get::<GltfRoot>(level).and_then(|l| l.entity("Gate/Door"));
///     if let Some(clips) = door.and_then(|d| ctx.world.get_mut::<GltfAnimation>(d)) {
///         clips.play_once("open");
///     }
/// }
/// ```
#[derive(Debug, Clone, Component)]
#[component(no_reflect)]
pub struct GltfAnimation {
    /// How fast it plays: 1 as in the file, 0 holds it, less than 0 plays
    /// it the other way.
    pub speed: f32,
    infos: Arc<[ClipInfo]>,
    offered: Arc<[u32]>,
    play: Option<Play>,
    /// What this tick plays; `None` while nothing moves.
    now: Option<Now>,
    /// What the file asked for (`ponko:play`, `ponko:play_once`).
    asked: Option<(String, bool)>,
    /// The unknown name said last.
    unknown: Option<String>,
}

/// The clip a node plays, or played last.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Play {
    clip: u32,
    time: f32,
    looping: bool,
    backwards: bool,
    running: bool,
    finished: bool,
    /// The time was set: the nodes go there at once.
    fresh: bool,
}

/// One tick of a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Now {
    clip: u32,
    time: f32,
    /// How far this tick took it.
    step: f32,
    looping: bool,
    seam: Seam,
}

/// Where a tick's motion breaks off.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Seam {
    None,
    /// It went from one end of the clip to the other.
    Wrap {
        from: f32,
        to: f32,
    },
    /// It was started or set at this time.
    Fresh(f32),
}

/// What a node plays, as a scene's saved record holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct SavedPlay {
    clip: String,
    time: f32,
    speed: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    looping: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    backwards: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    running: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    finished: bool,
}

impl GltfAnimation {
    /// The clips of node `i` of `file` (of the whole file for `None`).
    fn new(file: &FileMotion, i: Option<usize>) -> Self {
        let offered = i.map_or(&file.all, |i| &file.offered[i]);
        Self {
            speed: 1.0,
            infos: Arc::clone(&file.infos),
            offered: Arc::clone(offered),
            play: None,
            now: None,
            asked: None,
            unknown: None,
        }
    }

    /// The names of the clips it can play.
    ///
    /// ```no_run
    /// # fn f(clips: &ponko::d3::GltfAnimation) {
    /// for name in clips.clips() {
    ///     println!("{name}");
    /// }
    /// # }
    /// ```
    pub fn clips(&self) -> impl Iterator<Item = &str> {
        self.offered.iter().map(|&c| self.infos[c as usize].name.as_str())
    }

    /// Plays clip `name` from its start, over and over. Does nothing when
    /// that is what it does already, so it may be called every tick.
    /// Returns whether there is such a clip; when not, a line says so with
    /// the closest names, and what played goes on.
    ///
    /// ```no_run
    /// # fn f(clips: &mut ponko::d3::GltfAnimation) {
    /// clips.play("turn");
    /// assert_eq!(clips.playing(), Some("turn"));
    /// # }
    /// ```
    pub fn play(&mut self, name: &str) -> bool {
        let Some(clip) = self.find(name) else { return false };
        // One that doesn't start over is held at its end.
        if !self.infos[clip as usize].looping {
            let there = |p: &Play| p.clip == clip && p.finished && !p.backwards;
            return self.play.as_ref().is_some_and(there) || self.play_once(name);
        }
        let same = |p: &Play| p.clip == clip && p.running && p.looping;
        if !self.play.as_ref().is_some_and(same) {
            self.start(clip, 0.0, true, false);
        }
        true
    }

    /// Plays clip `name` once and stays at its end. From the start, but
    /// when that clip is on its way back
    /// ([`play_once_backwards`](Self::play_once_backwards)), it turns round
    /// where it is, and when it is on its way already it goes on. Returns
    /// as [`play`](Self::play) does.
    ///
    /// ```no_run
    /// # fn f(door: &mut ponko::d3::GltfAnimation) {
    /// door.play_once("open");
    /// # }
    /// ```
    pub fn play_once(&mut self, name: &str) -> bool {
        let Some(clip) = self.find(name) else { return false };
        match &mut self.play {
            Some(p) if p.clip == clip && p.running && !p.looping => p.backwards = false,
            _ => self.start(clip, 0.0, false, false),
        }
        true
    }

    /// Plays clip `name` backwards to its start, once: from where it is if
    /// it is the clip played last (a door that is shut stays shut), else
    /// from its end. Returns as [`play`](Self::play) does.
    ///
    /// ```no_run
    /// # fn f(door: &mut ponko::d3::GltfAnimation) {
    /// door.play_once_backwards("open"); // shuts it from where it is
    /// # }
    /// ```
    pub fn play_once_backwards(&mut self, name: &str) -> bool {
        let Some(clip) = self.find(name) else { return false };
        match &mut self.play {
            Some(p) if p.clip == clip => {
                p.running = true;
                p.looping = false;
                p.backwards = true;
                p.finished = false;
            }
            _ => self.start(clip, self.infos[clip as usize].duration, false, true),
        }
        true
    }

    /// Stops where it is.
    ///
    /// ```no_run
    /// # fn f(clips: &mut ponko::d3::GltfAnimation) {
    /// clips.stop();
    /// assert_eq!(clips.playing(), None);
    /// # }
    /// ```
    pub fn stop(&mut self) {
        if let Some(p) = self.play.as_mut().filter(|p| p.running) {
            p.running = false;
            p.fresh = true;
        }
    }

    /// The clip that runs, if one does.
    ///
    /// ```no_run
    /// # fn f(clips: &ponko::d3::GltfAnimation) {
    /// let turning = clips.playing() == Some("turn");
    /// # let _ = turning; }
    /// ```
    #[must_use]
    pub fn playing(&self) -> Option<&str> {
        let p = self.play.as_ref().filter(|p| p.running)?;
        Some(&self.infos[p.clip as usize].name)
    }

    /// Where the clip played last is, in seconds; 0 before any played.
    ///
    /// ```no_run
    /// # fn f(door: &ponko::d3::GltfAnimation) {
    /// let how_far_open = door.time() / door.duration();
    /// # let _ = how_far_open; }
    /// ```
    #[must_use]
    pub fn time(&self) -> f32 {
        self.play.map_or(0.0, |p| p.time)
    }

    /// Puts the clip played last at `time` (seconds, kept inside the clip),
    /// running or not: the nodes jump there with the next tick.
    ///
    /// ```no_run
    /// # fn f(clips: &mut ponko::d3::GltfAnimation) {
    /// clips.play("turn");
    /// clips.set_time(1.5); // not all of them in step
    /// # }
    /// ```
    pub fn set_time(&mut self, time: f32) {
        let duration = self.duration();
        if let Some(p) = &mut self.play {
            p.time = if time.is_nan() { 0.0 } else { time.clamp(0.0, duration) };
            p.finished = false;
            p.fresh = true;
        }
    }

    /// How long the clip played last is, in seconds; 0 before any played.
    ///
    /// ```no_run
    /// # fn f(clips: &ponko::d3::GltfAnimation) {
    /// let left = clips.duration() - clips.time();
    /// # let _ = left; }
    /// ```
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.play.map_or(0.0, |p| self.infos[p.clip as usize].duration)
    }

    /// Whether a clip played once ([`play_once`](Self::play_once) or
    /// backwards) reached its end.
    ///
    /// ```no_run
    /// # fn f(door: &ponko::d3::GltfAnimation) {
    /// if door.finished() && door.time() == 0.0 {
    ///     println!("shut");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn finished(&self) -> bool {
        self.play.is_some_and(|p| p.finished)
    }

    /// Whether it plays a clip or stands where one left it.
    pub(super) fn has_played(&self) -> bool {
        self.play.is_some()
    }

    fn start(&mut self, clip: u32, time: f32, looping: bool, backwards: bool) {
        self.play = Some(Play {
            clip,
            time,
            looping,
            backwards,
            running: true,
            finished: false,
            fresh: true,
        });
    }

    /// The clip called `name`, or a line that says there is none.
    fn find(&mut self, name: &str) -> Option<u32> {
        let named = |c: &&u32| self.infos[**c as usize].name == name;
        if let Some(&clip) = self.offered.iter().find(named) {
            return Some(clip);
        }
        if self.unknown.as_deref() != Some(name) {
            super::gltf_ext::warn(&unknown_clip(name, &self.clips().collect::<Vec<_>>()));
            self.unknown = Some(name.to_string());
        }
        None
    }

    /// Starts what a node's properties ask for (checked before).
    fn ask(&mut self, name: &str, looping: bool) {
        let first = self.offered.first().filter(|_| name.is_empty()).copied();
        let Some(clip) = first.or_else(|| self.find(name)) else {
            return;
        };
        self.start(clip, 0.0, looping, false);
        self.asked = Some((name.to_string(), looping));
    }

    /// Goes on as `saved` says; a clip that is gone doesn't.
    fn restore(&mut self, saved: &SavedPlay, at: &str) {
        self.speed = saved.speed;
        let named = |c: &&u32| self.infos[**c as usize].name == saved.clip;
        let Some(&clip) = self.offered.iter().find(named) else {
            self.play = None;
            super::gltf_ext::warn(&format!("{at}: its clip \"{}\" isn't in the file any more", saved.clip));
            return;
        };
        let duration = self.infos[clip as usize].duration;
        let time = if saved.looping && duration > 0.0 && saved.time > duration {
            saved.time.rem_euclid(duration)
        } else {
            saved.time.clamp(0.0, duration)
        };
        self.play = Some(Play {
            clip,
            time,
            looping: saved.looping,
            backwards: saved.backwards,
            running: saved.running,
            finished: saved.finished,
            fresh: true,
        });
    }

    /// What it plays, to go on with later.
    fn saved(&self) -> Option<SavedPlay> {
        let p = self.play?;
        Some(SavedPlay {
            clip: self.infos[p.clip as usize].name.clone(),
            time: p.time,
            speed: self.speed,
            looping: p.looping,
            backwards: p.backwards,
            running: p.running,
            finished: p.finished,
        })
    }

    /// One tick of `dt` seconds.
    fn advance(&mut self, dt: f32) {
        self.now = None;
        let Some(p) = &mut self.play else { return };
        if !p.running && !p.fresh {
            return;
        }
        let duration = self.infos[p.clip as usize].duration;
        let mut seam = if p.fresh { Seam::Fresh(p.time) } else { Seam::None };
        let mut step = 0.0;
        if p.running {
            let speed = if self.speed.is_finite() { self.speed } else { 0.0 };
            step = dt * if p.backwards { -speed } else { speed };
            let t = p.time + step;
            if !p.looping {
                p.time = t.clamp(0.0, duration);
                if (step > 0.0 && t >= duration) || (step < 0.0 && t <= 0.0) {
                    p.running = false;
                    p.finished = true;
                }
            } else if (0.0..=duration).contains(&t) {
                p.time = t;
            } else if duration > 0.0 {
                p.time = t.rem_euclid(duration);
                if seam == Seam::None {
                    let ends = (duration, 0.0);
                    let (from, to) = if step > 0.0 { ends } else { (ends.1, ends.0) };
                    seam = Seam::Wrap { from, to };
                }
            }
        }
        p.fresh = false;
        self.now = Some(Now {
            clip: p.clip,
            time: p.time,
            step,
            looping: p.looping,
            seam,
        });
    }
}

/// What to say about a clip called `name` that isn't one of `clips`.
pub(super) fn unknown_clip(name: &str, clips: &[&str]) -> String {
    let close = crate::suggest::suggestions(name, clips);
    if clips.is_empty() {
        return format!("no clip \"{name}\": no animation of the file moves this node or anything below it");
    }
    let (what, names) = match close.is_empty() {
        true => ("clips that move it or something below it", clips),
        false => ("did you mean", &close[..]),
    };
    let quoted: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    match close.is_empty() {
        true => format!("no clip \"{name}\" ({what}: {})", quoted.join(", ")),
        false => format!("no clip \"{name}\"; {what} {}?", quoted.join(" or ")),
    }
}

/// The skeleton a skinned node of a scene is posed with, and the clip and
/// time it shows.
#[derive(Debug, Clone, Component)]
#[component(no_reflect)]
pub(crate) struct GltfSkinPose(Shown);

/// The shape keys of a node of a scene, and the clip and time they show.
#[derive(Debug, Clone, Component)]
#[component(no_reflect)]
pub(crate) struct GltfShapePose {
    shown: Shown,
    /// The clip that set them last.
    last: Option<u32>,
}

/// What of a file's mesh shows which moment of a clip.
#[derive(Debug, Clone)]
struct Shown {
    file: Arc<FileMotion>,
    /// The node with the mesh.
    node: u32,
    now: Option<Now>,
    /// It doesn't show `now` yet.
    stale: bool,
}

impl Shown {
    fn new(file: &Arc<FileMotion>, node: usize) -> Self {
        Self {
            file: Arc::clone(file),
            node: node as u32,
            now: None,
            stale: false,
        }
    }

    /// Whether a tick that plays `now` changes it.
    fn turns(&self, now: Option<Now>) -> bool {
        self.now != now && (now.is_some() || self.now.is_some_and(|n| n.step != 0.0))
    }

    /// Goes to `now`. Without a clip it stays where the last one left it.
    fn turn(&mut self, now: Option<Now>) {
        let held = self.now.map(|n| Now { step: 0.0, ..n });
        self.now = now.or(held);
        self.stale = true;
    }

    /// The game stands still: so does it, where the tick left it.
    #[cfg(feature = "physics3d")]
    fn hold(&mut self) {
        if let Some(now) = self.now.as_mut().filter(|now| now.step != 0.0) {
            now.step = 0.0;
            self.stale = true;
        }
    }

    /// The clip and the time to show `alpha` of the way into this tick, if
    /// that isn't what it shows.
    fn next(&mut self, alpha: f32) -> Option<(u32, f32)> {
        let now = self.now?;
        if now.step == 0.0 && !self.stale {
            return None;
        }
        let duration = self.file.clips.get(now.clip as usize)?.duration();
        let mut time = now.time - now.step * (1.0 - alpha);
        if now.looping && !(0.0..=duration).contains(&time) && duration > 0.0 {
            time = time.rem_euclid(duration);
        }
        self.stale = false;
        Some((now.clip, time))
    }
}

/// How a scene places one of its nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// By its offset from its parent.
    Attached,
    /// A kinematic body that clips move: attached while none does.
    Body,
    /// A body or thing the game moves (`ponko:body` `kinematic`), or a clip
    /// while one runs.
    Own,
    /// Nothing here moves it: a dynamic body, a prefab's instance.
    Still,
}

/// A spawned node, for [`GltfMotion::install`].
#[derive(Debug, Clone, Copy)]
pub(super) struct SceneNode {
    /// Its entity, if it has one.
    pub entity: Option<Entity>,
    /// The closest node above it that has an entity.
    pub parent: Option<usize>,
    /// Where nodes left out between it and `parent` put it.
    pub between: Transform3D,
    pub place: Place,
    /// The node whose skin poses it (itself, or a level of its group).
    pub skin: Option<usize>,
    /// The node whose shape keys it shows (itself, or a level of its group).
    pub shapes: Option<usize>,
    /// A clip moves it or something above it.
    pub carried: bool,
}

/// A node of a scene that clips reach.
#[derive(Debug, Clone, Copy)]
pub(super) struct Entry {
    entity: Entity,
    node: u32,
    /// The entry above it; [`NONE`] for the root, which is the first.
    parent: u32,
    between: Option<Transform3D>,
    place: Place,
    /// Its place in [`GltfMotion::bodies`].
    body: u32,
    /// The entry whose clip it follows when none above it plays: a bone
    /// its skinned mesh, a skinned mesh what its bones hang from.
    with: u32,
}

/// The motion of one scene, on its root.
#[derive(Debug, Clone, Component)]
#[component(no_reflect)]
pub(crate) struct GltfMotion {
    file: Arc<FileMotion>,
    entries: Arc<[Entry]>,
    bodies: Vec<Body>,
    /// Something moved in the last tick.
    busy: bool,
    /// Per entry: whether a clip ever moved it, so where it is isn't the
    /// file's doing or an edit.
    moved: Vec<bool>,
}

/// A body clips move.
#[derive(Debug, Clone, Copy)]
struct Body {
    /// Where it goes, in its parent's space.
    local: Transform3D,
    /// It is on its way (and not attached).
    out: bool,
}

/// What a node's properties ask to be played: the clip (empty for the
/// first) and whether it loops.
pub(super) type Asked<'a> = Option<(&'a str, bool)>;

impl GltfMotion {
    /// Puts on `root` and the nodes of its scene what plays `file`'s clips:
    /// what they played before goes on, `saved` says what else does, and
    /// else what their properties ask for.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn install(
        world: &mut World,
        root: Entity,
        at: &str,
        file: &Arc<FileMotion>,
        nodes: &[SceneNode],
        paths: &[&str],
        asked: &[Asked<'_>],
        saved: &dyn Fn(&str) -> Option<SavedPlay>,
    ) {
        let was_moved: Vec<Entity> = world
            .get::<GltfMotion>(root)
            .map(|m| m.moved_entities().collect())
            .unwrap_or_default();
        let n = nodes.len();
        // A bone's entity moves only for what hangs from it.
        let mut wanted: Vec<bool> = file.bones.iter().map(|bone| !bone).collect();
        for i in (0..n).rev() {
            if wanted[i]
                && let Some(p) = nodes[i].parent
            {
                wanted[p] = true;
            }
        }
        let plays = |i: usize| {
            let bone = file.bones[i] && asked[i].is_none();
            !bone && (!file.offered[i].is_empty() || nodes[i].skin.is_some() || nodes[i].shapes.is_some())
        };
        let mut reached: Vec<bool> = (0..n)
            .map(|i| {
                let body = matches!(nodes[i].place, Place::Body | Place::Own) && nodes[i].carried;
                plays(i) || body || (file.moves(i) && wanted[i])
            })
            .collect();
        for i in (0..n).rev() {
            if reached[i]
                && let Some(p) = nodes[i].parent
            {
                reached[p] = true;
            }
        }
        let mut entry_of = vec![NONE; n];
        let mut entries = vec![Entry {
            entity: root,
            node: NONE,
            parent: NONE,
            between: None,
            place: Place::Still,
            body: NONE,
            with: NONE,
        }];
        let mut bodies = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            let (true, Some(entity)) = (reached[i], node.entity) else {
                continue;
            };
            entry_of[i] = entries.len() as u32;
            let mut body = NONE;
            if matches!(node.place, Place::Body | Place::Own) {
                body = bodies.len() as u32;
                let parent = node.parent.map_or(root, |p| nodes[p].entity.unwrap_or(root));
                let placed = |e| world.get::<Transform3D>(e).copied().unwrap_or_default();
                let local = match world.get::<Attached3D>(entity) {
                    Some(a) => a.offset,
                    None => relative3d(&placed(parent), &placed(entity)),
                };
                bodies.push(Body { local, out: false });
            }
            entries.push(Entry {
                entity,
                node: i as u32,
                parent: node.parent.map_or(0, |p| entry_of[p]),
                between: Some(node.between).filter(|b| *b != Transform3D::default()),
                place: node.place,
                body,
                with: NONE,
            });
        }
        let entry_at = |i: usize| {
            let found = std::iter::successors(Some(i), |&i| nodes[i].parent).find(|&i| entry_of[i] != NONE);
            found.map_or(NONE, |i| entry_of[i])
        };
        for (i, node) in nodes.iter().enumerate() {
            let Some(s) = node.skin.filter(|_| entry_of[i] != NONE) else {
                continue;
            };
            let Some(skin) = file.skin(s) else { continue };
            entries[entry_of[i] as usize].with = entry_at(skin.top);
            for (b, &e) in entry_of.iter().enumerate() {
                if e != NONE && file.bones[b] && entries[e as usize].with == NONE {
                    entries[e as usize].with = entry_of[i];
                }
            }
        }

        let mut put = |e: Entity, i: Option<usize>, path: &str| {
            let mut clips = GltfAnimation::new(file, i);
            let asked = i.and_then(|i| asked[i]);
            let before = world.get::<GltfAnimation>(e);
            if let Some(before) = before {
                clips.speed = before.speed;
            }
            // The file asks for something else than when it was read last.
            let was_asked = before.map(|b| b.asked.as_ref().map(|(n, l)| (n.as_str(), *l)));
            let asked_anew = was_asked.is_some_and(|was| was != asked);
            let play = before.and_then(GltfAnimation::saved);
            let play = play.filter(|_| !asked_anew);
            if let Some(play) = play.or_else(|| saved(path).filter(|_| before.is_none())) {
                clips.restore(&play, &format!("{at}: node \"{path}\""));
                clips.asked = asked.map(|(n, l)| (n.to_string(), l));
            } else if let Some((name, looping)) = asked {
                clips.ask(name, looping);
            }
            world.insert(e, clips);
        };
        let mut without = Vec::new();
        match file.all.is_empty() {
            true => without.push(root),
            false => put(root, None, ""),
        }
        for (i, node) in nodes.iter().enumerate() {
            let Some(e) = node.entity else { continue };
            if plays(i) && (node.place != Place::Still || asked[i].is_some()) {
                put(e, Some(i), paths[i]);
            } else {
                without.push(e);
            }
        }
        for e in without {
            world.remove::<GltfAnimation>(e);
        }
        for node in nodes {
            let Some(e) = node.entity else { continue };
            if let Some((s, skin)) = node.skin.and_then(|s| Some((s, file.skin(s)?))) {
                world.insert(e, Skeleton::from_shared(Arc::clone(&skin.joints)));
                world.insert(e, GltfSkinPose(Shown::new(file, s)));
            }
            if let Some((s, shapes)) = node.shapes.and_then(|s| Some((s, file.shapes(s)?))) {
                if !world.has::<MorphWeights>(e) {
                    world.insert(e, MorphWeights(shapes.defaults.clone()));
                }
                let shown = Shown::new(file, s);
                world.insert(e, GltfShapePose { shown, last: None });
            }
        }
        if entries.len() == 1 {
            world.remove::<GltfMotion>(root);
            return;
        }
        let moved = entries.iter().map(|e| was_moved.contains(&e.entity)).collect();
        world.insert(
            root,
            GltfMotion {
                file: Arc::clone(file),
                entries: entries.into(),
                bodies,
                busy: true,
                moved,
            },
        );
        if world.get_resource::<Ticking>().is_none() {
            world.insert_resource(Ticking::default());
        }
        if world.get_resource::<DrawnPoses<Transform3D>>().is_none() {
            DrawnPoses::<Transform3D>::install(world);
        }
    }

    /// Takes off a node what [`install`](Self::install) put there, but for
    /// what it plays.
    pub(super) fn clear(world: &mut World, e: Entity) {
        if world.remove::<GltfSkinPose>(e).is_some() {
            world.remove::<Skeleton>(e);
        }
        if world.remove::<GltfShapePose>(e).is_some() {
            world.remove::<MorphWeights>(e);
        }
    }

    /// The entities clips moved: where they are isn't an edit.
    pub(super) fn moved_entities(&self) -> impl Iterator<Item = Entity> + '_ {
        let moved = self.entries.iter().zip(&self.moved);
        moved.filter(|(_, moved)| **moved).map(|(e, _)| e.entity)
    }
}

/// What a tick and the frames after it work with: a resource there once a
/// scene with clips was spawned. Its lists are kept to be filled again.
#[derive(Default)]
struct Ticking {
    roots: Vec<Entity>,
    /// Per entry of the scene at hand: the clip that moves it, where it is
    /// in the world, whether it or something above it moves and whether it
    /// jumps there.
    now: Vec<Option<Now>>,
    world: Vec<Transform3D>,
    live: Vec<bool>,
    jumped: Vec<bool>,
    /// The bodies sent somewhere this tick, and where.
    sent: Vec<(Entity, Transform3D)>,
    /// The attached nodes moved this tick, parents first, with their
    /// offsets before and after it: frames draw them in between.
    offsets: Vec<(Entity, Transform3D, Transform3D)>,
    /// The physics steps there were before the tick.
    #[cfg_attr(not(feature = "physics3d"), allow(dead_code))]
    steps: u64,
}

/// A body further than this (in meters) from where its clip has it is put
/// there instead of sent: something moved the whole scene, or the body.
const TOO_FAR: f32 = 2.0;

/// Whether the way from `a` to `b` is a jump, not motion.
fn apart(a: &Transform3D, b: &Transform3D) -> bool {
    a.position.distance(b.position) > 0.05 || a.rotation.angle_between(b.rotation) > 0.1
}

/// Plays the clips of every glTF scene for one tick: runs before the tick's
/// systems.
pub(crate) fn before_tick(ctx: &mut Ctx) {
    if ctx.world.get_resource::<Ticking>().is_none() {
        return;
    }
    let dt = ctx.time.fixed_dt();
    #[cfg(feature = "physics3d")]
    let physics = &ctx.physics3d;
    #[cfg(feature = "physics3d")]
    if physics.is_paused() {
        // The moving bodies would be left behind. Nothing moved in this
        // tick: frames draw what is there, not a way to it.
        ctx.world.resource_mut::<Ticking>().offsets.clear();
        ctx.world.query::<&mut GltfSkinPose>().for_each(|pose| pose.0.hold());
        ctx.world
            .query::<&mut GltfShapePose>()
            .for_each(|pose| pose.shown.hold());
        return;
    }
    #[cfg(feature = "physics3d")]
    let center = |e: Entity| physics.center_of_mass(e);
    #[cfg(not(feature = "physics3d"))]
    let center = |_: Entity| None;
    let moved = ctx.world.resource_scope::<Ticking, _>(|world, s| {
        crate::profile_scope!("gltf/clips");
        s.sent.clear();
        s.offsets.clear();
        #[cfg(feature = "physics3d")]
        {
            s.steps = physics.steps();
        }
        world.query::<&mut GltfAnimation>().for_each(|a| a.advance(dt));
        s.roots.clear();
        world
            .query::<(Entity, &GltfMotion)>()
            .for_each(|(e, _)| s.roots.push(e));
        let mut moved = false;
        for i in 0..s.roots.len() {
            moved |= tick_scene(world, s, s.roots[i], dt, &center);
        }
        moved
    });
    if moved {
        ctx.world.update_hierarchy();
    }
}

/// Settles what [`before_tick`] started: runs after the tick's systems.
/// Bodies no physics step took along are put where they go, and what hangs
/// from the bodies follows them.
pub(crate) fn after_tick(ctx: &mut Ctx) {
    let Some(s) = ctx.world.get_resource::<Ticking>() else {
        return;
    };
    if s.sent.is_empty() {
        return;
    }
    #[cfg(feature = "physics3d")]
    let stepped = ctx.physics3d.steps() != s.steps;
    #[cfg(not(feature = "physics3d"))]
    let stepped = false;
    if !stepped {
        ctx.world.resource_scope::<Ticking, _>(|world, s| {
            for &(e, to) in &s.sent {
                put_at(world, e, to);
            }
        });
    }
    ctx.world.update_hierarchy();
}

/// Puts body `e` at `to`, without a speed. Its scale stays with its parent's.
fn put_at(world: &mut World, e: Entity, to: Transform3D) {
    if let Some(t) = world.get_mut::<Transform3D>(e) {
        *t = to;
    }
    #[cfg(feature = "physics3d")]
    if let Some(v) = world.get_mut::<crate::d3::Velocity>(e) {
        *v = crate::d3::Velocity::default();
    }
}

/// Sends body `e` from where it is to `to` within `dt` seconds.
#[cfg(feature = "physics3d")]
fn send(world: &mut World, e: Entity, to: Transform3D, center: Option<Vec3>, dt: f32) {
    let Some(t) = world.get_mut::<Transform3D>(e) else {
        return;
    };
    if t.scale != to.scale {
        t.scale = to.scale;
    }
    let from = *t;
    let mut turn = to.rotation * from.rotation.inverse();
    if turn.w < 0.0 {
        turn = -turn;
    }
    // A body's speed is its center of mass's.
    let arm = center.map_or(Vec3::ZERO, |c| c - from.position);
    let way = to.position + turn * arm - (from.position + arm);
    if let Some(v) = world.get_mut::<crate::d3::Velocity>(e) {
        v.linear = way / dt;
        v.angular = turn.to_scaled_axis() / dt;
    }
}

/// One tick of the scene of `root`. Returns whether an attached node moved.
fn tick_scene(
    world: &mut World,
    s: &mut Ticking,
    root: Entity,
    dt: f32,
    center: &dyn Fn(Entity) -> Option<Vec3>,
) -> bool {
    let Some(motion) = world.get_mut::<GltfMotion>(root) else {
        return false;
    };
    let (file, entries) = (Arc::clone(&motion.file), Arc::clone(&motion.entries));
    let was_busy = motion.busy;
    // Which clip moves which node: the closest one above that runs.
    s.now.clear();
    let mut busy = false;
    for entry in entries.iter() {
        let own = world.get::<GltfAnimation>(entry.entity).and_then(|a| a.now);
        let own = own.filter(|_| !world.has::<Disabled>(entry.entity));
        let above = s.now.get(entry.parent as usize).copied().flatten();
        busy |= own.is_some();
        s.now.push(own.or(above));
    }
    if !busy && !was_busy {
        return false;
    }
    for (i, entry) in entries.iter().enumerate() {
        if s.now[i].is_none() {
            let other = |e: u32| s.now.get(e as usize).copied().flatten();
            s.now[i] = other(entry.with).or_else(|| other(entry.parent));
        }
    }
    let Some(motion) = world.get_mut::<GltfMotion>(root) else {
        return false;
    };
    let mut bodies = std::mem::take(&mut motion.bodies);
    let mut touched = std::mem::take(&mut motion.moved);
    s.world.clear();
    s.live.clear();
    s.jumped.clear();
    let mut attached_moved = false;
    for (i, entry) in entries.iter().enumerate() {
        let e = entry.entity;
        let at = world.get::<Transform3D>(e).copied();
        let up = entry.parent as usize;
        if entry.parent == NONE {
            s.world.push(at.unwrap_or_default());
            s.live.push(false);
            s.jumped.push(false);
            continue;
        }
        let above = s.world[up];
        let track = s.now[i].and_then(|now| Some((now, file.track(now.clip, entry.node)?)));
        let mut live = s.live[up];
        let mut jumped = s.jumped[up];
        let mut place = at.unwrap_or(above);
        let link = world.get::<Attached3D>(e).copied();
        let of_scene = link.is_some_and(|l| l.to == entries[up].entity);
        let body = bodies.get_mut(entry.body as usize);
        match (entry.place, body) {
            (Place::Attached, _) if of_scene => {
                let old = link.map(|l| l.offset).unwrap_or_default();
                let mut new = old;
                if let Some((now, track)) = track {
                    live = true;
                    let mut local = own_offset(entry, old);
                    jumped |= seam(&now, track, &local);
                    track.write(now.time, &mut local);
                    new = whole_offset(entry, local);
                    touched[i] = true;
                    if new != old
                        && let Some(link) = world.get_mut::<Attached3D>(e)
                    {
                        link.offset = new;
                        attached_moved = true;
                    }
                    s.offsets.push((e, if jumped { new } else { old }, new));
                }
                place = compose3d(&above, &new);
            }
            (Place::Body | Place::Own, Some(body)) if of_scene || link.is_none() => {
                let mine = is_kinematic(world, e);
                live |= track.is_some();
                if at.is_none() || !mine || !(live || body.out) {
                    // Dead, or a door that broke off: the physics has it.
                } else {
                    if !body.out {
                        body.out = true;
                        if let Some(link) = link {
                            body.local = link.offset;
                            world.remove::<Attached3D>(e);
                        } else {
                            body.local = relative3d(&above, &place);
                        }
                    }
                    if let Some((now, track)) = track {
                        let mut local = own_offset(entry, body.local);
                        jumped |= seam(&now, track, &local);
                        track.write(now.time, &mut local);
                        body.local = whole_offset(entry, local);
                    }
                    touched[i] |= live;
                    let to = compose3d(&above, &body.local);
                    let off = place.position.distance(to.position);
                    let arrived = off < 1e-4 && place.rotation.angle_between(to.rotation) < 2e-3;
                    if !live && arrived {
                        // It stays there: an attached node again.
                        body.out = false;
                        put_at(world, e, place);
                        if entry.place == Place::Body {
                            let parent = entries[up].entity;
                            world.insert(e, Attached3D::to(parent).offset(body.local));
                            attached_moved = true;
                        }
                    } else {
                        #[cfg(feature = "physics3d")]
                        if jumped || off > TOO_FAR || !world.has::<crate::d3::Velocity>(e) {
                            put_at(world, e, to);
                        } else {
                            send(world, e, to, center(e), dt);
                        }
                        #[cfg(not(feature = "physics3d"))]
                        let _ = (center, dt, TOO_FAR);
                        s.sent.push((e, to));
                    }
                    place = to;
                }
            }
            _ => {
                // The game or the physics places it.
                live = false;
                jumped = false;
            }
        }
        if world.get::<GltfSkinPose>(e).is_some_and(|pose| pose.0.turns(s.now[i]))
            && let Some(pose) = world.get_mut::<GltfSkinPose>(e)
        {
            pose.0.turn(s.now[i]);
        }
        if world
            .get::<GltfShapePose>(e)
            .is_some_and(|pose| pose.shown.turns(s.now[i]))
            && let Some(pose) = world.get_mut::<GltfShapePose>(e)
        {
            pose.shown.turn(s.now[i]);
        }
        s.world.push(place);
        s.live.push(live);
        s.jumped.push(jumped);
    }
    busy |= bodies.iter().any(|b| b.out);
    if let Some(motion) = world.get_mut::<GltfMotion>(root) {
        motion.bodies = bodies;
        motion.moved = touched;
        motion.busy = busy;
    }
    super::gltf_scene::save_plays(world, root, &entries);
    attached_moved
}

/// Whether clips may move `e`: a kinematic body, or something without one.
fn is_kinematic(world: &World, e: Entity) -> bool {
    #[cfg(feature = "physics3d")]
    return world
        .get::<crate::d3::RigidBody>(e)
        .is_none_or(|b| b.kind == crate::collision::BodyKind::Kinematic);
    #[cfg(not(feature = "physics3d"))]
    {
        let _ = (world, e);
        true
    }
}

/// An entry's place in the node above it in the file, from its offset.
fn own_offset(entry: &Entry, offset: Transform3D) -> Transform3D {
    entry.between.map_or(offset, |b| relative3d(&b, &offset))
}

/// The opposite of [`own_offset`].
fn whole_offset(entry: &Entry, local: Transform3D) -> Transform3D {
    entry.between.map_or(local, |b| compose3d(&b, &local))
}

/// Whether this tick of `track` jumps, for a node that is at `local`.
fn seam(now: &Now, track: &super::JointAnimation, local: &Transform3D) -> bool {
    let at = |time| {
        let mut t = *local;
        track.write(time, &mut t);
        t
    };
    match now.seam {
        Seam::None => false,
        Seam::Wrap { from, to } => apart(&at(from), &at(to)),
        Seam::Fresh(time) => apart(local, &at(time)),
    }
}

/// Draws what clips move where it is at this frame: skinned nodes posed, and
/// attached nodes between the last two ticks.
pub(crate) fn frame(ctx: &mut Ctx) {
    if ctx.world.get_resource::<Ticking>().is_none() {
        return;
    }
    // Headless, frames and ticks line up.
    let alpha = if ctx.headless {
        1.0
    } else {
        ctx.time.fixed_alpha().clamp(0.0, 1.0)
    };
    let world = &mut ctx.world;
    let skins = world.query::<(&mut GltfSkinPose, &mut Skeleton)>();
    #[cfg(feature = "physics3d")]
    let skins = skins.filter::<Without<crate::d3::Ragdoll>>();
    skins
        .filter::<Without<Animator>>()
        .for_each(|(GltfSkinPose(shown), skeleton)| {
            let Some((clip, time)) = shown.next(alpha) else { return };
            if let Some(skin) = shown.file.skin(shown.node as usize) {
                skin.pose(&shown.file.clips[clip as usize], clip as usize, time, skeleton);
            }
        });
    let shapes = world.query::<(&mut GltfShapePose, &mut MorphWeights)>();
    shapes
        .filter::<Without<Animator>>()
        .for_each(|(GltfShapePose { shown, last }, weights)| {
            let Some((clip, time)) = shown.next(alpha) else { return };
            if let Some(shapes) = shown.file.shapes(shown.node as usize) {
                let before = last.replace(clip).filter(|before| *before != clip);
                shapes.weigh(&shown.file.clips[clip as usize], clip as usize, time, before, weights);
            }
        });
    if alpha >= 1.0 || world.resource::<Ticking>().offsets.is_empty() {
        return;
    }
    if world.get_resource::<DrawnPoses<Transform3D>>().is_none() {
        // The world was replaced since the scene was spawned.
        DrawnPoses::<Transform3D>::install(world);
    }
    world.resource_scope::<Ticking, _>(|world, s| {
        world.resource_scope::<DrawnPoses<Transform3D>, _>(|world, DrawnPoses(drawn)| {
            for &(e, old, new) in &s.offsets {
                let Some(link) = world.get::<Attached3D>(e).copied().filter(|l| l.offset == new) else {
                    continue;
                };
                let Some(parent) = world.get::<Transform3D>(link.to).copied() else {
                    continue;
                };
                let between = Transform3D {
                    position: old.position.lerp(new.position, alpha),
                    rotation: old.rotation.slerp(new.rotation, alpha),
                    scale: old.scale.lerp(new.scale, alpha),
                };
                let now = compose3d(&parent, &between);
                let Some(t) = world.get_mut::<Transform3D>(e).filter(|t| **t != now) else {
                    continue;
                };
                drawn.push(Drawn {
                    entity: e,
                    stepped: *t,
                    drawn: now,
                });
                *t = now;
                crate::hierarchy::draw_children_at(world, e, now, drawn);
            }
        });
    });
}

/// Brings `plays` (by node path) up to date with what the scene's entities
/// play; writes only what is new, and nothing but numbers while a clip runs.
pub(super) fn record_plays(
    world: &World,
    plays: &mut std::collections::BTreeMap<String, SavedPlay>,
    entries: &[Entry],
) {
    for e in entries.iter().map(|e| e.entity) {
        let Some(clips) = world.get::<GltfAnimation>(e) else {
            continue;
        };
        let (Some(p), Some(_)) = (clips.play, clips.now) else {
            continue;
        };
        let path = world.get::<super::GltfNode>(e).map_or("", |n| &n.path);
        let name = &clips.infos[p.clip as usize].name;
        match plays.get_mut(path) {
            Some(saved) => {
                if saved.clip != *name {
                    saved.clip.clone_from(name);
                }
                saved.time = p.time;
                saved.speed = clips.speed;
                saved.looping = p.looping;
                saved.backwards = p.backwards;
                saved.running = p.running;
                saved.finished = p.finished;
            }
            None => {
                if let Some(play) = clips.saved() {
                    plays.insert(path.to_string(), play);
                }
            }
        }
    }
}
