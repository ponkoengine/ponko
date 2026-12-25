//! Retained UI nodes whose text comes from the string tables
//! ([`crate::locale`]): they show the current language's text and font, and
//! follow when the language or a table changes.

use super::retained::*;
use crate::locale::{Arg, Strings};
use crate::text::Font;

/// A node's string table key, its arguments, and the font it had before.
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub struct TextKey {
    key: String,
    args: Vec<(String, Arg)>,
    /// The node's font when the key was set: used by a language with no font.
    own_font: Font,
    /// An argument changed since its text was made.
    pub(super) stale: bool,
}

/// Which tables the keyed nodes show.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct UiLocaleState {
    /// The [`Strings::revision`] last applied; 0: none yet.
    revision: u64,
    /// The nodes given a key or an argument since then: those whose key is
    /// stale, once each.
    pub(super) due: Vec<UiId>,
    /// Something else was made since that has words of its own.
    pub(super) dirty: bool,
    /// How the language writes numbers and which way it runs: a chart's
    /// axes and a table's columns follow it.
    #[doc(hidden)]
    pub numbers: crate::locale::NumberStyle,
}

impl Node {
    /// Sets the text as `set_text` does, keeping the key.
    pub(super) fn put_text(&mut self, text: &str) {
        self.text.clear();
        if self.widget == UiWidget::TextInput {
            self.text.extend(text.chars().filter(|c| !c.is_control()));
        } else {
            self.text.push_str(text);
        }
        if let Some(rich) = self.rich.as_deref_mut() {
            rich.parsed = 0;
        }
        self.caret = self.text.len();
        self.anchor = self.caret;
    }
}

