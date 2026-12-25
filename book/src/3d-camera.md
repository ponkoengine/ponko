# The 3D camera

> **Maturity: [tested](maturity.md).** Game: Shard Grove, played headless by
> `tests/shard_grove.rs`. Tests: `tests/camera_rigs.rs`,
> `tests/camera_rigs_saved.rs`, `tests/dimensions.rs` and the camera render
> tests. Platforms: Linux, macOS and Windows, headless (the workspace tests in
> the list of checks). Graphics: offscreen render tests, required on Windows
> (DirectX 12 on the WARP software adapter) and run on Linux and macOS only
> where a GPU is found.

Where the player sees the world from. The ready-made rigs follow a character,
look out of its eyes or circle a point.

| To | Read |
|---|---|
| place the camera and turn it | [Camera](#camera) |
| follow a character, first person, orbit | [Camera rigs](#camera-rigs) |
| show what the player holds | [Held items in first person](#held-items-in-first-person) |
| find all settings of the 3D scene | [Scene settings](#scene-settings) |
| several pictures at once | [Several cameras](viewports.md), [Render targets](3d-shaders.md#render-targets) |

## Camera

`ctx.scene3d.camera` is the 3D camera. It has a `position` and `rotation`, and
`look_at(target)` turns it to face a point. Its `fov_y` is the vertical
field of view in radians (60° by default), and `near` and `far` bound
what's drawn. `ctx.scene3d.camera.screen_ray(mouse)` gives the ray under a
window point, for picking things with the mouse.

The scene's depth is reverse-Z: a 32-bit float that is 1 at the near plane
and 0 at the far plane. Its precision hardly depends on `near`, so a
first-person game can set `near` to 0.01 to draw a held item close to the
eye, with a far plane kilometres away, and the distant world shades
exactly as it does with `near = 0.1`: ambient occlusion, contact shadows,
reflections and temporal antialiasing, which rebuild positions from the
depth, stay still. (With standard depth, one depth step 400 m away would be
about a metre at those planes.) Shadow maps keep standard depth. To keep a
held item out of walls, with its own near plane and field of view, use the
view-model pass ([Held items in first person](#held-items-in-first-person)).

C++: `ctx.camera3d()` and `ctx.set_camera3d(c)` read and write it,
`ctx.camera3d_look_at(target)` turns it, and `ctx.screen_ray(point)`
returns the ray.

### Camera rigs

These rigs place the 3D camera for the usual kinds of game. Like the
[2D rigs](camera-ui.md#camera-rigs), each is a plain struct you keep and
update once a frame, and each moves the camera the same way at any frame
rate. Angles are `yaw` (about +Y; 0 looks along -Z, positive turns left)
and `pitch` (positive looks up), within limits each rig keeps.

- `d3::OrbitCamera` circles a point: drag to turn, scroll to zoom, pan the
  point (`mouse_controls` does all three from the mouse). Model viewers,
  title screens. Set `target`, `yaw`,
  `pitch` and `distance` and it eases there.
- `d3::MapCamera` is steered by the player over a map, for strategy games: see
  [Steering over a map](camera-ui.md#steering-over-a-map).
- `d3::FirstPersonCamera` looks from an eye position you give it every
  frame: `look` turns it by mouse motion, `flat_forward` and `flat_right`
  are the level directions to walk and strafe along.
- `d3::ThirdPersonCamera` stays behind a character, `height` above its
  feet (and `shoulder` to the side), follows it smoothly, and comes in
  front of walls between them: `update_with_physics` casts a small sphere
  against the 3D physics colliders (feature `physics3d`), and
  `update_with` asks your own test instead. It comes in at once and eases
  back out once the wall is gone. Over the shoulder it does the same to the
  side: along a wall the camera slides in towards the head, so it never looks
  into the wall or behind it. With its back to a wall the character leaves no
  room behind it: the camera rises by `over_head` (1.2 m) and looks down over
  the head, at what is in front. Where a low ceiling leaves no room for that
  either, the camera would end inside the head: nearer than `hide_within`
  (0.9 m; more for a big helmet) the character and what it carries aren't
  drawn, only their shadows. Trees of a scatter file stop the camera with
  their trunks only: a crown between it and the character fades to
  `fade_between` of its pixels (0.2; 1 leaves it whole) until the view is
  clear again. Grass and other pieces smaller than a metre stay.

<div class="lang-pair">
<div>

```rust
use ponko::d3::{FirstPersonCamera, OrbitCamera, QueryFilter, ThirdPersonCamera};
# let (mut orbit, mut eyes, mut chase) = (OrbitCamera::default(), FirstPersonCamera::default(), ThirdPersonCamera::default());
# let (player, player_entity) = (Vec3::ZERO, ctx.world.spawn((ponko::d3::Transform::default(),)));
let dt = ctx.time.frame_dt();

orbit.mouse_controls(&ctx.input); // a model viewer
orbit.update(&mut ctx.scene3d.camera, dt);

eyes.look_input(&ctx.input); // walking around: mouse, stick or finger
eyes.update(&mut ctx.scene3d.camera, player + Vec3::Y * 1.7, dt);

chase.look_input(&ctx.input); // behind a character, in front of walls
let filter = QueryFilter::default().exclude_tree(player_entity); // nor what it holds
chase.update_with_physics(&mut ctx.scene3d.camera, player, &ctx.physics3d, filter, dt);
let wish = chase.walk_direction(vec2(0.0, -1.0)); // walk this way for W
# let _ = wish;
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:rigs3d}}
```

</div>
</div>

The engine can update them for you, as it does the 2D rig: keep the rig as
a resource and put a [`CameraTarget`](camera-ui.md#following-something) on
the entity it follows. Every frame, after everything moved, the orbit rig
circles the target, the first-person rig looks from `height` (1.6 m) above
it, and the third-person rig stays behind it, in front of the 3D physics'
walls. Your systems only turn it ([`look_input`](input.md#looking-around)) and read
where it faces:

```rust
use ponko::d3::ThirdPersonCamera;

ctx.world.insert_resource(ThirdPersonCamera { distance: 4.0, height: 1.2, ..default() });
let hero = ctx.world.spawn((ponko::d3::Transform::default(), CameraTarget));
// In a frame system: turn with the mouse or a stick, walk the way the camera faces.
let chase = ctx.world.resource_mut::<ThirdPersonCamera>();
chase.look_input(&ctx.input);
let wish = chase.walk_direction(vec2(0.0, -1.0)); // W
# let _ = (hero, wish);
```

The first-person rig's `height` is also where [things to use](cookbook/gameplay.md) are looked
at from, so lower it while the player crouches.

A 3D rig is part of a [saved world](storage.md#save-slots): after loading, the player looks where
they looked when they saved, from as far away. What was in motion (a shake, a kick, the
smoothing) isn't. To turn the player yourself, set the rig's `yaw` after the load. A level file
doesn't take the rig along, and in a [game that is played together](multiplayer.md) nobody's view
turns when a world is loaded.

A mouse player turns the camera all the time. With a controller, on a phone, in a
kart or on a horse it should come round by itself, and `behind` does that:

```rust
use ponko::d3::{Behind, ThirdPersonCamera};

let mut rig = ThirdPersonCamera::default();
rig.behind = Some(Behind::default()); // a character: gently, a while after the player looked
rig.behind = Some(Behind::vehicle()); // a car: behind its front, a little ahead, wider at speed
ctx.world.insert_resource(rig);
```

A character that runs towards the camera keeps running towards it: the camera
doesn't spin. A vehicle that backs up for a second is seen from the front.
`rig.face(yaw)` looks some way now, after a door or a respawn. For a rig you update
yourself, `rig.follow(camera, &transform, velocity, dt)` takes the place of
`update`. C++: `rig.come_behind(ponko_behind_vehicle())`.

What counts as a wall for the third-person rig: colliders that are fixed or
that the game moves (floors, doors, lifts). Characters and dynamic bodies pass
behind the hero without moving the picture, and so does what hangs on the hero
or on one of those: a sword, a shield. Change it on the rig, in C and C++ too:

- `walls` names the [collision layers](physics.md#collision-layers) that stop the
  camera, instead of all of them: `rig.walls = ["wall", "ground"].into()` lets
  it through leaves and glass.
- `stopped_by_bodies = true` makes characters and dynamic bodies stop it as
  well.

[Shard Grove](shard-grove.md) uses the third-person rig behind its warden
and the orbit rig over its title screen.

### Held items in first person

A first-person game draws the player's weapon, torch or hands close in
front of the eye, and with the player's nose against a wall they would go
into it. Set `ctx.scene3d.view_model` to a `d3::ViewModel` and give each held
model a `d3::HeldItem`: the engine keeps it at its offset from the camera
(+X right, +Y up, -Z ahead) and draws it with a camera of its own, its own
field of view (55° by default, whatever the player's is) and near and far
planes, into the slice of the depth range nearest the eye. Nothing in the
world covers it, and it still hides its own back faces.

```rust
use ponko::d3::{HeldItem, ViewModel};
use ponko::render::{MaterialDesc, MeshData};

ctx.scene3d.view_model = Some(ViewModel::default());
let wood = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x8a5a2b)));
let torch = ctx.gfx.create_mesh(&MeshData::cube(0.1), wood);
// Down and to the right of the eye, half a metre ahead.
ctx.world.spawn((Model::new(torch), HeldItem::at(vec3(0.25, -0.2, -0.5))));
```

The held items are lit by the world's lights and shadows where they are
and are drawn at the end of the main view's color pass: no extra pass or
target. Without a `ViewModel` (the default) none of it exists and nothing
is spent. Change a `HeldItem`'s offset to sway or recoil it.

What is attached to a held item (a scope, a magazine, the parts of a glTF
scene, a knife on a joint of held arms) is drawn with it. So are the text
(`d3::Text`: the rounds left on a rifle), the particles, the ribbons and the
lines attached to it: a flame starts at the torch you see. They stay in front
of the world for as long as they last, so attach what belongs to the item, a
muzzle flash or an ammo counter, and leave what flies off into the world, smoke
or a tracer, on an entity of its own. To put it down,
remove `HeldItem` and give the entity its place in the world, with a body if it
should fall: it is drawn like everything else again, on the `RenderLayers` it
had before.

The editor shows a held item before the eyes of who holds it, 1.6 m above the
place of its prefab; move it there to change how it is held.

What holds, each checked by an offscreen test (most in
`view_model_render_test.rs`):

| Case | What you see |
|---|---|
| Nose against a wall, the item half inside it | The whole item over the wall; the world around it unchanged |
| Text, a line, particles on the item (`tests/held_effects.rs`) | On the item, over the wall, as large as the view model's field of view makes them |
| A cut-out item (`Blend::Cutout`: a grate, leaves, a hand with gaps) | Its holes cut, the world showing through them, with or without multisampling |
| Items whose material has a [stencil](3d-models.md#stencil) (an outlined tool, a scope's lens masking its reticle) | The stencil tested and written as in the world, the items drawn in its `order`: one that marks it before one that tests it; a cut-out one marks only where it is solid |
| A wall nearer than the near plane's distance plus a hundredth of it | Pushed behind the items, so it never cuts into them |
| Temporal antialiasing while the eye turns and walks | An item held still stays put on screen, one that sways moves as far as it sways: no smear |

How: every frame the held items get motion vectors of their own (in a
small pass after the color pass, only with temporal antialiasing on), and
the cut-outs a pipeline of their own, built the first time one is drawn.

The limits: the main camera alone draws them (not window views or target
cameras); ambient occlusion and screen-space reflections leave them out;
depth of field focused far away blurs them; particles on them don't fade
softly where they touch something; see-through (`Blend::Transparent`)
held items write no motion, as see-through surfaces never do. Camera shake and the screen/world
conversions (`world_to_screen`, `screen_to_world`, `screen_to_ground`,
`screen_ray`) are in [Camera, text and UI](camera-ui.md#screen-and-world).

## Scene settings

Every setting for how the 3D world is drawn lives in one place,
`ctx.scene3d`: the `camera`, the `lighting` (sun and shadows), the `sky`
(and fog), `post` (post-processing, resolution, antialiasing), `lod`
(level-of-detail switching) and `passes` (your own compute passes, effects
and extra cameras). Each is a plain struct you change directly; the next
frame draws with the new values. A level can bring its own light, sky and
start camera: see [The look of a level](looks.md). [Graphics quality](3d-quality.md#graphics-quality)
presets and automatic quality are methods on `ctx.scene3d` that write those
same fields. As separate fields, they can be borrowed together:

```rust
# use ponko::prelude::*;
# fn f(ctx: &mut Ctx) {
let s = &mut ctx.scene3d;
s.lighting.shadow_distance = s.camera.far * 0.25; // shadows over the nearest quarter
# }
```
