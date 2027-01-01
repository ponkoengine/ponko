//! The fonts that come with the engine, for characters that the text's font and
//! its fallback chain lack: hearts, stars, arrows. They are read when the first
//! such character comes up.

use super::{Font, Text};

/// Hearts, stars, suits, swords and the like. 324 KB: a build for the web has
/// it only with the feature `symbol-font`.
#[cfg(any(not(target_arch = "wasm32"), feature = "symbol-font"))]
const SYMBOLS: &[u8] = epaint_default_fonts::EMOJI_ICON;
/// Arrows and shapes, and letters of many languages.
const ARROWS: &[u8] = epaint_default_fonts::HACK_REGULAR;

#[derive(Default)]
pub(super) struct OwnFonts {
    /// Those with symbols, once they were needed.
    symbols: Option<Vec<Font>>,
    /// The characters no font has that were told.
    told: Vec<char>,
}

impl OwnFonts {
    /// How many fonts are loaded that nobody asked for.
    pub fn loaded(&self) -> usize {
        self.symbols.as_ref().map_or(0, Vec::len)
    }
}

/// Characters that only say how others are drawn (joiners, variation
/// selectors, direction marks): no font needs a glyph for them.
pub(super) fn is_unseen(c: char) -> bool {
    matches!(c, '\u{34F}' | '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2069}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E0FFF}')
}

impl Text {
    /// The engine's font number `i` to try for text that no other font has
    /// whole.
    pub(super) fn own_font(&mut self, i: usize) -> Option<Font> {
        let Some(i) = i.checked_sub(1) else {
            return Some(Font::DEFAULT);
        };
        if self.own.symbols.is_none() {
            // Nothing that was measured before had such a character.
            let revision = self.revision;
            let fonts = [
                #[cfg(any(not(target_arch = "wasm32"), feature = "symbol-font"))]
                SYMBOLS,
                ARROWS,
            ];
            let fonts = fonts.into_iter().filter_map(|bytes| self.add_own_font(bytes).ok());
            self.own.symbols = Some(fonts.collect());
            self.revision = revision;
        }
        self.own.symbols.as_ref()?.get(i).copied()
    }

    /// The engine's own font that has `c`. Warns once of a character that no
    /// font has.
    pub(super) fn own_font_for(&mut self, c: char) -> Option<Font> {
        if c.is_control() || c.is_whitespace() || is_unseen(c) {
            return None;
        }
        // What these mean every font says for itself.
        let private = matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..);
        let mut found = None;
        let mut i = 0;
        while !private && let Some(font) = self.own_font(i) {
            if self.font(font).has_glyph(c) {
                found = Some(font);
                // A letter looks best beside others of its kind.
                if !(c.is_alphanumeric() && i == 1) {
                    break;
                }
            }
            i += 1;
        }
        if found.is_none() && self.own.told.len() < 256 && !self.own.told.contains(&c) {
            self.own.told.push(c);
            let more = if cfg!(all(target_arch = "wasm32", not(feature = "symbol-font"))) {
                ", or try the feature `symbol-font`"
            } else {
                ""
            };
            ponko_base::say!(
                Warn,
                "no font has '{c}' (U+{:04X}), so it is drawn as a box: add one with `set_font_fallbacks`{more}",
                u32::from(c)
            );
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_font_has_hearts_and_arrows() {
        let mut t = Text::new();
        for c in "♥★☆←→↑↓▶▼●○■♦♪⚙☠⚔".chars() {
            let font = t.font_for(Font::DEFAULT, c);
            assert!(font != Font::DEFAULT && t.font(font).has_glyph(c), "{c}");
        }
        assert_eq!(t.font_for(Font::DEFAULT, 'a'), Font::DEFAULT);
        // Nobody has to know of them.
        assert_eq!(t.loaded_fonts(), 0);
        assert!(t.fallbacks(Font::DEFAULT).is_empty());
    }

    #[test]
    fn a_character_no_font_has_is_said_once() {
        let mut t = Text::new();
        for _ in 0..3 {
            t.layout("\u{1F9FF} and \u{1F9FF}\u{FE0F}", Font::DEFAULT, 16.0, false);
        }
        let said = ponko_base::messages::all();
        let said: Vec<_> = said.iter().filter(|m| m.text.contains("U+1F9FF")).collect();
        assert_eq!(said.len(), 1);
        assert!(said[0].text.contains("set_font_fallbacks"), "{}", said[0].text);
    }
}
