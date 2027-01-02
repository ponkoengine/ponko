//! Models exported again while the game runs (hot reload): everything
//! `load_mesh`, `load_mesh_levels`, `load_skeleton`, `load_clips` and
//! `load_collision_mesh` read from a glTF file follows it, under the handles
//! the game holds.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use super::{AnimationClip, AttachToJoint, CharacterAnimator, Mesh, MeshSkin, SharedImage, Skeleton};
use crate::assets::{self, Origin};
use crate::ctx::Ctx;
use crate::gfx::Graphics;
use crate::hot_reload::Asset;
use crate::inventory::AssetClass;

/// The image files that changed, while the models that use them are read
/// again (`Files3D::image_changes`).
#[derive(Default)]
pub(crate) struct ImageChanges {
    pub files: HashSet<Origin>,
    /// The images made again since: the next model that shares one takes it.
    pub remade: HashSet<SharedImage>,
}

/// What changed of one glTF file.
#[derive(Default)]
struct Changed {
    model: bool,
    scene: bool,
    collision: bool,
}

/// What [`Graphics::reload_model`] did.
struct Reloaded {
    /// The file's skeleton before and now.
    old: Option<Skeleton>,
    new: Option<Skeleton>,
    /// What couldn't be applied, for the message.
    notes: Vec<String>,
}

/// For each of the `new` names, the place of the `old` one it is: the first
/// of the same name not taken yet, else (it was renamed) the first old one
/// that is left.
pub(super) fn pair_names(old: &[String], new: &[&str]) -> Vec<Option<usize>> {
    let mut taken = vec![false; old.len()];
    let mut take = |matches: &dyn Fn(usize) -> bool| {
        let i = (0..old.len()).find(|&i| !taken[i] && matches(i))?;
        taken[i] = true;
        Some(i)
    };
    let mut pairs: Vec<Option<usize>> = new.iter().map(|name| take(&|i| old[i] == *name)).collect();
    for pair in pairs.iter_mut().filter(|p| p.is_none()) {
        *pair = take(&|_| true);
    }
    pairs
}

impl Graphics {
    /// Watches glTF file `path` (found at `file`) for `asset`, with the
    /// `buffers` its geometry is in, and the images its materials show
    /// (`image_sources`, as [`gltf::Loaded::image_sources`](super::gltf::Loaded)).
    pub(crate) fn watch_model(
        &self,
        path: &str,
        file: &Origin,
        asset: Asset,
        buffers: &[String],
        image_sources: &[Option<String>],
    ) {
        // Of an object of a file, that file.
        let whole = assets::parts::split(path).and_then(|(file, _)| self.asset_sources.locate(file));
        let Origin::File(at) = whole.as_ref().unwrap_or(file) else {
            return;
        };
        if !self.watcher.on() {
            return;
        }
        let on_disk = |name: &str| match self.asset_sources.locate(name) {
            Some(Origin::File(at)) => Some(at),
            _ => None,
        };
        let mut files = vec![at.clone()];
        files.extend(buffers.iter().filter_map(|name| on_disk(name)));
        self.watcher.watch_files(path, files, asset);
        if matches!(asset, Asset::Model | Asset::GltfScene) {
            let images: Vec<PathBuf> = image_sources
                .iter()
                .flatten()
                .filter_map(|source| SharedImage::of(&self.asset_sources, source))
                .flat_map(|image| image.files().cloned().collect::<Vec<_>>())
                .filter_map(|file| match file {
                    Origin::File(at) => Some(at),
                    Origin::Source { .. } => None,
                })
                .collect();
            self.watcher.watch_files(path, images, Asset::ModelImage);
        }
    }

