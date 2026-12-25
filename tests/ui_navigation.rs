//! Moving through the retained UI without a pointer: held keys, d-pads and
//! sticks, spatial navigation, scroll areas and long pop-ups. Tests marked
//! with a scenario run the engine's own input, as a window's frame does.
use std::cell::RefCell;
use std::rc::Rc;

use ponko::actions::InputEvent;
use ponko::input::{Gamepad, GamepadAxis, GamepadButton};
use ponko::prelude::*;
use ponko::scenario::InputScenario;
use ponko::ui::{Ui, UiEvent, UiId, UiInput, UiLayout, UiNavigation};

/// Runs `scenario` for `frames` whole frames of 1/60 s and returns what
/// `read` saw after each one.
fn drive<T: 'static>(
    scenario: InputScenario,
    frames: u64,
    setup: impl FnOnce(&mut Ctx) + 'static,
    read: impl Fn(&mut Ctx) -> T + 'static,
) -> Vec<T> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    let (_, report) = Game::new("navigation", 640, 480)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            let now = read(ctx);
            seen.borrow_mut().push(now);
        })
        .run_headless_scenario_with(scenario.duration(frames), setup);
    report.assert_passed();
    log.take()
}

/// How often consecutive entries differ.
fn changes<T: PartialEq>(log: &[T]) -> usize {
    log.windows(2).filter(|w| w[0] != w[1]).count()
}

fn pad() -> Gamepad {
    Gamepad::from_slot(0).unwrap()
}

/// Holds `button` of the first gamepad from frame 1 on.
fn hold_pad(button: GamepadButton) -> InputScenario {
    InputScenario::new()
        .at(0, InputEvent::GamepadConnected(pad()))
        .at(1, InputEvent::GamepadButton(pad(), button, true))
}

fn hold_key(key: Key) -> InputScenario {
    InputScenario::new().at(1, InputEvent::Key(key, true))
}

// ---- held keys (#1128) --------------------------------------------------------

/// A focused text field holding "0123456789", its caret at the end.
fn ten_characters(ctx: &mut Ctx) {
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let field = ctx
        .ui
        .text_input(root)
        .text("0123456789")
        .name("field")
        .layout(UiLayout::fixed(300.0, 30.0))
        .id();
    ctx.ui.push_modeless(root);
    ctx.ui.set_focus(field);
}

fn field_text(ctx: &mut Ctx) -> String {
    let field = ctx.ui.find("field").unwrap();
    ctx.ui.text(field).unwrap().to_string()
}

#[test]
fn a_held_backspace_erases_after_a_delay_and_again_at_the_rate() {
    let texts = drive(
        hold_key(Key::Backspace).at(0, InputEvent::Key(Key::End, true)),
        61,
        ten_characters,
        field_text,
    );
    assert_eq!(texts[1].len(), 9, "the press itself erases one");
    assert_eq!(texts[20].len(), 9, "nothing more before the delay");
    assert!(texts[60].len() <= 3, "held for a second: {:?}", texts[60]);
}

/// A focused list of 100 rows with row 0 chosen, a button above and below.
fn hundred_rows(ctx: &mut Ctx) {
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    ctx.ui.button(root, "Above").layout(UiLayout::fixed(200.0, 30.0));
    let list = ctx
        .ui
        .list(root, 24.0)
        .name("list")
        .layout(UiLayout::fixed(200.0, 240.0))
        .id();
    ctx.ui.set_items(list, (0..100).map(|i| format!("Row {i}")));
    ctx.ui.set_selected(list, Some(0));
    ctx.ui
        .button(root, "Below")
        .name("below")
        .layout(UiLayout::fixed(200.0, 30.0));
    ctx.ui.push_modeless(root);
    ctx.ui.set_focus(list);
}

fn chosen_row(ctx: &mut Ctx) -> usize {
    let list = ctx.ui.find("list").unwrap();
    ctx.ui.selected(list).unwrap()
}

#[test]
fn a_held_arrow_and_a_held_d_pad_walk_down_a_list_alike() {
    let by_key = drive(hold_key(Key::Down), 61, hundred_rows, chosen_row);
    let by_pad = drive(hold_pad(GamepadButton::DPadDown), 61, hundred_rows, chosen_row);
    assert_eq!(by_key[1], 1, "the press itself moves one row");
    assert_eq!(by_key[20], 1, "nothing more before the delay");
    assert!((6..=12).contains(&by_key[60]), "held for a second: {}", by_key[60]);
    assert_eq!(changes(&by_key), by_key[60], "one row at a time");
    assert_eq!(by_key, by_pad);
}

