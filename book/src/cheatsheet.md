# The calls on one page

<!-- Maturity: not a feature. An overview; each call carries its level on the
     chapter that its heading links to. -->

What nearly every game calls, to look up while you make one. Print it from the
browser: it fits on two sides of paper. A system or a setup function gets
`ctx: &mut Ctx` ([Key concepts](key-concepts.md)), a heading leads to its
chapter, and the engine's checks compile every line.

<div class="cheatsheet">

## [The game](systems.md)

```rust
# #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
# enum Screen { Title, Playing, Paused }
# fn start(_: &mut Ctx) {}
# fn rules(_: &mut Ctx) {}
# fn draw(_: &mut Ctx) {}
use ponko::prelude::*; // and ponko::d2::* or ponko::d3::*

Game::new("My game", 1280, 720) // or Game::from_project(ponko::project!())
    .setup(start)               // once, at the start
    .sim_system(rules)          // 60 times a second: movement, rules
    .system(draw)               // once a picture: input, drawing
    .physics(vec2(0.0, 900.0))  // 2D, y is down; in 3D: .physics3d(…)
    .pixel_art(480, 270)        // small pictures stay sharp
    .state(Screen::Title)       // the screen it begins on
    .run();                     // in a test: .run_headless(600)
```

## [Things in the world](ecs.md)

```rust
# use ponko::d2::*;
# use serde::{Deserialize, Serialize};
#[derive(Component)]
struct Enemy { health: i32 }
#[derive(Resource, Clone, Serialize, Deserialize)] // in saves, and goes back in time
struct Score(u32);                          // one for the whole game: a resource

let crab = ctx.world.spawn((Transform::at(vec2(80.0, 40.0)), Enemy { health: 3 }));
ctx.world.insert(crab, Enemy { health: 5 }); // adds a component, or replaces it
ctx.world.remove::<Enemy>(crab);
ctx.world.set_hidden(crab, true);           // not drawn, nor what is under it
ctx.world.get::<Transform>(crab);           // Option<&Transform>
ctx.world.get_mut::<Enemy>(crab);           // Option<&mut Enemy>
ctx.world.has::<Enemy>(crab);
ctx.world.despawn(crab);

ctx.world.query::<(Entity, &Enemy, &mut Transform)>().for_each(|(e, enemy, t)| {
    t.position.x += 1.0;
    if enemy.health <= 0 {
        ctx.commands.despawn(e);            // in a query: done after the system
        ctx.later.shake_camera(0.3);        // the same, for what needs all of `ctx`
    }
});
ctx.world.insert_resource(Score(0));
ctx.world.resource_mut::<Score>().0 += 10;  // to read: .resource::<Score>()
```

## [Input](input.md)

```rust
ctx.input.key_down(Key::Space);             // held
ctx.input.key_pressed(Key::E);              // went down just now
ctx.input.mouse_pressed(MouseButton::Left);
ctx.input.mouse_pos();                      // in the window
ctx.mouse_world();                          // in the 2D world

// Named actions work with keys and gamepads, and players can change them.
ctx.input.set_action("move", Action::move2d()); // WASD, arrows, stick, d-pad
ctx.input.set_action("jump", Action::button((Key::Space, GamepadButton::South)));
ctx.input.action_axis2("move");             // Vec2
ctx.input.action_pressed("jump");
```

## [Pictures and text in 2D](drawing.md)

```rust
# use ponko::d2::*;
let crab = ctx.gfx.load_texture("crab.png"); // from the folder assets
let place = Transform::at(vec2(80.0, 40.0));
ctx.world.spawn((place, Sprite::new(crab), CameraTarget));
ctx.world.insert_resource(FollowCamera::default()); // follows the CameraTarget
ctx.camera.zoom = 2.0;
ctx.camera.position = vec2(80.0, 40.0);     // without a FollowCamera

// Drawn for one picture, from a system; text is placed on the window:
ctx.gfx.clear(Color::hex(0x8ec8f0));
ctx.gfx.draw_rect(Rect::new(0.0, 0.0, 64.0, 8.0), Color::RED);
ctx.gfx.draw_circle(vec2(50.0, 50.0), 12.0, Color::YELLOW);
ctx.gfx.draw_line(Vec2::ZERO, vec2(50.0, 50.0), 2.0, Color::WHITE);
ctx.gfx.draw_text("Coins: 3", vec2(16.0, 12.0), 28.0, Color::WHITE);
ctx.window_size();
```

## [3D](3d.md)

```rust
# use ponko::d3::*;
let rock = ctx.gfx.load_mesh("rock.glb");
ctx.world.spawn((Transform::at(vec3(0.0, 1.0, 0.0)), Model::new(rock)));
let lamp = PointLight { intensity: 30.0, range: 8.0, ..Default::default() };
ctx.world.spawn((Transform::at(vec3(2.0, 3.0, 0.0)), lamp));
ctx.show_look(Look::Evening, 0.0);          // sun, sky and fog
ctx.scene3d.camera.position = vec3(0.0, 4.0, 8.0);
ctx.scene3d.camera.look_at(Vec3::ZERO);
```

