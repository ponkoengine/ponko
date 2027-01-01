# Animated characters

> **Maturity: [tested](maturity.md).** Game: Shard Grove, played headless by
> `tests/shard_grove.rs`. Tests: `tests/character_clips.rs`,
> `tests/character_graph.rs`, `tests/animator_checked.rs`,
> `tests/retarget.rs`, `tests/morph3d.rs` and the skinning render tests.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the
> list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

Characters from Blender or another program that walk, fight and look at
things. For most games the first section is all you need; what follows it is
how the parts work one by one. For thousands at once see
[Crowds](crowds.md).

| To | Read |
|---|---|
| load a character and play its clips | [A character and its clips](#a-character-and-its-clips) |
| let a file say which clip plays | [Its graph](#its-graph), [Animation state machines](#animation-state-machines) |
| hang a sword on a hand | [Skeletons](#skeletons) |
| shoot while walking, or let a clip move the character | [Layers and root motion](#layers-and-root-motion) |
| play one character's clips on another | [Retargeting humanoid animations](#retargeting-humanoid-animations) |
| put feet on the ground and turn heads | [IK and look-at](#ik-and-look-at) |
| move a face | [Morph targets](#morph-targets) |

## Skinned meshes

### A character and its clips

A character from Blender is one glTF file: the model, its skeleton and its
clips. `load_character` reads all of it. Spawn what it returns and the
character stands there playing `idle`; then say every tick what it should
look like:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/cookbook_3d.rs:character}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/cookbook.cpp:character}}
```

</div>
</div>

- **`play`** loops a clip. If it already does, nothing happens; another one
  fades in over 0.15 s (`with_fade`).
- **`play_once`** plays a clip over it and gives way again by itself.
  `.only("Chest")` limits it to that joint and everything below, so the legs
  walk on; `.hold()` stays in the last pose (a fall) until `stop_once`.
  Another `play_once` takes over, and a `play` meanwhile changes what is
  underneath.
- **`match_speed(clip, speed, made_for)`** plays a walk as fast as the
  character moves, so its feet don't slide.
- **`is_playing`** and **`finished`** answer by name; `finished` is true in
  one tick, so ask in a simulation system.
- **Events:** `.with_event("walk", 0.25, "step")` when you load it, and
  `drain_events()` in a system for the sound. A clip that is broken off
  (`stop_once()`, or another `play_once`) reports none from then on: a parried
  sword doesn't hit.
- **Clips from other files**, with the same joint names:
  `add_clips("models/common_moves.glb")`. A model without any clip of its
  own: `CharacterAnimator::new("models/guard.glb").with_clips("models/common_moves.glb")`.
- **`with_root_motion(true)`** lets the clips move the entity.

Blender's names work: `walk` also finds `Armature|walk` and `walk.001`. For a
name no clip has, the engine tells you once, with the closest one and the
list, and the character goes on with what it did:

```text
ponko: models/guard.glb: no clip "wlak" (did you mean "walk"?); there are: idle, walk, hurt
```

A file without a skeleton or without clips is refused with what to tick in
Blender's export. The `Model` and the `Skeleton` are ordinary components
beside the `CharacterAnimator`: attach a sword to a joint, let a head look
at something ([IK and look-at](#ik-and-look-at)) or tint the model as with any other. In a save or a prefab it
is `"CharacterAnimator": {"file": "models/guard.glb", "play": "walk"}`, and a
hundred guards share one set of clips.

#### Its graph

With an animation graph, nothing in the code says which clip plays. The graph is
a file that the [editor](new-editor.md#animation-graphs) makes: states such as
`ground` and `jump`, and what leads from one to the other.

```rust
# use ponko::prelude::*;
# fn setup(ctx: &mut Ctx) {
let hero = ctx.gfx.load_character("models/hero.glb").with_graph("models/hero-moves.json");
ctx.world.spawn((d3::Transform::default(), hero));
# }
# fn jump(anim: &mut ponko::anim::CharacterAnimator) {
// When it jumps:
anim.fire("jump");
# }
```

- **Values** steer it: `anim.set("speed", 3.0)`, `anim.set("armed", true)`,
  `anim.fire("jump")`. A name the graph doesn't have is told once, with the
  closest one.
- **A value can follow how the character moves**, and the ready graphs of the
  editor do: `"from": "speed"` in the file, or `forward`, `sideways`, `rising`
  and `on_floor`. They are what its `d3::Character` does, or the one it is
  attached to; without one, how its place changes. Then a character that is
  moved walks, with no code at all. One that the
  code sets is the code's from then on, until `anim.follow_movement()`.
- **`anim.state()`** is the state it is in, and `drain_events()` has the
  events of clips and states.
- Many characters share one file, whatever clips each has: a clip that one
  lacks is named, and leaves it in the pose it had.
- The file reloads while the game runs. One that can't be right is refused with
  the reason, and the last good one goes on.

In a level or a prefab it is
`"CharacterAnimator": {"file": "models/hero.glb", "graph": "models/hero-moves.json"}`.
A graph made in code is an [`AnimationGraph`](#animation-state-machines).

It moves with the frames, as every animator does. A game without frames (a
server) calls `anim.update(dt, skeleton)`, and a lockstep game must not let
`finished` or an event decide what happens, because frames differ between
players: use a [`Cooldown`](cookbook/time.md) there.

For a hero whose moves lead into each other there are
[animation state machines](#animation-state-machines); what follows here is
what both are made of.

### Skeletons

A skinned mesh bends with a `Skeleton`: each corner follows up to four
joints with weights that add up to one. Load the mesh and skeleton from
the same glTF, then edit `pose` to move joints relative to their parents.
`find` looks up a joint by name. `joint_matrix` gives its current matrix
in the entity's space; multiply by the entity transform for world space.
For thousands of characters that share a skeleton and clips, draw them as
one crowd instead ([Crowds](crowds.md)).

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_load}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_load}}
```

</div>
</div>

Each pose starts at rest. `reset_pose()` restores it; `joints()` exposes
the joint names, parents and rest transforms. A system can pose the skeleton
directly, or sample the animation clips described below:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_pose}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_pose}}
```

</div>
</div>

`AttachToJoint` keeps a rigid object on a joint, with an offset along that
joint's axes. The offset and the object's size are in the units of the
character's entity (metres), even if the model's skeleton was made in
centimetres; scaling the character scales what it holds. An object that should
grow and shrink with a joint that an animation stretches asks for it:
`with_joint_stretch(true)`. `AttachToJoint` updates the object's `d3::Transform` just before drawing,
so systems see the previous frame's attachment transform; use
`joint_matrix` when you need the current pose during a system. Attachments
can hang from attached models, such as a lance in the hand of a rider on a
horse: the whole chain moves in the same frame, whatever order you spawned it in.
`SkinOf` instead bends another mesh with the owner's skeleton and draws
it at the owner's transform. Use it for clothes and interchangeable parts:
joints bind by name, even when the part was made with a separate skeleton.
The part needs no transform of its own.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_parts}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_parts}}
```

