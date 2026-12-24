//! Cookbook, "Bigger systems": a bag with slots, a quest log and flags that
//! the whole game remembers. Every recipe between `ANCHOR` lines is what
//! `book/src/cookbook/systems.md` shows, and the tests run them headless, one
//! by one and all together with a save in the middle.

use std::collections::{BTreeMap, BTreeSet};

use ponko::actions::InputEvent;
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
/// `items.json`: what there is in the game, by its name in the code.
#[derive(Deserialize)]
struct Items(BTreeMap<String, Item>);

#[derive(Deserialize)]
struct Item {
    name: String,
    picture: String,
    stack: u32, // how many go into one slot
}

/// By its name: a save outlives a changed `items.json`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Stack {
    id: String,
    count: u32,
}

#[derive(Serialize, Deserialize)]
struct Bag {
    slots: Vec<Option<Stack>>,
}

impl Bag {
    fn count(&self, id: &str) -> u32 {
        let stacks = self.slots.iter().flatten();
        stacks.filter(|s| s.id == id).map(|s| s.count).sum()
    }

    /// Puts as many as fit into one slot. Returns how many didn't.
    fn put(&mut self, items: &Items, slot: usize, id: &str, count: u32) -> u32 {
        let most = items.0.get(id).map_or(u32::MAX, |item| item.stack);
        let empty = || Stack {
            id: id.to_string(),
            count: 0,
        };
        let there = self.slots[slot].get_or_insert_with(empty);
        let room = most.saturating_sub(there.count);
        let some = if there.id == id { count.min(room) } else { 0 };
        there.count += some;
        self.slots[slot].take_if(|s| s.count == 0);
        count - some
    }

    /// Fills up begun stacks, then empty slots. Returns what didn't fit.
    fn add(&mut self, items: &Items, id: &str, mut count: u32) -> u32 {
        for begun in [true, false] {
            for slot in 0..self.slots.len() {
                if self.slots[slot].is_some() == begun {
                    count = self.put(items, slot, id, count);
                }
            }
        }
        count
    }

    /// Takes `count` out, or nothing if there are fewer.
    fn take(&mut self, id: &str, mut count: u32) -> bool {
        if self.count(id) < count {
            return false;
        }
        for slot in self.slots.iter_mut().rev() {
            if let Some(s) = slot.as_mut().filter(|s| s.id == id) {
                let some = count.min(s.count);
                s.count -= some;
                count -= some;
            }
            slot.take_if(|s| s.count == 0);
        }
        true
    }

    /// Joins the same item as far as there is room, and swaps others.
    fn move_or_swap(&mut self, items: &Items, from: usize, to: usize) {
        let Some(moved) = self.slots[from].take_if(|_| from != to) else {
            return;
        };
        if self.slots[to].as_ref().is_some_and(|there| there.id != moved.id) {
            self.slots[from] = self.slots[to].replace(moved);
            return;
        }
        let count = self.put(items, to, &moved.id, moved.count);
        self.slots[from] = (count > 0).then_some(Stack { count, ..moved });
    }

    /// Half of a stack goes into an empty slot, if there is one.
    fn split(&mut self, from: usize) {
        let empty = self.slots.iter().position(Option::is_none);
        if let (Some(to), Some(s)) = (empty, &mut self.slots[from])
            && s.count > 1
        {
            let count = s.count / 2;
            s.count -= count;
            let half = Stack { count, ..s.clone() };
            self.slots[to] = Some(half);
        }
    }
}
// ANCHOR_END: bag

