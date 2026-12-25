//! Bags of things: stacks in slots, for the player's bag, a chest, a tool bar
//! or an oven: [`Bag`], [`Items`], and [`BagsUi::bags`] that shows them.
//!
//! ```
//! use ponko::prelude::*;
//!
//! // items.json; `ctx.assets.load_resource::<Items>(&mut ctx.world, "items.json")`
//! let items: Items = serde_json::from_str(r#"{
//!     "wood": { "name": "Wood", "stack": 50 },
//!     "axe": { "name": "Axe", "stack": 1, "price": 120 }
//! }"#).unwrap();
//!
//! let mut bag = Bag::new(2);
//! assert_eq!(bag.add(&items, "wood", 60), 0);
//! assert_eq!(bag.add(&items, "axe", 1), 1, "both slots are taken");
//! assert!(bag.take_all(&[("wood", 20)]));
//! assert_eq!(bag.count("wood"), 40);
//! assert_eq!(items.value::<u32>("axe", "price"), Some(120));
//! ```
//!
//! See [A bag with slots](https://ponko.dev/guide/cookbook/systems.html#a-bag-with-slots) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! The engine moves stacks and knows nothing about what an item does. A bag
//! names its items by their ids, so a save outlives an `items.json` in which
//! some were added, sorted or removed: what the game has no more stays in its
//! slot, shows as "?", and counts again when it is back.
#![deny(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use ponko_ecs::Component;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ui::{Ui, UiId, UiRow, UiVar};

/// What the slots of a [`Bag`] hold: so many of one item.
#[derive(ponko_macros::Describe, Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Stack {
    /// Which item, by its name in [`Items`].
    pub id: String,
    /// How many.
    pub count: u32,
}

impl Stack {
    /// `count` of the item `id`.
    #[must_use]
    pub fn new(id: impl Into<String>, count: u32) -> Self {
        Self { id: id.into(), count }
    }
}

/// One kind of thing in [`Items`].
///
/// ```
/// use ponko::bag::Item;
/// let turnip: Item = serde_json::from_str(r#"{ "name": "Turnip", "price": 18 }"#).unwrap();
/// assert_eq!((turnip.stack, turnip.value::<u32>("price")), (99, Some(18)));
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// What the player reads.
    pub name: String,
    /// Its picture, a file in the assets.
    pub picture: String,
    /// How many go into one slot. Default 99.
    pub stack: u32,
    /// Everything else the file says about it, for the game: a price, what
    /// it heals. [`value`](Self::value) reads one, and a row of
    /// [`BagsUi::bags`] has the texts, numbers and flags among them by their
    /// names.
    #[serde(flatten)]
    pub more: BTreeMap<String, Value>,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            name: String::new(),
            picture: String::new(),
            stack: 99,
            more: BTreeMap::new(),
        }
    }
}

impl Item {
    /// Something else that the file says about it, as a `T`; `None` if it
    /// says nothing or something that isn't one.
    #[must_use]
    pub fn value<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        ponko_base::floats::read(self.more.get(name)?).ok()
    }
}

/// What there is in the game, by the names that code, levels and saves use: a
/// resource, usually from a file.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx) {
/// // { "turnip": { "name": "Turnip", "picture": "turnip.png", "price": 18 }, .. }
/// ctx.assets.load_resource::<Items>(&mut ctx.world, "items.json");
/// # }
/// ```
///
/// From a [table](crate::table::Table) or anything else, collect them:
///
/// ```
/// use ponko::bag::Item;
/// use ponko::prelude::*;
/// # #[derive(serde::Deserialize)]
/// # struct Row { name: String, stack: u32 }
/// # let table = Table::<Row>::from_csv("id,name,stack\nhoe,Hoe,1\n").unwrap();
/// let items: Items = table
///     .iter()
///     .map(|(id, row)| (id, Item { name: row.name.clone(), stack: row.stack, ..default() }))
///     .collect();
/// assert_eq!(items.get("hoe").unwrap().stack, 1);
/// ```
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Items {
    kinds: BTreeMap<String, Item>,
    /// Which names were already said to be none.
    #[serde(skip)]
    told: Mutex<BTreeSet<String>>,
}

