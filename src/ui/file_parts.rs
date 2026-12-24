//! Parts of UI files. A node of kind `part` is another file, and a `slot` in
//! that file is where the nodes go that the file around it gives. Here a file
//! with parts becomes one without: the names inside a part named `potion`
//! become `potion/..`, its values get what `set` says, and what `change` says
//! is put over its nodes. `file_tree` then makes nodes as of any other file.

use std::sync::Arc;

use serde_json::{Map, Value};

use super::file::{FileNode, Kind, LAYOUT_KEYS, NODE_KEYS, ReadFile, UiFile, bound_name, fits, near};
use super::file_tree::{UiFiles, file_beside};
use crate::locale::placeholders;

impl UiFiles {
    /// File `path` with its parts in place. `chain` are the files it is
    /// itself a part of, the outermost first.
    pub(super) fn whole(&mut self, path: &str, chain: &mut Vec<String>) -> Result<ReadFile, String> {
        let text = self.read(path).map_err(|e| e.to_string())?;
        let file = UiFile::parse(&text).map_err(|e| e.message().to_string())?;
        let mut read = ReadFile::of(&text, file.json());
        name_files(&mut read.root, path);
        chain.push(path.to_string());
        let root = std::mem::replace(&mut read.root, FileNode::new(Kind::Panel, "root".into()));
        let mut joining = Joining {
            files: self,
            chain,
            read,
            unnamed: 0,
        };
        let root = joining.node(root);
        let mut read = joining.read;
        chain.pop();
        read.root = root.unwrap_or_else(|| FileNode::new(Kind::Panel, "root".into()));
        read.find_focus();
        Ok(read)
    }

    /// File `path` for use as a part. Each file is read once, and its copies
    /// are made of the result.
    pub(super) fn part(&mut self, path: &str, chain: &mut Vec<String>) -> Result<Arc<ReadFile>, String> {
        if let Some(from) = chain.iter().position(|p| p == path) {
            let mut circle: Vec<&str> = chain[from..].iter().map(String::as_str).collect();
            circle.push(path);
            return Err(format!("it is a part of itself: {}", circle.join(" > ")));
        }
        if let Some(known) = self.parts.get(path) {
            return known.clone();
        }
        let mut read = self.whole(path, chain).map(Arc::new);
        let problems = match &read {
            Ok(read) => read.problems.clone(),
            Err(why) => vec![why.clone()],
        };
        self.say_problems(path, problems);
        match &read {
            Ok(read) => drop(self.right.insert(path.to_string(), read.clone())),
            // Saved with a comma missing: what was there stays.
            Err(_) => {
                if let Some(was) = self.right.get(path) {
                    read = Ok(was.clone());
                }
            }
        }
        self.parts.insert(path.to_string(), read.clone());
        read
    }

    /// Forgets what is known of file `path` and of those it is in.
    pub(super) fn forget_part(&mut self, path: &str) {
        self.parts
            .retain(|name, read| name != path && !read.as_ref().is_ok_and(|r| r.uses.iter().any(|u| u == path)));
    }
}

/// Gives the files a node names their name from the assets folder: a part's
/// `./card.png` is beside the part, wherever it is used.
fn name_files(node: &mut FileNode, path: &str) {
    fn beside(keys: &mut Map<String, Value>, path: &str) {
        for (key, value) in keys {
            match value {
                Value::String(name)
                    if matches!(key.as_str(), "texture" | "font" | "sound" | "file" | "row")
                        && name.starts_with('.') =>
                {
                    *name = file_beside(path, name);
                }
                _ => {}
            }
        }
    }
    beside(&mut node.keys, path);
    if let Some(Value::Object(changes)) = node.keys.get_mut("change") {
        for change in changes.values_mut() {
            if let Value::Object(keys) = change {
                beside(keys, path);
            }
        }
    }
    if let Some(Value::Object(set)) = node.keys.get_mut("set") {
        for value in set.values_mut() {
            if let Value::String(name) = value
                && (name.starts_with("./") || name.starts_with("../"))
            {
                *name = file_beside(path, name);
            }
        }
    }
    for child in &mut node.children {
        name_files(child, path);
    }
}

