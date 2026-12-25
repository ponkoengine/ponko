//! `Bag`, `Items` and `Ui::bags`: stacks in slots, two bags on one screen,
//! and saves with items that are gone.

use std::sync::{Arc, Mutex};

use ponko::actions::InputEvent;
use ponko::bag::{Item, Stack};
use ponko::prelude::*;
use ponko::ui::ScreenMode;

fn items() -> Items {
    let item = |name: &str, stack| Item {
        name: name.into(),
        stack,
        ..default()
    };
    [
        ("key", item("Rusty key", 1)),
        ("jelly", item("Slime jelly", 5)),
        ("coin", item("Coin", 50)),
    ]
    .into_iter()
    .collect()
}

fn stack(id: &str, count: u32) -> Option<Stack> {
    Some(Stack::new(id, count))
}

fn bag(slots: impl Into<Vec<Option<Stack>>>) -> Bag {
    Bag { slots: slots.into() }
}

#[test]
fn begun_stacks_are_filled_first_and_what_does_not_fit_is_said() {
    let items = items();
    let mut bag = bag([None, stack("jelly", 3), None]);
    assert_eq!(bag.room_for(&items, "jelly"), 12);
    assert_eq!(bag.add(&items, "jelly", 4), 0);
    assert_eq!(bag.slots, [stack("jelly", 2), stack("jelly", 5), None]);
    assert_eq!(bag.add(&items, "key", 2), 1, "one to a slot, and one slot was left");
    assert_eq!(bag.add(&items, "jelly", 9), 6);
    assert_eq!((bag.count("jelly"), bag.room_for(&items, "jelly")), (10, 0));
    assert_eq!(bag.room_for(&items, "coin"), 0);
    assert_eq!(bag.add(&items, "coin", 0), 0);
    assert_eq!(bag.put(&items, 9, "coin", 3), 3, "there is no such slot");
}

#[test]
fn all_is_taken_or_nothing() {
    let mut bag = bag([stack("jelly", 5), stack("coin", 7), stack("jelly", 2)]);
    let before = bag.clone();
    assert!(!bag.take("jelly", 8));
    assert!(!bag.take_all(&[("coin", 7), ("key", 1)]));
    assert!(!bag.take_all(&[("jelly", 4), ("jelly", 4)]), "the same twice");
    assert_eq!(bag, before);
    // From a recipe in a file.
    assert!(bag.take_all(&[("jelly".to_string(), 3), ("coin".to_string(), 7)]));
    assert_eq!(bag.slots, [stack("jelly", 4), None, None]);
    assert!(bag.take("key", 0) && bag.take("jelly", 4) && bag.is_empty());
}

#[test]
fn slots_are_joined_swapped_halved_and_sent_over() {
    let items = items();
    let mut a = bag([stack("jelly", 2), stack("jelly", 4), stack("key", 1), None]);
    assert!(a.move_to(&items, 0, 1));
    assert_eq!(a.slots[..2], [stack("jelly", 1), stack("jelly", 5)], "the rest stays");
    assert!(!a.move_to(&items, 0, 1), "full");
    assert!(!a.move_to(&items, 0, 0) && !a.move_to(&items, 3, 0) && !a.move_to(&items, 0, 7));
    assert!(a.move_to(&items, 0, 2) && a.move_to(&items, 1, 3));
    assert_eq!(a.slots, [stack("key", 1), None, stack("jelly", 1), stack("jelly", 5)]);

    assert!(!a.halve(0) && !a.halve(1) && a.halve(3));
    assert_eq!(a.slots[1], stack("jelly", 2));
    assert_eq!(a.slots[3], stack("jelly", 3));
    assert!(!a.halve(3), "no room for the half");

    let mut b = bag([stack("jelly", 3), stack("coin", 1)]);
    assert!(a.send(&items, 3, &mut b));
    assert_eq!((&a.slots[3], &b.slots[0]), (&stack("jelly", 1), &stack("jelly", 5)));
    assert!(!a.send(&items, 3, &mut b) && !a.send(&items, 9, &mut b));
    assert!(a.exchange(&items, 0, &mut b, 1));
    assert_eq!((&a.slots[0], &b.slots[1]), (&stack("coin", 1), &stack("key", 1)));
    assert!(!b.exchange(&items, 5, &mut a, 0));

    a.tidy(&items);
    assert_eq!(a.slots, [stack("coin", 1), stack("jelly", 4), None, None]);
}

