//! "I spawned it and I can't see it": why an entity isn't on the screen
//! ([`Ctx::why_not_visible`]).
//!
//! ```
//! use ponko::prelude::*;
//!
//! Game::new("Where is it?", 320, 240).run_headless_with(0, |ctx| {
//!     let crab = ctx.world.spawn((d2::Transform::default(),));
//!     println!("{}", ctx.why_not_visible(crab)); // it has nothing to draw
//! });
//! ```
//!
//! Maturity: [experimental](https://ponko.dev/guide/maturity.html#modules).
//!
//! What the drawing code skips, it skips without a word, for speed. The
//! checks here go through the same rules for one entity, when asked, so a new
//! rule there needs its reason here.

#![deny(missing_docs)]

use std::fmt;

use glam::Vec2;
use ponko_ecs::{Entity, World};

use crate::backdrop::Backdrop;
use crate::camera::{Rect, RenderLayers};
use crate::camera2d::Camera2D;
use crate::ctx::Ctx;
use crate::ecs::{Sprite, Transform2D};
use crate::hierarchy::{Disabled, EntityName, Hidden, WorldHierarchy as _};
use crate::particles2d::ParticleEmitter2D;
use crate::skeleton2d::Skeleton as Skeleton2D;
use crate::text2d::Text2D;
use crate::tilemap::{Parallax, TileMap, TileMapFile};

#[cfg(feature = "3d")]
mod solid;

/// Children looked at for an entity that has no picture of its own.
const MOST_CHILDREN: usize = 200;
/// Children whose reasons are listed.
const MOST_LISTED: usize = 3;

/// What keeps an entity off the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Why {
    /// It doesn't exist: despawned, or its commands aren't applied yet.
    Gone,
    /// It, or something above it, is switched off.
    Disabled,
    /// It, or something above it, is hidden.
    Hidden,
    /// The team on the screen doesn't see it in the fog of war.
    InFog,
    /// Nothing on it can be drawn.
    NothingToDraw,
    /// It has no transform, or one of the other dimension.
    NoTransform,
    /// A position, rotation or scale that isn't a number, or a scale of 0.
    BadTransform,
    /// Its color, material or fade is wholly see-through.
    Transparent,
    /// An emitter without a living particle.
    NoParticles,
    /// Its texture or mesh is gone, or has nothing in it.
    NoPicture,
    /// No camera shows its [`RenderLayers`].
    OffLayers,
    /// Nothing lights it, so it is black.
    Unlit,
    /// It is outside what the cameras show.
    OutOfView,
    /// It is smaller than a pixel.
    TooSmall,
}

/// One reason, in words.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Unseen {
    /// What kind of reason it is, for code.
    pub why: Why,
    /// What it is and what to do about it.
    pub text: String,
    /// The entity to change: the one asked about, or a parent or child of it.
    pub entity: Entity,
}

/// The answer of [`Ctx::why_not_visible`]. As text it is "visible", or the
/// reasons, one a line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Visibility {
    /// Everything that keeps it off the screen, the first to change first;
    /// none if it is on it.
    pub reasons: Vec<Unseen>,
    /// Where it is on the screen, in window pixels, as far as that is known.
    pub on_screen: Option<Rect>,
    /// What may still be wrong with a visible one: something lies over it, or
    /// its texture is gone.
    pub note: Option<String>,
}

impl Visibility {
    /// Whether a camera shows it.
    pub fn is_visible(&self) -> bool {
        self.reasons.is_empty()
    }

