//! What a player would stumble over on an open screen: text that is cut,
//! things under a phone's camera, letters too small to read, buttons that a
//! controller doesn't reach or a finger doesn't hit. For tests and editors.

use std::collections::{HashSet, VecDeque};

use glam::Vec2;

use super::retained::{Node, UiWidget, intersect};
use super::widgets_draw::natural_size;
use super::{Ui, UiDirection, UiId};
use crate::camera::Rect;

/// What [`Ui::check`] calls each flaw, in the order of [`UiFlawKind`].
pub(super) const WORDS: &[&str] = &[
    "cut",
    "outside",
    "covered",
    "letters",
    "unreachable",
    "target",
    "action",
];
/// How much of a font's size a capital letter is high.
const CAPITAL: f32 = 0.7;
/// Less than this nobody sees.
const NOTHING: f32 = 1.5;

/// What is wrong with a node ([`UiFlaw`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UiFlawKind {
    /// Its text has no room: some of it is cut or lies over something else.
    Cut,
    /// It sticks out of the box it is in, or out of the window.
    Outside,
    /// It is where a phone's camera or rounded corner, or a television's
    /// edge, may cover it: out of the [safe area](Ui::set_safe_area).
    Covered,
    /// Its letters are too small to read.
    Letters,
    /// The arrow keys and a controller don't get to it.
    Unreachable,
    /// It is too small for a finger.
    Target,
    /// Its text shows the buttons of an action that the game doesn't have.
    Action,
}

impl UiFlawKind {
    /// What a UI file calls it, to say that it is meant to be so:
    /// `"fine": ["letters"]`.
    #[must_use]
    pub const fn word(self) -> &'static str {
        WORDS[self as usize]
    }
}

/// Something that [`Ui::check`] found.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct UiFlaw {
    /// The node.
    pub id: UiId,
    /// What is wrong with it.
    pub kind: UiFlawKind,
    /// The same for people: `"Sell all" is 24 too wide for its box`.
    pub what: String,
}

/// What a screen has to hold to ([`Ui::check`]). The default is a desk, a
/// television or a handheld with a controller; [`touch`](Self::touch) is a
/// phone or a tablet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiLimits {
    /// How high a capital letter is at least, in points. The Steam Deck
    /// wants 9.
    pub letters: f32,
    /// How large what is pressed is at least, in points; 0 for a mouse.
    pub target: f32,
    /// Whether everything has to be reached with the arrow keys and a
    /// controller.
    pub controller: bool,
}

impl Default for UiLimits {
    fn default() -> Self {
        Self {
            letters: 9.0,
            target: 0.0,
            controller: true,
        }
    }
}

impl UiLimits {
    /// For fingers: controls of 44 points, letters of 7.
    /// ```
    /// assert_eq!(ponko::ui::UiLimits::touch().target, 44.0);
    /// ```
    #[must_use]
    pub const fn touch() -> Self {
        Self {
            letters: 7.0,
            target: 44.0,
            controller: false,
        }
    }

    /// Lets letters be this small.
    #[must_use]
    pub const fn with_letters(mut self, high: f32) -> Self {
        self.letters = high;
        self
    }
}

