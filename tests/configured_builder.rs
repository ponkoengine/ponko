use ponko::prelude::*;

#[test]
fn every_consuming_configuration_builder_is_forwarded() {
    // Scan signatures, including feature-gated methods, so a future Game builder
    // addition fails this test until ConfiguredGame forwards it as well.
    let source = include_str!("../src/game.rs");
    let game = source
        .split("impl Game {")
        .nth(1)
        .unwrap()
        .split("\n}\n")
        .next()
        .unwrap();
    let configured = source
        .split("impl ConfiguredGame {")
        .nth(1)
        .unwrap()
        .split("\n}\n")
        .next()
        .unwrap();
    for declaration in game.split("pub fn ").skip(1) {
        let signature = declaration.split('{').next().unwrap();
        let name = signature.split(['(', '<']).next().unwrap();
        if signature.contains("-> Self") && name != "new" {
            assert!(
                configured.contains(&format!("pub fn {name}(")) || configured.contains(&format!("pub fn {name}<")),
                "ConfiguredGame must forward Game::{name}"
            );
        }
    }
}

#[test]
fn configuration_after_setup_changes_the_simulation() {
    let world = Game::new("configured", 1, 1)
        .setup(|ctx| ctx.world.insert_resource(0_u32))
        .fixed_hz(20)
        .vsync(false)
        .fullscreen(false)
        .app_id("configured-test")
        .parallel_systems(false)
        .parallel_systems_env(false)
        .parallel_threshold(std::time::Duration::ZERO)
        .spatial_grid(16.0)
        .hot_reload(false)
        .inspector(false)
        .control_endpoint(false)
        .input_injection(false)
        .add(Phase::AfterPhysics, |ctx: &mut Ctx| {
            assert!((ctx.time.dt() - 0.05).abs() < 1e-6);
            *ctx.world.resource_mut::<u32>() += 1;
        })
        .try_run_headless(2)
        .unwrap();
    assert_eq!(*world.resource::<u32>(), 2);
}

#[cfg(feature = "physics")]
#[test]
fn physics_can_follow_setup() {
    Game::new("physics", 1, 1)
        .setup(|_| {})
        .physics(vec2(0.0, -9.8))
        .run_headless(1);
}
#[cfg(feature = "physics3d")]
#[test]
fn physics3d_can_follow_setup() {
    Game::new("physics", 1, 1)
        .setup(|_| {})
        .physics3d(vec3(0.0, -9.8, 0.0))
        .run_headless(1);
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Screen {
    Title,
    Playing,
}

/// What the systems of a configured game saw, in order.
#[derive(Default)]
struct Log(Vec<String>);

fn log(ctx: &mut Ctx, line: impl Into<String>) {
    ctx.world.resource_mut::<Log>().0.push(line.into());
}

#[test]
fn states_and_their_enter_and_exit_work_can_follow_setup() {
    let world = Game::new("states", 1, 1)
        .setup(|ctx| ctx.world.insert_resource(Log::default()))
        .state(Screen::Title)
        .on_enter(Screen::Title, |ctx: &mut Ctx| log(ctx, "enter title"))
        .on_exit(Screen::Title, |ctx: &mut Ctx| log(ctx, "exit title"))
        .on_enter(Screen::Playing, |ctx: &mut Ctx| log(ctx, "enter playing"))
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 2 {
                ctx.set_state(Screen::Playing);
            }
        })
        .run_headless(3);
    assert_eq!(
        world.resource::<Log>().0,
        ["enter title", "exit title", "enter playing"]
    );
    assert_eq!(*world.resource::<ponko::state::State<Screen>>().get(), Screen::Playing);
}

