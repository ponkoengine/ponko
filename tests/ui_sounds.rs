//! The sounds of menus: played by the engine for what the player does, with
//! every device, and not for what code does.

use std::cell::RefCell;
use std::rc::Rc;

use ponko::actions::InputEvent;
use ponko::audio::SoundStarted;
use ponko::input::{Gamepad, GamepadButton};
use ponko::prelude::*;
use ponko::ui::{ScreenMode, UiSounds};

const VIEW: Vec2 = Vec2::new(960.0, 540.0);

/// Runs a menu made by `make`, does each of `steps` in a frame of its own,
/// well apart, and gives what was heard for it.
fn heard(make: fn(&mut Ctx), steps: &[fn(&mut Ctx)]) -> Vec<Vec<SoundStarted>> {
    const APART: u64 = 10;
    let heard = Rc::new(RefCell::new(vec![Vec::new(); steps.len() + 1]));
    let log = heard.clone();
    let todo = steps.to_vec();
    Game::new("menu", VIEW.x as u32, VIEW.y as u32)
        .headless_frames(true)
        .add(Phase::Input, move |ctx: &mut Ctx| {
            let frame = ctx.time.frame();
            if frame > 0
                && frame.is_multiple_of(APART)
                && let Some(step) = todo.get((frame / APART) as usize - 1)
            {
                step(ctx);
            }
        })
        .add(Phase::Input, move |ctx: &mut Ctx| {
            let at = (ctx.time.frame() / APART) as usize;
            if let Some(log) = log.borrow_mut().get_mut(at) {
                log.extend_from_slice(ctx.audio.started());
            }
        })
        .run_headless_with(APART * (steps.len() as u64 + 1), make);
    Rc::try_unwrap(heard).unwrap().into_inner()
}

fn key(ctx: &mut Ctx, key: Key) {
    ctx.input.feed(InputEvent::Key(key, true));
    ctx.input.feed(InputEvent::Key(key, false));
}

fn pad(ctx: &mut Ctx, button: GamepadButton) {
    let pad = Gamepad::from_slot(0).unwrap();
    ctx.input.feed(InputEvent::GamepadConnected(pad));
    ctx.input.feed(InputEvent::GamepadButton(pad, button, true));
    ctx.input.feed(InputEvent::GamepadButton(pad, button, false));
}

fn at(ctx: &Ctx, name: &str) -> Vec2 {
    ctx.ui.rect(ctx.ui.find(name).unwrap()).unwrap().center()
}

fn point(ctx: &mut Ctx, name: &str) {
    let at = at(ctx, name);
    ctx.input.feed(InputEvent::MouseMove(at));
}

fn click(ctx: &mut Ctx, name: &str) {
    point(ctx, name);
    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, false));
}

/// How long each sound is says which it is, in thousandths of a second.
const FOCUS: f32 = 0.010;
const CONFIRM: f32 = 0.020;
const BACK: f32 = 0.030;
const REFUSED: f32 = 0.040;
const COINS: f32 = 0.050;

fn sound(ctx: &mut Ctx, seconds: f32) -> Sound {
    ctx.audio.create(1_000, &vec![0.0; (seconds * 1000.0).round() as usize])
}

fn menu(ctx: &mut Ctx) {
    let sounds = UiSounds {
        focus: Some(sound(ctx, FOCUS)),
        confirm: Some(sound(ctx, CONFIRM)),
        back: Some(sound(ctx, BACK)),
        refused: Some(sound(ctx, REFUSED)),
        ..UiSounds::on_bus(ctx.audio.bus("ui"))
    };
    ctx.ui.set_sounds(sounds);
    let coins = sound(ctx, COINS);
    let ui = &mut ctx.ui;
    let root = ui.root().layout(UiLayout::fill()).id();
    ui.button(root, "Play").name("play");
    ui.button(root, "Buy").name("buy").sound(coins);
    ui.button(root, "Skip").name("skip").silent();
    ui.button(root, "Locked").name("locked").enabled(false);
    ui.toggle(root, "Music").name("music");
    ui.slider(root).value(0.5).name("volume");
    ui.push_modal(root);
}

fn lengths(heard: &[Vec<SoundStarted>]) -> Vec<Vec<f32>> {
    let one = |step: &Vec<SoundStarted>| step.iter().map(|s| s.sound.seconds()).collect();
    heard.iter().map(one).collect()
}

