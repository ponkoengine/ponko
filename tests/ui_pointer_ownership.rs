//! Who has the pointer, the keyboard and the wheel: `Ui::wants_pointer`,
//! `Ui::wants_keyboard` and `Ui::wheel_consumed`, the questions game code
//! asks before it reacts to input in the world. They hold for the retained
//! tree (windows, pop-ups, drags) and the immediate widgets, with the
//! mouse and with a finger, in the frame the input arrives.

use ponko::actions::InputEvent;
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::ui::{Ui, UiEvent, UiId, UiInput, UiLayout, UiWindowOptions};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

/// A desk with one window at (100, 100), 300 x 200, holding a button, a
/// text field and a scroll area of 40 rows.
struct Desk {
    ui: Ui,
    window: UiId,
    button: UiId,
    field: UiId,
    list: UiId,
}

fn desk() -> Desk {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let options = UiWindowOptions::default()
        .with_position(vec2(100.0, 100.0))
        .with_size(vec2(300.0, 200.0));
    let window = ui.window(desk, "Tools", options).id();
    let content = ui.window_content(window).unwrap();
    let button = ui.button(content, "Build").layout(UiLayout::row(28.0)).id();
    let field = ui.text_input(content).layout(UiLayout::row(28.0)).id();
    let list = ui.scroll_area(content).layout(UiLayout::fill()).id();
    for i in 0..40 {
        ui.label(list, format!("Row {i}")).layout(UiLayout::row(20.0));
    }
    ui.frame(VIEW, &UiInput::default());
    Desk {
        ui,
        window,
        button,
        field,
        list,
    }
}

fn at(pointer: Vec2) -> UiInput {
    UiInput {
        pointer,
        ..Default::default()
    }
}

fn press(pointer: Vec2) -> UiInput {
    UiInput {
        pointer,
        pressed: true,
        held: true,
        ..Default::default()
    }
}

fn hold(pointer: Vec2) -> UiInput {
    UiInput {
        pointer,
        held: true,
        ..Default::default()
    }
}

fn release(pointer: Vec2) -> UiInput {
    UiInput {
        pointer,
        released: true,
        ..Default::default()
    }
}

fn center(ui: &Ui, id: UiId) -> Vec2 {
    ui.rect(id).unwrap().center()
}

/// A point on the desk's bare area, away from the window.
const BARE: Vec2 = Vec2::new(650.0, 450.0);

#[test]
fn the_bare_desk_lets_the_pointer_through_and_a_window_takes_it() {
    let mut d = desk();
    d.ui.frame(VIEW, &at(BARE));
    assert!(!d.ui.wants_pointer(), "the desk between windows is the game's");
    let inside = center(&d.ui, d.window);
    d.ui.frame(VIEW, &at(inside));
    assert!(d.ui.wants_pointer(), "over the window");
    // A press on the bare desk is the game's, in the same frame.
    d.ui.frame(VIEW, &press(BARE));
    assert!(!d.ui.wants_pointer(), "a click through the desk reaches the world");
    d.ui.frame(VIEW, &release(BARE));
    assert!(!d.ui.wants_pointer());
}

#[test]
fn a_see_through_overlay_lets_clicks_through_but_a_see_through_panel_does_not() {
    let mut ui = Ui::default();
    // A full-window overlay with a transparent background that takes no
    // pointer, a label in its corner, and a transparent panel that does.
    let overlay = ui
        .root()
        .layout(UiLayout::fill())
        .background(Color::TRANSPARENT)
        .pointer_events(false)
        .id();
    ui.label(overlay, "Day 12").pointer_events(false);
    let glass = ui
        .panel(overlay)
        .background(Color::TRANSPARENT)
        .layout(UiLayout::fixed(200.0, 100.0))
        .id();
    ui.push_modeless(overlay);
    ui.frame(VIEW, &UiInput::default());
    let open = vec2(600.0, 500.0);
    ui.frame(VIEW, &press(open));
    assert!(
        !ui.wants_pointer(),
        "the see-through area passes the click to the world"
    );
    ui.frame(VIEW, &release(open));
    // The control: a transparent panel that takes the pointer is UI.
    let on_glass = center(&ui, glass);
    ui.frame(VIEW, &press(on_glass));
    assert!(
        ui.wants_pointer(),
        "a panel that takes the pointer is UI, see-through or not"
    );
}

