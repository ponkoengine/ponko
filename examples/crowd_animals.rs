//! A meadow of animals in crowds, every rig built in code:
//! `cargo run --example crowd_animals --features 3d`. Escape quits.
//!
//! Five kinds, each one crowd: sheep, cows and deer (one four-legged rig
//! in three builds) graze and walk on the spot, crows and gulls (one
//! winged rig in two builds) circle overhead, flapping and gliding. No
//! file is loaded: each kind's skeleton, skinned mesh (boxes and spheres
//! put on its joints with `MeshData::append_on_joint`) and looping clips
//! are made here. Every animal has a tint of its own and a custom value,
//! the colour of its "trim" (legs, face, wing tips), which one material
//! shader reads with `ponko_instance_custom()`. The grazers are never
//! updated: their clips play on by themselves on the GPU; every two seconds
//! some of them change colour in place (`set_crowd_colors`). The birds
//! move, so their crowds are updated every frame.
//!
//! For measuring: `PONKO_HERD=<n>` gives every kind `n` animals, and
//! `PONKO_KINDS=sheep,crow` keeps only those kinds (`sheep`, `cow`, `deer`,
//! `crow`, `gull`). `PONKO_FAR=<metres>` puts the meadow that far from the
//! world's origin, drawn camera-relative. With `PONKO_BENCH=600` (see the
//! guide's "Profiling a frame") it prints what a frame costs.
use ponko::anim::{AnimationClip, AnimationTrack, Interpolation, JointAnimation, Skeleton, SkeletonJoint};
use ponko::d3::Transform;
use ponko::prelude::*;
use ponko::render::{
    Crowd, CrowdAnimation, CrowdClip, CrowdInstance, CrowdLevel, CrowdOptions, MaterialDesc, MeshData, Model,
};

/// How one kind is built and how many there are.
#[derive(Clone, Copy)]
pub struct Kind {
    pub name: &'static str,
    pub count: usize,
    /// Four legs (a grazer) or two wings (a bird), and its proportions.
    pub build: Build,
    /// Coat or plumage colours a member is tinted with, and its trim.
    pub coats: [u32; 3],
    pub trim: u32,
}

#[derive(Clone, Copy)]
pub enum Build {
    /// Body length, leg length and neck length, in metres.
    Legs { body: f32, legs: f32, neck: f32 },
    /// Body length and wingspan, in metres; the height it circles at.
    Wings { body: f32, span: f32, height: f32 },
}

/// The five kinds, with their default numbers.
pub const KINDS: [Kind; 5] = [
    Kind {
        name: "sheep",
        count: 3000,
        build: Build::Legs {
            body: 1.0,
            legs: 0.55,
            neck: 0.3,
        },
        coats: [0xEDE8DA, 0xD9D2BF, 0xF5F2EA],
        trim: 0x2B2622,
    },
    Kind {
        name: "cow",
        count: 600,
        build: Build::Legs {
            body: 2.0,
            legs: 0.8,
            neck: 0.45,
        },
        coats: [0x6B4A33, 0x2E2A27, 0xE9E4DA],
        trim: 0xF2EDE6,
    },
    Kind {
        name: "deer",
        count: 800,
        build: Build::Legs {
            body: 1.3,
            legs: 0.95,
            neck: 0.7,
        },
        coats: [0x9C6B3F, 0x8A5E38, 0xA8794B],
        trim: 0xF0E6D6,
    },
    Kind {
        name: "crow",
        count: 800,
        build: Build::Wings {
            body: 0.4,
            span: 0.9,
            height: 12.0,
        },
        coats: [0x1E1E24, 0x26262E, 0x18181C],
        trim: 0x4A4A5A,
    },
    Kind {
        name: "gull",
        count: 300,
        build: Build::Wings {
            body: 0.5,
            span: 1.4,
            height: 20.0,
        },
        coats: [0xF2F4F5, 0xE3E7EA, 0xFAFAFA],
        trim: 0x3A3D42,
    },
];

/// The two clips of each rig, in the order they are baked.
const WALK_OR_FLAP: u16 = 0;
const GRAZE_OR_GLIDE: u16 = 1;

/// Metres of meadow per grazer, and how far birds circle.
const ROOM: f32 = 2.2;

// ANCHOR: animal_shader
/// Every kind's material shader: corners marked as trim (their second
/// texture coordinate's x is 1) take the animal's custom colour instead of
/// its tinted coat.
const COAT_AND_TRIM: &str = "
fn surface(s: Surface) -> Surface {
    var o = s;
    let trim = ponko_instance_custom();
    o.albedo = mix(s.albedo, trim.rgb, s.uv1.x * trim.a);
    return o;
}
";
// ANCHOR_END: animal_shader

