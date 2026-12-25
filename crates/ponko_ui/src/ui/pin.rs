//! Things of the UI that stay over something in the world: names, health
//! bars, prices, damage numbers, and arrows at the edge of the screen
//! ([`UiBuilder::pin_to`], [`Ui::pin_each`]).
//!
//! See [Names and bars over things](https://ponko.dev/guide/ui.html#names-and-bars-over-things) in the guide.

use std::collections::HashMap;

use glam::{Vec2, Vec3};
use ponko_ecs::{Changed, Component, Entity, Tick, World};

use super::build::{UiBuilder, UiLayout};
use super::retained::{Ui, UiId, UiWidget};
use crate::rect::Rect;

/// `Ui::world_layer` before the layer was made; no node has it.
const LAYER: UiId = UiId(usize::MAX - 1);

/// What a tag does while a wall is between the camera and its entity
/// ([`UiWorldPin::behind_walls`]).
///
/// ```
/// use ponko::ui::BehindWalls;
/// assert_eq!(BehindWalls::default(), BehindWalls::Show);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BehindWalls {
    /// Shows all the same.
    #[default]
    Show,
    /// Shows faintly.
    Fade,
    /// Doesn't show.
    Hide,
}

/// Where a pin sits from its entity's position: a `Vec2` in 2D (y down), a
/// `Vec3` in 3D (y up).
///
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::PinOffset;
/// assert_eq!(PinOffset::from(vec2(0.0, -24.0)).0, vec3(0.0, -24.0, 0.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PinOffset(pub Vec3);

impl From<Vec2> for PinOffset {
    fn from(v: Vec2) -> Self {
        Self(v.extend(0.0))
    }
}

impl From<Vec3> for PinOffset {
    fn from(v: Vec3) -> Self {
        Self(v)
    }
}

/// How a node of the UI stays over an entity: what
/// [`pin_to`](UiBuilder::pin_to) and the calls after it set, and
/// [`Ui::set_world_pin`] takes at once.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, tag: ponko::ui::UiId, hero: Entity) {
/// let mut pin = ponko::ui::UiWorldPin::new(hero, vec3(0.0, 2.1, 0.0));
/// pin.scale_with_distance = true;
/// ctx.ui.set_world_pin(tag, pin);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct UiWorldPin {
    /// What it stays over.
    pub entity: Entity,
    /// From the entity's position, in world units; it doesn't turn with it.
    pub offset: Vec3,
    /// Which point of the node sits there, as a part of its size. Default
    /// (0.5, 1): the middle of its lower edge.
    pub anchor: Vec2,
    /// On a split screen, whose view it is in: 0 is the main camera, 1 the
    /// first of `scene3d.views` or `views2d`. Default 0.
    pub view: usize,
    /// How far from the camera it still shows, in 3D; it fades over the last
    /// fifth. Default `None`: 40 units, and no end with
    /// [`at_edges`](Self::at_edges).
    pub max_distance: Option<f32>,
    /// What walls do, in 3D with the `physics3d` feature.
    pub behind_walls: BehindWalls,
    /// Smaller when far away, in 3D. Default false: always as big.
    pub scale_with_distance: bool,
    /// Stays on the screen, this many UI units from its edge, instead of
    /// leaving it. Default `None`.
    pub at_edges: Option<f32>,
    /// A node turned towards the entity and shown only while the pin is held
    /// at the edge. Draw it pointing right.
    pub arrow: Option<UiId>,
    /// Moves up, by three rows at most, where it would cover a nearer one
    /// that says so too. Default false.
    pub keep_apart: bool,
    /// How long it stays where it was when the entity is gone, in seconds.
    /// Default 0: it goes with it.
    pub keep: f32,
    /// How long it lives, in seconds, whatever the entity does; it fades at
    /// the end. Default `None`.
    pub seconds: Option<f32>,
}

