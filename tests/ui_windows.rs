//! Floating windows, driven headless: dragging by the title bar, resizing
//! from edges and corners within the minimum and maximum size, staying on
//! screen when the window or the UI scale changes, snapping, stacking order,
//! saving and restoring a layout, the keyboard and gamepad paths (the same
//! `UiInput` fields a gamepad fills), and the pointer and keys a desk leaves
//! to the game.
use ponko::prelude::*;
use ponko::ui::{Ui, UiEvent, UiId, UiInput, UiLayout, UiPin, UiRole, UiWidget, UiWindowLayout, UiWindowOptions};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

fn step(ui: &mut Ui, input: UiInput) -> Vec<UiEvent> {
    ui.frame(VIEW, &input);
    ui.events().collect()
}

fn idle(ui: &mut Ui) -> Vec<UiEvent> {
    step(ui, UiInput::default())
}

/// Press at `from`, move to `to`, let go there.
fn drag(ui: &mut Ui, from: Vec2, to: Vec2) -> Vec<UiEvent> {
    let mut events = step(
        ui,
        UiInput {
            pointer: from,
            pressed: true,
            held: true,
            ..Default::default()
        },
    );
    events.extend(step(
        ui,
        UiInput {
            pointer: (from + to) * 0.5,
            held: true,
            ..Default::default()
        },
    ));
    events.extend(step(
        ui,
        UiInput {
            pointer: to,
            held: true,
            ..Default::default()
        },
    ));
    events.extend(step(
        ui,
        UiInput {
            pointer: to,
            released: true,
            ..Default::default()
        },
    ));
    events
}

fn click(ui: &mut Ui, at: Vec2) -> Vec<UiEvent> {
    drag(ui, at, at)
}

fn keys(ui: &mut Ui, input: UiInput) -> Vec<UiEvent> {
    step(ui, input)
}

fn arrow(x: f32, y: f32) -> UiInput {
    UiInput {
        direction: vec2(x, y),
        ..Default::default()
    }
}

fn confirm() -> UiInput {
    UiInput {
        confirm: true,
        ..Default::default()
    }
}

fn cancel() -> UiInput {
    UiInput {
        cancel: true,
        ..Default::default()
    }
}

fn options(x: f32, y: f32, w: f32, h: f32) -> UiWindowOptions {
    UiWindowOptions::default()
        .with_position(vec2(x, y))
        .with_size(vec2(w, h))
}

fn bar(ui: &Ui, window: UiId) -> Vec2 {
    ui.rect(ui.window_title(window).unwrap()).unwrap().center()
}

fn layout(ui: &Ui, window: UiId) -> UiWindowLayout {
    ui.window_layout(window).unwrap()
}

/// A desk with one window holding a button.
fn one_window(opts: UiWindowOptions) -> (Ui, UiId, UiId) {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let window = ui.window(desk, "Inspector", opts).id();
    let body = ui.window_content(window).unwrap();
    let ok = ui.button(body, "OK").id();
    idle(&mut ui);
    (ui, window, ok)
}

#[test]
fn a_window_is_built_from_a_bar_and_a_content_panel() {
    let (ui, window, ok) = one_window(options(40.0, 30.0, 300.0, 200.0));
    assert_eq!(ui.widget(window), Some(UiWidget::Window));
    assert_eq!(ui.widget(ui.window_bar(window).unwrap()), Some(UiWidget::WindowBar));
    assert_eq!(ui.rect(window), Some(Rect::new(40.0, 30.0, 300.0, 200.0)));
    let content = ui.rect(ui.window_content(window).unwrap()).unwrap();
    let bar = ui.rect(ui.window_bar(window).unwrap()).unwrap();
    assert!(bar.max.y <= content.min.y && content.max.y <= 230.0);
    assert!(content.contains(ui.rect(ok).unwrap().center()));
    let tree = ui.accessibility_tree();
    let node = tree.get(window).unwrap();
    assert_eq!((node.role, node.name.as_str()), (UiRole::Window, "Inspector"));
}

