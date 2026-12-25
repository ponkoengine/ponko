//! Puts what is pinned to things in the world where a camera sees them.

use std::collections::HashMap;

use glam::{Vec2, Vec3};
use ponko_ecs::{Entity, World};

use super::pin::{Pinned, Shown};
use super::{BehindWalls, Ui, UiId};
use crate::camera::Rect;
use crate::ctx::Ctx;

/// How far away something in 3D can be and still have its tag, unless the pin
/// says otherwise.
const FAR: f32 = 40.0;
/// It fades over this last part of the distance.
const FADE: f32 = 0.2;
/// With `scale_with_distance`: full size up to here, in world units, and
/// never smaller than this.
const FULL_SIZE_UP_TO: f32 = 8.0;
const SMALLEST: f32 = 0.4;
/// How many rays look for walls in a frame; the pins take turns.
#[cfg(feature = "physics3d")]
const RAYS: usize = 10;
/// How opaque a tag behind a wall is with [`BehindWalls::Fade`].
const BEHIND: f32 = 0.35;
/// Tags kept apart go up by at most this many rows.
const ROWS: usize = 3;
/// The last part of a timed tag's life it fades in.
const LAST_PART: f32 = 0.35;

/// Something in the world as a camera sees it.
struct Sight {
    /// In window pixels; far outside for what is behind the camera.
    at: Vec2,
    view: Rect,
    distance: f32,
    behind: bool,
}

/// How view `view` sees `point`; `None` if there is no such view.
fn sight(ctx: &Ctx, point: Vec3, deep: bool, view: usize) -> Option<Sight> {
    #[cfg(feature = "3d")]
    if deep {
        let camera = match view.checked_sub(1) {
            None => &ctx.scene3d.camera,
            Some(v) => &ctx.scene3d.views.get(v)?.camera,
        };
        let rect = camera.screen_rect();
        let from = point - camera.position;
        let on_screen = camera.world_to_screen(point);
        let at = on_screen.unwrap_or_else(|| {
            // Behind: the way to turn. Right behind, down.
            let side = camera.rotation.inverse() * from;
            let way = Vec2::new(side.x, -side.y).try_normalize().unwrap_or(Vec2::Y);
            rect.center() + way * 1e5
        });
        return Some(Sight {
            at,
            view: rect,
            distance: from.length(),
            behind: on_screen.is_none(),
        });
    }
    let _ = deep;
    let camera = match view.checked_sub(1) {
        None => &ctx.camera,
        Some(v) => &ctx.views2d.get(v)?.camera,
    };
    Some(Sight {
        at: camera.world_to_screen(point.truncate()),
        view: camera.screen_rect(),
        distance: 0.0,
        behind: false,
    })
}

/// Where `entity` is drawn, and whether that is in 3D.
fn place_of(world: &World, entity: Entity) -> Option<(Vec3, bool)> {
    #[cfg(feature = "3d")]
    if let Some(t) = world.get::<crate::d3::Transform>(entity) {
        return Some((t.position, true));
    }
    let t = world.get::<crate::d2::Transform>(entity)?;
    Some((t.position.extend(0.0), false))
}

fn is_off(world: &World, entity: Entity) -> bool {
    use crate::hierarchy::{Disabled, Hidden};
    world.has::<Hidden>(entity) || world.has::<Disabled>(entity) || crate::fog::hides(world, entity)
}

/// Whether something solid is between view `view`'s camera and `point`.
#[cfg(feature = "physics3d")]
fn walled(ctx: &Ctx, point: Vec3, entity: Entity, view: usize, hits: &mut Vec<crate::d3::Hit>) -> bool {
    let camera = match view.checked_sub(1) {
        None => &ctx.scene3d.camera,
        Some(v) => match ctx.scene3d.views.get(v) {
            Some(v) => &v.camera,
            None => return false,
        },
    };
    let way = point - camera.position;
    ctx.physics3d
        .cast_ray_all(camera.position, way, way.length(), Default::default(), hits);
    hits.iter()
        .any(|h| h.normal != Vec3::ZERO && !crate::hierarchy::hangs_off(&ctx.world, h.entity, entity))
}

