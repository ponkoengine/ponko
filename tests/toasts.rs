//! Short messages over everything ([`ponko::ui::Ui::toast`]).

use ponko::prelude::*;
use ponko::ui::{ToastKind, ToastPlace, Ui, UiInput};

// The recipe of the cookbook, "Say something for a moment".
// ANCHOR: toast
struct KeyFound {
    picture: Texture,
}
struct NoMoney {
    price: u32,
}
struct Wood(u32);

fn say(ctx: &mut Ctx) {
    for found in ctx.events.read::<KeyFound>() {
        ctx.ui.toast("Key found").icon(found.picture).seconds(4.0);
    }
    for no in ctx.events.read::<NoMoney>() {
        ctx.ui
            .toast(format!("That costs {} coins", no.price))
            .kind(ToastKind::Warning);
    }
    // A number that goes up quickly: the newest takes the place of the last.
    for Wood(pieces) in ctx.events.read::<Wood>() {
        ctx.ui.toast(format!("Wood: {pieces}")).replacing("wood");
    }
}
// ANCHOR_END: toast

#[test]
fn messages_are_said_and_replaced() {
    let _ = Game::new("toast", 640, 480)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 1 {
                let picture = ctx.gfx.create_texture(1, 1, &[255; 4]);
                ctx.events.send(KeyFound { picture });
                ctx.events.send(NoMoney { price: 40 });
                ctx.events.send(Wood(4));
                ctx.events.send(Wood(5));
            }
        })
        .sim_system(say)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 2 {
                let said: Vec<_> = ctx.ui.toasts().collect();
                assert_eq!(said, ["Key found", "That costs 40 coins", "Wood: 5"]);
            }
        })
        .run_headless(3);
}

const WINDOW: Vec2 = vec2(800.0, 600.0);

/// Lets `seconds` pass on the UI's clock, in frames.
fn pass(ui: &mut Ui, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as u32 {
        ui.frame(
            WINDOW,
            &UiInput {
                dt: 1.0 / 60.0,
                ..Default::default()
            },
        );
    }
}

/// The messages up now with where each stands: the texts of the labels on
/// the screen.
fn up(ui: &Ui, texts: &[&str]) -> Vec<(String, ponko::camera::Rect)> {
    let tree = ui.accessibility_tree();
    let nodes = tree.nodes();
    let mut up = Vec::new();
    for text in texts {
        let found = nodes.iter().find(|n| n.name == *text);
        up.extend(found.map(|n| (text.to_string(), n.rect)));
    }
    up
}

#[test]
fn five_quick_messages_can_all_be_read() {
    let mut ui = Ui::default();
    let all = ["one", "two", "three", "four", "five"];
    for text in all {
        ui.toast(text);
    }
    let mut seconds = [0.0; 5];
    let mut most = 0;
    for _ in 0..80 {
        pass(&mut ui, 0.1);
        let shown = up(&ui, &all);
        most = most.max(shown.len());
        for (text, rect) in &shown {
            seconds[all.iter().position(|a| a == text).unwrap()] += 0.1;
            let inside = rect.min.cmpge(Vec2::ZERO).all() && rect.max.cmple(WINDOW).all();
            assert!(inside, "{text} at {rect:?}");
        }
        // The newest nearest the edge, none over another.
        for pair in shown.windows(2) {
            assert!(pair[0].1.max.y <= pair[1].1.min.y, "{shown:?}");
        }
    }
    assert_eq!(most, 3, "three at once");
    assert!(seconds.iter().all(|s| (2.3..3.0).contains(s)), "{seconds:?}");
    assert_eq!(ui.toasts().count(), 0);
}

#[test]
fn the_same_message_counts_and_takes_no_input() {
    let mut ui = Ui::default();
    ui.set_toasts(ToastPlace::TopRight, 3);
    ui.toast("Coin");
    pass(&mut ui, 2.0);
    ui.toast("Coin");
    ui.toast("Coin");
    pass(&mut ui, 2.0);
    assert_eq!(ui.toasts().collect::<Vec<_>>(), ["Coin"], "its time began anew");
    let tree = ui.accessibility_tree();
    let nodes = tree.nodes();
    assert!(nodes.iter().any(|n| n.name == "×3"), "and it counts");
    let at = up(&ui, &["Coin"])[0].1;
    assert!(at.min.x > 600.0 && at.max.y < 100.0, "top right: {at:?}");
    assert!(!ui.wants_keyboard() && ui.focus().is_none());
    assert_eq!(ui.hit_test(at.center()), None, "clicks go through");
    pass(&mut ui, 1.0);
    assert_eq!(ui.toasts().count(), 0);

    ui.toast("Saved");
    ui.clear_toasts();
    assert_eq!(ui.toasts().count(), 0);
}

#[test]
fn a_text_by_key_counts_with_the_same_values_and_not_with_others() {
    let mut ui = Ui::default();
    let costs = |ui: &mut Ui, price: i64| {
        ui.toast_key("shop.costs").arg("price", price).kind(ToastKind::Warning);
    };
    for _ in 0..10 {
        ui.toast_key("shop.no_money");
    }
    assert_eq!(ui.toasts().count(), 1);
    // Also once it is up, and while others wait: nothing loses its place.
    pass(&mut ui, 1.0);
    ui.toast("Saved");
    for _ in 0..20 {
        ui.toast_key("shop.no_money");
        costs(&mut ui, 40);
        costs(&mut ui, 60);
    }
    let said: Vec<_> = ui.toasts().collect();
    assert_eq!(said, ["shop.no_money", "Saved", "shop.costs", "shop.costs"]);
    pass(&mut ui, 0.1);
    let tree = ui.accessibility_tree();
    let counts = |text: &str| tree.nodes().iter().filter(|n| n.name == text).count();
    assert_eq!((counts("×30"), counts("×20")), (1, 1), "the prices are two messages");
    pass(&mut ui, 2.0);
    assert!(ui.toasts().any(|t| t == "shop.no_money"), "its time began anew");
}

/// A message as wide as its text keeps its last word on the line.
#[test]
fn a_short_message_has_room_for_its_last_word() {
    let texts = ["Ember shard", "Autosaved", "Potion", "Key found", "Not enough gold"];
    Game::new("toasts", 800, 600).run_headless_with(0, move |ctx| {
        for text in texts {
            let mut ui = Ui::default();
            ui.toast(text);
            pass(&mut ui, 1.0);
            let room = up(&ui, &[text])[0].1.size().x;
            let needs = ctx.gfx.measure_text(text, ui.theme().text_size).x;
            assert!(room >= needs, "{text}: {room} for {needs}");
        }
    });
}