#[test]
fn dragging_the_title_bar_moves_the_window() {
    let (mut ui, window, _) = one_window(options(40.0, 30.0, 300.0, 200.0));
    let from = bar(&ui, window);
    let events = drag(&mut ui, from, from + vec2(120.0, 80.0));
    assert_eq!(layout(&ui, window).position, vec2(160.0, 110.0));
    assert_eq!(ui.rect(window).unwrap().min, vec2(160.0, 110.0));
    assert_eq!(events.iter().filter(|&&e| e == UiEvent::Changed(window)).count(), 1);
    // A click on the bar without moving changes nothing.
    let at = bar(&ui, window);
    assert!(!click(&mut ui, at).contains(&UiEvent::Changed(window)));
}

#[test]
fn edges_and_corners_resize_within_the_minimum_and_maximum() {
    let opts = options(100.0, 100.0, 300.0, 200.0)
        .with_min_size(vec2(200.0, 120.0))
        .with_max_size(vec2(420.0, 300.0))
        .with_snap(0.0);
    let (mut ui, window, _) = one_window(opts);
    // The right edge, 50 wider.
    drag(&mut ui, vec2(398.0, 200.0), vec2(448.0, 200.0));
    assert_eq!(layout(&ui, window).size, vec2(350.0, 200.0));
    // The lower right corner, far out: stops at the maximum.
    drag(&mut ui, vec2(448.0, 298.0), vec2(700.0, 560.0));
    assert_eq!(layout(&ui, window).size, vec2(420.0, 300.0));
    // The left edge, far in: stops at the minimum, the right edge stays.
    let right = ui.rect(window).unwrap().max.x;
    drag(&mut ui, vec2(102.0, 200.0), vec2(500.0, 200.0));
    assert_eq!(layout(&ui, window).size.x, 200.0);
    assert_eq!(ui.rect(window).unwrap().max.x, right);
    // The top edge, up: already at its maximum height, so nothing moves.
    drag(&mut ui, vec2(400.0, 102.0), vec2(400.0, 62.0));
    assert_eq!(layout(&ui, window).position.y, 100.0);
    assert_eq!(layout(&ui, window).size.y, 300.0);
    // Down: the top comes down, the bottom stays.
    drag(&mut ui, vec2(400.0, 102.0), vec2(400.0, 142.0));
    assert_eq!(layout(&ui, window).position.y, 140.0);
    assert_eq!(ui.rect(window).unwrap().max.y, 400.0);
    // The grip in the content's lower corner: the width is at its minimum.
    let r = ui.rect(window).unwrap();
    drag(&mut ui, r.max - vec2(8.0, 8.0), r.max - vec2(48.0, 58.0));
    assert_eq!(layout(&ui, window).size, vec2(200.0, 210.0));
}

#[test]
fn an_edge_dragged_past_the_screen_stops_there_and_the_other_edge_stays() {
    let at = |ui: &Ui, window| ui.rect(window).unwrap();
    for snap in [0.0, 8.0] {
        let (mut ui, window, _) = one_window(options(100.0, 100.0, 300.0, 200.0).with_snap(snap));
        let before = at(&ui, window);
        // The left edge, then the top one, far out of the screen.
        drag(&mut ui, vec2(102.0, 200.0), vec2(-60.0, 200.0));
        assert_eq!((at(&ui, window).min.x, at(&ui, window).max.x), (0.0, before.max.x));
        drag(&mut ui, vec2(200.0, 102.0), vec2(200.0, -60.0));
        assert_eq!((at(&ui, window).min.y, at(&ui, window).max.y), (0.0, before.max.y));
        // The right and the lower edge.
        let view = ui.rect(ui.parent(window).unwrap()).unwrap().max;
        drag(&mut ui, vec2(398.0, 200.0), vec2(view.x + 90.0, 200.0));
        drag(&mut ui, vec2(200.0, 298.0), vec2(200.0, view.y + 90.0));
        assert_eq!((at(&ui, window).min, at(&ui, window).max), (Vec2::ZERO, view));
    }
    // And by keys.
    let (mut ui, window, _) = one_window(options(100.0, 100.0, 300.0, 200.0).with_snap(0.0));
    ui.set_focus(ui.window_bar(window).unwrap());
    keys(&mut ui, confirm());
    for _ in 0..80 {
        let shift = true;
        keys(
            &mut ui,
            UiInput {
                shift,
                ..arrow(1.0, 1.0)
            },
        );
        keys(&mut ui, UiInput::default());
    }
    assert_eq!(at(&ui, window).min, vec2(100.0, 100.0));
    assert_eq!(at(&ui, window).max, ui.rect(ui.parent(window).unwrap()).unwrap().max);
}