// ANCHOR: quadruped
/// A four-legged animal facing +z: a body on the root joint, a neck and
/// head that bow to graze, four legs that swing from the hips and
/// shoulders. Trim (legs and face) is marked in the second texture
/// coordinates for [`COAT_AND_TRIM`].
fn quadruped(body: f32, legs: f32, neck: f32) -> (Skeleton, MeshData) {
    let (half, width) = (body * 0.5, body * 0.4);
    let back = legs + width * 0.5;
    let at = |p: Vec3| Transform::at(p);
    let skeleton = Skeleton::new(vec![
        SkeletonJoint::new("body", None).with_rest(at(vec3(0.0, back, 0.0))),
        SkeletonJoint::new("neck", 0).with_rest(at(vec3(0.0, width * 0.3, half * 0.9))),
        SkeletonJoint::new("leg_fl", 0).with_rest(at(vec3(-width * 0.35, -width * 0.4, half * 0.75))),
        SkeletonJoint::new("leg_fr", 0).with_rest(at(vec3(width * 0.35, -width * 0.4, half * 0.75))),
        SkeletonJoint::new("leg_bl", 0).with_rest(at(vec3(-width * 0.35, -width * 0.4, -half * 0.75))),
        SkeletonJoint::new("leg_br", 0).with_rest(at(vec3(width * 0.35, -width * 0.4, -half * 0.75))),
    ]);
    let boxed = |center: Vec3, size: Vec3| Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center);
    let trim = |mut part: MeshData| {
        part.uvs1 = vec![vec2(1.0, 0.0); part.positions.len()];
        part
    };
    let cube = MeshData::cube(1.0);
    let mut mesh = MeshData::default();
    mesh.append_on_joint(&cube, boxed(vec3(0.0, back, 0.0), vec3(width, width, body)), 0);
    // The neck rises forward from the shoulders, the head at its end.
    let top = vec3(0.0, back + width * 0.3, half * 0.9);
    let head = top + vec3(0.0, neck * 0.8, neck * 0.6);
    mesh.append_on_joint(
        &cube,
        boxed((top + head) * 0.5, vec3(width * 0.35, neck, width * 0.35)),
        1,
    );
    mesh.append_on_joint(
        &trim(MeshData::sphere(width * 0.3, 10)),
        Mat4::from_translation(head + vec3(0.0, 0.0, width * 0.15)),
        1,
    );
    for (joint, x, z) in [(2, -1.0, 1.0), (3, 1.0, 1.0), (4, -1.0, -1.0), (5, 1.0, -1.0)] {
        let hip = vec3(x * width * 0.35, back - width * 0.4, z * half * 0.75);
        let leg = trim(MeshData::cube(1.0));
        mesh.append_on_joint(
            &leg,
            boxed(hip - vec3(0.0, hip.y * 0.5, 0.0), vec3(width * 0.2, hip.y, width * 0.2)),
            joint,
        );
    }
    (skeleton, mesh)
}
// ANCHOR_END: quadruped

/// A bird facing +z with its wings spread along x: a body and head on the
/// root joint, a wing on each shoulder (the right one the left one
/// mirrored), tips marked as trim.
fn bird(body: f32, span: f32) -> (Skeleton, MeshData) {
    let shoulder = body * 0.15;
    let skeleton = Skeleton::new(vec![
        SkeletonJoint::new("body", None),
        SkeletonJoint::new("wing_l", 0).with_rest(Transform::at(vec3(-shoulder, body * 0.05, 0.0))),
        SkeletonJoint::new("wing_r", 0).with_rest(Transform::at(vec3(shoulder, body * 0.05, 0.0))),
    ]);
    let boxed = |center: Vec3, size: Vec3| Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center);
    let cube = MeshData::cube(1.0);
    let mut mesh = MeshData::default();
    mesh.append_on_joint(&cube, boxed(Vec3::ZERO, vec3(body * 0.3, body * 0.25, body)), 0);
    mesh.append_on_joint(
        &MeshData::sphere(body * 0.14, 8),
        Mat4::from_translation(vec3(0.0, body * 0.08, body * 0.55)),
        0,
    );
    // The left wing: an inner half, and a tip in the trim colour.
    let reach = span * 0.5 - shoulder;
    let mut tip = MeshData::cube(1.0);
    tip.uvs1 = vec![vec2(1.0, 0.0); tip.positions.len()];
    let inner = boxed(
        vec3(-shoulder - reach * 0.3, body * 0.05, 0.0),
        vec3(reach * 0.6, 0.02, body * 0.45),
    );
    let outer = boxed(
        vec3(-shoulder - reach * 0.8, body * 0.05, -body * 0.05),
        vec3(reach * 0.4, 0.02, body * 0.3),
    );
    mesh.append_on_joint(&cube, inner, 1).append_on_joint(&tip, outer, 1);
    // The right wing, mirrored across x: its triangles still face out.
    let mirror = Mat4::from_scale(vec3(-1.0, 1.0, 1.0));
    mesh.append_on_joint(&cube, mirror * inner, 2)
        .append_on_joint(&tip, mirror * outer, 2);
    (skeleton, mesh)
}

