//! Pointing at things in the world: `ctx.pointer` says what is under the
//! mouse, what was clicked and what was dragged where.
//!
//! **Maturity: tested**, from the guide chapter `pointer.md`. Game: none. Tests:
//! `tests/pointer.rs`. Platforms: Linux, macOS and Windows, headless (the workspace tests in the
//! list of checks). Graphics: not involved. Missing: a reference game that uses it.
//!
//! See [Click and drag things](https://ponko.dev/guide/pointer.html) in the guide.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::d2::{Sprite, Transform};
//!
//! #[derive(Component)]
//! struct Coin;
//!
//! fn collect(ctx: &mut Ctx) {
//!     for coin in ctx.pointer.clicked::<Coin>() {
//!         ctx.commands.despawn(coin);
//!     }
//! }
//! Game::new("Coins", 640, 360).sim_system(collect).run_headless_with(1, |ctx| {
//!     let gold = ctx.gfx.load_texture("crab.png");
//!     ctx.world.spawn((Coin, Clickable::default(), Sprite::new(gold), Transform::at(vec2(50.0, 50.0))));
//! });
//! ```
//!
//! Only entities with [`Clickable`] are looked at, once a frame before the
//! game's systems. The UI goes first: over a button, or while a menu is
//! open, nothing in the world is pointed at. A click is there for the
//! frame's systems and, like a key press, for the next simulation tick.
#![deny(missing_docs)]

use std::any::TypeId;

use glam::{Vec2, Vec3};
use ponko_ecs::{Component, Entity, Without, World};
use serde::{Deserialize, Serialize};

use crate::camera::{Rect, RenderLayers};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::ecs::{Sprite, Transform2D};
use crate::hierarchy::{Disabled, Hidden};
use crate::input::since::{Reader, Since};
use crate::input::{Gesture, MouseButton};
use crate::sprite_slice::{SpriteSlice, sprite_box};
use crate::window::CursorIcon;

/// How far the pointer moves before a press is a drag, in window pixels:
/// the mouse, and a finger.
const DRAG_MOUSE: f32 = 4.0;
const DRAG_FINGER: f32 = 8.0;

/// Can be pointed at and clicked with the mouse or a finger:
/// [`ctx.pointer`](Pointer).
///
/// A sprite is hit where it is drawn, turned and scaled as it is, and the
/// one drawn on top is the one hit. A 3D model is hit by the box around it,
/// the nearest first; what is in 2D is in front of what is in 3D.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, card: ponko::d2::Sprite, coin: ponko::d2::Sprite) {
/// ctx.world.spawn((card, d2::Transform::at(vec2(80.0, 60.0)), Clickable::default()));
/// // Easier to hit with a finger than its 8 pixels:
/// ctx.world.spawn((coin, d2::Transform::at(vec2(20.0, 60.0)), Clickable::size(vec2(32.0, 32.0))));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct Clickable {
    /// How large it is to the pointer, around its position and before its
    /// scale, instead of what is drawn; z is for 3D. 0 (the default): what
    /// is drawn.
    pub size: Vec3,
    /// See-through pixels of the sprite's picture aren't hit. Only for
    /// pictures loaded from a file, which is read again for it.
    pub pixels: bool,
}

impl Clickable {
    /// Hit in a box of this `size` around its position: a
    /// [`Vec2`] in 2D, a [`Vec3`] in 3D.
    #[must_use]
    pub fn size(size: impl Into<ClickSize>) -> Self {
        Self {
            size: size.into().0,
            ..Self::default()
        }
    }

    /// A sprite hit only where its picture isn't see-through.
    #[must_use]
    pub fn pixels() -> Self {
        Self {
            pixels: true,
            ..Self::default()
        }
    }
}

/// The size of a [`Clickable`]: a [`Vec2`] or a [`Vec3`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickSize(Vec3);

impl From<Vec2> for ClickSize {
    fn from(v: Vec2) -> Self {
        Self(v.extend(0.0))
    }
}

impl From<Vec3> for ClickSize {
    fn from(v: Vec3) -> Self {
        Self(v)
    }
}

/// A [`Clickable`] the player can also pick up and move, with the left
/// button or a finger. The engine moves it: it keeps the spot where it was
/// held. Read where it was let go with [`Pointer::dropped`].
///
/// In 2D it moves freely, in 3D over the ground at the height where it was
/// held ([`on_plane`](Self::on_plane) for a wall). What follows a parent
/// isn't moved: the parent places it.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, card: ponko::d2::Sprite) {
/// let at = d2::Transform::at(vec2(80.0, 60.0));
/// ctx.world.spawn((card, at, Clickable::default(), Draggable::default().with_raise(100.0)));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct Draggable {
    /// The way up from the plane it moves on in 3D. Default +Y: the ground.
    pub normal: Vec3,
    /// How much higher it is while it is held: added to a sprite's `z`, and
    /// along the plane's normal in 3D. Default 0.
    pub raise: f32,
}

