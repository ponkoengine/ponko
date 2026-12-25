//! Cookbook, "Bigger systems": a bag with slots, a quest log and flags that
//! the whole game remembers. Every recipe between `ANCHOR` lines is what
//! `book/src/cookbook/systems.md` shows, and the tests run them headless, one
//! by one and all together with a save in the middle.

use std::collections::{BTreeMap, BTreeSet};

use ponko::actions::InputEvent;
use ponko::bag::Stack;
use ponko::d2::*;
use ponko::prelude::*;
use ponko::ui::ScreenMode;
use serde::{Deserialize, Serialize};

/// A folder for the saves of one test, gone when the test is over.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ponko-systems-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Component, Serialize, Deserialize)]
struct Hero;

// ANCHOR: bag
fn carry(ctx: &mut Ctx) {
    ctx.assets.load_resource::<Items>(&mut ctx.world, "village/items.json");
    ctx.world.insert_resource(Bag::new(12)); // the player's

    // A chest is a `Bag` too, as a component.
    let items = ctx.world.resource::<Items>();
    let mut chest = Bag::new(4);
    assert_eq!(chest.add(items, "coin", 20), 0, "all of them fit");
    ctx.world
        .spawn((chest, Usable::new("Open"), Transform::at(vec2(-200.0, 0.0))));
}
// ANCHOR_END: bag

// ANCHOR: bag_screen
/// The screen of `file` if it is open.
fn open_screen(ui: &Ui, file: &str) -> Option<UiId> {
    ui.file_screen(file).filter(|&screen| ui.is_shown(screen))
}

/// B opens the bag. A system of the frame, so that it also runs in a pause.
fn bag_screen(ctx: &mut Ctx) {
    const FILE: &str = "village/bag.json";
    let Some(screen) = open_screen(&ctx.ui, FILE) else {
        if ctx.input.key_pressed(Key::B) {
            ctx.ui.open(FILE, ScreenMode::Modal);
        }
        return;
    };
    ctx.world.resource_scope::<Bag, _>(|world, bag| {
        let items = world.resource::<Items>();
        ctx.ui.bags(screen, &mut [("slots", bag)], items);
    });
}

/// The chest that is open.
struct OpenChest(Entity);

/// The chest's screen shows both, and stacks go from one to the other.
fn chest_screen(ctx: &mut Ctx) {
    const FILE: &str = "village/chest.json";
    for used in ctx.events.read::<Used>() {
        if ctx.world.has::<Bag>(used.thing) {
            ctx.world.insert_resource(OpenChest(used.thing));
            ctx.ui.open(FILE, ScreenMode::Modal);
        }
    }
    let Some(screen) = open_screen(&ctx.ui, FILE) else {
        return;
    };
    let chest = ctx.world.resource::<OpenChest>().0;
    ctx.world.resource_scope::<Items, _>(|world, items| {
        world.resource_scope::<Bag, _>(|world, bag| {
            let Some(chest) = world.get_mut::<Bag>(chest) else {
                return;
            };
            ctx.ui.bags(screen, &mut [("chest", chest), ("slots", bag)], items);
        });
    });
}
// ANCHOR_END: bag_screen

// ANCHOR: shop
/// What the shop has, always.
const GOODS: [&str; 2] = ["jelly", "key"];

fn shop_screen(ctx: &mut Ctx) {
    const FILE: &str = "village/shop.json";
    let ui = &mut ctx.ui;
    let Some(screen) = open_screen(ui, FILE) else { return };
    ctx.world.resource_scope::<Bag, _>(|world, bag| {
        let items = world.resource::<Items>();
        let price = |id: &str| items.value::<u32>(id, "price");
        // Pays, if there is enough and what was bought fits.
        if let Some(good) = ui.action_row(screen, "goods/buy") {
            let id = GOODS[good];
            if bag.room_for(items, id) > 0 && bag.take("coin", price(id).unwrap_or(0)) {
                let _nothing_left = bag.add(items, id, 1);
            }
        }
        // A pressed slot sells one, for half of its price.
        if let Some(slot) = ui.action_row(screen, "slots/send")
            && let Some(id) = bag.get(slot).map(|stack| stack.id.clone())
            && let Some(price) = price(&id)
            && bag.room_for(items, "coin") >= price / 2
            && bag.take(&id, 1)
        {
            let _nothing_left = bag.add(items, "coin", price / 2);
        }
        let coins = bag.count("coin");
        ui.set(screen, "coins", coins);
        ui.fill(screen, "goods", GOODS, |id, row| {
            let (item, price) = (&items.get(id).expect("in items.json"), price(id).unwrap_or(0));
            row.set("name", &item.name).set("picture", &item.picture);
            row.set("price", price).set("can_buy", coins >= price);
        });
        ui.bags(screen, &mut [("slots", bag)], items);
    });
}
// ANCHOR_END: shop