#[test]
fn held_confirm_and_cancel_act_once() {
    for (scenario, what) in [
        (hold_key(Key::Enter), "Enter"),
        (hold_key(Key::Space), "Space"),
        (hold_pad(GamepadButton::South), "South"),
    ] {
        let on = drive(
            scenario,
            90,
            |ctx| {
                let root = ctx.ui.root().layout(UiLayout::fill()).id();
                let music = ctx
                    .ui
                    .toggle(root, "Music")
                    .name("music")
                    .layout(UiLayout::fixed(120.0, 30.0))
                    .id();
                ctx.ui.push_modeless(root);
                ctx.ui.set_focus(music);
            },
            |ctx| {
                let id = ctx.ui.find("music").unwrap();
                ctx.ui.value(id).unwrap()
            },
        );
        assert_eq!(changes(&on), 1, "{what} held flipped the toggle more than once");
    }
    for scenario in [hold_key(Key::Escape), hold_pad(GamepadButton::East)] {
        let open = drive(
            scenario,
            90,
            |ctx| {
                for _ in 0..3 {
                    let root = ctx.ui.root().layout(UiLayout::fill()).id();
                    ctx.ui.button(root, "OK").layout(UiLayout::fixed(120.0, 30.0));
                    ctx.ui.push_modeless(root);
                }
            },
            |ctx| ctx.ui.top_screen(),
        );
        assert_eq!(changes(&open), 1, "a held cancel closed more than one screen");
    }
}

#[test]
fn the_delay_and_the_rate_of_held_keys_can_be_set() {
    fn rows_with(navigation: UiNavigation) -> usize {
        *drive(
            hold_key(Key::Down),
            121,
            move |ctx| {
                hundred_rows(ctx);
                ctx.ui.set_navigation(navigation);
            },
            chosen_row,
        )
        .last()
        .unwrap()
    }
    let usual = rows_with(UiNavigation::default());
    let slow = rows_with(UiNavigation::default().with_repeat_delay(1.0).with_repeat_rate(2.0));
    let fast = rows_with(UiNavigation::default().with_repeat_delay(0.1).with_repeat_rate(30.0));
    let never = rows_with(UiNavigation::default().with_repeat_rate(0.0));
    assert!((3..=5).contains(&slow), "2 a second after a second: {slow}");
    assert!(slow < usual && usual < fast, "{slow} < {usual} < {fast}");
    assert_eq!(never, 1, "a rate of zero turns repeating off");
}

#[test]
fn a_held_arrow_stops_at_a_lists_end_and_the_next_press_leaves_it() {
    let scenario = hold_key(Key::Down)
        .at(1000, InputEvent::Key(Key::Down, false))
        .at(1002, InputEvent::Key(Key::Down, true));
    let seen = drive(scenario, 1003, hundred_rows, |ctx| {
        let list = ctx.ui.find("list").unwrap();
        (chosen_row(ctx), ctx.ui.focus() == Some(list))
    });
    assert_eq!(seen[999], (99, true), "held to the last row, and no further");
    assert!(!seen[1002].1, "a press at the end goes on to the button below");
}

// ---- sticks and buttons (#1150) -----------------------------------------------

/// A menu of three buttons in a column and one to the right, Play focused.
fn play_and_quit(ctx: &mut Ctx) {
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    ctx.ui
        .button(root, "Play")
        .name("Play")
        .focused()
        .layout(UiLayout::fixed(120.0, 30.0));
    ctx.ui
        .button(root, "Load")
        .name("Load")
        .layout(UiLayout::fixed(120.0, 30.0));
    ctx.ui
        .button(root, "Quit")
        .name("Quit")
        .layout(UiLayout::fixed(120.0, 30.0));
    let help = UiLayout::anchored(0.0, 0.0, 0.0, 0.0)
        .left(300.0)
        .width(120.0)
        .height(30.0);
    ctx.ui.button(root, "Help").name("Help").layout(help);
    ctx.ui.push_modeless(root);
}

fn focused_name(ctx: &mut Ctx) -> String {
    let id = ctx.ui.focus().unwrap();
    ctx.ui.name(id).unwrap().to_string()
}

fn stick(scenario: InputScenario, frame: u64, x: f32, y: f32) -> InputScenario {
    scenario
        .at(frame, InputEvent::GamepadAxis(pad(), GamepadAxis::LeftStickX, x))
        .at(frame, InputEvent::GamepadAxis(pad(), GamepadAxis::LeftStickY, y))
}