impl Default for Draggable {
    fn default() -> Self {
        Self {
            normal: Vec3::Y,
            raise: 0.0,
        }
    }
}

impl Draggable {
    /// Moves on the plane with this `normal` in 3D: `Vec3::Z` for a wall
    /// that faces +Z.
    #[must_use]
    pub fn on_plane(normal: Vec3) -> Self {
        Self {
            normal,
            ..Self::default()
        }
    }

    /// This much higher while it is held.
    #[must_use]
    pub fn with_raise(self, raise: f32) -> Self {
        Self { raise, ..self }
    }
}

/// A click on something in the world: [`Pointer::clicks`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Click {
    /// What was clicked.
    pub entity: Entity,
    /// With which button; a finger is the left one.
    pub button: MouseButton,
    /// Where on the screen, in window pixels.
    pub screen: Vec2,
    /// Where on the thing, in the world (z is 0 in 2D).
    pub point: Vec3,
}

/// Something was dragged and let go: [`Pointer::dropped`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drop {
    /// What was dragged.
    pub entity: Entity,
    /// The [`Clickable`] under the pointer that it was dropped on.
    pub onto: Option<Entity>,
    /// Where it was before (z is 0 in 2D).
    pub start: Vec3,
    /// Where it is now.
    pub end: Vec3,
}

impl Drop {
    /// Sends it back to where it was, within `seconds`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// for d in ctx.pointer.dropped() {
    ///     if d.onto.is_none() {
    ///         d.put_back(ctx, 0.15);
    ///     }
    /// }
    /// # }
    /// ```
    pub fn put_back(&self, ctx: &mut Ctx, seconds: f32) {
        ctx.pointer.returning.retain(|r| r.entity != self.entity);
        ctx.pointer.returning.push(Return {
            entity: self.entity,
            from: position(&ctx.world, self.entity).unwrap_or(self.end),
            to: self.start,
            seconds,
            at: 0.0,
        });
        if seconds <= 0.0 {
            ctx.pointer.go_back(&mut ctx.world, 0.0);
        }
    }
}

/// A box the player draws on the empty ground:
/// [`Pointer::selection_box`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionBox {
    /// The box, in window pixels.
    pub rect: Rect,
    /// The button was let go: this is the box to select with.
    pub done: bool,
}

impl SelectionBox {
    /// Draws it: a line around it in `color`, and a tint of that inside.
    pub fn draw(&self, gfx: &mut crate::gfx::Graphics, color: Color) {
        let Rect { min, max } = self.rect;
        gfx.draw_screen_rect(self.rect, color.with_alpha(color.a * 0.15));
        let (right, down) = (Vec2::new(max.x - min.x, 1.0), Vec2::new(1.0, max.y - min.y));
        let corners = [
            (min, right),
            (Vec2::new(min.x, max.y - 1.0), right),
            (min, down),
            (Vec2::new(max.x - 1.0, min.y), down),
        ];
        for (at, size) in corners {
            let side = Rect {
                min: at,
                max: at + size,
            };
            gfx.draw_screen_rect(side, color);
        }
    }
}

/// What an event was about: the entity's components, for `clicked::<C>()`.
#[derive(Debug, Clone, Default)]
struct Kinds(Vec<TypeId>);

/// What happened since a reader last looked.
#[derive(Debug, Default)]
struct Happened {
    clicks: Vec<Click>,
    kinds: Vec<Kinds>,
    drops: Vec<Drop>,
    boxes: Vec<(MouseButton, Rect)>,
}

impl Happened {
    fn clear(&mut self) {
        self.clicks.clear();
        self.kinds.clear();
        self.drops.clear();
        self.boxes.clear();
    }
}

/// What a press is made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Mouse(MouseButton),
    Finger(u64),
}

impl By {
    fn button(self) -> MouseButton {
        match self {
            By::Mouse(b) => b,
            By::Finger(_) => MouseButton::Left,
        }
    }
}

/// A button or a finger that went down on the world.
#[derive(Debug, Clone, Copy)]
struct Press {
    by: By,
    from: Vec2,
    at: Vec2,
    /// What is under it, or empty ground.
    on: Option<Hit>,
    /// It moved too far to be a click on the ground.
    moved: bool,
    held: Option<Held>,
}