// ANCHOR: bag_screen
/// B opens the bag. A system of the frame, so that it also runs in a pause.
fn bag_screen(ctx: &mut Ctx) {
    const FILE: &str = "village/bag.json";
    let ui = &mut ctx.ui;
    let Some(screen) = ui.file_screen(FILE).filter(|&s| ui.is_shown(s)) else {
        if ctx.input.key_pressed(Key::B) {
            ui.open(FILE, ScreenMode::Modal);
        }
        return;
    };
    ctx.world.resource_scope::<Bag, _>(|world, bag| {
        let items = world.resource::<Items>();
        if let Some((from, to)) = ui.dropped_row(screen, "slots", "slots") {
            bag.move_or_swap(items, from, to);
        }
        if let Some(slot) = ui.action_row(screen, "slots/split") {
            bag.split(slot);
        }
        ui.fill(screen, "slots", &bag.slots, |slot, row| {
            let item = slot.as_ref().and_then(|s| items.0.get(&s.id));
            let count = slot.as_ref().map_or(0, |s| s.count);
            row.set("full", count > 0).set("many", count > 1).set("count", count);
            row.set("name", item.map_or("?", |item| &item.name)); // the game has it no more
            row.set("picture", item.map_or("", |item| &item.picture));
        });
    });
}
// ANCHOR_END: bag_screen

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
        .system(quest_line)
}

fn start(ctx: &mut Ctx) {
    ctx.assets.load_resource::<Items>(&mut ctx.world, "village/items.json");
    ctx.assets
        .load_resource::<Quests>(&mut ctx.world, "village/quests.json");
    if let Err(why) = check_flags(ctx.world.resource::<Quests>()) {
        eprintln!("quests.json: {why}");
    }
    ctx.world.insert_resource(Bag { slots: vec![None; 12] });
    ctx.world.insert_resource(QuestLog::default());
    ctx.world.insert_resource(Flags::default());
    ctx.world.insert_resource(Speech::default());
    // These three are the player's: they go into the save.
    ctx.world.reflect_resource::<Bag>();
    ctx.world.reflect_resource::<QuestLog>();
    ctx.world.reflect_resource::<Flags>();
}
// ANCHOR_END: village

fn items() -> Items {
    serde_json::from_str(include_str!("../assets/village/items.json")).expect("items.json")
}

fn quests() -> Quests {
    serde_json::from_str(include_str!("../assets/village/quests.json")).expect("quests.json")
}

fn stack(id: &str, count: u32) -> Option<Stack> {
    Some(Stack { id: id.into(), count })
}

#[test]
fn a_bag_fills_begun_stacks_first_and_says_what_did_not_fit() {
    let items = items();
    let mut bag = Bag {
        slots: vec![None, stack("jelly", 3), None],
    };
    assert_eq!(bag.add(&items, "jelly", 4), 0);
    assert_eq!(bag.slots, [stack("jelly", 2), stack("jelly", 5), None]);
    assert_eq!(bag.add(&items, "key", 2), 1, "one to a slot, and one slot was left");
    assert_eq!(bag.add(&items, "jelly", 9), 6);
    assert_eq!(bag.count("jelly"), 10);

    assert!(!bag.take("jelly", 11) && bag.count("jelly") == 10, "all or nothing");
    assert!(bag.take("jelly", 6));
    assert_eq!(bag.slots, [stack("jelly", 4), None, stack("key", 1)]);
    bag.split(0);
    assert_eq!(bag.slots, [stack("jelly", 2), stack("jelly", 2), stack("key", 1)]);
    bag.split(0);
    assert_eq!(bag.count("jelly"), 4, "no room to split");
    bag.move_or_swap(&items, 0, 1);
    assert_eq!(bag.slots, [None, stack("jelly", 4), stack("key", 1)], "joined");
    bag.split(2);
    assert_eq!(bag.slots[0], None, "half of one is none");
    bag.move_or_swap(&items, 1, 2);
    bag.move_or_swap(&items, 1, 0);
    assert_eq!(
        bag.slots,
        [stack("key", 1), None, stack("jelly", 4)],
        "swapped, and moved"
    );
    bag.move_or_swap(&items, 0, 0);
    // More than a full stack stays behind.
    bag.slots[1] = stack("jelly", 3);
    bag.move_or_swap(&items, 1, 2);
    assert_eq!(bag.slots, [stack("key", 1), stack("jelly", 2), stack("jelly", 5)]);
    // An item that the game has no more is kept.
    bag.slots[1] = stack("lamp", 7);
    bag.move_or_swap(&items, 1, 0);
    assert_eq!(bag.slots, [stack("lamp", 7), stack("key", 1), stack("jelly", 5)]);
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
