//! The crowd examples headless (the game side of crowds: no window or
//! GPU): the plaza's 10,000 people are made as one crowd, and every two
//! seconds an update hands the crowd the next section cheering; the
//! meadow's five kinds of animals, rigs built in code, graze untouched
//! but for colour changes in place while the birds are updated every
//! frame. Then the API of a character's tint and custom value.
#![cfg(feature = "3d")]

#[path = "../examples/crowd.rs"]
#[allow(dead_code)]
mod example;

#[path = "../examples/crowd_animals.rs"]
#[allow(dead_code)]
mod animals;

#[test]
fn the_crowd_example_makes_its_crowd_and_cheers_section_by_section() {
    let world = example::game().run_headless(5 * 60);
    let plaza = world.resource::<example::Plaza>();
    assert_eq!(plaza.people.len(), example::PEOPLE);
    // Five seconds: sections changed at 2 s and 4 s.
    assert_eq!(plaza.updates, 2, "two updates took");
    assert_eq!(plaza.section, 2);
    let cheering = plaza.people.iter().filter(|p| p.clip == 1).count();
    assert_eq!(cheering, example::PEOPLE / 5, "one section of five cheers");
}

#[test]
fn the_animal_example_makes_a_crowd_per_kind_and_only_updates_the_birds() {
    let world = animals::game().run_headless(5 * 60);
    let meadow = world.resource::<animals::Meadow>();
    let names: Vec<&str> = meadow.herds.iter().map(|h| h.kind.name).collect();
    assert_eq!(names, ["sheep", "cow", "deer", "crow", "gull"]);
    for herd in &meadow.herds {
        assert_eq!(herd.members.len(), herd.kind.count, "{}", herd.kind.name);
    }
    // Two kinds of birds, updated on each of 300 frames.
    assert_eq!(meadow.updates, 2 * 300);
    // Three kinds of grazers recoloured in place at 2 s and 4 s.
    assert_eq!(meadow.recolors, 3 * 2);
    // The birds moved: none is where it started.
    let crows = &meadow.herds[3];
    assert!(crows.members.iter().all(|b| b.transform.w_axis.y > 10.0), "in the air");
}

mod looks {
    use ponko::anim::{AnimationClip, Skeleton, SkeletonJoint};
    use ponko::prelude::*;
    use ponko::render::{Crowd, CrowdAnimation, CrowdInstance, CrowdLevel, CrowdOptions, MeshData};

    /// A crowd of `n` one-joint cubes in a row, character `i` with custom value `(i, 0, 0, 0)`.
    fn row(ctx: &mut Ctx, n: usize) -> Crowd {
        let skeleton = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
        let mut cube = MeshData::cube(1.0);
        cube.joints = vec![[0; 4]; cube.positions.len()];
        cube.weights = vec![[1.0, 0.0, 0.0, 0.0]; cube.positions.len()];
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_skinned_mesh(&cube, material, &skeleton);
        let idle = AnimationClip::new("idle", &skeleton, vec![]);
        let animation = CrowdAnimation::bake(&skeleton, &[idle.into()], 30.0);
        let people: Vec<CrowdInstance> = (0..n)
            .map(|i| {
                CrowdInstance::new(Mat4::from_translation(vec3(i as f32, 0.0, 0.0)))
                    .with_custom(vec4(i as f32, 0.0, 0.0, 0.0))
            })
            .collect();
        let levels = [CrowdLevel::new(mesh, 0.0, f32::INFINITY)];
        ctx.gfx
            .create_crowd(&animation, &levels, &people, CrowdOptions::default())
    }

    #[test]
    fn custom_values_are_set_at_spawn_and_changed_by_run() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let c = row(ctx, 5);
            assert_eq!(ctx.gfx.crowd_custom(c, 3), Some(vec4(3.0, 0.0, 0.0, 0.0)), "as spawned");
            assert!(ctx.gfx.set_crowd_custom(c, 1, &[Vec4::ONE, Vec4::splat(2.0)]));
            let now: Vec<Vec4> = (0..5).map(|i| ctx.gfx.crowd_custom(c, i).unwrap()).collect();
            assert_eq!(
                now,
                [
                    vec4(0.0, 0.0, 0.0, 0.0),
                    Vec4::ONE,
                    Vec4::splat(2.0),
                    vec4(3.0, 0.0, 0.0, 0.0),
                    vec4(4.0, 0.0, 0.0, 0.0)
                ],
                "only the run changed"
            );
            assert!(ctx.gfx.set_crowd_colors(c, 4, &[Color::rgb(1.0, 0.0, 0.0)]));
            assert_eq!(
                ctx.gfx.crowd_custom(c, 4),
                Some(vec4(4.0, 0.0, 0.0, 0.0)),
                "a tint leaves the value"
            );
            assert!(ctx.gfx.set_crowd_custom(c, 5, &[]), "an empty run at the end is fine");
            assert_eq!(ctx.gfx.crowd_custom(c, 5), None, "past the characters");
            // An update brings its own values (zero where it gives none).
            assert!(ctx.gfx.update_crowd(c, &[CrowdInstance::new(Mat4::IDENTITY)]));
            assert_eq!(ctx.gfx.crowd_custom(c, 0), Some(Vec4::ZERO));
            assert_eq!(ctx.gfx.crowd_custom(c, 1), None);
            ctx.free(c);
            assert!(!ctx.gfx.set_crowd_custom(c, 0, &[Vec4::ONE]), "a freed crowd");
            assert!(!ctx.gfx.set_crowd_colors(c, 0, &[Color::WHITE]));
            assert_eq!(ctx.gfx.crowd_custom(c, 0), None);
        });
    }

    #[test]
    #[should_panic(expected = "set_crowd_custom: first 4 + 2 values is past the crowd's 5 characters")]
    fn custom_values_past_the_characters_panic() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let c = row(ctx, 5);
            ctx.gfx.set_crowd_custom(c, 4, &[Vec4::ONE, Vec4::ONE]);
        });
    }

    #[test]
    #[should_panic(expected = "set_crowd_colors: first 6 + 0 values is past the crowd's 5 characters")]
    fn colors_past_the_characters_panic() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let c = row(ctx, 5);
            ctx.gfx.set_crowd_colors(c, 6, &[]);
        });
    }

    #[test]
    #[should_panic(expected = "set_crowd_custom: values must be finite")]
    fn custom_values_must_be_finite() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let c = row(ctx, 2);
            ctx.gfx.set_crowd_custom(c, 0, &[vec4(f32::NAN, 0.0, 0.0, 0.0)]);
        });
    }

    #[test]
    fn a_character_with_a_value_that_is_not_finite_is_rejected_and_the_crowd_keeps_its_own() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let c = row(ctx, 2);
            let bad = [CrowdInstance::new(Mat4::IDENTITY).with_custom(Vec4::splat(f32::INFINITY))];
            let err = ctx.gfx.try_update_crowd(c, &bad).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Invalid);
            assert!(
                err.to_string().contains("character 0's custom value must be finite"),
                "{err}"
            );
            assert_eq!(ctx.gfx.crowd_custom(c, 1), Some(vec4(1.0, 0.0, 0.0, 0.0)));
        });
    }
}