    fn unseen(reasons: Vec<Unseen>) -> Self {
        Self {
            reasons,
            ..Self::default()
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.is_visible() {
            for (i, reason) in self.reasons.iter().enumerate() {
                let line = if i == 0 { "" } else { "\n" };
                write!(f, "{line}{}", reason.text)?;
            }
            return Ok(());
        }
        write!(f, "visible")?;
        if let Some(rect) = self.on_screen {
            let (at, size) = (rect.center().round(), rect.size().round());
            write!(
                f,
                ", at {}, {} on the screen, {} x {} pixels",
                at.x, at.y, size.x, size.y
            )?;
        }
        if let Some(note) = &self.note {
            write!(f, ", but {note}")?;
        }
        Ok(())
    }
}

/// What the cameras make of one entity: each sees it at a place, or says why not.
struct Looks {
    reasons: Vec<Unseen>,
    on_screen: Option<Rect>,
}

/// # Finding out why something can't be seen
impl Ctx {
    /// Why `e` isn't on the screen: every reason there is, each with what to
    /// do. Works without a GPU too, so a test can ask; the inspector shows
    /// it for what is selected, and the developer console says it for
    /// `why <entity>`.
    ///
    /// The answer is about the world and the cameras as they are now. It
    /// costs nothing until it is asked for, and then looks at one entity.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Crabs", 800, 600).run_headless_with(1, |ctx| {
    ///     let texture = ctx.gfx.create_texture(16, 16, &[255; 1024]);
    ///     let far = d2::Transform::at(vec2(4000.0, 300.0));
    ///     let crab = ctx.world.spawn((far, Sprite::new(texture)));
    ///
    ///     let why = ctx.why_not_visible(crab);
    ///     assert!(!why.is_visible());
    ///     assert!(why.to_string().contains("right of what the camera shows"), "{why}");
    /// });
    /// ```
    pub fn why_not_visible(&mut self, e: Entity) -> Visibility {
        if !self.world.is_alive(e) {
            return Visibility::unseen(vec![Unseen {
                why: Why::Gone,
                text: "it doesn't exist: it was despawned, or `commands` spawned it and are applied after this system"
                    .into(),
                entity: e,
            }]);
        }
        let mut switched = switched_off(&self.world, e);
        let own = self.looks(e);
        let mut seen = match own {
            Some(looks) => Visibility {
                reasons: looks.reasons,
                on_screen: looks.on_screen,
                note: None,
            },
            None => self.children_seen(e),
        };
        switched.append(&mut seen.reasons);
        seen.reasons = switched;
        if seen.is_visible() {
            seen.note = self.note(e, seen.on_screen);
        } else {
            seen.on_screen = None;
        }
        seen
    }

    /// Of an entity with a picture of its own.
    fn looks(&mut self, e: Entity) -> Option<Looks> {
        let flat = self.looks_flat(e);
        #[cfg(feature = "3d")]
        let flat = match (flat, self.looks_solid(e)) {
            // One picture that is seen is enough.
            (Some(flat), Some(solid)) if solid.reasons.is_empty() || flat.reasons.is_empty() => {
                Some(if flat.reasons.is_empty() { flat } else { solid })
            }
            (Some(mut flat), Some(mut solid)) => {
                flat.reasons.append(&mut solid.reasons);
                Some(flat)
            }
            (flat, solid) => flat.or(solid),
        };
        flat
    }

    /// Of one that has none: what hangs off it may have.
    fn children_seen(&mut self, e: Entity) -> Visibility {
        let below: Vec<Entity> = self.world.descendants(e).take(MOST_CHILDREN).collect();
        let (mut shown, mut on_screen, mut unseen) = (0, None::<Rect>, Vec::new());
        for child in below {
            let Some(mut looks) = self.looks(child) else { continue };
            // What switches `e` off is said once.
            let mut off = switched_off(&self.world, child);
            off.retain(|reason| reason.entity != e && self.world.ancestors(e).all(|a| a != reason.entity));
            off.append(&mut looks.reasons);
            if off.is_empty() {
                shown += 1;
                on_screen = match (on_screen, looks.on_screen) {
                    (Some(a), Some(b)) => Some(Rect {
                        min: a.min.min(b.min),
                        max: a.max.max(b.max),
                    }),
                    (a, b) => a.or(b),
                };
            } else {
                unseen.push((child, off));
            }
        }
        if shown > 0 {
            return Visibility {
                on_screen,
                ..Visibility::default()
            };
        }
        if unseen.is_empty() {
            return Visibility::unseen(vec![nothing_to_draw(&self.world, e)]);
        }
        let count = unseen.len();
        let mut reasons = Vec::new();
        for (child, off) in unseen.into_iter().take(MOST_LISTED) {
            let name = called(&self.world, child);
            reasons.extend(off.into_iter().map(|mut reason| {
                reason.text = format!("{name}, which hangs off it: {}", reason.text);
                reason
            }));
        }
        if count > MOST_LISTED
            && let Some(last) = reasons.last_mut()
        {
            last.text += &format!(" ({} more under it aren't seen either)", count - MOST_LISTED);
        }
        Visibility::unseen(reasons)
    }

