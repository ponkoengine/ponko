//! Rich text in retained UI labels (`Ui::set_rich`): markup, wrapping,
//! inline images, links, screen-reader text and keyed, localized text.
//! Headless: the UI measures text with the built-in font.

use ponko::actions::{Action, Axis2Binding, ButtonBinding, GamepadSelector};
use ponko::input::{FakeGamepads, GamepadInfo, InputDevice};
use ponko::locale::{Arg, StringTable, Strings};
use ponko::prelude::*;
use ponko::ui::{Ui, UiDevice, UiEvent, UiFlawKind, UiId, UiInput, UiLayout, UiLimits, UiWidget};

const VIEW: Vec2 = Vec2::new(400.0, 300.0);

/// The whole window, its children as wide as their text (not stretched).
fn root_layout() -> UiLayout {
    let mut layout = UiLayout::fill();
    layout.unstable_style_mut().align_items = ponko::ui::unstable_taffy::AlignItems::START;
    layout
}

/// A screen with one label of `text`, `width` wide when given.
fn screen(text: &str, width: Option<f32>, rich: bool) -> (Ui, UiId) {
    let mut ui = Ui::default();
    let root = ui.root().layout(root_layout()).id();
    let layout = width.map_or(UiLayout::auto(), |w| UiLayout::auto().width(w));
    let label = ui.label(root, text).layout(layout).wrap().id();
    ui.set_rich(label, rich);
    ui.push_modeless(root);
    ui.layout(VIEW);
    (ui, label)
}

/// Pressed and released at `at`: the events of the release.
fn click(ui: &mut Ui, at: Vec2) -> Vec<UiEvent> {
    let press = UiInput {
        pointer: at,
        pressed: true,
        held: true,
        ..Default::default()
    };
    ui.frame(VIEW, &press);
    let release = UiInput {
        pointer: at,
        released: true,
        ..Default::default()
    };
    ui.frame(VIEW, &release);
    ui.events().collect()
}

#[test]
fn markup_is_not_shown_or_read() {
    let (ui, label) = screen("[color=#ffcc00]Mira:[/color] [b]Hello[/b] [[friend]", None, true);
    assert_eq!(ui.accessible_name(label), Some("Mira: Hello [friend]"));
    // The markup itself stays the node's text.
    assert_eq!(
        ui.text(label),
        Some("[color=#ffcc00]Mira:[/color] [b]Hello[/b] [[friend]")
    );
    let (plain, plain_label) = screen("Mira: Hello [friend]", None, false);
    let (w, plain_w) = (
        ui.rect(label).unwrap().size().x,
        plain.rect(plain_label).unwrap().size().x,
    );
    assert!(
        (w - plain_w).abs() < 4.0,
        "as wide as the same text without markup (bold a little wider): {w} vs {plain_w}"
    );
}

#[test]
fn rich_text_wraps_like_plain_text() {
    let line = "Press the button to talk to the keeper before the bell rings at dusk.";
    let (plain, plain_label) = screen(line, Some(150.0), false);
    let (rich, label) = screen(&format!("[color=#ffcc00]{line}[/color]"), Some(150.0), true);
    let (plain_h, rich_h) = (
        plain.rect(plain_label).unwrap().size().y,
        rich.rect(label).unwrap().size().y,
    );
    let (one, one_label) = screen("Press", None, true);
    let line_height = one.rect(one_label).unwrap().size().y;
    assert!(rich_h > 3.0 * line_height, "wraps onto four lines or more: {rich_h}");
    assert!(
        rich_h >= plain_h - 0.5 && rich_h <= plain_h + 0.5,
        "{rich_h} vs {plain_h}"
    );
}

#[test]
fn a_bigger_span_makes_its_line_taller() {
    let (ui, label) = screen("Level [size=36]3[/size]", None, true);
    let (small, small_label) = screen("Level 3", None, true);
    assert!(ui.rect(label).unwrap().size().y > small.rect(small_label).unwrap().size().y * 1.5);
}

