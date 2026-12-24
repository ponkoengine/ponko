//! What a screen shows that is faster or slower than the simulation, in a run
//! without a window (`Game::headless_frame_rate`): how many frames there are,
//! what is drawn between two ticks, and that the simulation doesn't notice.
use ponko::d2;
use ponko::prelude::*;

#[derive(Component)]
struct Hero;

/// Where frames saw the hero, on the screen.
#[derive(Default)]
struct Seen(Vec<f32>);

// ANCHOR: shake
/// The longest way, in pixels, that the hero jumps on the screen from one
/// frame to the next while the camera goes along.
fn shake(game: Game) -> f32 {
    let world = game
        .headless_frame_rate(144.0) // the frames of a 144 Hz screen
        .setup(|ctx: &mut Ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.world.spawn((Hero, d2::Transform::default(), SmoothMotion));
        })
        .sim_system(|ctx: &mut Ctx| {
            let step = 240.0 * ctx.time.sim_dt();
            for (t, _) in ctx.world.query::<(&mut d2::Transform, &Hero)>().iter() {
                t.position.x += step;
            }
        })
        .add(Phase::Draw, |ctx: &mut Ctx| {
            let at = ctx
                .world
                .query::<(&d2::Transform, &Hero)>()
                .iter()
                .next()
                .unwrap()
                .0
                .position;
            let on_screen = ctx.camera.world_to_screen(at).x;
            ctx.world.resource_mut::<Seen>().0.push(on_screen);
        })
        .run_headless(120);
    let seen = &world.resource::<Seen>().0[10..]; // it has begun to move
    seen.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

fn follow(ctx: &mut Ctx) {
    let hero = ctx
        .world
        .query::<(&d2::Transform, &Hero)>()
        .iter()
        .next()
        .unwrap()
        .0
        .position;
    ctx.camera.look_at(hero);
}

#[test]
fn the_camera_does_not_shake_on_a_144_hz_screen() {
    // In a frame system, the camera sees the hero where it is drawn.
    let smooth = shake(Game::new("Smooth", 1280, 720).system(follow));
    assert!(smooth < 0.01, "the hero jumps by {smooth} pixels");
}

#[test]
fn a_camera_moved_in_ticks_shakes() {
    // In a simulation system, it stands still for two or three frames.
    let shaking = shake(Game::new("Shaking", 1280, 720).sim_system(follow));
    assert!(shaking > 1.0, "the hero jumps by {shaking} pixels only");
}
// ANCHOR_END: shake

/// What one run saw and left.
struct Run {
    frames: usize,
    /// How far the box moved on in each frame.
    steps: Vec<f32>,
    /// Where it is after the last tick.
    end: f32,
    ticks: u64,
}

struct Ticks(u64);

/// A box that slides `run` ticks long at `rate` frames a second, or a frame a tick.
fn slide(rate: Option<f64>) -> Run {
    let mut game = Game::new("Slide", 320, 180).headless_frames(true);
    if let Some(rate) = rate {
        game = game.headless_frame_rate(rate);
    }
    let mut world = game
        .setup(|ctx: &mut Ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.world.insert_resource(Ticks(0));
            ctx.world.spawn((Hero, d2::Transform::default(), SmoothMotion));
        })
        .sim_system(|ctx: &mut Ctx| {
            ctx.world.resource_mut::<Ticks>().0 += 1;
            for (t, _) in ctx.world.query::<(&mut d2::Transform, &Hero)>().iter() {
                t.position.x += 4.0;
            }
        })
        .system(|ctx: &mut Ctx| {
            let x = ctx
                .world
                .query::<(&d2::Transform, &Hero)>()
                .iter()
                .next()
                .unwrap()
                .0
                .position
                .x;
            ctx.world.resource_mut::<Seen>().0.push(x);
        })
        .run_headless(120);
    let end = world
        .query::<(&d2::Transform, &Hero)>()
        .iter()
        .next()
        .unwrap()
        .0
        .position
        .x;
    let seen = &world.resource::<Seen>().0;
    Run {
        frames: seen.len(),
        steps: seen.windows(2).map(|w| w[1] - w[0]).collect(),
        end,
        ticks: world.resource::<Ticks>().0,
    }
}

#[test]
fn the_run_has_the_frames_of_the_screen_and_the_ticks_asked_for() {
    // Two seconds of ticks.
    for (rate, frames) in [(30.0, 60), (60.0, 120), (144.0, 288), (240.0, 480)] {
        let run = slide(Some(rate));
        assert_eq!(run.ticks, 120, "at {rate} frames a second");
        assert!(run.frames.abs_diff(frames) <= 1, "{} frames at {rate}", run.frames);
    }
}

#[test]
fn what_moves_in_ticks_is_drawn_evenly_between_them() {
    let run = slide(Some(144.0));
    let even = 4.0 * 60.0 / 144.0;
    for (frame, step) in run.steps.iter().enumerate().skip(10) {
        assert!(
            (step - even).abs() < 0.01,
            "frame {frame} moved it by {step}, not {even}"
        );
    }
}

#[test]
fn the_simulation_ends_the_same_at_every_rate() {
    let plain = slide(None);
    for rate in [7.0, 30.0, 59.94, 60.0, 144.0, 1000.0] {
        let run = slide(Some(rate));
        assert_eq!(
            (run.end, run.ticks),
            (plain.end, plain.ticks),
            "at {rate} frames a second"
        );
    }
}

#[test]
fn a_pause_does_not_hold_the_run_up() {
    let world = Game::new("Paused", 1, 1)
        .headless_frame_rate(144.0)
        .setup(|ctx: &mut Ctx| ctx.time.pause())
        .run_headless(10);
    drop(world);
}

#[test]
#[should_panic(expected = "at least 4")]
fn a_rate_slower_than_a_frame_may_last_is_refused() {
    let _ = Game::new("Slow", 1, 1).headless_frame_rate(1.0);
}

#[cfg(feature = "physics")]
#[test]
fn a_body_is_drawn_between_its_steps() {
    let world = Game::new("Body", 320, 180)
        .physics(Vec2::ZERO)
        .headless_frame_rate(144.0)
        .setup(|ctx: &mut Ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.world.spawn((
                Hero,
                d2::Transform::default(),
                d2::RigidBody::dynamic(),
                d2::Collider::circle(8.0),
                d2::Velocity::linear(vec2(240.0, 0.0)),
            ));
        })
        .add(Phase::Draw, |ctx: &mut Ctx| {
            let x = ctx
                .world
                .query::<(&d2::Transform, &Hero)>()
                .iter()
                .next()
                .unwrap()
                .0
                .position
                .x;
            ctx.world.resource_mut::<Seen>().0.push(x);
        })
        .run_headless(60);
    let seen = &world.resource::<Seen>().0;
    let even = 240.0 / 144.0;
    for (frame, w) in seen.windows(2).enumerate().skip(10) {
        let step = w[1] - w[0];
        assert!(
            (step - even).abs() < 0.05,
            "frame {frame} moved it by {step}, not {even}"
        );
    }
}
