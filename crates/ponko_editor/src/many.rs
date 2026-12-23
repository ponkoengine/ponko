//! Changing the same field of many entities: where they differ, and what a
//! change to one means for each of them.
//!
//! Paths are written `shape.Rect.size.1`: names, and the places in a list
//! counted from 1.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Bound;

use serde_json::{Map, Value, json};

use crate::document::Id;
use crate::fields::number::{Number, saved};
use crate::fields::sums::Op;
use crate::fields::turned;

/// The least and the most of numbers that differ, or of the lengths of
/// lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ends {
    pub least: f64,
    pub most: f64,
}

/// Where values differ.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mixed {
    /// The paths at which they do.
    at: BTreeMap<String, Option<Ends>>,
    /// Those of them where values aren't even of the same kind: a circle
    /// and a box, a number and nothing.
    kinds: BTreeSet<String>,
    /// Rows of lists and maps that not all of them have.
    absent: BTreeSet<String>,
}

impl Mixed {
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    pub fn is(&self, path: &str) -> bool {
        self.at.contains_key(path)
    }

    /// Whether they differ at `path` or somewhere inside it.
    pub fn within(&self, path: &str) -> bool {
        if path.is_empty() {
            return !self.at.is_empty();
        }
        let from = self.at.range::<str, _>((Bound::Included(path), Bound::Unbounded));
        from.map(|(at, _)| at)
            .take_while(|at| at.starts_with(path))
            .any(|at| at.len() == path.len() || at.as_bytes()[path.len()] == b'.')
    }

    /// The least and the most of the numbers at `path`, or how many rows
    /// the lists there have.
    pub fn ends(&self, path: &str) -> Option<Ends> {
        self.at.get(path).copied().flatten()
    }

    /// Whether the values at `path` are of different kinds.
    pub fn kinds(&self, path: &str) -> bool {
        self.kinds.contains(path)
    }

    /// Whether not all of them have the row at `path`.
    pub fn is_absent(&self, path: &str) -> bool {
        self.absent.contains(path)
    }

    /// Of list `path` only the first rows count, by the number at `count`:
    /// says so of the list itself.
    pub fn count_by(&mut self, path: &str, count: &str, rows: usize) {
        let ends = self.ends(count);
        if let Some(ends) = ends {
            self.at.insert(path.to_string(), Some(ends));
            for i in ends.least as usize..rows {
                self.absent.insert(format!("{path}.{}", i + 1));
            }
        }
    }

    /// Notes that they differ at `path`.
    pub fn note(&mut self, path: impl Into<String>) {
        self.at.insert(path.into(), None);
    }

    /// Notes where `a`, which all are compared with, and `b` differ.
    pub fn compare(&mut self, a: &Value, b: &Value) {
        self.go(&mut String::new(), a, b);
    }

    fn other_kind(&mut self, path: &str) {
        self.at.insert(path.to_string(), None);
        self.kinds.insert(path.to_string());
    }

    fn go(&mut self, path: &mut String, a: &Value, b: &Value) {
        if a == b {
            return;
        }
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                if variant(a) != variant(b) {
                    return self.other_kind(path);
                }
                for (key, value) in a {
                    match b.get(key) {
                        Some(other) => step(path, key, |path| self.go(path, value, other)),
                        // What is nothing may be left out.
                        None if value.is_null() => {}
                        None => {
                            self.at.entry(path.clone()).or_insert(None);
                            step(path, key, |path| {
                                self.other_kind(path);
                                self.absent.insert(path.clone())
                            });
                        }
                    }
                }
                for (key, value) in b
                    .iter()
                    .filter(|(key, value)| !value.is_null() && !a.contains_key(*key))
                {
                    self.at.entry(path.clone()).or_insert(None);
                    step(path, key, |path| self.go(path, &Value::Null, value));
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                if a.len() != b.len() {
                    self.stretch(path, a.len() as f64, b.len() as f64);
                }
                for (i, (a, b)) in a.iter().zip(b).enumerate() {
                    step(path, &(i + 1).to_string(), |path| self.go(path, a, b));
                }
                for i in b.len()..a.len() {
                    step(path, &(i + 1).to_string(), |path| self.absent.insert(path.clone()));
                }
            }
            (a, b) => match (a.as_f64(), b.as_f64()) {
                (Some(a), Some(b)) => self.stretch(path, a, b),
                _ if std::mem::discriminant(a) != std::mem::discriminant(b) => self.other_kind(path),
                _ => drop(self.at.insert(path.clone(), None)),
            },
        }
    }

    fn stretch(&mut self, path: &str, a: f64, b: f64) {
        match self.at.get_mut(path) {
            Some(Some(ends)) => (ends.least, ends.most) = (ends.least.min(b), ends.most.max(b)),
            Some(None) => {}
            None => {
                let (least, most) = (a.min(b), a.max(b));
                self.at.insert(path.to_string(), Some(Ends { least, most }));
            }
        }
    }
}