// ANCHOR: looping_clips
/// A track turning about `axis` through `angles` (radians) at `times`. For
/// a clip that loops, the last key repeats the first.
fn turning(axis: Vec3, times: &[f32], angles: &[f32]) -> AnimationTrack {
    let keys = angles
        .iter()
        .map(|&a| Vec4::from(Quat::from_axis_angle(axis, a)))
        .collect();
    AnimationTrack::new(times.to_vec(), keys, Interpolation::Linear)
}

/// A four-legged rig's clips: a one-second walk (legs swinging in
/// diagonal pairs) and a three-second graze (the head bowing down and up).
fn quadruped_clips(skeleton: &Skeleton) -> CrowdAnimation {
    let leg = |joint: usize, name: &str, swing: f32| {
        JointAnimation::new(joint, name).with_rotation(turning(Vec3::X, &[0.0, 0.5, 1.0], &[swing, -swing, swing]))
    };
    let walk = AnimationClip::new(
        "walk",
        skeleton,
        vec![
            leg(2, "leg_fl", 0.4),
            leg(3, "leg_fr", -0.4),
            leg(4, "leg_bl", -0.4),
            leg(5, "leg_br", 0.4),
        ],
    );
    let bow = turning(Vec3::X, &[0.0, 0.6, 2.4, 3.0], &[0.0, 1.1, 1.1, 0.0]);
    let graze = AnimationClip::new(
        "graze",
        skeleton,
        vec![JointAnimation::new(1, "neck").with_rotation(bow)],
    );
    CrowdAnimation::bake(skeleton, &[CrowdClip::looping(walk), CrowdClip::looping(graze)], 30.0)
}

/// A bird's clips: a half-second flap (both wings down and up together)
/// and a two-second glide (wings held, the body bobbing).
fn bird_clips(skeleton: &Skeleton) -> CrowdAnimation {
    let wing = |joint: usize, name: &str, side: f32, times: &[f32], angles: &[f32]| {
        let angles: Vec<f32> = angles.iter().map(|a| a * side).collect();
        JointAnimation::new(joint, name).with_rotation(turning(Vec3::Z, times, &angles))
    };
    let beat = [0.0, 0.25, 0.5];
    let flap = AnimationClip::new(
        "flap",
        skeleton,
        vec![
            wing(1, "wing_l", 1.0, &beat, &[-0.6, 0.7, -0.6]),
            wing(2, "wing_r", -1.0, &beat, &[-0.6, 0.7, -0.6]),
        ],
    );
    let bob = AnimationTrack::new(
        vec![0.0, 1.0, 2.0],
        vec![Vec4::ZERO, Vec4::new(0.0, 0.08, 0.0, 0.0), Vec4::ZERO],
        Interpolation::Linear,
    );
    let held = [0.0, 1.0, 2.0];
    let glide = AnimationClip::new(
        "glide",
        skeleton,
        vec![
            JointAnimation::new(0, "body").with_translation(bob),
            wing(1, "wing_l", 1.0, &held, &[-0.1, -0.15, -0.1]),
            wing(2, "wing_r", -1.0, &held, &[-0.1, -0.15, -0.1]),
        ],
    );
    CrowdAnimation::bake(skeleton, &[CrowdClip::looping(flap), CrowdClip::looping(glide)], 30.0)
}
// ANCHOR_END: looping_clips

/// One kind on the meadow: its crowd and what each member plays.
pub struct Herd {
    pub kind: Kind,
    pub crowd: Crowd,
    pub members: Vec<CrowdInstance>,
    /// Its clips' lengths, in seconds.
    durations: [f32; 2],
    /// Per bird: the circle it flies (center, radius, speed in radians a
    /// second) and where on it it started.
    circles: Vec<(Vec3, f32, f32, f32)>,
}

/// Every kind's herd, and how many in-place changes and updates there were.
pub struct Meadow {
    pub herds: Vec<Herd>,
    /// Where the meadow's centre is.
    pub center: Vec3,
    pub recolors: u32,
    pub updates: u32,
}

