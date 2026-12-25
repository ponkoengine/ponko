# Importing from Unity

> **Maturity: [tested](maturity.md).** Game: none. Tests: the `ponko_unity`
> crate's tests. Platforms: Linux, macOS and Windows, headless (the workspace
> tests in the list of checks). Graphics: not involved. Missing: a game built
> from an imported project.

`ponko_unity` reads a Unity project and turns its scenes and prefabs into
Ponko [scenes](scenes.md): every drawn mesh becomes a `.glb` with its
materials, its textures become PNGs, and the scene is a `ponko-world`
file of entities with their names, places, models and lights that
`load_scene` loads. It
runs once, as a tool, and writes into your game's `assets/`.

```sh
cargo run --release -p ponko_unity --example import -- \
    MyUnityGame my_game/assets/town town/ Assets/Scenes/Town.unity
```

That writes `my_game/assets/town/Town.json` (load it with
`ctx.load_scene("town/Town.json")`), the meshes in `town/meshes/` and their
textures in `town/meshes/textures/`, then says what it left out and which
shaders the materials used. Give it several scenes or prefabs at once and
they share their meshes and textures; `ONE=all.json` puts all their
entities in one scene. `COLLIDERS=1` brings the colliders too, and `EMPTY=0`
leaves out the objects that draw nothing.

To look around what came out:

```sh
SCENE=town/Town.json cargo run --release --features 3d --example scene_viewer
```

Unity's +Z is Ponko's -Z: everything is mirrored along Z on the way, so a
scene looks the same, and positions and rotations come out in Ponko's
space.

## What comes over

- **Meshes** from mesh assets (`.asset`), FBX and OBJ files (scaled and
  oriented as Unity's model importer does), and Unity's built-in Cube,
  Plane and Quad. Each submesh keeps its material. A model imported with
  **Bake Axis Conversion** has its file's axes (Z-up, say) turned into
  Unity's in the mesh itself, as Unity does, so parts placed one by one
  in a prefab line up.
- **Materials** of URP's Lit, Simple Lit and Unlit shaders, and of other
  shaders that use the same property names: base color and map, normal
  map, metallic and smoothness (packed into glTF's occlusion, roughness
  and metalness image), emission, tiling, cutout, transparency and
  two-sided, plus occlusion. The built-in pipeline's Standard shader (also
  its Specular setup) reads the same way, its Rendering Mode included:
  Cutout, Fade and Transparent. A specular map or color doesn't come over:
  such a material has no metal. A custom shader is drawn as plain PBR by the
  same rules; the report lists the shaders used, so you know which need a
  Ponko [shader](3d-shaders.md) of their own.
- **Textures** from image files, at most as large as their import settings
  allow, and from texture assets saved uncompressed. One that can't be read
  leaves its material without that map and is named in the report with the
  reason: a file Git LFS hasn't fetched yet says to run `git lfs pull`.
- **Prefabs** inside prefabs, with their overrides, baked into one flat
  list of entities placed in the world. An object deleted from an instance
  is left out with everything below it.
- **Models placed straight into a scene or prefab** (FBX and OBJ): every
  object of the file with its mesh and materials, the scene's changes to
  them (moved, switched off, another material, deleted) and what hangs
  from them. `Hierarchy` has them as objects like any other. A model that
  can't be read (a `.blend` file, a file that isn't there) is named in the
  report with the reason; so is a change to something the model no longer
  has. Lights, cameras and far levels of detail (`Rock_LOD1` beside
  `Rock_LOD0`) inside a model file are left out and counted.
- **Names**: every entity has its Unity object's name as
  `EntityName`, so a query for `(&EntityName, &d3::Transform)` finds the
  door.
- **Lights**: point and spot lights as `d3::PointLight` and `d3::SpotLight`,
  and the brightest directional light as the sun of the level's
  [look](looks.md). Their intensities are Unity's times π, which gives the
  same picture on a matte surface.
- **Objects that draw nothing**, such as a spawn point, a sound source or a
  trigger, as an entity with a name and a place. Folders that only hold
  other objects, bones and UI are left out;
  `importer.empty_objects(false)` leaves out all of them.
