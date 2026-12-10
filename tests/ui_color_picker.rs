//! Colour pickers, driven headless: the pointer on the square and strips
//! (`ColorChanged` while dragging, `ColorCommitted` on release), the
//! keyboard and gamepad paths, the hex, RGB, HSV and opacity fields, the
//! palette and recent colours, the pop-up form opened from a colour button,
//! and the sRGB to HSV conversions the fields show.
use ponko::prelude::*;
use ponko::ui::{Ui, UiColorPickerOptions, UiEvent, UiId, UiInput, UiRole, UiWidget};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

fn step(ui: &mut Ui, input: UiInput) -> Vec<UiEvent> {
    ui.frame(VIEW, &input);
    ui.events().collect()
}

fn idle(ui: &mut Ui) -> Vec<UiEvent> {
    step(ui, UiInput::default())
}

fn pointer(at: Vec2, pressed: bool, held: bool, released: bool) -> UiInput {
    UiInput {
        pointer: at,
        pressed,
        held,
        released,
        ..Default::default()
    }
}

fn click(ui: &mut Ui, at: Vec2) -> Vec<UiEvent> {
    let mut events = step(ui, pointer(at, true, true, false));
    events.extend(step(ui, pointer(at, false, false, true)));
    events
}

fn arrow(x: f32, y: f32) -> UiInput {
    UiInput {
        direction: vec2(x, y),
        ..Default::default()
    }
}

fn picker(options: UiColorPickerOptions, color: Color) -> (Ui, UiId) {
    let mut ui = Ui::default();
    let root = ui.root().layout(ponko::ui::UiLayout::fill().padding(10.0)).id();
    let picker = ui.color_picker(root, color, options).id();
    ui.push_modeless(root);
    idle(&mut ui);
    (ui, picker)
}

fn close(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 1e-4 && (a.g - b.g).abs() < 1e-4 && (a.b - b.b).abs() < 1e-4 && (a.a - b.a).abs() < 1e-4
}

fn changes(events: &[UiEvent], id: UiId) -> (usize, usize) {
    (
        events.iter().filter(|&&e| e == UiEvent::ColorChanged(id)).count(),
        events.iter().filter(|&&e| e == UiEvent::ColorCommitted(id)).count(),
    )
}

#[test]
fn hsv_and_hex_round_trip_through_the_fields() {
    // Each 8-bit colour of a coarse grid: set, read back through the hex
    // and RGB fields, typed back in: the same colour.
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::BLACK);
    let parts = ui.color_picker_parts(id).unwrap();
    let rgb = parts.rgb.unwrap();
    for r in (0..=255u8).step_by(51) {
        for g in (0..=255u8).step_by(85) {
            for b in [0u8, 7, 128, 255] {
                let c = Color::rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                ui.set_color(id, c);
                idle(&mut ui);
                assert_eq!(ui.color(id), Some(c), "set_color keeps the colour exactly");
                let hex = ui.text(parts.hex).unwrap().to_string();
                assert_eq!(hex, format!("#{r:02x}{g:02x}{b:02x}"));
                assert_eq!(hex.parse::<Color>().unwrap(), c);
                let shown: Vec<f64> = rgb.iter().map(|&f| ui.number(f).unwrap()).collect();
                assert_eq!(shown, [r as f64, g as f64, b as f64]);
                // HSV and back gives the same 8-bit colour.
                let (h, s, v) = c.to_hsv();
                let back = Color::hsv(h, s, v);
                assert!(close(back, c), "{c:?} -> {back:?}");
            }
        }
    }
}

#[test]
fn the_hsv_fields_show_degrees_and_percent() {
    let (ui, id) = picker(UiColorPickerOptions::default(), Color::hex(0xff8000));
    let hsv = ui.color_picker_parts(id).unwrap().hsv.unwrap();
    let shown: Vec<f64> = hsv.iter().map(|&f| ui.number(f).unwrap()).collect();
    assert_eq!(shown, [30.0, 100.0, 100.0]);
}