impl UiWorldPin {
    /// Over `entity`, `offset` from its position.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::UiWorldPin;
    /// let pin = UiWorldPin::new(World::new().spawn((d2::Transform::default(),)), vec2(0.0, -24.0));
    /// assert_eq!(pin.at_edges, None);
    /// ```
    #[must_use]
    pub fn new(entity: Entity, offset: impl Into<PinOffset>) -> Self {
        Self {
            entity,
            offset: offset.into().0,
            anchor: Vec2::new(0.5, 1.0),
            view: 0,
            max_distance: None,
            behind_walls: BehindWalls::Show,
            scale_with_distance: false,
            at_edges: None,
            arrow: None,
            keep_apart: false,
            keep: 0.0,
            seconds: None,
        }
    }
}

/// Where a pinned node goes this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct Shown {
    /// Its anchor point, in window pixels.
    #[doc(hidden)]
    pub at: Vec2,
    /// The part of the window its camera draws in.
    #[doc(hidden)]
    pub view: Rect,
    #[doc(hidden)]
    pub scale: f32,
    #[doc(hidden)]
    pub opacity: f32,
    /// Moved up by this, in window pixels.
    #[doc(hidden)]
    pub lift: f32,
    /// Held at the edge: its arrow shows.
    #[doc(hidden)]
    pub held: bool,
}

/// What `Ui::place` does with a node.
#[doc(hidden)]
pub enum Spot {
    /// Where the layout has it.
    Flow,
    /// Its corner here, seen through this part of the window.
    At(Vec2, Rect),
    Hidden,
}

#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct Pinned {
    #[doc(hidden)]
    pub pin: UiWorldPin,
    #[doc(hidden)]
    pub shown: Option<Shown>,
    /// `shown` in the frame before.
    #[doc(hidden)]
    pub was: Option<Shown>,
    #[doc(hidden)]
    pub distance: f32,
    /// Where the entity was last, and whether in 3D.
    #[doc(hidden)]
    pub last: Option<(Vec3, bool)>,
    /// Seconds since the entity went.
    #[doc(hidden)]
    pub gone: f32,
    #[doc(hidden)]
    pub age: f32,
    #[doc(hidden)]
    pub walled: bool,
    /// No layout has given it a size yet.
    #[doc(hidden)]
    pub fresh: bool,
}

type Each = Box<dyn FnMut(&mut Ui, &mut World) + Send + Sync>;

/// The pins of a [`Ui`].
#[derive(Default)]
#[doc(hidden)]
pub struct Pins {
    #[doc(hidden)]
    pub layer: Option<UiId>,
    #[doc(hidden)]
    pub nodes: HashMap<UiId, Pinned>,
    /// Arrows, and whether they show.
    #[doc(hidden)]
    pub arrows: HashMap<UiId, bool>,
    #[doc(hidden)]
    pub each: Vec<Each>,
    /// Counts the worlds that were loaded: an entity of the one before is
    /// another now.
    world: u32,
    /// The layer's children, and the same from far to near.
    #[doc(hidden)]
    pub children: Vec<UiId>,
    #[doc(hidden)]
    pub order: Vec<UiId>,
    /// Whose turn it is to look for walls.
    #[doc(hidden)]
    pub turn: usize,
}

/// Tags over things in the world.
impl Ui {
    /// The parent for what is [pinned](UiBuilder::pin_to) to things in the
    /// world: under the HUD and every screen, and it takes no clicks. Each
    /// child is as big as its content.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, player: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "Mia").pin_to(player, vec3(0.0, 2.1, 0.0));
    /// # }
    /// ```
    #[must_use]
    pub fn world_layer(&self) -> UiId {
        self.pins.layer.filter(|&id| self.node(id).is_some()).unwrap_or(LAYER)
    }

    /// `parent`, or the world layer's own node, made when it is first used.
    pub(super) fn made_parent(&mut self, parent: UiId) -> UiId {
        if parent == LAYER {
            self.make_world_layer()
        } else {
            parent
        }
    }

