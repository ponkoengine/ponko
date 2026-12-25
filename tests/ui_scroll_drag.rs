//! Taps, drags and flicks in scroll areas (#1208).

use ponko::prelude::*;
use ponko::ui::{Ui, UiEvent, UiId, UiInput, UiLayout, UiNavigation};

const VIEW: Vec2 = vec2(400.0, 300.0);
const DT: f32 = 1.0 / 60.0;

/// A page of 30 buttons, or of 2.
fn page(buttons: usize) -> (Ui, UiId, Vec<UiId>) {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let page = ui.scroll_area(root).layout(UiLayout::fill()).id();
    let row = |i| ui.button(page, format!("Row {i}")).layout(UiLayout::row(90.0)).id();
    let buttons = (0..buttons).map(row).collect();
    ui.push_modeless(root);
    ui.frame(VIEW, &UiInput::default());
    (ui, page, buttons)
}

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Down,
    Held,
    Up,
}

fn frame(ui: &mut Ui, at: Vec2, hold: Hold, finger: bool) {
    let input = UiInput {
        pointer: at,
        finger,
        pressed: hold == Hold::Down,
        held: hold != Hold::Up,
        released: hold == Hold::Up,
        dt: DT,
        ..Default::default()
    };
    ui.frame(VIEW, &input);
}

/// Presses the button at the top low down, moves by `by` and lets go; whether
/// that clicked something.
fn press(ui: &mut Ui, by: Vec2, finger: bool) -> bool {
    let from = vec2(100.0, 60.0) * ui.scale();
    frame(ui, from, Hold::Down, finger);
    frame(ui, from + by, Hold::Held, finger);
    frame(ui, from + by, Hold::Up, finger);
    let clicked = std::iter::from_fn(|| ui.next_event()).any(|e| matches!(e, UiEvent::Clicked(_)));
    // Until what was thrown stands still.
    rest(ui, 200);
    clicked
}

fn rest(ui: &mut Ui, frames: usize) {
    let idle = UiInput {
        dt: DT,
        ..Default::default()
    };
    (0..frames).for_each(|_| ui.frame(VIEW, &idle));
}

/// Drags upwards for eight frames, 10 pixels in each, and lets go.
fn flick(ui: &mut Ui) {
    frame(ui, vec2(100.0, 200.0), Hold::Down, true);
    for i in 1..=8 {
        frame(ui, vec2(100.0, 200.0 - 10.0 * i as f32), Hold::Held, true);
    }
    frame(ui, vec2(100.0, 120.0), Hold::Up, true);
}

#[test]
fn a_tap_that_drifts_is_a_click() {
    for scale in [1.0, 2.0] {
        let (mut ui, page, _) = page(30);
        ui.set_scale(scale);
        ui.frame(VIEW, &UiInput::default());
        let y = |units: f32| vec2(0.0, -units * scale);
        assert!(press(&mut ui, y(5.0), false), "the mouse, a little");
        assert!(!press(&mut ui, y(7.0), false), "the mouse, further");
        ui.set_scroll(page, Vec2::ZERO);
        assert!(press(&mut ui, y(11.0), true), "a finger, a little");
        assert_eq!(ui.scroll(page), Some(Vec2::ZERO), "nothing moved");
        assert!(!press(&mut ui, y(13.0), true), "a finger, further");
        ui.set_navigation(UiNavigation::default().with_drag_distances(2.0, 20.0));
        assert!(!press(&mut ui, y(3.0), false), "as it was set");
        ui.set_scroll(page, Vec2::ZERO);
        rest(&mut ui, 1);
        assert!(press(&mut ui, y(19.0), true), "as it was set");
    }
}

#[test]
fn a_press_is_not_lost_where_nothing_scrolls() {
    let (mut ui, _, _) = page(2);
    let at = vec2(100.0, 20.0);
    frame(&mut ui, at, Hold::Down, true);
    frame(&mut ui, at + vec2(80.0, 15.0), Hold::Held, true);
    frame(&mut ui, at + vec2(80.0, 15.0), Hold::Up, true);
    assert!(matches!(ui.next_event(), Some(UiEvent::Clicked(_))));
    // Sideways, in a list that goes up and down.
    let (mut ui, _, _) = page(30);
    assert!(press(&mut ui, vec2(60.0, 3.0), true));
}

#[test]
fn content_follows_the_pointer_from_where_the_drag_starts() {
    let (mut ui, page, _) = page(30);
    let mut last = 0.0;
    frame(&mut ui, vec2(100.0, 200.0), Hold::Down, true);
    for i in 1..=30 {
        frame(&mut ui, vec2(100.0, 200.0 - 2.0 * i as f32), Hold::Held, true);
        let now = ui.scroll(page).unwrap().y;
        assert!(now - last <= 2.001, "it jumped from {last} to {now}");
        last = now;
    }
    assert!((last - 48.0).abs() < 0.001, "{last}");
}

#[test]
fn a_flick_goes_on_and_slows_down() {
    let (mut ui, page, _) = page(30);
    flick(&mut ui);
    let at = |ui: &Ui| ui.scroll(page).unwrap().y;
    let (mut before, mut step) = (at(&ui), f32::MAX);
    let from = before;
    for _ in 0..30 {
        rest(&mut ui, 1);
        let now = at(&ui);
        assert!(now > before && now - before < step, "{before} to {now}");
        (step, before) = (now - before, now);
    }
    rest(&mut ui, 300);
    let end = at(&ui);
    assert!(end > from + 100.0 && end < from + 220.0, "{from} to {end}");
    rest(&mut ui, 10);
    assert_eq!(at(&ui), end, "it stands still");
}

#[test]
fn a_press_the_wheel_or_less_movement_stops_a_flick() {
    // A press catches the content, and clicks nothing.
    let (mut ui, page, _) = page(30);
    flick(&mut ui);
    rest(&mut ui, 5);
    let caught = ui.scroll(page);
    while ui.next_event().is_some() {}
    frame(&mut ui, vec2(100.0, 150.0), Hold::Down, true);
    frame(&mut ui, vec2(100.0, 150.0), Hold::Up, true);
    rest(&mut ui, 20);
    assert_eq!(ui.scroll(page), caught);
    assert!(!std::iter::from_fn(|| ui.next_event()).any(|e| matches!(e, UiEvent::Clicked(_))));
    assert!(press(&mut ui, Vec2::ZERO, true), "the next press is a click");

    // The game puts it elsewhere.
    flick(&mut ui);
    ui.set_scroll(page, vec2(0.0, 30.0));
    rest(&mut ui, 20);
    assert_eq!(ui.scroll(page), Some(vec2(0.0, 30.0)));

    // A finger that rested before it let go.
    frame(&mut ui, vec2(100.0, 200.0), Hold::Down, true);
    frame(&mut ui, vec2(100.0, 150.0), Hold::Held, true);
    (0..20).for_each(|_| frame(&mut ui, vec2(100.0, 150.0), Hold::Held, true));
    frame(&mut ui, vec2(100.0, 150.0), Hold::Up, true);
    let left = ui.scroll(page);
    rest(&mut ui, 20);
    assert_eq!(ui.scroll(page), left);

    ui.set_reduced_motion(true);
    ui.set_scroll(page, Vec2::ZERO);
    rest(&mut ui, 1);
    flick(&mut ui);
    let left = ui.scroll(page);
    rest(&mut ui, 20);
    assert_eq!(ui.scroll(page), left);
}
