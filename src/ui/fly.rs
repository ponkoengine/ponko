//! Nodes that turn over and nodes that go to a new place instead of being
//! there at once: the cards of a hand.
//!
//! A node that flies is laid out where it goes from the start, and so it is
//! clicked there; only its picture is on the way. It is drawn over
//! everything else in its screen until it has landed.

use super::anim::{Pose, Xf};
use super::retained::{Ui, UiEvent, UiId};
use super::{UiTransition, UiTween};
use crate::camera::Rect;
use crate::tween::Ease;
use glam::{Vec2, vec2};

/// What a flip shows on its other side.
type Turn = Box<dyn FnOnce(&mut Ui, UiId) + Send + Sync>;

/// A node that turns over and is not halfway yet.
pub(super) struct Flip {
    pub node: UiId,
    /// When it is seen from the side.
    half: f64,
    /// How long it takes from there.
    rest: f32,
    turn: Turn,
}

impl std::fmt::Debug for Flip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flip")
            .field("node", &self.node)
            .field("half", &self.half)
            .finish_non_exhaustive()
    }
}

/// A node on the way to its place.
#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    pub node: UiId,
    from: Pose,
    start: f64,
    how: UiTransition,
    /// The game sent it ([`Ui::fly_to`]): it is over the others and says
    /// when it is there. Otherwise its parent lets it glide.
    sent: bool,
}

/// Where a child is in a parent that lets it glide, in UI units.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Rest {
    parent: Option<UiId>,
    at: Vec2,
    size: Vec2,
    turn: f32,
    /// The parent's own size, for the parent: its children moved with it.
    room: Vec2,
}

/// A flying node that is placed after everything else in its screen.
#[derive(Debug, Clone, Copy)]
pub(super) struct Above {
    pub node: UiId,
    pub origin: Vec2,
    pub clip: Rect,
    pub xf: Xf,
    pub hit: Xf,
}

/// Where the cards of a hand go: for each of `n`, how far its middle is from
/// the middle of the hand, right and down, and how far it is turned.
///
/// `angle` is between one card and the next, in radians, and `radius` how far
/// away the point is that they are turned around: the larger, the flatter the
/// hand.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::{UiPin, fan};
/// let mut ui = Ui::default();
/// let hand = ui.root().id();
/// let cards: Vec<_> = (0..5).map(|n| ui.button(hand, format!("{n}")).id()).collect();
/// for (&card, (at, turn)) in cards.iter().zip(fan(cards.len(), 0.08, 900.0)) {
///     ui.set_layout(card, UiLayout::fixed(120.0, 170.0).pin(UiPin::Center).offset(at.x, at.y));
///     ui.set_rotation(card, turn);
/// }
/// assert_eq!(ui.rotation(cards[2]), 0.0);
/// ```
#[must_use]
pub fn fan(n: usize, angle: f32, radius: f32) -> Vec<(Vec2, f32)> {
    let middle = n.saturating_sub(1) as f32 * 0.5;
    let card = |i: usize| {
        let turn = (i as f32 - middle) * angle;
        (vec2(turn.sin(), 1.0 - turn.cos()) * radius, turn)
    };
    (0..n).map(card).collect()
}

impl Ui {
    /// Turns the node over, as a card: it gets narrow until it is seen from
    /// the side, `turn` changes what it shows ([`UiEvent::Turned`] is queued),
    /// and it gets wide again, all in `seconds`. Then
    /// [`UiEvent::AnimationDone`] is queued. With
    /// [less movement](Ui::reduced_motion) `turn` runs at once.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ui: &mut ponko::ui::Ui, card: ponko::ui::UiId, cards: SpriteSheet) {
    /// ui.flip(card, 0.35, move |ui, card| ui.set_image(card, cards.image(12)));
    /// # }
    /// ```
    pub fn flip(&mut self, id: UiId, seconds: f32, turn: impl FnOnce(&mut Ui, UiId) + Send + Sync + 'static) {
        if self.node(id).is_none() {
            return;
        }
        self.finish_flip(id);
        if self.reduced_motion() || UiTransition::new(seconds).is_instant() {
            self.turn_over(id, turn);
            self.events.push(UiEvent::AnimationDone(id));
            return;
        }
        let half = seconds * 0.5;
        self.lead(id, UiTween::stretch(vec2(0.0, 1.0)).seconds(half).ease(Ease::IN));
        let flip = Flip {
            node: id,
            half: self.motion.time + f64::from(half),
            rest: half,
            turn: Box::new(turn),
        };
        self.motion.flips.push(flip);
    }

