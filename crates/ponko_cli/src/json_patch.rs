//! Changes entries of a JSON file and leaves every other byte of it as it
//! is: comments in odd fields, blank lines between groups and the order of
//! the lines are what people see in a diff.

use std::collections::BTreeMap;
use std::ops::Range;

use ponko_base::plural::PluralCategory;
use serde_json::Value;

/// One `"key": value` of an object.
struct Member {
    key: String,
    /// From the opening quote to the end of the value.
    whole: Range<usize>,
    value: Range<usize>,
}

/// `text` with the entries of its object `list` set, or taken away where
/// there is no value. A new entry goes where its key belongs in a sorted
/// file, else after the last one of its group (`menu.` for `menu.quit`).
///
/// # Errors
/// Says what is wrong with `text`.
pub fn patch(text: &str, list: &str, sets: &BTreeMap<String, Option<Value>>) -> Result<String, String> {
    let whole: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !whole.is_object() {
        return Err("it isn't an object".into());
    }
    let start = skip(text, 0);
    let (members, _) = members(text, start);
    let Some(member) = members.iter().rev().find(|m| m.key == list) else {
        // Without the object yet: made with all of it.
        let all = sets
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), value.clone()?)));
        let made = BTreeMap::from([(list.to_string(), Some(Value::Object(all.collect())))]);
        return Ok(object(text, start, &made, &|_, _, _| None));
    };
    if !whole[list].is_object() {
        return Err(format!("\"{list}\" isn't an object"));
    }
    let new = object(text, member.value.start, sets, &place);
    Ok(new)
}

/// `text`, an object, with one of its own entries set.
///
/// # Errors
/// Says what is wrong with `text`.
pub fn set(text: &str, key: &str, value: Value) -> Result<String, String> {
    own(text, key, Some(value))
}

/// `text`, an object, without one of its own entries.
///
/// # Errors
/// Says what is wrong with `text`.
pub fn unset(text: &str, key: &str) -> Result<String, String> {
    own(text, key, None)
}

fn own(text: &str, key: &str, value: Option<Value>) -> Result<String, String> {
    let whole: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !whole.is_object() {
        return Err("it isn't an object".into());
    }
    let sets = BTreeMap::from([(key.to_string(), value)]);
    Ok(object(text, skip(text, 0), &sets, &|_, _, _| None))
}

/// Where a key that isn't there yet goes: the index among `keys`.
fn place(key: &str, keys: &[&str], _: &Value) -> Option<usize> {
    if keys.is_sorted() {
        return Some(keys.partition_point(|k| *k < key));
    }
    let mut group = key;
    while let Some(dot) = group.rfind(['.', '/', '_', '-']) {
        group = &group[..dot];
        let is = |k: &&str| {
            k.strip_prefix(group)
                .is_some_and(|rest| rest.starts_with(['.', '/', '_', '-']))
        };
        if let Some(last) = keys.iter().rposition(is) {
            return Some(last + 1);
        }
    }
    None
}

/// The plural forms in the order the Unicode CLDR lists them.
fn place_form(form: &str, keys: &[&str], _: &Value) -> Option<usize> {
    let rank = |form: &str| PluralCategory::ALL.iter().position(|f| f.name() == form);
    let own = rank(form)?;
    Some(keys.iter().take_while(|k| rank(k).is_some_and(|r| r < own)).count())
}

type Place<'a> = &'a dyn Fn(&str, &[&str], &Value) -> Option<usize>;