impl<Id: Into<String>> FromIterator<(Id, Item)> for Items {
    fn from_iter<I: IntoIterator<Item = (Id, Item)>>(items: I) -> Self {
        Self {
            kinds: items.into_iter().map(|(id, item)| (id.into(), item)).collect(),
            told: Mutex::default(),
        }
    }
}

impl Items {
    /// The item `id`; `None` if the game has none, or no more.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.kinds.get(id)
    }

    /// Something that the file says about item `id` besides its name, its
    /// picture and its stack.
    #[must_use]
    pub fn value<T: DeserializeOwned>(&self, id: &str, name: &str) -> Option<T> {
        self.get(id)?.value(name)
    }

    /// All of them, by their names in the code.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Item)> {
        self.kinds.iter().map(|(id, item)| (id.as_str(), item))
    }

    /// [`get`](Self::get), and the log says once that there is none.
    fn known(&self, id: &str) -> Option<&Item> {
        let item = self.get(id);
        if item.is_none()
            && let Ok(mut told) = self.told.lock()
            && told.insert(id.to_string())
        {
            let ids: Vec<&str> = self.kinds.keys().map(String::as_str).collect();
            let near = crate::suggest::suggestions(id, &ids);
            let near = near
                .first()
                .map_or(String::new(), |near| format!("; did you mean {near:?}?"));
            eprintln!("ponko: a bag has {id:?} in it, and the game has no such item{near}");
        }
        item
    }

    /// How many of `id` go into one slot. One that the game doesn't have
    /// is kept however many there are.
    fn most(&self, id: &str) -> u32 {
        self.known(id).map_or(u32::MAX, |item| item.stack.max(1))
    }
}

/// Slots with stacks in them: the player's bag, a chest, a tool bar.
///
/// Plain data. As a component it is saved with its entity, and a level can
/// have chests with something in them: `"Bag": { "slots": [{ "id": "wood",
/// "count": 3 }, null, null] }`. As a resource of your own, or in one,
/// [`reflect_resource`](crate::reflect::WorldReflect::reflect_resource) makes
/// it part of a save.
///
/// Functions that put something in take the [`Items`], which say how many go
/// into a slot. Slots count from 0; one that isn't there holds nothing and
/// takes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct Bag {
    /// What is in each slot.
    pub slots: Vec<Option<Stack>>,
}

impl Bag {
    /// An empty one with so many slots.
    #[must_use]
    pub fn new(slots: usize) -> Self {
        Self {
            slots: vec![None; slots],
        }
    }

    /// What is in a slot.
    #[must_use]
    pub fn get(&self, slot: usize) -> Option<&Stack> {
        self.slots.get(slot)?.as_ref()
    }

    /// The stacks in it, without the empty slots.
    pub fn stacks(&self) -> impl Iterator<Item = &Stack> {
        self.slots.iter().flatten()
    }

