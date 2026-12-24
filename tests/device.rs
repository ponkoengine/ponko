//! A game played as on a Steam Deck or a phone.

use ponko::actions::InputEvent;
use ponko::device::Device;
use ponko::input::{ControllerFamily, InputDevice};
use ponko::prelude::*;
use ponko::ui::{Ui, UiFlawKind, UiId, UiInput, UiLayout};

#[test]
fn a_steam_deck_has_its_size_and_its_buttons_on_the_prompts_whatever_is_pressed() {
    Game::new("deck", 1920, 1080)
        .device(Device::STEAM_DECK)
        .sim_system(|ctx: &mut Ctx| {
            assert_eq!(ctx.window_size(), vec2(1280.0, 800.0));
            ctx.input.feed(InputEvent::Key(Key::Space, true));
            assert!(ctx.input.key_pressed(Key::Space), "the keyboard still plays");
            let InputDevice::Gamepad(pad) = ctx.input.last_device() else {
                panic!("prompts show {:?}", ctx.input.last_device());
            };
            assert_eq!(ctx.input.gamepad_family(pad), ControllerFamily::Xbox);
        })
        .run_headless(2);
}

#[test]
fn on_a_phone_the_mouse_is_a_finger_and_the_camera_covers_an_edge() {
    Game::new("phone", 1920, 1080)
        .device(Device::PHONE)
        .run_headless_with(1, |ctx| {
            assert_eq!(ctx.window_size(), vec2(844.0, 390.0));
            assert_eq!(ctx.window.safe_area(), Rect::new(47.0, 0.0, 797.0, 369.0));
            ctx.input.feed(InputEvent::MouseMove(vec2(100.0, 50.0)));
            assert!(
                ctx.input.touches().is_empty(),
                "a mouse that isn't pressed touches nothing"
            );
            ctx.input.feed(InputEvent::Mouse(MouseButton::Left, true));
            ctx.input.feed(InputEvent::MouseMove(vec2(120.0, 60.0)));
            assert_eq!(ctx.input.touches()[0].position(), vec2(120.0, 60.0));
            ctx.input.feed(InputEvent::Mouse(MouseButton::Left, false));
        });
}

// ANCHOR: check
/// The shop, as the game opens it.
fn shop(ui: &mut Ui) -> UiId {
    let root = ui.root().layout(UiLayout::fill()).id();
    ui.label(root, "12 left").size(10.0);
    ui.button(root, "Sell all");
    ui.push_modeless(root);
    root
}

#[test]
fn the_shop_can_be_read_on_a_steam_deck() {
    let device = Device::STEAM_DECK;
    let mut ui = Ui::default();
    let shop = shop(&mut ui);
    ui.frame(vec2(device.width, device.height), &UiInput::default());
    let flaws = ui.check(shop, &device.limits());
    // `assert!(flaws.is_empty(), "{flaws:?}")` in a game: here one is wanted.
    assert_eq!(flaws.len(), 1, "{flaws:?}");
    assert_eq!(flaws[0].kind, UiFlawKind::Letters);
    assert_eq!(flaws[0].what, "“12 left” has letters 7.0 high, 9 are needed");
}
// ANCHOR_END: check
