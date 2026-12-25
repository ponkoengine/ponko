//! A press or a release is one event: simulation systems see it in exactly
//! one tick and frame systems in exactly one frame, however the frame rate
//! and the tick rate mix. Driven without a window (`frame_timing`,
//! `begin_frame`, `run_systems`, then the input's end of frame), as
//! `window.rs` does each frame.

use super::*;
use crate::actions::{Action, ActionMap, AxisBinding, ButtonBinding, InputEvent, PressedInput};
use crate::input::{Gamepad, GamepadButton, Gesture, GestureAxis, ImeEvent, Input, Key, MouseButton, TouchPhase};

const PAD: Gamepad = Gamepad::from_slot(0).unwrap();

/// What one kind of system saw, added up over the run.
#[derive(Debug, Clone, Default, PartialEq)]
struct Totals {
    /// How often each source read as pressed: key, mouse, gamepad, joystick,
    /// the "jump" action, `pressed_this_frame` (keys), a tap, a stick push.
    pressed: [u32; 8],
    /// The same for the releases of the first five.
    released: [u32; 5],
    wheel: f32,
    motion: Vec2,
    delta: Vec2,
    drag: f32,
    typed: String,
    connected: u32,
    disconnected: u32,
}

impl Totals {
    fn add(&mut self, input: &Input) {
        let joystick = input.joysticks().first().copied();
        let count = |on: bool| u32::from(on);
        let pressed = [
            input.key_pressed(Key::Space),
            input.mouse_pressed(MouseButton::Left),
            input.gamepad_pressed(PAD, GamepadButton::South),
            joystick.is_some_and(|j| input.joystick_pressed(j, 3)),
            input.action_pressed("jump"),
            input
                .pressed_this_frame()
                .any(|p| p == PressedInput::Button(ButtonBinding::Key(Key::Space))),
            input.gesture_events().iter().any(|g| g.gesture == Gesture::Tap),
            input.pressed_this_frame().any(|p| p.axis().is_some()),
        ];
        for (total, on) in self.pressed.iter_mut().zip(pressed) {
            *total += count(on);
        }
        let released = [
            input.key_released(Key::Space),
            input.mouse_released(MouseButton::Left),
            input.gamepad_released(PAD, GamepadButton::South),
            joystick.is_some_and(|j| input.joystick_released(j, 3)),
            input.action_released("jump"),
        ];
        for (total, on) in self.released.iter_mut().zip(released) {
            *total += count(on);
        }
        self.wheel += input.mouse_wheel().y;
        self.motion += input.mouse_motion();
        self.delta += input.mouse_delta();
        self.drag += input.action_axis("slide");
        self.typed.push_str(input.typed_text());
        self.connected += input.gamepads_connected().count() as u32;
        self.disconnected += input.gamepads_disconnected().count() as u32;
    }
}

#[derive(Default)]
struct Seen {
    ticks: Totals,
    frames: Totals,
}

/// A game that counts what its simulation and frame systems see.
fn game() -> (Game, Ctx) {
    let game = Game::new("t", 1, 1)
        .remove(Systems::ANIMATE_SPRITES)
        .remove(Systems::DRAW_TILEMAPS)
        .remove(Systems::DRAW_SPRITES)
        .remove(Systems::DRAW_PARTICLES)
        .sim_system(|ctx: &mut Ctx| ctx.world.resource_mut::<Seen>().ticks.add(&ctx.input))
        .system(|ctx: &mut Ctx| ctx.world.resource_mut::<Seen>().frames.add(&ctx.input));
    let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
    ctx.world.insert_resource(Seen::default());
    let mut map = ActionMap::default();
    map.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
    let slide = AxisBinding::Gesture {
        axis: GestureAxis::DragX,
        scale: 1.0,
    };
    map.set("slide", Action::Axis(vec![slide]));
    ctx.input.set_actions(map);
    (game, ctx)
}

/// One frame as the window loop runs it; returns how many ticks it ran.
fn window_frame(game: &mut Game, ctx: &mut Ctx, clock: &mut Clock, frame_dt: f64) -> u64 {
    let before = ctx.time.sim_tick();
    let timing = frame_timing(clock, ctx, frame_dt);
    ctx.begin_frame(timing);
    game.run_systems(ctx, timing.fixed_steps);
    ctx.input.end_frame();
    ctx.time.sim_tick() - before
}

#[test]
fn a_jump_read_in_a_simulation_system_happens_once_per_press_at_144_and_at_20_fps() {
    struct Jumps(u32);
    for fps in [144.0, 20.0] {
        let (game, mut ctx) = game();
        let mut game = game.sim_system(|ctx: &mut Ctx| {
            if ctx.input.key_pressed(Key::Space) {
                ctx.world.resource_mut::<Jumps>().0 += 1;
            }
        });
        ctx.world.insert_resource(Jumps(0));
        let mut clock = Clock::new(60);
        for press in 0..100 {
            ctx.input.feed(InputEvent::Key(Key::Space, true));
            window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
            ctx.input.feed(InputEvent::Key(Key::Space, false));
            for _ in 0..4 + press % 3 {
                window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
            }
        }
        assert_eq!(ctx.world.resource::<Jumps>().0, 100, "at {fps} fps");
    }
}