/// `at` moved into `room` along the line to its middle, and the way it was
/// moved from; `None` if it is inside.
fn held_at_edge(at: Vec2, room: Rect) -> Option<(Vec2, Vec2)> {
    let (middle, half) = (room.center(), (room.size() * 0.5).max(Vec2::ONE));
    let way = at - middle;
    let over = (way.abs() / half).max_element();
    (over > 1.0).then(|| (middle + way / over, way))
}

/// After the frame's systems and cameras, before the UI is drawn: makes and
/// removes the tags of [`Ui::pin_each`], and says where every pinned node is.
/// `layout`: nothing draws after this, so the UI is laid out here.
///
/// The UI is told of a change only when a tag shows elsewhere or otherwise
/// than in the frame before, so tags over things at rest cost it nothing.
pub(crate) fn follow_world(ctx: &mut Ctx, layout: bool) {
    if ctx.ui.pins.nodes.is_empty() && ctx.ui.pins.each.is_empty() {
        return;
    }
    let mut each = std::mem::take(&mut ctx.ui.pins.quiet().each);
    for run in &mut each {
        run(&mut ctx.ui, &mut ctx.world);
    }
    each.append(&mut ctx.ui.pins.quiet().each);
    ctx.ui.pins.quiet().each = each;

    let mut nodes = std::mem::take(&mut ctx.ui.pins.quiet().nodes);
    nodes.retain(|&id, _| ctx.ui.node(id).is_some());
    // Every one of them: they get their sizes together.
    let mut fresh = false;
    for p in nodes.values_mut() {
        fresh |= std::mem::take(&mut p.fresh);
    }
    if fresh {
        ctx.ui.layout(ctx.window_size());
    }
    let dt = ctx.time.frame_dt();
    let (scale, safe) = (ctx.ui.scale(), ctx.ui.safe_area);
    let mut arrows = std::mem::take(&mut ctx.ui.pins.quiet().arrows);
    arrows.retain(|&id, _| ctx.ui.node(id).is_some());
    let mut turned: Vec<(UiId, f32)> = Vec::new();
    let mut over: Vec<UiId> = Vec::new();
    #[cfg(feature = "physics3d")]
    look_for_walls(ctx, &mut nodes);

    for (&id, p) in &mut nodes {
        let pin = p.pin;
        p.was = p.shown.take();
        if let Some(arrow) = pin.arrow {
            arrows.insert(arrow, false);
        }
        p.age += dt;
        let there = ctx.world.is_alive(pin.entity);
        if there {
            p.last = place_of(&ctx.world, pin.entity).or(p.last);
        } else {
            p.gone += dt;
        }
        let ended = pin.seconds.is_some_and(|s| p.age >= s);
        if ended || !there && pin.seconds.is_none() && (p.gone > pin.keep || pin.keep <= 0.0) {
            over.push(id);
            continue;
        }
        let Some((at, deep)) = p.last else { continue };
        if there && is_off(&ctx.world, pin.entity) {
            continue;
        }
        let Some(seen) = sight(ctx, at + pin.offset, deep, pin.view) else {
            continue;
        };
        if !seen.at.is_finite() {
            continue;
        }
        p.distance = seen.distance;
        let mut opacity = 1.0;
        let far = pin
            .max_distance
            .unwrap_or(if pin.at_edges.is_some() { f32::INFINITY } else { FAR });
        if deep && far.is_finite() {
            opacity *= ((far - seen.distance) / (far * FADE).max(1e-3)).clamp(0.0, 1.0);
        }
        if p.walled {
            opacity *= match pin.behind_walls {
                BehindWalls::Show => 1.0,
                BehindWalls::Fade => BEHIND,
                BehindWalls::Hide => 0.0,
            };
        }
        if let Some(seconds) = pin.seconds {
            opacity *= ((seconds - p.age) / (seconds * LAST_PART).max(1e-3)).clamp(0.0, 1.0);
        }
        if opacity <= 0.0 {
            continue;
        }
        let near = if deep && pin.scale_with_distance && seen.distance > FULL_SIZE_UP_TO {
            (FULL_SIZE_UP_TO / seen.distance).max(SMALLEST)
        } else {
            1.0
        };
        let size = ctx.ui.laid_out(id);
        let (mut at, mut on_edge) = (seen.at, false);
        if let Some(margin) = pin.at_edges {
            let mut room = seen.view;
            if let Some(safe) = safe {
                room.min = room.min.max(safe.min);
                room.max = room.max.min(safe.max);
            }
            // Where its anchor can be with all of it inside.
            room.min += Vec2::splat(margin * scale) + pin.anchor * size;
            room.max -= Vec2::splat(margin * scale) + (Vec2::ONE - pin.anchor) * size;
            if let Some((held, way)) = held_at_edge(at, room) {
                (at, on_edge) = (held, true);
                if let Some(arrow) = pin.arrow {
                    arrows.insert(arrow, true);
                    turned.push((arrow, way.y.atan2(way.x)));
                }
            }
        } else {
            let corner = at - pin.anchor * size;
            let outside = (corner + size).cmplt(seen.view.min).any() || corner.cmpgt(seen.view.max).any();
            if seen.behind || outside {
                continue;
            }
        }
        p.shown = Some(Shown {
            at,
            view: seen.view,
            scale: near,
            opacity,
            lift: 0.0,
            held: on_edge,
        });
    }
    for id in over {
        nodes.remove(&id);
        ctx.ui.remove(id);
    }
    for (arrow, angle) in turned {
        ctx.ui.set_rotation(arrow, angle);
    }

    // From far to near, the order they are drawn in.
    let layer = ctx.ui.pins.layer.and_then(|id| ctx.ui.node(id));
    let children = layer.map_or(Vec::new(), |n| n.children.clone());
    let mut order = children.clone();
    let distance = |id: &UiId| nodes.get(id).map_or(0.0, |p| p.distance);
    order.sort_by(|a, b| distance(b).total_cmp(&distance(a)));
    keep_apart(&ctx.ui, &mut nodes, &order);
    // The layout for the sizes didn't know where the pins are.
    let moved = fresh || nodes.values().any(|p| p.shown != p.was);
    if moved || ctx.ui.pins.children != children || ctx.ui.pins.order != order {
        ctx.ui.pins.mark();
    }
    let pins = ctx.ui.pins.quiet();
    (pins.children, pins.order) = (children, order);
    (pins.nodes, pins.arrows) = (nodes, arrows);
    if layout {
        ctx.ui.layout(ctx.window_size());
    }
}