</div>
</div>

You can also make everything in code. Put parents before their children:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_chain}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_chain}}
```

</div>
</div>

Fill `MeshData::joints` and `weights` with one four-element array per
corner. Here a subdivided cylinder blends between its two nearest joints:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_geometry}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_geometry}}
```

</div>
</div>

Pass the rest skeleton to `create_skinned_mesh`; it records the bind pose:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_create}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_create}}
```

</div>
</div>

Try `cargo run --example skinning --features 3d` for three swaying
tentacles, a band sharing one skeleton and a sphere riding its tip.
Skinning runs on the GPU in a compute pass before any drawing pass uses
the mesh, including shadows and other cameras. WebGL2 uses a CPU fallback.
Custom material shaders need nothing special: they receive the deformed
geometry.

### Animation clips

`ctx.gfx.load_clips(path)` loads every animation in a skinned glTF file.
`ctx.gfx.load_clip(path, name)` selects one, and lists available names if missing.
The `try_load_clips` and `try_load_clip` variants return `Result<_, ponko::error::Error>` instead.
Clips share their data when cloned and are cached with the file. Morph-weight
channels are currently ignored; translation, rotation and scale support Step,
Linear and glTF CubicSpline interpolation.

Sample clips into a skeleton each frame. Time clamps to the clip's endpoints;
use the remainder for looping, guarding zero-duration clips. For a crossfade,
sample the first clip and blend toward the second with a weight from 0 to 1:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:clip_play}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:clip_play}}
```