/// The kinds `PONKO_KINDS` keeps (all without it), with `PONKO_HERD`'s count.
pub fn chosen_kinds() -> Vec<Kind> {
    let keep = std::env::var("PONKO_KINDS").ok();
    let count = std::env::var("PONKO_HERD").ok().and_then(|n| n.parse().ok());
    KINDS
        .iter()
        .filter(|k| {
            keep.as_deref()
                .is_none_or(|keep| keep.split(',').any(|n| n.trim() == k.name))
        })
        .map(|k| Kind {
            count: count.unwrap_or(k.count),
            ..*k
        })
        .collect()
}

/// A number from 0 to 1 for `i`, the same every run.
fn hash(i: usize, salt: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// Linear `rgb` of a hex colour, with alpha 1: a custom value for
/// [`COAT_AND_TRIM`].
fn trim_value(hex: u32) -> Vec4 {
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let c = Color::hex(hex);
    vec4(linear(c.r), linear(c.g), linear(c.b), 1.0)
}

/// Where a bird flying `circle` is at `t` seconds, and which way it faces.
fn flying(circle: (Vec3, f32, f32, f32), t: f64) -> Mat4 {
    let (center, radius, speed, start) = circle;
    let angle = (f64::from(start) + f64::from(speed) * t).rem_euclid(std::f64::consts::TAU) as f32;
    let at = center + vec3(angle.cos(), 0.0, angle.sin()) * radius;
    // Facing along the circle, banked into it.
    let heading = Quat::from_rotation_y(-angle) * Quat::from_rotation_z(0.25 * speed.signum());
    Mat4::from_rotation_translation(heading, at)
}

// ANCHOR: animal_setup
fn setup(ctx: &mut Ctx) {
    let kinds = chosen_kinds();
    let far: f32 = std::env::var("PONKO_FAR")
        .ok()
        .and_then(|f| f.parse().ok())
        .unwrap_or(0.0);
    // Far out, a whole number of metres; drawn from a render origin near
    // the camera so the picture stays steady.
    let center = vec3(far.round(), 0.0, 0.0);
    ctx.gfx.set_camera_relative(far != 0.0);
    let grazers: usize = kinds
        .iter()
        .filter(|k| matches!(k.build, Build::Legs { .. }))
        .map(|k| k.count)
        .sum();
    let side = ((grazers.max(1) as f32).sqrt() * ROOM).max(40.0);
    ctx.scene3d.camera.position = center + vec3(0.0, side * 0.45, side * 0.75);
    ctx.scene3d.camera.look_at(center + vec3(0.0, 0.0, side * 0.05));
    ctx.scene3d.camera.far = side * 3.0;
    ctx.scene3d.lighting.shadows = true;
    ctx.scene3d.sky.land_color = Color::hex(0x6E8F4A); // the grass goes on to the horizon
    let grass = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x6E8F4A)));
    let ground = ctx.gfx.create_mesh(&MeshData::plane(side * 1.6), grass);
    ctx.world.spawn((Transform::at(center), Model::new(ground)));

    let shader = ctx.gfx.create_shader("coat and trim", COAT_AND_TRIM);
    let coat = ctx.gfx.create_material(
        MaterialDesc::color(Color::WHITE)
            .with_roughness(0.9)
            .with_shader(Some(shader)),
    );
    let mut herds = Vec::new();
    let mut placed = 0;
    for kind in kinds {
        let (skeleton, mesh, animation) = match kind.build {
            Build::Legs { body, legs, neck } => {
                let (skeleton, mesh) = quadruped(body, legs, neck);
                let animation = quadruped_clips(&skeleton);
                (skeleton, mesh, animation)
            }
            Build::Wings { body, span, .. } => {
                let (skeleton, mesh) = bird(body, span);
                let animation = bird_clips(&skeleton);
                (skeleton, mesh, animation)
            }
        };
        let mesh = ctx.gfx.create_skinned_mesh(&mesh, coat, &skeleton);
        // Past 60 m two joints a corner are plenty; birds cast no shadow.
        let birds = matches!(kind.build, Build::Wings { .. });
        let levels = [
            CrowdLevel::new(mesh, 0.0, 60.0),
            CrowdLevel::new(mesh, 60.0, f32::INFINITY).with_influences(2),
        ];
        let mut members = Vec::with_capacity(kind.count);
        let mut circles = Vec::new();
        for i in 0..kind.count {
            let n = placed + i;
            let tint = Color::hex(kind.coats[i % kind.coats.len()]);
            let member = CrowdInstance::new(Mat4::IDENTITY)
                .with_color(tint)
                .with_custom(trim_value(kind.trim));
            let member = match kind.build {
                Build::Legs { .. } => {
                    // Scattered over the meadow, facing every way; most graze.
                    let (x, z) = ((hash(n, 1) - 0.5) * side, (hash(n, 2) - 0.5) * side);
                    let turn = Quat::from_rotation_y(hash(n, 3) * std::f32::consts::TAU);
                    let size = 0.85 + hash(n, 4) * 0.3;
                    let at = Mat4::from_scale_rotation_translation(Vec3::splat(size), turn, center + vec3(x, 0.0, z));
                    let clip = if hash(n, 5) < 0.25 {
                        WALK_OR_FLAP
                    } else {
                        GRAZE_OR_GLIDE
                    };
                    let start = hash(n, 6) * 3.0;
                    let mut member = member.playing(clip, start).with_speed(0.8 + hash(n, 7) * 0.4);
                    member.transform = at;
                    member
                }
                Build::Wings { height, .. } => {
                    let around = center
                        + vec3(
                            (hash(n, 8) - 0.5) * side * 0.6,
                            height + hash(n, 9) * 6.0,
                            (hash(n, 10) - 0.5) * side * 0.6,
                        );
                    let radius = 6.0 + hash(n, 11) * 18.0;
                    let speed = (4.0 + hash(n, 12) * 4.0) / radius * if hash(n, 13) < 0.5 { 1.0 } else { -1.0 };
                    let circle = (around, radius, speed, hash(n, 14) * std::f32::consts::TAU);
                    circles.push(circle);
                    let clip = if hash(n, 15) < 0.6 {
                        WALK_OR_FLAP
                    } else {
                        GRAZE_OR_GLIDE
                    };
                    let mut member = member.playing(clip, hash(n, 16) * 2.0);
                    member.transform = flying(circle, 0.0);
                    member
                }
            };
            members.push(member);
        }
        placed += kind.count;
        let options = CrowdOptions::default().with_cast_shadows(!birds);
        let crowd = ctx.gfx.create_crowd(&animation, &levels, &members, options);
        let durations = [WALK_OR_FLAP, GRAZE_OR_GLIDE].map(|c| animation.duration(c).unwrap_or(1.0));
        herds.push(Herd {
            kind,
            crowd,
            members,
            durations,
            circles,
        });
    }
    ctx.world.insert_resource(Meadow {
        herds,
        center,
        recolors: 0,
        updates: 0,
    });
}
// ANCHOR_END: animal_setup

