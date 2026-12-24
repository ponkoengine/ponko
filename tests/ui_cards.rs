//! What the cards of a hand do: turned nodes are clicked where they are
//! drawn, pictures are cut from a sheet, and nodes turn over, fly and glide.
use ponko::prelude::*;
use ponko::texture::Texture;
use ponko::ui::{ScreenMode, UiDirection, UiEvent, UiImage, UiInput, UiPin, UiTween, UiVar, fan};

const WINDOW: Vec2 = Vec2::new(800.0, 600.0);

fn step(ui: &mut Ui, dt: f32) {
    let input = UiInput {
        dt,
        pointer: vec2(-1.0, -1.0),
        ..Default::default()
    };
    ui.frame(WINDOW, &input);
}

fn at(parent: UiId, ui: &mut Ui, x: f32, y: f32) -> UiId {
    ui.button(parent, "")
        .layout(UiLayout::fixed(100.0, 200.0).pin(UiPin::TopLeft).offset(x, y))
        .id()
}

fn screen(ui: &mut Ui) -> UiId {
    let root = ui.root().layout(UiLayout::fill().padding(0.0)).id();
    ui.push_modeless(root);
    root
}

fn close(a: Vec2, b: Vec2) -> bool {
    a.abs_diff_eq(b, 0.02)
}