    /// A flip that something else takes the place of still changes what the
    /// node shows.
    pub(super) fn finish_flip(&mut self, id: UiId) {
        if let Some(at) = self.motion.flips.iter().position(|f| f.node == id) {
            let flip = self.motion.flips.remove(at);
            self.turn_over(id, flip.turn);
        }
    }

    fn turn_over(&mut self, id: UiId, turn: impl FnOnce(&mut Ui, UiId)) {
        turn(self, id);
        self.events.push(UiEvent::Turned(id));
    }

    /// The flips that are halfway.
    pub(super) fn turn_flips(&mut self) {
        while let Some(at) = self.motion.flips.iter().position(|f| f.half <= self.motion.time) {
            let Flip { node, rest, turn, .. } = self.motion.flips.remove(at);
            self.turn_over(node, turn);
            let open = UiTween::stretch(Vec2::ONE).from(vec2(0.0, 1.0));
            self.animate(node, open.seconds(rest).ease(Ease::OUT));
        }
    }

    /// Moves the node to the end of `parent`'s children, as
    /// [`set_parent`](Ui::set_parent) does, and lets it fly there from where
    /// it is drawn now, in `seconds`: a card from the hand to the table. Its
    /// size and its turn change on the way to what they are there. It is over
    /// everything else in the screen until it is there, and then
    /// [`UiEvent::AnimationDone`] is queued.
    ///
    /// A node that was just made starts in the middle of the parent it was
    /// made in: a card that is dealt from a pile. One that already flies
    /// turns to its new place from where it is, one that was
    /// [dropped](UiEvent::Dropped) starts where it was let go. With
    /// [less movement](Ui::reduced_motion) it is there at once. False (and
    /// nothing moves) when `set_parent` can't move it.
    /// ```
    /// use ponko::ui::{Ui, UiEvent};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let (hand, table) = (ui.panel(root).id(), ui.panel(root).drop_target().id());
    /// let card = ui.button(hand, "Ace").draggable().id();
    /// // When the game handles its events:
    /// let dropped: Vec<_> = ui.events().collect();
    /// for event in dropped {
    ///     if let UiEvent::Dropped(item, target) = event {
    ///         ui.fly_to(item, target, 0.3);
    ///     }
    /// }
    /// assert!(ui.fly_to(card, table, 0.3));
    /// assert_eq!(ui.parent(card), Some(table));
    /// ```
    pub fn fly_to(&mut self, id: UiId, parent: UiId, seconds: f32) -> bool {
        let from = self.pose_now(id);
        if !self.set_parent(id, parent) {
            return false;
        }
        self.motion.flights.retain(|f| f.node != id);
        let how = UiTransition::new(seconds);
        match from.filter(|_| !self.reduced_motion() && !how.is_instant()) {
            Some(from) => {
                let start = self.motion.time;
                self.motion.flights.push(Flight {
                    node: id,
                    from,
                    start,
                    how,
                    sent: true,
                });
            }
            None => self.events.push(UiEvent::AnimationDone(id)),
        }
        true
    }

    /// Lets the children of `id` glide to their new places in `seconds` when
    /// a layout moves, resizes or turns them, instead of being there at once:
    /// the cards of a hand that close the gap where one was played. 0, as it
    /// is by default, lets them jump. They don't glide when the window
    /// changes its size.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let hand = ui.root().id();
    /// ui.set_glides(hand, 0.2);
    /// assert_eq!(ui.glides(hand), 0.2);
    /// ```
    pub fn set_glides(&mut self, id: UiId, seconds: f32) {
        let seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
        self.nodes.set(id, |n| &mut n.glides, seconds);
    }

    /// How long its children take to a new place ([`Ui::set_glides`]).
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let hand = ui.root().id();
    /// assert_eq!(ui.glides(hand), 0.0);
    /// ```
    #[must_use]
    pub fn glides(&self, id: UiId) -> f32 {
        self.node(id).map_or(0.0, |n| n.glides)
    }

