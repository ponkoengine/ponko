//! A navmesh baked ahead of time and loaded at start-up. Headless: compile
//! with `--no-default-features --features navmesh`.
//!
//!   `cargo run --release --features navmesh --example navmesh3d_bake -- bake village.nav [houses] [carving]`
//!     bakes the village's navmesh into `village.nav` and prints how long
//!     the bake took and how big the file is (`carving`: with the layers
//!     carving obstacles need);
//!   `cargo run --release --features navmesh --example navmesh3d_bake -- village.nav [houses] [carving]`
//!     starts the way a game would: it loads the file when it is the current
//!     one for this village and bakes again when it is missing, damaged,
//!     from another version of Ponko or stale (and says which), then finds a
//!     path across the village.
//!
//! `houses` is how many houses the village has, a hundred by default. The
//! settings must be the same for both runs, or the file is stale. Put the
//! file in the game's `assets/` and load it with `NavMesh::load(ctx, path)`
//! instead of reading it with `std::fs`.

use ponko::d3::{NavMesh, Transform};
use ponko::nav::{NavBakeSettings, NavSource};
use ponko::prelude::*;
use ponko::render::MeshData;
use std::time::Instant;

/// How many houses a row of the village holds, and the floor's side.
fn layout(houses: usize) -> (usize, f32) {
    let columns = (houses as f32).sqrt().ceil() as usize;
    (columns, columns as f32 * 12.0 + 12.0)
}

/// The village's static geometry: a floor and `houses` boxes in a grid on it.
/// A game gathers this from its colliders or models.
fn village(houses: usize) -> Vec<NavSource> {
    let (columns, size) = layout(houses);
    let mut sources = vec![NavSource::from_mesh(&MeshData::plane(size), Transform::default())];
    for i in 0..houses {
        let (column, row) = ((i % columns) as f32, (i / columns) as f32);
        let at = vec3(column * 12.0 - size / 2.0 + 12.0, 2.0, row * 12.0 - size / 2.0 + 12.0);
        sources.push(NavSource::from_mesh(
            &MeshData::cube(5.0 + (i % 3) as f32),
            Transform::at(at),
        ));
    }
    sources
}

// ANCHOR: load_or_bake
/// The navmesh in `path` when it was baked from these `sources` and `settings`
/// by this version of Ponko; otherwise a fresh bake (and why).
fn load_or_bake(path: &str, sources: &[NavSource], settings: NavBakeSettings) -> NavMesh {
    let wanted = NavMesh::hash_inputs(sources, &settings);
    match std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| NavMesh::from_bytes(&bytes).map_err(|e| e.to_string()))
    {
        Ok(nav) if nav.inputs_hash() == wanted => return nav,
        Ok(_) => println!("{path} is stale: the village changed since it was baked"),
        Err(why) => println!("{path} can't be used: {why}"),
    }
    NavMesh::bake(sources, settings).expect("the village bakes")
}
// ANCHOR_END: load_or_bake

fn main() {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    let bake = args.first().is_some_and(|a| a == "bake");
    if bake {
        args.remove(0);
    }
    let path = args.first().map_or("village.nav", String::as_str);
    let houses = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(100);
    let sources = village(houses);
    let settings = NavBakeSettings {
        carving: args.get(2).is_some_and(|a| a == "carving"),
        ..Default::default()
    };

    if bake {
        // ANCHOR: save
        let started = Instant::now();
        let nav = NavMesh::bake(&sources, settings).expect("the village bakes");
        let baked = started.elapsed();
        std::fs::write(path, nav.to_bytes()).expect("the file is written");
        // ANCHOR_END: save
        let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
        println!("baked {houses} houses in {baked:.2?}, {path} is {bytes} bytes");
        return;
    }

    let started = Instant::now();
    let nav = load_or_bake(path, &sources, settings);
    println!("navmesh ready in {:.2?}", started.elapsed());
    // A path along the streets between the houses, from one corner of the village.
    let edge = layout(houses).1 / 2.0 - 6.0;
    let from = nav
        .sample_position(vec3(-edge, 0.0, -edge), 4.0)
        .expect("a spot to start on");
    let end = (36.0 - edge).min(edge);
    let path = nav
        .find_path(from, vec3(end + 3.0, 0.0, end))
        .expect("a path between the corners");
    let length: f32 = path.windows(2).map(|c| c[0].distance(c[1])).sum();
    println!("a path of {} corners, {length:.1} m long", path.len());
}