// ANCHOR: loot
/// Something that lies on the floor.
#[derive(Component, Serialize, Deserialize)]
struct Loot {
    id: String,
    count: u32,
}

/// What doesn't fit into the bag stays where it is.
fn pick_up(ctx: &mut Ctx) {
    let Some(hero) = ctx
        .world
        .query::<(&Hero, &Transform)>()
        .iter()
        .next()
        .map(|(_, t)| t.position)
    else {
        return;
    };
    ctx.world.resource_scope::<Bag, _>(|world, bag| {
        world.resource_scope::<Items, _>(|world, items| {
            for (e, loot, t) in world.query::<(Entity, &mut Loot, &Transform)>().iter() {
                if t.position.distance(hero) < 20.0 {
                    loot.count = bag.add(items, &loot.id, loot.count);
                    if loot.count == 0 {
                        ctx.commands.despawn(e);
                    }
                }
            }
        });
    });
}
// ANCHOR_END: loot

// ANCHOR: flags
/// What the whole game remembers.
#[derive(Default, Serialize, Deserialize)]
struct Flags(BTreeSet<String>);

const MET_SMITH: &str = "met_smith";
const GATE_OPEN: &str = "gate_open";
/// All of them, in one place.
const FLAGS: [&str; 2] = [MET_SMITH, GATE_OPEN];

impl Flags {
    fn has(&self, name: &str) -> bool {
        self.0.contains(name)
    }

    fn set(&mut self, name: &str) {
        self.0.insert(name.to_string());
    }
}

/// Setup: a name in the data that nothing sets would be waited for in vain.
fn check_flags(book: &Quests) -> Result<(), String> {
    for step in book.quests.iter().flat_map(|quest| &quest.steps) {
        if let Goal::Flag { flag } = &step.goal
            && !FLAGS.contains(&flag.as_str())
        {
            return Err(format!(
                "\"{}\" waits for the flag {flag:?}; there are {FLAGS:?}",
                step.text
            ));
        }
    }
    Ok(())
}

#[derive(Component, Serialize, Deserialize)]
struct Smith;

#[derive(Component, Serialize, Deserialize)]
struct Gate;

