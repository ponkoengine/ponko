# In 3D

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_3d.rs` runs every recipe. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved. The ground-layer recipe's shader is also drawn by a GPU test
> (`src/render/terrain_height_render_test.rs`, skipped without a GPU).

Clicking a 3D object, walking a character with a third-person camera, with 3D physics (`Game::physics3d`), animating it, and laying a layer on the terrain.

## Click a 3D object

A ray from the camera through the pointer, cast into the 3D physics world: the first collider it hits is what you clicked.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_3d.rs:click_3d}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:click_3d}}
```

</div>
</div>

## Walk with a third-person camera

Walk relative to the camera, which follows from behind and comes in front of walls. `walk_direction` turns the stick into a way along the ground, and `turn_towards` turns the model's front there. See [Which way is forward](../3d.md#which-way-is-forward).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_3d.rs:walk_3d}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:walk_3d}}
```

</div>
</div>

## Animate a character

`load_character` reads a glTF file with a skeleton and clips; after that, say every tick which clip to see. A clip played once lies over what loops, on the whole body or from one joint down, and gives way again ([A character and its clips](../3d-animation.md#a-character-and-its-clips)).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_3d.rs:character}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:character}}
```

</div>
</div>

## Head shots

Give the enemy hit zones, and ask with `QueryFilter::shots()`: the head, torso, arms and legs are where the animation has them. More in [hit zones](../physics3d.md#heads-arms-and-legs-hit-zones).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/hit_zones.rs:head_shot}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:head_shot}}
```

</div>
</div>

## Lay a layer on the ground

A sheet of puddles that lies in the dips of the terrain: a flat grid of vertices whose shader stands each one on the ground (`ponko_terrain_height`), faces it the way the ground faces (`ponko_terrain_normal`) and fades the layer out above the water line. The ground comes from a terrain height map you write the tiles into (see [Terrain height in a shader](../terrain.md#terrain-height-in-a-shader)). The same shader serves snow, wet sand, or a decal that hugs the hills.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_3d.rs:ground_layer}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:ground_layer}}
```

</div>
</div>

The shader is `assets/shaders/ground_layer.wgsl`:

```wgsl
{{#include ../../../assets/shaders/ground_layer.wgsl}}
```

It needs a map made (an error where the GPU can't, which includes a browser): without one the layer lies flat at the height outside the map (0) and shows everywhere. Edit the ground and write the changed rectangle again with `write_terrain_heights_in`, and the puddles follow.