#[test]
fn inline_images_take_room_as_tall_as_the_text() {
    Game::new("rich", 320, 240).run_headless_with(1, |ctx| {
        let glyph = ctx.gfx.create_texture(32, 16, &[255; 32 * 16 * 4]);
        ctx.ui.set_inline_image("pad_a", glyph);
        let root = ctx.ui.root().layout(root_layout()).id();
        let with = ctx.ui.label(root, "Press [img=pad_a alt=A] now").rich().id();
        let without = ctx.ui.label(root, "Press  now").rich().id();
        ctx.ui.push_modeless(root);
        ctx.ui.layout(VIEW);
        let extra = ctx.ui.rect(with).unwrap().size().x - ctx.ui.rect(without).unwrap().size().x;
        // Twice as wide as tall, at the label's 18 unit text (its theme size).
        let size = ctx.ui.paint(with).unwrap().font_size;
        assert!((extra - 2.0 * size).abs() < 0.5, "{extra} for {size} unit text");
        assert_eq!(ctx.ui.accessible_name(with), Some("Press A now"));
    });
}

#[test]
fn an_image_named_later_replaces_its_alternative_text() {
    Game::new("rich", 320, 240).run_headless_with(1, |ctx| {
        let root = ctx.ui.root().layout(root_layout()).id();
        let label = ctx.ui.label(root, "[img=pad_a alt=AAAAAAAA]").rich().id();
        ctx.ui.push_modeless(root);
        ctx.ui.layout(VIEW);
        let before = ctx.ui.rect(label).unwrap().size().x;
        let glyph = ctx.gfx.create_texture(16, 16, &[255; 16 * 16 * 4]);
        ctx.ui.set_inline_image("pad_a", glyph);
        ctx.ui.layout(VIEW);
        let after = ctx.ui.rect(label).unwrap().size().x;
        assert!(after < before / 2.0, "the image, not the text: {after} vs {before}");
    });
}

#[test]
fn clicking_a_link_sends_its_index_and_elsewhere_nothing() {
    let (mut ui, label) = screen(
        "See [link=rules]the rules[/link] or [link=map]the map[/link].",
        None,
        true,
    );
    let rect = ui.rect(label).unwrap();
    let mid = rect.center().y;
    // "See " is not a link.
    assert!(click(&mut ui, Vec2::new(rect.min.x + 3.0, mid)).is_empty());
    // The far end of the line is in "the map", the second link.
    let events = click(&mut ui, Vec2::new(rect.max.x - 12.0, mid));
    assert_eq!(events, [UiEvent::LinkClicked(label, 1)]);
    assert_eq!(ui.link(label, 1), Some("map"));
    // Just after "See " is the first.
    let see = ui.rect(label).unwrap().min.x + 40.0;
    assert_eq!(click(&mut ui, Vec2::new(see, mid)), [UiEvent::LinkClicked(label, 0)]);
}

#[test]
fn a_link_in_a_button_takes_the_click_and_the_rest_clicks_the_button() {
    let mut ui = Ui::default();
    let root = ui.root().layout(root_layout()).id();
    let button = ui.button(root, "Agree to the [link=terms]terms[/link]").rich().id();
    ui.push_modeless(root);
    ui.layout(VIEW);
    let rect = ui.rect(button).unwrap();
    let left = Vec2::new(rect.min.x + 14.0, rect.center().y);
    assert_eq!(click(&mut ui, left), [UiEvent::Clicked(button)]);
    // The link ends the text: just inside the right padding.
    let events = click(&mut ui, Vec2::new(rect.max.x - 20.0, rect.center().y));
    assert_eq!(events, [UiEvent::LinkClicked(button, 0)]);
}

