//! Imported deform timelines and clipping attachments, checked where
//! they land: the vertices drawn. Expected values are worked out in
//! Spine's y-up space, then mirrored to Ponko's (x, -y).
use std::sync::Arc;

use glam::{Vec2, vec2};

use crate::ecs::Transform2D;
use crate::render::batch::DrawList;
use crate::skeleton2d::draw::{Scratch, draw};
use crate::skeleton2d::{Skeleton, SkeletonData};

fn load(text: &str) -> Skeleton {
    let data = SkeletonData::from_spine_json(text, "deform.json").unwrap();
    assert_eq!(data.warnings(), [] as [String; 0]);
    let mut s = Skeleton::new(Arc::new(data));
    s.play("a");
    s.update(0.0);
    s
}

/// The positions drawn for `s` at `seconds` into its clip.
fn drawn(s: &mut Skeleton, seconds: f32) -> Vec<Vec2> {
    s.set_normalized_time(seconds / s.data().clips()[0].duration);
    s.update(0.0);
    let mut list = DrawList::default();
    draw(
        &mut list,
        &mut Scratch::default(),
        &Default::default(),
        &Transform2D::default(),
        s,
        0,
    );
    list.finish().0.iter().map(|v| Vec2::from(v.pos)).collect()
}

fn near(a: &[Vec2], b: &[Vec2]) {
    assert_eq!(a.len(), b.len(), "{a:?} != {b:?}");
    for (x, y) in a.iter().zip(b) {
        assert!(x.distance(*y) < 1e-4, "{a:?} != {b:?}");
    }
}

/// Bone `b` at (10, 0) on the root; slot `s` on it showing mesh `m`:
/// three vertices, (0, 0), (10, 0) and (0, 10) in b's space.
const MESH: &str = r#""bones": [{ "name": "root" }, { "name": "b", "parent": "root", "x": 10 }],
    "slots": [{ "name": "s", "bone": "b", "attachment": "m" }],
    "skins": [{ "name": "default", "attachments": { "s": { "m": { "type": "mesh",
        "uvs": [0, 0, 1, 0, 0, 1], "triangles": [0, 1, 2], "vertices": [0, 0, 10, 0, 0, 10] } } } }]"#;

#[test]
fn spine_4_deform_keys_move_mesh_vertices_by_their_offsets() {
    // Key 0: from float 2 on, (5, 5): vertex 1 moves 5 right and 5 up.
    // Key 1 s: no vertices, back to rest. Half way: (2.5, 2.5).
    let mut s = load(&format!(
        r#"{{ "skeleton": {{ "spine": "4.2.0" }}, {MESH},
           "animations": {{ "a": {{ "attachments": {{ "default": {{ "s": {{ "m": {{ "deform": [
             {{ "time": 0, "offset": 2, "vertices": [5, 5] }}, {{ "time": 1 }} ] }} }} }} }} }} }} }}"#
    ));
    // At rest the mesh is at (10, 0), (20, 0), (10, -10).
    near(
        &drawn(&mut s, 0.0),
        &[vec2(10.0, 0.0), vec2(25.0, -5.0), vec2(10.0, -10.0)],
    );
    near(
        &drawn(&mut s, 0.5),
        &[vec2(10.0, 0.0), vec2(22.5, -2.5), vec2(10.0, -10.0)],
    );
    near(
        &drawn(&mut s, 0.75),
        &[vec2(10.0, 0.0), vec2(21.25, -1.25), vec2(10.0, -10.0)],
    );
}

#[test]
fn deform_curves_and_odd_offsets_import_as_spine_reads_them() {
    // Offset 3 starts at vertex 1's y: (0, 4). The 4.x curve's values
    // are fractions of the way: handles (0.25 s, 0) and (0.75 s, 0)
    // hold it until late, so at 0.5 s (x(s) = 0.5 at s = 0.5) it is
    // y(0.5) = 0.5^3 = 0.125 of the way back: 4 x 0.875 = 3.5 up.
    let mut s = load(&format!(
        r#"{{ "skeleton": {{ "spine": "4.2.0" }}, {MESH},
           "animations": {{ "a": {{ "attachments": {{ "default": {{ "s": {{ "m": {{ "deform": [
             {{ "time": 0, "offset": 3, "vertices": [4], "curve": [0.25, 0, 0.75, 0] }},
             {{ "time": 1 }} ] }} }} }} }} }} }} }}"#
    ));
    near(&drawn(&mut s, 0.0)[1..2], &[vec2(20.0, -4.0)]);
    near(&drawn(&mut s, 0.5)[1..2], &[vec2(20.0, -3.5)]);
    // Spine 3.x: `deform` by skin, slot and attachment; stepped holds.
    let mut s = load(&format!(
        r#"{{ "skeleton": {{ "spine": "3.8.99" }}, {MESH},
           "animations": {{ "a": {{ "deform": {{ "default": {{ "s": {{ "m": [
             {{ "time": 0, "vertices": [0, 0, 0, 0, 6, 0], "curve": "stepped" }},
             {{ "time": 1 }} ] }} }} }} }} }} }}"#
    ));
    near(&drawn(&mut s, 0.9)[2..3], &[vec2(16.0, -10.0)]);
}