#[test]
fn every_device_has_the_sounds_and_code_makes_none() {
    #[allow(clippy::type_complexity)]
    let steps: &[(fn(&mut Ctx), &[f32])] = &[
        (|ctx| key(ctx, Key::Down), &[FOCUS]), // on the first button
        (|ctx| key(ctx, Key::Down), &[FOCUS]),
        (|ctx| key(ctx, Key::Enter), &[COINS]),
        (|ctx| key(ctx, Key::Tab), &[]), // on the silent button
        (|ctx| pad(ctx, GamepadButton::DPadUp), &[FOCUS]),
        (|ctx| pad(ctx, GamepadButton::DPadUp), &[FOCUS]),
        (|ctx| pad(ctx, GamepadButton::South), &[CONFIRM]),
        // Code moves the focus and sets a value.
        (
            |ctx| {
                let volume = ctx.ui.find("volume").unwrap();
                ctx.ui.set_focus(volume);
                ctx.ui.set_value(volume, 0.2);
            },
            &[],
        ),
        (|ctx| key(ctx, Key::Right), &[FOCUS]), // the slider: it has no sound of its own
        (|ctx| point(ctx, "music"), &[FOCUS]),
        (|ctx| click(ctx, "music"), &[CONFIRM]),
        (|ctx| click(ctx, "locked"), &[REFUSED]),
        (|ctx| click(ctx, "skip"), &[]),
        (
            |ctx| {
                let at = at(ctx, "play");
                ctx.input.feed(InputEvent::touch_start(1, at));
                ctx.input.feed(InputEvent::touch_end(1, at));
            },
            &[CONFIRM],
        ),
        // Code opens a screen; the player closes it.
        (
            |ctx| {
                let page = ctx.ui.root().layout(UiLayout::fill()).id();
                ctx.ui.button(page, "Back").name("back").closes_screen();
                ctx.ui.push_modal(page);
            },
            &[],
        ),
        (|ctx| key(ctx, Key::Escape), &[BACK]),
    ];
    let does: Vec<fn(&mut Ctx)> = steps.iter().map(|s| s.0).collect();
    let heard = heard(menu, &does);
    let mut expected = vec![Vec::new()];
    expected.extend(steps.iter().map(|s| s.1.to_vec()));
    assert_eq!(lengths(&heard), expected);
    // Not quite the same twice.
    let ticks: Vec<f32> = heard.iter().flatten().map(|s| s.speed).collect();
    assert!(ticks.iter().all(|s| (s - 1.0).abs() <= 0.041), "{ticks:?}");
    assert!(ticks[0] != ticks[2], "{ticks:?}");
}

#[test]
fn a_dragged_slider_does_not_rattle() {
    const FRAMES: u64 = 60;
    let heard = Rc::new(RefCell::new(0));
    let log = heard.clone();
    Game::new("menu", VIEW.x as u32, VIEW.y as u32)
        .headless_frames(true)
        .add(Phase::Input, |ctx: &mut Ctx| {
            let slider = ctx.ui.rect(ctx.ui.find("volume").unwrap()).unwrap();
            let along = ctx.time.frame() as f32 / FRAMES as f32;
            let at = vec2(slider.min.x + slider.size().x * along, slider.center().y);
            ctx.input.feed(InputEvent::MouseMove(at));
            if ctx.time.frame() == 2 {
                ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
            }
        })
        .add(Phase::Input, move |ctx: &mut Ctx| {
            *log.borrow_mut() += ctx.audio.started().len();
        })
        .run_headless_with(FRAMES, menu);
    // A second, and sixty milliseconds between two.
    assert!((5..=17).contains(&*heard.borrow()), "{}", heard.borrow());
}

#[test]
fn files_have_sounds_too() {
    fn open(ctx: &mut Ctx) {
        let folder = std::env::temp_dir().join(format!("ponko-ui-sounds-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let theme = folder.join("main.theme.json");
        std::fs::write(
            &theme,
            r#"{ "format": "ponko-ui-theme", "version": 1,
                "sounds": { "confirm": "coin_dash/sounds/select.ogg", "bus": "ui", "volume": 0.5, "clack": 1 },
                "styles": { "buy": { "sound": "coin_dash/sounds/pickup.ogg" } } }"#,
        )
        .unwrap();
        let menu = folder.join("menu.json");
        std::fs::write(
            &menu,
            r#"{ "format": "ponko-ui", "version": 1, "root": { "kind": "panel", "children": [
                { "kind": "button", "name": "play", "text": "Play" },
                { "kind": "button", "name": "buy", "text": "Buy", "style": "buy" },
                { "kind": "button", "name": "win", "text": "Win", "sound": "coin_dash/sounds/win.ogg" },
                { "kind": "row", "silent": true, "children": [
                  { "kind": "button", "name": "skip", "text": "Skip" } ] } ] } }"#,
        )
        .unwrap();
        ctx.ui.load_theme(theme.to_str().unwrap());
        ctx.ui.open(menu.to_str().unwrap(), ScreenMode::Modal);
        let problems = ctx.ui.file_problems(theme.to_str().unwrap()).to_vec();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].starts_with("line 2: sounds: it has no key \"clack\""),
            "{problems:?}"
        );
        let names = ["select", "pickup", "win"].map(|n| ctx.audio.load_sound(&format!("coin_dash/sounds/{n}.ogg")));
        ctx.world.insert_resource(Names(names));
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[derive(Clone, Copy)]
    struct Names([Sound; 3]);
    thread_local!(static NAMES: RefCell<Option<Names>> = const { RefCell::new(None) });
    let heard = heard(
        open,
        &[
            |ctx| click(ctx, "play"),
            |ctx| click(ctx, "buy"),
            |ctx| click(ctx, "win"),
            |ctx| click(ctx, "skip"),
            |ctx| NAMES.set(Some(*ctx.world.resource::<Names>())),
        ],
    );
    let [select, pickup, win] = NAMES.take().unwrap().0;
    let sounds: Vec<Vec<Sound>> = heard.iter().map(|s| s.iter().map(|s| s.sound).collect()).collect();
    assert_eq!(sounds, [vec![], vec![select], vec![pickup], vec![win], vec![], vec![]]);
    assert_eq!(heard[1][0].volume, 0.5);
}
