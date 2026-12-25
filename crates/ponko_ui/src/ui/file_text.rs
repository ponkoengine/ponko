//! The text of a JSON file that is edited and written again: where each part
//! is, so that a message can say the line and a change touches nothing else.

use std::ops::Range;

use serde_json::Value;

/// Where a value is in the text, and the values in it.
#[derive(Debug, Clone, Default)]
#[doc(hidden)]
pub struct Spot {
    pub span: Range<usize>,
    pub inside: Inside,
}

#[derive(Debug, Clone, Default)]
#[doc(hidden)]
pub enum Inside {
    #[default]
    Nothing,
    Object(Vec<Member>),
    Array(Vec<Spot>),
}

#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct Member {
    pub key: String,
    /// Where the key starts.
    pub start: usize,
    pub value: Spot,
}

impl Spot {
    /// Of the JSON `text`, which has been parsed: it is known to be right.
    pub fn of(text: &str) -> Self {
        let mut scan = Scan { text, at: 0 };
        scan.value().unwrap_or_default()
    }

    /// The member `key` of an object; the last, if it is there twice, as the
    /// parser has it.
    pub fn member(&self, key: &str) -> Option<&Member> {
        match &self.inside {
            Inside::Object(members) => members.iter().rev().find(|m| m.key == key),
            _ => None,
        }
    }

    pub fn members(&self) -> &[Member] {
        match &self.inside {
            Inside::Object(members) => members,
            _ => &[],
        }
    }

    pub fn item(&self, index: usize) -> Option<&Spot> {
        match &self.inside {
            Inside::Array(items) => items.get(index),
            _ => None,
        }
    }
}

/// The line of a place in the text, the first being 1.
pub(super) fn line_of(text: &str, at: usize) -> usize {
    text.bytes().take(at).filter(|&b| b == b'\n').count() + 1
}

struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl Scan<'_> {
    fn peek(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        bytes.get(self.at).copied()
    }

    /// Goes past `byte` if it is next.
    fn past(&mut self, byte: u8) -> bool {
        let next = self.peek() == Some(byte);
        self.at += usize::from(next);
        next
    }

    fn string(&mut self) -> Option<String> {
        self.peek().filter(|&b| b == b'"')?;
        let start = self.at;
        let bytes = self.text.as_bytes();
        self.at += 1;
        while *bytes.get(self.at)? != b'"' {
            self.at += if bytes[self.at] == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        serde_json::from_str(self.text.get(start..self.at)?).ok()
    }

    // The parser refuses JSON nested deeper than 128, so this ends.
    fn value(&mut self) -> Option<Spot> {
        let first = self.peek()?;
        let start = self.at;
        let inside = match first {
            b'{' => {
                self.at += 1;
                let mut members = Vec::new();
                while !self.past(b'}') {
                    self.past(b',');
                    self.peek()?;
                    let start = self.at;
                    let key = self.string()?;
                    self.past(b':');
                    let value = self.value()?;
                    members.push(Member { key, start, value });
                }
                Inside::Object(members)
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                while !self.past(b']') {
                    self.past(b',');
                    items.push(self.value()?);
                }
                Inside::Array(items)
            }
            b'"' => {
                self.string()?;
                Inside::Nothing
            }
            _ => {
                let rest = &self.text.as_bytes()[self.at..];
                let end = rest
                    .iter()
                    .position(|b| b.is_ascii_whitespace() || matches!(b, b',' | b'}' | b']'));
                self.at += end.unwrap_or(rest.len()).max(1);
                Inside::Nothing
            }
        };
        Some(Spot {
            span: start..self.at,
            inside,
        })
    }
}

/// The text of `new`, given that `old` stands at `spot` of `text`: what is
/// the same keeps its own text, spaces and all. `order` gives the place of a
/// key that is new.
pub(super) fn patched(text: &str, spot: &Spot, old: &Value, new: &Value, order: &dyn Fn(&str) -> usize) -> String {
    let before = &text[spot.span.clone()];
    if old == new {
        return before.to_string();
    }
    let out = patched_in_place(text, spot, old, new, order);
    // What was on one line and no longer fits there gets a line for each member.
    let fits = |text: &str| text.len() <= LINE && !text.contains('\n');
    if fits(before) && !fits(&out) {
        return fresh(new, indent_at(text, spot.span.start), order);
    }
    out
}