    /// Reads the materials of glTF file `path` again: an image it names
    /// changed. `false` if nothing of the file is left.
    fn reload_model_images(&mut self, path: &str) -> Result<bool, String> {
        let at = assets::resolve(assets::parts::file(path))?;
        let file = if assets::parts::split(path).is_some() {
            self.asset_sources.locate(path).ok_or("it isn't there any more")?
        } else {
            Origin::File(at.clone())
        };
        if !self.files3d.file_materials.contains_key(&file) {
            return Ok(false);
        }
        let bytes = assets::read(&at).map_err(|e| e.to_string())?;
        let (loaded, image_keys) = self.decode_gltf(path, &bytes, true).map_err(|e| e.to_string())?;
        let images = (&loaded.images[..], &loaded.blocks[..]);
        self.file_materials(path, &file, &loaded.materials, images, image_keys, true);
        Ok(true)
    }

    /// Reads glTF file `path` again and puts what it holds now where
    /// loading it put what it held before, under the same handles: its
    /// mesh, levels of detail, materials, skeleton, clips, lights and
    /// cameras. `None` if the game freed its mesh. On an error nothing
    /// changed.
    fn reload_model(&mut self, path: &str) -> Result<Option<Reloaded>, String> {
        let at = assets::resolve(assets::parts::file(path))?;
        let file = if assets::parts::split(path).is_some() {
            self.asset_sources.locate(path).ok_or("it isn't there any more")?
        } else {
            Origin::File(at.clone())
        };
        let stand_in = self.stand_ins.meshes.get(path).filter(|m| self.is_live(**m));
        let Some(mesh) = self.files3d.loaded.get(&file).or(stand_in).copied() else {
            return Ok(None);
        };
        let bytes = assets::read(&at).map_err(|e| e.to_string())?;
        let (mut loaded, image_keys) = self.decode_gltf(path, &bytes, true).map_err(|e| e.to_string())?;
        // From here on nothing fails.
        self.stand_ins.meshes.remove(path);
        self.files3d.loaded.insert(file.clone(), mesh);
        let mut notes = Vec::new();
        let levels = Self::take_levels(&mut loaded);
        let size = loaded.data.extent();
        let images = (&loaded.images[..], &loaded.blocks[..]);
        let materials = self.file_materials(path, &file, &loaded.materials, images, image_keys, true);
        self.material_names.forget_file(path);
        let named = materials.iter().zip(&loaded.materials);
        self.material_names.add(path, named.map(|(m, l)| (*m, l.name.clone())));
        let parts: Vec<_> = loaded
            .parts
            .iter()
            .map(|(range, m)| (range.clone(), materials[*m]))
            .collect();

        let clips = self.file_clips(
            &materials,
            &loaded.material_factors,
            loaded.clips,
            loaded.clip_materials,
        );
        let changed_clips = self.reload_clips(&file, clips, &mut notes);
        self.files3d
            .loaded_placed
            .insert(file.clone(), (loaded.lights, loaded.cameras));

        let old = self.files3d.loaded_skeletons.remove(&file);
        let mut new = None;
        let skin = loaded.skin.map(|skin| {
            let skeleton = Skeleton::from_shared(skin.joints);
            let joints = skeleton.shared_joints().clone();
            self.files3d.loaded_skeletons.insert(file.clone(), skeleton.clone());
            new = Some(skeleton);
            MeshSkin::new(joints, skin.slots, skin.inverse_binds, &loaded.data)
        });
        self.replace_mesh(mesh, &loaded.data, &parts, skin, loaded.morph_defaults);
        let mut meshes = vec![mesh];

        if let Some(before) = self.files3d.loaded_levels.get(&file).cloned() {
            let mut kept: Vec<Mesh> = before.levels.iter().skip(1).map(|l| l.mesh).collect();
            kept.extend(self.files3d.spare_levels.remove(&file).unwrap_or_default());
            kept.retain(|m| self.is_live(*m));
            // Levels that are gone show the cheapest one there is.
            let spare = kept.split_off(levels.len().min(kept.len()));
            let mut now = vec![crate::render::MeshLevel::new(mesh, 0.0)];
            let mut kept = kept.into_iter();
            let last = levels.len();
            for (i, level) in levels.into_iter().enumerate() {
                let parts = level.parts_with(&materials);
                if i + 1 == last {
                    for &spare in &spare {
                        let skin = level.skin.clone();
                        self.replace_mesh(spare, &level.data, &parts, skin, level.morph_defaults.clone());
                    }
                }
                let made = match kept.next() {
                    Some(old) => {
                        self.replace_mesh(old, &level.data, &parts, level.skin, level.morph_defaults);
                        old
                    }
                    None => {
                        let made = self.mesh_from_parts(&level.data, &parts, level.skin, level.morph_defaults);
                        self.asset_ledger.own(AssetClass::Mesh, made.id, path);
                        made
                    }
                };
                now.push(crate::render::MeshLevel::new(made, level.error));
            }
            if last == 0 {
                let skin = self.assets3d.skins.get(mesh.slot() as usize).cloned().flatten();
                let morphs = self.assets3d.morph(mesh.id).map(|m| m.defaults.clone());
                for &spare in &spare {
                    let skin = skin.as_deref().cloned();
                    self.replace_mesh(spare, &loaded.data, &parts, skin, morphs.clone().unwrap_or_default());
                }
            }
            if before.levels.len() < now.len() {
                notes.push(format!(
                    "it has {} levels of detail now, and LodGroups made before show {}",
                    now.len(),
                    before.levels.len()
                ));
            }
            meshes.extend(now.iter().skip(1).map(|l| l.mesh));
            meshes.extend(&spare);
            if !spare.is_empty() {
                self.files3d.spare_levels.insert(file.clone(), spare);
            }
            let levels = crate::render::MeshLevels::new(size, now);
            self.files3d.loaded_levels.insert(file.clone(), levels);
        }

        if let Err(e) = self.rebake_crowds(&meshes, &changed_clips, old.as_ref(), new.as_ref()) {
            notes.push(format!("a crowd of it keeps its old look: {}", e.message()));
        }
        self.watch_model(path, &file, Asset::Model, &loaded.files, &loaded.image_sources);
        Ok(Some(Reloaded { old, new, notes }))
    }