/// `key` as a part of a path, whatever is in it.
pub fn part(key: &str) -> Cow<'_, str> {
    if key.contains('.') {
        Cow::Owned(key.replace('.', "\u{1}"))
    } else {
        Cow::Borrowed(key)
    }
}

/// The name that [`part`] made `part` of.
pub fn name(part: &str) -> Cow<'_, str> {
    if part.contains('\u{1}') {
        Cow::Owned(part.replace('\u{1}', "."))
    } else {
        Cow::Borrowed(part)
    }
}

/// The path of what is called `key` in `path`.
pub fn join(path: &str, key: &str) -> String {
    let part = part(key);
    if path.is_empty() {
        part.into_owned()
    } else {
        format!("{path}.{part}")
    }
}

fn step<R>(path: &mut String, key: &str, go: impl FnOnce(&mut String) -> R) {
    let long = path.len();
    if long > 0 {
        path.push('.');
    }
    path.push_str(&part(key));
    go(path);
    path.truncate(long);
}

/// `Circle` of `{ "Circle": { "radius": 8.0 } }`.
fn variant(value: &Map<String, Value>) -> Option<&String> {
    let only = value.keys().next().filter(|_| value.len() == 1)?;
    only.starts_with(|c: char| c.is_ascii_uppercase()).then_some(only)
}

/// Where row `part` of a list is.
fn row(part: &str) -> Option<usize> {
    part.parse::<usize>().ok()?.checked_sub(1)
}

/// The value at `path` in `value`.
pub fn get<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    if path.is_empty() {
        return Some(value);
    }
    path.split('.').try_fold(value, |value, part| match value {
        Value::Array(list) => list.get(row(part)?),
        value => value.get(&*name(part)),
    })
}

/// The place of `path` in `value`, made if it isn't there; `None` if a list
/// on the way is too short.
pub fn slot<'v>(value: &'v mut Value, path: &str) -> Option<&'v mut Value> {
    if path.is_empty() {
        return Some(value);
    }
    path.split('.').try_fold(value, |value, part| match value {
        Value::Array(list) => list.get_mut(row(part)?),
        value => {
            if !value.is_object() {
                *value = Value::Object(Map::new());
            }
            Some(&mut value[&*name(part)])
        }
    })
}

/// Takes what is at `path` out of `value`, and what is empty without it.
pub fn take_out(value: &mut Value, path: &str) {
    let (first, rest) = match path.split_once('.') {
        Some((first, rest)) => (first, Some(rest)),
        None => (path, None),
    };
    let Value::Object(map) = value else { return };
    let key = name(first);
    match (rest, map.get_mut(&*key)) {
        (Some(rest), Some(inner @ Value::Object(_))) => {
            take_out(inner, rest);
            if inner.as_object().is_some_and(Map::is_empty) {
                map.remove(&*key);
            }
        }
        // A list is one thing: it is changed as a whole.
        _ => drop(map.remove(&*key)),
    }
}

/// Has `value` hold what is needed to change `path` in it: a file says only
/// what isn't as usual, and a list there can't be made of one number, nor a
/// colour of its red. The rest is taken from `whole`; what is said in
/// `below`, the same component of a prefab, need not be said again.
pub fn complete(value: &mut Value, whole: &Value, below: &Value, path: &str) {
    let one = one_thing(below, path);
    let (mut at, mut from) = (value, whole);
    for (i, part) in path.split('.').filter(|part| !part.is_empty()).enumerate() {
        if at.is_null() && i == one {
            break;
        }
        if at.is_null() && (from.is_array() || from.as_object().is_some_and(|map| variant(map).is_some())) {
            at.clone_from(from);
            return;
        }
        let next = match from {
            Value::Array(list) => row(part).and_then(|i| list.get(i)),
            from => from.get(&*name(part)),
        };
        let Some(next) = next else { return };
        at = match at {
            Value::Array(list) => match row(part).and_then(|i| list.get_mut(i)) {
                Some(slot) => slot,
                None => return,
            },
            at => {
                if !at.is_object() {
                    *at = Value::Object(Map::new());
                }
                &mut at[&*name(part)]
            }
        };
        from = next;
    }
    if at.is_null() {
        at.clone_from(from);
    }
}