    /// Whether nothing is in it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stacks().next().is_none()
    }

    /// How many of `id` are in it.
    #[must_use]
    pub fn count(&self, id: &str) -> u32 {
        let counts = self.stacks().filter(|s| s.id == id).map(|s| s.count);
        counts.fold(0, u32::saturating_add)
    }

    /// How many more of `id` would fit.
    ///
    /// ```
    /// use ponko::bag::{Bag, Item, Items, Stack};
    /// let items: Items = [("egg", Item { stack: 12, ..Default::default() })].into_iter().collect();
    /// let mut nest = Bag::new(2);
    /// nest.slots[0] = Some(Stack::new("egg", 5));
    /// assert_eq!(nest.room_for(&items, "egg"), 7 + 12);
    /// ```
    #[must_use]
    pub fn room_for(&self, items: &Items, id: &str) -> u32 {
        let most = items.most(id);
        let room = self.slots.iter().map(|slot| match slot {
            None => most,
            Some(s) if s.id == id => most.saturating_sub(s.count),
            Some(_) => 0,
        });
        room.fold(0, u32::saturating_add)
    }

    /// Puts `count` of `id` in: stacks that are begun are filled up first,
    /// then empty slots. Returns how many didn't fit.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, bag: &mut Bag, items: &Items, at: Vec2) {
    /// let left = bag.add(items, "wood", 5);
    /// if left > 0 { /* .. stays on the floor */ }
    /// # }
    /// ```
    #[must_use = "what didn't fit is lost otherwise; ask `room_for` before if that must not be"]
    pub fn add(&mut self, items: &Items, id: &str, count: u32) -> u32 {
        let mut left = count;
        for begun in [true, false] {
            for slot in 0..self.slots.len() {
                if left == 0 {
                    return 0;
                }
                if self.slots[slot].is_some() == begun {
                    left = self.put(items, slot, id, left);
                }
            }
        }
        left
    }

    /// Puts as many of `count` into this one slot as fit, none if another
    /// item is in it. Returns how many didn't.
    #[must_use = "what didn't fit is lost otherwise"]
    pub fn put(&mut self, items: &Items, slot: usize, id: &str, count: u32) -> u32 {
        let Some(slot) = self.slots.get_mut(slot).filter(|_| count > 0) else {
            return count;
        };
        let there = slot.get_or_insert_with(|| Stack::new(id, 0));
        let room = items.most(id).saturating_sub(there.count);
        let some = if there.id == id { count.min(room) } else { 0 };
        there.count += some;
        count - some
    }

    /// Takes `count` of `id` out, from the last slots first, or nothing and
    /// `false` if there are fewer.
    pub fn take(&mut self, id: &str, count: u32) -> bool {
        self.take_all(&[(id, count)])
    }

    /// Whether all of it is in the bag.
    #[must_use]
    pub fn has_all(&self, what: &[(impl AsRef<str>, u32)]) -> bool {
        what.iter().all(|(id, _)| {
            // The same item may be there twice.
            let same = what.iter().filter(|w| w.0.as_ref() == id.as_ref());
            let count = same.fold(0, |sum: u32, w| sum.saturating_add(w.1));
            self.count(id.as_ref()) >= count
        })
    }

    /// Takes all of it out, or nothing and `false` if something is missing:
    /// what a recipe or a building costs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(bag: &mut Bag, items: &Items) {
    /// if bag.take_all(&[("wood", 10), ("stone", 10)]) {
    ///     // .. build the shed
    /// }
    /// # }
    /// ```
    pub fn take_all(&mut self, what: &[(impl AsRef<str>, u32)]) -> bool {
        if !self.has_all(what) {
            return false;
        }
        for (id, count) in what {
            let mut left = *count;
            for slot in self.slots.iter_mut().rev() {
                if let Some(s) = slot.as_mut().filter(|s| s.id == id.as_ref()) {
                    let some = left.min(s.count);
                    s.count -= some;
                    left -= some;
                }
                slot.take_if(|s| s.count == 0);
            }
        }
        true
    }

    /// Moves what is in one slot to another: the same item is joined as far
    /// as there is room, another one swapped. `false` if nothing changed.
    pub fn move_to(&mut self, items: &Items, from: usize, to: usize) -> bool {
        match self.slots.get_disjoint_mut([from, to]) {
            Ok([from, to]) => shift(items, from, to),
            Err(_) => false,
        }
    }

    /// [`move_to`](Self::move_to) a slot of another bag.
    pub fn exchange(&mut self, items: &Items, from: usize, other: &mut Self, to: usize) -> bool {
        match (self.slots.get_mut(from), other.slots.get_mut(to)) {
            (Some(from), Some(to)) => shift(items, from, to),
            _ => false,
        }
    }

    /// Sends what is in a slot over to another bag, wherever it fits there;
    /// the rest stays. `false` if nothing fitted.
    pub fn send(&mut self, items: &Items, slot: usize, other: &mut Self) -> bool {
        let Some(slot) = self.slots.get_mut(slot) else {
            return false;
        };
        let Some(stack) = slot else { return false };
        let left = other.add(items, &stack.id, stack.count);
        let went = left < stack.count;
        stack.count = left;
        slot.take_if(|s| s.count == 0);
        went
    }

    /// Puts half of a stack, the smaller one, into the first empty slot.
    /// `false` if there is none, or nothing to halve.
    pub fn halve(&mut self, slot: usize) -> bool {
        let Some(empty) = self.slots.iter().position(Option::is_none) else {
            return false;
        };
        let Some(Some(s)) = self.slots.get_mut(slot) else {
            return false;
        };
        let half = s.count / 2;
        if half == 0 {
            return false;
        }
        s.count -= half;
        let half = Stack::new(s.id.clone(), half);
        self.slots[empty] = Some(half);
        true
    }

    /// Joins begun stacks and sorts them to the front, in the order of their
    /// ids: a "Tidy up" button.
    pub fn tidy(&mut self, items: &Items) {
        let mut stacks: Vec<Stack> = self.slots.iter_mut().filter_map(Option::take).collect();
        stacks.sort_by(|a, b| a.id.cmp(&b.id).then(b.count.cmp(&a.count)));
        for stack in stacks {
            let left = self.add(items, &stack.id, stack.count);
            debug_assert!(left == 0 || stack.count > items.most(&stack.id));
            // More than one slot holds, from an older list of items: kept.
            if left > 0
                && let Some(last) = self.slots.iter_mut().flatten().rfind(|s| s.id == stack.id)
            {
                last.count += left;
            }
        }
    }

    /// The items in it that the game doesn't have (any more). They stay in
    /// their slots; [`BagsUi::bags`] shows them as "?", and the log says once
    /// which they are.
    #[must_use]
    pub fn unknown(&self, items: &Items) -> Vec<&str> {
        let ids: BTreeSet<&str> = self.stacks().map(|s| s.id.as_str()).collect();
        ids.into_iter().filter(|id| items.known(id).is_none()).collect()
    }
}

