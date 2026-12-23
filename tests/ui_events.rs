//! Reading what the player did in the UI: several readers, what expires,
//! and actions.

use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::ui::{ScreenMode, Ui, UiEvent, UiId, UiInput, UiLayout};

const VIEW: Vec2 = Vec2::new(320.0, 240.0);

fn confirm() -> UiInput {
    UiInput {
        confirm: true,
        ..Default::default()
    }
}

#[derive(Default)]
struct Seen {
    menu: Vec<UiEvent>,
    hud: Vec<UiEvent>,
    asked: Vec<&'static str>,
    ticks: usize,
}

struct Menu {
    root: UiId,
    play: UiId,
}

/// A menu whose button "Play" has the focus.
fn menu(ctx: &mut Ctx) {
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let play = ctx.ui.button(root, "Play").action("play").focused().id();
    ctx.ui.push_screen_with_mode(root, ScreenMode::Modeless);
    ctx.world.insert_resource(Menu { root, play });
    ctx.world.insert_resource(Seen::default());
}

fn press_on_frame(frame: u64) -> impl FnMut(&mut Ctx) {
    let mut now = 0;
    move |ctx| {
        now += 1;
        if now == frame {
            ctx.input.feed(InputEvent::Key(Key::Enter, true));
        } else if now == frame + 1 {
            ctx.input.feed(InputEvent::Key(Key::Enter, false));
        }
    }
}

#[test]
fn two_systems_both_read_one_click() {
    let world = Game::new("readers", 320, 240)
        .headless_frames(true)
        .system(press_on_frame(3))
        .system(|ctx: &mut Ctx| {
            let events: Vec<_> = ctx.ui.events().collect();
            ctx.world.resource_mut::<Seen>().menu.extend(events);
        })
        .system(|ctx: &mut Ctx| {
            while let Some(e) = ctx.ui.next_event() {
                ctx.world.resource_mut::<Seen>().hud.push(e);
            }
        })
        .run_headless_with(10, menu);
    let play = world.resource::<Menu>().play;
    let seen = world.resource::<Seen>();
    assert_eq!(seen.menu, [UiEvent::Clicked(play)], "once, not again a frame later");
    assert_eq!(seen.hud, [UiEvent::Clicked(play)]);
}

#[test]
fn asking_for_a_click_or_an_action_answers_every_system_once_and_takes_nothing() {
    let world = Game::new("actions", 320, 240)
        .headless_frames(true)
        .system(press_on_frame(3))
        .system(|ctx: &mut Ctx| {
            let (root, play) = {
                let m = ctx.world.resource::<Menu>();
                (m.root, m.play)
            };
            if ctx.ui.action(root, "play") {
                ctx.world.resource_mut::<Seen>().asked.push("action");
            }
            // The second question of the same run gets the same answer.
            if ctx.ui.action(root, "play") && ctx.ui.clicked(play) {
                ctx.world.resource_mut::<Seen>().asked.push("again");
            }
            let events: Vec<_> = ctx.ui.events().collect();
            ctx.world.resource_mut::<Seen>().menu.extend(events);
        })
        .system(|ctx: &mut Ctx| {
            let play = ctx.world.resource::<Menu>().play;
            if ctx.ui.clicked(play) {
                ctx.world.resource_mut::<Seen>().asked.push("other");
            }
        })
        .run_headless_with(10, menu);
    let seen = world.resource::<Seen>();
    assert_eq!(seen.asked, ["action", "again", "other"]);
    assert_eq!(seen.menu.len(), 1);
}

fn slow(ctx: &mut Ctx) {
    let play = ctx.world.resource::<Menu>().play;
    let clicked = ctx.ui.clicked(play);
    let seen = ctx.world.resource_mut::<Seen>();
    seen.ticks += 1;
    if clicked {
        seen.asked.push("sim");
    }
}

#[test]
fn a_simulation_system_that_skips_frames_still_sees_the_click() {
    // It runs every fourth tick: the click falls between two runs.
    let world = Game::new("slow", 320, 240)
        .headless_frame_duration(std::time::Duration::from_millis(5))
        .system(press_on_frame(3))
        .add(Phase::AfterPhysics, slow.every(4))
        .run_headless_with(24, menu);
    let seen = world.resource::<Seen>();
    assert!(seen.ticks > 2);
    assert_eq!(seen.asked, ["sim"]);
}

#[test]
fn events_expire_after_a_frame_and_go_with_their_node() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let ok = ui.button(root, "OK").focused().id();
    ui.push_modeless(root);
    ui.frame(VIEW, &confirm());
    ui.frame(VIEW, &UiInput::default());
    assert_eq!(ui.events().next(), Some(UiEvent::Clicked(ok)), "kept for a frame more");
    ui.frame(VIEW, &confirm());
    ui.frame(VIEW, &UiInput::default());
    ui.frame(VIEW, &UiInput::default());
    assert_eq!(ui.next_event(), None, "too old");
    ui.frame(VIEW, &confirm());
    ui.remove(ok);
    assert_eq!(ui.next_event(), None, "its node is gone");
}

#[test]
fn an_action_is_the_screens_that_holds_it() {
    let mut ui = Ui::default();
    let shops = [0, 1].map(|_| {
        let root = ui.root().layout(UiLayout::fill()).id();
        ui.button(root, "Buy").action("buy").focused();
        root
    });
    ui.push_modal(shops[0]);
    ui.push_modal(shops[1]);
    ui.frame(VIEW, &confirm());
    assert!(ui.action(shops[1], "buy"));
    assert!(!ui.action(shops[0], "buy"));
}

#[test]
fn a_toggle_and_a_field_send_their_action() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let toggle = ui.toggle(root, "Shadows").action("shadows").id();
    let name = ui.text_input(root).action("rename").id();
    ui.push_modeless(root);
    ui.set_focus(toggle);
    ui.frame(VIEW, &confirm());
    assert!(ui.action(root, "shadows"));
    ui.set_focus(name);
    ui.frame(
        VIEW,
        &UiInput {
            text: "x".into(),
            ..Default::default()
        },
    );
    assert!(!ui.action(root, "rename"), "not at each letter");
    ui.frame(VIEW, &confirm());
    assert!(ui.action(root, "rename"));
}