/// How many parts of `path` name something that has to be said as a whole,
/// if `below`, which the value is put on, has only some of it.
pub fn one_thing(below: &Value, path: &str) -> usize {
    let mut below = below;
    let mut count = 0;
    for part in path.split('.').filter(|part| !part.is_empty()) {
        count += 1;
        below = match below {
            Value::Array(list) => row(part).and_then(|i| list.get(i)).unwrap_or(&Value::Null),
            below => below.get(&*name(part)).unwrap_or(&Value::Null),
        };
        if below.is_null() {
            break;
        }
    }
    count
}

/// A change to the rows of a list.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Add(Value),
    Remove(usize),
    Double(usize),
    Move(usize, usize),
}

impl Row {
    fn apply(&self, list: &mut Vec<Value>) {
        match self {
            Self::Add(row) => list.push(row.clone()),
            Self::Remove(at) if *at < list.len() => drop(list.remove(*at)),
            Self::Double(at) if *at < list.len() => list.insert(at + 1, list[*at].clone()),
            Self::Move(from, to) if *from < list.len() && *to < list.len() => {
                let row = list.remove(*from);
                list.insert(*to, row);
            }
            _ => {}
        }
    }
}

/// What a change to a field means for the others.
#[derive(Debug, Clone)]
pub enum How {
    /// All get this value, also if the one that is shown had it.
    Set,
    /// Those that have nothing there get this value.
    Fill,
    /// As it would be if nobody had set it: for a link to a prefab, what
    /// that says.
    Reset,
    /// These bits are switched on and off, the others stay.
    Bits {
        on: u64,
        off: u64,
    },
    /// Each is counted from its own number, as it was when `go` began.
    Each {
        op: Op,
        number: Number,
        go: Go,
    },
    /// The same for number `at` of a list, whose others keep their
    /// proportions to it.
    Together {
        at: usize,
        op: Op,
        number: Number,
        go: Go,
    },
    /// The same in degrees around axis `at` of a turn in 3D.
    Turn {
        at: usize,
        op: Op,
        go: Go,
    },
    /// From the first to the last in even steps, or with `random` any
    /// number between: the same ones again for the same seed.
    Spread {
        from: f64,
        to: f64,
        random: Option<u64>,
        number: Number,
    },
    Row(Row),
    /// The same for a list of fixed length, of which as many rows count as
    /// the number `count` beside it says. New places get `blank`.
    Counted {
        count: String,
        row: Row,
        blank: Value,
    },
    /// Another name for what is called `from` in a map, or none.
    Key {
        from: String,
        to: Option<String>,
    },
}

impl How {
    /// Whether it changes each by its own: with something and what hangs
    /// off it both selected, a move by this counts once.
    pub fn is_relative(&self) -> bool {
        match self {
            Self::Each { op, .. } | Self::Together { op, .. } | Self::Turn { op, .. } => !matches!(op, Op::To(_)),
            _ => false,
        }
    }
}

/// Changes that belong together, such as those of one drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Go {
    pub id: u64,
    /// One that would take a number beyond what it may be stops it there;
    /// otherwise none is changed.
    pub stops: bool,
}

/// The numbers of a field as they were before a [`Go`].
#[derive(Debug, Default)]
pub struct Began {
    go: Option<(u64, String)>,
    own: HashMap<Id, [f64; 4]>,
}

/// One change to a component: where, and how.
#[derive(Debug, Clone)]
pub struct Change {
    pub path: String,
    pub how: How,
    /// The value it has now where it was made.
    pub to: Value,
}

/// The changes that make `after` of `before`; `how` has those that are more
/// than a new value.
pub fn changes(before: &Value, after: &Value, how: &BTreeMap<String, How>) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for (path, how) in how {
        let to = get(after, path).cloned().unwrap_or(Value::Null);
        out.push(Change {
            path: path.clone(),
            how: how.clone(),
            to,
        });
    }
    differing(&mut String::new(), before, after, how, &mut out);
    out
}