    /// The node of [`world_layer`](Self::world_layer), made if it isn't there
    /// yet: for hosts that keep ids (the C API).
    #[doc(hidden)]
    pub fn make_world_layer(&mut self) -> UiId {
        use taffy::prelude::*;
        let there = self.world_layer();
        if there != LAYER {
            return there;
        }
        let mut layout = UiLayout::fill();
        let style = layout.unstable_style_mut();
        // A row each, so that nothing squeezes a child or stretches it.
        style.display = Display::Grid;
        style.justify_items = AlignItems::START;
        style.align_items = AlignItems::START;
        style.align_content = AlignContent::START;
        let id = self.add(UiWidget::Panel, layout);
        self.set_pointer_events(id, false);
        self.show_hud(id);
        // Under the game's own HUDs.
        self.huds.retain(|&hud| hud != id);
        self.huds.insert(0, id);
        self.pins.layer = Some(id);
        id
    }

    /// Pins node `id` to something in the world, as [`pin_to`](UiBuilder::pin_to)
    /// does, with every option at once; or changes them. The node's place in
    /// its parent's layout is left.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, tag: ponko::ui::UiId, hero: Entity) {
    /// ctx.ui.set_world_pin(tag, ponko::ui::UiWorldPin::new(hero, vec2(0.0, -24.0)));
    /// # }
    /// ```
    pub fn set_world_pin(&mut self, id: UiId, pin: UiWorldPin) {
        let Some(node) = self.node(id) else { return };
        if node.parent.is_some() && node.parent != self.pins.layer {
            let layout = node.layout;
            if let Ok(mut style) = self.tree.style(layout).cloned()
                && style.position != taffy::Position::Absolute
            {
                style.position = taffy::Position::Absolute;
                let _ = self.tree.set_style(layout, style);
            }
        }
        if let Some(arrow) = pin.arrow {
            self.pins.arrows.entry(arrow).or_insert(false);
        }
        match self.pins.nodes.get_mut(&id) {
            Some(pinned) => pinned.pin = pin,
            None => {
                let pinned = Pinned {
                    pin,
                    shown: None,
                    was: None,
                    distance: 0.0,
                    last: None,
                    gone: 0.0,
                    age: 0.0,
                    walled: false,
                    fresh: true,
                };
                self.pins.nodes.insert(id, pinned);
            }
        }
    }

    /// How `id` is pinned to the world, if it is.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let hero = World::new().spawn((d2::Transform::default(),));
    /// let tag = ui.label(ui.world_layer(), "Mia").pin_to(hero, vec2(0.0, -24.0)).id();
    /// assert_eq!(ui.world_pin(tag).unwrap().entity, hero);
    /// ```
    #[must_use]
    pub fn world_pin(&self, id: UiId) -> Option<UiWorldPin> {
        self.pins.nodes.get(&id).map(|pinned| pinned.pin)
    }