#[test]
fn a_drag_that_starts_on_a_window_stays_the_uis_when_it_leaves_it() {
    let mut d = desk();
    let bar = center(&d.ui, d.ui.window_bar(d.window).unwrap());
    d.ui.frame(VIEW, &press(bar));
    assert!(d.ui.wants_pointer(), "pressed on the title bar");
    // Dragged far off the window (which follows, but the point is the
    // pointer leaving where it was pressed), and outside the game window.
    for p in [vec2(700.0, 550.0), vec2(790.0, 590.0), vec2(-20.0, 300.0)] {
        d.ui.frame(VIEW, &hold(p));
        assert!(d.ui.wants_pointer(), "still the UI's at {p}");
    }
    d.ui.frame(VIEW, &release(vec2(-20.0, 300.0)));
    assert!(d.ui.wants_pointer(), "the release ends the UI's drag, in its frame");
    d.ui.frame(VIEW, &at(BARE));
    assert!(!d.ui.wants_pointer(), "let go: over the bare desk, the game's again");
}

#[test]
fn a_press_on_a_button_dragged_off_it_is_the_uis_and_clicks_nothing() {
    let mut d = desk();
    let on = center(&d.ui, d.button);
    d.ui.frame(VIEW, &press(on));
    d.ui.frame(VIEW, &hold(BARE));
    assert!(d.ui.wants_pointer(), "the press began on the button");
    d.ui.frame(VIEW, &release(BARE));
    assert!(d.ui.wants_pointer());
    assert!(!d.ui.events().any(|e| e == UiEvent::Clicked(d.button)), "let go off it");
}

#[test]
fn a_drag_that_starts_in_the_world_stays_the_games_over_a_window() {
    let mut d = desk();
    d.ui.frame(VIEW, &press(BARE));
    assert!(!d.ui.wants_pointer(), "pressed in the world");
    let over_button = center(&d.ui, d.button);
    // A selection box dragged across the window.
    d.ui.frame(VIEW, &hold(center(&d.ui, d.window)));
    assert!(
        !d.ui.wants_pointer(),
        "a drag from the world crosses the window as the game's"
    );
    d.ui.frame(VIEW, &release(over_button));
    assert!(!d.ui.wants_pointer(), "and is let go as the game's");
    assert!(!d.ui.events().any(|e| e == UiEvent::Clicked(d.button)), "no click");
    d.ui.frame(VIEW, &at(over_button));
    assert!(d.ui.wants_pointer(), "let go, the window has the pointer again");
}

#[test]
fn an_open_popup_is_ui_and_a_press_that_closes_it_goes_no_further() {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let options = UiWindowOptions::default()
        .with_position(vec2(100.0, 100.0))
        .with_size(vec2(240.0, 90.0));
    let window = ui.window(desk, "Speed", options).id();
    let content = ui.window_content(window).unwrap();
    let speed = ui
        .dropdown(content, ["Paused", "Slow", "Normal", "Fast", "Fastest"])
        .layout(UiLayout::row(28.0))
        .id();
    ui.frame(VIEW, &UiInput::default());
    let on = center(&ui, speed);
    ui.frame(VIEW, &press(on));
    ui.frame(VIEW, &release(on));
    assert_eq!(ui.popup_owner(), Some(speed), "the options are open");
    // A point on the options, below the window.
    let window_rect = ui.rect(window).unwrap();
    let below = vec2(on.x, window_rect.max.y + 30.0);
    ui.frame(VIEW, &at(below));
    assert!(!window_rect.contains(below));
    assert!(ui.wants_pointer(), "the open options are UI, outside their window too");
    // A press outside closes them and is not the world's.
    ui.frame(VIEW, &press(BARE));
    assert_eq!(ui.popup_owner(), None, "closed");
    assert!(ui.wants_pointer(), "the press that closed the options goes no further");
    ui.frame(VIEW, &release(BARE));
    ui.frame(VIEW, &at(BARE));
    assert!(!ui.wants_pointer(), "then the desk is the game's");
}