fn differing(path: &mut String, before: &Value, after: &Value, how: &BTreeMap<String, How>, out: &mut Vec<Change>) {
    if before == after || how.contains_key(path.as_str()) {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) if a.keys().all(|key| b.contains_key(key)) => {
            for (key, value) in b {
                let was = a.get(key).unwrap_or(&Value::Null);
                step(path, key, |path| differing(path, was, value, how, out));
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                step(path, &(i + 1).to_string(), |path| differing(path, a, b, how, out));
            }
        }
        (_, to) => out.push(Change {
            path: path.clone(),
            how: How::Set,
            to: to.clone(),
        }),
    }
}

/// The numbers of a list, or the one there is.
fn numbers(value: &Value) -> [f64; 4] {
    let mut out = [0.0; 4];
    match value {
        Value::Array(list) => {
            for (slot, value) in out.iter_mut().zip(list) {
                *slot = value.as_f64().unwrap_or(0.0);
            }
        }
        value => out[0] = value.as_f64().unwrap_or(0.0),
    }
    out
}

impl Began {
    /// Makes `change` in `values`, the component of each entity in their
    /// order.
    ///
    /// # Errors
    /// Says whose number can't be that, and why. Then throw `values` away.
    pub fn apply(&mut self, change: &Change, values: &mut [(Id, Value)]) -> Result<(), (Id, String)> {
        let count = values.len();
        if let How::Each { go, .. } | How::Together { go, .. } | How::Turn { go, .. } = &change.how {
            let now = Some((go.id, change.path.clone()));
            if self.go != now {
                self.go = now;
                let own = |(id, value): &(Id, Value)| Some((*id, numbers(get(value, &change.path)?)));
                self.own = values.iter().filter_map(own).collect();
            }
        }
        for (i, (id, value)) in values.iter_mut().enumerate() {
            let own = self.own.get(id).copied();
            if let How::Counted { count, row, blank } = &change.how {
                counted(value, &change.path, count, row, blank);
                continue;
            }
            let Some(slot) = slot(value, &change.path) else {
                continue;
            };
            match &change.how {
                How::Set | How::Reset => slot.clone_from(&change.to),
                How::Fill if slot.is_null() => slot.clone_from(&change.to),
                How::Fill | How::Counted { .. } => {}
                How::Bits { on, off } => *slot = json!(slot.as_u64().unwrap_or(0) & !off | on),
                How::Row(row) => {
                    if !slot.is_array() {
                        *slot = Value::Array(Vec::new());
                    }
                    if let Value::Array(list) = slot {
                        row.apply(list);
                    }
                }
                How::Key { from, to } => {
                    if let Value::Object(map) = slot
                        && let Some(value) = map.remove(from)
                        && let Some(to) = to
                    {
                        map.insert(to.clone(), value);
                    }
                }
                How::Each { op, number, go } => {
                    let Some([own, ..]) = own else { continue };
                    *slot = saved(number, next(*op, number, *go, own).map_err(|why| (*id, why))?);
                }
                How::Together { at, op, number, go } => {
                    let (Some(own), Value::Array(list)) = (own, slot) else {
                        continue;
                    };
                    let to = next(*op, number, *go, own[*at]).map_err(|why| (*id, why))?;
                    for (j, slot) in list.iter_mut().enumerate().take(4) {
                        if j == *at {
                            *slot = saved(number, to);
                        } else if own[*at] != 0.0 {
                            *slot = saved(number, own[j] * to / own[*at]);
                        }
                    }
                }
                How::Turn { at, op, .. } => {
                    let Some(own) = own else { continue };
                    *slot = turned(own, *at, *op);
                }
                How::Spread {
                    from,
                    to,
                    random,
                    number,
                } => {
                    let part = match random {
                        Some(seed) => chance(*seed, *id),
                        None => i as f64 / count.saturating_sub(1).max(1) as f64,
                    };
                    let next = number.within(from + (to - from) * part);
                    *slot = saved(number, number.back(next));
                }
            }
        }
        Ok(())
    }
}

/// What `op` makes of `own`, a saved number.
fn next(op: Op, number: &Number, go: Go, own: f64) -> Result<f64, String> {
    let next = op.of(number.out(own));
    let next = if go.stops { number.within(next) } else { next };
    match number.refuses(next) {
        Some(why) => Err(why),
        None => Ok(number.back(next)),
    }
}