</div>
</div>

Only animated properties change; reset the pose first when each frame should
start at rest. Blending uses vector lerp and shortest-path quaternion slerp.
Clips bind directly to their source skeleton's joint indices. On another
skeleton, they match names (the first match wins), caching that mapping on the
first sample; later samples and skeleton clones allocate nothing. Missing
joints are skipped. Sample once during setup to prepare a different skeleton's
binding before gameplay. Each clip retains these mappings and their shared
joint lists until the clip is dropped.

Clips can also be built in code; this short bend is applied over the procedural
sway in the skinning example:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:clip_code}}
```

</div>
<div>

C++ can't build clips in code yet: load them from glTF files with `ctx.load_clip`.

</div>
</div>

`AnimationTrack` stores vector values as xyz with w ignored and quaternion
values as xyzw. Cubic tracks have three values per key: incoming tangent,
value, outgoing tangent. Tangents are derivatives per second; cubic rotation
results are normalized. You can keep time and fade weights in your own
components, or use an animator.

### Animated visibility and materials

A clip can key more than joints. glTF's `KHR_animation_pointer` channels
load as the clip's **property tracks** (`clip.property_tracks()`), each a
`PropertyAnimation` with a target and an `AnimationTrack`:

- `AnimatedProperty::JointVisible(joint)`: whether a joint shows
  (`KHR_node_visibility`). A hidden joint isn't drawn, with every joint
  under it: the meshes skinned or hung on them, and what is attached to them
  with `AttachToJoint` (scaled to nothing until it shows again; a light
  attached there goes out).
- `AnimatedProperty::Material(material, property)`: a material's base color,
  emissive color and strength, alpha cutoff, metallic, roughness, normal
  scale, texture offset, rotation and scale (`KHR_texture_transform`), and
  the factors of its [layers](3d-models.md#material-layers). Colors are linear, as in
  the file.

They play with the rest of the clip, sampled into the `Skeleton` (directly or
through an animator) and blended by weight like joint tracks.
`skeleton.property(target)` reads the value a frame sampled,
`skeleton.joint_visible(joint)` whether a joint shows, and
`skeleton.set_property(target, value)` sets one by hand for the frame. Before
the frame is drawn, the engine puts the sampled material values on their
materials; a material that no clip keys any more goes back to its own
description, and one the game changed meanwhile keeps the game's as its base.
A clip without material tracks costs nothing per frame.

```rust
use ponko::anim::{AnimatedProperty, AnimationClip, AnimationTrack, Interpolation, SkeletonJoint, PropertyAnimation, Skeleton};
use ponko::prelude::*;

let mut lamp = Skeleton::new(vec![SkeletonJoint::new("bulb", None)]);
let off = AnimationTrack::new(vec![0.0, 1.0], vec![Vec4::X, Vec4::ZERO], Interpolation::Step);
let blink = AnimationClip::new("blink", &lamp, vec![])
    .with_property_tracks(vec![PropertyAnimation::new(AnimatedProperty::JointVisible(0), off)]);