/// Joins or swaps two slots.
fn shift(items: &Items, from: &mut Option<Stack>, to: &mut Option<Stack>) -> bool {
    let Some(moved) = from else { return false };
    let Some(there) = to else {
        *to = from.take();
        return true;
    };
    if there.id != moved.id {
        std::mem::swap(from, to);
        return true;
    }
    let some = moved.count.min(items.most(&moved.id).saturating_sub(there.count));
    there.count += some;
    moved.count -= some;
    from.take_if(|s| s.count == 0);
    some > 0
}

/// Bags in a UI: `ctx.ui.bags(..)`. It is in the prelude.
///
/// Implemented for [`Ui`] and for nothing else.
pub trait BagsUi {
    /// Shows bags in the lists of a screen, and does what the player does in
    /// them: dragging a stack onto a slot moves, joins or swaps it, within a
    /// bag and from one to another. Call it every frame while the screen is
    /// open. `true` if something was moved.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # #[derive(Component)] struct Chest;
    /// # fn f(ctx: &mut Ctx, screen: ponko::ui::UiId, bag: &mut Bag, chest: &mut Bag, items: &Items) {
    /// if ctx.ui.bags(screen, &mut [("slots", bag), ("chest", chest)], items) {
    ///     // .. a sound, or tell the server
    /// }
    /// # }
    /// ```
    ///
    /// How a slot looks is the business of the file that the list has as its
    /// `row`. It gets the values
    ///
    /// | | |
    /// |---|---|
    /// | `full` | whether something is in it |
    /// | `name`, `picture` | of the item; "?" and none if the game has it no more |
    /// | `count`, `many` | how many, and whether that is more than one |
    /// | `price`, .. | the other texts, numbers and flags of the item in [`Items`] |
    ///
    /// and says what can be done: `"draggable": "{full}"`, `"drop_target":
    /// true`, a button with the action `split`, which [halves](Bag::halve) the
    /// stack, and a slot (or a button in it) with the action `send`, which
    /// [sends](Bag::send) it to the next of the other bags with room.
    ///
    /// With a controller or the keyboard confirm picks a stack up, the arrows
    /// choose a slot in any of the lists, and confirm lets it go; a slot that
    /// has an action does that when confirm is pressed twice.
    fn bags(&mut self, screen: UiId, bags: &mut [(&str, &mut Bag)], items: &Items) -> bool {
        self.bags_with(screen, bags, items, |_, _, _| {})
    }