/// A file whose parts are being put in place.
struct Joining<'a> {
    files: &'a mut UiFiles,
    chain: &'a mut Vec<String>,
    read: ReadFile,
    /// How many of its parts had no name so far.
    unnamed: usize,
}

impl Joining<'_> {
    fn say(&mut self, node: &FileNode, what: String) {
        self.read
            .problems
            .push(format!("line {}: {}: {what}", node.line, node.place));
    }

    fn node(&mut self, mut node: FileNode) -> Option<FileNode> {
        let children = std::mem::take(&mut node.children);
        node.children = children.into_iter().filter_map(|child| self.node(child)).collect();
        match node.kind {
            Kind::Part => self.part(node),
            Kind::List => {
                self.row(&mut node);
                Some(node)
            }
            _ => Some(node),
        }
    }

    /// The file a node names; it is read again when that changes.
    fn file(&mut self, node: &FileNode, key: &str) -> Option<(String, Result<Arc<ReadFile>, String>)> {
        let path = node.text(key)?.to_string();
        let read = self.files.part(&path, self.chain);
        let more = read.iter().flat_map(|r| r.uses.iter()).chain([&path]);
        for path in more {
            if !self.read.uses.contains(path) {
                self.read.uses.push(path.clone());
            }
        }
        if let Err(why) = &read {
            self.say(node, format!("\"{path}\": {why}"));
        }
        Some((path, read))
    }

    /// The rows of a list are as high as the file that draws them says.
    fn row(&mut self, node: &mut FileNode) {
        let Some((_, read)) = self.file(node, "row") else {
            return;
        };
        let Ok(read) = read else {
            node.keys.remove("row");
            return;
        };
        let number = |key: &str| read.root.layout.get(key).and_then(Value::as_f64);
        if !node.keys.contains_key("row_height")
            && let Some(height) = number("height").or(number("min_height"))
        {
            let [_, top, _, bottom] = read.root.layout.get("margin").map_or([0.0; 4], super::file_tree::sides);
            let high = height + f64::from(top) + f64::from(bottom);
            node.keys.insert("row_height".into(), high.into());
        }
    }

    fn part(&mut self, node: FileNode) -> Option<FileNode> {
        let name = node.text("name").unwrap_or_default().to_string();
        let (path, read) = self.file(&node, "file")?;
        let Ok(inner) = read else {
            // Something to see while the game is made, and nothing in one
            // that players have.
            return cfg!(debug_assertions).then(|| missing(node, &path));
        };
        let named = !name.is_empty();
        let prefix = if named {
            format!("{name}/")
        } else {
            self.unnamed += 1;
            format!("#{}/", self.unnamed)
        };
        let none = Map::new();
        let object = |key: &str| node.keys.get(key).and_then(Value::as_object).unwrap_or(&none);
        let (set, change) = (object("set"), object("change"));
        self.unknown_values(&node, set, &inner, &path);
        let names = Names {
            prefix: &prefix,
            named,
            set,
            given: &inner.given,
        };
        for (local, value) in set {
            if !names.is_template(value) {
                self.read.given.push((format!("{prefix}{local}"), value.clone()));
            }
        }
        for (local, value) in &inner.given {
            if !set.contains_key(local) {
                self.read.given.push((format!("{prefix}{local}"), value.clone()));
            }
        }
        let mut root = inner.root.clone();
        names.put_in(&mut root, &node.place);
        for (target, keys) in change {
            self.change(&node, &mut root, &path, &prefix, target, keys);
        }
        // What is said where the part stands.
        for (key, value) in &node.layout {
            match fits(LAYOUT_KEYS, root.kind, key, value) {
                Ok(()) => {
                    root.layout.insert(key.clone(), value.clone());
                }
                Err(what) => self.say(&node, format!("layout: {what}")),
            }
        }
        if let Some(shown) = node.keys.get("shown") {
            root.keys.insert("shown".into(), shown.clone());
        }
        if named {
            root.keys.insert("name".into(), name.into());
        }
        root.place = node.place.clone();
        root.line = node.line;
        root.at.clone_from(&node.at);
        let given = !node.children.is_empty();
        let mut children = Some(node.children.clone());
        fill_slot(&mut root, &mut children);
        if given && children.is_some() {
            self.say(
                &node,
                format!("\"{path}\" has no \"slot\" for \"children\": they are left out"),
            );
        }
        Some(root)
    }

    /// Tells what `set` gives that the part never shows.
    fn unknown_values(&mut self, node: &FileNode, set: &Map<String, Value>, inner: &ReadFile, path: &str) {
        let mut shown: Vec<String> = inner.given.iter().map(|g| g.0.clone()).collect();
        let mut tables = false;
        inner.root.each(&mut |n| {
            n.values(&mut |name| shown.push(name.to_string()));
            tables |= n.keys.contains_key("text_key");
        });
        // A text of the string tables can have any.
        if tables {
            return;
        }
        let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
        for name in set.keys().filter(|n| !shown.contains(&n.as_str())) {
            let hint = near(name, &shown);
            self.say(node, format!("\"set\": \"{path}\" shows no value \"{name}\"{hint}"));
        }
    }

    /// Puts what `change` says of node `target` over it.
    fn change(&mut self, node: &FileNode, root: &mut FileNode, path: &str, prefix: &str, target: &str, keys: &Value) {
        let whole = format!("{prefix}{target}");
        let Some(found) = find(root, &whole) else {
            let mut names = Vec::new();
            root.each(&mut |n| names.extend(n.text("name").and_then(|n| n.strip_prefix(prefix)).map(String::from)));
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let hint = near(target, &names);
            self.say(
                node,
                format!("\"change\": no node in \"{path}\" is named \"{target}\"{hint}"),
            );
            return;
        };
        for (key, value) in keys.as_object().into_iter().flatten() {
            if matches!(key.as_str(), "kind" | "name" | "children" | "file" | "row") {
                self.say(
                    node,
                    format!("\"change\": {target}: \"{key}\" can't be changed from outside"),
                );
                continue;
            }
            if value.is_null() {
                found.keys.remove(key);
                continue;
            }
            if let Err(what) = fits(NODE_KEYS, found.kind, key, value) {
                self.say(node, format!("\"change\": {target}: {what}"));
                continue;
            }
            match (key.as_str(), value) {
                ("layout", Value::Object(layout)) => {
                    for (key, value) in layout {
                        if value.is_null() {
                            found.layout.remove(key);
                        } else if let Err(what) = fits(LAYOUT_KEYS, found.kind, key, value) {
                            self.say(node, format!("\"change\": {target} > layout: {what}"));
                        } else {
                            found.layout.insert(key.clone(), value.clone());
                        }
                    }
                    continue;
                }
                ("text", _) => drop(found.keys.remove("text_key")),
                ("text_key", _) => {
                    // Its values are those of the file that says it.
                    found.keys.remove("text");
                    (found.prefix, found.args) = (String::new(), Vec::new());
                }
                _ => {}
            }
            found.keys.insert(key.clone(), value.clone());
        }
    }
}