fn with_pad() -> InputScenario {
    InputScenario::new().at(0, InputEvent::GamepadConnected(pad()))
}

#[test]
fn the_left_stick_moves_the_focus_and_repeats_like_the_d_pad() {
    let by_stick = drive(stick(with_pad(), 1, 0.0, 1.0), 61, hundred_rows, chosen_row);
    let by_pad = drive(hold_pad(GamepadButton::DPadDown), 61, hundred_rows, chosen_row);
    assert!(by_pad[60] > 5);
    assert_eq!(by_stick, by_pad);
    let menu = drive(
        stick(stick(stick(with_pad(), 1, 0.0, 1.0), 5, 0.0, 0.0), 8, 0.0, -1.0),
        10,
        play_and_quit,
        focused_name,
    );
    assert_eq!((&*menu[4], &*menu[9]), ("Load", "Play"));
}

#[test]
fn a_game_can_swap_confirm_and_cancel_and_move_the_menu_button() {
    fn setup(ctx: &mut Ctx) {
        let root = ctx.ui.root().layout(UiLayout::fill()).id();
        ctx.ui
            .button(root, "Potion")
            .name("potion")
            .focused()
            .context_menu(["Use"])
            .layout(UiLayout::fixed(120.0, 30.0));
        ctx.ui.push_modeless(root);
        ctx.ui.set_navigation(
            UiNavigation::default()
                .with_confirm(GamepadButton::East)
                .with_cancel(GamepadButton::South)
                .with_menu(GamepadButton::West),
        );
    }
    /// Whether the press clicked, closed the screen, opened the menu.
    fn seen(ctx: &mut Ctx) -> (bool, bool, bool) {
        let potion = ctx.ui.find("potion").unwrap();
        let menu = ctx.ui.popup_owner().is_some();
        let events: Vec<UiEvent> = ctx.ui.events().collect();
        (
            events.contains(&UiEvent::Clicked(potion)),
            events.iter().any(|e| matches!(e, UiEvent::ScreenPopped(_))),
            menu,
        )
    }
    let press = |button| drive(hold_pad(button), 2, setup, seen)[1];
    assert_eq!(press(GamepadButton::East), (true, false, false));
    assert_eq!(press(GamepadButton::South), (false, true, false));
    assert_eq!(press(GamepadButton::West), (false, false, true));
    assert_eq!(press(GamepadButton::North), (false, false, false));
}

// ---- spatial navigation (#1129) -------------------------------------------------

/// A settings page: a label on the left of each row, 48 units a row, and a
/// control in a 300 wide column on the right: sliders and a button as wide as
/// the column, toggles 70 wide at `left` in it. Returns the controls.
fn settings_page(ui: &mut Ui, left: f32) -> Vec<UiId> {
    let root = ui.root().layout(UiLayout::fill()).id();
    let mut controls = Vec::new();
    for (row, name) in ["Volume", "Fullscreen", "Brightness", "Subtitles", "Reset"]
        .iter()
        .enumerate()
    {
        let at = |x: f32, width: f32| {
            UiLayout::anchored(0.0, 0.0, 0.0, 0.0)
                .left(x)
                .top(row as f32 * 48.0)
                .width(width)
                .height(32.0)
        };
        ui.label(root, name).layout(at(20.0, 160.0));
        controls.push(match row {
            0 | 2 => ui.slider(root).layout(at(200.0, 300.0)).id(),
            4 => ui.button(root, name).layout(at(200.0, 300.0)).id(),
            _ => ui.toggle(root, "").layout(at(200.0 + left, 70.0)).id(),
        });
    }
    ui.push_modeless(root);
    controls
}

/// The focus after one step `(x, y)`.
fn press(ui: &mut Ui, x: f32, y: f32) -> Option<UiId> {
    ui.frame(
        vec2(640.0, 480.0),
        &UiInput {
            direction: vec2(x, y),
            ..Default::default()
        },
    );
    ui.focus()
}

#[test]
fn down_and_up_visit_every_row_of_a_settings_page() {
    for left in [0.0, 115.0, 230.0] {
        let mut ui = Ui::default();
        let rows = settings_page(&mut ui, left);
        ui.set_focus(rows[0]);
        for &row in &rows[1..] {
            assert_eq!(press(&mut ui, 0.0, 1.0), Some(row), "down, toggles {left} in");
        }
        for &row in rows[..4].iter().rev() {
            assert_eq!(press(&mut ui, 0.0, -1.0), Some(row), "up, toggles {left} in");
        }
    }
}

