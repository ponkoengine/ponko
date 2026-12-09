//! The glob imports the guide recommends bring each name once
//! (`book/src/naming.md`, "Names that two globs would both bring").
//!
//! Two glob imports that bring different items under one name make that
//! name an error at its first use (E0659). A game that wrote
//! `use ponko::prelude::*; use ponko::ai::*;` could not say `Key::Space`
//! while `ai` had a `Key` of its own. rustc's `ambiguous_glob_reexports`
//! lint finds such a pair without a use: it fires when two `pub use ...::*`
//! in one module bring different items under one name. It stays quiet when
//! both bring the same item, as the prelude's re-exports of the topic
//! modules' items do. The lint is denied here, so each module below compiles
//! only while its globs bring each name once:
//!
//! - the prelude with a dimension module (`d2` or `d3`) and one topic
//!   module, the import the guide starts every game with;
//! - every two topic modules, for a game that globs several.
//!
//! The pairs naming.md keeps on purpose are left out by name: the first
//! rules of `pair!` and `with_dimension!`. A new clash fails to compile here,
//! naming the item and both modules. Rename one of the two. If the pair is
//! rarely imported together, add it to those rules instead, and to naming.md
//! with the reason.
#![deny(ambiguous_glob_reexports)]
#![allow(unused_imports)]

/// A module named `$b` (inside one named `$a`) that globs `ponko::$a` and
/// `ponko::$b`. The first rules are the pairs naming.md keeps.
macro_rules! pair {
    // A utility score's response curve, a 2D keyframe's easing.
    (ai, skeleton2d) => {};
    // 3D and 2D skeletons.
    (anim, skeleton2d) => {};
    // When a music change happens, how finely a replicated number is sent.
    (audio, net) => {};
    // `MAX_PLAYERS`: local players (one per gamepad), players in a network
    // session.
    (input, net) => {};
    ($a:ident, $b:ident) => {
        pub mod $b {
            pub use ponko::$a::*;
            pub use ponko::$b::*;
        }
    };
}

/// Every pair of the listed modules, each in one order.
macro_rules! pairs {
    () => {};
    ($first:ident $(, $rest:ident)*) => {
        pub mod $first {
            $(pair!($first, $rest);)*
        }
        pairs!($($rest),*);
    };
}

/// `$module` paired with each of `$others`, in that order.
// Used only with the `3d` and physics features.
#[allow(unused_macros)]
macro_rules! against {
    ($module:ident; $($others:ident),*) => {
        pub mod $module {
            $(pair!($module, $others);)*
        }
    };
}

/// The prelude, the dimension module `$d` and one of `$topics` at a time.
macro_rules! with_dimension {
    (@one $d:ident, ecs_core) => {
        // The physics `QueryFilter` of `d2` and `d3` and the ECS one.
        // `ecs_core` is for extending the ECS; the prelude holds the ECS a
        // game uses. So `ecs_core` is checked with the prelude only.
        pub mod ecs_core {
            pub use ponko::ecs_core::*;
            pub use ponko::prelude::*;
        }
    };
    (@one $d:ident, $topic:ident) => {
        pub mod $topic {
            pub use ponko::$d::*;
            pub use ponko::$topic::*;
            pub use ponko::prelude::*;
        }
    };
    ($d:ident; $($topic:ident),*) => {
        pub mod $d {
            $(with_dimension!(@one $d, $topic);)*
        }
    };
}

/// Calls `$macro!` with `$head` followed by the topic modules of every
/// build: each root module of `ponko` except the prelude, the dimension
/// modules and those behind a feature (naming.md's table).
macro_rules! with_topics {
    ($macro:ident! ($($head:tt)*)) => {
        $macro!(
            $($head)*
            access, actions, ai, anim, aseprite, assets, attach, audio, camera, color, console, crash, debug,
            diagnostics, ecs_core, error, events, flow, game, gfx, handle, hierarchy, input, inventory, locale,
            math, mods, nav, net, particles, perf, random, reflect, render, scenario, schedule, server, sheet,
            skeleton2d, spatial, state, storage, streaming, system_view, systems, text, texture, tilemap, ui,
            window
        );
    };
}

pub mod topic_pairs {
    with_topics!(pairs!());
}

/// The topic modules of the `3d` feature, with each other and with the rest.
#[cfg(feature = "3d")]
pub mod topic_pairs_3d {
    pairs!(origin, terrain, water);
    pub mod with_every_topic {
        with_topics!(against!(origin;));
        with_topics!(against!(terrain;));
        with_topics!(against!(water;));
    }
}

/// `collision`, with the physics features.
#[cfg(any(feature = "physics", feature = "physics3d"))]
pub mod topic_pairs_physics {
    with_topics!(against!(collision;));
    #[cfg(feature = "3d")]
    pub mod with_3d {
        against!(collision; origin, terrain, water);
    }
}

pub mod prelude_2d {
    with_topics!(with_dimension!(d2;));
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub mod physics {
        with_dimension!(d2; collision);
    }
}

#[cfg(feature = "3d")]
pub mod prelude_3d {
    with_topics!(with_dimension!(d3;));
    pub mod features {
        with_dimension!(d3; origin, terrain, water);
    }
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub mod physics {
        with_dimension!(d3; collision);
    }
}

/// The names the 0.3.0 renames freed, used under the globs where they
/// clashed.
#[test]
fn the_renamed_names_resolve_under_the_globs_that_clashed() {
    use ponko::ai::*;
    use ponko::prelude::*;
    use ponko::skeleton2d::*;
    use ponko::text::*;
    // `Key` is the keyboard's alone; the blackboard's key and the 2D
    // skeleton's keyframe have their own names.
    let jump = Key::Space;
    const ALERT: BlackboardKey = BlackboardKey::new("alert");
    let up = Keyframe::new(0.5, 1.0f32);
    assert_eq!(jump, ponko::input::Key::Space);
    assert_eq!(ALERT.name(), "alert");
    assert_eq!(up.time, 0.5);
    // One alignment enum, which the UI takes.
    let paint = ponko::ui::UiPaint {
        align: TextAlign::End,
        ..Default::default()
    };
    assert_eq!(paint.align, TextAlign::End);
}

#[cfg(feature = "physics3d")]
#[test]
fn joint_is_the_physics_joint_and_skeleton_joint_the_animation_one() {
    use ponko::anim::*;
    use ponko::d3::*;
    use ponko::prelude::*;
    use ponko::text::*;
    let skeleton = Skeleton::new(vec![SkeletonJoint::new("hip", None)]);
    assert_eq!(skeleton.find("hip"), Some(0));
    let mut world = World::new();
    let (a, b) = (
        world.spawn((Transform::default(),)),
        world.spawn((Transform::default(),)),
    );
    let hinge: Joint = Joint::revolute(a, b);
    world.spawn((hinge,));
    // 3D text takes the same alignment enum as the UI.
    let sign = Text {
        align: TextAlign::Start,
        ..Text::new("OPEN")
    };
    assert_eq!(sign.align, TextAlign::Start);
}
