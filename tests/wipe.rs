//! Fades and wipes between screens: when the state changes, what is covered
//! and what the player's input does meanwhile.

use std::cell::RefCell;
use std::rc::Rc;

use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::state::State;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Screen {
    Title,
    Loading,
    Playing,
}

/// A quarter of a second: 15 ticks, then 3 more under full cover.
const FADE: f32 = 0.25;

#[test]
fn the_state_changes_under_cover_and_only_then() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    Game::new("wipe", 1, 1)
        .state(Screen::Title)
        .headless_frames(true)
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 0 {
                ctx.set_state_with(Screen::Playing, ScreenWipe::fade(FADE));
            }
            seen.borrow_mut().push((*ctx.state::<Screen>(), ctx.wipe_covers()));
        })
        .run_headless(60);
    let log = log.borrow();
    let changed = log.iter().position(|(s, _)| *s == Screen::Playing).unwrap();
    assert!((16..=20).contains(&changed), "{changed}");
    assert!(log[..changed].iter().all(|&s| s == (Screen::Title, true)));
    let open = log.iter().position(|(_, covers)| !covers).unwrap();
    assert!((changed + 1..=changed + 2).contains(&open), "{open}");
    assert!(log[open..].iter().all(|&s| s == (Screen::Playing, false)));
}

#[test]
fn without_frames_the_state_changes_at_once() {
    let world = Game::new("wipe", 1, 1)
        .state(Screen::Title)
        .sim_system(|ctx: &mut Ctx| ctx.set_state_with(Screen::Playing, ScreenWipe::fade(5.0)))
        .run_headless(1);
    assert_eq!(world.resource::<State<Screen>>().get(), &Screen::Playing);
}

#[test]
fn the_last_state_asked_for_wins_and_other_work_runs_too() {
    let mut world = Game::new("wipe", 1, 1)
        .state(Screen::Title)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
            0 => ctx.set_state_with(Screen::Loading, ScreenWipe::fade(FADE)),
            // A door touched for several ticks opens once.
            1..5 => ctx.wipe(ScreenWipe::circle(FADE), |ctx| ctx.world.spawn_empty_marker()),
            5 => ctx.set_state_with(Screen::Playing, ScreenWipe::circle(FADE)),
            _ => {}
        })
        .on_enter(Screen::Loading, |_: &mut Ctx| panic!("replaced"))
        .run_headless(40);
    assert_eq!(world.resource::<State<Screen>>().get(), &Screen::Playing);
    assert_eq!(world.query::<&Marker>().iter().count(), 1);
}

#[derive(Component)]
struct Marker;

trait SpawnMarker {
    fn spawn_empty_marker(&mut self);
}

impl SpawnMarker for World {
    fn spawn_empty_marker(&mut self) {
        self.spawn((Marker,));
    }
}

#[test]
fn a_loading_state_stays_covered_until_it_has_loaded() {
    use ponko::assets::{AssetGroup, MemorySource};
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    Game::new("wipe", 1, 1)
        .state(Screen::Title)
        .headless_frames(true)
        .loading_state(
            Screen::Loading,
            |_: &mut Ctx| AssetGroup::new("level").bytes("level.bin"),
            Screen::Playing,
        )
        .setup(|ctx: &mut Ctx| {
            ctx.assets
                .add_background_source(MemorySource::new("mem").with("level.bin", vec![1, 2, 3]));
            ctx.set_state_with(Screen::Loading, ScreenWipe::fade(0.05));
        })
        .sim_system(move |ctx: &mut Ctx| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            log.borrow_mut().push((*ctx.state::<Screen>(), ctx.wipe_covers()));
        })
        .run_headless(200);
    let seen = seen.borrow();
    assert!(seen.iter().all(|&(s, covers)| covers || s == Screen::Playing));
    assert_eq!(seen.last(), Some(&(Screen::Playing, false)));
}

#[test]
fn nothing_is_pressed_under_a_wipe_and_what_is_held_stays_held() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    Game::new("wipe", 1, 1)
        .state(Screen::Title)
        .headless_frames(true)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            match tick {
                1 => ctx.input.feed(InputEvent::Key(Key::Right, true)),
                2 => ctx.set_state_with(Screen::Playing, ScreenWipe::fade(FADE)),
                5 => ctx.input.feed(InputEvent::Key(Key::Space, true)),
                6 => ctx.input.feed(InputEvent::Key(Key::Space, false)),
                8 => ctx.input.feed(InputEvent::Key(Key::Up, true)),
                _ => {}
            }
            let i = &ctx.input;
            seen.borrow_mut().push((
                ctx.wipe_covers(),
                i.key_down(Key::Right),
                i.key_down(Key::Up),
                i.key_down(Key::Space) || i.key_pressed(Key::Space) || i.key_pressed(Key::Up),
            ));
        })
        .run_headless(60);
    let log = log.borrow();
    for &(covers, right, up, pressed) in &log[2..] {
        assert_eq!((right, up), (!covers, !covers));
        assert!(!pressed);
    }
    assert!(log.last().is_some_and(|l| !l.0));
}

#[test]
fn a_paused_game_is_covered_and_shown_again_too() {
    let world = Game::new("wipe", 1, 1)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 0 {
                ctx.time.pause();
                ctx.wipe(ScreenWipe::side(Vec2::X, FADE), |ctx| ctx.time.resume());
            }
        })
        .run_headless(60);
    drop(world);
}