#[test]
fn dragging_the_square_sends_changes_then_one_commit() {
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::RED);
    let area = ui.color_picker_parts(id).unwrap().area;
    let r = ui.rect(area).unwrap();
    let mut events = step(&mut ui, pointer(r.min + r.size() * vec2(0.9, 0.1), true, true, false));
    events.extend(step(
        &mut ui,
        pointer(r.min + r.size() * vec2(0.5, 0.5), false, true, false),
    ));
    events.extend(step(
        &mut ui,
        pointer(r.min + r.size() * vec2(0.5, 0.25), false, true, false),
    ));
    let (changed, committed) = changes(&events, id);
    assert!(changed >= 2 && committed == 0, "{events:?}");
    let events = step(&mut ui, pointer(r.min + r.size() * vec2(0.5, 0.25), false, false, true));
    assert_eq!(changes(&events, id).1, 1);
    // Half saturation, three quarters value, hue kept: (0.75, 0.375, 0.375).
    let c = ui.color(id).unwrap();
    assert!(close(c, Color::rgb(0.75, 0.375, 0.375)), "{c:?}");
    assert_eq!(ui.recent_colors(), &[c]);
    // Dragging past the square's edges stays inside its range.
    step(&mut ui, pointer(r.center(), true, true, false));
    step(&mut ui, pointer(r.max + vec2(50.0, 50.0), false, true, false));
    step(&mut ui, pointer(r.max + vec2(50.0, 50.0), false, false, true));
    assert_eq!(ui.color(id), Some(Color::BLACK));
}

#[test]
fn a_tap_on_a_strip_commits_its_colour() {
    let (mut ui, id) = picker(UiColorPickerOptions::default().with_alpha(true), Color::RED);
    let parts = ui.color_picker_parts(id).unwrap();
    // A tap pressed and released in one frame (a scripted click).
    let hue = ui.rect(parts.hue).unwrap();
    let events = step(
        &mut ui,
        pointer(hue.min + hue.size() * vec2(1.0 / 3.0, 0.5), true, false, true),
    );
    assert_eq!(changes(&events, id), (1, 1));
    assert!(close(ui.color(id).unwrap(), Color::GREEN));
    let alpha = ui.rect(parts.alpha.unwrap()).unwrap();
    step(
        &mut ui,
        pointer(alpha.min + alpha.size() * vec2(0.25, 0.5), true, false, true),
    );
    assert!((ui.color(id).unwrap().a - 0.25).abs() < 1e-4);
    idle(&mut ui);
    assert_eq!(ui.text(parts.hex), Some("#00ff0040"));
    assert_eq!(ui.number(parts.opacity.unwrap()), Some(25.0));
}

