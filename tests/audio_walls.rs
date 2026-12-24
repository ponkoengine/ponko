//! Walls, doors and rooms as they are heard: rendered into memory and
//! measured, never played.
#![cfg(all(feature = "audio", feature = "physics3d", feature = "physics"))]

use ponko::audio::{Echo, SoundHeard, SoundRoom};
use ponko::prelude::*;

const RATE: u32 = 48_000;

/// What was heard: every sample of the mix.
#[derive(Default)]
struct Tape(Vec<[f32; 2]>);

/// White noise: every pitch as loud as the others.
fn noise(ctx: &mut Ctx) -> Sound {
    let mut n = 1u32;
    let samples: Vec<f32> = (0..RATE * 2)
        .map(|_| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (n >> 8) as f32 / (1 << 24) as f32 * 0.6 - 0.3
        })
        .collect();
    ctx.audio.create(RATE, &samples)
}

/// Loudness, and that of what is above about 2 kHz, in dB.
fn loudness(mix: &[[f32; 2]]) -> (f32, f32) {
    let (mut all, mut high) = (0.0f64, 0.0f64);
    for side in 0..2 {
        let (mut low, share) = (
            [0.0f32; 2],
            1.0 - (-std::f32::consts::TAU * 2_000.0 / RATE as f32).exp(),
        );
        for frame in mix {
            let mut left = frame[side];
            all += f64::from(left * left);
            for low in &mut low {
                *low += (left - *low) * share;
                left -= *low;
            }
            high += f64::from(left * left);
        }
    }
    let db = |sum: f64| 10.0 * (sum / mix.len().max(1) as f64 + 1e-12).log10() as f32;
    (db(all), db(high))
}

fn game() -> Game {
    Game::new("walls", 1, 1)
        .headless_frames(true)
        .physics(Vec2::ZERO)
        .physics3d(Vec3::ZERO)
        .fixed_hz(60)
        .system(|ctx: &mut Ctx| {
            let heard = ctx.audio.render_offline(1.0 / 60.0);
            ctx.world.resource_mut::<Tape>().0.extend(heard);
        })
}

fn cube(ctx: &mut Ctx, at: Vec3, size: Vec3) -> Entity {
    let place = d3::Transform {
        scale: size,
        ..d3::Transform::at(at)
    };
    ctx.world
        .spawn((place, d3::RigidBody::fixed(), d3::Collider::cuboid(Vec3::ONE)))
}

/// Two rooms of 4 x 2.6 x 5 m beside each other along x, a wall of 20 cm
/// between them, and in it a door that is shut. Gives the door's leaf.
fn two_rooms(ctx: &mut Ctx) -> Entity {
    for (at, size) in [
        (vec3(0.0, -0.1, 0.0), vec3(9.0, 0.2, 5.4)),
        (vec3(0.0, 2.7, 0.0), vec3(9.0, 0.2, 5.4)),
        (vec3(-4.3, 1.3, 0.0), vec3(0.2, 2.6, 5.4)),
        (vec3(4.3, 1.3, 0.0), vec3(0.2, 2.6, 5.4)),
        (vec3(0.0, 1.3, -2.6), vec3(9.0, 2.6, 0.2)),
        (vec3(0.0, 1.3, 2.6), vec3(9.0, 2.6, 0.2)),
        (vec3(0.0, 1.3, -1.475), vec3(0.2, 2.6, 2.05)),
        (vec3(0.0, 1.3, 1.475), vec3(0.2, 2.6, 2.05)),
        (vec3(0.0, 2.35, 0.0), vec3(0.2, 0.5, 0.9)),
    ] {
        cube(ctx, at, size);
    }
    let leaf = cube(ctx, vec3(0.0, 1.05, 0.0), vec3(0.045, 2.1, 0.9));
    ctx.world.insert(leaf, d3::RigidBody::kinematic());
    leaf
}

/// How far the door is open, in degrees.
#[derive(Default)]
struct Door {
    leaf: Option<Entity>,
    open: f32,
    /// In degrees a second.
    speed: f32,
}