#[derive(Default)]
struct Speech(&'static str); // drawn by your UI

fn use_things(ctx: &mut Ctx) {
    for used in ctx.events.read::<Used>() {
        let met = ctx.world.resource::<Flags>().has(MET_SMITH);
        if ctx.world.has::<Smith>(used.thing) {
            let says = if met {
                "Still here?"
            } else {
                "The gate? Slimes sit on it."
            };
            ctx.world.resource_mut::<Speech>().0 = says;
            ctx.world.resource_mut::<Flags>().set(MET_SMITH);
        } else if ctx.world.has::<Gate>(used.thing) && met && ctx.world.resource_mut::<Bag>().take("key", 1) {
            ctx.world.resource_mut::<Flags>().set(GATE_OPEN);
            ctx.world.despawn(used.thing);
        }
    }
}
// ANCHOR_END: flags

// ANCHOR: quests
/// `quests.json`
#[derive(Deserialize)]
struct Quests {
    quests: Vec<Quest>,
}

#[derive(Deserialize)]
struct Quest {
    id: String,
    title: String,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    text: String,
    #[serde(flatten)]
    goal: Goal,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Goal {
    Kill { kill: String, count: u32 },
    Have { have: String },
    Flag { flag: String },
}

/// Sent once for each that dies.
struct Died {
    kind: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Progress {
    step: usize,
    kills: u32, // in this step
}

/// How far the player is in each quest, by its name.
#[derive(Serialize, Deserialize, Default)]
struct QuestLog(BTreeMap<String, Progress>);

fn follow_quests(ctx: &mut Ctx) {
    let died = ctx.events.read::<Died>();
    ctx.world.resource_scope::<QuestLog, _>(|world, log| {
        let (bag, flags) = (world.resource::<Bag>(), world.resource::<Flags>());
        for quest in &world.resource::<Quests>().quests {
            let at = log.0.entry(quest.id.clone()).or_default();
            let mut died = &died[..];
            // `while`: what the player did long ago counts at once.
            while let Some(step) = quest.steps.get(at.step) {
                let done = match &step.goal {
                    Goal::Kill { kill, count } => {
                        at.kills += died.iter().filter(|d| d.kind == *kill).count() as u32;
                        died = &[]; // once, and not for the next step again
                        at.kills >= *count
                    }
                    Goal::Have { have } => bag.count(have) > 0,
                    Goal::Flag { flag } => flags.has(flag),
                };
                if !done {
                    break;
                }
                *at = Progress {
                    step: at.step + 1,
                    kills: 0,
                };
            }
        }
    });
}

/// The first quest that isn't done, in a corner of the screen.
fn quest_line(ctx: &mut Ctx) {
    const FILE: &str = "village/quest.json";
    let hud = ctx.ui.file_screen(FILE).unwrap_or_else(|| ctx.ui.open_hud(FILE));
    let log = ctx.world.resource::<QuestLog>();
    let (mut title, mut line) = ("", String::new());
    for quest in &ctx.world.resource::<Quests>().quests {
        let (step, kills) = log.0.get(&quest.id).map_or((0, 0), |at| (at.step, at.kills));
        if let Some(step) = quest.steps.get(step).filter(|_| line.is_empty()) {
            title = &quest.title;
            line = match &step.goal {
                Goal::Kill { count, .. } => format!("{} ({kills} / {count})", step.text),
                _ => step.text.clone(),
            };
        }
    }
    ctx.ui.set(hud, "quest", title);
    ctx.ui.set(hud, "step", line);
}
// ANCHOR_END: quests

// ANCHOR: village
fn village(game: Game) -> Game {
    game.sim_system(pick_up)
        .sim_system(use_things)
        .sim_system(follow_quests) // after what it looks at
        .system(bag_screen)
        .system(chest_screen)
        .system(shop_screen)
        .system(quest_line)
}

fn start(ctx: &mut Ctx) {
    carry(ctx);
    ctx.assets
        .load_resource::<Quests>(&mut ctx.world, "village/quests.json");
    if let Err(why) = check_flags(ctx.world.resource::<Quests>()) {
        eprintln!("quests.json: {why}");
    }
    ctx.world.insert_resource(QuestLog::default());
    ctx.world.insert_resource(Flags::default());
    ctx.world.insert_resource(Speech::default());
    // These three are the player's: they go into the save.
    ctx.world.reflect_resource::<Bag>();
    ctx.world.reflect_resource::<QuestLog>();
    ctx.world.reflect_resource::<Flags>();
}
// ANCHOR_END: village

fn quests() -> Quests {
    serde_json::from_str(include_str!("../assets/village/quests.json")).expect("quests.json")
}

fn stack(id: &str, count: u32) -> Option<Stack> {
    Some(Stack::new(id, count))
}

#[test]
fn a_flag_that_nothing_sets_is_said_at_the_start() {
    let mut book = quests();
    assert_eq!(check_flags(&book), Ok(()));
    let Goal::Flag { flag } = &mut book.quests[0].steps[1].goal else {
        panic!("the second step is a flag")
    };
    *flag = "met_smiht".into();
    assert!(check_flags(&book).unwrap_err().contains("met_smiht"));
}

/// A game of the three recipes with a hero at the origin.
fn game(dir: &TempDir) -> Game {
    let game = Game::new("village", 800, 600)
        .app_id("cookbook-village")
        .data_dir(&dir.0)
        .headless_frames(true)
        .setup(start)
        .setup(|ctx| {
            let key = Action::Button(vec![ButtonBinding::Key(Key::E)]);
            ctx.input.set_action("interact", key);
            let hero = (Hero, Transform::at(Vec2::ZERO), Uses::on("interact"));
            ctx.world.spawn(hero);
        });
    village(game)
}

#[test]
fn the_bag_opens_moves_and_splits_and_a_full_one_leaves_loot_on_the_floor() {
    let dir = TempDir::new("bag");
    let world = game(&dir)
        .setup(|ctx| {
            let bag = ctx.world.resource_mut::<Bag>();
            bag.slots = vec![stack("lamp", 1); 12];
            bag.slots[2] = stack("jelly", 4);
            ctx.world.spawn((
                Loot {
                    id: "jelly".into(),
                    count: 3,
                },
                Transform::at(vec2(5.0, 0.0)),
            ));
        })
        .sim_system(|ctx: &mut Ctx| {
            let slot = |ctx: &Ctx, item: usize, name: &str| {
                let list = ctx.ui.find("slots").expect("the bag is open");
                let (row, _) = ctx.ui.list_rows(list).find(|r| r.1 == item).expect("a slot");
                let inside = |mut n: UiId| loop {
                    match ctx.ui.parent(n) {
                        Some(up) if up == row => return true,
                        Some(up) => n = up,
                        None => return false,
                    }
                };
                let tree = ctx.ui.accessibility_tree();
                let node = tree.nodes().iter().map(|n| n.id);
                let node = node.filter(|&n| ctx.ui.name(n) == Some(name)).find(|&n| inside(n));
                ctx.ui.rect(node.expect("a node of the slot")).expect("drawn").center()
            };
            let left = |down| InputEvent::Mouse(MouseButton::Left, down);
            match ctx.time.sim_tick() {
                5 => ctx.input.feed(InputEvent::Key(Key::B, true)),
                10 => {
                    let at = slot(ctx, 2, "slot") - vec2(40.0, 0.0);
                    ctx.input.feed(InputEvent::MouseMove(at));
                    ctx.input.feed(left(true));
                }
                12 => {
                    let at = slot(ctx, 7, "slot");
                    ctx.input.feed(InputEvent::MouseMove(at));
                }
                14 => ctx.input.feed(left(false)),
                20 => {
                    assert_eq!(ctx.world.resource::<Bag>().slots[7], stack("jelly", 5), "dragged there");
                    ctx.world.resource_mut::<Bag>().slots[0] = None;
                }
                25 => {
                    ctx.world.resource_mut::<Bag>().slots[1] = None;
                    let at = slot(ctx, 7, "split");
                    ctx.input.feed(InputEvent::MouseMove(at));
                    ctx.input.feed(left(true));
                }
                27 => ctx.input.feed(left(false)),
                _ => {}
            }
        })
        .run_headless(40);
    let bag = world.resource::<Bag>();
    assert_eq!(bag.count("jelly"), 7, "with a slot free the rest came too");
    assert_eq!(bag.count("lamp"), 9, "kept, though the game has no such item");
    assert_eq!(bag.slots[1], stack("jelly", 2), "split");
    assert_eq!(bag.slots[7], stack("jelly", 3));
    assert_eq!(bag.slots[2], stack("lamp", 1), "what was there came back");
}

#[test]
fn coins_come_out_of_a_chest_and_buy_and_sell_in_the_shop() {
    let dir = TempDir::new("shop");
    let world = game(&dir)
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let key = |ctx: &mut Ctx, key, from| {
                if tick == from || tick == from + 2 {
                    ctx.input.feed(InputEvent::Key(key, tick == from));
                }
            };
            let bag = |ctx: &Ctx| {
                let bag = ctx.world.resource::<Bag>();
                (bag.count("coin"), bag.count("jelly"))
            };
            match tick {
                1 => {
                    let mut heroes = ctx.world.query::<(&Hero, &mut Transform)>();
                    heroes.for_each(|(_, t)| t.position.x = -200.0);
                }
                50 => {
                    assert_eq!(bag(ctx), (20, 0), "sent over");
                    ctx.ui.pop_screen();
                    ctx.ui.open("village/shop.json", ScreenMode::Modal);
                }
                80 => assert_eq!(bag(ctx), (16, 1), "bought"),
                90 | 92 => {
                    // The slot after the one with the coins.
                    let list = ctx.ui.find("slots").expect("the bag");
                    let (row, _) = ctx.ui.list_rows(list).find(|r| r.1 == 1).expect("a slot");
                    let at = ctx.ui.rect(row).expect("drawn").center();
                    ctx.input.feed(InputEvent::MouseMove(at));
                    ctx.input.feed(InputEvent::Mouse(MouseButton::Left, tick == 90));
                }
                _ => {}
            }
            key(ctx, Key::E, 10); // opens the chest
            key(ctx, Key::Enter, 25); // twice on its first slot
            key(ctx, Key::Enter, 35);
            key(ctx, Key::Enter, 65); // on the first "Buy"
        })
        .run_headless(110);
    let bag = world.resource::<Bag>();
    assert_eq!((bag.count("coin"), bag.count("jelly")), (18, 0), "and sold for half");
}

#[test]
fn a_key_a_step_and_a_flag_come_back_from_a_save() {
    let dir = TempDir::new("village");
    #[derive(Default)]
    struct Seen(Vec<String>);
    let line = |ctx: &mut Ctx| {
        let nodes = ctx.ui.accessibility_tree();
        let texts = nodes.nodes().iter().filter_map(|n| ctx.ui.text(n.id));
        let mut quest = texts.skip_while(|t| *t != "The shut gate");
        quest.nth(1).unwrap_or_default().to_string()
    };
    let mut world = game(&dir)
        .setup(|ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.world.spawn((
                Loot {
                    id: "key".into(),
                    count: 1,
                },
                Transform::at(vec2(200.0, 0.0)),
            ));
            ctx.world
                .spawn((Smith, Transform::at(vec2(400.0, 0.0)), Usable::new("Talk")));
            ctx.world
                .spawn((Gate, Transform::at(vec2(600.0, 0.0)), Usable::new("Open")));
        })
        .sim_system(move |ctx: &mut Ctx| {
            let walk = |ctx: &mut Ctx, x: f32| {
                let mut heroes = ctx.world.query::<(&Hero, &mut Transform)>();
                heroes.for_each(|(_, t)| t.position.x = x);
            };
            let slime = || Died { kind: "slime".into() };
            let tick = ctx.time.sim_tick();
            // E is pressed for five ticks where the hero stands.
            match tick % 20 {
                10 => ctx.input.feed(InputEvent::Key(Key::E, true)),
                15 => ctx.input.feed(InputEvent::Key(Key::E, false)),
                _ => {}
            }
            // After the load the clock goes on from the save: count the visits.
            let seen = ctx.world.resource::<Seen>().0.len();
            if tick % 20 == 19 {
                let says = ctx.world.resource::<Speech>().0;
                let text = format!("{} / {says}", line(ctx));
                ctx.world.resource_mut::<Seen>().0.push(text);
                match seen {
                    0 => walk(ctx, 600.0),         // the gate stays shut
                    1 => ctx.events.send(slime()), // before its step: it doesn't count
                    2 => walk(ctx, 200.0),
                    3 => walk(ctx, 400.0),
                    4 => ctx.events.send(slime()),
                    5 => ctx.save_world("middle").expect("saved"),
                    6 => (0..2).for_each(|_| ctx.events.send(slime())), // two in one tick
                    7 => walk(ctx, 600.0),
                    8 => ctx.load_world("middle").expect("loaded"),
                    9 => ctx.events.send(slime()),
                    10 => walk(ctx, 600.0),
                    _ => {}
                }
            }
        })
        .run_headless(400);
    let seen = &world.resource::<Seen>().0;
    let expected = [
        "Look for the key / ",
        "Look for the key / ",
        "Look for the key / ",
        "Talk to the smith / ",
        "Chase away the slimes (0 / 2) / The gate? Slimes sit on it.",
        "Chase away the slimes (1 / 2) / Still here?",
        "Chase away the slimes (1 / 2) / Still here?",
        "Open the gate / Still here?",
        " / Still here?",
        "Chase away the slimes (1 / 2) / Still here?",
        "Open the gate / Still here?",
        " / Still here?",
    ];
    assert_eq!(seen[..expected.len()], expected, "{seen:#?}");
    assert!(world.resource::<Flags>().has(GATE_OPEN));
    assert_eq!(world.resource::<Bag>().count("key"), 0, "the key is used up");
    assert_eq!(world.query::<&Gate>().count(), 0);
}
