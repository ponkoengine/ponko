//! Knowing that nothing changed, so that a still UI costs no work per node.
//!
//! What a [`Ui`] is laid out and drawn from can only be changed through a
//! [`Marked`] or the [`Nodes`]: lending it out to be changed counts as a
//! change, whether or not something does. A [`Stamp`] is that count with the
//! few plain values beside it. A layout that changed nothing need not run
//! again while the stamp is the same, a frame without input neither, and
//! the sprites the tree drew are drawn again as they are.
//!
//! So what runs in every frame looks before it writes, or uses the `quiet`
//! accessors, when what it writes doesn't show or follows from the rest.
use std::ops::{Deref, DerefMut};

use super::retained::{Node, Ui, UiId, UiInput, UiWidget};
use super::retained_layout::LayoutKey;
use crate::rect::Rect;
use glam::Vec2;

/// A part of the UI that counts how often it was lent out to be changed.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct Marked<T> {
    value: T,
    changes: u64,
}

impl<T> Marked<T> {
    pub(super) fn new(value: T) -> Self {
        Self { value, changes: 0 }
    }

    /// Counts a change that was made quietly.
    #[doc(hidden)]
    pub fn mark(&mut self) {
        self.changes += 1;
    }

    /// To write what doesn't change what is shown: scratch space, a clock.
    #[doc(hidden)]
    pub fn quiet(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> Deref for Marked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Marked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changes += 1;
        &mut self.value
    }
}

/// The widgets that a pass over the tree looks for, each in a list of its
/// own so that it needn't go through every node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sought {
    /// Splits and tab strips.
    Splits,
    Lists,
    Tables,
    Charts,
}

impl Sought {
    const COUNT: usize = 4;

    fn of(widget: UiWidget) -> Option<Self> {
        Some(match widget {
            UiWidget::Split | UiWidget::Tabs => Self::Splits,
            UiWidget::List => Self::Lists,
            UiWidget::Table => Self::Tables,
            UiWidget::Chart => Self::Charts,
            _ => return None,
        })
    }
}

/// The nodes by slot, and which of them were lent out to be changed.
#[derive(Default)]
pub(super) struct Nodes {
    slots: Vec<Option<Node>>,
    changes: u64,
    /// The slots lent out since the last layout, which looks only at these
    /// for text that measures differently.
    lent: Vec<usize>,
    /// Per slot, whether it is among those: kept by slot, not by node, so a
    /// slot whose nodes come and go without a layout is listed once.
    is_lent: Vec<bool>,
    sought: [Vec<UiId>; Sought::COUNT],
}

impl Deref for Nodes {
    type Target = [Option<Node>];
    fn deref(&self) -> &[Option<Node>] {
        &self.slots
    }
}

impl Nodes {
    /// A slot for a new node, empty.
    pub(super) fn add_slot(&mut self) -> usize {
        self.slots.push(None);
        self.is_lent.push(false);
        self.slots.len() - 1
    }

    /// Puts a new node in its slot.
    pub(super) fn put(&mut self, node: Node) {
        let slot = node.id.slot();
        if let Some(sought) = Sought::of(node.widget) {
            self.sought[sought as usize].push(node.id);
        }
        self.slots[slot] = Some(node);
        self.get_mut(slot);
    }

    /// Takes the node out of `slot`.
    pub(super) fn take(&mut self, slot: usize) -> Option<Node> {
        self.changes += 1;
        let node = self.slots.get_mut(slot)?.take()?;
        if let Some(sought) = Sought::of(node.widget) {
            self.sought[sought as usize].retain(|&id| id != node.id);
        }
        Some(node)
    }

    /// The node in `slot`, to change it.
    pub(super) fn get_mut(&mut self, slot: usize) -> Option<&mut Node> {
        let node = self.slots.get_mut(slot)?.as_mut()?;
        self.changes += 1;
        if !std::mem::replace(&mut self.is_lent[slot], true) {
            self.lent.push(slot);
        }
        Some(node)
    }

    /// The node in `slot`, to write what follows from the rest: where the
    /// layout puts it, what it drew.
    #[doc(hidden)]
    pub fn quiet(&mut self, slot: usize) -> Option<&mut Node> {
        self.slots.get_mut(slot)?.as_mut()
    }

    /// Writes `value` to a node's `field`; true if it was another.
    pub(super) fn set<T: PartialEq>(&mut self, id: UiId, field: fn(&mut Node) -> &mut T, value: T) -> bool {
        let Some(node) = self.quiet(id.slot()).filter(|n| n.id == id) else {
            return false;
        };
        if *field(node) == value {
            return false;
        }
        if let Some(node) = self.get_mut(id.slot()) {
            *field(node) = value;
        }
        true
    }

    /// Every node, to change it.
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        for slot in 0..self.slots.len() {
            self.get_mut(slot);
        }
        self.slots.iter_mut().flatten()
    }

    /// The slots lent out since the last layout, to look at each once.
    pub(super) fn lent(&self) -> &[usize] {
        &self.lent
    }

    /// Starts to note anew which nodes are lent out.
    pub(super) fn forget_lent(&mut self) {
        for slot in self.lent.drain(..) {
            self.is_lent[slot] = false;
        }
    }

    /// The nodes with one of the widgets a pass looks for.
    pub(super) fn sought(&self, sought: Sought) -> &[UiId] {
        &self.sought[sought as usize]
    }
}