fn swing(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    let door = ctx.world.resource_mut::<Door>();
    door.open = (door.open + door.speed * dt).clamp(0.0, 95.0);
    let (Some(leaf), turn) = (door.leaf, Quat::from_rotation_y(door.open.to_radians())) else {
        return;
    };
    // About its hinge.
    let hinge = vec3(0.0, 1.05, -0.45);
    let place = ctx.world.get_mut::<d3::Transform>(leaf).unwrap();
    (place.position, place.rotation) = (hinge + turn * vec3(0.0, 0.0, 0.45), turn);
}

fn ears(ctx: &mut Ctx, at: Vec3) {
    ctx.audio.set_listener(Some(d3::AudioListener {
        position: at,
        rotation: Quat::IDENTITY,
    }));
}

/// The noise for good, at a place.
fn source(ctx: &mut Ctx, at: Vec3) -> Entity {
    let sound = noise(ctx);
    let settings = d3::AudioSettings::default()
        .with_sound(SoundParams::default().with_looping(true))
        .with_min_distance(1.0)
        .with_max_distance(60.0);
    ctx.world
        .spawn((d3::Transform::at(at), d3::AudioSource::new(sound, settings)))
}

fn heard(ctx: &Ctx, source: Entity) -> SoundHeard {
    let playing = ctx.world.get::<d3::AudioSource>(source).unwrap().playing().unwrap();
    ctx.audio.heard(playing).unwrap()
}

/// The biggest step from one sample to the next beyond what is usual there.
fn click(mix: &[[f32; 2]]) -> f32 {
    let steps: Vec<f32> = mix.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).collect();
    let mut worst = 0.0f32;
    for part in steps.chunks(256).collect::<Vec<_>>().windows(3) {
        let most = |s: &[f32]| s.iter().copied().fold(0.0, f32::max);
        worst = worst.max(most(part[1]) / most(part[0]).max(most(part[2])).max(1e-4));
    }
    worst
}

#[test]
fn a_door_muffles_what_is_behind_it_and_lets_it_through_as_it_opens() {
    #[derive(Default)]
    struct Said(Vec<(f32, SoundHeard)>, Option<Entity>);
    let world = game()
        .sim_system(swing)
        .system(|ctx: &mut Ctx| {
            let frame = ctx.time.frame();
            // One second to settle, two to open the door, one more.
            if frame == 60 {
                ctx.world.resource_mut::<Door>().speed = 45.0;
            }
            let source = ctx.world.resource::<Said>().1.unwrap();
            if frame > 1 {
                let now = heard(ctx, source);
                let open = ctx.world.resource::<Door>().open;
                ctx.world.resource_mut::<Said>().0.push((open, now));
            }
        })
        .run_headless_with(300, |ctx| {
            ctx.audio.open_offline(RATE);
            ctx.audio.set_rooms(0.0);
            let leaf = Some(two_rooms(ctx));
            ears(ctx, vec3(-2.0, 1.6, 1.5));
            let source = source(ctx, vec3(2.0, 1.0, 1.5));
            ctx.world.insert_resource(Door {
                leaf,
                ..Door::default()
            });
            ctx.world.insert_resource(Said(Vec::new(), Some(source)));
            ctx.world.insert_resource(Tape::default());
        });
    let tape = &world.resource::<Tape>().0;
    let part = |from: f32, to: f32| &tape[(from * RATE as f32) as usize..(to * RATE as f32) as usize];
    let (shut, open) = (loudness(part(0.4, 1.0)), loudness(part(4.0, 5.0)));
    let said = &world.resource::<Said>().0;
    println!("shut {shut:?} dB, open {open:?} dB (all, above 2 kHz)");
    for (open, heard) in said.iter().step_by(12) {
        println!(
            "{open:5.1} deg: {:.3} up to {:5.0} Hz, pan {:.2}",
            heard.through, heard.low_pass_hz, heard.pan
        );
    }
    println!("click {:.2}", click(part(0.5, 5.0)));
    assert!(open.0 - shut.0 > 8.0, "a door is heard: {shut:?} {open:?}");
    assert!(open.1 - shut.1 > 20.0, "high notes most: {shut:?} {open:?}");
    // No step while it opens: from frame to frame less than 2 dB.
    for pair in said.windows(2) {
        let step = pair[1].1.through / pair[0].1.through;
        assert!((0.85..1.25).contains(&step), "{pair:?}");
    }
    assert!(click(part(0.5, 5.0)) < 2.5);
    // Through the door it comes from where the door is, not through the wall.
    let (first, last) = (said[40].1, said.last().unwrap().1);
    assert!(last.through > 0.55 && last.low_pass_hz > 5_000.0, "{last:?}");
    assert!(first.through < 0.35, "{first:?}");
}