fn patched_in_place(text: &str, spot: &Spot, old: &Value, new: &Value, order: &dyn Fn(&str) -> usize) -> String {
    let indent = indent_at(text, spot.span.start);
    match (&spot.inside, old, new) {
        (Inside::Object(members), Value::Object(was), Value::Object(now)) if !members.is_empty() => {
            let first = members[0].start;
            let last = members[members.len() - 1].value.span.end;
            let mut out = text[spot.span.start..first].to_string();
            // What stands between two members: as it is between the first two.
            let lines = text[spot.span.start..first].contains('\n');
            let between = match members.get(1) {
                Some(second) => text[members[0].value.span.end..second.start].to_string(),
                None if lines => format!(",\n{}", indent_at(text, first)),
                None => ", ".to_string(),
            };
            let mut none = true;
            let mut added: Vec<&String> = now.keys().filter(|k| spot.member(k).is_none()).collect();
            added.sort_by_key(|k| order(k));
            let mut added = added.into_iter().peekable();
            let deeper = if lines { indent_at(text, first) } else { indent };
            let member = |key: &String| format!("{}: {}", quoted(key), fresh(&now[key], deeper, order));
            // New ones go to their place among those that have the usual order.
            let usual = members.windows(2).all(|two| order(&two[0].key) <= order(&two[1].key));
            for (i, m) in members.iter().enumerate() {
                let Some(value) = now.get(&m.key) else { continue };
                let mut new = false;
                while let Some(key) = added.next_if(|key| usual && order(key) < order(&m.key)) {
                    if !none {
                        out.push_str(&between);
                    }
                    out.push_str(&member(key));
                    (none, new) = (false, true);
                }
                // The same key twice: the last one counts.
                let counts = !members[i + 1..].iter().any(|later| later.key == m.key);
                if new {
                    out.push_str(&between);
                } else if !none {
                    out.push_str(&text[members[i - 1].value.span.end..m.start]);
                }
                none = false;
                out.push_str(&text[m.start..m.value.span.start]);
                match was.get(&m.key).filter(|_| counts) {
                    Some(old) => out.push_str(&patched(text, &m.value, old, value, order)),
                    None => out.push_str(&text[m.value.span.clone()]),
                }
            }
            for key in added {
                if !none {
                    out.push_str(&between);
                }
                none = false;
                out.push_str(&member(key));
            }
            out.push_str(&text[last..spot.span.end]);
            out
        }
        (Inside::Array(items), Value::Array(was), Value::Array(now)) if !items.is_empty() && !now.is_empty() => {
            let first = items[0].span.start;
            let last = items[items.len() - 1].span.end;
            let mut out = text[spot.span.start..first].to_string();
            let lines = text[spot.span.start..first].contains('\n');
            let between = match items.get(1) {
                Some(second) => text[items[0].span.end..second.span.start].to_string(),
                None if lines => format!(",\n{}", indent_at(text, first)),
                None => ", ".to_string(),
            };
            let from = pairs(was, now);
            for (i, value) in now.iter().enumerate() {
                if i > 0 {
                    out.push_str(&between);
                }
                match from[i] {
                    Some(old) => out.push_str(&patched(text, &items[old], &was[old], value, order)),
                    None => out.push_str(&fresh(value, indent_at(text, first), order)),
                }
            }
            out.push_str(&text[last..spot.span.end]);
            out
        }
        _ => fresh(new, indent, order),
    }
}

/// Which item of `was` each one of `now` comes from: the same one, one with
/// the same name, else the one in its place.
fn pairs(was: &[Value], now: &[Value]) -> Vec<Option<usize>> {
    let mut from = vec![None; now.len()];
    let mut used = vec![false; was.len()];
    let mut pass = |same: &dyn Fn(usize, usize) -> bool| {
        for (n, slot) in from.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = (0..was.len()).find(|&w| !used[w] && same(w, n));
                if let Some(w) = *slot {
                    used[w] = true;
                }
            }
        }
    };
    pass(&|w, n| w == n && was[w] == now[n]);
    pass(&|w, n| was[w] == now[n]);
    pass(&|w, n| was[w].get("name").is_some_and(|name| Some(name) == now[n].get("name")));
    pass(&|w, n| w == n);
    from
}

/// The spaces the line of place `at` starts with.
fn indent_at(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

/// The longest line something is written on whole.
const LINE: usize = 100;

/// A value that wasn't in the file before: short ones on one line, long
/// ones with a member a line.
pub(super) fn fresh(value: &Value, indent: &str, order: &dyn Fn(&str) -> usize) -> String {
    let line = one_line(value, order);
    if line.len() + indent.len() <= LINE && !has_nodes(value) {
        return line;
    }
    let deeper = format!("{indent}  ");
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by_key(|k| order(k));
            let members: Vec<String> = keys
                .iter()
                .map(|k| format!("{deeper}{}: {}", quoted(k), fresh(&map[*k], &deeper, order)))
                .collect();
            format!("{{\n{}\n{indent}}}", members.join(",\n"))
        }
        Value::Array(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|v| format!("{deeper}{}", fresh(v, &deeper, order)))
                .collect();
            format!("[\n{}\n{indent}]", items.join(",\n"))
        }
        _ => line,
    }
}

/// Whether there is a list of objects in it: those get a line each.
fn has_nodes(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.values().any(has_nodes),
        Value::Array(items) => items.iter().any(Value::is_object),
        _ => false,
    }
}

fn one_line(value: &Value, order: &dyn Fn(&str) -> usize) -> String {
    match value {
        Value::Object(map) if !map.is_empty() => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by_key(|k| order(k));
            let members: Vec<String> = keys
                .iter()
                .map(|k| format!("{}: {}", quoted(k), one_line(&map[*k], order)))
                .collect();
            format!("{{ {} }}", members.join(", "))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(|v| one_line(v, order)).collect();
            format!("[{}]", items.join(", "))
        }
        value => value.to_string(),
    }
}