#[test]
fn the_keyboard_and_gamepad_reach_every_part() {
    let (mut ui, id) = picker(UiColorPickerOptions::default().with_alpha(true), Color::RED);
    let parts = ui.color_picker_parts(id).unwrap();
    // The square: left and right saturation, up and down value; each step
    // is a change and a commit.
    assert!(ui.set_focus(parts.area));
    let events = step(&mut ui, arrow(-1.0, 0.0));
    assert_eq!(changes(&events, id), (1, 1));
    step(&mut ui, arrow(0.0, 1.0));
    let (_, s, v) = ui.color(id).unwrap().to_hsv();
    assert!((s - 0.95).abs() < 1e-4 && (v - 0.95).abs() < 1e-4, "{s} {v}");
    // Down (the d-pad) from the square reaches the hue strip only through
    // Tab: the square keeps up and down. The strips take left and right and
    // give up and down to the focus.
    ui.set_focus(parts.hue);
    step(&mut ui, arrow(1.0, 0.0));
    let (h, _, _) = ui.color(id).unwrap().to_hsv();
    assert!((h - 18.0).abs() < 0.1, "{h}");
    step(&mut ui, arrow(0.0, 1.0));
    assert_eq!(ui.focus(), parts.alpha, "down moves to the opacity strip");
    step(&mut ui, arrow(-1.0, 0.0));
    assert!((ui.color(id).unwrap().a - 0.95).abs() < 1e-4);
    // Tab walks on into the fields; typing a number keeps it with confirm.
    let red = parts.rgb.unwrap()[0];
    ui.set_focus(red);
    for key in ["1", "2", "8"] {
        step(
            &mut ui,
            UiInput {
                text: key.into(),
                ..Default::default()
            },
        );
    }
    let events = step(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    assert_eq!(changes(&events, id).1, 1);
    assert_eq!(ui.color(id).unwrap().to_rgba8_for_tests().0, 128);
    // The square's edges stop the value without moving the focus.
    ui.set_focus(parts.area);
    for _ in 0..30 {
        step(&mut ui, arrow(0.0, -1.0));
    }
    assert_eq!(ui.focus(), Some(parts.area));
    assert_eq!(ui.color(id).unwrap().to_hsv().2, 1.0);
}

/// The 8-bit red channel.
trait Bytes {
    fn to_rgba8_for_tests(self) -> (u8, u8, u8, u8);
}
impl Bytes for Color {
    fn to_rgba8_for_tests(self) -> (u8, u8, u8, u8) {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        (q(self.r), q(self.g), q(self.b), q(self.a))
    }
}

#[test]
fn the_hex_field_is_read_on_enter_or_when_the_focus_leaves() {
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::RED);
    let parts = ui.color_picker_parts(id).unwrap();
    ui.set_focus(parts.hex);
    let typed = UiInput {
        select_all: true,
        text: "#3366cc".into(),
        ..Default::default()
    };
    let events = step(&mut ui, typed);
    assert_eq!(changes(&events, id), (0, 0), "typing isn't a colour yet");
    assert!(
        !events.iter().any(|e| matches!(e, UiEvent::Changed(_))),
        "the field's own events stay inside"
    );
    let events = step(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    assert_eq!(changes(&events, id), (1, 1));
    assert_eq!(ui.color(id), Some(Color::hex(0x3366cc)));
    // Short form, kept when the focus leaves.
    ui.set_focus(parts.hex);
    step(
        &mut ui,
        UiInput {
            select_all: true,
            text: "f80".into(),
            ..Default::default()
        },
    );
    ui.set_focus(parts.area);
    let events = idle(&mut ui);
    assert_eq!(changes(&events, id), (1, 1));
    assert_eq!(ui.color(id), Some(Color::hex(0xff8800)));
    // Not a colour: the field shows the colour again.
    ui.set_focus(parts.hex);
    step(
        &mut ui,
        UiInput {
            select_all: true,
            text: "#nope".into(),
            ..Default::default()
        },
    );
    let events = step(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    assert_eq!(changes(&events, id), (0, 0));
    ui.set_focus(parts.area);
    idle(&mut ui);
    assert_eq!(ui.text(parts.hex), Some("#ff8800"));
}

#[test]
fn grays_keep_their_hue() {
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::hsv(200.0, 1.0, 1.0));
    let parts = ui.color_picker_parts(id).unwrap();
    // To black and back: the hue stays where the player left it.
    ui.set_focus(parts.area);
    for _ in 0..25 {
        step(&mut ui, arrow(0.0, 1.0));
    }
    assert_eq!(ui.color(id), Some(Color::BLACK));
    for _ in 0..25 {
        step(&mut ui, arrow(0.0, -1.0));
    }
    let (h, s, _) = ui.color(id).unwrap().to_hsv();
    assert!((h - 200.0).abs() < 0.5 && s == 1.0, "{h} {s}");
    assert_eq!(ui.number(parts.hsv.unwrap()[0]), Some(200.0));
}

#[test]
fn palette_and_recent_swatches_choose_their_colour() {
    let palette = [Color::hex(0xc0392b), Color::hex(0x27ae60), Color::hex(0x2980b9)];
    let options = UiColorPickerOptions::default().with_palette(palette);
    let (mut ui, id) = picker(options, Color::WHITE);
    let parts = ui.color_picker_parts(id).unwrap();
    let row = ui.rect(parts.palette).unwrap();
    // Swatches are 20 units square, 4 apart.
    let swatch = |i: usize| row.min + vec2(10.0 + 24.0 * i as f32, 10.0);
    let events = click(&mut ui, swatch(2));
    assert_eq!(ui.color(id), Some(palette[2]));
    assert_eq!(changes(&events, id), (1, 1));
    assert!(
        !events.iter().any(|e| matches!(e, UiEvent::Clicked(_))),
        "the swatch's click stays inside"
    );
    // Another colour from the same picker while it keeps the focus replaces
    // the newest recent colour: a run of changes is one recent colour.
    ui.set_focus(parts.area);
    step(&mut ui, arrow(-1.0, 0.0));
    step(&mut ui, arrow(-1.0, 0.0));
    assert_eq!(ui.recent_colors().len(), 1);
    let recent = ui.recent_colors()[0];
    assert_eq!(Some(recent), ui.color(id));
    // Inside the same picker the run goes on; once the focus leaves it,
    // the next colour is a new recent one.
    ui.set_focus(parts.hex);
    idle(&mut ui);
    assert_eq!(ui.recent_colors().len(), 1);
    ui.clear_focus();
    idle(&mut ui);
    click(&mut ui, swatch(0));
    assert_eq!(ui.recent_colors(), &[palette[0], recent]);
    // The recent row shows them; its first swatch chooses the newest.
    idle(&mut ui);
    let recent_row = ui.rect(parts.recent.unwrap()).unwrap();
    click(&mut ui, recent_row.min + vec2(34.0, 10.0));
    assert_eq!(ui.color(id), Some(recent));
    // A palette set later shows.
    ui.set_color_palette(id, [Color::BLACK]);
    idle(&mut ui);
    click(&mut ui, swatch(0));
    assert_eq!(ui.color(id), Some(Color::BLACK));
}

#[test]
fn recent_colours_are_shared_and_restorable() {
    let mut ui = Ui::default();
    ui.set_recent_colors((0..20).map(|i| Color::rgb(i as f32 / 20.0, 0.0, 0.0)));
    assert_eq!(ui.recent_colors().len(), 12);
    let root = ui.root().id();
    let a = ui.color_picker(root, Color::RED, UiColorPickerOptions::default()).id();
    let b = ui.color_picker(root, Color::BLUE, UiColorPickerOptions::default()).id();
    ui.push_modeless(root);
    idle(&mut ui);
    let pa = ui.color_picker_parts(a).unwrap();
    ui.set_focus(pa.area);
    step(&mut ui, arrow(-1.0, 0.0));
    let pb = ui.color_picker_parts(b).unwrap();
    ui.set_focus(pb.area);
    idle(&mut ui);
    step(&mut ui, arrow(-1.0, 0.0));
    assert_eq!(&ui.recent_colors()[..2], &[ui.color(b).unwrap(), ui.color(a).unwrap()]);
}

#[test]
fn a_colour_button_opens_a_pop_up_whose_changes_are_the_buttons() {
    let mut ui = Ui::default();
    let root = ui.root().layout(ponko::ui::UiLayout::fill().padding(10.0)).id();
    let button = ui.color_button(root, Color::RED, UiColorPickerOptions::default()).id();
    ui.push_modeless(root);
    idle(&mut ui);
    assert_eq!(ui.paint(button).unwrap().background, Color::RED);
    let at = ui_center(&ui, button);
    let events = click(&mut ui, at);
    assert!(!events.iter().any(|e| matches!(e, UiEvent::Clicked(_))));
    assert_eq!(ui.popup_owner(), Some(button));
    let pop = ui.top_screen().unwrap();
    assert_eq!(ui.widget(pop), Some(UiWidget::ColorPicker));
    let parts = ui.color_picker_parts(pop).unwrap();
    assert_eq!(ui.focus(), Some(parts.area), "the square takes the focus");
    // Below the button, inside the window.
    let (b, p) = (ui.rect(button).unwrap(), ui.rect(pop).unwrap());
    assert!(
        p.min.y >= b.max.y && p.max.y <= VIEW.y && p.max.x <= VIEW.x,
        "{b:?} {p:?}"
    );
    // A drag in its square: the button's events, the button's colour.
    let r = ui.rect(parts.area).unwrap();
    let mut events = step(&mut ui, pointer(r.center(), true, true, false));
    events.extend(step(&mut ui, pointer(r.center() + vec2(5.0, 5.0), false, true, false)));
    events.extend(step(&mut ui, pointer(r.center() + vec2(5.0, 5.0), false, false, true)));
    assert!(
        changes(&events, button).0 >= 1 && changes(&events, button).1 == 1,
        "{events:?}"
    );
    assert_eq!(changes(&events, pop), (0, 0));
    let chosen = ui.color(button).unwrap();
    assert_ne!(chosen, Color::RED);
    assert_eq!(ui.paint(button).unwrap().background, chosen);
    // A press outside closes it and keeps the colour.
    click(&mut ui, vec2(780.0, 580.0));
    assert_eq!(ui.popup_owner(), None);
    assert!(ui.color_picker_parts(pop).is_none(), "the pop-up's nodes are gone");
    assert_eq!(ui.color(button), Some(chosen));
    assert_eq!(ui.focus(), Some(button), "the focus goes back to the button");
    // Opened with confirm, changed with keys, cancelled: the colour it
    // opened with comes back, and is committed again.
    step(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    step(&mut ui, arrow(0.0, 1.0));
    assert_ne!(ui.color(button), Some(chosen));
    let events = step(
        &mut ui,
        UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert_eq!(ui.color(button), Some(chosen));
    assert_eq!(changes(&events, button), (1, 1));
    assert!(!events.iter().any(|e| matches!(e, UiEvent::ScreenPopped(_))));
    assert_eq!(ui.top_screen(), Some(root));
    // Confirm on its square closes it, keeping the colour.
    step(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    step(&mut ui, arrow(1.0, 0.0));
    let kept = ui.color(button).unwrap();
    step(
        &mut ui,
        UiInput {
            confirm: true,
            ..Default::default()
        },
    );
    assert_eq!(ui.popup_owner(), None);
    assert_eq!(ui.color(button), Some(kept));
}

fn ui_center(ui: &Ui, id: UiId) -> Vec2 {
    ui.rect(id).unwrap().center()
}

#[test]
fn a_colour_button_near_the_bottom_opens_its_pop_up_above() {
    let mut ui = Ui::default();
    let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    let low = ui
        .color_button(root, Color::BLUE, UiColorPickerOptions::default())
        .layout(ponko::ui::UiLayout::anchored(100.0, 560.0, 36.0, 24.0))
        .id();
    ui.push_modeless(root);
    idle(&mut ui);
    let at = ui_center(&ui, low);
    click(&mut ui, at);
    let pop = ui.top_screen().unwrap();
    assert!(ui.rect(pop).unwrap().max.y <= ui.rect(low).unwrap().min.y);
}

#[test]
fn opaque_pickers_drop_the_alpha() {
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::RED);
    ui.set_color(id, Color::GREEN.with_alpha(0.5));
    assert_eq!(ui.color(id), Some(Color::GREEN));
    let parts = ui.color_picker_parts(id).unwrap();
    assert!(parts.alpha.is_none() && parts.opacity.is_none());
}

#[test]
fn screen_readers_see_a_colour_well_and_two_sliders() {
    let (mut ui, id) = picker(UiColorPickerOptions::default().with_alpha(true), Color::hex(0x336699));
    let parts = ui.color_picker_parts(id).unwrap();
    idle(&mut ui);
    let tree = ui.accessibility_tree();
    let area = tree.get(parts.area).unwrap();
    assert_eq!(area.role, UiRole::ColorWell);
    assert_eq!(area.name, "Saturation and value");
    assert_eq!(area.description, "#336699ff");
    let hue = tree.get(parts.hue).unwrap();
    assert_eq!((hue.role, hue.name.as_str()), (UiRole::Slider, "Hue"));
    assert_eq!(tree.get(parts.alpha.unwrap()).unwrap().name, "Opacity");
    assert_eq!(tree.get(parts.rgb.unwrap()[1]).unwrap().name, "Green");
    // Assistive technology's increment on the hue strip commits.
    ui.push_access_action(ponko::ui::UiAccessAction::Increment(parts.hue));
    let events = idle(&mut ui);
    assert_eq!(changes(&events, id), (1, 1));
}

#[test]
fn the_built_in_words_follow_the_language() {
    use ponko::locale::{StringTable, Strings};
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::RED);
    let mut strings = Strings::default();
    let mut fr = StringTable::new("fr");
    fr.set("ui.color.hue", "Teinte");
    fr.set("ui.color.r", "Rouge");
    strings.insert(fr);
    ui.localize(&strings);
    idle(&mut ui);
    let parts = ui.color_picker_parts(id).unwrap();
    assert_eq!(ui.accessible_name(parts.hue), Some("Teinte"));
    let tree = ui.accessibility_tree();
    assert!(
        tree.nodes()
            .iter()
            .any(|n| n.name == "Rouge" && n.role == UiRole::Label)
    );
    assert!(
        tree.nodes().iter().any(|n| n.name == "G"),
        "a missing key stays English"
    );
}

#[test]
fn removing_a_picker_forgets_it() {
    let (mut ui, id) = picker(UiColorPickerOptions::default(), Color::RED);
    ui.remove(id);
    idle(&mut ui);
    assert_eq!(ui.color(id), None);
    assert!(ui.color_picker_parts(id).is_none());
}