impl Ui {
    /// What a player would stumble over in `screen`, as it was laid out last:
    /// text without room, things outside the window or the safe area, letters
    /// that are too small, and what a controller doesn't reach. Works without
    /// a window, so a test can hold a menu to it on every screen it is for.
    ///
    /// What is meant to be so is said in the UI file: `"fine": ["letters"]`
    /// on the node, or on a box for all that is in it.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiFlawKind, UiInput, UiLayout, UiLimits};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// ui.button(root, "A long word").layout(UiLayout::fixed(40.0, 32.0));
    /// ui.push_modeless(root);
    /// ui.frame(vec2(1280.0, 800.0), &UiInput::default());
    /// let flaws = ui.check(root, &UiLimits::default());
    /// assert_eq!(flaws[0].kind, UiFlawKind::Cut);
    /// ```
    #[must_use]
    pub fn check(&self, screen: UiId, limits: &UiLimits) -> Vec<UiFlaw> {
        let mut flaws = Vec::new();
        let reached = limits.controller.then(|| self.reached(screen));
        // The engine's keyboard makes its keys as large as the window allows.
        let keyboard = self.node(screen).is_some_and(|n| n.name.starts_with("ui.keyboard"));
        // Moved up for a keyboard, it is not where it stands otherwise.
        let lifted = self.typing.lifted.is_some_and(|(root, _)| root == screen);
        for &id in &self.visible {
            let Some(n) = self.node(id).filter(|_| self.is_inside(id, screen)) else {
                continue;
            };
            // Scrolled away: it is seen another time.
            if intersect(n.rect, n.clip).size().min_element() <= 0.0 && self.scrolls_away(id) {
                continue;
            }
            let control = self.takes_focus(n) && !matches!(n.widget, UiWidget::Scroll | UiWidget::List);
            let says = !n.text.is_empty();
            let mut found = |kind: UiFlawKind, what: String| {
                if !self.is_fine(id, kind) {
                    let what = format!("{} {what}", self.called(n));
                    flaws.push(UiFlaw { id, kind, what });
                }
            };
            let cut = if says { self.text_over(n) } else { None };
            if let Some(over) = cut {
                found(UiFlawKind::Cut, format!("is {} for its place", too(over)));
            }
            if (says || control) && !lifted {
                let window = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
                if let Some(over) = self.sticks_out(id, n.rect).filter(|_| cut.is_none()) {
                    found(UiFlawKind::Outside, format!("sticks {} out of its box", points(over)));
                } else if let Some(over) = beyond(n.rect, window) {
                    found(
                        UiFlawKind::Outside,
                        format!("sticks {} out of the window", points(over)),
                    );
                } else if !self.bleeds(id)
                    && let Some(over) = self.safe_area.and_then(|safe| beyond(n.rect, safe))
                {
                    let what = format!("is {} where the device may cover it", points(over));
                    found(UiFlawKind::Covered, what);
                }
            }
            let high = self.letter_size(n) * CAPITAL * self.scale;
            if says && high < limits.letters - 0.05 {
                let what = format!("has letters {high:.1} high, {} are needed", short(limits.letters));
                found(UiFlawKind::Letters, what);
            }
            if n.rich.is_some()
                && let Some((name, near)) = self.wrong_action(&n.text)
            {
                let what = format!("asks for an action that isn't there: \"{name}\"{near}");
                found(UiFlawKind::Action, what);
            }
            let size = n.rect.size();
            if control && !keyboard && n.widget != UiWidget::Splitter && size.min_element() < limits.target - NOTHING {
                let [w, h] = [size.x, size.y].map(short);
                let what = format!("is {w} \u{d7} {h}, a finger needs {}", short(limits.target));
                found(UiFlawKind::Target, what);
            }
            if let Some(reached) = &reached
                && self.focusable(id)
                && !reached.contains(&id)
            {
                found(
                    UiFlawKind::Unreachable,
                    "can't be reached with a controller".to_string(),
                );
            }
        }
        flaws
    }

    /// All controls of `screen` that the arrows lead to from where the focus
    /// starts.
    fn reached(&self, screen: UiId) -> HashSet<UiId> {
        let first = self.first_focus(screen);
        let mut reached: HashSet<UiId> = first.into_iter().collect();
        let mut next: VecDeque<UiId> = first.into_iter().collect();
        while let Some(id) = next.pop_front() {
            for way in [
                UiDirection::Up,
                UiDirection::Down,
                UiDirection::Left,
                UiDirection::Right,
            ] {
                if let Some(to) = self.focus_after(id, way).filter(|&to| reached.insert(to)) {
                    next.push_back(to);
                }
            }
        }
        reached
    }

    /// What has the focus when `screen` opens: the one that says so, else the
    /// first that can.
    #[must_use]
    pub fn first_focus(&self, screen: UiId) -> Option<UiId> {
        let mut all = self.focus_order(screen);
        let says = |id: &UiId| self.node(*id).is_some_and(|n| n.initial_focus);
        all.find(says).or_else(|| self.focus_order(screen).next())
    }