    fn looks_flat(&mut self, e: Entity) -> Option<Looks> {
        let world = &self.world;
        let sprite = world.get::<Sprite>(e).copied();
        let skeleton = world.has::<Skeleton2D>(e);
        let tiles = world.get::<TileMap>(e);
        let file = world.has::<TileMapFile>(e);
        // It repeats, or goes along with the camera.
        let everywhere = file
            || world.has::<Backdrop>(e)
            || tiles.is_some_and(|m| m.parallax != Vec2::ONE || m.repeat_x || m.repeat_y);
        let mut reasons = Vec::new();
        let mut say = |why, text: String| reasons.push(Unseen { why, text, entity: e });
        let kind = if sprite.is_some() {
            "Sprite"
        } else if let Some(text) = world.get::<Text2D>(e) {
            if text.text.trim().is_empty() {
                say(Why::NoPicture, "its text is empty".into());
            }
            if text.color.a <= 0.0 {
                say(Why::Transparent, transparent("Text", "color"));
            }
            "Text"
        } else if let Some(emitter) = world.get::<ParticleEmitter2D>(e) {
            let s = emitter.settings();
            if emitter.particles.is_empty() {
                say(Why::NoParticles, no_particles(s.rate, s.burst));
            }
            "ParticleEmitter"
        } else if skeleton {
            "Skeleton"
        } else if let Some(map) = tiles {
            if map.color.a <= 0.0 {
                say(Why::Transparent, transparent("TileMap", "color"));
            }
            if map.tiles.iter().all(|tile| *tile == TileMap::EMPTY) {
                say(Why::NoPicture, "all tiles of its TileMap are empty: `set` some".into());
            }
            "TileMap"
        } else if file {
            "TileMapFile"
        } else {
            return None;
        };
        let transform = world.get::<Transform2D>(e).copied();
        if transform.is_none() {
            #[cfg(feature = "3d")]
            let other = world.has::<crate::d3::Transform>(e);
            #[cfg(not(feature = "3d"))]
            let other = false;
            say(Why::NoTransform, no_transform(kind, "d2", other.then_some("d3")));
        }
        if let Some(s) = &sprite {
            if s.color.to_rgba8()[3] == 0 {
                say(Why::Transparent, transparent("Sprite", "color"));
            }
            let slice = world.get::<crate::d2::SpriteSlice>(e);
            let size = crate::sprite_slice::sprite_box(&self.gfx.resized, s, slice).size();
            if size.x == 0.0 || size.y == 0.0 {
                let text = format!(
                    "its picture is {} x {} pixels: look at the `region` of its Sprite",
                    size.x, size.y
                );
                say(Why::NoPicture, text);
            }
        }
        reasons.extend(bad_transform(world, e));
        let Some(t) = transform.filter(|_| reasons.iter().all(|r| r.why != Why::BadTransform)) else {
            return Some(Looks {
                reasons,
                on_screen: None,
            });
        };
        // What it covers, around its place; not known for all.
        let half = match &sprite {
            Some(s) => {
                let slice = world.get::<crate::d2::SpriteSlice>(e);
                Some(turned(&t, crate::sprite_slice::sprite_box(&self.gfx.resized, s, slice)))
            }
            // Its turn and size don't count.
            None => tiles.map(TileMap::bounds),
        };
        let layers = world.get::<RenderLayers>(e).copied().unwrap_or_default();
        let parallax = world.get::<Parallax>(e).copied();
        let mut views = Vec::new();
        let mut index = 0;
        while let Some((_, camera)) = self.view2d(index) {
            index += 1;
            views.push(camera);
        }
        let (mut on_screen, mut outside) = (None, Vec::new());
        let mut on_layer = false;
        for camera in views.iter().filter(|c| c.layers.intersects(layers)) {
            on_layer = true;
            let shift = parallax.map_or(Vec2::ZERO, |p| p.shift(camera.visible_rect().center()));
            match seen_flat(camera, t.position + shift, half) {
                Ok(rect) => {
                    on_screen = Some(rect);
                    break;
                }
                Err(why) => outside.push(why),
            }
        }
        if !on_layer {
            reasons.push(off_layers(e, layers));
        } else if on_screen.is_none() && !everywhere {
            reasons.extend(each_view(e, outside));
        }
        Some(Looks { reasons, on_screen })
    }