/// Moves tags up that would cover a nearer one.
fn keep_apart(ui: &Ui, nodes: &mut HashMap<UiId, Pinned>, order: &[UiId]) {
    let mut taken: Vec<Rect> = Vec::new();
    for id in order.iter().rev() {
        let Some(p) = nodes.get_mut(id).filter(|p| p.pin.keep_apart) else {
            continue;
        };
        let Some(shown) = &mut p.shown else { continue };
        let size = ui.laid_out(*id);
        let corner = shown.at - p.pin.anchor * size;
        let at = |lift: f32| Rect {
            min: corner - Vec2::new(0.0, lift),
            max: corner - Vec2::new(0.0, lift) + size,
        };
        let free = |r: &Rect| {
            let crosses = |t: &Rect| r.min.cmplt(t.max).all() && t.min.cmplt(r.max).all();
            !taken.iter().any(crosses)
        };
        let row = (0..=ROWS).find(|&row| free(&at(row as f32 * size.y)));
        shown.lift = row.unwrap_or(0) as f32 * size.y;
        taken.push(at(shown.lift));
    }
}

/// A few of the pins that ask for it look for a wall in front of them.
#[cfg(feature = "physics3d")]
fn look_for_walls(ctx: &mut Ctx, nodes: &mut HashMap<UiId, Pinned>) {
    let mut asking: Vec<UiId> = nodes
        .iter()
        .filter(|(_, p)| p.pin.behind_walls != BehindWalls::Show && p.last.is_none_or(|(_, deep)| deep))
        .map(|(&id, _)| id)
        .collect();
    if asking.is_empty() {
        return;
    }
    asking.sort_unstable_by_key(|id| id.bits());
    let first = ctx.ui.pins.turn % asking.len();
    let mut hits = Vec::new();
    for i in 0..RAYS.min(asking.len()) {
        let Some(p) = nodes.get_mut(&asking[(first + i) % asking.len()]) else {
            continue;
        };
        if let Some((at, true)) = place_of(&ctx.world, p.pin.entity) {
            p.walled = walled(ctx, at + p.pin.offset, p.pin.entity, p.pin.view, &mut hits);
        }
    }
    ctx.ui.pins.quiet().turn = first + RAYS;
}