#[test]
fn systems_can_be_removed_ordered_and_split_after_setup() {
    let mut game = Game::new("schedule", 1, 1);
    let first = game.add_system(Phase::AfterPhysics, |ctx: &mut Ctx| log(ctx, "first"));
    let second = game.add_system(Phase::AfterPhysics, |ctx: &mut Ctx| log(ctx, "second"));
    let gone = game.add_system(Phase::AfterPhysics, |ctx: &mut Ctx| log(ctx, "gone"));
    let world = game
        .setup(|ctx| ctx.world.insert_resource(Log::default()))
        .remove(gone)
        .order(first, second)
        .barrier(Phase::AfterPhysics)
        .add(Phase::AfterPhysics, |ctx: &mut Ctx| log(ctx, "after the barrier"))
        .run_headless(1);
    assert_eq!(world.resource::<Log>().0, ["first", "second", "after the barrier"]);
}

#[test]
fn console_commands_and_variables_can_follow_setup() {
    use ponko::console::{Console, ConsoleArg, ConsoleType, ConsoleValue};
    let world = Game::new("console", 1, 1)
        .setup(|ctx| ctx.world.insert_resource(Log::default()))
        .developer_console(true)
        .console_key(Key::F1)
        .console_command(
            "double",
            "Doubles a number",
            &[ConsoleArg::new("n", ConsoleType::Integer)],
            |_, args| match args {
                [ConsoleValue::Integer(n)] => Ok((n * 2).to_string()),
                _ => unreachable!("arguments are checked before the command runs"),
            },
        )
        .console_variable("god_mode", "Nothing hurts", ConsoleValue::Bool(false))
        .sim_system(|ctx: &mut Ctx| {
            let doubled = Console::run(ctx, "double 21").unwrap();
            let before = Console::run(ctx, "god_mode").unwrap();
            let set = Console::run(ctx, "god_mode true").unwrap();
            log(ctx, format!("{doubled} {before} {set}"));
        })
        .run_headless(1);
    assert_eq!(world.resource::<Log>().0, ["42 false true"]);
}

#[test]
fn debug_toggles_control_methods_and_plugins_can_follow_setup() {
    struct Marker;
    impl Plugin for Marker {
        fn build(&self, game: Game) -> Game {
            game
        }
    }
    let game = Game::new("tools", 1, 1)
        .setup(|ctx| ctx.world.insert_resource(Log::default()))
        .plugin(Marker)
        .debug_draw(true)
        .debug_toggle("arena.paths", true)
        .control_method("arena.ping", "answers pong", |_, _| Ok(serde_json::json!("pong")));
    assert!(game.has_plugin(std::any::type_name::<Marker>()));
    assert!(!game.has_plugin("some::OtherPlugin"));
    let world = game
        .sim_system(|ctx: &mut Ctx| {
            let toggled = ctx.debug.toggled("arena.paths");
            let report: serde_json::Value = serde_json::from_str(&ctx.capabilities_json()).unwrap();
            let method = report["methods"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["name"] == "arena.ping");
            log(ctx, format!("toggled {toggled}, method {method}"));
        })
        .run_headless(1);
    assert_eq!(world.resource::<Log>().0, ["toggled true, method true"]);
}

#[test]
fn headless_frame_time_and_asset_limits_can_follow_setup() {
    use ponko::assets::{ImageLimits, PackLimits};
    let world = Game::new("limits", 1, 1)
        .setup(|ctx| ctx.world.insert_resource(Log::default()))
        .fixed_hz(50)
        .headless_frame_duration(std::time::Duration::from_millis(125))
        .image_limits(ImageLimits::new(512, 1 << 20))
        .pack_limits(PackLimits::default())
        .system(|ctx: &mut Ctx| {
            let limits = ctx.assets.image_limits() == ImageLimits::new(512, 1 << 20);
            let line = format!("{} {} {limits}", ctx.time.frame_dt(), ctx.time.sim_dt());
            log(ctx, line);
        })
        .run_headless(2);
    assert_eq!(world.resource::<Log>().0, ["0.125 0.02 true", "0.125 0.02 true"]);
}