/// `text` with the entries of the object at `open` changed.
fn object(text: &str, open: usize, sets: &BTreeMap<String, Option<Value>>, place: Place<'_>) -> String {
    let (old, close) = members(text, open);
    // What stands before each entry, and the entry.
    let mut parts: Vec<(&str, String, &str)> = Vec::with_capacity(old.len() + sets.len());
    let mut at = open + 1;
    let mut end = at;
    let mut known = std::collections::HashSet::new();
    for member in &old {
        let before = &text[at..member.whole.start];
        let before = before.split_once(',').map_or(before, |(_, after)| after);
        end = member.whole.end;
        at = end;
        known.insert(member.key.as_str());
        let entry = match sets.get(&member.key) {
            None => text[member.whole.clone()].to_string(),
            Some(None) => continue,
            Some(Some(value)) => {
                let (key, old) = (
                    &text[member.whole.start..member.value.start],
                    &text[member.value.clone()],
                );
                format!("{key}{}", changed(old, value))
            }
        };
        parts.push((&member.key, entry, before));
    }
    let tail = &text[end..close];
    let line = text[..open].rfind('\n').map_or(0, |at| at + 1);
    let indent = &text[line..][..text[line..].len() - text[line..].trim_start_matches([' ', '\t']).len()];
    let (first, last) = (format!("\n{indent}  "), format!("\n{indent}"));
    // One line each, as those that are there.
    let usual = old.first().map_or(first.as_str(), |member| {
        let before = &text[open + 1..member.whole.start];
        before.rfind('\n').map_or(" ", |at| &before[at..])
    });
    let mut new: Vec<(&str, &Value)> = Vec::new();
    for (key, value) in sets {
        if let Some(value) = value.as_ref().filter(|_| !known.contains(key.as_str())) {
            new.push((key, value));
        }
    }
    let keys: Vec<&str> = parts.iter().map(|(key, ..)| *key).collect();
    let at: Vec<usize> = new
        .iter()
        .map(|(key, value)| place(key, &keys, value).unwrap_or(keys.len()))
        .collect();
    let mut all = Vec::with_capacity(parts.len() + new.len());
    let mut order: Vec<usize> = (0..new.len()).collect();
    order.sort_by_key(|&i| at[i]);
    let mut order = order.into_iter().peekable();
    let written = |(key, value): (&str, &Value)| format!("{}: {}", Value::from(key), one_line(value));
    for (i, (_, entry, before)) in parts.into_iter().enumerate() {
        while let Some(n) = order.next_if(|&n| at[n] <= i) {
            all.push((usual, written(new[n])));
        }
        all.push((before, entry));
    }
    all.extend(order.map(|n| (usual, written(new[n]))));
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(&text[..=open]);
    for (i, (before, entry)) in all.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(before);
        out.push_str(entry);
    }
    // An empty object that was `{}` closes on a line of its own.
    let tail = if old.is_empty() && !all.is_empty() {
        last.as_str()
    } else {
        tail
    };
    if !all.is_empty() {
        out.push_str(tail);
    }
    out.push_str(&text[close..]);
    out
}

/// The text for `value` where `old` stood: plural forms keep their lines.
fn changed(old: &str, value: &Value) -> String {
    if serde_json::from_str::<Value>(old).is_ok_and(|v| v == *value) {
        return old.to_string();
    }
    if let (true, Value::Object(forms)) = (old.starts_with('{') && old.contains('\n'), value) {
        let (there, _) = members(old, 0);
        let gone = there.iter().filter(|m| !forms.contains_key(&m.key));
        let mut sets: BTreeMap<String, Option<Value>> = gone.map(|m| (m.key.clone(), None)).collect();
        sets.extend(forms.iter().map(|(form, text)| (form.clone(), Some(text.clone()))));
        return object(old, 0, &sets, &place_form);
    }
    one_line(value)
}

/// `{ "one": "{count} coin", "other": "{count} coins" }`.
fn one_line(value: &Value) -> String {
    let Value::Object(map) = value else {
        return value.to_string();
    };
    let mut all: Vec<(&String, &Value)> = map.iter().collect();
    all.sort_by_key(|(key, _)| PluralCategory::ALL.iter().position(|f| f.name() == *key));
    let all: Vec<String> = all
        .iter()
        .map(|(k, v)| format!("{}: {}", Value::from(k.as_str()), one_line(v)))
        .collect();
    if all.is_empty() {
        "{}".into()
    } else {
        format!("{{ {} }}", all.join(", "))
    }
}

/// Past the white space.
fn skip(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// Past the value that starts at `at`, of a text that is known to be right.
fn past(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut deep = 0usize;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' => {
                at += 1;
                while let Some(&byte) = bytes.get(at) {
                    match byte {
                        b'\\' => at += 1,
                        b'"' => break,
                        _ => {}
                    }
                    at += 1;
                }
                at += 1;
                if deep == 0 {
                    return at;
                }
                continue;
            }
            b'{' | b'[' => deep += 1,
            b'}' | b']' if deep <= 1 => return if deep == 0 { at } else { at + 1 },
            b'}' | b']' => deep -= 1,
            b',' if deep == 0 => return at,
            _ if deep == 0 && byte.is_ascii_whitespace() => return at,
            _ => {}
        }
        at += 1;
    }
    at
}