#[test]
fn movement_wheel_text_and_gestures_reach_the_ticks_once_at_any_frame_rate() {
    for fps in [144.0, 60.0, 20.0] {
        let (mut game, mut ctx) = game();
        let mut clock = Clock::new(60);
        for frame in 0..60_u16 {
            ctx.input.feed(InputEvent::MouseWheel(Vec2::new(0.0, 1.0)));
            ctx.input
                .feed(InputEvent::MouseMove(Vec2::new(f32::from(frame) + 1.0, 0.0)));
            ctx.input.add_mouse_motion(Vec2::new(2.0, 1.0));
            ctx.input.feed_ime(ImeEvent::Commit("é".into()));
            window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
        }
        // A drag of 60 pixels, then a tap.
        ctx.input.feed(InputEvent::touch_start(1, Vec2::new(100.0, 100.0)));
        for x in 1..=20_u8 {
            let at = Vec2::new(100.0 + 3.0 * f32::from(x), 100.0);
            ctx.input.feed(InputEvent::touch_move(1, at));
            window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
        }
        ctx.input.feed(InputEvent::Touch {
            id: 1,
            phase: TouchPhase::Cancelled,
            position: Vec2::new(160.0, 100.0),
        });
        ctx.input.feed(InputEvent::touch_start(2, Vec2::new(10.0, 10.0)));
        ctx.input.feed(InputEvent::touch_end(2, Vec2::new(10.0, 10.0)));
        for _ in 0..4 {
            window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
        }
        let seen = ctx.world.resource::<Seen>();
        for (who, t) in [("ticks", &seen.ticks), ("frames", &seen.frames)] {
            assert_eq!(t.wheel, 60.0, "{who} at {fps} fps");
            assert_eq!(t.motion, Vec2::new(120.0, 60.0), "{who} at {fps} fps");
            assert_eq!(t.delta, Vec2::new(60.0, 0.0), "{who} at {fps} fps");
            assert_eq!(t.typed, "é".repeat(60), "{who} at {fps} fps");
            assert_eq!(t.drag, 60.0, "{who} at {fps} fps");
            assert_eq!(t.pressed[6], 1, "one tap: {who} at {fps} fps");
        }
    }
}

#[test]
fn input_a_frame_system_feeds_is_seen_by_the_next_tick() {
    let (game, mut ctx) = game();
    let mut game = game.system(|ctx: &mut Ctx| {
        if ctx.time.frame() == 2 {
            ctx.input.feed(InputEvent::Key(Key::Space, true));
        }
    });
    let mut clock = Clock::new(60);
    for _ in 0..5 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / 60.0);
    }
    assert_eq!(ctx.world.resource::<Seen>().ticks.pressed[0], 1);
}