#[test]
fn a_window_that_isnt_resizable_ignores_its_edges() {
    let (mut ui, window, _) = one_window(options(100.0, 100.0, 300.0, 200.0).with_resizable(false));
    drag(&mut ui, vec2(398.0, 200.0), vec2(448.0, 200.0));
    assert_eq!(layout(&ui, window).size, vec2(300.0, 200.0));
}

#[test]
fn windows_stay_on_screen_when_the_window_shrinks_or_the_scale_grows() {
    let (mut ui, window, _) = one_window(options(500.0, 350.0, 280.0, 200.0));
    // Dragged far off: kept inside.
    let from = bar(&ui, window);
    drag(&mut ui, from, from + vec2(600.0, 600.0));
    assert_eq!(ui.rect(window).unwrap().max, VIEW);
    assert_eq!(layout(&ui, window).position, vec2(520.0, 400.0));
    // The game window shrinks: the window moves in, then back when it grows.
    ui.frame(vec2(640.0, 480.0), &UiInput::default());
    assert_eq!(ui.rect(window).unwrap().max, vec2(640.0, 480.0));
    assert_eq!(
        layout(&ui, window).position,
        vec2(520.0, 400.0),
        "the arrangement is kept"
    );
    idle(&mut ui);
    assert_eq!(ui.rect(window).unwrap().min, vec2(520.0, 400.0));
    // Smaller than the window: shrunk to fit (not below its minimum).
    ui.frame(vec2(200.0, 150.0), &UiInput::default());
    let r = ui.rect(window).unwrap();
    assert_eq!(r.min, Vec2::ZERO);
    assert_eq!(r.size(), vec2(200.0, 150.0));
    // A larger UI scale: kept inside in UI units.
    ui.set_scale(2.0);
    idle(&mut ui);
    let r = ui.rect(window).unwrap();
    assert!(r.max.x <= VIEW.x + 0.01 && r.max.y <= VIEW.y + 0.01, "{r:?}");
    assert_eq!(r.size(), vec2(560.0, 400.0));
}

#[test]
fn dragged_edges_snap_to_the_screen_and_to_other_windows() {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let left = ui.window(desk, "Left", options(10.0, 100.0, 200.0, 150.0)).id();
    let right = ui.window(desk, "Right", options(400.0, 100.0, 200.0, 150.0)).id();
    idle(&mut ui);
    // Within 8 of the left window's right edge (210): snaps flush to it.
    let from = bar(&ui, right);
    drag(&mut ui, from, from - vec2(185.0, 3.0));
    assert_eq!(layout(&ui, right).position.x, 210.0);
    // Within 8 of the screen's top: snaps to 0.
    let from = bar(&ui, left);
    drag(&mut ui, from, from - vec2(0.0, 94.0));
    assert_eq!(layout(&ui, left).position.y, 0.0);
    // Off: lands where it is dropped.
    ui.set_window_layout(right, layout(&ui, right).with_position(vec2(400.0, 100.0)));
    let (mut plain, window, _) = one_window(options(400.0, 100.0, 200.0, 150.0).with_snap(0.0));
    let from = bar(&plain, window);
    drag(&mut plain, from, from - vec2(395.0, 0.0));
    assert_eq!(layout(&plain, window).position.x, 5.0);
}