/// Something being dragged.
#[derive(Debug, Clone, Copy)]
struct Held {
    entity: Entity,
    start: Vec3,
    /// From the spot it is held at to its position.
    offset: Vec3,
    /// The plane it moves on, through that spot; `None` in 2D.
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    plane: Option<(Vec3, Vec3)>,
    raise: f32,
}

/// Something under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    entity: Entity,
    point: Vec3,
    flat: bool,
}

/// Something on its way back.
#[derive(Debug, Clone, Copy)]
struct Return {
    entity: Entity,
    from: Vec3,
    to: Vec3,
    seconds: f32,
    at: f32,
}

/// The mouse and the fingers in the world: `ctx.pointer`. See the
/// [module](self).
pub struct Pointer {
    hovered: Option<Entity>,
    presses: Vec<Press>,
    happened: Since<Happened>,
    reader: Reader,
    returning: Vec<Return>,
    /// The frame it was last worked out in.
    frame: Option<u64>,
    /// The cursor over things that can be clicked.
    over: Option<CursorIcon>,
    shown: Option<CursorIcon>,
    /// The frame the fingers on the screen were last followed in.
    touched: Option<u64>,
    masks: std::collections::HashMap<u32, Option<Mask>>,
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            hovered: None,
            presses: Vec::new(),
            happened: Since::default(),
            reader: Reader::default(),
            returning: Vec::new(),
            frame: None,
            over: Some(CursorIcon::Pointer),
            shown: None,
            touched: None,
            masks: Default::default(),
        }
    }
}

impl Pointer {
    /// The [`Clickable`] under the mouse, if any. While something is
    /// dragged, that is what it would be dropped on. While the mouse is
    /// captured, it is what is in the middle of the view. A finger doesn't
    /// hover.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if let Some(thing) = ctx.pointer.hovered() {
    ///     println!("{thing:?} is under the mouse");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn hovered(&self) -> Option<Entity> {
        self.hovered
    }

    /// The things with the component `C` that were clicked with the left
    /// button or a finger: pressed and let go on them, without a drag.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Door;
    /// fn doors(ctx: &mut Ctx) {
    ///     for door in ctx.pointer.clicked::<Door>() {
    ///         ctx.commands.despawn(door);
    ///     }
    /// }
    /// ```
    #[must_use]
    pub fn clicked<C: Component>(&self) -> Vec<Entity> {
        self.clicked_with::<C>(MouseButton::Left)
    }

    /// [`clicked`](Self::clicked) with another button: the right one for
    /// orders or a menu.
    #[must_use]
    pub fn clicked_with<C: Component>(&self, button: MouseButton) -> Vec<Entity> {
        let now = self.happened.of(self.reader);
        let about = now.clicks.iter().zip(&now.kinds);
        about
            .filter(|(c, kinds)| c.button == button && kinds.0.contains(&TypeId::of::<C>()))
            .map(|(c, _)| c.entity)
            .collect()
    }

    /// Every click on something, whatever it is, with any button.
    #[must_use]
    pub fn clicks(&self) -> &[Click] {
        &self.happened.of(self.reader).clicks
    }

    /// What the player is dragging now.
    #[must_use]
    pub fn dragged(&self) -> Option<Entity> {
        self.presses.iter().find_map(|p| p.held).map(|h| h.entity)
    }

    /// What was dragged and let go. A thing that is gone, or was put back
    /// because the window lost the focus, isn't here.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(Component)]
    /// # struct Slot;
    /// fn cards(ctx: &mut Ctx) {
    ///     for d in ctx.pointer.dropped() {
    ///         match d.onto {
    ///             Some(slot) if ctx.world.has::<Slot>(slot) => {
    ///                 let place = *ctx.world.get::<d2::Transform>(slot).unwrap();
    ///                 ctx.world.insert(d.entity, place);
    ///             }
    ///             _ => d.put_back(ctx, 0.15),
    ///         }
    ///     }
    /// }
    /// ```
    #[must_use]
    pub fn dropped(&self) -> Vec<Drop> {
        self.happened.of(self.reader).drops.clone()
    }

    /// The box the player draws with `button` from a place where nothing
    /// can be clicked: while they draw it, and once with
    /// [`done`](SelectionBox::done) when they let go. What is in it says
    /// [`Ctx::inside_box`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Unit { selected: bool }
    ///
    /// fn select(ctx: &mut Ctx) {
    ///     let Some(b) = ctx.pointer.selection_box(MouseButton::Left) else { return };
    ///     b.draw(&mut ctx.gfx, Color::WHITE);
    ///     if b.done {
    ///         let chosen = ctx.inside_box::<Unit>(b.rect);
    ///         ctx.world.query::<(Entity, &mut Unit)>().for_each(|(e, u)| u.selected = chosen.contains(&e));
    ///     }
    /// }
    /// ```
    #[must_use]
    pub fn selection_box(&self, button: MouseButton) -> Option<SelectionBox> {
        let done = self.happened.of(self.reader).boxes.iter().rev();
        if let Some(&(_, rect)) = done.clone().find(|(b, _)| *b == button) {
            return Some(SelectionBox { rect, done: true });
        }
        let drawn = |p: &&Press| p.by == By::Mouse(button) && p.on.is_none() && p.moved;
        self.presses.iter().find(drawn).map(|p| SelectionBox {
            rect: between(p.from, p.at),
            done: false,
        })
    }

    /// The cursor over things that can be clicked; `None` leaves it alone.
    /// Default [`CursorIcon::Pointer`], the hand.
    pub fn cursor_over(&mut self, icon: Option<CursorIcon>) {
        self.over = icon;
    }

    /// Which kind of system reads from now on.
    pub(crate) fn set_reader(&mut self, reader: Reader) {
        self.reader = reader;
    }

    /// A tick has run: it saw what happened.
    pub(crate) fn end_tick(&mut self) {
        self.happened.tick.clear();
    }

    /// Moves what was put back `dt` seconds on.
    fn go_back(&mut self, world: &mut World, dt: f32) {
        self.returning.retain_mut(|r| {
            r.at += dt;
            let t = if r.seconds > 0.0 {
                (r.at / r.seconds).min(1.0)
            } else {
                1.0
            };
            let eased = 1.0 - (1.0 - t) * (1.0 - t);
            place(world, r.entity, r.from.lerp(r.to, eased)) && t < 1.0
        });
    }
}

