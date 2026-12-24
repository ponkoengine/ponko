# Fighting and collecting

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_gameplay.rs` runs every recipe. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved.

Bullets, coins, damage, health bars, waves, enemies and loot. These are plain components and systems; nothing needs physics.

## Shoot bullets

A gun that fires while the key is held, but no faster than its cooldown allows. The bullet is spawned with a command, and `spawn` hands back the new entity at once, so it can be given more components straight away.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:shoot}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:shoot}}
```

</div>
</div>

## Bullets that fly and expire

Each bullet moves along its velocity. The `Lifetime` it was spawned with takes it out of the world when its time is up. Without that, a game that shoots all day ends up simulating a million bullets that left the screen long ago.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:bullet_life}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:bullet_life}}
```

</div>
</div>

## Pick up coins

The spatial grid files every entity with a `Transform`, so "what is near the player" is a lookup instead of a loop over every coin. Picking up is a despawn and a count.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:pickup}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:pickup}}
```

</div>
</div>

## Damage and death

Anything that hurts sends a `Damage` event; one system keeps the books. A second one sends `Died` and removes whatever ran out of hit points, so other systems (loot, score, sound) can listen for `Died` without knowing who killed what. `Died` carries the place: by the time they hear of it, the entity is gone.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:damage}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:damage}}
```

</div>
</div>

## Invincibility frames after a hit

After a hit the player cannot be hurt for a moment, and blinks so that you can see it. A hit uses up a cooldown, and only a hit that finds it ready counts. A second system makes the sprite faint in every other phase of a tenth of a second while the cooldown runs. The recipe reuses `Health` and `Damage` from the recipe above.

Rust only for now: the C++ half has not been written.

```rust
{{#include ../../../tests/cookbook_gameplay.rs:invincibility}}
```

## Damage numbers that float up

Every hit puts its number where the target stands. The number is a text in the world, with an outline so that it can be read over anything. A [tween](../tweens.md) moves it up and fades it, then takes it away, so nothing else has to look after it. The recipe reads the `Damage` events of "Damage and death". For a critical hit, give the text a bigger size or another colour.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:damage_numbers}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:damage_numbers}}
```

</div>
</div>

In 3D, use `d3::Text` as a billboard, with its size in metres. For a number that keeps its size on the screen when the camera zooms, [pin a label](../ui.md) of the UI to the target, `.for_seconds(0.8)`.

## Draw a health bar

A bar is two rectangles: the empty bar and a part of it in proportion to the health. It is drawn in world units, so it follows the unit and the camera.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:health_bar}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:health_bar}}
```

</div>
</div>

## Waves of enemies

When the field is clear, the next wave comes, with one more enemy each time. The positions come from a random generator seeded with the wave's number, so every run has the same waves, however long the player took. For new ones in every run, take `ctx.random()`.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:waves}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:waves}}
```

</div>
</div>

## An enemy that chases the player

Step towards the player every tick, and stop at arm's length so the enemy does not walk into the player.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:chase}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:chase}}
```

</div>
</div>

## A guard that patrols and gives chase

The guard goes along a [path](../paths.md), chases when the player comes near, and finds the shortest way back to its path when they leave. The path is an entity of its own, drawn in the editor or made in code, and several guards can share it. In C++, which has no paths yet, the guard walks between two points.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:patrol}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:patrol}}
```

</div>
</div>

## Drop loot when something dies

Each death may leave a coin behind, with a chance. It listens for `Died` from the damage recipe. The luck comes from the game's random stream, so a replay drops the same things.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:loot}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:loot}}
```

</div>
</div>

## Doors, chests and people

"Press E" for everything that can be used. `Usable` goes on the thing, `Uses` with the name of an action on the player's character, and the event `Used` says who used what. The engine picks the thing that is meant and shows `[E] Open` over it, with the button's picture once a gamepad is in use.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/interact.rs:interact}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:interact}}
```

</div>
</div>

The recipe is in 2D; with a `d3::Transform` the same components work in 3D.

- **Which one is meant.** Of the things within reach, the one nearest to where the user looks, weighted by the distance. In 3D it looks where its model's front points, or, with a `FirstPersonCamera` that follows it, where the camera looks, and then only what is in front of the camera counts. Looking at any height of a thing with a collider is enough, a person's face as well as their feet; without one say how high it is with `height(1.8)`. In 2D it looks the way it moved last. `uses.looking = Some(direction)` sets it, for a game where one aims with the mouse. The thing picked last stays until another is a fifth better, so the prompt doesn't jump between two.
- **Walls.** With [physics](../physics.md) a thing behind something solid isn't offered. `Usable::through_walls()` is for a switch behind glass.
- **How far.** 2 units in 3D and 48 pixels in 2D, from one position to the other, or `within(distance)`.
- **The prompt** is a node of `ctx.ui` in the [theme](../ui-widgets.md), and hides while a menu has the keyboard. Its text can be a key of the [string tables](../localization.md), and `height(1.5)` sets how high it stands. For one of your own say `Uses::on("interact").without_prompt()` and draw it over `uses.target()`.
- **Nothing to do.** `usable.enabled = false` for a chest that is locked for now. A thing that goes away or is switched off while its button is held isn't used.
- **Two players on one screen** have a `Uses` each: `Uses::on("interact").player(1)` is used with the second player's own device and shows their button, in `views[0]`.
- **Online** the server decides. Give the characters a `Uses` there and set `uses.down` every tick from the player's input. On the player's own machine a `Uses` on the character shows the prompt; `Used` isn't sent for a copy of a server entity.

## A puff of smoke when something dies

`play_effect` plays a particle effect once, and its entity goes away by itself when the last particle is gone. The same settings look a little different each time. In 3D it is the same call with `d3::ParticleSettings` and a `Vec3`; `.facing(hit.normal)` turns sparks away from a wall, and `.attached_to(torch)` lets an effect follow something. See [Effects that play once](../drawing.md#effects-that-play-once).

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_gameplay.rs:effect}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:effect}}
```

</div>
</div>
