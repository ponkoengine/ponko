//! Mesh colliders that scenes name by file: `"Collider3D": {"shape":
//! {"Mesh": {"file": "rock.glb", "scale": [1, 1, 1], "convex": false}}}`.
//! Loading the scene reads the file's mesh, scales it and makes a triangle
//! mesh (or a convex hull) of it, once per description.

use crate::error::OrPanic as _;
use serde_json::Value;

use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::reflect::{ColliderFiles, collider_file, collider_file_key, collider_file_parts};
use glam::Vec3;

use super::{CollisionMesh, CollisionMeshData, Surfaces};
use crate::hot_reload::Asset;
use crate::render::MeshData;
use crate::stand_in::Missing;

/// How [`Ctx::load_collision_mesh_with`] makes a collision mesh of a file:
/// the same choices as a scene's `{"Mesh": {"file": ..., "scale": ...,
/// "convex": ...}}`.
///
/// ```
/// use ponko::prelude::*;
/// let rock = ponko::d3::CollisionMeshOptions::default().with_scale(Vec3::splat(2.0));
/// assert!(!rock.convex);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionMeshOptions {
    /// Scales the file's corners before the shape is made, as a model's
    /// [`Transform`](crate::d3::Transform) scale would scale its look
    /// (colliders don't take the transform's scale). Default: one.
    pub scale: Vec3,
    /// A convex hull around the corners instead of the triangles: cheaper,
    /// and right for a dynamic body (a triangle mesh gets the mass of its
    /// bounding box). Default: `false`, a triangle mesh.
    pub convex: bool,
}

impl CollisionMeshOptions {
    /// The same, with [`scale`](Self::scale) set to `scale`.
    #[must_use]
    pub const fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    /// The same, with [`convex`](Self::convex) set to `convex`.
    #[must_use]
    pub const fn with_convex(mut self, convex: bool) -> Self {
        self.convex = convex;
        self
    }
}

impl Default for CollisionMeshOptions {
    fn default() -> Self {
        Self {
            scale: Vec3::ONE,
            convex: false,
        }
    }
}

