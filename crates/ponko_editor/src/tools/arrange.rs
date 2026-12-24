//! What moves the selection at once: in line with each other, equal gaps
//! between them, down to the ground, and one more copy as far on.

use ponko::prelude::*;

use super::gizmo::Ray;
use super::guides::Area;
use super::motion::{Motion, Pose};
use super::pick;
use crate::document::Id;
use crate::entities;
use crate::ids::Ids;
use crate::level::Level;
use crate::schema::Catalog;
use crate::view::Kind;

/// Where to put things in line, each by its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Start,
    Middle,
    End,
}

/// How far each of `areas` goes along `axis` to be in line with the first.
pub fn align(areas: &[Area], axis: usize, line: Line) -> Vec<f32> {
    let at = |area: &Area| match line {
        Line::Start => area.min[axis],
        Line::Middle => area.middle()[axis],
        Line::End => area.max[axis],
    };
    let to = areas.first().map_or(0.0, &at);
    areas.iter().map(|area| to - at(area)).collect()
}

/// How far each of `areas` goes along `axis` for equal gaps between them;
/// the two on the outside stay.
pub fn distribute(areas: &[Area], axis: usize) -> Vec<f32> {
    let mut by = vec![0.0; areas.len()];
    let mut order: Vec<usize> = (0..areas.len()).collect();
    order.sort_by(|&a, &b| areas[a].middle()[axis].total_cmp(&areas[b].middle()[axis]));
    let [first, .., last] = order[..] else { return by };
    let size = |i: usize| areas[i].max[axis] - areas[i].min[axis];
    let filled: f32 = order.iter().map(|&i| size(i)).sum();
    let room = areas[last].max[axis] - areas[first].min[axis] - filled;
    let gap = room / (order.len() - 1) as f32;
    let mut at = areas[first].min[axis];
    for i in order {
        by[i] = at - areas[i].min[axis];
        at += size(i) + gap;
    }
    by
}

/// What of the selection moves by itself, what was selected last first.
fn movable(level: &Level) -> Vec<Id> {
    let tops = entities::topmost(&level.doc, level.selection.ids());
    tops.into_iter().rev().filter(|id| !level.locked.contains(id)).collect()
}

/// Moves each of the selection by what `how` says for the boxes around
/// them, along `axis`.
pub fn in_line(level: &mut Level, verb: &str, how: impl FnOnce(&[Area]) -> Vec<f32>, axis: usize) {
    let tree = level.doc.tree();
    let Some(stage) = level.stage_now() else { return };
    let around = |id: Id| {
        pick::area(stage, tree.with_descendants(id)).or_else(|| {
            let at = stage.spot(id)?.flat?.position;
            Some(Area { min: at, max: at })
        })
    };
    let (ids, areas): (Vec<Id>, Vec<Area>) = movable(level)
        .into_iter()
        .filter_map(|id| Some((id, around(id)?)))
        .unzip();
    let by = how(&areas);
    let way = if axis == 0 { Vec3::X } else { Vec3::Y };
    let moves = ids.into_iter().zip(by).map(|(id, by)| (id, way * by)).collect();
    shift(level, verb, false, moves);
}

/// Moves each by its own amount, as one step.
fn shift(level: &mut Level, verb: &str, solid: bool, moves: Vec<(Id, Vec3)>) {
    let ids: Vec<Id> = moves.iter().map(|(id, _)| *id).collect();
    let label = format!("{verb}: {}", entities::describe(&level.doc, &ids));
    level.doc.edit(label, |tx| {
        for (id, by) in moves.into_iter().filter(|(_, by)| *by != Vec3::ZERO) {
            if let Some(at) = Pose::of(tx.doc(), id, solid) {
                Motion::Move(by).apply(&at).put(tx, id);
            }
        }
    });
}

/// Stands each of the selection on what is below it in 3D, else on the
/// ground at height 0. One that is sunk in comes up.
pub fn drop(level: &mut Level) {
    let tree = level.doc.tree();
    let Some(stage) = level.stage_now() else { return };
    let tops = movable(level);
    let all: Ids = tops.iter().flat_map(|&id| tree.with_descendants(id)).collect();
    let mut moves = Vec::new();
    for id in tops {
        let Some(at) = stage.spot(id).and_then(|s| s.solid) else {
            continue;
        };
        let own: Ids = tree.with_descendants(id).into_iter().collect();
        let [low, high] = pick::heights(stage, &own).unwrap_or([at.position.y; 2]);
        // From its middle: a figure is where its feet are, and those may be
        // in the ground.
        let middle = low + ((high - low) * 0.5).max(0.05);
        let down = Ray::new(vec3(at.position.x, middle, at.position.z), Vec3::NEG_Y);
        let below = pick::surface(&level.doc, stage, &down, |id| !all.contains(&id));
        // Under a terrain there is nothing: up onto it.
        let sunk = || {
            let above = Ray::new(vec3(at.position.x, middle + 1000.0, at.position.z), Vec3::NEG_Y);
            let terrain = |id| level.doc.component(id, "TerrainFile").is_some() && !all.contains(&id);
            pick::surface(&level.doc, stage, &above, terrain)
        };
        let ground = below.or_else(sunk).map_or(0.0, |(at, _)| at.y);
        moves.push((id, Vec3::Y * (ground - low)));
    }
    shift(level, "Drop", true, moves);
}

/// Copies the selection and moves the copies as far as the last ones were
/// dragged: a row of posts from the first two.
pub fn copy_again(level: &mut Level, catalog: &Catalog) {
    const COPY: u64 = 0x636f_7079;
    let Some(motion) = level.again else { return };
    let solid = level.camera.kind == Kind::Solid;
    entities::duplicate(level, catalog);
    level.doc.reopen(COPY);
    let ids = movable(level);
    level.doc.edit_merged("Copy Once More", COPY, |tx| {
        for id in ids {
            if let Some(at) = Pose::of(tx.doc(), id, solid) {
                motion.apply(&at).put(tx, id);
            }
        }
    });
    level.doc.seal();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, width: f32) -> Area {
        Area {
            min: vec2(x, 0.0),
            max: vec2(x + width, 10.0),
        }
    }

    #[test]
    fn the_first_one_says_where_the_line_is() {
        let areas = [area(100.0, 20.0), area(0.0, 10.0)];
        assert_eq!(align(&areas, 0, Line::Start), [0.0, 100.0]);
        assert_eq!(align(&areas, 0, Line::Middle), [0.0, 105.0]);
        assert_eq!(align(&areas, 0, Line::End), [0.0, 110.0]);
    }

    #[test]
    fn gaps_become_equal_whatever_the_sizes_and_the_order() {
        let areas = [area(90.0, 10.0), area(0.0, 20.0), area(22.0, 30.0)];
        assert_eq!(distribute(&areas, 0), [0.0, 0.0, 18.0], "20 to 40, 70 to 90");
        assert_eq!(distribute(&areas[..1], 0), [0.0]);
    }
}