#[test]
fn a_turned_node_and_what_is_in_it_are_clicked_where_they_are_drawn() {
    let mut ui = Ui::default();
    let root = screen(&mut ui);
    let card = at(root, &mut ui, 300.0, 200.0);
    let gem = ui
        .button(card, "")
        .layout(UiLayout::fixed(20.0, 20.0).pin(UiPin::TopLeft).offset(0.0, 0.0))
        .id();
    // A quarter to the right around the middle of its lower edge.
    ui.set_pivot(card, vec2(0.5, 1.0));
    ui.set_rotation(card, std::f32::consts::FRAC_PI_2);
    step(&mut ui, 0.0);
    assert_eq!(ui.rect(card).unwrap().min, vec2(300.0, 200.0), "its place stays");
    let drawn = ui.drawn(card).unwrap();
    assert!(close(drawn.rect.min, vec2(350.0, 350.0)) && close(drawn.rect.max, vec2(550.0, 450.0)));
    assert!((drawn.rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    assert_eq!(ui.hit_test(vec2(400.0, 440.0)), Some(card));
    assert_eq!(
        ui.hit_test(vec2(310.0, 210.0)),
        Some(root),
        "no card is drawn there now"
    );
    // Its top left is at its top right.
    assert_eq!(ui.hit_test(vec2(545.0, 355.0)), Some(gem));
    assert_eq!(ui.hit_test(vec2(355.0, 355.0)), Some(card));
}

#[test]
fn a_fan_is_level_and_even() {
    let hand = fan(3, 0.1, 1000.0);
    assert_eq!(hand[1], (Vec2::ZERO, 0.0));
    assert_eq!((hand[0].1, hand[2].1), (-0.1, 0.1));
    assert!(close(hand[0].0 * vec2(-1.0, 1.0), hand[2].0) && hand[2].0.x > 99.0 && hand[2].0.y > 0.0);
    assert!(fan(0, 0.1, 10.0).is_empty());
}

#[test]
fn a_flip_changes_the_picture_when_it_is_seen_from_the_side() {
    let mut ui = Ui::default();
    let root = screen(&mut ui);
    let sheet = SpriteSheet::new(Texture::new(5, 64, 32), 32, 32);
    let card = ui
        .image(root, sheet.image(0))
        .layout(UiLayout::fixed(100.0, 200.0))
        .id();
    step(&mut ui, 0.0);
    ui.flip(card, 0.4, move |ui, card| ui.set_image(card, sheet.image(1)));
    let shown = |ui: &Ui| ui.paint(card).unwrap().texture.unwrap().region.unwrap().min.x;
    let width = |ui: &Ui| ui.drawn(card).unwrap().rect.size().x;
    step(&mut ui, 0.15);
    assert!(shown(&ui) == 0.0 && width(&ui) < 80.0);
    step(&mut ui, 0.05);
    assert!(shown(&ui) == 32.0 && width(&ui) < 5.0, "{}", width(&ui));
    assert!(
        !ui.events().any(|e| e == UiEvent::AnimationDone(card)),
        "only half of it"
    );
    step(&mut ui, 0.21);
    assert!((width(&ui) - 100.0).abs() < 0.01 && !ui.is_animating(card));
    assert_eq!(ui.events().filter(|e| *e == UiEvent::AnimationDone(card)).count(), 1);
    // The second one doesn't lose what the first one shows.
    ui.flip(card, 0.4, |ui, card| ui.set_text(card, "a"));
    ui.flip(card, 0.4, |ui, card| {
        let more = format!("{}b", ui.text(card).unwrap_or_default());
        ui.set_text(card, more);
    });
    step(&mut ui, 0.5);
    assert_eq!(ui.text(card), Some("ab"));
}

#[test]
fn a_card_flies_over_the_others_from_where_it_is() {
    let mut ui = Ui::default();
    let root = screen(&mut ui);
    let place = |x: f32| {
        UiLayout::fixed(200.0, 300.0)
            .padding(0.0)
            .pin(UiPin::TopLeft)
            .offset(x, 0.0)
    };
    let hand = ui.scroll_area(root).layout(place(0.0)).id();
    let table = ui.panel(root).layout(place(500.0)).id();
    let card = at(hand, &mut ui, 0.0, 0.0);
    step(&mut ui, 0.0);
    let from = ui.drawn(card).unwrap().rect.center();
    assert!(ui.fly_to(card, table, 0.5));
    ui.set_layout(card, UiLayout::fixed(50.0, 100.0).pin(UiPin::TopLeft));
    ui.set_rotation(card, 0.5);
    step(&mut ui, 0.0);
    let now = ui.drawn(card).unwrap();
    assert!(close(now.rect.center(), from) && close(now.rect.size(), vec2(100.0, 200.0)));
    assert_eq!(
        ui.hit_test(ui.rect(card).unwrap().center()),
        Some(card),
        "it is where it goes"
    );
    step(&mut ui, 0.2);
    let between = ui.drawn(card).unwrap().rect.center();
    assert!(between.x > from.x + 50.0 && between.x < 500.0);
    // Back again: from here.
    assert!(ui.fly_to(card, hand, 0.5));
    step(&mut ui, 0.0);
    assert!(close(ui.drawn(card).unwrap().rect.center(), between));
    step(&mut ui, 0.6);
    let there = ui.drawn(card).unwrap();
    assert!(close(there.rect.center(), ui.rect(card).unwrap().center()) && (there.rotation - 0.5).abs() < 1e-5);
    assert_eq!(ui.events().filter(|e| *e == UiEvent::AnimationDone(card)).count(), 1);
    // A new one comes from the middle of where it was made.
    let new = at(table, &mut ui, 0.0, 0.0);
    ui.fly_to(new, hand, 0.5);
    step(&mut ui, 0.0);
    assert!(close(
        ui.drawn(new).unwrap().rect.center(),
        ui.rect(table).unwrap().center()
    ));
    assert!(!ui.fly_to(hand, new, 0.5), "not into itself");
}

#[test]
fn the_others_close_the_gap_slowly() {
    let mut ui = Ui::default();
    let root = screen(&mut ui);
    let hand = ui.panel(root).layout(UiLayout::row(200.0).gap(0.0)).glides(0.4).id();
    let cards = [0, 1, 2].map(|_| ui.button(hand, "").layout(UiLayout::fixed(100.0, 200.0)).id());
    step(&mut ui, 0.1);
    let x = |ui: &Ui| ui.drawn(cards[2]).unwrap().rect.min.x;
    let was = x(&ui);
    assert!(!ui.is_animating(cards[2]), "nothing moved yet");
    ui.remove(cards[0]);
    step(&mut ui, 0.0);
    assert!((x(&ui) - was).abs() < 0.02 && ui.rect(cards[2]).unwrap().min.x < was - 90.0);
    step(&mut ui, 0.1);
    assert!(x(&ui) < was - 10.0 && x(&ui) > was - 100.0);
    step(&mut ui, 0.4);
    assert!((x(&ui) - (was - 100.0)).abs() < 0.02);
    // Another window is no reason to move about.
    ui.frame(WINDOW * 0.5, &UiInput::default());
    assert!(!ui.is_animating(cards[2]));
}

#[test]
fn less_movement_puts_cards_where_they_go_at_once() {
    let mut ui = Ui::default();
    ui.set_reduced_motion(true);
    let root = screen(&mut ui);
    let (hand, table) = (ui.panel(root).id(), ui.panel(root).glides(0.3).id());
    let card = ui.button(hand, "back").layout(UiLayout::fixed(50.0, 80.0)).id();
    step(&mut ui, 0.0);
    ui.fly_to(card, table, 0.5);
    ui.flip(card, 0.5, |ui, card| ui.set_text(card, "front"));
    step(&mut ui, 0.0);
    assert_eq!(ui.text(card), Some("front"));
    assert_eq!(ui.drawn(card).unwrap().rect, ui.rect(card).unwrap());
    assert!(!ui.is_animating(card));
}

#[test]
fn a_menu_file_cuts_turns_and_glides() {
    let file = r#"{ "format": "ponko-ui", "version": 1, "root": { "kind": "panel", "name": "hand", "glides": 0.2, "children": [
        { "kind": "image", "name": "one", "texture": "crab.png", "region": [1, 2, 3, 4], "turn": 90, "pivot": [0.5, 1.2] },
        { "kind": "image", "name": "two", "texture": "{card}" } ] } }"#;
    Game::new("cards", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets
            .add_source(ponko::assets::MemorySource::new("m").with("hand.json", file));
        let screen = ctx.ui.open("hand.json", ScreenMode::Modeless);
        let part = UiImage::from(Texture::new(3, 9, 9)).region(Rect::new(3.0, 0.0, 3.0, 9.0));
        ctx.ui.set(screen, "card", UiVar::from(part));
        ctx.ui.frame(WINDOW, &UiInput::default());
        let [hand, one, two] = ["hand", "one", "two"].map(|name| ctx.ui.find(name).unwrap());
        assert_eq!((ctx.ui.glides(hand), ctx.ui.pivot(one)), (0.2, vec2(0.5, 1.2)));
        assert_eq!(ctx.ui.rotation(one), std::f32::consts::FRAC_PI_2);
        assert_eq!(ctx.ui.paint(two).unwrap().texture, Some(part));
        assert!(ctx.ui.file_problems("hand.json").is_empty());
    });
}