    /// How much more room the text of `n` needs than it has.
    fn text_over(&self, n: &Node) -> Option<Vec2> {
        // It scrolls while it is typed.
        if n.widget == UiWidget::TextInput {
            return None;
        }
        let own = self.tree.layout(n.layout).ok()?;
        let sides = own.padding.left + own.padding.right + own.border.left + own.border.right;
        let ends = own.padding.top + own.padding.bottom + own.border.top + own.border.bottom;
        // A mark or an arrow beside it.
        let beside = match n.widget {
            UiWidget::Toggle | UiWidget::Radio | UiWidget::Dropdown => {
                let control = [self.control_height(), self.theme.spacing];
                let need = natural_size(n.widget, control).beside;
                (need - own.padding.left - own.padding.right).max(0.0)
            }
            _ => 0.0,
        };
        let room = Vec2::new(own.size.width - sides - beside, own.size.height - ends);
        let needs = self.layout_cache.sizes.get(n.id.slot())?;
        let mut size = needs.needs(n.paint.wrap, room.x * self.text_pixels());
        if let Some(least) = n.label_fit {
            size *= (least / n.paint.font_size.max(1.0)).min(1.0);
        }
        let over = (size - room).max(Vec2::ZERO);
        // A line is higher than its letters: some of it may be missing.
        let high = over.y > n.paint.font_size * 0.35;
        let over = Vec2::new(over.x, if high { over.y } else { 0.0 });
        (over.max_element() > NOTHING).then_some(over)
    }

    /// The size its letters are drawn in.
    fn letter_size(&self, n: &Node) -> f32 {
        let size = n.paint.font_size;
        let Some(least) = n.label_fit else { return size };
        let wide = self.layout_cache.sizes.get(n.id.slot());
        let wide = wide.map_or(0.0, |s| s.needs(false, 0.0).x);
        let room = self.inner_rect(n.id).map_or(0.0, |r| r.size().x / self.scale);
        if wide > room {
            (size * room / wide).max(least)
        } else {
            size
        }
    }

    /// How far `rect` is out of the boxes around `id`, up to one that scrolls
    /// or something pinned, which may stand anywhere.
    fn sticks_out(&self, id: UiId, rect: Rect) -> Option<Vec2> {
        let mut at = id;
        loop {
            let pinned = self.node(at).and_then(|n| self.tree.style(n.layout).ok());
            if pinned.is_some_and(|s| s.position != taffy::Position::Relative) {
                return None;
            }
            at = self.parent(at)?;
            let n = self.node(at)?;
            if super::widgets::scrolls_nodes(n.widget) || matches!(n.widget, UiWidget::List | UiWidget::ListItem) {
                return None;
            }
            if let Some(over) = beyond(rect, n.rect) {
                return Some(over);
            }
        }
    }

    fn scrolls_away(&self, id: UiId) -> bool {
        let mut at = self.parent(id);
        while let Some(a) = at {
            if self.widget(a).is_some_and(super::widgets::scrolls) {
                return true;
            }
            at = self.parent(a);
        }
        false
    }

    /// Whether its file says that it, or all in a box around it, is meant to
    /// be so.
    fn is_fine(&self, id: UiId, kind: UiFlawKind) -> bool {
        let mut at = Some(id);
        while let Some(id) = at {
            let mut built = self.files.open.iter().flat_map(|f| &f.built);
            let words = built.find(|b| b.id == id).and_then(|b| b.node.keys.get("fine"));
            let words = words.and_then(serde_json::Value::as_array);
            if words.is_some_and(|words| words.iter().any(|word| word == kind.word())) {
                return true;
            }
            at = self.parent(id);
        }
        false
    }

    /// What people know a node by.
    fn called(&self, n: &Node) -> String {
        let name = n.name.rsplit('/').next().unwrap_or_default();
        let text = if n.text.trim().is_empty() {
            name
        } else {
            n.text.lines().next().unwrap_or_default()
        };
        if text.is_empty() {
            return format!("A {}", super::theme_file::widget_style(n.widget).replace('_', " "));
        }
        let short: String = text.chars().take(32).collect();
        let more = if short.len() < text.len() { "\u{2026}" } else { "" };
        format!("\u{201c}{short}{more}\u{201d}")
    }
}

/// How far `rect` is out of `room`, across and down.
fn beyond(rect: Rect, room: Rect) -> Option<Vec2> {
    let over = (room.min - rect.min).max(rect.max - room.max).max(Vec2::ZERO);
    (over.max_element() > NOTHING).then_some(over)
}

fn short(n: f32) -> String {
    format!("{:.0}", n.ceil())
}

fn points(over: Vec2) -> String {
    short(over.max_element())
}

fn too(over: Vec2) -> String {
    if over.x > NOTHING {
        format!("{} too wide", short(over.x))
    } else {
        format!("{} too high", short(over.y))
    }
}