/// What the names inside a part are in the file around it.
struct Names<'a> {
    prefix: &'a str,
    named: bool,
    set: &'a Map<String, Value>,
    /// What the parts of the part were given, by the part's own names.
    given: &'a [(String, Value)],
}

impl Names<'_> {
    /// Whether `set` gives a text with values of the outer file in it, or one
    /// of these alone.
    fn is_template(&self, value: &Value) -> bool {
        value.as_str().is_some_and(|text| text.contains(['{', '}']))
    }

    /// What stands in a text for the part's value `local`, without its
    /// format: `{name}`, or a text around some.
    fn source(&self, local: &str) -> String {
        match self.set.get(local) {
            Some(Value::String(text)) if text.contains(['{', '}']) => text.clone(),
            Some(_) => format!("{{{}{local}}}", self.prefix),
            None if self.named || self.given.iter().any(|g| g.0 == local) => format!("{{{}{local}}}", self.prefix),
            None => format!("{{{local}}}"),
        }
    }

    /// `text` with the outer names in its places.
    fn text(&self, text: &str) -> String {
        let mut names = Vec::new();
        placeholders(text, &mut names);
        if names.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len() + 16);
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            let (before, after) = rest.split_at(open);
            out.push_str(before);
            if let Some(after) = after.strip_prefix("{{") {
                out.push_str("{{");
                rest = after;
                continue;
            }
            let Some(close) = after.find('}') else {
                rest = after;
                break;
            };
            let inside = &after[1..close];
            let (name, format) = inside.split_at(inside.find(':').unwrap_or(inside.len()));
            let source = self.source(name);
            match bound_name(&source) {
                Some(name) => {
                    out.push('{');
                    out.push_str(name);
                    out.push_str(format);
                    out.push('}');
                }
                None => out.push_str(&source),
            }
            rest = &after[close + 1..];
        }
        out.push_str(rest);
        out
    }

    /// Gives the names in `node` and what is in it their place in the outer
    /// file. `place` is how messages call the part.
    fn put_in(&self, node: &mut FileNode, place: &str) {
        node.at = None;
        node.place = match node.place.strip_prefix("root") {
            Some(rest) => format!("{place}{rest}"),
            None => format!("{place} > {}", node.place),
        };
        if node.keys.contains_key("text_key") {
            for (_, source) in &mut node.args {
                *source = self.text(source);
            }
            let given = self.given.iter().map(|g| &g.0);
            for local in self.set.keys().chain(given) {
                if let Some(short) = local.strip_prefix(node.prefix.as_str())
                    && !node.args.iter().any(|a| a.0 == short)
                {
                    node.args.push((short.to_string(), self.source(local)));
                }
            }
            if self.named {
                node.prefix.insert_str(0, self.prefix);
            }
        }
        let mut wrong = Vec::new();
        for (key, value) in &mut node.keys {
            if let ("neighbors", Value::Object(ways)) = (key.as_str(), &mut *value) {
                for name in ways.values_mut() {
                    if let Value::String(name) = name {
                        name.insert_str(0, self.prefix);
                    }
                }
            }
            let Value::String(text) = value else { continue };
            match key.as_str() {
                "text" => *text = self.text(text),
                "name" => text.insert_str(0, self.prefix),
                "action" if self.named => text.insert_str(0, self.prefix),
                key => {
                    let bound = NODE_KEYS.iter().any(|k| k.name == key && k.bound);
                    let Some(name) = bound_name(text).filter(|_| bound) else {
                        continue;
                    };
                    let source = self.source(name);
                    if bound_name(&source).is_some() {
                        *text = source;
                    } else {
                        // A text around a value is no colour and no number.
                        wrong.push(key.to_string());
                    }
                }
            }
        }
        for key in wrong {
            node.keys.remove(&key);
        }
        for child in &mut node.children {
            self.put_in(child, place);
        }
    }
}

