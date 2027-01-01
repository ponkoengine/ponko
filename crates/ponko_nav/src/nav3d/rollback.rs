//! What a world snapshot holds of a [`NavMesh3D`], for rollbacks: what is
//! different from the bake (the obstacles, the tiles they carved, the links)
//! and the crowd on it. The ground itself isn't in it, so a snapshot costs as
//! much on a small level as on a large one.
//!
//! The same ticks run again after a restore must move everybody exactly as the
//! first time, and as on a machine that never went back. So the crowd goes back
//! with all it knows (the ways it follows, the walls and neighbours it saw,
//! who waits for a search), and the tiles go back under the same
//! references and linked in the same order
//! ([`LayerCache::put_back`](super::carve::LayerCache::put_back)).

use super::*;

/// The state of a navmesh between two ticks.
struct Moment {
    /// Which ground it was: after another bake there is nothing to go back to.
    ground: u64,
    offset: Vec3,
    obstacles: Vec<NavObstacle3D>,
    carved: Vec<NavObstacle3D>,
    carve_failed: bool,
    tiles: Option<carve::Carved>,
    links: Vec<link::Kept>,
    layout: Arc<Layout>,
    filters: Filters,
    /// The backend's bytes of the crowd, and whose each slot is.
    crowd: Option<(Vec<u8>, Vec<Option<Entity>>)>,
}

/// From now on a world's snapshots hold the state of its navmesh.
#[doc(hidden)]
pub fn keep_in_snapshots(world: &mut World) {
    world.snapshot_resource_part::<NavMesh3D, Option<Moment>>(
        |nav| nav.state.as_ref().map(NavState::moment),
        |nav, then| {
            if let (Some(state), Some(then)) = (&mut nav.state, then) {
                state.go_back(then);
            }
        },
    );
}

impl NavState {
    fn moment(&self) -> Moment {
        Moment {
            ground: self.ground,
            offset: self.offset,
            obstacles: self.obstacles.clone(),
            carved: self.carved.clone(),
            carve_failed: self.carve_failed,
            tiles: self.cache.as_ref().map(carve::LayerCache::carved),
            links: self.links.kept().to_vec(),
            layout: self.changes.now().clone(),
            filters: self.filters.clone(),
            crowd: self
                .crowd
                .as_ref()
                .map(|crowd| (crowd.to_bytes(), self.crowd_owners.clone())),
        }
    }

    fn go_back(&mut self, then: &Moment) {
        if self.ground != then.ground {
            return;
        }
        self.offset = then.offset;
        let mut changed = self.obstacles != then.obstacles || self.carve_failed != then.carve_failed;
        self.obstacles.clone_from(&then.obstacles);
        self.carved.clone_from(&then.carved);
        self.carve_failed = then.carve_failed;
        if let (Some(cache), Some(tiles)) = (&mut self.cache, &then.tiles) {
            match cache.put_back(&mut self.mesh, tiles) {
                Ok(false) => {}
                Ok(true) => changed = true,
                Err(why) => {
                    ponko_base::say!(Warn, "warning: a rollback left holes in the navmesh: {why}");
                    changed = true;
                }
            }
        }
        if changed {
            collect_polygon_bounds(&self.mesh, &mut self.polygons);
            self.apply_obstacles();
        }
        self.links.scratch.clone_from(&then.links);
        self.sync_links();
        self.changes.go_back(&then.layout);
        self.filters = then.filters.clone();
        self.crowd = None;
        self.crowd_owners.clear();
        if let Some((bytes, owners)) = &then.crowd {
            // Without it the agents join a new crowd, at their speed.
            self.crowd = crowd_from(&self.mesh, bytes);
            if self.crowd.is_some() {
                self.crowd_owners.clone_from(owners);
            } else {
                self.filters.new_crowd();
            }
        }
    }
}

/// The crowd that wrote `bytes`, on `mesh` as it was then.
///
/// It remembers up to which change of the mesh it has looked. The mesh counts
/// on through a rollback, so to the crowd every tile put back would be news and
/// it would plan again where it didn't the first time: it is told that it has
/// seen all there is.
fn crowd_from(mesh: &detour::NavMesh, bytes: &[u8]) -> Option<CrowdWorld> {
    /// The first version that has the count, 24 bytes in, behind the magic, the
    /// version, the count for links and two numbers of the planner's.
    const COUNTS: u32 = 5;
    let mut bytes = bytes.to_vec();
    let version = u32::from_le_bytes(*bytes.get(4..)?.first_chunk()?);
    if version == COUNTS {
        // One ahead of the mesh reads as the mesh's own.
        bytes.get_mut(24..32)?.fill(0xff);
    }
    CrowdWorld::from_bytes(mesh, &bytes, Limits::default()).ok()
}