    /// What may be wrong with a visible entity.
    fn note(&mut self, e: Entity, on_screen: Option<Rect>) -> Option<String> {
        let texture = self.world.get::<Sprite>(e).map(|s| s.texture.id);
        if texture.is_some_and(|id| !self.gfx.textures_live.contains(id)) {
            return Some("its texture was freed, so it is drawn white: load it again".into());
        }
        let at = on_screen?.center();
        if let Some(id) = self.ui.hit_test(at) {
            let name = self.ui.name(id);
            let name = name.map_or_else(|| "the interface".into(), |n| format!("`{n}` of the interface"));
            return Some(format!("{name} may cover it"));
        }
        let z = self.world.get::<Sprite>(e)?.z;
        let (over, _) = self.top_sprite(at, true, Some(e))?;
        let s = self.world.get::<Sprite>(over)?;
        (s.z > z && s.color.a >= 1.0)
            .then(|| format!("{} (z {} over its {z}) may cover it", called(&self.world, over), s.z))
    }
}

/// `e` by its name, or its number.
fn called(world: &World, e: Entity) -> String {
    match world.get::<EntityName>(e) {
        Some(name) if !name.0.is_empty() => name.0.clone(),
        _ => format!("entity {}", e.to_bits()),
    }
}

/// Whether `e` is disabled or hidden, and where that is set.
fn switched_off(world: &World, e: Entity) -> Vec<Unseen> {
    let mut out = Vec::new();
    let mut look = |why, word: &str, call: &str, off: &dyn Fn(Entity) -> Option<bool>| {
        if off(e).is_none() {
            return;
        }
        // The highest one that is off itself: nothing under it shows before.
        let line = std::iter::once(e).chain(world.ancestors(e));
        let at = line.filter(|&a| off(a) == Some(true)).last().unwrap_or(e);
        let who = if at == e {
            "it".into()
        } else {
            format!("its parent {}", called(world, at))
        };
        let text = format!("{who} is {word}: `ctx.world.{call}(entity, false)` switches it on");
        out.push(Unseen { why, text, entity: at });
    };
    look(Why::Disabled, "disabled", "set_disabled", &|e| {
        world.get::<Disabled>(e).map(|d| d.itself)
    });
    look(Why::Hidden, "hidden", "set_hidden", &|e| {
        world.get::<Hidden>(e).map(|h| h.itself)
    });
    if crate::fog::hides(world, e) {
        out.push(Unseen {
            why: Why::InFog,
            text: "nobody of the team on the screen sees it in the fog of war: `FogPicture` says whose fog is shown"
                .into(),
            entity: e,
        });
    }
    out
}

fn nothing_to_draw(world: &World, e: Entity) -> Unseen {
    let ids = world.components_of(e).unwrap_or_default();
    let mut holds = None;
    for &id in ids {
        let name = crate::reflect::name_of(world, id);
        let schema = crate::reflect::component_schema(world, &name).to_string();
        let what = [("image", "a texture", "Sprite"), ("model", "a mesh", "Model")];
        for (kind, thing, part) in what {
            if schema.contains(&format!("\"x-ponko-asset\":\"{kind}\"")) {
                holds = Some(format!(
                    "{name} holds {thing}, but a component of the game isn't drawn by itself: put a `{part}` with it on \
                     the entity"
                ));
            }
        }
    }
    let lamp = [
        "PointLight2D",
        "SpotLight2D",
        "DirectionalLight2D",
        "PointLight3D",
        "SpotLight3D",
    ];
    let text = if let Some(holds) = holds {
        format!("nothing on it can be drawn. {holds}")
    } else if ids
        .iter()
        .any(|&id| lamp.contains(&crate::reflect::name_of(world, id).as_str()))
    {
        "a light has no picture: only what it shines on is seen".into()
    } else {
        "nothing on it can be drawn: give it a `Sprite` in 2D or a `Model` in 3D (what your code draws at its place \
         with `ctx.gfx.draw` isn't known here)"
            .into()
    };
    Unseen {
        why: Why::NothingToDraw,
        text,
        entity: e,
    }
}

fn no_transform(kind: &str, wants: &str, has: Option<&str>) -> String {
    match has {
        Some(has) => format!(
            "it has a `{has}::Transform`, but a {kind} is placed by a `{wants}::Transform`: both are called Transform, \
             so write which"
        ),
        None => format!("it has no place: a {kind} needs a `{wants}::Transform`"),
    }
}

fn transparent(kind: &str, what: &str) -> String {
    format!("the {what} of its {kind} is see-through: its alpha is 0")
}

fn no_particles(rate: f32, burst: usize) -> String {
    if rate <= 0.0 && burst == 0 {
        "it emits nothing: its `rate` and `burst` are 0".into()
    } else {
        "none of its particles lives now: it has just begun, has stopped, or its `duration` is over".into()
    }
}

/// The highest of `e` and what it hangs off whose place can't be drawn at.
fn bad_transform(world: &World, e: Entity) -> Option<Unseen> {
    let line = std::iter::once(e).chain(world.ancestors(e));
    let (at, what) = line
        .filter_map(|a| {
            let flat = world.get::<Transform2D>(a).and_then(|t| {
                let numbers = t.position.is_finite() && t.rotation.is_finite() && t.scale.is_finite();
                wrong(numbers, t.scale.x == 0.0 || t.scale.y == 0.0)
            });
            #[cfg(feature = "3d")]
            let flat = flat.or_else(|| {
                let t = world.get::<crate::d3::Transform>(a)?;
                let numbers = t.position.is_finite() && t.rotation.is_finite() && t.scale.is_finite();
                // With one side of 0 it is flat, and still seen.
                let zeros = t.scale.to_array().iter().filter(|s| **s == 0.0).count();
                wrong(numbers, zeros > 1)
            });
            flat.map(|what| (a, what))
        })
        .last()?;
    let whose = if at == e {
        "its".into()
    } else {
        format!("the {}'s", called(world, at))
    };
    Some(Unseen {
        why: Why::BadTransform,
        text: format!("{whose} transform {what}"),
        entity: at,
    })
}

fn wrong(numbers: bool, zero: bool) -> Option<&'static str> {
    if !numbers {
        Some("isn't a number (NaN or infinite): look for a division by 0 or a normalized zero vector")
    } else if zero {
        Some("has a scale of 0, so nothing is left of it: 1 is its full size")
    } else {
        None
    }
}