#[test]
fn up_from_a_card_in_a_fan_leaves_the_hand() {
    let mut ui = Ui::default();
    let root = screen(&mut ui);
    let above = ui
        .button(root, "Above")
        .layout(UiLayout::fixed(300.0, 40.0).pin(UiPin::TopLeft).offset(100.0, 20.0))
        .id();
    let cards = [(100.0, 210.0), (170.0, 200.0), (240.0, 210.0)].map(|(x, y)| {
        ui.button(root, "Card")
            .layout(UiLayout::fixed(100.0, 200.0).pin(UiPin::TopLeft).offset(x, y))
            .id()
    });
    step(&mut ui, 0.0);
    assert_eq!(
        ui.focus_after(cards[0], UiDirection::Up),
        Some(above),
        "not the next card"
    );
    assert_eq!(ui.focus_after(cards[0], UiDirection::Right), Some(cards[1]));
    assert_eq!(ui.focus_after(cards[1], UiDirection::Down), None);
}

#[test]
fn a_tween_turns_and_stretches() {
    let mut ui = Ui::default();
    let root = screen(&mut ui);
    let card = at(root, &mut ui, 100.0, 100.0);
    step(&mut ui, 0.0);
    ui.animate(card, UiTween::rotation(1.0).seconds(0.2));
    ui.animate(card, UiTween::stretch(vec2(0.5, 2.0)).seconds(0.2));
    step(&mut ui, 0.3);
    let drawn = ui.drawn(card).unwrap();
    assert!((ui.rotation(card) - 1.0).abs() < 1e-6 && (drawn.rotation - 1.0).abs() < 1e-5);
    assert!((drawn.scale - 2.0).abs() < 1e-4, "{}", drawn.scale);
}