    /// One tag for each entity with a `C`: `build` makes it when an entity
    /// has got a `C`, and it is removed with the entity or its `C`. Say it
    /// once, in setup. [`on_change`](PinEach::on_change) keeps it up to date.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Health(f32);
    ///
    /// fn setup(ctx: &mut Ctx) {
    ///     ctx.ui
    ///         .pin_each::<Health>(|ui, e, health| {
    ///             let bar = ui.progress_bar(ui.world_layer()).value(health.0);
    ///             bar.layout(ponko::ui::UiLayout::fixed(48.0, 6.0)).pin_to(e, vec2(0.0, -24.0))
    ///         })
    ///         .on_change(|ui, bar, health| ui.set_value(bar, health.0));
    /// }
    /// # Game::new("t", 1, 1).setup(setup).run_headless(1);
    /// ```
    ///
    /// Showing a bar only for what is hurt keeps a big fight readable: give
    /// those a component of their own.
    pub fn pin_each<C: Component>(
        &mut self,
        build: impl for<'a> Fn(&'a mut Ui, Entity, &C) -> UiBuilder<'a> + Send + Sync + 'static,
    ) -> PinEach<'_, C> {
        PinEach {
            ui: self,
            build: Some(Box::new(build)),
            change: None,
        }
    }

    /// The world was replaced: what was pinned goes with its entity, whose
    /// id may be something else's in the new one.
    #[doc(hidden)]
    pub fn forget_pins(&mut self) {
        let pins = self.pins.quiet();
        pins.world = pins.world.wrapping_add(1);
        for id in std::mem::take(&mut pins.nodes).into_keys() {
            self.remove(id);
        }
    }

    /// Where the layout puts node `id` of this size.
    pub(super) fn world_spot(&self, id: UiId, size: Vec2) -> Spot {
        if self.pins.nodes.is_empty() {
            return Spot::Flow;
        }
        if self.pins.arrows.get(&id) == Some(&false) {
            return Spot::Hidden;
        }
        let Some(pinned) = self.pins.nodes.get(&id) else {
            return Spot::Flow;
        };
        match pinned.shown {
            Some(shown) => {
                let corner = shown.at - pinned.pin.anchor * size - Vec2::new(0.0, shown.lift);
                Spot::At(corner.round(), shown.view)
            }
            None => Spot::Hidden,
        }
    }

    /// How big a pinned node is drawn, around which point of its
    /// rectangle, and how opaque.
    pub(super) fn world_look(&self, id: UiId, rect: Rect) -> Option<(f32, Vec2, f32)> {
        if self.pins.nodes.is_empty() {
            return None;
        }
        let pinned = self.pins.nodes.get(&id)?;
        let shown = pinned.shown.filter(|s| s.scale != 1.0 || s.opacity != 1.0)?;
        Some((shown.scale, rect.min + pinned.pin.anchor * rect.size(), shown.opacity))
    }

    /// The children of `id` in the order they are drawn, if that isn't the
    /// order they are in: far tags under near ones.
    pub(super) fn world_order(&self, id: UiId) -> Option<&[UiId]> {
        let sorted = self.pins.layer == Some(id) && self.node(id)?.children == self.pins.children;
        (sorted && self.pins.order.len() == self.pins.children.len()).then_some(&self.pins.order[..])
    }

    /// Whether assistive technology is told about `id`: a pinned node only
    /// when it has a name.
    pub(super) fn tells_pin(&self, id: UiId) -> bool {
        !self.pins.nodes.contains_key(&id) || self.node(id).is_some_and(|n| !n.access_name.is_empty())
    }

    /// The size the last layout gave a node, in window pixels, shown or not.
    #[doc(hidden)]
    pub fn laid_out(&self, id: UiId) -> Vec2 {
        let layout = self.node(id).and_then(|n| self.tree.layout(n.layout).ok());
        layout.map_or(Vec2::ZERO, |l| Vec2::new(l.size.width, l.size.height) * self.scale)
    }
}

type Build<C> = Box<dyn for<'a> Fn(&'a mut Ui, Entity, &C) -> UiBuilder<'a> + Send + Sync>;
type Change<C> = Box<dyn Fn(&mut Ui, UiId, &C) + Send + Sync>;

/// What [`Ui::pin_each`] gives back, to say what happens when the component
/// changes.
#[must_use = "it starts when it is dropped; `let _ =` or a `;` after it is fine"]
pub struct PinEach<'a, C: Component> {
    ui: &'a mut Ui,
    build: Option<Build<C>>,
    change: Option<Change<C>>,
}

impl<C: Component> std::fmt::Debug for PinEach<'_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PinEach").finish_non_exhaustive()
    }
}

impl<C: Component> PinEach<'_, C> {
    /// Called with an entity's tag whenever its `C` was changed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(Component)] struct Name(String);
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.ui
    ///     .pin_each::<Name>(|ui, e, name| ui.label(ui.world_layer(), &name.0).pin_to(e, vec3(0.0, 2.1, 0.0)))
    ///     .on_change(|ui, tag, name| ui.set_text(tag, &name.0));
    /// # }
    /// ```
    pub fn on_change(mut self, change: impl Fn(&mut Ui, UiId, &C) + Send + Sync + 'static) {
        self.change = Some(Box::new(change));
    }
}