- **Colliders**, if you ask (`importer.colliders(true)`): box, sphere,
  capsule and mesh colliders become entities with a fixed `d3::RigidBody`
  and a `d3::Collider` ([3D physics](physics3d.md)), the object's scale
  worked into the shape. A mesh collider's mesh is written as a `.glb` and
  named in the scene by file; `ctx.load_scene` makes a triangle mesh of
  it (a convex hull for a convex one), once per mesh and scale, and saving
  the scene names the file again. Unity has no cylinder collider and gives its
  Cylinder a capsule; here it gets a cylinder. Triggers are left out.

Vertex colors are kept only for shaders you name (see below): URP's
shaders ignore them, so most meshes are drawn as Unity draws them without.

Renderers keep their Cast Shadows setting: Off gets a `ShadowMesh` of
none, and Shadows Only (often a simplified stand-in for the shadows of the
pieces around it) becomes a `ShadowMesh` with no `Model`, drawn only into
the shadow maps.

### Levels of detail

A Unity `LODGroup` comes over as a [`LodGroup`](3d-quality.md#levels-of-detail) on one entity placed
at the group's object. Every level keeps its renderers (each placed
relative to the group), its screen-relative height as the level's
`screen_height`, and its `fadeTransitionWidth` as `fade_width` when the group's
Fade Mode is on (and not animated, below). The group's `m_Size` is the `size` and its reference point
the `center`. A renderer's Cast Shadows setting becomes the level's shadow:
a level with a renderer set to Off or Shadows Only casts the shadow of
the right meshes, not the ones it shows.

```rust
# let project = ponko_unity::Project::open("Project")?;
# let mut import = ponko_unity::Importer::new(&project, "out", "");
import.lod_groups(false); // LOD 0 only, the far levels left out
```