#[test]
fn plain_text_again_shows_the_markup() {
    let (mut ui, label) = screen("[b]Hi[/b]", None, true);
    assert!(ui.is_rich(label));
    ui.set_rich(label, false);
    assert_eq!(ui.accessible_name(label), Some("[b]Hi[/b]"));
    assert_eq!(ui.link(label, 0), None);
}

#[test]
fn text_inputs_stay_plain() {
    let mut ui = Ui::default();
    let input = ui.add(UiWidget::TextInput, UiLayout::auto());
    ui.set_rich(input, true);
    assert!(!ui.is_rich(input));
}

#[test]
fn keyed_text_is_rich_in_every_language_and_arguments_stay_text() {
    let mut strings = Strings::default();
    strings.insert(
        StringTable::from_json(
            r#"{"language": "en", "strings": {"talk": "[color=#ffcc00]{name}:[/color] Press [img=pad_a alt=A] to talk."}}"#,
        )
        .unwrap(),
    );
    strings.insert(
        StringTable::from_json(
            r#"{"language": "it", "strings": {"talk": "[color=#ffcc00]{name}:[/color] Premi [img=pad_a alt=A] per parlare."}}"#,
        )
        .unwrap(),
    );
    let mut ui = Ui::default();
    let root = ui.root().id();
    let line = ui.label(root, "").rich().id();
    // A player's name with brackets is shown as it is, not read as markup.
    ui.set_text_key(line, "talk", &[("name", Arg::from("[b]Ann"))]);
    ui.localize(&strings);
    assert_eq!(ui.accessible_name(line), Some("[b]Ann: Press A to talk."));
    strings.set_language("it");
    ui.localize(&strings);
    assert_eq!(ui.accessible_name(line), Some("[b]Ann: Premi A per parlare."));
}

#[test]
fn turning_rich_on_after_the_key_escapes_its_arguments() {
    let mut strings = Strings::default();
    strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"hi": "[u]Hi[/u] {name}"}}"#).unwrap());
    let mut ui = Ui::default();
    let label = ui.add(UiWidget::Label, UiLayout::auto());
    ui.set_text_key(label, "hi", &[("name", Arg::from("[u]x"))]);
    ui.localize(&strings);
    assert_eq!(ui.accessible_name(label), Some("[u]Hi[/u] [u]x"));
    ui.set_rich(label, true);
    ui.localize(&strings);
    assert_eq!(ui.accessible_name(label), Some("Hi [u]x"));
}

#[cfg(feature = "text-shaping")]
#[test]
fn a_right_to_left_line_puts_its_first_run_at_the_right() {
    // "Hello world": the first word is a link. Read right to left, it is at
    // the right; the label is wider than its text, so the line ends there.
    let (mut ui, label) = screen("[link=a]مرحبا[/link] بالعالم بالعالم", Some(380.0), true);
    let rect = ui.rect(label).unwrap();
    let mid = rect.center().y;
    assert_eq!(
        click(&mut ui, Vec2::new(rect.max.x - 6.0, mid)),
        [UiEvent::LinkClicked(label, 0)]
    );
    assert!(click(&mut ui, Vec2::new(rect.min.x + 6.0, mid)).is_empty());
}

