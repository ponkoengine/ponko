//! Pieces of a big mesh, each with its own bounds: a level loaded as one
//! mesh (`Graphics::load_mesh` joins a file's models by material) spans the
//! whole world, so a small view of it draws only the pieces it sees.
//! Global illumination's probe views use them (see [`super::gi`]).

use std::ops::Range;

use glam::Vec3;

use super::{Material, MeshData};

/// A mesh of fewer triangles than this has no pieces: it's drawn whole.
pub(crate) const CHUNKED_TRIANGLES: usize = 4096;
/// The most triangles in one piece, in blocks.
const MOST: usize = 2048 / BLOCK;
/// Pieces of at most this many blocks aren't cut further: more draws would
/// cost more than the triangles they save.
const ENOUGH: usize = 512 / BLOCK;
/// Triangles are taken this many at a time, in the order of the mesh, which
/// keeps neighbours together (the models of a file come one after another).
const BLOCK: usize = 64;

/// A piece of a mesh part: triangles that follow each other, close together.
#[derive(Clone, Copy, Debug, PartialEq)]
#[doc(hidden)]
pub struct MeshChunk {
    /// Which part of the mesh it belongs to.
    pub part: u32,
    /// Its indices, from `first` to before `end`, counted from the part's
    /// first.
    pub first: u32,
    pub end: u32,
    /// Its bounding sphere, in the mesh's own space.
    pub center: Vec3,
    pub radius: f32,
}

/// What a draw of a model's run draws of its mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
#[doc(hidden)]
pub enum Drawn {
    /// Every part.
    Whole,
    /// One part.
    Part(usize),
    /// Some of one part's triangles: its indices from `first` to before
    /// `end`, counted from the part's first.
    Piece { part: u32, first: u32, end: u32 },
}

/// A box around some corners: its lowest and highest corner.
type Box3 = (Vec3, Vec3);
const NOTHING: Box3 = (Vec3::INFINITY, Vec3::NEG_INFINITY);

fn joined(a: Box3, b: Box3) -> Box3 {
    (a.0.min(b.0), a.1.max(b.1))
}

fn length(b: Box3) -> f32 {
    if b.0.cmple(b.1).all() { b.0.distance(b.1) } else { 0.0 }
}

/// The pieces of a mesh, part by part, which hold all its triangles in
/// order; empty for a mesh of fewer than [`CHUNKED_TRIANGLES`].
pub(crate) fn chunks(data: &MeshData, parts: &[(Range<u32>, Material)]) -> Vec<MeshChunk> {
    let mut out = Vec::new();
    if data.indices.len() / 3 < CHUNKED_TRIANGLES {
        return out;
    }
    let (mut blocks, mut after, mut cuts) = (Vec::new(), Vec::new(), Vec::new());
    for (part, (range, _)) in parts.iter().enumerate() {
        let indices = data
            .indices
            .get(range.start as usize..range.end as usize)
            .unwrap_or_default();
        blocks.clear();
        blocks.extend(indices.chunks(3 * BLOCK).map(|block| {
            let corners = block.iter().filter_map(|&i| data.positions.get(i as usize));
            corners.fold(NOTHING, |b, &p| joined(b, (p, p)))
        }));
        cuts.clear();
        cuts.extend((!blocks.is_empty()).then_some((0, blocks.len())));
        while let Some((start, end)) = cuts.pop() {
            let all = blocks[start..end].iter().fold(NOTHING, |a, &b| joined(a, b));
            if let Some(cut) = best_cut(&blocks[start..end], length(all), &mut after) {
                // The first half next, so the pieces come out in order.
                cuts.push((start + cut, end));
                cuts.push((start, start + cut));
                continue;
            }
            out.push(MeshChunk {
                part: part as u32,
                first: (start * 3 * BLOCK) as u32,
                end: (end * 3 * BLOCK).min(indices.len()) as u32,
                center: if length(all) > 0.0 {
                    (all.0 + all.1) * 0.5
                } else {
                    Vec3::ZERO
                },
                radius: length(all) * 0.5,
            });
        }
    }
    out
}

/// Where to cut a piece in two: where the two are the shortest for what
/// they hold. `None` when it's small enough and a cut gains little.
/// `after` is scratch.
fn best_cut(blocks: &[Box3], whole: f32, after: &mut Vec<f32>) -> Option<usize> {
    let n = blocks.len();
    if n <= ENOUGH {
        return None;
    }
    // A big piece is cut near its middle, so there are few rounds of cuts.
    let cuts = if n > MOST { n / 4..n - n / 4 } else { 1..n };
    after.clear();
    after.resize(n, 0.0);
    let mut rest = NOTHING;
    for i in (cuts.start..n).rev() {
        rest = joined(rest, blocks[i]);
        after[i] = length(rest);
    }
    let mut before = blocks[..cuts.start].iter().fold(NOTHING, |a, &b| joined(a, b));
    let (mut best, mut least) = (n / 2, f32::INFINITY);
    for i in cuts {
        let cost = length(before) * i as f32 + after[i] * (n - i) as f32;
        if cost < least {
            (best, least) = (i, cost);
        }
        before = joined(before, blocks[i]);
    }
    (n > MOST || least < 0.6 * whole * n as f32).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_hold_every_triangle_once_and_stay_close_together() {
        // Forty balls in a row, 10 apart, in two parts of one mesh.
        let ball = MeshData::sphere(1.0, 32);
        let mut data = MeshData::default();
        for i in 0..40 {
            let from = data.positions.len() as u32;
            data.positions
                .extend(ball.positions.iter().map(|&p| p + Vec3::X * 10.0 * i as f32));
            data.indices.extend(ball.indices.iter().map(|k| k + from));
        }
        let all = data.indices.len() as u32;
        let half = ball.indices.len() as u32 * 20;
        let material = Material { id: 0 };
        let parts = [(0..half, material), (half..all, material)];
        let pieces = chunks(&data, &parts);
        assert!(
            (30..=90).contains(&pieces.len()),
            "about a piece or two to a ball: {}",
            pieces.len()
        );
        let mut at = 0;
        for p in &pieces {
            let part = parts[p.part as usize].0.start;
            assert_eq!(part + p.first, at, "one after another");
            assert!(p.end > p.first && p.end.is_multiple_of(3));
            at = part + p.end;
            assert!(at <= parts[p.part as usize].0.end);
            for &i in &data.indices[(part + p.first) as usize..at as usize] {
                let corner = data.positions[i as usize];
                assert!(corner.distance(p.center) <= p.radius * 1.0001);
            }
        }
        assert_eq!(at, all);
        let widest = pieces.iter().map(|p| p.radius).fold(0.0, f32::max);
        assert!(widest < 13.0, "no piece reaches past the next ball or two: {widest}");
        assert!(chunks(&ball, &[(0..ball.indices.len() as u32, material)]).is_empty());
    }
}