#[test]
fn a_grid_and_side_by_side_columns_keep_the_focus_in_its_row_or_column() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let mut add = |x: f32, y: f32, w: f32, h: f32| {
        let at = UiLayout::anchored(0.0, 0.0, 0.0, 0.0).left(x).top(y).width(w).height(h);
        ui.button(root, "").layout(at).id()
    };
    // A 3 x 3 grid with no gaps, and right of it a column of shorter rows.
    let grid: Vec<UiId> = (0..9)
        .map(|i| add((i % 3) as f32 * 60.0, (i / 3) as f32 * 60.0, 60.0, 60.0))
        .collect();
    let side: Vec<UiId> = (0..6).map(|i| add(200.0, i as f32 * 30.0, 100.0, 24.0)).collect();
    ui.push_modeless(root);
    ui.set_focus(grid[0]);
    for (x, y, to) in [
        (0.0, 1.0, 3),
        (1.0, 0.0, 4),
        (0.0, 1.0, 7),
        (-1.0, 0.0, 6),
        (0.0, -1.0, 3),
        (1.0, 0.0, 4),
    ] {
        assert_eq!(press(&mut ui, x, y), Some(grid[to]));
    }
    assert_eq!(press(&mut ui, 1.0, 0.0), Some(grid[5]));
    let across = press(&mut ui, 1.0, 0.0).unwrap();
    assert!(across == side[2] || across == side[3], "the rows beside the middle one");
    ui.set_focus(side[0]);
    for &row in &side[1..] {
        assert_eq!(press(&mut ui, 0.0, 1.0), Some(row));
    }
}

#[test]
fn rows_a_scroll_area_hides_come_before_a_button_below_it() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let area = ui.scroll_area(root).layout(UiLayout::row(100.0).vertical()).id();
    let rows: Vec<UiId> = (0..8)
        .map(|_| ui.button(area, "").layout(UiLayout::row(30.0)).id())
        .collect();
    let back = ui.button(root, "Back").layout(UiLayout::row(30.0)).id();
    ui.push_modeless(root);
    ui.set_focus(rows[0]);
    for &row in &rows[1..] {
        assert_eq!(press(&mut ui, 0.0, 1.0), Some(row));
    }
    assert_eq!(press(&mut ui, 0.0, 1.0), Some(back));
}

// ---- scroll areas (#1204) ----------------------------------------------------------

/// 200 lines of text in a scroll area above a focused Back button: the area
/// and the button.
fn credits(ctx: &mut Ctx) {
    let root = ctx.ui.root().layout(UiLayout::fill()).id();
    let area = ctx
        .ui
        .scroll_area(root)
        .layout(UiLayout::row(200.0).vertical())
        .name("credits")
        .id();
    ctx.ui.label(area, &"a line\n".repeat(200));
    let back = ctx
        .ui
        .button(root, "Back")
        .layout(UiLayout::row(30.0))
        .name("back")
        .id();
    ctx.ui.push_modeless(root);
    ctx.ui.set_focus(back);
}

/// How far the credits are scrolled, how far they go, and whether Back has
/// the focus.
fn credits_state(ctx: &mut Ctx) -> (f32, bool) {
    let area = ctx.ui.find("credits").unwrap();
    (ctx.ui.scroll(area).unwrap().y, ctx.ui.focus() == ctx.ui.find("back"))
}

#[test]
fn the_keyboard_scrolls_a_text_only_area_and_leaves_it_at_either_end() {
    let tap = |s: InputScenario, at: u64, key: Key| {
        s.at(at, InputEvent::Key(key, true))
            .at(at + 1, InputEvent::Key(key, false))
    };
    let keys = [
        Key::Up,
        Key::Down,
        Key::PageDown,
        Key::PageUp,
        Key::End,
        Key::Down,
        Key::Up,
        Key::Home,
        Key::Up,
    ];
    let mut scenario = InputScenario::new();
    for (i, key) in keys.into_iter().enumerate() {
        scenario = tap(scenario, 2 + 4 * i as u64, key);
    }
    let log = drive(scenario, 44, credits, credits_state);
    // What each key left behind.
    let after = |i: usize| log[2 + 4 * i + 2];
    assert_eq!(after(0), (0.0, false), "Up from Back goes to the credits");
    assert_eq!(after(1).0, 40.0);
    assert_eq!(after(2).0, 40.0 + 180.0, "Page Down");
    assert_eq!(after(3).0, 40.0, "Page Up");
    let end = after(4).0;
    assert!(end > 1000.0, "End: {end}");
    assert_eq!(after(5), (end, true), "Down at the end goes on to Back");
    assert_eq!(after(6), (end, false));
    assert_eq!(after(7).0, 0.0, "Home");
}

