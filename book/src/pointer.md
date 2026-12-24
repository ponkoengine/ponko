# Click and drag things

> **Maturity: [tested](maturity.md).** Game: none. Tests: `tests/pointer.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the list
> of checks). Graphics: not involved.
> Missing: a reference game that uses it.

The [UI](ui.md) knows what is under the mouse, and `ctx.pointer` knows it for the
sprites and models of the world. It works without physics.

## Click and hover

Give what can be clicked a `Clickable`, and ask for it by a component of yours:

```rust
#[derive(Component)]
struct Tower;

fn towers(ctx: &mut Ctx) {
    for tower in ctx.pointer.clicked::<Tower>() {
        println!("upgrade {tower:?}");
    }
    if let Some(thing) = ctx.pointer.hovered() {
        println!("{thing:?} is under the mouse");
    }
}
# fn setup(ctx: &mut Ctx, picture: Texture) {
ctx.world.spawn((Tower, Sprite::new(picture), d2::Transform::at(vec2(80.0, 60.0)), Clickable::default()));
# }
```

A click is a press and a release on the same thing, with the mouse or a finger. The
cursor is a hand over what can be clicked; `ctx.pointer.cursor_over(None)` leaves it
alone.

- **What is hit.** A sprite where it is drawn, turned and scaled as it is. A 3D
  model by the box around it. `Clickable::size(vec2(48.0, 48.0))` makes a small
  thing easier to hit with a finger, and `Clickable::pixels()` leaves out the
  see-through pixels of a sprite's picture.
- **Which one.** In 2D the one drawn on top, in 3D the nearest, and 2D is in front
  of 3D. In a split screen, the view under the pointer decides.
- **The UI goes first.** Over a button, or while a menu is open, nothing in the
  world is hovered or clicked.
- **When.** It is worked out once a frame, before your systems. A click is there for
  frame systems and for the next simulation tick, once each.
- **What it costs.** Only entities with `Clickable` are looked at.

`clicked_with::<Tower>(MouseButton::Right)` asks for another button, and `clicks()`
has all of them, with the spot that was hit.

## Drag and drop

Add a `Draggable`, and the player can pick it up and move it. The game only says what
happens where it is dropped:

<div class="lang-pair">
<div>

```rust
{{#include ../../tests/cookbook_moving.rs:drag}}
```

</div>
<div>

```cpp
{{#include ../../examples/cpp/cookbook.cpp:drag}}
```

</div>
</div>

A drag begins after 4 pixels (8 for a finger), so a click stays a click. In 2D the
thing moves freely. In 3D it moves over the ground at the height where it was held,
and `Draggable::on_plane(Vec3::Z)` moves it along a wall. When it is removed or hidden
while it is held, the drag just ends. When the window loses the focus, it goes back.
Each finger drags its own.

In an online game, send the drop: where the thing is while it is held is only for the
player who holds it.

## Select with a box

`selection_box` is the box the player draws from an empty spot, and `inside_box`
finds what is in it, in 2D and in 3D:

```rust
#[derive(Component)]
struct Unit { selected: bool }

fn select(ctx: &mut Ctx) {
    let Some(b) = ctx.pointer.selection_box(MouseButton::Left) else { return };
    b.draw(&mut ctx.gfx, Color::WHITE);
    if b.done {
        let chosen = ctx.inside_box::<Unit>(b.rect);
        ctx.world.query::<(Entity, &mut Unit)>().for_each(|(e, u)| u.selected = chosen.contains(&e));
    }
}
```

The [strategy example](https://github.com/ponkoengine/ponko/blob/main/examples/strategy.rs)
selects its units this way. For a menu in the world, see [UI panels in the
world](ui.md).