/// The rectangle with these corners.
fn between(a: Vec2, b: Vec2) -> Rect {
    Rect {
        min: a.min(b),
        max: a.max(b),
    }
}

/// Where `e` is, z 0 in 2D.
fn position(world: &World, e: Entity) -> Option<Vec3> {
    #[cfg(feature = "3d")]
    if let Some(t) = world.get::<crate::d3::Transform>(e) {
        return Some(t.position);
    }
    world.get::<Transform2D>(e).map(|t| t.position.extend(0.0))
}

/// Puts `e` at `at`, at rest. False when it is gone.
fn place(world: &mut World, e: Entity, at: Vec3) -> bool {
    #[cfg(feature = "3d")]
    if let Some(t) = world.get_mut::<crate::d3::Transform>(e) {
        t.position = at;
        #[cfg(feature = "physics3d")]
        if let Some(v) = world.get_mut::<crate::d3::Velocity>(e) {
            *v = Default::default();
        }
        return true;
    }
    let Some(t) = world.get_mut::<Transform2D>(e) else {
        return false;
    };
    t.position = at.truncate();
    #[cfg(feature = "physics")]
    if let Some(v) = world.get_mut::<crate::d2::Velocity>(e) {
        *v = Default::default();
    }
    true
}

/// Which pixels of a picture can be seen, a bit each.
struct Mask {
    width: u32,
    height: u32,
    bits: Vec<u64>,
}

impl Mask {
    fn of(image: &crate::assets::Image) -> Self {
        let mut bits = vec![0u64; (image.width as usize * image.height as usize).div_ceil(64)];
        for (i, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] >= 26 {
                bits[i / 64] |= 1 << (i % 64);
            }
        }
        Self {
            width: image.width,
            height: image.height,
            bits,
        }
    }

    fn seen(&self, at: Vec2) -> bool {
        let x = (at.x.max(0.0) as u32).min(self.width.saturating_sub(1));
        let y = (at.y.max(0.0) as u32).min(self.height.saturating_sub(1));
        let i = y as usize * self.width as usize + x as usize;
        self.bits.get(i / 64).is_some_and(|word| word >> (i % 64) & 1 == 1)
    }
}

/// Where `at` is in the rectangle of `size` around `pivot` of `t`, 0 to 1
/// from its top left corner; `None` outside.
fn inside(t: &Transform2D, size: Vec2, pivot: Vec2, at: Vec2) -> Option<Vec2> {
    let local = Vec2::from_angle(-t.rotation).rotate(at - t.position);
    let part = local / (size * t.scale) + pivot;
    (part.is_finite() && part.cmpge(Vec2::ZERO).all() && part.cmple(Vec2::ONE).all()).then_some(part)
}

/// How the renderer orders sprites: by `z`, then those with nothing special
/// before those with a blend mode or a material before those with layers,
/// then in the world's order.
type Order = (f32, u8);

/// # The pointer on world objects
impl Ctx {
    /// The things with `C` that are seen in `rect` (window pixels): sprites
    /// and models whose middle is in it. For a
    /// [selection box](Pointer::selection_box).
    pub fn inside_box<C: Component>(&mut self, rect: Rect) -> Vec<Entity> {
        self.seen_in::<ponko_ecs::With<C>>(rect)
    }