impl<C: Component> Drop for PinEach<'_, C> {
    fn drop(&mut self) {
        let Some(build) = self.build.take() else { return };
        let change = self.change.take();
        let mut tags: HashMap<Entity, (UiId, u32)> = HashMap::new();
        let mut round = 0_u32;
        let mut seen: Option<Tick> = None;
        let mut of_world = self.ui.pins.world;
        self.ui.pins.each.push(Box::new(move |ui, world| {
            round = round.wrapping_add(1);
            if of_world != ui.pins.world {
                of_world = ui.pins.world;
                tags.clear(); // `forget_pins` removed them
            }
            if seen.is_none() {
                world.track_changes::<C>();
            }
            world.query::<(Entity, &C)>().for_each(|(e, value)| {
                // One the game removed itself stays away.
                let tag = tags.entry(e).or_insert_with(|| (build(ui, e, value).id(), round));
                tag.1 = round;
            });
            tags.retain(|_, &mut (tag, there)| {
                // Gone: a pin with time left goes by itself.
                if there != round
                    && !ui
                        .pins
                        .nodes
                        .get(&tag)
                        .is_some_and(|p| p.pin.keep > 0.0 || p.pin.seconds.is_some())
                {
                    ui.remove(tag);
                }
                there == round
            });
            if let (Some(change), Some(seen)) = (&change, seen) {
                // The world went back: the values may be others everywhere.
                let since = if seen < world.restored_at() {
                    Tick::default()
                } else {
                    seen
                };
                let mut changed = world.query::<(Entity, &C)>().filter::<Changed<C>>().since(since);
                changed.for_each(|(e, value)| {
                    if let Some(&(tag, _)) = tags.get(&e) {
                        change(ui, tag, value);
                    }
                });
            }
            seen = Some(world.advance_change_tick());
        }));
    }
}