/// What is left of a clap at the listener's own place: how loud its echo is
/// against it, and how long until that is 30 dB quieter.
fn clap(room: impl Fn(&mut Ctx) + 'static) -> (f32, f32) {
    #[derive(Default)]
    struct Told(RoomEchoNow);
    type RoomEchoNow = (f32, f32);
    let world = game()
        .system(|ctx: &mut Ctx| {
            if ctx.time.frame() == 90 {
                let burst: Vec<f32> = (0..RATE / 100)
                    .map(|i| if i * 7919 % 13 < 6 { 0.8 } else { -0.8 })
                    .collect();
                let burst = ctx.audio.create(RATE, &burst);
                ctx.audio
                    .play_at(burst, vec3(0.0, 1.5, -0.5), d3::AudioSettings::default());
            }
            let echo = ctx.audio.room_echo();
            ctx.world.resource_mut::<Told>().0 = (echo.amount, echo.seconds);
        })
        .run_headless_with(330, move |ctx| {
            ctx.audio.open_offline(RATE);
            ctx.world.insert_resource(Tape::default());
            ctx.world.insert_resource(Told::default());
            ears(ctx, vec3(0.0, 1.5, 0.0));
            room(ctx);
        });
    let tape = &world.resource::<Tape>().0;
    // From 1.4 s on, in steps of 10 ms.
    let parts: Vec<f32> = tape[RATE as usize * 14 / 10..]
        .chunks(RATE as usize / 100)
        .map(|part| loudness(part).0)
        .collect();
    let at = parts.iter().position(|db| *db > -40.0).expect("the clap is heard");
    let direct = parts[at..at + 4].iter().copied().fold(-200.0, f32::max);
    let tail = &parts[at + 6..];
    let start = tail[..4].iter().copied().fold(-200.0, f32::max);
    let gone = tail.iter().rposition(|db| *db > start - 30.0).unwrap_or(0);
    println!(
        "  measured {:?}, echo {:.1} dB, 30 dB down after {:.2} s",
        world.resource::<Told>().0,
        start - direct,
        gone as f32 * 0.01
    );
    (start - direct, gone as f32 * 0.01)
}

/// A closed box around the ear, `size` inside.
fn closed(ctx: &mut Ctx, size: Vec3) {
    let mid = vec3(0.0, size.y / 2.0, 0.0);
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let mut at = mid;
            at[axis] += side * (size[axis] / 2.0 + 0.1);
            let mut wall = size + Vec3::splat(0.4);
            wall[axis] = 0.2;
            cube(ctx, at, wall);
        }
    }
}