#[test]
fn the_wheel_over_a_window_is_consumed_and_over_the_desk_is_not() {
    let mut d = desk();
    let over_list = center(&d.ui, d.list);
    let wheel = |p: Vec2| UiInput {
        pointer: p,
        wheel: vec2(0.0, 40.0),
        ..Default::default()
    };
    d.ui.frame(VIEW, &at(over_list));
    assert!(!d.ui.wheel_consumed(), "no wheel this frame");
    d.ui.frame(VIEW, &wheel(over_list));
    assert!(d.ui.wheel_consumed(), "it scrolled the list");
    assert!(d.ui.scroll(d.list).unwrap().y > 0.0);
    d.ui.frame(VIEW, &at(over_list));
    assert!(!d.ui.wheel_consumed(), "a frame later, no wheel");
    // Over the title bar nothing scrolls, but the window stands between
    // the wheel and the world.
    let bar = center(&d.ui, d.ui.window_bar(d.window).unwrap());
    d.ui.frame(VIEW, &wheel(bar));
    assert!(d.ui.wheel_consumed(), "over the window");
    d.ui.frame(VIEW, &wheel(BARE));
    assert!(!d.ui.wheel_consumed(), "over the bare desk the world zooms");
    // Turned while a drag that began in the world crosses the window.
    d.ui.frame(VIEW, &press(BARE));
    d.ui.frame(
        VIEW,
        &UiInput {
            held: true,
            ..wheel(over_list)
        },
    );
    assert!(!d.ui.wheel_consumed(), "the game's drag keeps the wheel");
}

#[test]
fn a_focused_text_field_takes_the_keyboard_in_the_frame_it_is_clicked() {
    let mut d = desk();
    assert!(!d.ui.wants_keyboard(), "a desk with nothing focused leaves the keys");
    let field = center(&d.ui, d.field);
    d.ui.frame(VIEW, &press(field));
    assert_eq!(d.ui.focus(), Some(d.field));
    assert!(d.ui.wants_keyboard(), "the click that focused the field takes the keys");
    d.ui.frame(VIEW, &release(field));
    assert!(d.ui.wants_keyboard());
    // A click on the bare desk takes the focus back.
    d.ui.frame(VIEW, &press(BARE));
    d.ui.frame(VIEW, &release(BARE));
    assert!(!d.ui.wants_keyboard(), "the keys are the game's again");
}

#[test]
fn a_hud_never_takes_the_keyboard_or_a_click_beside_it() {
    let mut ui = Ui::default();
    let hud = ui
        .root()
        .layout(UiLayout::fill())
        .pointer_events(false)
        .background(Color::TRANSPARENT)
        .id();
    let money = ui.label(hud, "$ 1,200").layout(UiLayout::fixed(120.0, 24.0)).id();
    ui.show_hud(hud);
    ui.frame(VIEW, &press(vec2(400.0, 300.0)));
    assert!(!ui.wants_pointer() && !ui.wants_keyboard());
    let _ = money;
}

/// What each frame's systems saw.
#[derive(Default)]
struct Seen(Vec<(bool, bool, bool)>);

/// The first system each frame: the UI took the frame's input before it.
fn probe(ctx: &mut Ctx) {
    let seen = (ctx.ui.wants_pointer(), ctx.ui.wants_keyboard(), ctx.ui.wheel_consumed());
    ctx.world.resource_mut::<Seen>().0.push(seen);
}