#[cfg(feature = "text-shaping")]
#[test]
fn a_right_to_left_string_table_entry_keeps_its_markup_and_order() {
    let mut strings = Strings::default();
    strings.insert(
        StringTable::from_json(r#"{"language": "en", "strings": {"greet": "[link=who]{name}[/link]: hello"}}"#)
            .unwrap(),
    );
    strings.insert(
        StringTable::from_json(r#"{"language": "ar", "strings": {"greet": "[link=who]{name}[/link]: مرحبا بالعالم"}}"#)
            .unwrap(),
    );
    strings.set_language("ar");
    let mut ui = Ui::default();
    let root = ui.root().layout(root_layout()).id();
    let line = ui.label(root, "").rich().layout(UiLayout::auto().width(380.0)).id();
    ui.set_text_key(line, "greet", &[("name", Arg::from("مريم"))]);
    ui.push_modeless(root);
    ui.localize(&strings);
    ui.layout(VIEW);
    assert_eq!(ui.accessible_name(line), Some("مريم: مرحبا بالعالم"));
    let rect = ui.rect(line).unwrap();
    // The name comes first, so it is at the right of a right-to-left line.
    let mid = rect.center().y;
    assert_eq!(
        click(&mut ui, Vec2::new(rect.max.x - 6.0, mid)),
        [UiEvent::LinkClicked(line, 0)]
    );
    // English, with a name in Latin letters: left to right.
    strings.set_language("en");
    ui.set_text_key(line, "greet", &[("name", Arg::from("Mira"))]);
    ui.localize(&strings);
    ui.layout(VIEW);
    assert_eq!(click(&mut ui, Vec2::new(rect.max.x - 6.0, mid)), []);
    assert_eq!(
        click(&mut ui, Vec2::new(rect.min.x + 6.0, mid)),
        [UiEvent::LinkClicked(line, 0)]
    );
}

/// How much wider slanted text of the label's theme size (18 units)
/// measures than upright: the slant, tan 12 degrees, over half the size.
/// A label's rectangle is rounded to whole units, so widths are compared
/// to within one.
const LEAN: f32 = 18.0 * 0.2126 * 0.5;

#[test]
fn italic_markup_is_not_shown_and_its_run_measures_a_little_wider() {
    let (ui, label) = screen("A [i]quiet[/i] word", None, true);
    assert_eq!(ui.accessible_name(label), Some("A quiet word"));
    let (upright, upright_label) = screen("A quiet word", None, true);
    let extra = ui.rect(label).unwrap().size().x - upright.rect(upright_label).unwrap().size().x;
    assert!((extra - LEAN).abs() < 1.0, "the lean of its last letter: {extra}");
    // Two slanted runs lean twice; the height is the upright text's.
    let (two, two_label) = screen("[i]A[/i] quiet [i]word[/i]", None, true);
    let extra = two.rect(two_label).unwrap().size().x - upright.rect(upright_label).unwrap().size().x;
    assert!((extra - 2.0 * LEAN).abs() < 1.0, "{extra}");
    assert_eq!(
        two.rect(two_label).unwrap().size().y,
        upright.rect(upright_label).unwrap().size().y
    );
}

#[test]
fn italic_markup_uses_the_font_named_italic_without_slanting_it() {
    let mut ui = Ui::default();
    let root = ui.root().layout(root_layout()).id();
    let upright = ui.label(root, "quiet").rich().id();
    let italic = ui.label(root, "[i]quiet[/i]").rich().id();
    ui.push_modeless(root);
    ui.layout(VIEW);
    let width = |ui: &Ui, id| ui.rect(id).unwrap().size().x;
    let plain = width(&ui, upright);
    assert!(width(&ui, italic) > plain, "slanted: no font is named italic");
    // The built-in font stands in for an italic face.
    ui.set_inline_font("italic", Font::DEFAULT);
    ui.layout(VIEW);
    assert_eq!(width(&ui, italic), plain, "the italic font is drawn as it is");
}

#[test]
fn an_italic_node_measures_wider_and_goes_back() {
    let mut ui = Ui::default();
    let root = ui.root().layout(root_layout()).id();
    let label = ui.label(root, "Sold out").id();
    let rich = ui.label(root, "Sold [b]out[/b]").rich().id();
    let button = ui.button(root, "Sold out").id();
    ui.push_modeless(root);
    ui.layout(VIEW);
    let width = |ui: &Ui, id| ui.rect(id).unwrap().size().x;
    let before = [label, rich, button].map(|id| width(&ui, id));
    assert!(!ui.is_italic(label));
    for id in [label, rich, button] {
        ui.set_italic(id, true);
    }
    ui.layout(VIEW);
    assert!(ui.is_italic(label));
    // A plain label and a button's caption lean once; rich text once for
    // each of its two runs.
    assert!((width(&ui, label) - before[0] - LEAN).abs() < 1.0);
    assert!((width(&ui, rich) - before[1] - 2.0 * LEAN).abs() < 1.0);
    assert!((width(&ui, button) - before[2] - LEAN).abs() < 1.0);
    for id in [label, rich, button] {
        ui.set_italic(id, false);
    }
    ui.layout(VIEW);
    assert_eq!([label, rich, button].map(|id| width(&ui, id)), before);
}

#[test]
fn italic_text_wraps_in_the_room_its_lean_leaves() {
    let line = "one two";
    let mut ui = Ui::default();
    let root = ui.root().layout(root_layout()).id();
    let fits = ui.label(root, line).id();
    ui.push_modeless(root);
    ui.layout(VIEW);
    let size = ui.rect(fits).unwrap().size();
    // In a box exactly as wide as the upright line, the slanted line has
    // no room for its lean and wraps; a lean wider, it fits again.
    let tight = ui
        .label(root, line)
        .wrap()
        .italic()
        .layout(UiLayout::auto().width(size.x))
        .id();
    let roomy = ui
        .label(root, line)
        .wrap()
        .italic()
        .layout(UiLayout::auto().width(size.x + LEAN + 0.5))
        .id();
    ui.layout(VIEW);
    assert!(ui.rect(tight).unwrap().size().y > size.y * 1.9, "two lines");
    assert_eq!(ui.rect(roomy).unwrap().size().y, size.y, "one line");
}

/// Jump and walk, on a keyboard and a controller; dive on a controller only.
fn controls() -> ActionMap {
    let mut map = ActionMap::default();
    let south = ButtonBinding::Gamepad {
        pad: GamepadSelector::Any,
        button: GamepadButton::South,
    };
    let east = ButtonBinding::Gamepad {
        pad: GamepadSelector::Any,
        button: GamepadButton::East,
    };
    map.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space), south]));
    map.set("dive", Action::Button(vec![east]));
    map.set("wait", Action::Button(Vec::new()));
    let keys = Axis2Binding::Keys {
        left: Key::A,
        right: Key::D,
        up: Key::W,
        down: Key::S,
    };
    map.set("walk", Action::Axis2(vec![keys]));
    map
}