#[test]
fn a_recording_through_a_pause_replays_what_the_ticks_saw() {
    #[derive(Default, Debug, PartialEq, Clone)]
    struct Log(Vec<(u64, Totals)>);
    fn log(ctx: &mut Ctx) {
        let mut now = Totals::default();
        now.add(&ctx.input);
        let tick = ctx.time.sim_tick();
        ctx.world.resource_mut::<Log>().0.push((tick, now));
    }
    let (game, mut ctx) = game();
    let mut game = game.sim_system(log);
    ctx.world.insert_resource(Log::default());
    let mut clock = Clock::new(60);
    let mut frame = |ctx: &mut Ctx| window_frame(&mut game, ctx, &mut clock, 1.0 / 60.0);
    ctx.input.start_recording();
    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true)); // held into the pause
    frame(&mut ctx);
    ctx.time.pause();
    for down in [true, false, true, false, true] {
        ctx.input
            .feed(InputEvent::GamepadButton(PAD, GamepadButton::South, down)); // ends held
        ctx.input.feed(InputEvent::MouseWheel(Vec2::Y));
        frame(&mut ctx);
    }
    // A click with the finger, a key tapped, the mouse button let go.
    ctx.input.feed(InputEvent::touch_start(1, Vec2::new(500.0, 500.0)));
    ctx.input.feed(InputEvent::Key(Key::Space, true));
    frame(&mut ctx);
    ctx.input.feed(InputEvent::touch_move(1, Vec2::new(501.0, 500.0)));
    ctx.input.feed(InputEvent::touch_end(1, Vec2::new(501.0, 500.0)));
    ctx.input.feed(InputEvent::Key(Key::Space, false));
    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, false));
    frame(&mut ctx);
    ctx.time.resume();
    for _ in 0..4 {
        frame(&mut ctx);
    }
    let recorded = ctx.input.stop_recording().unwrap();
    let live = ctx.world.resource::<Log>().clone();
    let first_after = &live.0[1].1;
    assert_eq!(first_after.pressed, [0, 0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(first_after.released, [0, 1, 0, 0, 0]);
    let (world, report) = Game::new("t", 1, 1)
        .sim_system(log)
        .run_headless_scenario_with(recorded, |ctx| ctx.world.insert_resource(Log::default()));
    report.assert_passed();
    assert_eq!(*world.resource::<Log>(), live);
}

/// A rollback session whose other player's packets arrive only now and then.
#[test]
fn a_press_is_seen_once_while_a_rollback_session_stalls_and_runs_ticks_again() {
    use crate::net::GameRollback;
    let (game, mut ctx) = game();
    let mut game = game.sim_system(|ctx: &mut Ctx| {
        // How a game must not decide anything in a rollback session, but
        // may play a sound or shake its own camera.
        if ctx.input.key_pressed(Key::Space) {
            assert!(!ctx.net.is_resimulating());
        }
    });
    let mut clock = Clock::new(60);
    ctx.net
        .start_rollback(GameRollback::<u8>::new(2, 0).input_delay(0).max_prediction(4));
    // The other player's inputs, for ticks 0 to 39, changing every tick.
    let mut other = crate::net::Rollback::<u8, ()>::new(2, 1)
        .input_delay(0)
        .max_prediction(32);
    struct Nothing;
    impl crate::net::RollbackGame<u8> for Nothing {
        type State = ();
        fn save(&mut self, (): &mut ()) {}
        fn load(&mut self, (): &()) {}
        fn advance(&mut self, _: &[u8]) {}
    }
    // Presses a tick sees: those since the last tick that ran are one.
    let (mut stalled, mut presses, mut waiting, mut expected) = (0, 0, false, 0);
    for frame in 0..90_u32 {
        if frame % 5 == 1 && presses < 12 {
            ctx.input.feed(InputEvent::Key(Key::Space, true));
            ctx.input.feed(InputEvent::Key(Key::Space, false));
            presses += 1;
            waiting = true;
        }
        // Packets both ways only every ninth frame: in between the game
        // predicts, then stalls.
        if frame % 9 == 0 {
            let session = ctx.net.rollback::<u8>().unwrap();
            other.receive(session.packet());
            for _ in 0..6 {
                let _ = other.advance(&mut Nothing, (frame % 7) as u8);
            }
            session.receive(other.packet());
        }
        if window_frame(&mut game, &mut ctx, &mut clock, 1.0 / 60.0) == 0 {
            stalled += 1;
        } else {
            expected += u32::from(std::mem::take(&mut waiting));
        }
    }
    let stats = ctx.net.rollback::<u8>().unwrap().stats();
    assert!(
        stats.resimulated > 0 && stalled > 0,
        "{stats:?}, {stalled} frames stalled"
    );
    let seen = ctx.world.resource::<Seen>();
    assert_eq!(seen.frames.pressed[0], presses);
    assert!(expected > 5 && !waiting, "{expected} {waiting}");
    assert_eq!((seen.ticks.pressed[0], seen.ticks.released[0]), (expected, expected));
}

/// A tool steps a paused game whose session waits for the other player.
#[test]
fn a_step_asked_for_stays_until_a_waiting_session_ran_a_tick() {
    use crate::net::GameRollback;
    for scenario in [false, true] {
        let (mut game, mut ctx) = game();
        let mut clock = Clock::new(60);
        let mut frame = |ctx: &mut Ctx| window_frame(&mut game, ctx, &mut clock, 1.0 / 60.0);
        ctx.net
            .start_rollback(GameRollback::<u8>::new(2, 0).input_delay(0).max_prediction(4));
        while frame(&mut ctx) > 0 {} // as far as it can guess
        ctx.time.pause();
        if scenario {
            // One tick a frame then.
            ctx.start_scenario(crate::scenario::InputScenario::new().duration(50));
        }
        ctx.time.queue_steps(2);
        for _ in 0..3 {
            assert_eq!((frame(&mut ctx), ctx.time.queued_steps()), (0, 2));
        }
        let mut other = crate::net::Rollback::<u8, ()>::new(2, 1).input_delay(0);
        struct Nothing;
        impl crate::net::RollbackGame<u8> for Nothing {
            type State = ();
            fn save(&mut self, (): &mut ()) {}
            fn load(&mut self, (): &()) {}
            fn advance(&mut self, _: &[u8]) {}
        }
        let session = ctx.net.rollback::<u8>().unwrap();
        other.receive(session.packet());
        for _ in 0..4 {
            let _ = other.advance(&mut Nothing, 0);
        }
        session.receive(other.packet());
        let ran: u64 = (0..4).map(|_| frame(&mut ctx)).sum();
        assert_eq!((ran, ctx.time.queued_steps()), (2, 0));
    }
}

/// How the game stops while its menu is up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pause {
    Clock,
    State,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Screen {
    Playing,
    Paused,
}

/// Jumps, shots and ticks with a held direction, as the simulation saw them.
#[derive(Default, Debug, PartialEq)]
struct Hero {
    jumps: u32,
    shots: u32,
    held: u32,
    walked: u32,
}

/// The player chooses "Resume" with `press` and `release`, `at` frames into
/// the menu, holding a direction; then presses the button again.
fn resume_with(pause: Pause, fps: f64, at: u32, press: InputEvent, release: InputEvent) -> Hero {
    let (mut game, mut ctx) = game();
    game = game
        .state(Screen::Playing)
        .state_screen(Screen::Paused, crate::ui::ScreenMode::Modal, |ctx| {
            let menu = ctx.ui.root().layout(crate::ui::UiLayout::fill()).id();
            let full = crate::ui::UiLayout::fill();
            ctx.ui.button(menu, "Resume").layout(full).focused().closes_screen();
            menu
        });
    let _ = game.add_system(
        crate::game::Phase::AfterPhysics,
        (|ctx: &mut Ctx| {
            let input = &ctx.input;
            let (jump, fire) = (input.action_pressed("jump"), input.action_released("fire"));
            let held = input.action_down("jump") || input.key_down(Key::Space);
            let walk = input.key_down(Key::D);
            let hero = ctx.world.resource_mut::<Hero>();
            hero.jumps += u32::from(jump);
            hero.shots += u32::from(fire);
            hero.held += u32::from(held);
            hero.walked += u32::from(walk);
        })
        .run_if(crate::state::in_state(Screen::Playing)),
    );
    run_setups(std::mem::take(&mut game.setups), &mut ctx).unwrap();
    ctx.world.insert_resource(Hero::default());
    let mut map = ActionMap::default();
    map.button("jump", (Key::Space, GamepadButton::South));
    map.button("fire", MouseButton::Left);
    ctx.input.set_actions(map);
    ctx.input.feed(InputEvent::GamepadConnected(PAD));
    ctx.input.feed(InputEvent::MouseMove(Vec2::new(400.0, 300.0)));
    let mut clock = Clock::new(60);
    for _ in 0..20 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    ctx.push_state(Screen::Paused);
    for _ in 0..20 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    assert!(ctx.ui.top_screen().is_some(), "the menu is up");
    if pause == Pause::Clock {
        ctx.time.pause();
    }
    ctx.input.feed(InputEvent::Key(Key::D, true));
    for _ in 0..at {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    *ctx.world.resource_mut::<Hero>() = Hero::default();
    ctx.input.feed(press.clone());
    window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    if ctx.ui.top_screen().is_none() {
        ctx.time.resume();
    }
    for _ in 0..10 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    ctx.input.feed(release.clone());
    window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    ctx.time.resume();
    for _ in 0..30 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    assert!(ctx.ui.top_screen().is_none(), "it closed the menu");
    let hero = std::mem::take(ctx.world.resource_mut::<Hero>());
    // Pressed anew, it is the game's again.
    ctx.input.feed(press);
    for _ in 0..10 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    ctx.input.feed(release);
    for _ in 0..10 {
        window_frame(&mut game, &mut ctx, &mut clock, 1.0 / fps);
    }
    let again = ctx.world.resource::<Hero>();
    assert_eq!(
        again.jumps + again.shots,
        1,
        "{pause:?} at {fps} fps: a new press works"
    );
    hero
}

#[test]
fn the_press_that_chose_resume_is_not_the_games() {
    let choices = [
        (InputEvent::Key(Key::Space, true), InputEvent::Key(Key::Space, false)),
        (
            InputEvent::GamepadButton(PAD, GamepadButton::South, true),
            InputEvent::GamepadButton(PAD, GamepadButton::South, false),
        ),
        (
            InputEvent::Mouse(MouseButton::Left, true),
            InputEvent::Mouse(MouseButton::Left, false),
        ),
    ];
    for pause in [Pause::Clock, Pause::State] {
        for fps in [30.0, 60.0, 240.0] {
            for at in 0..4 {
                for (press, release) in &choices {
                    let hero = resume_with(pause, fps, at, press.clone(), release.clone());
                    let what = format!("{press:?}, {pause:?}, {fps} fps, frame {at}: {hero:?}");
                    assert_eq!((hero.jumps, hero.shots, hero.held), (0, 0, 0), "{what}");
                    assert!(hero.walked > 0, "a held direction walks on: {what}");
                }
            }
        }
    }
}