blink.sample(1.5, &mut lamp);
assert!(!lamp.joint_visible(0));
```

A file's lights hang from its skeleton too: `ModelLight::joint` names the
joint of a light's node. Attach the light's entity there and it follows its
node's animation and visibility:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx, model: Entity) {
for light in ctx.gfx.load_lights("models/lamp.glb") {
    let joint = light.joint;
    // A sun isn't an entity: it is the scene's lighting.
    let Some(lit) = light.spawn(&mut ctx.world, &ponko::d3::Transform::default()) else {
        continue;
    };
    if let Some(joint) = joint {
        ctx.world.insert(lit, ponko::anim::AttachToJoint::new(model, joint));
    }
}
# }
```

What isn't played yet, each named in the load warnings:

- pointers at anything but nodes and materials (cameras, lights' color and
  intensity, morph weights through a pointer), and at extensions the
  material doesn't read (transmission, volume);

Also:

- Materials are shared: every model drawn with an animated material shows
  its values, whichever skeleton the clip plays on.
- Visibility needs the skeleton: a model drawn without its `Skeleton` shows
  nodes that are hidden at rest but animated.
- A skinned mesh is hidden with its own node, not with the joints that
  bend it.
- C and C++ play the property tracks of a file's clips, and set
  `alpha_cutoff` and texture transforms with `PonkoMaterialDescEx`; they
  can't make property tracks of their own yet.

### Animation state machines

`AnimationGraph` shares an immutable definition through `Arc`; each `Animator`
keeps its own parameters, state and clocks. A `StateId` or `ParamId` is the
position in the graph's state or parameter list, from 0. `AnimationGraph::new`
checks the definition and returns an `AnimationGraphError` naming what is
wrong. This two-state graph switches between code-made clips:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:animator_graph}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:animator_graph}}
```

</div>
</div>

Spawn an `Animator` and `Skeleton` on the same entity for automatic playback.
The engine advances every animator each frame after your frame systems and
before your draw systems. So frame systems see last frame's pose, and draw
systems this frame's. `run_headless` has no frames; there, or to pose one at
another point, set `manual = true` and call `update` yourself:

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:animator_update}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:animator_update}}
```

</div>
</div>

#### What many characters cost

You don't have to do anything for characters nobody sees. The frame advances
every animator: its clock, state, events and root motion. The joints are
worked out later, on all cores, and only for the characters that a camera, a
split-screen view, a render target or a probe can see, or whose shadow can
fall into view. So a street behind the camera costs little more than its
clocks. The game can't tell the difference: reading an unseen character's
`pose` or `joint_matrix` works it out then and there, exactly as it would have
been drawn, and something attached to a hand still follows the hand.

A character is worked out in every frame, seen or not, if you change its joints
yourself (IK, look-at, a ragdoll), sample clips by hand, or set a layer's
`reference_pose`. So is one whose mesh has in-between shapes. Skip IK for
characters far away. For thousands that only walk and cheer, use a
[crowd](crowds.md): its poses cost the CPU nothing.

`Motion::Blend1D` linearly blends neighbouring sorted thresholds on a float
parameter, clamping beyond the ends. `Motion::Blend2D` puts its children at
points of two float parameters and blends the three around the value: with idle
in the middle and a walk in each direction, half forward is half idle and half
the walk forward, and nothing of the other walks. The points are split into
triangles when the graph is made, which the editor shows. Outside of them the
nearest spot on the edge counts, and points on one line blend along it. Trees
can contain clips or nested
trees through `MotionChild`, whose positive `time_scale` multiplies seconds.
A tree's duration is the longest child duration divided by its time scale.
Each leaf loops at its own duration for looping states, or all of them together
with `AnimationState::with_in_step(true)`, so that the feet of a walk and a run
touch the ground at the same time; clamped states hold leaves at their ends. State speed can also be multiplied by a float parameter;
negative parameter values pause playback. Missing tracks use the rest pose.
Rotations use incremental shortest-path slerp in child order.