#[test]
fn the_d_pad_and_the_right_stick_scroll_a_text_only_area() {
    let scenario = InputScenario::new()
        .at(0, InputEvent::GamepadConnected(pad()))
        .at(1, InputEvent::GamepadButton(pad(), GamepadButton::DPadUp, true))
        .at(2, InputEvent::GamepadButton(pad(), GamepadButton::DPadUp, false))
        .at(4, InputEvent::GamepadButton(pad(), GamepadButton::DPadDown, true))
        .at(5, InputEvent::GamepadButton(pad(), GamepadButton::DPadDown, false))
        .at(10, InputEvent::GamepadAxis(pad(), GamepadAxis::RightStickY, 1.0))
        .at(40, InputEvent::GamepadAxis(pad(), GamepadAxis::RightStickY, 0.0));
    let log = drive(scenario, 50, credits, credits_state);
    assert_eq!(log[8], (40.0, false), "the d-pad scrolls one step");
    let moved = log[45].0 - log[8].0;
    assert!(
        (400.0..=500.0).contains(&moved),
        "half a second at 900 a second: {moved}"
    );
    assert_eq!(log[45], log[49], "a stick let go scrolls no more");
}

// ---- long pop-ups (#1203) ----------------------------------------------------------

#[test]
fn every_entry_of_a_long_dropdown_can_be_reached_and_seen() {
    let window = vec2(1280.0, 720.0);
    for scale in [1.0, 2.0] {
        let mut ui = Ui::default();
        ui.set_scale(scale);
        let root = ui.root().layout(UiLayout::fill()).id();
        let names: Vec<String> = (0..40).map(|i| format!("Entry {i}")).collect();
        let pick = ui.dropdown(root, &names).layout(UiLayout::fixed(160.0, 32.0)).id();
        ui.push_modeless(root);
        ui.set_selected(pick, Some(30));
        ui.set_focus(pick);
        let still = UiInput::default();
        ui.frame(
            window,
            &UiInput {
                confirm: true,
                ..still.clone()
            },
        );
        let menu = ui.top_screen().unwrap();
        let shown = ui.rect(menu).unwrap();
        assert!(
            shown.min.y >= 0.0 && shown.max.y <= window.y,
            "scale {scale}: {shown:?}"
        );
        let entry = |ui: &Ui| ui.focus().and_then(|id| ui.text(id)).unwrap().to_owned();
        let in_view = |ui: &Ui| {
            let r = ui.rect(ui.focus().unwrap()).unwrap();
            r.min.y >= shown.min.y - 0.01 && r.max.y <= shown.max.y + 0.01
        };
        assert!(entry(&ui) == "Entry 30" && in_view(&ui), "opens on the chosen entry");
        // The arrows, to both ends.
        let step = |y: f32| UiInput {
            direction: vec2(0.0, y),
            ..UiInput::default()
        };
        let up = (0..30).rev().map(|i| (i, -1.0));
        let down = (1..40).map(|i| (i, 1.0));
        for (i, y) in up.chain(down) {
            ui.frame(window, &step(y));
            assert_eq!(entry(&ui), format!("Entry {i}"));
            assert!(in_view(&ui), "scale {scale}: entry {i} is out of view");
        }
        // The wheel and a touch drag, over the pop-up.
        let over = UiInput {
            pointer: (shown.min + shown.max) * 0.5,
            ..UiInput::default()
        };
        ui.frame(
            window,
            &UiInput {
                wheel: vec2(0.0, -1e5),
                ..over.clone()
            },
        );
        assert_eq!(ui.scroll(menu), Some(Vec2::ZERO));
        ui.frame(
            window,
            &UiInput {
                pressed: true,
                held: true,
                ..over.clone()
            },
        );
        let up = over.pointer - vec2(0.0, 100.0);
        ui.frame(
            window,
            &UiInput {
                held: true,
                pointer: up,
                ..over.clone()
            },
        );
        // Less the way until a press is a drag.
        assert_eq!(ui.scroll(menu), Some(vec2(0.0, 100.0 / scale - 6.0)), "dragged");
        ui.frame(
            window,
            &UiInput {
                released: true,
                pointer: up,
                ..over
            },
        );
        assert_eq!(ui.popup_owner(), Some(pick), "a drag chooses nothing");
        ui.frame(window, &UiInput { end: true, ..still });
        assert!(entry(&ui) == "Entry 39" && in_view(&ui), "End");
    }
}
