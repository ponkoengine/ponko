//! The nodes of a menu as they stand in its file, and what can be done with
//! them: put in, moved, grouped, taken out. Plain JSON in, plain JSON out.

use serde_json::{Map, Value, json};

use super::kinds;

/// Where a node stands: which child of the root, which child of that. The
/// root itself is `[]`.
pub type Path = Vec<usize>;

/// The node at `path` of file `json`.
pub fn node<'v>(json: &'v Value, path: &[usize]) -> Option<&'v Value> {
    let root = json.get("root").filter(|root| root.is_object())?;
    path.iter()
        .try_fold(root, |node, &i| node.get("children")?.get(i))
        .filter(|node| node.is_object())
}

pub fn node_mut<'v>(json: &'v mut Value, path: &[usize]) -> Option<&'v mut Value> {
    let root = json.get_mut("root").filter(|root| root.is_object())?;
    path.iter()
        .try_fold(root, |node, &i| node.get_mut("children")?.get_mut(i))
        .filter(|node| node.is_object())
}

pub fn children(node: &Value) -> &[Value] {
    node["children"].as_array().map_or(&[], Vec::as_slice)
}

pub fn kind(node: &Value) -> &str {
    node["kind"].as_str().unwrap_or("")
}

/// Goes through `json`'s nodes, each before what is in it.
pub fn each(json: &Value, f: &mut dyn FnMut(&[usize], &Value)) {
    fn go(node: &Value, path: &mut Path, f: &mut dyn FnMut(&[usize], &Value)) {
        if !node.is_object() || path.len() > 48 {
            return;
        }
        f(path, node);
        for (i, child) in children(node).iter().enumerate() {
            path.push(i);
            go(child, path, f);
            path.pop();
        }
    }
    go(&json["root"], &mut Path::new(), f);
}

/// Whether `inner` is `outer` or stands in it.
pub fn is_in(inner: &[usize], outer: &[usize]) -> bool {
    inner.starts_with(outer)
}

/// `paths` without those that stand in others of them, in the order of the
/// file.
pub fn tops(paths: &[Path]) -> Vec<Path> {
    let mut all = paths.to_vec();
    all.sort();
    all.dedup();
    let whole = all.clone();
    all.retain(|path| !whole.iter().any(|other| other != path && is_in(path, other)));
    all
}

/// The pin of a node; `None` for one in its parent's flow.
pub fn pin(node: &Value) -> Option<&str> {
    node["layout"]["pin"].as_str()
}

/// How the children of a node follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Row,
    Column,
    Grid,
}

pub fn flow(node: &Value) -> Flow {
    let own = node["layout"]["flow"].as_str();
    match own.unwrap_or(match kind(node) {
        "row" | "button" => "row",
        "grid" => "grid",
        _ => "column",
    }) {
        "row" => Flow::Row,
        "grid" => Flow::Grid,
        _ => Flow::Column,
    }
}

/// Puts `new` into the node at `parent` as child `at`. Where it stands then.
pub fn insert(json: &mut Value, parent: &[usize], at: usize, new: Value) -> Option<Path> {
    let node = node_mut(json, parent)?.as_object_mut()?;
    let list = node.entry("children").or_insert_with(|| json!([])).as_array_mut()?;
    let at = at.min(list.len());
    list.insert(at, new);
    Some([parent, &[at]].concat())
}

/// Takes the node at `path` out. The root stays.
pub fn remove(json: &mut Value, path: &[usize]) -> Option<Value> {
    let (&at, parent) = path.split_last()?;
    let node = node_mut(json, parent)?.as_object_mut()?;
    let list = node.get_mut("children")?.as_array_mut()?;
    let gone = (at < list.len()).then(|| list.remove(at))?;
    if list.is_empty() && kinds::find(node["kind"].as_str().unwrap_or("")).is_none_or(|k| k.kind == "button") {
        node.remove("children");
    }
    Some(gone)
}

/// Where `path` is once the node at `gone` was taken out.
fn after(path: &[usize], gone: &[usize]) -> Path {
    let mut path = path.to_vec();
    if let Some((&at, parent)) = gone.split_last()
        && path.len() > parent.len()
        && path.starts_with(parent)
        && path[parent.len()] > at
    {
        path[parent.len()] -= 1;
    }
    path
}

/// Moves the nodes at `paths` into `parent`, before what is child `at` there
/// now, in their order. Where they stand then; `None` if one would be in
/// itself.
pub fn shift(json: &mut Value, paths: &[Path], parent: &[usize], at: usize) -> Option<Vec<Path>> {
    let paths = tops(paths);
    if paths
        .iter()
        .any(|path| path.is_empty() || is_in(parent, path) || node(json, path).is_none())
    {
        return None;
    }
    node(json, parent)?;
    let mut to: Path = [parent, &[at]].concat();
    let mut nodes = Vec::new();
    // From the last on, so that the others stay where they are.
    for path in paths.iter().rev() {
        nodes.push(remove(json, path)?);
        to = after(&to, path);
    }
    let (&at, parent) = to.split_last()?;
    let mut now = Vec::new();
    for (i, node) in nodes.into_iter().rev().enumerate() {
        now.push(insert(json, parent, at + i, node)?);
    }
    Some(now)
}

