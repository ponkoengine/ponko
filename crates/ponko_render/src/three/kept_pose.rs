//! A character's pose as it was at one moment, kept to ask for a few of its
//! joints later: where its head is when a shot comes by.

use std::sync::Arc;

use glam::Mat4;

use super::animator::later;
use super::pose::{Joints, Op, Outgoing, Playing, Reference, Want, evaluate, far, plays};
use super::skin::max_scale;
use super::{Skeleton, Transform3D};

/// Copied from a [`Skeleton`] with [`keep`](Self::keep). Keeping one costs
/// nearly nothing: joints are only worked out when they are asked for, and
/// only those.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct KeptPose {
    joints: Option<Joints>,
    /// The pose itself where the game (or a ragdoll) posed it by hand.
    by_hand: Option<Vec<Transform3D>>,
    spare: Vec<Transform3D>,
    /// What plays, copied: the animator goes on with its own.
    ops: Vec<Op>,
}

impl KeptPose {
    /// Keeps the pose `skeleton` has `seconds` from now, if what plays goes
    /// on playing.
    pub fn keep(&mut self, skeleton: &Skeleton, seconds: f32) {
        let pose = &skeleton.pose;
        let joints = pose.shared_joints();
        if self.joints.as_ref().is_none_or(|own| !Arc::ptr_eq(own, joints)) {
            self.joints = Some(joints.clone());
        }
        let mut own = self.by_hand.take().unwrap_or_else(|| std::mem::take(&mut self.spare));
        if let Some(posed) = pose.by_hand() {
            own.clear();
            own.extend_from_slice(posed);
            self.by_hand = Some(own);
            return;
        }
        self.spare = own;
        copy(pose.ops(), &mut self.ops);
        for op in &mut self.ops {
            if let Op::Play(playing) = op
                && seconds > 0.0
                && let Some(p) = Arc::get_mut(playing)
            {
                p.time = later(&p.graph, &p.parameters, p.state, p.time, seconds);
                if let Some((Outgoing::State(state, time), _)) = &mut p.fade {
                    *time = later(&p.graph, &p.parameters, *state, *time, seconds);
                }
            }
        }
    }

    /// The joints of the skeleton it was last kept from.
    pub fn joints(&self) -> Option<&Joints> {
        self.joints.as_ref()
    }

    /// A number for what plays: as long as it stays, so does
    /// [`far`](Self::far). `None` for a pose made by hand.
    pub fn plays(&self) -> Option<u64> {
        if self.by_hand.is_some() { None } else { plays(&self.ops) }
    }

    /// How far from the entity each joint can get, and how much it can be
    /// scaled, whatever the clips that play do.
    pub fn far(&self) -> Vec<(f32, f32)> {
        let Some(joints) = &self.joints else { return Vec::new() };
        if self.by_hand.is_none() {
            let far = far(&self.ops, joints);
            if !far.is_empty() {
                return far;
            }
        }
        // It holds still.
        let (all, mut matrices) = ((0..joints.len()).collect::<Vec<_>>(), Vec::new());
        self.matrices(&all, &mut matrices);
        let far = |m: &Mat4| (m.w_axis.truncate().length(), max_scale(*m));
        matrices.iter().map(far).collect()
    }

    /// The matrices, in the entity's space, of the joints in `chain`: in
    /// rising order, with every joint one of them hangs from.
    pub fn matrices(&self, chain: &[usize], out: &mut Vec<Mat4>) {
        out.clear();
        let Some(joints) = &self.joints else { return };
        let mut put = |local: &[Transform3D]| {
            for (i, &j) in chain.iter().enumerate() {
                let (Some(joint), Some(local)) = (joints.get(j), local.get(j)) else {
                    out.push(Mat4::ZERO);
                    continue;
                };
                let above = joint.parent.and_then(|p| chain[..i].binary_search(&p).ok());
                let above = above.map_or(Mat4::IDENTITY, |at| out[at]);
                out.push(above * local.matrix());
            }
        };
        match &self.by_hand {
            Some(posed) => put(posed),
            None => evaluate(&self.ops, joints, Want::Only(chain), |s| put(&s.joints)),
        }
    }
}

/// Copies `from` into `to`, with a [`Playing`] of its own for each: an
/// animator writes into its last one as long as nobody else holds it.
fn copy(from: &[Op], to: &mut Vec<Op>) {
    to.truncate(from.len());
    for (i, op) in from.iter().enumerate() {
        match (to.get_mut(i), op) {
            (Some(Op::Play(own)), Op::Play(p)) => fill(own, p),
            (
                Some(Op::Layer {
                    weight,
                    mode,
                    mask,
                    reference: Reference::Start(own),
                }),
                Op::Layer {
                    weight: w,
                    mode: m,
                    mask: over,
                    reference: Reference::Start(p),
                },
            ) => {
                (*weight, *mode) = (*w, *m);
                mask.clone_from(over);
                fill(own, p);
            }
            (Some(own), op) => *own = fresh(op),
            (None, op) => to.push(fresh(op)),
        }
    }
}

fn fresh(op: &Op) -> Op {
    let own = |p: &Arc<Playing>| Arc::new(Playing::clone(p));
    match op {
        Op::Play(p) => Op::Play(own(p)),
        Op::Layer {
            weight,
            mode,
            mask,
            reference: Reference::Start(p),
        } => Op::Layer {
            weight: *weight,
            mode: *mode,
            mask: mask.clone(),
            reference: Reference::Start(own(p)),
        },
        other => other.clone(),
    }
}

fn fill(own: &mut Arc<Playing>, p: &Playing) {
    let Some(own) = Arc::get_mut(own) else {
        *own = Arc::new(p.clone());
        return;
    };
    if !Arc::ptr_eq(&own.graph, &p.graph) {
        own.graph = p.graph.clone();
    }
    (own.state, own.time) = (p.state, p.time);
    own.parameters.clone_from(&p.parameters);
    own.fade.clone_from(&p.fade);
}