## [Physics](physics.md)

```rust
# use ponko::d2::*;
# #[derive(Component)] struct Coin;
let ball = ctx.world.spawn((
    Transform::at(vec2(80.0, 0.0)),
    RigidBody::dynamic(),                   // falls; without one it stands still
    Collider::circle(8.0),                  // or Collider::rect(vec2(16.0, 8.0))
    Velocity::linear(vec2(60.0, 0.0)),
));
let place = Transform::at(vec2(80.0, 90.0));
ctx.world.spawn((place, Collider::circle(6.0).sensor(), Coin)); // only noticed
let body = Collider::rect(vec2(12.0, 16.0));
ctx.world.spawn((Transform::default(), body, Character::default()));

for coin in ctx.touched_by::<Coin>(ball) {  // began to touch in this step
    ctx.world.despawn(coin);
}
let (from, along) = (Vec2::ZERO, Vec2::X);
ctx.physics.cast_ray(from, along, 300.0, QueryFilter::default()); // first hit
# if let Some(hero) = ctx.world.get_mut::<Character>(ball) {
hero.velocity.x = 110.0;                    // hero: &mut Character
hero.jump(330.0);                           // only from the ground
# }
```

In 3D the same names are in `ponko::d3`, with `Vec3`, and the ray in `ctx.physics3d`.

## [Sound](audio.md)

```rust
let coin = ctx.audio.load_sound("coin.wav");
ctx.audio.play(coin);
let theme = ctx.audio.load_sound("theme.ogg");
let quiet = SoundParams::default().with_volume(0.5).with_looping(true);
let song = ctx.audio.play_ex(theme, quiet);
ctx.audio.stop(song);
```

## [Time](sim-clock.md), [timers](cookbook/time.md) and [chance](determinism.md#random-numbers)

```rust
ctx.time.dt();                              // seconds since the last run
ctx.time.sim_time();                        // seconds of play
ctx.time.pause();                           // .resume(), .is_paused()
ctx.time.set_speed(0.25);                   // slow motion
let mut every = Repeat::new(2.0);           // keep it in a component
if every.due(&ctx.time) > 0 { /* every two seconds */ }
let mut dice = ctx.random().stream(1);
dice.int(1..=6);                            // .range(0.5, 2.0), .chance(0.1)
```

## [Screens](states.md) and [events](events.md)

```rust
# #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
# enum Screen { Title, Playing, Paused }
# #[derive(Clone)]
# struct Died(Vec2);
# fn play(_: &mut Ctx) {}
ctx.set_state(Screen::Playing);             // at the end of this tick
ctx.state::<Screen>();                      // the one it is now
# let _ = Game::new("t", 1, 1).state(Screen::Title)
    .on_enter(Screen::Playing, |ctx: &mut Ctx| ctx.time.resume()) // on the Game
    .on_level(|ctx, level| { ctx.ui.toast(&level.path); }) // a level begins, whichever way it came
    .pause_in(Screen::Paused)
    .add(Phase::AfterPhysics, play.run_if(in_state(Screen::Playing)));

ctx.events.send(Died(Vec2::ZERO));
for died in ctx.events.read::<Died>() {
    println!("at {}", died.0);
}
ctx.quit();
```

## [Menus](ui.md)

```rust
# use ponko::ui::UiLayout;
let menu = ctx.ui.root().layout(UiLayout::centered(300.0, 200.0).gap(12.0)).id();
ctx.ui.title(menu, "My game");
let score = ctx.ui.label(menu, "Best: 0").id();
let play = ctx.ui.button(menu, "Play").focused().id();
ctx.ui.push_modal(menu);                    // shows it, over the game
ctx.ui.clicked(play);                       // true in the frame of the click
ctx.ui.set_text(score, "Best: 12");
ctx.ui.pop_screen();                        // closes it
```

## [Levels](scenes.md), [prefabs](scenes.md#prefabs-with-children) and [saves](storage.md)

```rust
# #[derive(Component, Clone, serde::Serialize, serde::Deserialize)]
# struct Enemy { health: i32 }
# #[derive(Default, serde::Serialize, serde::Deserialize)]
# struct Progress { best: u32 }
ctx.world.reflect::<Enemy>();               // levels and saves may hold it
ctx.load_scene("levels/cave.json")?;        // made in the editor
ctx.spawn_level("cove.tmx", Vec2::ZERO)?;   // made in Tiled or LDtk
ctx.spawn_prefab("prefabs/crab.json", vec2(100.0, 200.0))?;

let saved = ctx.storage.read_json("progress.json");
let progress: Progress = saved.unwrap_or_default();
ctx.storage.write_json("progress.json", &progress)?;
ctx.save_world("quick")?;                   // every reflected component
ctx.load_world("quick")?;
```

</div>