#[test]
fn a_press_brings_a_window_to_the_front_and_the_rest_keep_their_order() {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let windows: Vec<UiId> = (0..3)
        .map(|i| {
            let x = 50.0 + i as f32 * 60.0;
            ui.window(desk, format!("W{i}"), options(x, 50.0 + i as f32 * 40.0, 250.0, 200.0))
                .id()
        })
        .collect();
    idle(&mut ui);
    let order = |ui: &Ui| windows.iter().map(|&w| layout(ui, w).order).collect::<Vec<_>>();
    assert_eq!(order(&ui), [0, 1, 2], "the newest in front");
    // A spot all three cover: the front one is hit.
    let shared = vec2(200.0, 200.0);
    assert_eq!(
        ui.hit_test(shared).and_then(|id| ui_window_of(&ui, id)),
        Some(windows[2])
    );
    // A press on the back window's visible corner raises it alone.
    click(&mut ui, vec2(60.0, 70.0));
    assert_eq!(order(&ui), [2, 0, 1]);
    assert_eq!(
        ui.hit_test(shared).and_then(|id| ui_window_of(&ui, id)),
        Some(windows[0])
    );
    // Stable: a press on the middle one's corner showing between the
    // others puts it in front and keeps the other two as they were.
    click(&mut ui, vec2(330.0, 100.0));
    assert_eq!(order(&ui), [1, 2, 0]);
}

/// The window node `id` is in.
fn ui_window_of(ui: &Ui, mut id: UiId) -> Option<UiId> {
    loop {
        if ui.widget(id) == Some(UiWidget::Window) {
            return Some(id);
        }
        id = ui.parent(id)?;
    }
}