#[test]
fn rooms_echo_as_they_are() {
    println!("bathroom");
    let bathroom = clap(|ctx| closed(ctx, vec3(2.5, 2.4, 2.0)));
    println!("bathroom, tiled");
    let tiles = clap(|ctx| {
        closed(ctx, vec3(2.5, 2.4, 2.0));
        let room = SoundRoom::new(vec3(2.5, 2.4, 2.0), Echo::Tiles);
        ctx.world.spawn((d3::Transform::at(vec3(0.0, 1.2, 0.0)), room));
    });
    println!("living room");
    let living = clap(|ctx| closed(ctx, vec3(6.0, 2.6, 5.0)));
    println!("hall");
    let hall = clap(|ctx| closed(ctx, vec3(14.0, 7.0, 18.0)));
    println!("outdoors");
    let outdoors = clap(|ctx| {
        cube(ctx, vec3(0.0, -0.5, 0.0), vec3(80.0, 1.0, 80.0));
    });
    assert!(
        hall.1 > living.1 * 1.5 && living.1 > bathroom.1,
        "larger is longer: {hall:?} {living:?} {bathroom:?}"
    );
    assert!(
        tiles.1 > bathroom.1 && tiles.0 > bathroom.0,
        "tiles ring: {tiles:?} {bathroom:?}"
    );
    assert!(
        outdoors.0 < hall.0 - 20.0,
        "nothing echoes outdoors: {outdoors:?} {hall:?}"
    );
}

#[test]
fn a_sound_behind_a_shut_door_begins_muffled() {
    let world = game()
        .system(|ctx: &mut Ctx| {
            if ctx.time.frame() == 30 {
                let sound = noise(ctx);
                let settings = d3::AudioSettings::default().with_sound(SoundParams::default().with_looping(true));
                ctx.audio.play_at(sound, vec3(2.0, 1.0, 1.5), settings);
            }
        })
        .run_headless_with(90, |ctx| {
            ctx.audio.open_offline(RATE);
            two_rooms(ctx);
            ears(ctx, vec3(-2.0, 1.6, 1.5));
            ctx.world.insert_resource(Tape::default());
        });
    let tape = &world.resource::<Tape>().0;
    let begin = tape
        .iter()
        .position(|[l, r]| l.abs().max(r.abs()) > 1e-4)
        .expect("it is heard");
    println!(
        "begins after {} ms",
        (begin as f32 - 0.5 * RATE as f32) * 1000.0 / RATE as f32
    );
    let ms = RATE as usize / 1000;
    let (first, later) = (
        loudness(&tape[begin..begin + 40 * ms]),
        loudness(&tape[begin + 500 * ms..begin + 900 * ms]),
    );
    println!("begins {first:?}, goes on {later:?}");
    assert!(
        first.0 < later.0 + 2.0 && first.1 < later.1 + 4.0,
        "{first:?} {later:?}"
    );
}