    /// [`inside_box`](Self::inside_box), whatever it is: for other
    /// languages, which choose by their own components.
    #[doc(hidden)]
    pub fn all_inside_box(&mut self, rect: Rect) -> Vec<Entity> {
        self.seen_in::<()>(rect)
    }

    fn seen_in<F: ponko_ecs::QueryFilter>(&mut self, rect: Rect) -> Vec<Entity> {
        crate::fog::without_hidden(self, |ctx| ctx.all_in::<F>(rect))
    }

    fn all_in<F: ponko_ecs::QueryFilter>(&mut self, rect: Rect) -> Vec<Entity> {
        let mut found = Vec::new();
        let middle = rect.center();
        let flat = *crate::d2::View::camera_at(&self.camera, &self.views2d, middle);
        let resized = &self.gfx.resized;
        self.world
            .query::<(
                Entity,
                &Transform2D,
                Option<&Sprite>,
                Option<&SpriteSlice>,
                Option<&RenderLayers>,
            )>()
            .filter::<(F, Without<Hidden>)>()
            .for_each(|(e, t, s, slice, layers)| {
                let off = s.map_or(Vec2::ZERO, |s| {
                    Vec2::from_angle(t.rotation).rotate(sprite_box(resized, s, slice).center() * t.scale)
                });
                let at = flat.world_to_screen(t.position + off);
                if rect.contains(at) && flat.layers.intersects(layers.copied().unwrap_or_default()) {
                    found.push(e);
                }
            });
        #[cfg(feature = "3d")]
        {
            let camera = *self.scene3d.camera_at(middle);
            let assets = &self.gfx.assets3d;
            self.world
                .query::<(
                    Entity,
                    &crate::d3::Transform,
                    Option<&crate::render::Model>,
                    Option<&RenderLayers>,
                )>()
                .filter::<(F, Without<Hidden>)>()
                .for_each(|(e, t, model, layers)| {
                    let center = model
                        .and_then(|m| assets.live_bounds(m.mesh.id))
                        .map_or(Vec3::ZERO, |b| b.0);
                    let at = camera.world_to_screen(t.matrix().transform_point3(center));
                    if at.is_some_and(|at| rect.contains(at))
                        && camera.layers.intersects(layers.copied().unwrap_or_default())
                    {
                        found.push(e);
                    }
                });
        }
        found
    }

    /// The top sprite under window point `at`, of the [`Clickable`]s or of
    /// `all`, but not `skip`.
    pub(crate) fn top_sprite(&mut self, at: Vec2, all: bool, skip: Option<Entity>) -> Option<(Entity, Vec2)> {
        use crate::sprite_material::{BlendMode, SpriteMaterial};
        let camera = *crate::d2::View::camera_at(&self.camera, &self.views2d, at);
        // Under a bar nothing shows.
        if camera.bars.is_some() && !camera.screen_rect().contains(at) {
            return None;
        }
        let point = camera.screen_to_world(at);
        let mut top: Option<(Order, Entity)> = None;
        let (gfx, masks) = (&self.gfx, &mut self.pointer.masks);
        self.world
            .query::<(
                Entity,
                &Transform2D,
                Option<&Clickable>,
                Option<&Sprite>,
                Option<&SpriteSlice>,
                Option<&RenderLayers>,
                Option<&BlendMode>,
                Option<&SpriteMaterial>,
            )>()
            .filter::<(
                Without<Hidden>,
                ponko_ecs::Or<(ponko_ecs::With<Clickable>, ponko_ecs::With<Sprite>)>,
            )>()
            .for_each(|(e, t, click, sprite, slice, layers, blend, material)| {
                if (click.is_none() && !all) || Some(e) == skip {
                    return;
                }
                let click = click.copied().unwrap_or_default();
                let own = click.size.truncate();
                let (size, pivot) = match sprite {
                    _ if own != Vec2::ZERO => (own, Vec2::splat(0.5)),
                    Some(s) => {
                        let covers = sprite_box(&gfx.resized, s, slice);
                        (covers.size(), gfx.resized.pivot(s.texture, s.pivot))
                    }
                    None => return,
                };
                let class = if layers.is_some() {
                    2
                } else {
                    u8::from(blend.is_some() || material.is_some())
                };
                let order = (sprite.map_or(0.0, |s| s.z), class);
                if top.is_some_and(|(best, _)| order < best)
                    || !camera.layers.intersects(layers.copied().unwrap_or_default())
                {
                    return;
                }
                let Some(part) = inside(t, size, pivot, point) else {
                    return;
                };
                // The parts of a slice aren't where they are in the image.
                if click.pixels
                    && slice.is_none()
                    && let Some(s) = sprite
                    && !seen(gfx, masks, s, part)
                {
                    return;
                }
                top = Some((order, e));
            });
        top.map(|(_, e)| (e, point))
    }