/// A game with the desk on its screen, run for `frames` frames of
/// `scenario`: what each frame's first system saw.
fn run(scenario: InputScenario, frames: u64) -> Vec<(bool, bool, bool)> {
    let mut world = Game::new("ownership", VIEW.x as u32, VIEW.y as u32)
        .headless_frames(true)
        .input_scenario(scenario)
        .system(probe)
        .run_headless_with(frames, |ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.ui = desk().ui;
        });
    world.remove_resource::<Seen>().unwrap().0
}

#[test]
fn a_click_on_a_window_is_the_uis_in_the_frame_it_happens() {
    let d = desk();
    let button = center(&d.ui, d.button);
    let scenario = InputScenario::new()
        .at(1, InputEvent::MouseMove(button))
        .at(2, InputEvent::Mouse(MouseButton::Left, true))
        .at(3, InputEvent::Mouse(MouseButton::Left, false))
        .at(4, InputEvent::MouseMove(BARE))
        .at(5, InputEvent::MouseWheel(vec2(0.0, 1.0)));
    let seen = run(scenario, 7);
    let pointer: Vec<bool> = seen.iter().map(|s| s.0).collect();
    assert_eq!(&pointer[..6], [false, true, true, true, false, false], "{seen:?}");
    assert!(!seen[5].2, "the wheel over the desk is the world's");
}

#[test]
fn a_finger_is_the_pointer_and_none_is_left_once_it_lifts() {
    let d = desk();
    let button = center(&d.ui, d.button);
    // A tap on the button, then a drag from the window off it, then a tap
    // on the bare desk.
    let scenario = InputScenario::new()
        .tap(1, button)
        .touch_drag(4, 8, button, BARE)
        .tap(11, BARE);
    let seen = run(scenario, 13);
    let pointer: Vec<bool> = seen.iter().map(|s| s.0).collect();
    assert!(!pointer[0], "no finger yet: {pointer:?}");
    assert!(
        pointer[1],
        "the tap on the button is the UI's in its frame: {pointer:?}"
    );
    assert!(
        !pointer[2],
        "lifted: no pointer, though it was last over the button: {pointer:?}"
    );
    assert!(
        pointer[4..=8].iter().all(|&p| p),
        "a drag from the window stays the UI's off it: {pointer:?}"
    );
    assert!(!pointer[9], "lifted after the drag: {pointer:?}");
    assert!(!pointer[11], "a tap on the bare desk is the world's: {pointer:?}");
}

#[test]
fn a_drag_from_an_immediate_widget_stays_the_uis_off_it() {
    fn tools(ctx: &mut Ctx) {
        let mut volume = 0.5;
        ctx.immediate_ui()
            .slider(Rect::new(20.0, 20.0, 160.0, 24.0), &mut volume);
    }
    let scenario = InputScenario::new()
        .at(1, InputEvent::MouseMove(vec2(60.0, 30.0)))
        .at(2, InputEvent::Mouse(MouseButton::Left, true))
        .at(3, InputEvent::MouseMove(vec2(400.0, 400.0)))
        .at(4, InputEvent::Mouse(MouseButton::Left, false))
        .at(6, InputEvent::Mouse(MouseButton::Left, true));
    let mut world = Game::new("immediate", VIEW.x as u32, VIEW.y as u32)
        .headless_frames(true)
        .input_scenario(scenario)
        .system(probe)
        .system(tools)
        .run_headless_with(8, |ctx| ctx.world.insert_resource(Seen::default()));
    let pointer: Vec<bool> = world.remove_resource::<Seen>().unwrap().0.iter().map(|s| s.0).collect();
    assert_eq!(
        &pointer[1..8],
        [true, true, true, true, false, false, false],
        "over the slider, pressed, dragged off, let go, away, a press in the world: {pointer:?}"
    );
}