Transitions are tested in vector order, first match wins, at most once per
update. All conditions must pass: float greater/less, bool equality, or a set
trigger. Only a selected transition consumes its triggers. An exit time is a
minimum on the source's unwrapped normalized clock, checked against the end of
the update; an any-state transition ignores it and skips its current target.
The target starts at `offset` and advances for the update's full `dt`.
`play` and `crossfade` queue commands for the next update (last command wins),
which override graph transitions for that update.

Fades last a fixed number of seconds, independent of playback speed. Both
states advance during an ordinary fade. An interruption starts from the last
mixed pose and freezes that pose as its source, preserving continuity. Layers
and what your code changes after the update aren't part of it, so they keep
their strength through the fade.
Only the destination state tests transitions and emits events during a fade.
Events use normalized times in `[0, 1)`. One at zero fires as the state is
entered at its start, once, and again at every loop. The events a state crosses
up to a transition's exit time arrive before those of the state it moves to, at
any frame rate. Crossed events, including multiple loop wraps, arrive in time
order via `drain_events`. The reusable buffer retains at most 64 events between drains;
excess events are dropped. Sampling buffers allocate on first update or when
the skeleton layout changes; warm up clips on the target layout before gameplay.

### Animation data from outside your code

`AnimationTrack::new`, `Skeleton::new`, `AnimationClip::new` and
`with_morph_tracks` panic on data that can't work: key times out of order,
a joint whose parent comes after it, a track naming the wrong joint, two
morph tracks with one name. That is right for data your code builds. For
data from a file, a tool or a mod, call `try_new` and `try_with_morph_tracks`
instead: they check the same things and return an `Error`
(`ErrorKind::Invalid`, or `ErrorKind::Limit` for more than 65536 joints).

The animator's fast setters panic on a parameter or state that isn't in its
graph, or isn't of the right kind. When the id itself comes from outside
(a save file, a script, the network), use the checked calls:
`try_set_float`, `try_set_bool`, `try_set_trigger`, `try_play`,
`try_crossfade` and `get_layer_mut`. They return an `AnimationGraphError`
(or `None`) and change nothing when they refuse:

```rust
use ponko::anim::{
    AnimationClip, AnimationEvent, AnimationGraph, AnimationGraphError, AnimationParameter, AnimationState,
    AnimationTrack, Animator, Interpolation, Motion, ParamId, Skeleton, StateId,
};
use ponko::prelude::*;

// Keys from a file: times out of order.
let err = AnimationTrack::try_new(vec![0.5, 0.0], vec![Vec4::ZERO; 2], Interpolation::Linear).unwrap_err();
assert_eq!(err.kind(), ErrorKind::Invalid);

let skeleton = Skeleton::new(vec![]);
let swing = AnimationClip::new("swing", &skeleton, vec![]);
let attack = AnimationState::new(Motion::Clip(swing))
    .with_looping(false)
    .with_event(AnimationEvent::new(0.4, "hit"));
let graph = AnimationGraph::new(vec![AnimationParameter::Float(0.0)], vec![attack], vec![], StateId(0))
    .expect("a valid graph");
let mut animator = Animator::new(graph);

// A parameter id read from a save file.
let saved = ParamId(3);
match animator.try_set_float(saved, 1.0) {
    Ok(()) => {}
    Err(AnimationGraphError::WrongParameterKind { parameter, .. }) => {
        println!("save file names parameter {}, which isn't a float", parameter.0);
    }
    Err(e) => println!("ignored: {e}"),
}
assert!(animator.try_play(StateId(9), 0.0).is_err());
```

The animation descriptions can gain fields in a minor release, so they are
built with `new` and `with_*` methods rather than struct literals; their
fields stay public to read and change:

| Type | Built with |
|---|---|
| `SkeletonJoint` | `SkeletonJoint::new("knee", 0).with_rest(transform)` (parent `None` for a root) |
| `JointAnimation` | `JointAnimation::new(index, "knee").with_rotation(track)`, also `with_translation`, `with_scale` |
| `MorphAnimation` | `MorphAnimation::new("smile", track)` |
| `MorphTarget` | `MorphTarget::new("smile", positions).with_normals(normals)` |
| `AttachToJoint` | `AttachToJoint::new(person, hand).with_offset(transform)` |
| `Motion` blend trees | `Motion::blend_1d(param, children)`, `Motion::blend_2d(x, y, children)` |
| `MotionChild` | `MotionChild::new(motion).with_time_scale(2.0)` |
| `AnimationState` | `AnimationState::new(motion).with_speed(1.5).with_looping(false)`, also `with_speed_parameter`, `with_event`, `with_events` |
| `AnimationEvent` | `AnimationEvent::new(0.5, "step")` |
| `AnimationTransition` | `AnimationTransition::new(from, to).with_condition(c)` and its `with_*` methods | The C API has no separate checked calls: every `ponko_ctx_animator_*`
call already checks its ids and returns `PONKO_INVALID_ARGUMENT` with the
reason in `ponko_last_error` (the C++ wrapper throws).

### Layers and root motion

A layer plays its own graph over the base animation, with its own
parameters, clock and events: a wave over a walk, or an additive lean. Its
weight fades it in and out, and a `JointMask` limits it to part of the
skeleton (`JointMask::descendants` picks a joint and everything under it).

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:animator_layers}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:animator_layers}}
```

</div>
</div>

Layers apply in the order they were added, each on the pose below it.
`LayerBlend::Override` blends toward the layer's pose by its weight.
`LayerBlend::Additive` adds the layer's difference from a reference pose:
`reference_pose` if you set one, otherwise the layer's current motion at
time zero. Layers update even at weight zero, so they stay in time.

With root motion, the root joint's horizontal movement and turning (yaw)
are taken out of the pose; height, pitch and roll stay in it.
`root_motion()` returns what the latest update took out, in the entity's
own axes and relative to the way the model faced before it, so a clip that
walks a curve moves the entity along that curve. Whole loops count, faster
states move further, and crossfades blend the two states' movement.
Pick a root joint at the top of the hierarchy (often the hips): its axes are
the ones extraction uses.

`apply_root_motion`, or `with_root_motion(true)` on a `CharacterAnimator`,
moves the entity by it. What that means depends on the entity:

| The entity has | What its clip does |
|---|---|
| a `d3::Character` | The next physics steps walk it there, beside what its `velocity` does: walls stop it, stairs lift it, and it falls as always. Leave `velocity` at 0 along the ground while the clip moves it, or both add up |
| a `d3::NavAgent` with a destination | Turns it only. The agent goes at its own `speed`: set that to the clip's |
| neither | Moves its `d3::Transform`, through walls too |

`extract_root_motion` alone leaves moving the entity to you.

### Retargeting humanoid animations

A clip plays on the skeleton it was made for, or one with the same joint
names. To play a clip made for another humanoid (an animation pack's
standard rig on your own characters), retarget it. A `HumanoidMap` says
which joint plays each `HumanBone` (hips, spine, chest, neck, head, arms,
legs, toes, fingers). `HumanoidMap::detect` reads the usual naming schemes:
`Hips`/`pelvis`, `LeftUpLeg`/`thigh_l`/`UpperLeg.L`/`L Thigh`, `calf`, `shin`,
`clavicle`, `forearm`, finger names with numbers, and prefixes such as
`name:`, so the rigs of Mixamo, Unreal, VRM, Unity's asset packs, Character
Creator, Daz, 3ds Max's Biped (without its fingers) and Blender's Rigify. When it gets something wrong, fix it with `set`. A `Retargeter`
made for a pair of skeletons then turns each clip into an ordinary clip for
the target. Do that once, at load:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) -> Result<(), Box<dyn std::error::Error>> {
use ponko::anim::{HumanBone, HumanoidMap, Retargeter};
let pack = ctx.gfx.load_skeleton("models/pack_rig.glb");
let hero = ctx.gfx.load_skeleton("models/hero.glb");
let pack_map = HumanoidMap::detect(&pack);
let mut hero_map = HumanoidMap::detect(&hero);
hero_map.set(HumanBone::Chest, hero.find("torso_upper")); // a name it didn't know
let mut retarget = Retargeter::new(&pack, &pack_map, &hero, &hero_map)?;
let walk = retarget.retarget(&ctx.gfx.load_clip("models/pack_walk.glb", "walk"));
# let _ = walk;
# Ok(()) }
```