    /// The nearest model under window point `at` that can be clicked, but
    /// not `skip`.
    #[cfg(feature = "3d")]
    fn nearest_model(&mut self, at: Vec2, skip: Option<Entity>) -> Option<(Entity, Vec3)> {
        let camera = *self.scene3d.camera_at(at);
        let (from, dir) = camera.screen_ray(at);
        let assets = &self.gfx.assets3d;
        let mut best: Option<(f32, Entity)> = None;
        self.world
            .query::<(
                Entity,
                &crate::d3::Transform,
                &Clickable,
                Option<&crate::render::Model>,
                Option<&RenderLayers>,
            )>()
            .filter::<Without<Hidden>>()
            .for_each(|(e, t, click, model, layers)| {
                if Some(e) == skip || !camera.layers.intersects(layers.copied().unwrap_or_default()) {
                    return;
                }
                let (lo, hi) = if click.size != Vec3::ZERO {
                    (click.size * -0.5, click.size * 0.5)
                } else if let Some(b) = model.and_then(|m| assets.live_box(m.mesh.id)) {
                    b
                } else {
                    return;
                };
                let near = best.map_or(camera.far, |(t, _)| t);
                if let Some(d) = ray_box(t, (from, dir), lo, hi).map(|(d, _)| d.max(0.0))
                    && d < near
                {
                    best = Some((d, e));
                }
            });
        best.map(|(d, e)| (e, from + dir * d))
    }

    /// What can be clicked under window point `at`, but not `skip`.
    fn under(&mut self, at: Vec2, skip: Option<Entity>) -> Option<Hit> {
        crate::fog::without_hidden(self, |ctx| ctx.any_under(at, skip))
    }

    fn any_under(&mut self, at: Vec2, skip: Option<Entity>) -> Option<Hit> {
        if let Some((entity, point)) = self.top_sprite(at, false, skip) {
            return Some(Hit {
                entity,
                point: point.extend(0.0),
                flat: true,
            });
        }
        #[cfg(feature = "3d")]
        if let Some((entity, point)) = self.nearest_model(at, skip) {
            return Some(Hit {
                entity,
                point,
                flat: false,
            });
        }
        None
    }

    /// Engine side: what the mouse and the fingers do in the world now.
    pub(crate) fn update_pointer(&mut self) {
        let frame = self.time.frame();
        let again = self.pointer.frame.replace(frame) == Some(frame);
        if !again {
            self.pointer.happened.frame.clear();
            if !self.pointer.returning.is_empty() {
                let dt = self.time.frame_dt();
                self.pointer.go_back(&mut self.world, dt);
            }
        }
        // Nothing to click and nothing going on: nothing to do.
        let things = self.world.query::<&Clickable>().count() > 0;
        let mut presses = std::mem::take(&mut self.pointer.presses);
        if self.input.is_away() || self.input.dropped_all() {
            for p in presses.drain(..) {
                if let Some(h) = p.held {
                    self.let_go(&h, h.start);
                }
            }
        }
        let captured = self.input.mouse_captured();
        let mouse = if captured {
            crate::d2::View::camera_at(&self.camera, &self.views2d, self.input.mouse_pos())
                .screen_rect()
                .center()
        } else {
            self.input.mouse_pos()
        };
        let on_ui = self.ui.wants_pointer();
        let by_finger = self.input.pointer_is_finger();
        let dragged = presses.iter().find_map(|p| p.held).map(|h| h.entity);
        let over = (things && !on_ui && !by_finger && !self.input.is_away())
            .then(|| self.under(mouse, dragged))
            .flatten();
        self.pointer.hovered = over.map(|h| h.entity);

        // The mouse.
        for button in MouseButton::ALL {
            let by = By::Mouse(button);
            if self.input.mouse_pressed(button) && !on_ui && !by_finger {
                presses.retain(|p| p.by != by);
                presses.push(Press::new(by, mouse, over));
            }
            let Some(i) = presses.iter().position(|p| p.by == by) else {
                continue;
            };
            self.follow(&mut presses[i], mouse);
            if self.input.mouse_released(button) || !self.input.mouse_down(button) {
                let press = presses.swap_remove(i);
                self.release(press, over, !on_ui);
            }
        }
        // The fingers.
        if things && (!self.input.touches().is_empty() || presses.iter().any(|p| matches!(p.by, By::Finger(_)))) {
            self.fingers(&mut presses, on_ui);
        } else if things {
            self.taps(on_ui);
        }
        self.pointer.presses = presses;
        self.pointer_cursor(by_finger || captured);
    }