#[test]
fn a_level_file_needs_no_code_and_muffles_in_2d_too() {
    const LEVEL: &str = r#"{ "format": "ponko-world", "version": 1, "entities": [
        { "entity": 0, "components": { "Transform2D": { "position": [0.0, -200.0] }, "Collider": { "shape": { "Rect": { "size": [20.0, 350.0] } } } } },
        { "entity": 1, "components": { "Transform2D": { "position": [0.0, 200.0] }, "Collider": { "shape": { "Rect": { "size": [20.0, 350.0] } } } } },
        { "entity": 2, "components": { "Transform2D": { "position": [0.0, 0.0] }, "Collider": { "shape": { "Rect": { "size": [20.0, 50.0] } } } } },
        { "entity": 3, "components": { "Transform2D": { "position": [250.0, 200.0] }, "SoundRoom": { "size": [500.0, 800.0, 1.0], "echo": "Hall" } } },
        { "entity": 4, "components": { "Transform2D": { "position": [150.0, 60.0] } } }
    ] }"#;
    #[derive(Default)]
    struct Seen(Vec<(SoundHeard, f32)>);
    let world = game()
        .system(|ctx: &mut Ctx| {
            let frame = ctx.time.frame();
            let mut sources = ctx.world.query::<&d2::AudioSource>();
            let playing = sources.iter().next().and_then(|s| s.playing());
            drop(sources);
            if frame > 1 {
                let now = ctx.audio.heard(playing.unwrap()).unwrap();
                let echo = ctx.audio.room_echo().seconds;
                ctx.world.resource_mut::<Seen>().0.push((now, echo));
            }
            // The door goes, as any entity does; then the ear goes over.
            if frame == 60 {
                let door = ctx
                    .world
                    .query::<(Entity, &d2::Transform)>()
                    .iter()
                    .find(|(_, t)| t.position == Vec2::ZERO)
                    .unwrap()
                    .0;
                ctx.world.despawn(door);
            }
            if frame == 120 {
                ctx.audio.set_listener2d(Some(vec2(150.0, 100.0)));
            }
        })
        .run_headless_with(200, |ctx| {
            ctx.audio.open_offline(RATE);
            ctx.audio.set_listener2d(Some(vec2(-150.0, 60.0)));
            ctx.world.load(&serde_json::from_str(LEVEL).unwrap()).unwrap();
            let sound = noise(ctx);
            let source = ctx
                .world
                .query::<(Entity, &d2::Transform)>()
                .iter()
                .find(|(_, t)| t.position.x == 150.0)
                .unwrap()
                .0;
            ctx.world.insert(source, d2::AudioSource::looping(sound));
            ctx.world.insert_resource(Tape::default());
            ctx.world.insert_resource(Seen::default());
        });
    let seen = &world.resource::<Seen>().0;
    let (shut, open, beside) = (seen[50], seen[110], seen[190]);
    println!("2D: shut {shut:?}\nopen {open:?}\nbeside {beside:?}");
    assert!(shut.0.through < 0.4 && shut.0.low_pass_hz < 2_000.0, "{shut:?}");
    assert!(open.0.through > shut.0.through * 1.8, "{open:?}");
    assert!(beside.0.through > 0.99 && beside.0.low_pass_hz > 19_000.0, "{beside:?}");
    assert!(beside.1 > 2.0, "in the room its echo is on: {beside:?}");
}

/// Prints what a hundred sounds in nine rooms cost; how fast a machine is
/// isn't asserted.
#[test]
fn a_hundred_sounds_in_a_house() {
    #[derive(Default)]
    struct Took(Vec<f32>);
    for (count, walls) in [(100, 1.0), (100, 0.0), (1, 1.0)] {
        let world = game()
            .sim_system(|ctx: &mut Ctx| {
                // Walks up and down, and a door is always moving.
                let t = ctx.time.sim_tick() as f32 / 60.0;
                ears(ctx, vec3(-2.0 + (t * 0.7).sin() * 1.5, 1.6, (t * 0.5).cos() * 2.0));
                let door = ctx.world.resource_mut::<Door>();
                door.speed = if (t as u32).is_multiple_of(4) { 45.0 } else { -45.0 };
            })
            .sim_system(swing)
            .system(|ctx: &mut Ctx| {
                let start = std::time::Instant::now();
                ponko::systems::update_audio3d(ctx);
                let took = start.elapsed().as_secs_f32() * 1e6;
                ctx.world.resource_mut::<Took>().0.push(took);
            })
            .run_headless_with(600, move |ctx| {
                ctx.audio.open_offline(RATE);
                ctx.audio.set_walls(walls);
                ctx.audio.set_voice_limit(256);
                let leaf = Some(two_rooms(ctx));
                for i in 0..count {
                    let at = vec3(
                        -4.0 + (i % 10) as f32 * 0.9,
                        0.5 + (i % 3) as f32,
                        -2.2 + (i / 10) as f32 * 0.5,
                    );
                    source(ctx, at);
                }
                ctx.world.insert_resource(Door {
                    leaf,
                    ..Door::default()
                });
                ctx.world.insert_resource(Took::default());
                ctx.world.insert_resource(Tape::default());
            });
        let mut took = world.resource::<Took>().0[30..].to_vec();
        took.sort_by(f32::total_cmp);
        let at = |share: f32| took[(share * (took.len() - 1) as f32) as usize];
        println!(
            "{count} sounds, walls {walls}: {:.0} us, {:.0} at the 99th, {:.0} at most",
            at(0.5),
            at(0.99),
            at(1.0)
        );
        assert!(took.iter().all(|t| *t < 200_000.0), "far too slow");
    }
}