The result is a clip like any other, so it works in blend trees, layers,
crossfades and root motion. `Retargeter::new` fails, naming the bone, when
either map lacks one that retargeting needs (hips, spine, head, and both arms
and legs down to the hands and feet).

From C++ the skeletons are entities, and the map and the retargeter are
objects that free themselves:

```cpp
{{#include ../../examples/cpp/guide.cpp:retargeting}}
```

C has the same calls: `ponko_ctx_detect_humanoid_map` (a
`PonkoHumanoidMap`, with `ponko_humanoid_map_get`, `_set`, `_missing` and
`_free`), `ponko_ctx_create_retargeter`, `ponko_retarget_clip` (a new
`PonkoClip`) and `ponko_ctx_retarget_pose`. Bones are `PonkoHumanBone`
values. A retargeter copies both skeletons' rest data when it is made, so it
keeps working after their entities change or go; free it with
`ponko_retargeter_free`.

How it works, and what it handles:

- Each mapped bone turns, in model space, by as much as the source bone
  turned from its rest pose. So joint names and joint axes may differ, and
  so may the joints in between: a target with an extra spine joint or twist
  bones keeps them at rest.
- One rig may rest in a T-pose and the other in an A-pose: the arms then point
  where the source's do, not that much lower or higher. The legs should stand
  alike.
- The rigs may face different ways, or one may have Z up: the turn between them
  is told from where the hips, the head and the legs are.
- The hips (and a root joint above them, if both rigs have one) move by the
  source's movement times `scale()`, the ratio of the leg lengths. Strides
  and root motion fit the target's size; set the `Animator`'s `root_joint`
  to the target's hips or root.
- With `foot_ik` (on by default), each foot is then placed by two-bone IK
  where the scaled source foot is, and keeps the source foot's orientation.
  Planted feet stay planted and at the target's own ankle height even when
  the thigh-to-shin ratio differs. The test (`tests/retarget.rs`) plays a
  two-cycle walk on a rig with 29% longer legs, made mostly of longer
  thighs, and other joint names and axes, and checks that
  planted feet slide less than 1 cm and stay within 1 cm of the ground,
  directly and through a blend tree with root motion (they move about
  0.02 mm). Without foot IK the same feet slide 4 cm.
- Morph-weight tracks are copied by name. `retarget` keys every mapped joint
  at the source's key times, with linear keys at least 30 times a second
  (`sample_rate`), so step keys become short ramps.
- `retarget_pose` copies a live pose instead of a clip: call it every frame
  to make one character follow another. It allocates nothing after its
  first call.

What it doesn't handle yet:

- Different reference poses. Both rigs' rest poses must be the same pose
  (both T-poses, or the same A-pose) with the same up and forward axes;
  otherwise the difference shows in every frame.
- Hands, elbows and the head are posed by rotation only. Arms of other
  proportions reach other places, so a hand on a hip or on a prop isn't kept
  there. Use `two_bone_ik` in `Phase::Late` for contacts.
- Bone translation and scale tracks other than the hips and root are
  dropped (stretchy rigs), and joints outside the humanoid map get no keys.
- Unity's humanoid muscle clips: the Unity importer still skips their muscle
  curves (or rejects a clip made only of them). Export such clips with
  their joint curves baked, then retarget those.

### IK and look-at