fn off_layers(e: Entity, layers: RenderLayers) -> Unseen {
    let on: Vec<String> = (0..32)
        .filter(|n| layers.0 >> n & 1 == 1)
        .map(|n| n.to_string())
        .collect();
    let text = if on.is_empty() {
        "it is on no layer: its RenderLayers are 0".into()
    } else {
        let s = if on.len() == 1 { "" } else { "s" };
        format!(
            "it is on layer{s} {}, which no camera shows: change its RenderLayers or a camera's `layers`",
            on.join(", ")
        )
    };
    Unseen {
        why: Why::OffLayers,
        text,
        entity: e,
    }
}

/// One reason for each view that doesn't show it, named when there are more.
fn each_view(e: Entity, outside: Vec<(Why, String)>) -> Vec<Unseen> {
    let several = outside.len() > 1;
    let each = outside.into_iter().enumerate();
    each.map(|(i, (why, text))| Unseen {
        why,
        text: if several {
            format!("view {}: {text}", i + 1)
        } else {
            text
        },
        entity: e,
    })
    .collect()
}

/// The box around `area` (around the origin) once `t` scales and turns it.
fn turned(t: &Transform2D, area: Rect) -> Rect {
    let turn = Vec2::from_angle(t.rotation);
    let corners = [
        area.min,
        Vec2::new(area.max.x, area.min.y),
        area.max,
        Vec2::new(area.min.x, area.max.y),
    ];
    let corners = corners.map(|c| turn.rotate(c * t.scale));
    let min = corners.into_iter().fold(Vec2::INFINITY, Vec2::min);
    let max = corners.into_iter().fold(Vec2::NEG_INFINITY, Vec2::max);
    Rect { min, max }
}