#[test]
fn a_saved_layout_restores_places_sizes_states_and_order() {
    let build = || {
        let mut ui = Ui::default();
        let desk = ui.desk();
        let ids: Vec<UiId> = ["List", "Finances", "Map"]
            .iter()
            .enumerate()
            .map(|(i, title)| {
                ui.window(desk, title, options(20.0 + 30.0 * i as f32, 20.0, 260.0, 180.0))
                    .id()
            })
            .collect();
        idle(&mut ui);
        (ui, ids)
    };
    let (mut ui, ids) = build();
    // The player arranges them.
    let from = bar(&ui, ids[0]);
    drag(&mut ui, from, from + vec2(300.0, 200.0));
    ui.set_window_collapsed(ids[1], true);
    ui.set_window_open(ids[2], false);
    ui.raise_window(ids[1]);
    idle(&mut ui);
    let saved: Vec<String> = ids
        .iter()
        .map(|&w| serde_json::to_string(&layout(&ui, w)).unwrap())
        .collect();
    // A fresh UI, restored in another order than saved.
    let (mut fresh, new_ids) = build();
    for i in [2, 0, 1] {
        let back: UiWindowLayout = serde_json::from_str(&saved[i]).unwrap();
        fresh.set_window_layout(new_ids[i], back);
    }
    idle(&mut fresh);
    for (&a, &b) in ids.iter().zip(&new_ids) {
        assert_eq!(layout(&ui, a), layout(&fresh, b));
        assert_eq!(ui.rect(a), fresh.rect(b));
        assert_eq!(ui.is_shown(a), fresh.is_shown(b));
    }
    assert!(fresh.is_window_collapsed(new_ids[1]) && !fresh.is_window_open(new_ids[2]));
    // A field missing from an older save takes its default.
    let old: UiWindowLayout = serde_json::from_str(r#"{"position":[5.0,6.0],"size":[300.0,200.0]}"#).unwrap();
    assert!(old.open && !old.collapsed);
}

#[test]
fn collapsing_keeps_the_title_bar_and_closing_hides_the_window() {
    let (mut ui, window, ok) = one_window(options(40.0, 30.0, 300.0, 200.0));
    let collapse = ui
        .accessibility_tree()
        .nodes()
        .iter()
        .find(|n| n.name == "Collapse")
        .unwrap()
        .id;
    let at = ui.rect(collapse).unwrap().center();
    let events = click(&mut ui, at);
    assert!(events.contains(&UiEvent::Changed(window)));
    assert!(
        !events.iter().any(|e| matches!(e, UiEvent::Clicked(_))),
        "the window takes its buttons' clicks"
    );
    assert!(ui.is_window_collapsed(window) && !ui.is_shown(ok));
    let bar_rect = ui.rect(ui.window_bar(window).unwrap()).unwrap();
    assert_eq!(ui.rect(window).unwrap().max.y, bar_rect.max.y + 5.0);
    assert_eq!(ui.text(collapse), Some("+"));
    assert_eq!(ui.accessible_name(collapse), Some("Expand"));
    let at = ui.rect(collapse).unwrap().center();
    click(&mut ui, at);
    assert!(!ui.is_window_collapsed(window) && ui.is_shown(ok));
    let close = ui
        .accessibility_tree()
        .nodes()
        .iter()
        .find(|n| n.name == "Close")
        .unwrap()
        .id;
    let at = ui.rect(close).unwrap().center();
    let events = click(&mut ui, at);
    assert!(events.contains(&UiEvent::Closed(window)));
    assert!(!ui.is_window_open(window) && !ui.is_shown(window));
    ui.set_window_open(window, true);
    idle(&mut ui);
    assert!(ui.is_shown(ok));
}

#[test]
fn keys_pick_a_window_up_move_resize_and_put_it_back() {
    let (mut ui, window, _) = one_window(options(100.0, 100.0, 300.0, 200.0).with_snap(0.0));
    let bar_id = ui.window_bar(window).unwrap();
    assert!(ui.set_focus(bar_id));
    // Not picked up: the arrows move the focus, not the window.
    keys(&mut ui, arrow(1.0, 0.0));
    assert_eq!(layout(&ui, window).position, vec2(100.0, 100.0));
    ui.set_focus(bar_id);
    keys(&mut ui, confirm()); // pick up
    let events = keys(&mut ui, arrow(1.0, 0.0));
    keys(&mut ui, arrow(0.0, 1.0));
    assert!(events.contains(&UiEvent::Changed(window)));
    assert_eq!(layout(&ui, window).position, vec2(116.0, 116.0));
    // Shift and the arrows resize.
    keys(
        &mut ui,
        UiInput {
            shift: true,
            ..arrow(1.0, 1.0)
        },
    );
    assert_eq!(layout(&ui, window).size, vec2(316.0, 216.0));
    // A gamepad: the menu input (North) switches to resizing.
    keys(
        &mut ui,
        UiInput {
            menu: true,
            ..Default::default()
        },
    );
    keys(&mut ui, arrow(-1.0, 0.0));
    assert_eq!(layout(&ui, window).size, vec2(300.0, 216.0));
    keys(&mut ui, confirm()); // put down
    keys(&mut ui, arrow(1.0, 0.0));
    assert_eq!(
        layout(&ui, window).position,
        vec2(116.0, 116.0),
        "put down: arrows move the focus"
    );
    // Picked up again and cancelled: back where it was picked up.
    ui.set_focus(bar_id);
    keys(&mut ui, confirm());
    keys(&mut ui, arrow(1.0, 0.0));
    keys(&mut ui, arrow(1.0, 0.0));
    keys(&mut ui, cancel());
    assert_eq!(layout(&ui, window).position, vec2(116.0, 116.0));
    assert!(ui.is_window_open(window), "cancel put it back; it didn't close it");
}

#[test]
fn cancel_closes_the_window_holding_the_focus() {
    let (mut ui, window, ok) = one_window(options(40.0, 30.0, 300.0, 200.0));
    ui.set_focus(ok);
    let events = keys(&mut ui, cancel());
    assert!(events.contains(&UiEvent::Closed(window)));
    assert!(!ui.is_window_open(window) && ui.focus().is_none());
    // A window that isn't closable stays.
    let (mut ui, window, ok) = one_window(options(40.0, 30.0, 300.0, 200.0).with_closable(false));
    ui.set_focus(ok);
    keys(&mut ui, cancel());
    assert!(ui.is_window_open(window));
}

#[test]
fn next_and_previous_window_cycle_through_every_window() {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let ids: Vec<UiId> = (0..3)
        .map(|i| {
            ui.window(
                desk,
                format!("W{i}"),
                options(40.0 * i as f32, 40.0 * i as f32, 240.0, 160.0),
            )
            .id()
        })
        .collect();
    let buttons: Vec<UiId> = ids
        .iter()
        .map(|&w| {
            let body = ui.window_content(w).unwrap();
            ui.button(body, "Go").id()
        })
        .collect();
    idle(&mut ui);
    let focused_window = |ui: &Ui| ui.focus().and_then(|f| ui_window_of(ui, f));
    let front = |ui: &Ui| ids.iter().copied().find(|&w| layout(ui, w).order == 2);
    // From outside every window: the front one, on its title bar.
    ui.focus_next_window();
    idle(&mut ui);
    assert_eq!(focused_window(&ui), Some(ids[2]));
    assert_eq!(ui.focus(), ui.window_bar(ids[2]));
    // Then the one at the back each time, brought to the front: all three.
    let mut seen = vec![];
    for _ in 0..3 {
        ui.focus_next_window();
        idle(&mut ui);
        let w = focused_window(&ui).unwrap();
        assert_eq!(front(&ui), Some(w));
        seen.push(w);
    }
    seen.sort_by_key(|w| w.bits());
    assert_eq!(seen, ids);
    // The focus inside a window is remembered.
    ui.set_focus(buttons[0]);
    idle(&mut ui);
    for _ in 0..3 {
        ui.focus_next_window();
        idle(&mut ui);
    }
    assert_eq!(ui.focus(), Some(buttons[0]));
    // Previous goes the other way: the front one goes to the back.
    let before = focused_window(&ui).unwrap();
    ui.focus_previous_window();
    idle(&mut ui);
    let after = focused_window(&ui).unwrap();
    assert_ne!(after, before);
    assert_eq!(layout(&ui, before).order, 0);
    assert_eq!(front(&ui), Some(after));
}

#[test]
fn tabbing_into_a_window_brings_it_to_the_front() {
    let mut ui = Ui::default();
    let desk = ui.desk();
    let back = ui.window(desk, "Back", options(10.0, 10.0, 240.0, 160.0)).id();
    let front = ui.window(desk, "Front", options(300.0, 10.0, 240.0, 160.0)).id();
    let body = ui.window_content(back).unwrap();
    let go = ui.button(body, "Go").id();
    idle(&mut ui);
    assert_eq!(layout(&ui, front).order, 1);
    ui.set_focus(go);
    keys(
        &mut ui,
        UiInput {
            next: true,
            ..Default::default()
        },
    );
    keys(
        &mut ui,
        UiInput {
            previous: true,
            ..Default::default()
        },
    );
    assert_eq!(ui.focus(), Some(go));
    assert_eq!(layout(&ui, back).order, 1);
}

#[test]
fn a_desk_lets_the_game_have_the_pointer_and_keys_outside_windows() {
    let (mut ui, window, ok) = one_window(options(40.0, 30.0, 300.0, 200.0));
    // Between windows: the game's.
    step(
        &mut ui,
        UiInput {
            pointer: vec2(600.0, 500.0),
            ..Default::default()
        },
    );
    assert!(!ui.wants_pointer() && !ui.wants_keyboard());
    assert_eq!(ui.hit_test(vec2(600.0, 500.0)), None);
    // Over a window, even its empty content and its frame: the UI's.
    for at in [vec2(41.0, 100.0), vec2(300.0, 200.0), vec2(200.0, 40.0)] {
        step(
            &mut ui,
            UiInput {
                pointer: at,
                ..Default::default()
            },
        );
        assert!(ui.wants_pointer(), "{at}");
    }
    // The arrows and Escape are the game's while nothing is focused.
    keys(&mut ui, arrow(0.0, 1.0));
    assert_eq!(ui.focus(), None);
    let events = keys(&mut ui, cancel());
    assert!(events.is_empty() && ui.top_screen().is_some());
    // A click on a window's button focuses it: then the keys are the UI's.
    let at = ui.rect(ok).unwrap().center();
    click(&mut ui, at);
    assert_eq!(ui.focus(), Some(ok));
    assert!(ui.wants_keyboard());
    // A click outside every window gives them back.
    click(&mut ui, vec2(600.0, 500.0));
    assert!(ui.focus().is_none() && !ui.wants_keyboard());
    let _ = window;
}

#[test]
fn a_click_on_a_button_beside_the_windows_leaves_the_game_its_keys() {
    let (mut ui, _, ok) = one_window(options(40.0, 30.0, 300.0, 200.0));
    let desk = ui.top_screen().unwrap();
    let row = ui
        .panel(desk)
        .layout(UiLayout::fixed(200.0, 40.0).pin(UiPin::BottomRight))
        .id();
    let tool = ui.button(row, "Road").id();
    idle(&mut ui);
    let at = ui.rect(tool).unwrap().center();
    let clicked = |events: &[UiEvent]| events.iter().any(|e| matches!(e, UiEvent::Clicked(id) if *id == tool));
    assert!(clicked(&click(&mut ui, at)));
    assert!(ui.focus().is_none() && !ui.wants_keyboard());
    // It takes them back from a window as well.
    let inside = ui.rect(ok).unwrap().center();
    click(&mut ui, inside);
    assert!(ui.wants_keyboard());
    assert!(clicked(&click(&mut ui, at)));
    assert!(!ui.wants_keyboard());
}

#[test]
fn a_press_on_a_window_is_the_uis_and_one_beside_it_the_worlds() {
    // What a world-clicking system checks (`!ctx.ui.wants_pointer()`), on
    // the frame of the press and while held.
    let (mut ui, _, _) = one_window(options(100.0, 100.0, 200.0, 200.0));
    for (at, over) in [(vec2(150.0, 150.0), true), (vec2(500.0, 150.0), false)] {
        let press = UiInput {
            pointer: at,
            pressed: true,
            held: true,
            ..Default::default()
        };
        step(&mut ui, press);
        assert_eq!(ui.wants_pointer(), over, "{at}");
        step(
            &mut ui,
            UiInput {
                pointer: at + vec2(30.0, 0.0),
                held: true,
                ..Default::default()
            },
        );
        assert_eq!(ui.wants_pointer(), over, "held from {at}");
        step(
            &mut ui,
            UiInput {
                pointer: at,
                released: true,
                ..Default::default()
            },
        );
    }
}

/// Right-to-left text is found with `text-shaping`.
#[cfg(feature = "text-shaping")]
#[test]
fn a_right_to_left_title_puts_the_buttons_on_the_left() {
    let (mut ui, window, _) = one_window(options(40.0, 30.0, 300.0, 200.0));
    let title = ui.window_title(window).unwrap();
    ui.set_text(title, "\u{645}\u{62e}\u{632}\u{646}"); // Arabic: "store"
    idle(&mut ui);
    let close = ui
        .accessibility_tree()
        .nodes()
        .iter()
        .find(|n| n.name == "Close")
        .unwrap()
        .id;
    assert!(ui.rect(close).unwrap().max.x < ui.rect(title).unwrap().min.x + 1.0);
}

#[test]
fn the_window_buttons_names_follow_the_language() {
    use ponko::locale::{StringTable, Strings};
    let (mut ui, window, _) = one_window(options(40.0, 30.0, 300.0, 200.0));
    let mut strings = Strings::default();
    // A language that the engine has no words of its own for.
    let mut table = StringTable::new("is");
    table.set("ui.window.close", "Loka");
    strings.insert(table);
    ui.localize(&strings);
    idle(&mut ui);
    let tree = ui.accessibility_tree();
    assert!(tree.nodes().iter().any(|n| n.name == "Loka"));
    assert!(
        tree.nodes().iter().any(|n| n.name == "Collapse"),
        "a missing key stays English"
    );
    let _ = window;
}

#[test]
fn removing_a_desk_forgets_its_windows() {
    let (mut ui, window, _) = one_window(options(40.0, 30.0, 300.0, 200.0));
    let desk = ui.parent(window).unwrap();
    ui.remove(desk);
    idle(&mut ui);
    assert!(ui.window_layout(window).is_none());
    assert!(ui.top_screen().is_none());
}

// ---- the guide's example ------------------------------------------------------

/// The guide's example, `examples/ui_windows.rs`: its nodes, what it does
/// with an event and its layout saving, without its `main`.
#[allow(dead_code)]
#[path = "../examples/ui_windows.rs"]
mod studio;

#[test]
fn the_window_example_reacts_and_restores_its_layout() {
    let mut ui = Ui::default();
    let s = studio::build(&mut ui);
    idle(&mut ui);
    let mut background = ui.color(s.background).unwrap();
    // Its saved layout, then the brush window dragged and the canvas closed.
    let saved = studio::save_layout(&ui, &s);
    let bar = ui.rect(ui.window_bar(s.brush).unwrap()).unwrap();
    drag(&mut ui, bar.center(), bar.center() + vec2(200.0, 100.0));
    let close = ui.rect(ui.window_bar(s.canvas).unwrap()).unwrap();
    for event in click(&mut ui, vec2(close.max.x - 10.0, close.center().y)) {
        studio::react(&mut ui, &s, event, &mut background);
    }
    assert!(!ui.is_window_open(s.canvas));
    studio::restore_layout(&mut ui, &s, &saved);
    idle(&mut ui);
    assert!(ui.is_window_open(s.canvas));
    assert_eq!(ui.window_layout(s.brush).unwrap().position, vec2(20.0, 20.0));
    // A colour chosen in the canvas's pop-up is the background at once.
    let button = ui.rect(s.background).unwrap().center();
    click(&mut ui, button);
    let pop = ui.top_screen().unwrap();
    let area = ui.rect(ui.color_picker_parts(pop).unwrap().area).unwrap();
    let mut events = step(
        &mut ui,
        UiInput {
            pointer: area.min + vec2(2.0, 2.0),
            pressed: true,
            held: true,
            ..Default::default()
        },
    );
    events.extend(step(
        &mut ui,
        UiInput {
            pointer: area.min + vec2(2.0, 2.0),
            released: true,
            ..Default::default()
        },
    ));
    for event in events {
        studio::react(&mut ui, &s, event, &mut background);
    }
    assert_eq!(Some(background), ui.color(s.background));
    assert!(background.r > 0.9 && background.g > 0.9, "near white: {background:?}");
    assert_eq!(ui.text(s.status), Some("Background set"));
}

#[test]
fn a_collapsed_window_that_is_clicked_or_moved_keeps_its_height() {
    let view = vec2(800.0, 600.0);
    let mut ui = Ui::default();
    let desk = ui.desk();
    let a = ui.window(desk, "A", UiWindowOptions::default()).id();
    let b = ui.window(desk, "B", UiWindowOptions::default()).id();
    // Both at the same order, as a "reset windows" button gives them.
    ui.set_window_layout(a, UiWindowLayout::default().with_position(vec2(20.0, 20.0)));
    ui.set_window_layout(b, UiWindowLayout::default().with_position(vec2(320.0, 20.0)));
    let size = ui.window_layout(a).unwrap().size;
    ui.set_window_collapsed(a, true);
    ui.frame(view, &UiInput::default());

    let at = ui.rect(ui.window_title(a).unwrap()).unwrap().center();
    let press = |pointer, pressed, held| UiInput {
        pointer,
        pressed,
        held,
        released: !held,
        ..Default::default()
    };
    ui.frame(view, &press(at, true, true));
    ui.frame(view, &press(at, false, true));
    ui.frame(view, &press(at, false, false));
    assert_eq!(ui.window_layout(a).unwrap().size, size, "clicked");
    assert_eq!(ui.window_layout(a).unwrap().order, 1, "and in front");
    ui.frame(view, &press(at, true, true));
    ui.frame(view, &press(at + vec2(0.0, 300.0), false, true));
    ui.frame(view, &press(at + vec2(0.0, 300.0), false, false));
    ui.set_window_collapsed(a, false);
    ui.frame(view, &UiInput::default());
    let now = ui.window_layout(a).unwrap();
    assert_eq!((now.position, now.size), (vec2(20.0, 320.0), size), "moved");
}