/// The node with this name in `root`.
fn find<'a>(root: &'a mut FileNode, name: &str) -> Option<&'a mut FileNode> {
    if root.text("name") == Some(name) {
        return Some(root);
    }
    root.children.iter_mut().find_map(|child| find(child, name))
}

/// Puts `children` where `node` has a slot, or what the slot has itself if
/// there are none. Takes them once it found one.
pub(super) fn fill_slot(node: &mut FileNode, children: &mut Option<Vec<FileNode>>) {
    let mut at = 0;
    while at < node.children.len() && children.is_some() {
        if node.children[at].kind != Kind::Slot {
            fill_slot(&mut node.children[at], children);
            at += 1;
            continue;
        }
        let slot = node.children.remove(at);
        let given = children.take().unwrap_or_default();
        let put = if given.is_empty() { slot.children } else { given };
        node.children.splice(at..at, put);
    }
}

/// Stands for a part that can't be read.
fn missing(node: FileNode, path: &str) -> FileNode {
    let mut label = FileNode::new(Kind::Label, format!("{} > child 1", node.place));
    let text = path.replace('{', "{{").replace('}', "}}");
    label.keys.insert("text".into(), text.into());
    label.keys.insert("color".into(), "text".into());
    let mut root = FileNode::new(Kind::Panel, node.place.clone());
    root.line = node.line;
    root.layout = node.layout;
    root.keys.insert("border".into(), "accent".into());
    for key in ["name", "shown"] {
        if let Some(value) = node.keys.get(key) {
            root.keys.insert(key.into(), value.clone());
        }
    }
    root.children.push(label);
    root
}
