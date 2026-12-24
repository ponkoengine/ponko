//! What `src/three/animator.rs` in `crates/ponko_render` leaves to the engine.

#[cfg(test)]
use super::{AnimationClip, Skeleton};
#[cfg(test)]
use crate::anim::graph::{AnimationParameter, AnimationTransition, StateId};
#[cfg(test)]
use glam::Vec2;
#[allow(unused_imports)]
pub use ponko_render::three::animator::*;
#[cfg(test)]
use std::sync::Arc;

pub(crate) mod character;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::AnimationTrack;
    use crate::anim::Interpolation;
    use crate::anim::JointAnimation;
    use crate::anim::SkeletonJoint;
    use glam::Vec4;
    /// A graph that must be valid, with plain indices for brevity.
    fn graph(
        parameters: Vec<AnimationParameter>,
        states: Vec<AnimationState>,
        transitions: Vec<AnimationTransition>,
        initial: usize,
    ) -> Arc<AnimationGraph> {
        AnimationGraph::new(parameters, states, transitions, StateId(initial)).expect("a valid graph")
    }
    fn skeleton() -> Skeleton {
        Skeleton::new(vec![SkeletonJoint::new("root", None)])
    }
    fn clip(s: &Skeleton, x: f32) -> AnimationClip {
        AnimationClip::new(
            "pose",
            s,
            vec![JointAnimation::new(0, "root").with_translation(AnimationTrack::new(
                vec![0., 1.],
                vec![Vec4::new(x, 0., 0., 0.); 2],
                Interpolation::Linear,
            ))],
        )
    }
    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }
    #[test]
    fn automatic_updates_run_without_a_renderer_and_manual_animators_are_skipped() {
        let mut ctx = crate::ctx::Ctx::new(0.25, Vec2::ONE);
        let s = skeleton();
        let c = clip(&s, 3.);
        let graph = graph(vec![], vec![AnimationState::new(Motion::Clip(c))], vec![], 0);
        let automatic = ctx.world.spawn((Animator::new(graph.clone()), s.clone()));
        let mut manual = Animator::new(graph);
        manual.manual = true;
        let manual = ctx.world.spawn((manual, s));
        ctx.update_animators();
        near(ctx.world.get::<Skeleton>(automatic).unwrap().pose[0].position.x, 3.);
        near(ctx.world.get::<Skeleton>(manual).unwrap().pose[0].position.x, 0.);
    }
}