// ANCHOR: animal_update
/// Birds move: their crowds are updated every frame, each bird's clip time
/// counted on from its start. Grazers are left alone, except that every
/// two seconds a run of them changes coat in place: no update, their clips
/// play on.
fn live(ctx: &mut Ctx) {
    let t = ctx.time.elapsed();
    let tick = ctx.time.sim_tick();
    let meadow = ctx.world.resource_mut::<Meadow>();
    for herd in &mut meadow.herds {
        match herd.kind.build {
            Build::Wings { .. } => {
                for (bird, &circle) in herd.members.iter_mut().zip(&herd.circles) {
                    bird.transform = flying(circle, t);
                }
                // An update's times count from the update itself: each
                // frame's is the last one's moved on by the frame, within
                // the clip (a looping clip's time modulo its length).
                if ctx.gfx.update_crowd(herd.crowd, &herd.members) {
                    meadow.updates += 1;
                }
                let dt = ctx.time.dt();
                for bird in &mut herd.members {
                    let length = herd.durations[usize::from(bird.clip)];
                    bird.time = (bird.time + dt * bird.speed).rem_euclid(length);
                }
            }
            Build::Legs { .. } if tick % 120 == 119 && !herd.members.is_empty() => {
                const RUN: usize = 64;
                let first = (tick as usize / 120 * RUN * 7) % herd.members.len();
                let run = RUN.min(herd.members.len() - first);
                let coat = Color::hex(herd.kind.coats[(tick as usize / 120) % herd.kind.coats.len()]);
                if ctx.gfx.set_crowd_colors(herd.crowd, first, &[coat; RUN][..run]) {
                    meadow.recolors += 1;
                }
            }
            Build::Legs { .. } => {}
        }
    }
    if ctx.input.key_pressed(Key::Escape) {
        ctx.quit();
    }
}
// ANCHOR_END: animal_update

pub fn game() -> Game {
    Game::new("Ponko: crowd animals", 1280, 720)
        .sim_system(live)
        .setup(setup)
}

fn main() {
    game().run();
}