    /// [`bags`](Self::bags), with more values for the slots' file: `row` is
    /// called for every slot, with the name of its list and its place.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, hud: ponko::ui::UiId, belt: &mut Bag, items: &Items, in_hand: usize) {
    /// ctx.ui.bags_with(hud, &mut [("belt", belt)], items, |_, slot, row| {
    ///     row.set("in_hand", slot == in_hand);
    /// });
    /// # }
    /// ```
    fn bags_with(
        &mut self,
        screen: UiId,
        bags: &mut [(&str, &mut Bag)],
        items: &Items,
        row: impl FnMut(&str, usize, &mut UiRow<'_>),
    ) -> bool;
}

impl BagsUi for Ui {
    fn bags_with(
        &mut self,
        screen: UiId,
        bags: &mut [(&str, &mut Bag)],
        items: &Items,
        mut row: impl FnMut(&str, usize, &mut UiRow<'_>),
    ) -> bool {
        let mut changed = false;
        for from in 0..bags.len() {
            for to in 0..bags.len() {
                if let Some((a, b)) = self.dropped_row(screen, bags[from].0, bags[to].0) {
                    changed |= match bags.get_disjoint_mut([from, to]) {
                        Ok([from, to]) => from.1.exchange(items, a, to.1, b),
                        Err(_) => bags[from].1.move_to(items, a, b),
                    };
                }
            }
            let name = bags[from].0;
            if let Some(slot) = self.action_row(screen, &format!("{name}/split")) {
                changed |= bags[from].1.halve(slot);
            }
            if let Some(slot) = self.action_row(screen, &format!("{name}/send")) {
                for step in 1..bags.len() {
                    let to = (from + step) % bags.len();
                    if let Ok([from, to]) = bags.get_disjoint_mut([from, to]) {
                        changed |= from.1.send(items, slot, to.1);
                    }
                }
            }
        }
        for (name, bag) in bags {
            self.fill(screen, name, bag.slots.iter().enumerate(), |(place, slot), cells| {
                if let Some(stack) = slot {
                    show(stack, items, cells);
                } else {
                    cells.offer("full", false).offer("many", false).offer("count", 0);
                    cells.offer("name", "").offer("picture", "");
                }
                row(name, place, cells);
            });
        }
        changed
    }
}

fn show(stack: &Stack, items: &Items, row: &mut UiRow<'_>) {
    row.offer("full", true)
        .offer("many", stack.count > 1)
        .offer("count", stack.count);
    let Some(item) = items.known(&stack.id) else {
        row.offer("name", "?").offer("picture", "");
        return;
    };
    for (name, value) in &item.more {
        let value = match value {
            Value::Bool(flag) => UiVar::from(*flag),
            Value::String(text) => UiVar::from(text),
            Value::Number(n) => match n.as_i64() {
                Some(whole) => UiVar::from(whole),
                None => UiVar::from(n.as_f64().unwrap_or_default()),
            },
            _ => continue,
        };
        row.offer(name, value);
    }
    row.offer("name", &item.name).offer("picture", &item.picture);
}