    /// Whether the last layout showed the node.
    fn is_placed(&self, id: UiId) -> bool {
        let shown = |n: &super::retained::Node| n.motion.placed == self.layout_cache.placed && n.motion.placed > 0;
        self.node(id).is_some_and(shown)
    }

    /// Where the node is drawn now, or comes from if it is new.
    fn pose_now(&self, id: UiId) -> Option<Pose> {
        let n = self.node(id)?;
        if self.is_placed(id) {
            let mut pose = n.motion.xf.pose(n.rect);
            if let Some((_, by)) = self.motion.let_go.filter(|(item, _)| *item == id) {
                pose.center += by;
            }
            return Some(pose);
        }
        let parent = n.parent.filter(|&p| self.is_placed(p))?;
        let p = self.node(parent)?;
        let pose = p.motion.xf.pose(p.rect);
        Some(Pose { size: None, ..pose })
    }

    /// The flights that are over.
    pub(super) fn land_flights(&mut self) {
        if self.motion.flights.is_empty() {
            return;
        }
        // On the way or there: the nodes are somewhere else than before.
        self.motion.mark();
        let now = self.motion.time;
        let mut landed = std::mem::take(&mut self.motion.landed);
        self.motion.flights.retain(|f| {
            let there = now - f.start >= f64::from(f.how.seconds);
            if there && f.sent {
                landed.push(f.node);
            }
            !there
        });
        for id in landed.drain(..) {
            self.events.push(UiEvent::AnimationDone(id));
        }
        self.motion.landed = landed;
    }

    /// Whether `id` is drawn over the others now.
    pub(super) fn flies(&self, id: UiId) -> bool {
        self.motion.flights.iter().any(|f| f.node == id && f.sent)
    }

    /// The map `there` of node `id` at `rect` where it goes, or the one
    /// where it is on the way.
    pub(super) fn on_the_way(&self, id: UiId, there: Xf, rect: Rect) -> Xf {
        let Some(flight) = self.motion.flights.iter().find(|f| f.node == id) else {
            return there;
        };
        let k = flight.how.progress((self.motion.time - flight.start) as f32);
        if k >= 1.0 {
            return there;
        }
        let to = there.pose(rect);
        let full = to.size.unwrap_or(rect.size());
        let from = flight.from.size.unwrap_or(full);
        // The short way round.
        let turn = to.angle - flight.from.angle;
        let turn = turn - (turn / std::f32::consts::TAU).round() * std::f32::consts::TAU;
        let pose = Pose {
            center: flight.from.center.lerp(to.center, k),
            size: Some(from.lerp(full, k)),
            angle: flight.from.angle + turn * k,
        };
        Xf::posed(pose, rect, there.opacity)
    }

    /// Before `child` of a parent that lets its children glide is placed at
    /// `at` in it: sends it on its way if it was somewhere else.
    pub(super) fn glide_child(&mut self, child: UiId, parent: UiId, (at, size): (Vec2, Vec2), room_changed: bool) {
        let Some((seconds, n)) = self.node(parent).map(|p| p.glides).zip(self.node(child)) else {
            return;
        };
        let rest = Rest {
            parent: Some(parent),
            at,
            size,
            turn: n.turn,
            room: n.motion.rest.room,
        };
        let was = n.motion.rest;
        // Placed in the layout before this one, not since.
        let shown = n.motion.placed + 1 == self.layout_cache.placed;
        let moved = shown && was.parent == rest.parent && (was != rest || room_changed);
        if was != rest
            && let Some(n) = self.node_quiet(child)
        {
            n.motion.rest = rest;
        }
        let same_window = self.motion.window == Some((self.viewport, self.scale));
        if !moved || !same_window || self.reduced_motion() || self.flies(child) {
            return;
        }
        let Some(n) = self.node(child) else { return };
        let flight = Flight {
            node: child,
            from: n.motion.xf.pose(n.rect),
            start: self.motion.time,
            how: UiTransition::new(seconds),
            sent: false,
        };
        self.motion.flights.retain(|f| f.node != child);
        self.motion.flights.push(flight);
    }

    /// Whether the parent that lets its children glide has another size than
    /// the last time.
    pub(super) fn room_changed(&mut self, id: UiId, size: Vec2) -> bool {
        let Some(n) = self.node_quiet(id) else { return false };
        std::mem::replace(&mut n.motion.rest.room, size) != size
    }
}