#[test]
fn an_action_in_a_text_follows_the_device_and_the_binding() {
    let pads = FakeGamepads::new();
    let pad = pads.connect(GamepadInfo::new("Xbox Wireless Controller"));
    let mut hint = None;
    let mut frame = 0;
    let presses = pads.clone();
    Game::new("hints", 640, 480)
        .gamepad_backend(pads)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| {
            frame += 1;
            if frame == 1 {
                ctx.input.set_actions(controls());
                let table = |language: &str, text: &str| {
                    let table = format!("{{ \"language\": \"{language}\", \"strings\": {{ \"hint\": \"{text}\" }} }}");
                    StringTable::from_json(&table).unwrap()
                };
                let mut strings = Strings::default();
                strings.insert(table("en", "Press [action=jump] to jump"));
                strings.insert(table("de", "Zum Springen [action=jump] drücken"));
                ctx.world.insert_resource(strings);
                let root = ctx.ui.root().layout(root_layout()).id();
                let label = ctx.ui.label(root, "").rich().id();
                ctx.ui.set_text_key(label, "hint", &[]);
                let others = "[action=dive] [action=walk] [action=wait] [action=jmp]";
                let others = ctx.ui.label(root, others).rich().id();
                ctx.ui.push_modeless(root);
                hint = Some((label, others));
                return;
            }
            let (label, others) = hint.unwrap();
            let says = ctx.ui.accessible_name(label).unwrap().to_string();
            match frame {
                2 => {
                    assert_eq!(says, "Press Space to jump");
                    let label = ctx.ui.rect(label).unwrap().size();
                    let size = ctx.ui.theme().text_size;
                    assert!(label.x > 5.0 * size && label.y < 2.0 * size, "one picture, in line");
                    // Another device's buttons, the four keys, the names.
                    assert_eq!(ctx.ui.accessible_name(others), Some("B W A S D wait jmp"));
                    presses.press(pad, GamepadButton::West);
                }
                // Seen by the UI in the frame of the press, or the one after.
                4 => {
                    assert_eq!(says, "Press A to jump");
                    let mut map = controls();
                    map.button("jump", (Key::Space, GamepadButton::North));
                    ctx.input.set_actions(map);
                }
                5 => {
                    assert_eq!(says, "Press Y to jump");
                    ctx.world.resource_mut::<Strings>().set_language("de");
                }
                6 => assert_eq!(says, "Zum Springen Y drücken"),
                _ => {}
            }
        })
        .run_headless(8);
}