A group with **Animate Cross-fading** on fades each change of level over
time, as Unity does: it gets a [`LodFadeTime`](3d-quality.md#levels-of-detail) of half a second,
Unity's default `LODGroup.crossFadeAnimationDuration`. A game sets that
duration from a script, for the whole project, so no file has it: if
yours sets another, tell the importer.

```rust
# let project = ponko_unity::Project::open("Project")?;
# let mut import = ponko_unity::Importer::new(&project, "out", "");
import.lod_fade_time(0.3); // what the game's startup script sets
```

Skinned renderers can't be part of a group: one in LOD 0 stays an entity of
its own, and the ones in far levels are left out (also counted).

FBX and uncompressed Unity `.asset` skinned meshes export inverse bind
matrices and up to four influences per vertex (weights below 0.001 are
dropped, then the largest four are normalized). Mesh assets support legacy
bone weights and VertexData blend channels. Renderer bone references use
the flattened scene's names, hierarchy and overridden rest transforms when
all joints resolve; otherwise the source skeleton is retained (mesh assets
use unnamed bind-pose joints). Characters whose bones stand alike share one
file. Left out, and counted in the report: skinned renderers in far levels of detail, inactive objects and disabled renderers, the built-in
Sphere, Capsule and Cylinder, compressed meshes, and meshes or textures
it can't find or read.

### What never comes over

The report counts each of these by its type (`Rigidbody component`,
`script PlayerController`); the object itself still comes over with its name
and place:

- scripts, and the values set on them;
- cameras, audio sources and listeners, particle systems, trails and lines;
- rigidbodies, joints, character controllers, cloth and nav mesh agents;
- UI (canvases and everything in them) and 3D text;
- Animator controllers (clips come along when you
  [name them](#model-animation)), Timelines;
- area lights, further directional lights, light cookies, light probes,
  reflection probes, baked lightmaps, skyboxes and post-processing volumes;
- the `Terrain` component: read its data [by hand](#terrain);
- the hierarchy itself: entities are placed in the world, not attached to
  each other.

## Your own shaders for imported materials

Materials of the project's own shaders come over as plain PBR. To draw
them with a Ponko [shader](3d-shaders.md) of your own, tell the importer which
shaders those are:

```rust
# let project = ponko_unity::Project::open("Project")?;
# let mut import = ponko_unity::Importer::new(&project, "out", "");
import.custom_shader("Assets/Shaders/Wall.shader"); // as the report lists it
```

Their meshes then keep their vertex colors and UV set 1 (which custom
shaders often read; in Ponko's shaders they're `s.color` and `s.uv1`,
UV set 1 unflipped, as Unity has it), and the importer writes
`materials.json` next to the scenes: each such material by name, with its
shader and every number, color and texture it sets, the textures written
as PNGs. In the game, `loaded_materials(name)` gives every material loaded
from glTF files under that name, with what it was made from, so you can
keep that and change the shader:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/three.rs:loaded_materials}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/guide.cpp:loaded_materials}}
```

</div>
</div>

Call it after the scene (or model) is loaded: models loaded later aren't
in it yet. C: `ponko_ctx_loaded_materials`.

A shader that reads something else per vertex, such as a second UV set,
can have it put in the vertex colors instead, which is what Ponko's
shaders get per vertex besides one UV set:

```rust
# let project = ponko_unity::Project::open("Project")?;
# let mut import = ponko_unity::Importer::new(&project, "out", "");
// A river shader with its flow in UV set 1: speed up to 4, foam 0 to 1.
import.vertex_colors("Assets/Shaders/River.shader", |mesh, v| {
    let [speed, foam] = mesh.uvs[1].get(v).copied().unwrap_or_default();
    [speed / 4.0, foam, 0.0, 1.0]
});
```

Each channel keeps 8 bits, from 0 to 1, so scale values into that range
and back in the shader.

## Model animation

Skinned FBX models export their takes as glTF animations targeting the same
nodes as the skin. Local translation, quaternion rotation and scale are
sampled at the file's frame rate, including clip endpoints and source key
times. Constant tracks use STEP interpolation; other sampled tracks use
LINEAR. The axis conversion, import scale and Z mirror match the rest pose.

The takes' blend shape curves come along as morph weights, for meshes with a
skin and without one, so a face animated in the model file moves. A take that
moves a whole object without a skin, and animated properties such as
visibility, are left out and named in the import report.

The model's `.fbx.meta` `clipAnimations` entries select a take (`takeName`)
and slice `firstFrame` through `lastFrame` into named clips. Each clip starts
at zero seconds. Without entries, every take exports under its take name.
Loop flags are preserved as animation `extras.loop`; the player chooses
whether to repeat playback. Renderer bone references preserve joint order,
and `m_RootBone` supplies the glTF skeleton root. Missing bone references
retain the unresolved model bones while applying the resolved scene bones.

Standalone `.anim` clips (text or binary serialized) also import:

```rust
# let project = ponko_unity::Project::open("Project")?;
# let mut import = ponko_unity::Importer::new(&project, "out", "");
let clips = [ponko_unity::AnimationClip::read("Assets/Walk.anim")?];
import.animation_clips(clips); // before importing scenes / exporting cached meshes
```

Clips target each exported skin's root (empty path) and child names along
slash-separated Transform paths. Unresolved or ambiguous paths are reported.
`AnimationClip::append_to_skin` also attaches clips directly to a `MeshSkin`
in Unity space. The importer uses the same glTF writer and Z mirror as FBX.
Quaternion, position, scale and Euler curves use cubic Hermite sampling at
`m_SampleRate`, including keys and endpoints; Euler rotations use Unity's
Z-X-Y order. Clip settings select start/stop times (output starts at zero)
and preserve the loop flag. Infinite tangents evaluate as steps; fully step
tracks use glTF STEP. Mixed step/smooth tracks use sampled LINEAR, so jumps
between samples are approximated. Weighted tangents are approximated as
unweighted Hermite and reported.

### Which curves a clip uses

A clip saved by the editor usually carries two copies of its animation: the
curves you authored (`m_PositionCurves`, `m_RotationCurves`, `m_ScaleCurves`,
`m_EulerCurves`, the editor's per-property `m_EditorCurves` such as
`m_LocalPosition.x` and `m_EulerEditorCurves`, and blend-shape float curves)
and the runtime data Unity bakes from them (`m_MuscleClip` with
`m_ClipBindingConstant`). When there are authored curves, the importer uses
them and ignores the baked copy. Properties that a per-property curve leaves
out keep their rest pose: a clip that only animates `m_LocalPosition.x`
leaves y and z alone. Where plain transform curves and per-property curves
describe the same target, the plain ones win.

A clip without authored curves is decoded from the baked data:

- **Streamed**, **dense** and **constant** curves: cubic keys per time,
  samples at a fixed rate (linear between frames), and single values. Their
  channels are bound to targets through the clip's `genericBindings`: the
  CRC-32 of a transform's slash-separated path (below the node the clip is
  applied to) and an attribute (position, rotation, scale or Euler angles).
  Hash and node must match exactly; unmatched or ambiguous paths are
  reported.
- **Compressed** rotation curves (`m_Compressed`, bit-packed keys).
- **Blend shapes** in baked data are only identified by a hash of their
  name. The importer matches it against the blend shapes of the mesh being
  exported (`AnimationClip::with_blend_shape_names` does the same for
  your own use); unmatched ones are reported.

Binary serialized clips (Unity's *Mixed* or *Binary* asset serialization,
2022 or newer, saved by the editor with type trees) read into the same
fields, so they behave like their text twins. `AnimationClip::read` picks
the format; `parse` takes text and `parse_binary` bytes.

What does not import: float curves on anything but blend shapes and
humanoid muscles, object reference curves, weighted tangents
(approximated), animation events and Animator controllers are skipped and
reported or not imported yet. The compressed-curve tangent layout and the
baked decoders are checked against synthetic data built from the formats'
public descriptions, not against every Unity version's output.

### Humanoid clips

A clip made for a humanoid Avatar (a model whose Rig is Humanoid) moves
muscles, not bones: `Left Arm Down-Up`, `Spine Twist Left-Right`,
`LeftHand.Index.1 Stretched` and the rest of Unity's 95, plus the body's
position and rotation (`RootT`, `RootQ`). The importer turns them into
rotations of the bones of the skeleton it exports them onto, so what comes
out is an ordinary clip for that skeleton, which the engine's
[retargeting](3d-animation.md#retargeting-humanoid-animations) can then move onto other humanoids.

It needs an avatar: which of the skeleton's nodes plays each human bone
(`Hips`, `LeftUpperArm`, `Left Index Proximal`, ...). For each skin it
takes, in order:

1. the avatar of the model the character's `Animator` names (`m_Avatar`):
   the model's `.meta`, whose `humanDescription` Unity writes when its Rig
   is Humanoid, with any limits changed in its Muscles & Settings and its
   reference pose;
2. the avatar of the model the mesh comes from, the same way;
3. the one you give the importer, `importer.humanoid_avatar(avatar)`;
4. one found by the nodes' names: Unity's own bone names, and the common
   `LeftUpLeg`, `LeftForeArm`, `LeftToeBase`, `Spine1`, `LeftHandIndex1`
   style, after any `prefix:`.

Without one that has the required bones (hips, spine, head, and both arms
and legs down to the hands and feet), the clip's humanoid curves are
reported and left out.

```rust
# let project = ponko_unity::Project::open("Project")?;
# let mut import = ponko_unity::Importer::new(&project, "out", "");
use ponko_unity::HumanoidAvatar;
let meta = std::fs::read_to_string("Project/Assets/Hero.fbx.meta")?;
let mut avatar = HumanoidAvatar::from_meta(&meta)?.unwrap_or_default();
avatar.set_bone("UpperChest", "spine_03")?; // one the Avatar left out
import.humanoid_avatar(avatar);
import.animation_clips([ponko_unity::AnimationClip::read("Assets/Wave.anim")?]);
```

`AnimationClip::append_to_skin_with_avatar` does the same for a skin of
your own, and `is_humanoid` says whether a clip needs an avatar.

How a muscle becomes a rotation:

- A muscle's value, from -1 to 1, scales its limits: `value * max`
  degrees above 0, `-value * min` below, with Unity's default limits or the
  Avatar's own. Each bone turns about itself (twist) and across itself
  (two swings), twist first.
- The angles are measured from Unity's zero pose, which isn't a T-pose
  (arms lowered and forward, elbows and knees bent). The importer takes the
  skeleton's rest pose (or the Avatar's reference pose) as a T-pose, whose
  muscle values it knows: arm down-up 0.4, arm front-back 0.3, forearm
  stretch 1, upper leg front-back 0.6, lower leg stretch 1, the rest 0. A
  rig that rests in another pose (an A-pose) says so with
  `avatar.set_rest_muscle("Left Arm Down-Up", 0.0)`.
- The axes come from the rest pose, the character facing +Z with +Y up as
  Unity's avatars do: each bone's direction (towards the next human bone, or
  its child), the body's sideways axis for bends to the front and back, its
  forward axis for raising arms. So joint names and joint axes may differ
  from Unity's own. "Up" is up in the whole model: a mesh object turned and
  scaled in it, as in files from Blender, changes nothing.
- The body's position goes to the hips, scaled by the hips' rest height
  (Unity's human scale); its rotation turns the hips from their rest. Set
  the `Animator`'s `root_joint` to the hips for root motion.
- A muscle without a curve is 0, as in Unity: that is the zero pose, not
  the rest pose, for the bones listed above. Transform curves in the same
  clip win on the nodes they animate.

What doesn't come over: IK goal curves (`LeftFootT`, `LeftHandQ`, ...),
motion curves and translation degrees of freedom (reported), an Avatar's
per-bone center offsets and twist distribution (Arm Twist, Leg Twist,
...), and humanoid curves found only in a clip's baked runtime data,
which names muscles by index: such a clip is an error (or, next to
transform curves, reported), so resave it from the editor. The muscle axes,
limits and T-pose values follow Unity's published muscle names and default
limits and are checked on synthetic skeletons and clips, not against
Unity's own playback: compare a clip against Unity before relying on exact
angles, and adjust with `set_limits` and `set_rest_muscle`.

## Terrain

Unity terrain (`TerrainData`, text or binary) reads as a
`UnityTerrain`: its heights in world units, already in Ponko's row order,
ready for a [terrain tile](terrain.md), and the layers painted on it with
their weight maps.

```rust
# let ground = ctx.gfx.default_material();
let file = ponko_unity::UnityFile::read("MyUnityGame/Assets/Terrain/Hills.asset")?;
let data = file.of_class(156).next().expect("a TerrainData");
let hills = ponko_unity::UnityTerrain::from_object(data)?;
// In the game (or written to a file the game reads):
let tile = ctx.gfx.create_terrain_tile(&hills.heights, hills.size, ground);
let [x, y, z] = hills.corner([0.0, 0.0, 0.0]); // the Unity Terrain's position
ctx.world.spawn((ponko::d3::Transform::at(vec3(x, y, z)), tile));
```

The weight maps are `Texture2D`s in the same file: read them with
`UnityTexture` and their rows already line up with the tile.

## When an import fails

Every importer call that can fail returns `ponko_unity::Error`. Don't read
its text to decide what to do: ask it. `error.kind()` is an `ErrorKind`:

| Kind | Means | Example |
|---|---|---|
| `Io` | a file or folder couldn't be read or written | the file is missing |
| `Decode` | the data isn't well formed | bad YAML, a truncated binary asset |
| `Unsupported` | well formed, but something the importer doesn't handle | an asset older than Unity 2022, compressed meshes and textures |
| `Invalid` | it parses but doesn't make sense | a missing field, a reference to nothing, prefabs nesting in a loop, a folder with no `Assets` |
| `Other` | anything else | |

`error.path()` is the file when one is known, `error.line()` the line of a
text file, and `error.message()` the cause without either; printing the error
gives all three. For an `Io` error, `std::error::Error::source` is the
`std::io::Error`, so its `kind()` (`NotFound`, `PermissionDenied`, ...) is
there too. `ErrorKind` is `#[non_exhaustive]`: keep a `_` arm.

```rust
use ponko_unity::{ErrorKind, UnityFile};

match UnityFile::read("MyUnityGame/Assets/Scenes/Town.unity") {
    Ok(file) => println!("{} objects", file.objects.len()),
    Err(e) if e.kind() == ErrorKind::Io => println!("can't open {:?}", e.path()),
    Err(e) if e.kind() == ErrorKind::Unsupported => println!("resave it in a newer editor: {e}"),
    Err(e) => println!("{e}"), // Decode and Invalid name the line when they know it
}
```

## From C and C++

The importer is a Rust tool: run it once, as above. What it writes are
ordinary scene, glTF and PNG files, which C and C++ games load with
`ctx.load_scene(path)` (C: `ponko_ctx_load_scene`) like any other.