#[test]
fn what_the_game_has_no_more_is_kept_and_named() {
    let items = items();
    let text = r#"{"slots":[{"id":"lamp","count":120},null,{"id":"coin","count":80}]}"#;
    let mut bag: Bag = serde_json::from_str(text).unwrap();
    assert_eq!(bag.unknown(&items), ["lamp"]);
    assert!(bag.move_to(&items, 0, 1));
    // More than one slot holds, from an older list of items.
    bag.tidy(&items);
    assert_eq!((bag.count("lamp"), bag.count("coin")), (120, 80));
    assert_eq!(serde_json::to_string(&Bag::new(1)).unwrap(), r#"{"slots":[null]}"#);
}

#[test]
fn a_level_has_a_chest_and_a_save_what_was_put_in() {
    let slots = json!([{ "id": "coin", "count": 3 }, null]);
    let mut world = Game::new("chest", 1, 1).run_headless_with(1, move |ctx| {
        ctx.world.spawn_json(json!({ "Bag": { "slots": slots } })).unwrap();
        let mut bags = ctx.world.query::<&mut Bag>();
        bags.for_each(|bag| assert_eq!(bag.add(&items(), "key", 1), 0));
    });
    let chest = world.query::<(Entity, &Bag)>().iter().next().unwrap().0;
    let saved = world.entity_json(chest).unwrap();
    assert_eq!(saved["Bag"]["slots"][1], json!({ "id": "key", "count": 1 }));
}

/// The two bags of a screen after a player did something, and what
/// `Ui::bags` said.
#[derive(Clone, Default)]
struct Seen {
    chest: Bag,
    bag: Bag,
    moved: usize,
}

/// Opens the village's chest over `chest` and `bag`, and calls `each` every
/// tick, with where the middle of a slot is.
fn on_screen(chest: Bag, bag: Bag, ticks: u64, each: impl Fn(&mut Ctx, u64) + Send + Sync + 'static) -> Seen {
    struct Both(Bag, Bag);
    let seen = Arc::new(Mutex::new(Seen::default()));
    let out = seen.clone();
    Game::new("bags", 800, 900)
        .headless_frames(true)
        .setup(move |ctx| {
            ctx.world.insert_resource(items());
            ctx.world.insert_resource(Both(chest.clone(), bag.clone()));
            ctx.ui.open("village/chest.json", ScreenMode::Modal);
        })
        .sim_system(move |ctx: &mut Ctx| each(ctx, ctx.time.sim_tick()))
        .system(move |ctx: &mut Ctx| {
            let screen = ctx.ui.file_screen("village/chest.json").expect("open");
            ctx.world.resource_scope::<Both, _>(|world, Both(chest, bag)| {
                let items = world.resource::<Items>();
                let moved = ctx.ui.bags(screen, &mut [("chest", chest), ("slots", bag)], items);
                let mut seen = out.lock().unwrap();
                seen.moved += usize::from(moved);
                (seen.chest, seen.bag) = (chest.clone(), bag.clone());
            });
        })
        .run_headless(ticks);
    let seen = seen.lock().unwrap().clone();
    seen
}

/// A place in slot `item` of a list, away from the button in its middle.
fn slot(ctx: &Ctx, list: &str, item: usize) -> Vec2 {
    let list = ctx.ui.find(list).expect("the list");
    let (row, _) = ctx.ui.list_rows(list).find(|r| r.1 == item).expect("a slot");
    ctx.ui.rect(row).expect("drawn").center() - vec2(0.0, 40.0)
}

fn pointer(ctx: &mut Ctx, at: Vec2, down: Option<bool>) {
    ctx.input.feed(InputEvent::MouseMove(at));
    if let Some(down) = down {
        ctx.input.feed(InputEvent::Mouse(MouseButton::Left, down));
    }
}

#[test]
fn the_pointer_drags_between_two_bags_and_a_click_sends() {
    let chest = bag([stack("jelly", 4), stack("lamp", 1), None, None]);
    let mine = bag([None, stack("jelly", 3), stack("key", 1), None]);
    let seen = on_screen(chest, mine, 80, |ctx, tick| {
        if tick % 20 < 10 {
            return;
        }
        let (from, to) = match tick / 20 {
            0 => (slot(ctx, "chest", 0), slot(ctx, "slots", 1)), // joins
            1 => (slot(ctx, "slots", 2), slot(ctx, "chest", 1)), // swaps
            2 => (slot(ctx, "slots", 2), slot(ctx, "slots", 0)), // moves
            _ => (slot(ctx, "chest", 0), slot(ctx, "chest", 0)), // a click
        };
        match tick % 20 {
            10 => pointer(ctx, from, Some(true)),
            12 => pointer(ctx, to, None),
            14 => pointer(ctx, to, Some(false)),
            _ => {}
        }
    });
    assert_eq!(seen.chest.slots, [None, stack("key", 1), None, None]);
    assert_eq!(
        seen.bag.slots,
        [stack("lamp", 1), stack("jelly", 5), stack("jelly", 2), None]
    );
    assert_eq!(seen.moved, 4);
}

#[test]
fn the_keys_do_it_too() {
    let chest = bag([stack("jelly", 4), None, None, None]);
    let mine = bag([stack("coin", 9), None, None, None]);
    let seen = on_screen(chest, mine, 60, |ctx, tick| {
        // Confirm picks the jelly up, the arrows choose a slot of the other
        // list, confirm lets go.
        const KEYS: [Key; 4] = [Key::Enter, Key::Right, Key::Down, Key::Enter];
        let key = KEYS.get(tick as usize / 10);
        let Some(&key) = key else { return };
        match tick % 10 {
            5 => ctx.input.feed(InputEvent::Key(key, true)),
            7 => ctx.input.feed(InputEvent::Key(key, false)),
            _ => {}
        }
    });
    assert_eq!(seen.chest.slots, [None, None, None, None]);
    assert_eq!(seen.bag.slots, [stack("coin", 9), stack("jelly", 4), None, None]);
}

#[test]
fn confirm_twice_sends_a_stack_over() {
    let chest = bag([stack("jelly", 4), None, None, None]);
    let mine = bag([stack("coin", 9), None, None, None]);
    let seen = on_screen(chest, mine, 40, |ctx, tick| match tick {
        10 | 20 => ctx.input.feed(InputEvent::Key(Key::Enter, true)),
        12 | 22 => ctx.input.feed(InputEvent::Key(Key::Enter, false)),
        _ => {}
    });
    assert_eq!(seen.chest.slots, [None, None, None, None]);
    assert_eq!(seen.bag.slots, [stack("coin", 9), stack("jelly", 4), None, None]);
}