/// Puts the nodes at `paths`, which have one parent, into a new one of
/// `kind`. Where that stands.
pub fn group(json: &mut Value, paths: &[Path], kind: &str) -> Option<Path> {
    let paths = tops(paths);
    let first = paths.first()?.clone();
    let (&at, parent) = first.split_last()?;
    if paths.iter().any(|path| path[..path.len() - 1] != *parent) {
        return None;
    }
    let mut outer = Map::new();
    outer.insert("kind".into(), kind.into());
    // What was pinned stays where it was, as a whole.
    if paths.len() == 1
        && let Some(layout) = node_mut(json, &first)?.get_mut("layout").and_then(Value::as_object_mut)
    {
        let mut own = Map::new();
        for key in ["pin", "offset"] {
            if let Some(value) = layout.remove(key) {
                own.insert(key.into(), value);
            }
        }
        if !own.is_empty() {
            outer.insert("layout".into(), own.into());
        }
        tidy(json, &first);
    }
    let mut inside = Vec::new();
    for path in paths.iter().rev() {
        inside.insert(0, remove(json, path)?);
    }
    outer.insert("children".into(), inside.into());
    insert(json, parent, at, outer.into())
}

/// Puts what is in the node at `path` in its place. Where that stands.
pub fn ungroup(json: &mut Value, path: &[usize]) -> Option<Vec<Path>> {
    let (&at, parent) = path.split_last()?;
    let inside = children(node(json, path)?).to_vec();
    if inside.is_empty() {
        return None;
    }
    remove(json, path)?;
    let put = |(i, child)| insert(json, parent, at + i, child);
    inside.into_iter().enumerate().map(put).collect()
}

/// Takes away a layout with nothing in it.
fn tidy(json: &mut Value, path: &[usize]) {
    if let Some(node) = node_mut(json, path).and_then(Value::as_object_mut)
        && node.get("layout").and_then(Value::as_object).is_some_and(Map::is_empty)
    {
        node.remove("layout");
    }
}

/// Sets a key of the node at `path`, or of its `layout` (`layout.width`);
/// `None` takes it away.
pub fn set(json: &mut Value, path: &[usize], key: &str, value: Option<Value>) {
    let Some(node) = node_mut(json, path).and_then(Value::as_object_mut) else {
        return;
    };
    let (map, key) = match key.strip_prefix("layout.") {
        Some(key) => {
            let layout = node.entry("layout").or_insert_with(|| json!({}));
            let Some(layout) = layout.as_object_mut() else { return };
            (layout, key)
        }
        None => (node, key),
    };
    match value {
        Some(value) => drop(map.insert(key.to_string(), value)),
        None => drop(map.remove(key)),
    }
    tidy(json, path);
}

pub fn get<'v>(node: &'v Value, key: &str) -> Option<&'v Value> {
    match key.strip_prefix("layout.") {
        Some(key) => node.get("layout")?.get(key),
        None => node.get(key),
    }
    .filter(|value| !value.is_null())
}

/// The names of all nodes.
pub fn names(json: &Value) -> Vec<String> {
    let mut names = Vec::new();
    each(json, &mut |_, node| {
        names.extend(node["name"].as_str().map(str::to_string))
    });
    names
}

/// Gives the nodes in `new` names that no node of `json` has.
pub fn fresh_names(json: &Value, new: &mut Value) {
    let mut taken = names(json);
    fn go(node: &mut Value, taken: &mut Vec<String>) {
        if let Some(name) = node["name"].as_str() {
            let name = free(name, taken);
            taken.push(name.clone());
            node["name"] = name.into();
        }
        for child in node
            .get_mut("children")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            go(child, taken);
        }
    }
    go(new, &mut taken);
}

/// `name`, with a number if it is taken.
pub fn free(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == name) {
        return name.to_string();
    }
    let stem = name
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .trim_end_matches('_');
    let free = (2..).map(|n| format!("{stem}_{n}")).find(|name| !taken.contains(name));
    free.unwrap_or_default()
}

/// A name for code made of what something says: "New Game!" is `new_game`.
pub fn name_of_text(text: &str) -> String {
    let mut name = String::new();
    let mut deep = false;
    for c in text.chars() {
        match c {
            '{' => deep = true,
            '}' => deep = false,
            _ if deep => {}
            c if c.is_alphanumeric() => name.extend(c.to_lowercase()),
            _ if !name.is_empty() && !name.ends_with('_') => name.push('_'),
            _ => {}
        }
        if name.chars().count() >= 24 {
            break;
        }
    }
    name.trim_end_matches('_').to_string()
}

