# Bodies and collisions

> **Maturity: [tested](../maturity.md).** Game: none. Tests:
> `tests/cookbook_physics.rs` runs every recipe. Platforms: Linux, macOS and
> Windows, headless (the workspace tests in the list of checks). Graphics: not
> involved.

Damage on contact, a knockback, line of sight, clicking a body and a platformer's walk and jump, with 2D physics (`Game::physics`).

## Damage on contact

`ctx.touches::<Hazard, Health>()` gives every pair that began to touch, once, with the hazard first. C++ has the events underneath: look at both orders of the pair, because you do not know which one is the hazard.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_physics.rs:contact_damage}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:contact_damage}}
```

</div>
</div>

## Knock something back

An impulse is mass times the speed you want, so the same call works on a crate and on a crab.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_physics.rs:knockback}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:knockback}}
```

</div>
</div>

## Line of sight

Cast a ray from the looker to the target, ignoring the looker itself. If the first thing it hits is the target, nothing is in between.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_physics.rs:line_of_sight}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:line_of_sight}}
```

</div>
</div>

## Click a body to select it

Give what can be clicked a `Clickable`: of several under the pointer, the one drawn on top is clicked, whatever their bodies are. A click on empty ground selects nothing. More in [Click and drag things](../pointer.md).

`ctx.physics.overlap_point` finds every collider at a point, in no particular order.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_physics.rs:click_body}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:click_body}}
```

</div>
</div>

## A platformer player

Give the player a [`d2::Character`](../physics.md#a-character-that-runs-and-jumps) next to its collider, set how fast it runs, and call `jump` when the button is pressed. The physics step does the rest: gravity, slopes, steps, moving platforms and standing on ledges.

A jump that works only on the exact tick the player touches the ground feels unfair, so `jump` has two small windows. *Coyote time* lets the player jump for a moment after running off a ledge. The *jump buffer* remembers a press that came just before landing, and jumps on landing. Both are a tenth of a second; change `coyote_time` and `jump_buffer` on the character, or set them to 0. One press is one jump. Letting go of the button early cuts the jump short, which is the last line of the recipe.

<div class="lang-pair">
<div>

```rust
{{#include ../../../tests/cookbook_physics.rs:platformer}}
```

</div>
<div>

```cpp
{{#include ../../../examples/cpp/cookbook.cpp:platformer}}
```

</div>
</div>