/// What the UI's layout, a frame without input and its drawing come from:
/// they give the same again while this is the same.
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct Stamp {
    /// How often one of the parts was lent out to be changed.
    changes: u64,
    key: LayoutKey,
    /// The focus, and what the pointer is over and presses.
    at: [Option<UiId>; 3],
    dragging: bool,
}

/// What need not be done again.
#[derive(Default)]
#[doc(hidden)]
pub struct Still {
    /// When a layout last changed nothing.
    layout: Option<Stamp>,
    /// When a frame without input last did nothing, and where the pointer was.
    frame: Option<(Stamp, [u32; 2])>,
    /// How many layouts, frames and drawings went through the tree.
    #[doc(hidden)]
    pub walks: u64,
    /// Tests: where the nodes were before a layout that must not move them.
    places: Vec<Option<Place>>,
}

/// Where a node is, and is drawn.
type Place = (UiId, Rect, Rect, super::anim::Xf, Vec2);

/// Tests: what is left out because nothing changed runs all the same, and
/// must change nothing.
#[doc(hidden)]
pub const CHECKED: bool = cfg!(all(debug_assertions, feature = "bench-internals"));

impl UiInput {
    /// Whether the player does nothing, but for where the pointer is.
    fn is_idle(&self) -> bool {
        let edges = [
            self.pressed,
            self.held,
            self.released,
            self.next,
            self.previous,
            self.confirm,
            self.cancel,
            self.select_all,
            self.backspace,
            self.delete,
            self.home,
            self.end,
            self.composing,
            self.secondary,
            self.menu,
        ];
        !edges.contains(&true)
            && self.wheel == Vec2::ZERO
            && self.direction == Vec2::ZERO
            && self.text.is_empty()
            && self.preedit.is_empty()
            && self.captured.is_none()
            && self.keys_held == super::UiHeldInput::default()
    }
}

impl Ui {
    /// What everything shown comes from, now.
    #[doc(hidden)]
    pub fn stamp(&self) -> Stamp {
        let changes = [
            self.nodes.changes,
            self.tree.changes,
            self.screens.changes,
            self.huds.changes,
            self.toasts.changes,
            self.fade_groups.changes,
            self.widgets.changes,
            self.motion.changes,
            self.typing.changes,
            self.windows.changes,
            self.styles.changes,
            self.pickers.changes,
            self.rich_assets.changes,
            self.pins.changes,
        ];
        Stamp {
            changes: changes.iter().sum(),
            key: self.layout_key(self.viewport),
            at: [self.focus, self.hovered, self.pressed],
            dragging: self.drag.is_some(),
        }
    }

    /// Whether the last layout changed nothing and nothing changed since.
    fn is_laid_out(&self) -> bool {
        self.still.layout.is_some_and(|last| last == self.stamp())
    }

    /// Runs `layout` unless it would change nothing.
    pub(super) fn lay_out_changes(&mut self, layout: impl FnOnce(&mut Self)) {
        let still = self.is_laid_out();
        if still && !CHECKED {
            return;
        }
        self.still.walks += u64::from(!still);
        let before = self.stamp();
        let mut places = std::mem::take(&mut self.still.places);
        places.clear();
        if still {
            places.extend(self.places());
        }
        layout(self);
        let after = self.stamp();
        self.still.layout = (before == after && !self.fading()).then_some(after);
        if still {
            assert_eq!(before, after, "ponko: a layout of a still UI changed something");
            assert!(
                places.iter().copied().eq(self.places()),
                "ponko: a layout of a still UI moved a node"
            );
        }
        self.still.places = places;
    }

    /// Where every shown node is and is drawn.
    fn places(&self) -> impl Iterator<Item = Option<Place>> {
        let place = |&id: &UiId| self.node(id).map(|n| (id, n.rect, n.clip, n.motion.xf, n.scroll));
        self.visible.iter().map(place)
    }

    /// Runs `frame` unless it would do nothing: it did nothing the last
    /// time, nothing changed since and the player does nothing. Only the
    /// clocks go on then.
    pub(super) fn frame_changes(&mut self, viewport: Vec2, input: &UiInput, frame: impl FnOnce(&mut Self)) {
        self.viewport = viewport.max(Vec2::ZERO);
        let pointer = [input.pointer.x.to_bits(), input.pointer.y.to_bits()];
        let idle = input.is_idle() && self.access_actions.is_empty() && self.flick.is_none();
        let before = self.stamp();
        let still = idle && self.still.frame == Some((before, pointer)) && self.is_laid_out();
        if still && !CHECKED {
            self.rest_frame(input.dt);
            return;
        }
        self.still.walks += u64::from(!still);
        let used = self.used.clone();
        frame(self);
        let quiet = before == self.stamp()
            && self.events.sent_now() == 0
            && !self.consumed
            && self.used == used
            && !self.fading()
            && !self.tooltip_waits()
            && !self.composition_interrupted();
        self.still.frame = (idle && quiet).then_some((before, pointer));
        assert!(!still || quiet, "ponko: a frame of a still UI did something");
    }

    /// A state change is still on its way, which only the clock moves.
    #[doc(hidden)]
    pub fn fading(&self) -> bool {
        self.motion.fading()
    }
}