    fn fingers(&mut self, presses: &mut Vec<Press>, on_ui: bool) {
        self.pointer.touched = Some(self.time.frame());
        let fingers: Vec<(u64, Vec2, bool)> = self
            .input
            .touches()
            .iter()
            .map(|t| (t.id(), t.position(), t.claimed()))
            .collect();
        for (i, &(id, at, claimed)) in fingers.iter().enumerate() {
            let by = By::Finger(id);
            match presses.iter().position(|p| p.by == by) {
                Some(i) => self.follow(&mut presses[i], at),
                None => {
                    // The UI follows the first finger.
                    let blocked = claimed || if i == 0 { on_ui } else { self.ui.hit_test(at).is_some() };
                    let on = if blocked { None } else { self.under(at, None) };
                    presses.push(Press::new(by, at, on));
                }
            }
        }
        while let Some(i) = presses
            .iter()
            .position(|p| matches!(p.by, By::Finger(id) if fingers.iter().all(|f| f.0 != id)))
        {
            let press = presses.swap_remove(i);
            let skip = press.held.map(|h| h.entity);
            let over = self.under(press.at, skip);
            self.release(press, over, true);
        }
    }

    /// Taps so short that no frame saw the finger down.
    fn taps(&mut self, on_ui: bool) {
        // Not of a finger that was followed: that was a press.
        if self.pointer.touched == Some(self.time.frame()) {
            return;
        }
        let tap = |g: &Gesture| matches!(g, Gesture::Tap | Gesture::DoubleTap);
        let taps: Vec<Vec2> = self
            .input
            .gesture_events()
            .iter()
            .filter(|e| tap(&e.gesture))
            .map(|e| e.position)
            .collect();
        if !taps.is_empty() {
            self.pointer.touched = Some(self.time.frame());
        }
        for at in taps {
            if !on_ui && let Some(hit) = self.under(at, None) {
                self.click(hit, MouseButton::Left, at);
            }
        }
    }

    fn follow(&mut self, press: &mut Press, at: Vec2) {
        press.at = at;
        let far = match press.by {
            By::Mouse(_) => DRAG_MOUSE,
            By::Finger(_) => DRAG_FINGER,
        };
        let began = !press.moved && press.from.distance(at) > far;
        press.moved |= began;
        if began
            && press.by.button() == MouseButton::Left
            && let Some(on) = press.on
        {
            press.held = self.pick_up(on);
        }
        let Some(h) = press.held else { return };
        let world = &self.world;
        let gone = world.get::<Draggable>(h.entity).is_none()
            || world.has::<Hidden>(h.entity)
            || world.has::<Disabled>(h.entity)
            || crate::fog::hides(world, h.entity);
        if gone {
            if world.is_alive(h.entity) {
                self.let_go(&h, position(&self.world, h.entity).unwrap_or(h.start));
            }
            press.held = None;
            return;
        }
        if let Some(to) = self.carried(&h, press.from, at) {
            place(&mut self.world, h.entity, to);
        }
    }

    /// Where a held thing goes with the pointer at `at`; `None`: where it is.
    fn carried(&self, h: &Held, from: Vec2, at: Vec2) -> Option<Vec3> {
        #[cfg(feature = "3d")]
        if let Some((spot, normal)) = h.plane {
            let camera = self.scene3d.camera_at(from);
            let (eye, dir) = camera.screen_ray(at);
            let t = (spot - eye).dot(normal) / dir.dot(normal);
            // Up at the horizon there is no such place.
            let there = t.is_finite() && t > 0.0 && t < camera.far;
            return there.then(|| eye + dir * t + h.offset + normal * h.raise);
        }
        let camera = crate::d2::View::camera_at(&self.camera, &self.views2d, from);
        Some(camera.screen_to_world(at).extend(0.0) + h.offset)
    }

    fn pick_up(&mut self, on: Hit) -> Option<Held> {
        let drag = *self.world.get::<Draggable>(on.entity)?;
        let start = position(&self.world, on.entity)?;
        self.pointer.returning.retain(|r| r.entity != on.entity);
        let normal = drag.normal.normalize_or(Vec3::Y);
        if on.flat
            && let Some(s) = self.world.get_mut::<Sprite>(on.entity)
        {
            s.z += drag.raise;
        }
        Some(Held {
            entity: on.entity,
            start,
            offset: start - on.point,
            plane: (!on.flat).then_some((on.point, normal)),
            raise: drag.raise,
        })
    }

