//! What a text field shows while it is empty, and how much it takes.
#![deny(missing_docs)]

use super::retained::*;
use crate::locale::Strings;

impl Ui {
    /// The words an empty text field shows, fainter than what is typed: what
    /// to write in it ("Your name"). They go when the player types, are never
    /// part of [`Ui::text`], and are the field's name for a screen reader
    /// unless it has one of its own. An empty text takes them away.
    ///
    /// A [key-binding field](Ui::key_binding) shows them while it waits for a
    /// key, instead of "Press a key".
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let name = ui.text_input(root).placeholder("Your name").id();
    /// assert_eq!(ui.placeholder(name), "Your name");
    /// assert_eq!(ui.text(name), Some(""));
    /// ```
    pub fn set_placeholder(&mut self, id: UiId, text: impl AsRef<str>) {
        if let Some(e) = self.extra_mut(id) {
            e.placeholder.clear();
            e.placeholder.push_str(text.as_ref());
            e.placeholder_key = None;
        }
    }

    /// The same from the string tables: `key`'s text in the current language
    /// ([`Ui::set_text_key`]).
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// use ponko::ui::Ui;
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "it", "strings": {"name": "Il tuo nome"}}"#).unwrap());
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let name = ui.text_input(root).id();
    /// ui.set_placeholder_key(name, "name");
    /// ui.localize(&strings); // the engine does this every frame
    /// assert_eq!(ui.placeholder(name), "Il tuo nome");
    /// ```
    pub fn set_placeholder_key(&mut self, id: UiId, key: &str) {
        self.set_placeholder(id, key);
        if let Some(e) = self.extra_mut(id) {
            e.placeholder_key = Some(key.into());
            self.locale.dirty = true;
        }
    }

    /// What the text field shows while it is empty; empty for none.
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let name = ui.text_input(root).id();
    /// assert_eq!(ui.placeholder(name), "");
    /// ```
    #[must_use]
    pub fn placeholder(&self, id: UiId) -> &str {
        self.extra(id).map_or("", |e| e.placeholder.as_str())
    }

    /// The most characters the player can have in the text field: typing and
    /// pasting stop there. `None` for no limit, the default. Text set from
    /// code ([`Ui::set_text`]) is not cut.
    ///
    /// It counts `char`s: letters, digits and signs, an accented letter as
    /// one; an emoji made of several counts as several.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let code = ui.text_input(root).max_length(4).id();
    /// ui.push_modeless(root);
    /// ui.set_focus(code);
    /// ui.frame(vec2(800.0, 600.0), &UiInput { text: "ABCDEF".into(), ..Default::default() });
    /// assert_eq!(ui.text(code), Some("ABCD"));
    /// ```
    pub fn set_max_length(&mut self, id: UiId, characters: Option<usize>) {
        if let Some(e) = self.extra_mut(id) {
            e.max_length = characters;
        }
    }

    /// The most characters the player can have in the text field
    /// ([`Ui::set_max_length`]).
    /// ```
    /// use ponko::ui::Ui;
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let code = ui.text_input(root).max_length(4).id();
    /// assert_eq!(ui.max_length(code), Some(4));
    /// ```
    #[must_use]
    pub fn max_length(&self, id: UiId) -> Option<usize> {
        self.extra(id)?.max_length
    }
}

impl Node {
    /// How many more characters the player can put into it.
    pub(super) fn text_room(&self) -> usize {
        self.extra
            .as_deref()
            .and_then(|e| e.max_length)
            .map_or(usize::MAX, |most| most.saturating_sub(self.text.chars().count()))
    }

    /// What it shows instead of its text: a text field's placeholder while
    /// nothing is typed or composed.
    #[doc(hidden)]
    pub fn shown_placeholder(&self) -> Option<&str> {
        let empty = self.widget == UiWidget::TextInput && self.text.is_empty() && self.preedit.is_empty();
        let words = self.extra.as_deref().map(|e| e.placeholder.as_str())?;
        (empty && !words.is_empty()).then_some(words)
    }

    /// Whether its placeholder comes from the string tables.
    pub(super) fn has_placeholder_key(&self) -> bool {
        self.extra.as_deref().is_some_and(|e| e.placeholder_key.is_some())
    }

    /// Its placeholder in the current language.
    pub(super) fn localize_placeholder(&mut self, strings: &Strings) {
        if let Some(e) = self.extra.as_deref_mut()
            && let Some(key) = e.placeholder_key.as_deref()
        {
            strings.format_into(key, &[], &mut e.placeholder);
        }
    }
}