/// Where `camera` shows what covers `around` at `at`, or why it doesn't.
/// Without `around` its size isn't known: only far outside counts then.
fn seen_flat(camera: &Camera2D, at: Vec2, around: Option<Rect>) -> Result<Rect, (Why, String)> {
    let view = camera.visible_rect();
    let known = around.unwrap_or(Rect {
        min: -view.size(),
        max: view.size(),
    });
    let (min, max) = (at + known.min, at + known.max);
    // Positive outside, on the axis and to the side it says.
    let (left, right) = (view.min.x - max.x, min.x - view.max.x);
    let (above, below) = (view.min.y - max.y, min.y - view.max.y);
    let mut ways = Vec::new();
    for (far, way) in [
        (left, "left of"),
        (right, "right of"),
        (above, "above"),
        (below, "below"),
    ] {
        if far > 0.0 {
            ways.push(format!("{} units {way}", number(far)));
        }
    }
    if !ways.is_empty() {
        return Err((
            Why::OutOfView,
            format!(
                "it is {} what the camera shows: it is at {}, {}, and the camera shows {}, {} to {}, {}",
                ways.join(" and "),
                number(at.x),
                number(at.y),
                number(view.min.x),
                number(view.min.y),
                number(view.max.x),
                number(view.max.y),
            ),
        ));
    }
    let Some(around) = around else {
        let at = camera.world_to_screen(at);
        return Ok(Rect { min: at, max: at });
    };
    let size = around.size() * camera.zoom;
    if size.max_element() < 1.0 {
        return Err((
            Why::TooSmall,
            format!(
                "it is smaller than a pixel: {:.2} x {:.2}. Its scale or the camera's zoom ({}) is too small",
                size.x, size.y, camera.zoom
            ),
        ));
    }
    Ok(Rect {
        min: camera.world_to_screen(min),
        max: camera.world_to_screen(max),
    })
}

/// A distance as people write it: `3,200`, `12.5`, `0.25`.
fn number(n: f32) -> String {
    let size = n.abs();
    if size < 10.0 {
        return format!("{}", (n * 100.0).round() / 100.0);
    }
    if size < 100.0 {
        return format!("{}", (n * 10.0).round() / 10.0);
    }
    let digits = format!("{:.0}", size);
    let mut out = String::from(if n < 0.0 { "-" } else { "" });
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_read_well() {
        for (n, text) in [
            (3200.4, "3,200"),
            (-1_234_567.0, "-1,234,567"),
            (12.55, "12.6"),
            (0.251, "0.25"),
            (100.0, "100"),
        ] {
            assert_eq!(number(n), text);
        }
    }
}