/// What a node is called in the tree and in what undo says.
pub fn title(node: &Value) -> String {
    let name = node["name"].as_str().filter(|name| !name.is_empty());
    let text = || {
        let own = ["text", "text_key"].iter().find_map(|key| node[*key].as_str());
        own.filter(|text| !text.trim().is_empty())
    };
    if let Some(name) = name.or_else(text) {
        return name.lines().next().unwrap_or("").to_string();
    }
    if kind(node) == "part"
        && let Some(file) = node["file"].as_str()
    {
        let file = file.rsplit('/').next().unwrap_or(file);
        return file.trim_end_matches(".json").to_string();
    }
    kinds::name(kind(node)).to_string()
}

/// The file a double click on a node goes into: a part's own, or the one that
/// draws a list's rows.
pub fn inside(node: &Value) -> Option<&str> {
    match kind(node) {
        "part" => node["file"].as_str(),
        "list" => node["row"].as_str(),
        _ => None,
    }
}

/// Whether a node of kind `inner` can stand in `outer`.
pub fn takes(outer: &Value, inner: &str) -> bool {
    match (kind(outer), inner) {
        ("tabs", inner) => inner == "tab",
        (outer, "tab") => outer == "tabs",
        (outer, "radio") => outer == "radio_group",
        ("split", _) => children(outer).len() < 2,
        ("radio_group", _) => false,
        (outer, _) => kinds::holds(outer),
    }
}

/// A number as it is written: without a point when it is whole.
pub fn number(n: f32) -> Value {
    if n.fract().abs() < 1e-3 {
        json!(n.round() as i64)
    } else {
        crate::json::num((n * 100.0).round() / 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Value {
        json!({ "root": { "kind": "panel", "children": [
            { "kind": "title", "text": "Shop" },
            { "kind": "row", "children": [
                { "kind": "button", "name": "buy", "text": "Buy" },
                { "kind": "button", "name": "sell", "text": "Sell" } ] },
            { "kind": "label", "text": "Bye" } ] } })
    }

    fn order(json: &Value) -> Vec<String> {
        let mut all = Vec::new();
        each(json, &mut |path, node| {
            all.push(format!("{}{}", "-".repeat(path.len()), title(node)))
        });
        all
    }

    #[test]
    fn things_go_where_the_line_was_wherever_they_came_from() {
        let mut json = menu();
        // Down in the same parent: what moved leaves a gap before the line.
        let now = shift(&mut json, &[vec![0]], &[], 3).unwrap();
        assert_eq!(now, [vec![2]]);
        assert_eq!(order(&json), ["Box", "-Row", "--buy", "--sell", "-Bye", "-Shop"]);
        // Two of them into another, in the order of the file.
        let now = shift(&mut json, &[vec![2], vec![1]], &[0], 1).unwrap();
        assert_eq!(now, [vec![0, 1], vec![0, 2]]);
        assert_eq!(order(&json), ["Box", "-Row", "--buy", "--Bye", "--Shop", "--sell"]);
        // Never into itself.
        assert!(shift(&mut json, &[vec![0]], &[0, 1], 0).is_none());
        assert!(shift(&mut json, &[vec![]], &[0], 0).is_none());
    }

    #[test]
    fn a_group_and_its_end_lead_back_to_the_same_file() {
        let mut json = menu();
        let row = group(&mut json, &[vec![0], vec![2]], "column").unwrap();
        assert_eq!(row, [0]);
        assert_eq!(
            order(&json),
            ["Box", "-Column", "--Shop", "--Bye", "-Row", "--buy", "--sell"]
        );
        assert_eq!(ungroup(&mut json, &row).unwrap(), [vec![0], vec![1]]);
        assert!(group(&mut json, &[vec![0], vec![2, 0]], "row").is_none(), "two parents");
    }

    #[test]
    fn a_pinned_thing_in_a_group_stays_pinned_with_it() {
        let mut json = menu();
        set(&mut json, &[0], "layout.pin", Some("top_right".into()));
        set(&mut json, &[0], "layout.offset", Some(json!([-8, 8])));
        let at = group(&mut json, &[vec![0]], "row").unwrap();
        assert_eq!(pin(node(&json, &at).unwrap()), Some("top_right"));
        assert!(node(&json, &[0, 0]).unwrap().get("layout").is_none());
    }

    #[test]
    fn names_stay_one_of_a_kind_and_come_from_what_is_said() {
        let json = menu();
        let mut copy = node(&json, &[1]).unwrap().clone();
        fresh_names(&json, &mut copy);
        assert_eq!(copy["children"][0]["name"], "buy_2");
        assert_eq!(free("buy_2", &["buy_2".into()]), "buy_3");
        assert_eq!(name_of_text("New Game!"), "new_game");
        assert_eq!(name_of_text("{coins} coins"), "coins");
    }

    #[test]
    fn a_setting_that_goes_leaves_nothing_behind() {
        let mut json = menu();
        set(&mut json, &[1, 0], "layout.width", Some(number(120.0)));
        assert_eq!(node(&json, &[1, 0]).unwrap()["layout"], json!({ "width": 120 }));
        set(&mut json, &[1, 0], "layout.width", None);
        assert_eq!(json, menu());
    }
}