/// Every mesh description under a `"Collider3D"` in `json`.
pub(crate) fn collect<'a>(json: &'a Value, out: &mut Vec<&'a Value>) {
    match json {
        Value::Object(map) => {
            for (k, value) in map {
                if k == "Collider3D"
                    && let Some(file) = collider_file(value)
                {
                    out.push(file);
                } else {
                    collect(value, out);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| collect(v, out)),
        _ => {}
    }
}

/// The shape of file `path`'s triangles `data`, scaled, made of `surfaces`
/// (a hull has no triangles of the file's).
fn shape_of(
    path: &str,
    data: &MeshData,
    surfaces: &Surfaces,
    scale: Vec3,
    convex: bool,
) -> Result<CollisionMeshData, Error> {
    let points: Vec<Vec3> = data.positions.iter().map(|&p| p * scale).collect();
    let shape = if convex {
        CollisionMeshData::convex_hull(&points)
    } else {
        CollisionMeshData::trimesh(&points, data.triangles()).map(|shape| shape.made_of(surfaces.clone()))
    };
    shape.ok_or_else(|| {
        let message = format!("{path}: no collision shape can be made of it");
        Error::new(ErrorKind::Invalid, message).with_path(path)
    })
}

/// # Collision meshes from files
impl Ctx {
    /// Makes a glTF file's triangles solid: one collision mesh of every
    /// mesh in the file, as [`load_mesh`](crate::gfx::Graphics::load_mesh)
    /// draws them, for a [`Collider::mesh`](crate::d3::Collider::mesh) on a
    /// fixed body. What you walk on is then exactly what you see. It is what
    /// a scene's `"Collider3D": {"shape": {"Mesh": {"file": "yard.glb"}}}`
    /// makes, and the two share it: each file (with its options) is read
    /// once, and a collider of it is saved by its file like a scene's.
    /// [`load_collision_mesh_with`](Self::load_collision_mesh_with) scales
    /// it or makes a convex hull instead.
    ///
    /// A setup loader: a missing file is a bug. [`try_load_collision_mesh`](Self::try_load_collision_mesh)
    /// returns the error instead.
    ///
    /// # Panics
    /// If the file can't be read or has no triangles, with the engine's
    /// message (it starts with `ponko:`).
    ///
    /// ```no_run
    /// use ponko::d3::*;
    /// use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let look = ctx.gfx.load_mesh("yard.glb");
    /// let solid = ctx.load_collision_mesh("yard.glb");
    /// ctx.world.spawn((Transform::default(), Model::new(look), RigidBody::fixed(), Collider::mesh(solid)));
    /// # }
    /// ```
    #[track_caller]
    pub fn load_collision_mesh(&mut self, path: &str) -> CollisionMesh {
        self.try_load_collision_mesh(path).or_panic()
    }

    /// [`load_collision_mesh`](Self::load_collision_mesh), scaled or as a
    /// convex hull ([`CollisionMeshOptions`]).
    ///
    /// # Panics
    /// As [`load_collision_mesh`](Self::load_collision_mesh), and if no
    /// convex hull can be made of the file (it would be flat).
    ///
    /// ```no_run
    /// use ponko::d3::*;
    /// use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let hull = CollisionMeshOptions::default().with_convex(true);
    /// let rock = ctx.load_collision_mesh_with("rock.glb", hull);
    /// ctx.world.spawn((Transform::default(), RigidBody::dynamic(), Collider::mesh(rock)));
    /// # }
    /// ```
    #[track_caller]
    pub fn load_collision_mesh_with(&mut self, path: &str, options: CollisionMeshOptions) -> CollisionMesh {
        self.try_load_collision_mesh_with(path, options).or_panic()
    }

    /// [`load_collision_mesh`](Self::load_collision_mesh), returning the error
    /// instead of panicking: for a file that may be missing or broken (a
    /// mod's level, a download).
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`] for a missing file, [`ErrorKind::Invalid`] if
    /// it has no triangles or no shape can be made of it.
    ///
    /// ```no_run
    /// use ponko::d3::*;
    /// use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) -> Result<(), Error> {
    /// let solid = ctx.try_load_collision_mesh("mods/yard.glb")?;
    /// # let _ = solid;
    /// # Ok(()) }
    /// ```
    pub fn try_load_collision_mesh(&mut self, path: &str) -> Result<CollisionMesh, Error> {
        self.try_load_collision_mesh_with(path, CollisionMeshOptions::default())
    }

    /// [`load_collision_mesh_with`](Self::load_collision_mesh_with), returning
    /// the error instead of panicking; see
    /// [`try_load_collision_mesh`](Self::try_load_collision_mesh).
    ///
    /// # Errors
    /// As [`try_load_collision_mesh`](Self::try_load_collision_mesh).
    pub fn try_load_collision_mesh_with(
        &mut self,
        path: &str,
        options: CollisionMeshOptions,
    ) -> Result<CollisionMesh, Error> {
        let _loading = crate::slow_frames::loading("load_collision_mesh", path);
        // Described as a scene would: only what differs from the defaults.
        let mut file = serde_json::json!({ "file": path });
        if options.scale != Vec3::ONE {
            file["scale"] = serde_json::json!(options.scale.to_array());
        }
        if options.convex {
            file["convex"] = serde_json::json!(true);
        }
        self.collision_mesh_of(&file, Missing::Fails)
    }

    /// The collision mesh a description names, made the first time.
    fn collision_mesh_of(&mut self, file: &Value, missing: Missing) -> Result<CollisionMesh, Error> {
        if self.world.get_resource::<ColliderFiles>().is_none() {
            self.world.insert_resource(ColliderFiles::default());
        }
        let key = collider_file_key(file);
        let known = self.world.resource::<ColliderFiles>();
        if let Some(&mesh) = known.by_file.get(&key)
            && (missing == Missing::StandsIn || !known.stand_ins.contains(&mesh))
        {
            return Ok(mesh);
        }
        let (path, scale, convex) = collider_file_parts(file);
        let path = path.ok_or_else(|| Error::new(ErrorKind::Json, "a mesh collider's \"file\" must be a string"))?;
        let mut stands_in = false;
        let mesh = match self.gfx.read_solid_data(path) {
            Ok((data, surfaces, origin, buffers)) => {
                let shape = shape_of(path, &data, &surfaces, scale, convex)?;
                let mesh = self.physics3d.add_mesh(&shape);
                self.gfx.watch_model(path, &origin, Asset::CollisionMesh, &buffers, &[]);
                mesh
            }
            Err(e) if missing == Missing::Fails => return Err(e),
            Err(e) => {
                // As large as the cube that is shown for a missing model.
                ponko_base::say!(Error in path, "error: {e}");
                let cube = shape_of(path, &MeshData::cube(1.0), &Surfaces::Unknown, scale, convex)?;
                if let Some(place) = self.gfx.place_of(path) {
                    self.assets.watcher.watch(path, place, Asset::CollisionMesh);
                }
                stands_in = true;
                self.physics3d.add_mesh(&cube)
            }
        };
        let files = self.world.resource_mut::<ColliderFiles>();
        if stands_in {
            files.stand_ins.insert(mesh);
        }
        files.by_file.insert(key, mesh);
        files.by_mesh.insert(mesh, file.clone());
        Ok(mesh)
    }

    /// Makes the collision meshes loaded from `path` again: the file was
    /// exported while the game runs. Colliders of them have the new shape
    /// from the next step. `Ok(false)` if none is left. On an error the old
    /// shapes stay.
    pub(crate) fn reload_collision_meshes(&mut self, path: &str) -> Result<bool, Error> {
        let made: Vec<(CollisionMesh, Vec3, bool)> = self
            .world
            .get_resource::<ColliderFiles>()
            .into_iter()
            .flat_map(|files| &files.by_mesh)
            .filter(|(mesh, _)| self.physics3d.is_live(**mesh))
            .filter_map(|(&mesh, file)| {
                let (file, scale, convex) = collider_file_parts(file);
                (file == Some(path)).then_some((mesh, scale, convex))
            })
            .collect();
        if made.is_empty() {
            return Ok(false);
        }
        let (data, surfaces, origin, buffers) = self.gfx.read_solid_data(path)?;
        let shapes = made
            .iter()
            .map(|&(_, scale, convex)| shape_of(path, &data, &surfaces, scale, convex))
            .collect::<Result<Vec<_>, _>>()?;
        for ((mesh, ..), shape) in made.into_iter().zip(&shapes) {
            self.physics3d.replace_mesh(mesh, shape);
        }
        self.gfx.watch_model(path, &origin, Asset::CollisionMesh, &buffers, &[]);
        Ok(true)
    }

    /// Makes the collision mesh that `file`, one of [`collect`], describes,
    /// so that colliders of it can be spawned.
    pub(crate) fn load_collider_file(&mut self, file: &Value, missing: Missing) -> Result<(), Error> {
        self.collision_mesh_of(file, missing).map(drop)
    }
}