    /// Puts a held thing down at `at`, no higher than it was.
    fn let_go(&mut self, h: &Held, at: Vec3) {
        if h.plane.is_none()
            && let Some(s) = self.world.get_mut::<Sprite>(h.entity)
        {
            s.z -= h.raise;
        }
        place(&mut self.world, h.entity, at);
    }

    /// A button or a finger went up over `over`; `on_world`: not on the UI.
    fn release(&mut self, press: Press, over: Option<Hit>, on_world: bool) {
        if let Some(h) = press.held {
            let up = h.plane.map_or(Vec3::ZERO, |(_, normal)| normal * h.raise);
            let end = position(&self.world, h.entity).unwrap_or(h.start) - up;
            self.let_go(&h, end);
            let drop = Drop {
                entity: h.entity,
                onto: over.map(|o| o.entity).filter(|&o| on_world && o != h.entity),
                start: h.start,
                end,
            };
            self.pointer.happened.both(|happened| happened.drops.push(drop));
            return;
        }
        match (press.on, over) {
            (Some(on), Some(over)) if on.entity == over.entity && on_world => {
                self.click(over, press.by.button(), press.at);
            }
            (None, _) if press.moved => {
                if let By::Mouse(button) = press.by {
                    let rect = between(press.from, press.at);
                    self.pointer.happened.both(|h| h.boxes.push((button, rect)));
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, on: Hit, button: MouseButton, screen: Vec2) {
        let world = &self.world;
        let ids = world.components_of(on.entity).unwrap_or_default();
        let kinds = Kinds(
            ids.iter()
                .filter_map(|&id| world.component_info(id).type_id())
                .collect(),
        );
        let click = Click {
            entity: on.entity,
            button,
            screen,
            point: on.point,
        };
        self.pointer.happened.both(|h| {
            h.clicks.push(click);
            h.kinds.push(kinds.clone());
        });
    }

    /// Shows the hand over what can be clicked, and the game's own cursor
    /// elsewhere.
    fn pointer_cursor(&mut self, none: bool) {
        let p = &self.pointer;
        let want = match p.over {
            Some(_) if none => None,
            Some(_) if p.dragged().is_some() => Some(CursorIcon::Grabbing),
            Some(icon) if p.hovered.is_some() => Some(icon),
            _ => None,
        };
        if want != p.shown {
            self.pointer.shown = want;
            self.window.set_cursor_over(want);
        }
    }
}

impl Press {
    fn new(by: By, at: Vec2, on: Option<Hit>) -> Self {
        Self {
            by,
            from: at,
            at,
            on,
            moved: false,
            held: None,
        }
    }
}

/// Whether the sprite's picture can be seen at `part` of it (0 to 1 from the
/// top left). A picture without a file is all there.
fn seen(
    gfx: &crate::gfx::Graphics,
    masks: &mut std::collections::HashMap<u32, Option<Mask>>,
    s: &Sprite,
    part: Vec2,
) -> bool {
    let mask = masks
        .entry(s.texture.id)
        .or_insert_with(|| gfx.image_of(s.texture).map(|image| Mask::of(&image)));
    let Some(mask) = mask else { return true };
    let part = Vec2::new(
        if s.flip_x { 1.0 - part.x } else { part.x },
        if s.flip_y { 1.0 - part.y } else { part.y },
    );
    let region = s.region.unwrap_or(Rect {
        min: Vec2::ZERO,
        max: s.texture.size(),
    });
    // The file may be larger than the texture made of it.
    let scale = Vec2::new(mask.width as f32, mask.height as f32) / s.texture.size().max(Vec2::ONE);
    mask.seen((region.min + region.size() * part) * scale)
}

/// How far along the ray it goes into the box from `lo` to `hi` of `t` (below
/// 0 from inside), and how far out of it.
#[cfg(feature = "3d")]
pub(crate) fn ray_box(t: &crate::d3::Transform, (from, dir): (Vec3, Vec3), lo: Vec3, hi: Vec3) -> Option<(f32, f32)> {
    // Flat things still have two sides.
    let scale = t.scale.map(|s| if s.abs() < 1e-6 { 1e-6 } else { s });
    let turn = t.rotation.inverse();
    let (from, dir) = (turn * (from - t.position) / scale, turn * dir / scale);
    let (a, b) = ((lo - from) / dir, (hi - from) / dir);
    // Along a face, 0 / 0: inside it on that axis.
    let near = a.min(b).map(|v| if v.is_nan() { f32::NEG_INFINITY } else { v });
    let far = a.max(b).map(|v| if v.is_nan() { f32::INFINITY } else { v });
    let (near, far) = (near.max_element(), far.min_element());
    (near <= far && far >= 0.0).then_some((near, far))
}