/// Pinned to the world.
impl UiBuilder<'_> {
    fn pin_with(self, change: impl FnOnce(&mut UiWorldPin)) -> Self {
        if let Some(mut pin) = self.ui.world_pin(self.id) {
            change(&mut pin);
            self.ui.set_world_pin(self.id, pin);
        }
        self
    }

    /// Keeps the node over `entity`, `offset` from its position: a `Vec3` in
    /// 3D (y up), a `Vec2` in 2D (y down). The middle of the node's lower
    /// edge sits there. It is placed after the cameras have moved, so it
    /// doesn't trail; it isn't shown while the entity is off the screen,
    /// hidden or farther than 40 units away; and it
    /// is removed with it. It takes no clicks; children that are buttons do.
    ///
    /// Give it [`Ui::world_layer`] as its parent.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, player: Entity) {
    /// let ui = &mut ctx.ui;
    /// let tag = ui.label(ui.world_layer(), "Mia").pin_to(player, vec3(0.0, 2.1, 0.0)).id();
    /// # let _ = tag; }
    /// ```
    pub fn pin_to(self, entity: Entity, offset: impl Into<PinOffset>) -> Self {
        self.ui.set_world_pin(self.id, UiWorldPin::new(entity, offset));
        self.pointer_events(false)
    }

    /// Which point of a pinned node sits on the spot, as a part of its size:
    /// [`UiWorldPin::anchor`].
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, mine: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "!").pin_to(mine, Vec3::ZERO).pin_anchor(vec2(0.5, 0.5));
    /// # }
    /// ```
    pub fn pin_anchor(self, anchor: Vec2) -> Self {
        self.pin_with(|pin| pin.anchor = anchor)
    }

    /// Whose view of a split screen a pinned node is in, 0 for the main
    /// camera: [`UiWorldPin::view`].
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, chest: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "Chest").pin_to(chest, Vec3::Y).in_view(1); // the second player
    /// # }
    /// ```
    pub fn in_view(self, view: usize) -> Self {
        self.pin_with(|pin| pin.view = view)
    }

    /// How far away a pinned node still shows, in 3D:
    /// [`UiWorldPin::max_distance`].
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, tower: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "Tower").pin_to(tower, Vec3::Y * 30.0).max_distance(500.0);
    /// # }
    /// ```
    pub fn max_distance(self, distance: f32) -> Self {
        self.pin_with(|pin| pin.max_distance = Some(distance))
    }

    /// What a pinned node does behind walls, in 3D:
    /// [`UiWorldPin::behind_walls`].
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, enemy: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "Guard").pin_to(enemy, Vec3::Y * 2.0).behind_walls(ponko::ui::BehindWalls::Hide);
    /// # }
    /// ```
    pub fn behind_walls(self, what: BehindWalls) -> Self {
        self.pin_with(|pin| pin.behind_walls = what)
    }

    /// A pinned node gets smaller far away, in 3D.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, enemy: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "Guard").pin_to(enemy, Vec3::Y * 2.0).scale_with_distance();
    /// # }
    /// ```
    pub fn scale_with_distance(self) -> Self {
        self.pin_with(|pin| pin.scale_with_distance = true)
    }

    /// A pinned node stays on the screen, `margin` UI units inside its edge
    /// and its safe area, instead of leaving it: a goal the player should
    /// find. It shows at any distance.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, goal: Entity, picture: Texture) {
    /// let ui = &mut ctx.ui;
    /// let mark = ui.panel(ui.world_layer()).pin_to(goal, Vec3::ZERO).at_edges(24.0).id();
    /// let arrow = ui.image(mark, picture).id();
    /// ui.set_pin_arrow(mark, arrow);
    /// # }
    /// ```
    pub fn at_edges(self, margin: f32) -> Self {
        self.pin_with(|pin| pin.at_edges = Some(margin))
    }

    /// Pinned nodes that say this move up, by three rows at most, instead of
    /// covering a nearer one.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, player: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.label(ui.world_layer(), "Mia").pin_to(player, Vec3::Y * 2.0).keep_apart();
    /// # }
    /// ```
    pub fn keep_apart(self) -> Self {
        self.pin_with(|pin| pin.keep_apart = true)
    }

    /// A pinned node stays where it was for so many seconds after its entity
    /// is gone.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, enemy: Entity) {
    /// let ui = &mut ctx.ui;
    /// ui.progress_bar(ui.world_layer()).pin_to(enemy, Vec3::Y * 2.0).keep(0.5);
    /// # }
    /// ```
    pub fn keep(self, seconds: f32) -> Self {
        self.pin_with(|pin| pin.keep = seconds)
    }

    /// A pinned node lives so many seconds, whatever its entity does, and
    /// fades at the end: a damage number.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, enemy: Entity) {
    /// let ui = &mut ctx.ui;
    /// let hit = ui.label(ui.world_layer(), "12").pin_to(enemy, Vec3::Y * 2.0).for_seconds(0.8).id();
    /// ui.animate(hit, ponko::ui::UiTween::offset(vec2(0.0, -40.0)).seconds(0.8)); // it rises
    /// # }
    /// ```
    pub fn for_seconds(self, seconds: f32) -> Self {
        self.pin_with(|pin| pin.seconds = Some(seconds))
    }
}

/// The arrow of a pinned node.
impl Ui {
    /// `arrow`, usually a child of the pinned node `id`, is turned towards
    /// `id`'s entity and shows only while `id` is held at the edge of the
    /// screen ([`at_edges`](UiBuilder::at_edges)). Draw it pointing right.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, mark: ponko::ui::UiId, picture: Texture) {
    /// let arrow = ctx.ui.image(mark, picture).id();
    /// ctx.ui.set_pin_arrow(mark, arrow);
    /// # }
    /// ```
    pub fn set_pin_arrow(&mut self, id: UiId, arrow: UiId) {
        if let Some(mut pin) = self.world_pin(id) {
            pin.arrow = Some(arrow);
            self.set_world_pin(id, pin);
        }
    }
}