impl Ui {
    /// Makes the node's text the string table key `key`, with `args` for its
    /// placeholders (`count` picks a plural form; see [`Strings::format`]).
    /// The engine fills in the current language's text before the next
    /// frame's layout, and again whenever the language or a table changes;
    /// until then it shows the key. The node is drawn with the language's
    /// font if it has one ([`Strings::font`]), else with the font it has now.
    /// [`Ui::set_text`] replaces the key with plain text.
    ///
    /// ```
    /// use ponko::locale::{Arg, StringTable, Strings};
    /// use ponko::ui::{Ui, UiLayout, UiWidget};
    ///
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"lives": "Lives: {count}"}}"#).unwrap());
    /// strings.insert(StringTable::from_json(r#"{"language": "it", "strings": {"lives": "Vite: {count}"}}"#).unwrap());
    ///
    /// let mut ui = Ui::default();
    /// let label = ui.add(UiWidget::Label, UiLayout::auto());
    /// ui.set_text_key(label, "lives", &[("count", Arg::from(3))]);
    /// ui.localize(&strings); // the engine does this every frame
    /// assert_eq!(ui.text(label), Some("Lives: 3"));
    ///
    /// strings.set_language("it");
    /// ui.localize(&strings);
    /// assert_eq!(ui.text(label), Some("Vite: 3"));
    /// ```
    pub fn set_text_key(&mut self, id: UiId, key: &str, args: &[(&str, Arg)]) {
        // The same key again, as a system may say it in every frame.
        let same = |old: &TextKey| {
            let mut args = args.iter().map(|(name, arg)| (*name, arg));
            old.key == key && old.args.len() == args.len() && old.args.iter().all(|(n, a)| args.next() == Some((n, a)))
        };
        if self.node(id).and_then(|n| n.key.as_deref()).is_some_and(same) {
            return;
        }
        let Some(n) = self.node_mut(id) else { return };
        let own_font = match &n.key {
            Some(old) => old.own_font,
            None => n.paint.font,
        };
        let listed = n.key.as_ref().is_some_and(|key| key.stale);
        if n.key.is_none() {
            n.put_text(key);
        }
        n.key = Some(Box::new(TextKey {
            key: key.to_string(),
            args: args.iter().map(|(name, arg)| (name.to_string(), arg.clone())).collect(),
            own_font,
            stale: true,
        }));
        if !listed {
            self.locale.due.push(id);
        }
        self.parse_rich_node(id);
    }

    /// Changes one argument of the node's string table key, or adds it.
    pub(super) fn set_text_arg(&mut self, id: UiId, name: &str, arg: &Arg) {
        let known = |key: &TextKey| key.args.iter().any(|(n, old)| n == name && old == arg);
        if self.node(id).and_then(|n| n.key.as_deref()).is_some_and(known) {
            return;
        }
        let Some(key) = self.node_mut(id).and_then(|n| n.key.as_deref_mut()) else {
            return;
        };
        match key.args.iter_mut().find(|(n, _)| n == name) {
            Some((_, old)) => old.clone_from(arg),
            None => key.args.push((name.to_string(), arg.clone())),
        }
        // One still stale is listed.
        if !std::mem::replace(&mut key.stale, true) {
            self.locale.due.push(id);
        }
    }

    /// The string table key the node's text comes from, if it has one.
    ///
    /// ```
    /// use ponko::ui::{Ui, UiLayout, UiWidget};
    /// let mut ui = Ui::default();
    /// let label = ui.add(UiWidget::Label, UiLayout::auto());
    /// ui.set_text_key(label, "menu.play", &[]);
    /// assert_eq!(ui.text_key(label), Some("menu.play"));
    /// ui.set_text(label, "Play");
    /// assert_eq!(ui.text_key(label), None);
    /// ```
    #[must_use]
    pub fn text_key(&self, id: UiId) -> Option<&str> {
        Some(self.node(id)?.key.as_ref()?.key.as_str())
    }

    /// Gives every node that holds a key ([`Ui::set_text_key`]) its text and
    /// font in `strings`' current language. Does nothing when neither the
    /// tables nor the keys changed since the last call, so it is cheap to
    /// call every frame. The engine calls it for `ctx.ui` before each frame
    /// when the world has a [`Strings`] resource; a host that drives a `Ui`
    /// itself (a test, a `d3::UiPanel`'s tree) calls it.
    pub fn localize(&mut self, strings: &Strings) {
        self.file_values_in(strings);
        let mut text = String::new();
        // A key or an argument that changed: only its node.
        for i in 0..self.locale.due.len() {
            let id = self.locale.due[i];
            if self.node(id).is_some() {
                self.localize_node(id.slot(), strings, true, &mut text);
                self.parse_rich_node(id);
            }
        }
        self.locale.due.clear();
        if !self.locale.dirty && self.locale.revision == strings.revision() {
            return;
        }
        self.locale.dirty = false;
        // With the same tables only what got a new key or argument changes.
        let all = self.locale.revision != strings.revision();
        self.locale.revision = strings.revision();
        let numbers = strings.number_style();
        if self.locale.numbers != numbers {
            self.locale.numbers = numbers;
            self.numbers_changed();
        }
        for slot in 0..self.nodes.len() {
            self.localize_node(slot, strings, all, &mut text);
        }
        // The widgets' own words: window buttons, picker fields.
        self.localize_windows(strings);
        self.localize_pickers(strings);
        self.localize_files(strings, all);
        self.parse_rich();
    }

    /// Fills in the text of the node in `slot`, if its key changed or `all`
    /// do. `text` is scratch space.
    fn localize_node(&mut self, slot: usize, strings: &Strings, all: bool, text: &mut String) {
        let stale = |n: &Node| n.key.as_ref().is_some_and(|key| all || key.stale) || n.has_placeholder_key();
        if !self.nodes[slot].as_ref().is_some_and(stale) {
            return;
        }
        let Some(n) = self.nodes.get_mut(slot) else { return };
        n.localize_placeholder(strings);
        let Some(mut key) = n.key.take_if(|key| all || key.stale) else {
            return;
        };
        key.stale = false;
        // Rich text's text arguments are escaped: they show as they are.
        let rich = n.rich.is_some();
        let args: Vec<(&str, Arg)> = key
            .args
            .iter()
            .map(|(name, arg)| {
                let arg = match arg {
                    Arg::Text(t) if rich && t.contains('[') => {
                        let mut escaped = String::with_capacity(t.len() + 2);
                        super::rich::escape_into(t, &mut escaped);
                        Arg::Text(escaped)
                    }
                    arg => arg.clone(),
                };
                (name.as_str(), arg)
            })
            .collect();
        strings.format_into(&key.key, &args, text);
        drop(args);
        n.paint.font = strings.font().unwrap_or(key.own_font);
        if n.text != *text {
            n.put_text(text);
        }
        n.key = Some(key);
    }
}