/// The entries of the object at `open`, and where it is closed.
fn members(text: &str, open: usize) -> (Vec<Member>, usize) {
    let bytes = text.as_bytes();
    let mut all = Vec::new();
    let mut at = skip(text, open + 1);
    while bytes.get(at) == Some(&b'"') {
        let start = at;
        at = past(text, at);
        let key = serde_json::from_str(&text[start..at]).unwrap_or_default();
        at = skip(text, at);
        at = skip(text, at + 1); // the colon
        let value = at..past(text, at);
        at = skip(text, value.end);
        all.push(Member {
            key,
            whole: start..value.end,
            value,
        });
        if bytes.get(at) != Some(&b',') {
            break;
        }
        at = skip(text, at + 1);
    }
    (all, at.min(text.len()))
}

/// A step into a JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    Key(String),
    At(usize),
}

/// Gets the way to each text, where it is, and the text.
type Visit<'v> = &'v mut dyn FnMut(&[Way], Range<usize>, &str);

/// Calls `visit` with each text in the JSON `text` that is a value: the way
/// to it, where it stands with its quotes, and what it says.
pub fn walk(text: &str, visit: Visit<'_>) {
    step(text, skip(text, 0), &mut Vec::new(), visit);
}

fn step(text: &str, at: usize, way: &mut Vec<Way>, visit: Visit<'_>) {
    match text.as_bytes().get(at) {
        Some(b'"') => {
            let whole = at..past(text, at);
            if let Ok(word) = serde_json::from_str::<String>(&text[whole.clone()]) {
                visit(way, whole, &word);
            }
        }
        Some(b'{') => {
            for member in members(text, at).0 {
                way.push(Way::Key(member.key));
                step(text, member.value.start, way, visit);
                way.pop();
            }
        }
        Some(b'[') => {
            let mut at = skip(text, at + 1);
            let mut index = 0;
            while !matches!(text.as_bytes().get(at), None | Some(b']')) {
                way.push(Way::At(index));
                step(text, at, way, visit);
                way.pop();
                index += 1;
                at = skip(text, past(text, at));
                if text.as_bytes().get(at) != Some(&b',') {
                    break;
                }
                at = skip(text, at + 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sets(all: Value) -> BTreeMap<String, Option<Value>> {
        let Value::Object(all) = all else { panic!("an object") };
        all.into_iter().map(|(k, v)| (k, (!v.is_null()).then_some(v))).collect()
    }

    #[test]
    fn only_the_lines_that_changed_change() {
        let text = "{\n  \"language\": \"de\", \"mine\": [1,2],\n  \"strings\": {\n    \"menu.play\": \"Spiel\",\n    \
                    \"menu.quit\" : \"Ende\",\n\n    \"hud.coins\": {\n      \"one\": \"{count} M\\\"\",\n      \
                    \"other\": \"x\"\n    },\n    \"shop.{\": \"}\"\n  }\n}\n";
        let new = patch(
            text,
            "strings",
            &sets(json!({
                "menu.play": "Spielen", "menu.help": "Hilfe", "zoo": "Zoo", "shop.{": null,
                "hud.coins": { "few": "f", "one": "{count} M\"", "other": "Münzen" },
            })),
        )
        .unwrap();
        let wanted = "{\n  \"language\": \"de\", \"mine\": [1,2],\n  \"strings\": {\n    \"menu.play\": \"Spielen\",\n    \
                      \"menu.quit\" : \"Ende\",\n    \"menu.help\": \"Hilfe\",\n\n    \"hud.coins\": {\n      \
                      \"one\": \"{count} M\\\"\",\n      \"few\": \"f\",\n      \"other\": \"Münzen\"\n    },\n    \
                      \"zoo\": \"Zoo\"\n  }\n}\n";
        assert_eq!(new, wanted);
    }

    #[test]
    fn a_new_key_goes_where_it_belongs_and_the_first_opens_the_object() {
        let new = patch("{\n  \"strings\": {}\n}\n", "strings", &sets(json!({ "b": "2" }))).unwrap();
        assert_eq!(new, "{\n  \"strings\": {\n    \"b\": \"2\"\n  }\n}\n");
        let new = patch(&new, "strings", &sets(json!({ "a": "1", "c": "3" }))).unwrap();
        assert_eq!(
            new,
            "{\n  \"strings\": {\n    \"a\": \"1\",\n    \"b\": \"2\",\n    \"c\": \"3\"\n  }\n}\n"
        );
        let all = patch(&new, "strings", &sets(json!({ "a": null, "b": null, "c": null }))).unwrap();
        assert_eq!(all, "{\n  \"strings\": {}\n}\n");
    }
}