Register procedural corrections in `Phase::Late`
(`.add(Phase::Late, system)`; C++: `late_system`): it runs once per
frame after automatic animators and before drawing, in registration order,
with frame dt and system timings. It does not run in headless simulations.
`two_bone_ik` rotates a direct three-joint chain toward a world target and
uses a world-space pole direction to choose its bend. Unreachable targets
extend to full reach; weight zero preserves the pose. `look_at_joint` aims a
joint-local axis, with a correction angle limit in radians and a blend weight.
Apply it parent first with separate weights to spread aim over a chain.

Entity non-uniform scale is removed before solving. Exact two-bone reach
requires uniform positive joint scales; non-uniform joint scale and shear
are approximate. Zero-length bones and singular transforms are ignored.
`ctx.draw_skeleton` uses projected 2D lines over the scene: bones are shown
through surfaces, without depth testing.

<div class="lang-pair">
<div>

```rust
{{#include ../../examples/skinning.rs:skin_ik}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:skin_ik}}
```

</div>
</div>

### Morph targets

A morph target (blend shape) is a named shape a mesh can blend toward: an
offset for each corner, scaled by a weight. Blend a few to make poses that
a model can slide between: a face between a smile and a blink, sliders for
nose length and jaw width, a dent where something hit.

Each entry of `MeshData::morph_targets` has a name, one position offset
per corner and, optionally, one normal offset per corner so the lighting
follows the shape. `ctx.gfx.morph_target(mesh, name)` finds a target's index.
A `MorphWeights` component on a model says how much of each target to
show: 0 for none, 1 for all of it (values outside that range exaggerate
or invert the shape). A model without one shows its mesh's own weights,
which a glTF file can set per mesh. glTF targets are named from the file's
`targetNames` extras, and meshes of one file that use the same name share
one target.

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/morph3d.rs:morph}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:morph}}
```

</div>
</div>

Morph targets combine with skinning: the shape is added first, then the
joints bend the result. A mesh with morph targets is shaped on the GPU in
the same compute pass as skinning, and WebGL2 uses the same CPU fallback.
glTF `weights` channels animate named targets with STEP, LINEAR or
CUBICSPLINE interpolation, including morph-only files without joints.
`AnimationClip::with_morph_tracks` adds scalar tracks in the x component;
C++ uses `clip::set_morph_track`. One means full weight. The animator
blends these tracks through blend trees, crossfades and override layers.
Additive layers add their weighted morph values (zero reference), independently
of the layer's joint reference pose. Joint masks affect joints only: morph
tracks on a masked layer still run. Clips leave unanimated weights untouched.
Automatic animators write `MorphWeights` on their model and `SkinOf`
attachments. After manual Rust sampling, call `ctx.gfx.write_animated_morphs(&mut ctx.world)`;
C++ `sample_clip` and `animator_update` write the component immediately.
`Skeleton::write_morph_weights` can instead write to a caller-owned weight list.
Partial overrides use the model's initial weights as their baseline; explicit
changes to its weight component establish a new baseline.

Unity/FBX channels can have several authored frames. Importing preserves every
frame, including position and normal deltas. `MeshData::morph_frames` (C++
`mesh_data::add_morph_frame`) links existing targets to a controlling channel
index and a positive frame weight. Set only the channel's weight: halfway may
be its own authored shape, rather than half the final deltas. Evaluation is
piecewise linear, interpolating the first frame from zero and extrapolating
outside the authored range using the end segments. The CPU expands each
channel into at most two active target weights for the existing GPU/CPU
skinning paths. Ordinary glTF targets need no frame metadata.

The Unity importer carries mappings in mesh extras `ponkoMorphFrames`
(`channel`, `target`, `weight` indices/weight), alongside standard glTF targets.
Plain YAML `blendShape.<name>` curves on SkinnedMeshRenderer use 0–100 units
and export sampled weight channels, just like imported transform curves;
Hermite curves are sampled at the clip rate plus source key times. All-step
curves retain STEP interpolation; mixed interpolation is approximated by
linear samples. Animation extras `ponkoAnimatedTargets` identify the sparse
Unity channels so unrelated target weights remain untouched. Compressed or
binary Unity clips remain unsupported.