    /// Gives the clips loaded from `file` what its `clips` hold now, by
    /// name. Returns those that changed.
    fn reload_clips(
        &mut self,
        file: &Origin,
        clips: Vec<AnimationClip>,
        notes: &mut Vec<String>,
    ) -> Vec<AnimationClip> {
        let mut old = self.files3d.loaded_clips.remove(file).unwrap_or_default();
        old.extend(self.files3d.lost_clips.remove(file).unwrap_or_default());
        let mut lost: Vec<String> = Vec::new();
        let mut changed = Vec::new();
        let now: Vec<AnimationClip> = clips
            .into_iter()
            .map(|new| match old.iter().position(|c| c.name() == new.name()) {
                Some(i) => {
                    let clip = old.remove(i);
                    clip.replace(new);
                    changed.push(clip.clone());
                    clip
                }
                None => new,
            })
            .collect();
        let names: Vec<&str> = now.iter().map(AnimationClip::name).collect();
        for gone in &old {
            let near = match crate::suggest::suggestions(gone.name(), &names).first() {
                Some(near) => format!(" (did you rename it to \"{near}\"?)"),
                None => String::new(),
            };
            lost.push(format!("\"{}\"{near}", gone.name()));
        }
        if !lost.is_empty() {
            notes.push(format!(
                "it no longer has the clip{} {}, which the game plays on as before",
                if lost.len() == 1 { "" } else { "s" },
                lost.join(", ")
            ));
            self.files3d.lost_clips.insert(file.clone(), old);
        }
        self.files3d.loaded_clips.insert(file.clone(), now);
        changed
    }
}