#[test]
fn a_players_screen_shows_that_players_buttons() {
    Game::new("two", 640, 480).run_headless_with(1, |ctx| {
        ctx.input.set_actions(controls());
        ctx.input
            .assign_player(1, InputDevice::Gamepad(Gamepad::from_slot(0).unwrap()));
        let [one, two] = [0, 1].map(|player| {
            let root = ctx.ui.root().layout(root_layout()).id();
            let label = ctx.ui.label(root, "[action=jump]").rich().id();
            ctx.ui.push_modeless(root);
            ctx.ui.set_screen_player(root, player);
            label
        });
        ctx.ui.follow_input(&ctx.input, &mut ctx.gfx);
        assert_eq!(ctx.ui.accessible_name(one), Some("Space"));
        assert_eq!(ctx.ui.accessible_name(two), Some("South"));
        // As a preview for one device wants it.
        ctx.ui.set_device(UiDevice::Controller);
        ctx.ui.follow_input(&ctx.input, &mut ctx.gfx);
        assert_eq!(ctx.ui.accessible_name(one), Some("South"));
    });
}

#[test]
fn a_check_names_the_action_that_isnt_there() {
    Game::new("typo", 640, 480).run_headless_with(1, |ctx| {
        ctx.input.set_actions(controls());
        let root = ctx.ui.root().layout(root_layout()).id();
        ctx.ui.label(root, "Press [action=jump] to jump").rich();
        let typo = ctx.ui.label(root, "Press [action=jmp] to jump").rich().id();
        ctx.ui.push_modeless(root);
        ctx.ui.follow_input(&ctx.input, &mut ctx.gfx);
        ctx.ui.layout(VIEW);
        let flaws = ctx.ui.check(root, &UiLimits::default());
        let flaws: Vec<_> = flaws.iter().filter(|f| f.kind == UiFlawKind::Action).collect();
        assert_eq!(flaws.len(), 1);
        assert_eq!(flaws[0].id, typo);
        assert!(
            flaws[0].what.ends_with("\"jmp\"; did you mean \"jump\"?"),
            "{}",
            flaws[0].what
        );
    });
}

#[test]
fn a_long_key_has_a_long_picture() {
    Game::new("keys", 640, 480).run_headless_with(1, |ctx| {
        let mut map = ActionMap::default();
        map.button("jump", Key::Space);
        map.button("use", Key::E);
        map.button("back", Key::Left);
        ctx.input.set_actions(map);
        let root = ctx.ui.root().layout(root_layout()).id();
        let hints = ["jump", "use", "back"].map(|action| {
            let text = format!("[action={action}]");
            ctx.ui.label(root, &text).rich().id()
        });
        ctx.ui.push_modeless(root);
        ctx.ui.follow_input(&ctx.input, &mut ctx.gfx);
        ctx.ui.layout(VIEW);
        let [space, e, left] = hints.map(|id| ctx.ui.rect(id).unwrap().size().x);
        assert!(space > 1.8 * e, "{space} for Space, {e} for E");
        assert_eq!(left, e);
    });
}