#[test]
fn weighted_deform_offsets_follow_their_influences_in_any_order() {
    // One vertex on `root` (weight 0.25) and `b` (0.75), at (0, 10)
    // through both. Ponko keeps the stronger first; the deform's pairs
    // are in Spine's order: (4, 0) for root's influence, (0, 0) for
    // b's. Root is unturned, so the vertex moves 0.25 x 4 = 1 right.
    // (Swapped, it would move 3.)
    let text = r#"{ "skeleton": { "spine": "4.2.0" },
        "bones": [{ "name": "root" }, { "name": "b", "parent": "root", "x": 10 }],
        "slots": [{ "name": "s", "bone": "root", "attachment": "m" }],
        "skins": [{ "name": "default", "attachments": { "s": { "m": { "type": "mesh",
            "uvs": [0, 0, 1, 0, 0, 1], "triangles": [0, 1, 2],
            "vertices": [2, 0, 0, 10, 0.25, 1, -10, 10, 0.75,  1, 0, 0, 0, 1,  1, 1, 0, 0, 1] } } } }],
        "animations": { "a": { "attachments": { "default": { "s": { "m": { "deform": [
            { "time": 0, "vertices": [4, 0, 0, 0] }, { "time": 1, "vertices": [4, 0, 0, 0] } ] } } } } } } }"#;
    let mut s = load(text);
    near(
        &drawn(&mut s, 0.5),
        &[vec2(1.0, -10.0), vec2(0.0, 0.0), vec2(10.0, 0.0)],
    );
}

#[test]
fn clipping_attachments_clip_the_slots_up_to_their_end() {
    // A mask on the root covering x 0..5 (Spine y 0..10); slot `in`
    // shows a 10 x 10 square centered at (5, 5) up, so half of it is
    // inside. Slot `out` comes after the end slot and draws whole.
    let text = r#"{ "skeleton": { "spine": "4.2.0" },
        "bones": [{ "name": "root" }],
        "slots": [{ "name": "mask", "bone": "root", "attachment": "mask" },
                  { "name": "in", "bone": "root", "attachment": "sq" },
                  { "name": "out", "bone": "root", "attachment": "sq" }],
        "skins": [{ "name": "default", "attachments": {
            "mask": { "mask": { "type": "clipping", "end": "in", "vertexCount": 4,
                                "vertices": [0, 0, 5, 0, 5, 10, 0, 10], "color": "ce3a3aff" } },
            "in": { "sq": { "x": 5, "y": 5, "width": 10, "height": 10 } },
            "out": { "sq": { "x": 5, "y": 5, "width": 10, "height": 10 } } } }] }"#;
    let data = SkeletonData::from_spine_json(text, "clip.json").unwrap();
    assert_eq!(data.warnings(), [] as [String; 0]);
    let mask = data.attachment(0, 0, "mask").unwrap();
    let crate::skeleton2d::Attachment::Clipping(mask) = mask else {
        panic!("a clipping mask");
    };
    assert_eq!((mask.vertices.len(), mask.end), (4, Some(1)));
    let mut s = Skeleton::new(Arc::new(data));
    s.update(0.0);
    let mut list = DrawList::default();
    draw(
        &mut list,
        &mut Scratch::default(),
        &Default::default(),
        &Transform2D::default(),
        &s,
        0,
    );
    let v: Vec<Vec2> = list.finish().0.iter().map(|v| Vec2::from(v.pos)).collect();
    let area = |v: &[Vec2]| -> f32 {
        v.chunks(3)
            .map(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() / 2.0)
            .sum()
    };
    let clipped = &v[..v.len() - 6];
    assert!((area(clipped) - 50.0).abs() < 1e-3, "{}", area(clipped));
    assert!(
        clipped
            .iter()
            .all(|p| p.x <= 5.0 + 1e-4 && p.y <= 1e-4 && p.y >= -10.0 - 1e-4)
    );
    assert!((area(&v[v.len() - 6..]) - 100.0).abs() < 1e-3);
}