impl Ctx {
    /// Applies the changed files of `changed` that belong to glTF files, and
    /// takes them out: each glTF file once, however many of its files
    /// changed, for everything the game made of it.
    pub(crate) fn reload_models(&mut self, changed: &mut Vec<(Asset, PathBuf, String)>) {
        let mut files: BTreeMap<String, Changed> = BTreeMap::new();
        let mut images = ImageChanges::default();
        changed.retain(|(asset, path, name)| {
            let entry = files.entry(name.clone());
            match asset {
                Asset::Model => entry.or_default().model = true,
                Asset::GltfScene => entry.or_default().scene = true,
                Asset::ModelImage => {
                    entry.or_default();
                    images.files.insert(Origin::File(path.clone()));
                }
                #[cfg(feature = "physics3d")]
                Asset::CollisionMesh => entry.or_default().collision = true,
                _ => return true,
            }
            false
        });
        if files.is_empty() {
            return;
        }
        self.gfx.files3d.image_changes = Some(images);
        for (name, what) in files {
            match self.reload_model_file(&name, &what) {
                // Freed since it was loaded.
                Ok(None) => {}
                Ok(Some(notes)) => {
                    if !notes.is_empty() {
                        ponko_base::say!(Warn in &name, "{name}: {}", notes.join("; "));
                    }
                    self.assets.report_reload(name, Ok(()));
                }
                Err(e) => self.assets.report_reload(name, Err(e)),
            }
        }
        self.gfx.files3d.image_changes = None;
    }

    /// Reloads what the game made of glTF file `path`. `None` if nothing of
    /// it is left (it isn't watched any more), else what couldn't be applied.
    fn reload_model_file(&mut self, path: &str, what: &Changed) -> Result<Option<Vec<String>>, String> {
        let mut notes = None;
        if what.model {
            match self.gfx.reload_model(path)? {
                Some(reloaded) => {
                    notes = Some(self.follow_skeleton(reloaded));
                    self.gfx.files3d.characters.clear();
                    self.world.query::<&mut CharacterAnimator>().for_each(|a| a.reload());
                }
                None => self.assets.watcher.forget_named(path, Asset::Model),
            }
        }
        if what.scene {
            self.reload_gltf(path)?;
            self.entered_reloaded(path);
            notes.get_or_insert_default();
        }
        #[cfg(feature = "physics3d")]
        self.model_colliders.forget();
        #[cfg(feature = "physics3d")]
        if what.collision {
            if self.reload_collision_meshes(path).map_err(|e| e.to_string())? {
                notes.get_or_insert_default();
            } else {
                self.assets.watcher.forget_named(path, Asset::CollisionMesh);
            }
        }
        #[cfg(not(feature = "physics3d"))]
        let _ = what.collision; // Nothing watches for it.
        if !what.model && !what.scene && !what.collision {
            if self.gfx.reload_model_images(path)? {
                notes.get_or_insert_default();
            } else {
                self.assets.watcher.forget_named(path, Asset::ModelImage);
            }
        }
        Ok(notes)
    }

    /// Brings the skeletons entities have from a reloaded file up to date,
    /// and what is attached to their joints. Returns the reload's notes.
    fn follow_skeleton(&mut self, reloaded: Reloaded) -> Vec<String> {
        let Reloaded { old, new, mut notes } = reloaded;
        let (old, new) = match (old, new) {
            (Some(old), Some(new)) => (old, new),
            (None, Some(_)) => {
                notes.push("it has a skeleton now: models spawned before stand in its bind pose".into());
                return notes;
            }
            _ => return notes,
        };
        let mut changed = HashSet::new();
        self.world
            .query::<(ponko_ecs::Entity, &mut Skeleton)>()
            .for_each(|(e, s)| {
                if s.shares_joints(old.shared_joints()) && !s.follow(&new) {
                    changed.insert(e);
                }
            });
        if changed.is_empty() {
            return notes;
        }
        notes.push(format!(
            "its joints changed, so {} skeleton{} of it started again at rest",
            changed.len(),
            if changed.len() == 1 { "" } else { "s" },
        ));
        // Joints are numbered anew: attachments follow theirs by name.
        self.world.query::<&mut AttachToJoint>().for_each(|a| {
            if changed.contains(&a.skeleton)
                && let Some(joint) = old.joints().get(a.joint).and_then(|j| new.find(&j.name))
            {
                a.joint = joint;
            }
        });
        notes
    }
}