/// Changes the rows in use of list `path` in `value`.
fn counted(value: &mut Value, path: &str, count: &str, row: &Row, blank: &Value) {
    let beside = path.rsplit_once('.').map_or("", |(up, _)| up);
    let count = join(beside, count);
    let used = get(value, &count).and_then(Value::as_u64).unwrap_or(0) as usize;
    let Some(Value::Array(list)) = slot(value, path) else {
        return;
    };
    let room = list.len();
    let mut rows: Vec<Value> = list.iter().take(used).cloned().collect();
    row.apply(&mut rows);
    rows.truncate(room);
    let used = rows.len();
    // What the unused ones hold is nobody's business: as they were.
    rows.extend(list.iter().skip(used).cloned());
    rows.resize(room, blank.clone());
    *list = rows;
    if let Some(slot) = slot(value, &count) {
        *slot = json!(used);
    }
}

/// A number from 0 to 1 that looks like any other.
fn chance(seed: u64, id: Id) -> f64 {
    let mut hash = DefaultHasher::new();
    (seed, id).hash(&mut hash);
    (hash.finish() >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn made(before: &Value, after: &Value, how: &[(&str, How)], others: &[Value]) -> Vec<Value> {
        let how = how.iter().map(|(path, how)| (path.to_string(), how.clone())).collect();
        let mut values: Vec<(Id, Value)> = others.iter().enumerate().map(|(i, v)| (i as Id, v.clone())).collect();
        for change in changes(before, after, &how) {
            Began::default().apply(&change, &mut values).unwrap();
        }
        values.into_iter().map(|(_, value)| value).collect()
    }

    #[test]
    fn where_values_differ_is_known_down_to_the_number() {
        let mut mixed = Mixed::default();
        let a = json!({ "at": [1.0, 2.0], "rows": [1, 2, 3], "shape": { "Circle": { "radius": 1.0 } }, "on": true });
        let b = json!({ "at": [1.0, 5.0], "rows": [1, 9], "shape": { "Rect": { "size": 1.0 } }, "on": true });
        let c = json!({ "at": [1.0, -5.0], "rows": [1, 2, 3], "shape": { "Circle": { "radius": 2.0 } }, "on": true });
        mixed.compare(&a, &b);
        mixed.compare(&a, &c);
        assert!(mixed.is("at.2") && !mixed.is("at.1") && !mixed.is("at") && mixed.within("at"));
        assert_eq!(mixed.ends("at.2"), Some(Ends { least: -5.0, most: 5.0 }));
        assert_eq!(mixed.ends("rows"), Some(Ends { least: 2.0, most: 3.0 }));
        assert!(mixed.kinds("shape") && !mixed.kinds("rows"));
        assert!(mixed.is("rows") && mixed.is_absent("rows.3") && !mixed.is_absent("rows.2"));
        assert!(mixed.is("shape") && !mixed.within("on") && !mixed.within("a"));
    }

    #[test]
    fn a_change_touches_only_what_it_is_about() {
        let before = json!({ "at": [1.0, 2.0], "deep": { "a": 1, "b": 2 } });
        let after = json!({ "at": [1.0, 7.0], "deep": { "a": 1, "b": 3 } });
        let other = json!({ "at": [5.0, 5.0], "deep": { "a": 9, "b": 9 }, "more": 1 });
        let out = made(&before, &after, &[], &[other, json!({})]);
        assert_eq!(
            out[0],
            json!({ "at": [5.0, 7.0], "deep": { "a": 9, "b": 3 }, "more": 1 })
        );
    }

    #[test]
    fn a_value_that_was_shown_already_still_goes_to_all() {
        let same = json!({ "x": 1.0 });
        let out = made(&same, &same, &[("x", How::Set)], &[json!({ "x": 5.0 }), json!({})]);
        assert_eq!(out, [json!({ "x": 1.0 }), json!({ "x": 1.0 })]);
    }

    #[test]
    fn each_counts_from_its_own_number_as_it_was_when_the_drag_began() {
        let mut began = Began::default();
        let mut values = vec![(1, json!({ "x": 1.0 })), (2, json!({ "x": 5.0 }))];
        let each = |by: f64, go: u64, stops: bool| Change {
            path: "x".into(),
            how: How::Each {
                op: Op::Add(by),
                number: Number::between(0.0, 6.0),
                go: Go { id: go, stops },
            },
            to: Value::Null,
        };
        for by in [2.0, -3.0, 1.0] {
            began.apply(&each(by, 1, true), &mut values).unwrap();
        }
        assert_eq!(values, [(1, json!({ "x": 2.0 })), (2, json!({ "x": 6.0 }))]);
        let refused = began.apply(&each(1.0, 2, false), &mut values).unwrap_err();
        assert_eq!(refused, (2, "At most 6".into()));
    }

    #[test]
    fn numbers_are_spread_from_the_first_to_the_last() {
        let spread = How::Spread {
            from: 0.0,
            to: 3.0,
            random: None,
            number: Number::default(),
        };
        let all = vec![json!({ "x": 9.0 }); 4];
        let out = made(&all[0], &all[0], &[("x", spread)], &all);
        let numbers: Vec<f64> = out.iter().map(|v| v["x"].as_f64().unwrap()).collect();
        assert_eq!(numbers, [0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_row_is_added_to_lists_of_any_length() {
        let how = [("rows", How::Row(Row::Add(json!(7))))];
        let (a, b) = (json!({ "rows": [1] }), json!({ "rows": [1, 2, 3] }));
        let out = made(&a, &json!({ "rows": [1, 7] }), &how, &[a.clone(), b, json!({})]);
        assert_eq!(out[0]["rows"], json!([1, 7]));
        assert_eq!(out[1]["rows"], json!([1, 2, 3, 7]));
        assert_eq!(out[2]["rows"], json!([7]));
    }

    #[test]
    fn a_file_that_says_little_is_given_what_a_change_needs() {
        let whole = json!({ "at": [1.0, 2.0], "shape": { "Circle": { "radius": 3.0, "x": 1 } }, "z": 4 });
        let mut value = json!({});
        complete(&mut value, &whole, &Value::Null, "at.2");
        assert_eq!(value, json!({ "at": [1.0, 2.0] }));
        complete(&mut value, &whole, &Value::Null, "shape.Circle.radius");
        assert_eq!(value["shape"], whole["shape"]);
        complete(&mut value, &whole, &Value::Null, "nothing.there");
        complete(&mut value, &whole, &Value::Null, "z");
        assert_eq!(value, whole);
        let mut own = json!({ "at": [7.0, 8.0] });
        complete(&mut own, &whole, &Value::Null, "at.1");
        assert_eq!(own, json!({ "at": [7.0, 8.0] }));
        take_out(&mut value, "shape.Circle.x");
        take_out(&mut value, "at.1");
        assert_eq!(value, json!({ "shape": { "Circle": { "radius": 3.0 } }, "z": 4 }));
    }

    #[test]
    fn names_may_have_a_point_in_them() {
        let (a, b) = (json!({ "to": { "a.b": 1 } }), json!({ "to": { "a.b": 2 } }));
        let mut mixed = Mixed::default();
        mixed.compare(&a, &b);
        assert!(mixed.is(&join("to", "a.b")));
        let out = made(&a, &b, &[], &[json!({ "to": { "c": 3 } })]);
        assert_eq!(out, [json!({ "to": { "c": 3, "a.b": 2 } })]);
    }

    #[test]
    fn only_the_rows_in_use_of_a_fixed_list_are_changed() {
        let row = How::Counted {
            count: "count".into(),
            row: Row::Add(json!(9)),
            blank: json!(0),
        };
        let of = |count: u64| json!({ "in": { "points": [1, 2, 3], "count": count } });
        let out = made(&of(1), &of(1), &[("in.points", row)], &[of(1), of(3)]);
        assert_eq!(out[0], json!({ "in": { "points": [1, 9, 3], "count": 2 } }));
        assert_eq!(out[1], of(3), "it has room for no more");
    }

    #[test]
    fn proportions_are_everyones_own() {
        let how = How::Together {
            at: 0,
            op: Op::To(4.0),
            number: Number::default(),
            go: Go { id: 1, stops: false },
        };
        let all = [json!({ "scale": [1.0, 3.0] }), json!({ "scale": [2.0, 1.0] })];
        let out = made(&all[0], &all[0], &[("scale", how)], &all);
        assert_eq!(out, [json!({ "scale": [4.0, 12.0] }), json!({ "scale": [4.0, 2.0] })]);
    }
}
