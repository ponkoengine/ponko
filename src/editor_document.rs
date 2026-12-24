//! The file the world is edited as: a scene or a prefab in `assets/`.
//! Opening, saving, saving as another file or kind, whether there are
//! unsaved changes, and whether something else changed the file on disk.
//!
//! A scene document is the whole world. A prefab document is a world that
//! holds the prefab alone: one root entity and what hangs off it, saved
//! back with [`Ctx::save_prefab`](crate::ctx::Ctx::save_prefab).
//!
//! The editor knows a change is unsaved by its undo history: every change
//! moves the world to a new state, undo and redo move it back and forth,
//! and the document remembers the state it was saved in. Undoing back to
//! that state makes the document clean again.

use serde_json::Value;

use super::Editor;
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::reflect::WorldReflect;

/// What a document's file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Kind {
    /// A scene (`"format": "ponko-world"`): the whole world.
    #[default]
    Scene,
    /// A prefab (`"format": "ponko-prefab"`): one entity and its tree.
    Prefab,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Scene => "scene",
            Kind::Prefab => "prefab",
        }
    }
}

/// What the file looked like when it was opened or saved last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

/// The stamp of asset file `path` now; `None` when there's no such file
/// (or no files: web builds).
fn stamp(path: &str) -> Option<Stamp> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let file = crate::assets::resolve(path).ok()?;
        let meta = std::fs::metadata(file).ok()?;
        Some(Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        None
    }
}

/// The document: its file and kind, the state it was saved in, and how the
/// file looked then.
#[derive(Debug, Default)]
pub(crate) struct Document {
    /// The file in `assets/`; `None` for a world never saved (untitled).
    pub path: Option<String>,
    pub kind: Kind,
    /// The editor's state when it was opened or saved (see [`Editor::dirty`]).
    pub(super) saved: u64,
    stamp: Option<Stamp>,
}

impl Document {
    /// The world is now `path` as it is on disk, in editor state `state`.
    pub(super) fn opened(&mut self, path: Option<String>, kind: Kind, state: u64) {
        self.stamp = path.as_deref().and_then(stamp);
        self.path = path;
        self.kind = kind;
        self.saved = state;
    }

    /// Whether something else wrote the file since it was opened or saved.
    /// One that was deleted isn't: saving writes it again.
    pub fn changed_on_disk(&self) -> bool {
        let now = self.path.as_deref().and_then(stamp);
        now.is_some() && now != self.stamp
    }
}

/// The format of a scene or prefab file's JSON.
fn kind_of(json: &Value) -> Option<Kind> {
    match json["format"].as_str()? {
        crate::scene::PREFAB_FORMAT => Some(Kind::Prefab),
        "ponko-world" => Some(Kind::Scene),
        _ => None,
    }
}

impl Editor {
    /// Replaces the world with an empty one (reflected resources stay) as
    /// an untitled scene.
    pub fn new_scene(&mut self, ctx: &mut Ctx) -> Result<(), Error> {
        self.clear_world(ctx)?;
        ctx.scene_file = None;
        self.reset_document(ctx, None, Kind::Scene);
        Ok(())
    }

    /// Opens scene or prefab file `path` (in `assets/`): the world becomes
    /// what it holds, the history is cleared, and the document is clean. A
    /// prefab is spawned alone, at the origin, in an empty world.
    ///
    /// # Errors
    ///
    /// `NotFound` and `Json` as [`Ctx::load_scene`]; `Invalid` for a JSON
    /// file that is neither a scene nor a prefab. The world is unchanged
    /// on an error.
    pub fn open(&mut self, ctx: &mut Ctx, path: &str) -> Result<Kind, Error> {
        let (_, text) = ctx.assets.read_text(path)?;
        let json: Value = serde_json::from_str(&text).map_err(|e| Error::from(e).context(path).with_path(path))?;
        let kind = kind_of(&json).ok_or_else(|| {
            Error::new(
                ErrorKind::Invalid,
                format!("{path} is neither a scene (\"format\": \"ponko-world\") nor a prefab (\"ponko-prefab\")"),
            )
            .with_path(path)
        })?;
        match kind {
            Kind::Scene => {
                ctx.load_scene(path)?;
                // Its glTF scenes, as the game spawns them after a load
                // (with their overrides). One that doesn't load stays out,
                // with its record still in the scene.
                #[cfg(feature = "3d")]
                for (_, e) in ctx.respawn_saved_gltf() {
                    ponko_base::say!(Error in path, "{path}: {e}");
                }
            }
            Kind::Prefab => {
                // Read from the file, not a copy cached before it changed.
                ctx.assets.prefabs.remove(path);
                // Tried beside the open scene first: one that doesn't spawn
                // leaves everything as it is.
                let tried = ctx.spawn_prefab_document(path)?;
                ctx.despawn_prefab(tried);
                self.clear_world(ctx)?;
                ctx.scene_file = None;
                if let Err(e) = ctx.spawn_prefab_document(path) {
                    // It just did, so this isn't expected; an empty world
                    // must not stay the open file's.
                    self.reset_document(ctx, None, Kind::Scene);
                    return Err(e);
                }
                settle(ctx);
            }
        }
        self.reset_document(ctx, Some(path.to_string()), kind);
        Ok(kind)
    }

    /// Opens the document's file again, dropping unsaved changes.
    pub fn reload(&mut self, ctx: &mut Ctx) -> Result<(), Error> {
        let Some(path) = self.doc.path.clone() else {
            return Err(Error::new(
                ErrorKind::NotFound,
                "the scene was never saved: nothing to reload",
            ));
        };
        self.open(ctx, &path).map(drop)
    }

    /// Saves the world as `kind` to `path` (in `assets/`), which becomes the
    /// document's file. Saving a scene as a prefab saves its one root
    /// entity (with what hangs off it); the world stays as it is.
    ///
    /// # Errors
    ///
    /// `Invalid` for a prefab when the world doesn't have exactly one root
    /// entity, `Io` if the file can't be written. The document and its file
    /// are unchanged on an error.
    pub fn save_as(&mut self, ctx: &mut Ctx, path: &str, kind: Kind) -> Result<(), Error> {
        match kind {
            Kind::Scene => {
                // How its glTF scenes were edited goes in their records.
                #[cfg(feature = "3d")]
                ctx.record_gltf_overrides(None);
                ctx.save_scene(path)?;
                ctx.scene_file = Some(path.to_string());
            }
            Kind::Prefab => {
                let root = single_root(ctx)?;
                ctx.save_prefab(root, path)?;
                if ctx.scene_file.as_deref() == Some(path) {
                    ctx.scene_file = None;
                }
            }
        }
        let state = self.state;
        self.doc.opened(Some(path.to_string()), kind, state);
        Ok(())
    }

    /// Empties the world, keeping reflected resources.
    fn clear_world(&mut self, ctx: &mut Ctx) -> Result<(), Error> {
        let mut empty = ctx.world.save()?;
        empty["entities"] = Value::Array(Vec::new());
        ctx.replace_world(&empty)
    }

    /// The world was replaced by the editor itself: a fresh history, and
    /// the document is `path` and clean.
    fn reset_document(&mut self, ctx: &Ctx, path: Option<String>, kind: Kind) {
        self.loads = ctx.scene_loads;
        self.forget_history();
        let state = self.state;
        self.doc.opened(path, kind, state);
    }
}

/// Places attachments and children lists after a spawn.
fn settle(ctx: &mut Ctx) {
    super::settle(&mut ctx.world);
}

/// The one entity nothing else hangs off, for a prefab document.
fn single_root(ctx: &Ctx) -> Result<ponko_ecs::Entity, Error> {
    let roots: Vec<_> = super::hierarchy(&ctx.world)
        .into_iter()
        .filter(|n| n.parent.is_none())
        .map(|n| n.entity)
        .collect();
    match roots[..] {
        [root] => Ok(root),
        [] => Err(Error::new(
            ErrorKind::Invalid,
            "a prefab needs an entity: the world is empty",
        )),
        _ => Err(Error::new(
            ErrorKind::Invalid,
            format!(
                "a prefab has one root entity, and this world has {}: hang the others off one (`editor.parent`), or save one of them with `prefab.save`",
                roots.len()
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d2::Transform as T2;
    use crate::reflect::WorldReflect;
    use glam::vec2;
    use ponko_ecs::{Component, Entity};
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Debug, Component)]
    #[serde(default)]
    struct Hp(f32);

    #[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Debug)]
    #[serde(default)]
    struct Rules {
        speed: f32,
    }

    fn ctx() -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::new(800.0, 600.0));
        ctx.world.reflect::<Hp>();
        ctx
    }

    /// An asset file name unique to this test run, removed when dropped.
    struct TempAsset {
        name: String,
        file: std::path::PathBuf,
    }

    impl TempAsset {
        fn new(what: &str) -> Self {
            let name = format!("ponko-test-doc-{what}-{}.json", std::process::id());
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join(&name);
            Self { name, file }
        }
    }

    impl Drop for TempAsset {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.file);
        }
    }

    fn hp_of(ctx: &mut Ctx) -> Vec<f32> {
        let mut out: Vec<f32> = ctx.world.query::<&Hp>().iter().map(|h| h.0).collect();
        out.sort_by(f32::total_cmp);
        out
    }

    /// Saves the document to its own file again.
    fn save(ed: &mut Editor, ctx: &mut Ctx) -> Result<(), Error> {
        let path = ed.doc.path.clone().expect("the document has a file");
        ed.save_as(ctx, &path, ed.doc.kind)
    }

    #[test]
    fn a_saved_scene_opens_again_as_the_same_world_and_clean() {
        let file = TempAsset::new("scene");
        let mut ctx = ctx();
        let a = ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(1.0, 2.0)));
        ctx.edit(|ed, ctx| ed.set(ctx, a, "Hp", serde_json::json!(4.0)))
            .unwrap();
        ctx.edit(|ed, ctx| ed.set(ctx, a, "EntityName", serde_json::json!("Gate")))
            .unwrap();
        assert!(ctx.editor.dirty());

        ctx.edit(|ed, ctx| ed.save_as(ctx, &file.name, Kind::Scene)).unwrap();
        assert!(!ctx.editor.dirty(), "saved");
        assert_eq!(ctx.editor.doc.path.as_deref(), Some(file.name.as_str()));
        assert_eq!(ctx.scene_file.as_deref(), Some(file.name.as_str()));
        let before = ctx.world.save().unwrap();

        // Change it, then open the file again: the change is gone.
        ctx.edit(|ed, ctx| ed.delete(ctx, a)).unwrap();
        assert!(ctx.editor.dirty());
        let kind = ctx.edit(|ed, ctx| ed.open(ctx, &file.name)).unwrap();
        assert_eq!(kind, Kind::Scene);
        assert!(
            !ctx.editor.dirty() && !ctx.editor.can_undo(),
            "opening starts a fresh history"
        );
        assert_eq!(ctx.world.save().unwrap()["entities"], before["entities"]);
        assert_eq!(hp_of(&mut ctx), [4.0]);
    }

    #[test]
    fn saving_after_undoing_to_the_saved_state_and_redoing_dirties_again() {
        let file = TempAsset::new("undo-clean");
        let mut ctx = ctx();
        ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(1.0, 2.0)));
        ctx.edit(|ed, ctx| ed.save_as(ctx, &file.name, Kind::Scene)).unwrap();
        ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(3.0, 2.0)));
        assert!(ctx.editor.dirty());
        ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap();
        assert!(!ctx.editor.dirty(), "undone back to what was saved");
        ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap();
        assert!(ctx.editor.dirty(), "undone past it");
        ctx.edit(|ed, ctx| ed.redo(ctx)).unwrap();
        assert!(!ctx.editor.dirty());
    }

    #[test]
    fn a_prefab_document_opens_alone_and_saves_back_its_tree() {
        let file = TempAsset::new("prefab");
        let mut ctx = ctx();
        let root = ctx.world.spawn((T2::at(vec2(50.0, 0.0)), Hp(1.0)));
        let part = ctx.world.spawn((T2::at(vec2(54.0, 0.0)), Hp(2.0)));
        ctx.edit(|ed, ctx| ed.set_parent(ctx, part, Some(root))).unwrap();
        ctx.world.spawn((T2::default(), Hp(99.0))); // another root: not in the prefab
        ctx.save_prefab(root, &file.name).unwrap();

        let kind = ctx.edit(|ed, ctx| ed.open(ctx, &file.name)).unwrap();
        assert_eq!(kind, Kind::Prefab);
        assert_eq!(hp_of(&mut ctx), [1.0, 2.0], "the prefab alone, in an empty world");
        assert_eq!(ctx.editor.doc.kind, Kind::Prefab);
        assert!(ctx.scene_file.is_none(), "a scene Save mustn't write over the prefab");
        assert!(!ctx.editor.dirty());

        // Edit the part and save: the file has the change, still one tree.
        let part = ctx
            .world
            .query::<(Entity, &Hp)>()
            .iter()
            .find(|(_, h)| h.0 == 2.0)
            .map(|(e, _)| e)
            .unwrap();
        ctx.edit(|ed, ctx| ed.set(ctx, part, "Hp", serde_json::json!(7.0)))
            .unwrap();
        ctx.edit(save).unwrap();
        assert!(!ctx.editor.dirty());
        ctx.edit(|ed, ctx| ed.new_scene(ctx)).unwrap();
        let spawned = ctx.spawn_prefab(&file.name, vec2(0.0, 0.0)).unwrap();
        assert_eq!(hp_of(&mut ctx), [1.0, 7.0]);
        assert_eq!(super::super::tree(&ctx.world, &[spawned]).len(), 2);
    }

    #[test]
    fn a_prefab_that_does_not_spawn_leaves_the_scene_and_its_history() {
        #[derive(Component)]
        struct NotSaved;
        let file = TempAsset::new("broken-prefab");
        let broken = serde_json::json!({
            "format": "ponko-prefab", "version": 1, "components": { "Hp": 1.0, "Nobody": {} }
        });
        std::fs::write(&file.file, broken.to_string()).unwrap();
        let mut ctx = ctx();
        let a = ctx.world.spawn((Hp(1.0), NotSaved));
        ctx.edit(|ed, ctx| ed.set(ctx, a, "Hp", serde_json::json!(2.0)))
            .unwrap();
        assert!(ctx.edit(|ed, ctx| ed.open(ctx, &file.name)).is_err());
        assert_eq!(ctx.world.len(), 1);
        assert!(
            ctx.world.get::<NotSaved>(a).is_some(),
            "the world was never emptied: what saves leave out is there"
        );
        assert!(ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap());
        assert_eq!(hp_of(&mut ctx), [1.0]);
    }

    #[cfg(feature = "3d")]
    #[test]
    fn a_3d_prefab_opens_at_the_origin_and_saves_with_the_components_it_had() {
        let file = TempAsset::new("prefab3d");
        let mut ctx = ctx();
        let e = ctx
            .world
            .spawn((crate::d3::Transform::at(glam::vec3(1.0, 2.0, 3.0)), Hp(1.0)));
        ctx.save_prefab(e, &file.name).unwrap();
        let saved = std::fs::read_to_string(&file.file).unwrap();
        ctx.edit(|ed, ctx| ed.open(ctx, &file.name)).unwrap();
        let at: Vec<_> = ctx
            .world
            .query::<&crate::d3::Transform>()
            .iter()
            .map(|t| t.position)
            .collect();
        assert_eq!(at, [glam::Vec3::ZERO]);
        assert_eq!(ctx.world.query::<&T2>().iter().count(), 0);
        ctx.edit(save).unwrap();
        assert_eq!(std::fs::read_to_string(&file.file).unwrap(), saved);
    }

    #[test]
    fn a_prefab_needs_exactly_one_root() {
        let file = TempAsset::new("two-roots");
        let mut ctx = ctx();
        let err = ctx
            .edit(|ed, ctx| ed.save_as(ctx, &file.name, Kind::Prefab))
            .unwrap_err();
        assert!(err.to_string().contains("empty"), "{err}");
        ctx.world.spawn((T2::default(),));
        ctx.world.spawn((T2::default(),));
        let err = ctx
            .edit(|ed, ctx| ed.save_as(ctx, &file.name, Kind::Prefab))
            .unwrap_err();
        assert!(err.to_string().contains("one root"), "{err}");
        assert!(!file.file.exists());
        assert!(
            ctx.editor.doc.path.is_none(),
            "a failed save leaves the document as it was"
        );
    }

    #[test]
    fn a_file_that_is_neither_a_scene_nor_a_prefab_is_refused_and_the_world_stays() {
        let file = TempAsset::new("other");
        std::fs::write(&file.file, br#"{"speed": 3}"#).unwrap();
        let mut ctx = ctx();
        ctx.world.spawn((Hp(5.0),));
        let err = ctx.edit(|ed, ctx| ed.open(ctx, &file.name)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid, "{err}");
        assert_eq!(hp_of(&mut ctx), [5.0]);
    }

    #[test]
    fn a_new_scene_is_empty_untitled_and_keeps_resources() {
        let mut ctx = ctx();
        ctx.world.reflect_resource::<Rules>();
        ctx.world.insert_resource(Rules { speed: 2.0 });
        ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(1.0, 1.0)));
        ctx.edit(|ed, ctx| ed.new_scene(ctx)).unwrap();
        assert_eq!(ctx.world.len(), 0);
        assert_eq!(ctx.world.resource::<Rules>().speed, 2.0);
        assert!(ctx.editor.doc.path.is_none() && !ctx.editor.dirty() && !ctx.editor.can_undo());
    }

    #[test]
    fn a_file_another_program_changed_is_noticed_until_it_is_reloaded_or_saved() {
        let file = TempAsset::new("watched");
        let mut ctx = ctx();
        ctx.world.spawn((Hp(1.0),));
        assert!(!ctx.editor.doc.changed_on_disk(), "no file yet");
        ctx.edit(|ed, ctx| ed.save_as(ctx, &file.name, Kind::Scene)).unwrap();
        assert!(!ctx.editor.doc.changed_on_disk(), "our own save is no change");
        let mut other = ctx.world.save().unwrap();
        other["entities"][0]["components"]["Hp"] = serde_json::json!(2.5);
        let other = serde_json::to_string_pretty(&other).unwrap() + "\n\n";
        std::fs::write(&file.file, &other).unwrap();
        assert!(ctx.editor.doc.changed_on_disk());
        assert_eq!(hp_of(&mut ctx), [1.0], "the world stays until someone reloads");
        ctx.edit(|ed, ctx| ed.reload(ctx)).unwrap();
        assert_eq!(hp_of(&mut ctx), [2.5]);
        assert!(!ctx.editor.doc.changed_on_disk());
        std::fs::remove_file(&file.file).unwrap();
        assert!(
            !ctx.editor.doc.changed_on_disk(),
            "a deleted file isn't another version"
        );
        ctx.edit(|ed, ctx| ed.save_as(ctx, &file.name, Kind::Scene)).unwrap();
        assert!(!ctx.editor.doc.changed_on_disk());
    }

    #[test]
    fn a_load_by_something_else_makes_that_file_the_document() {
        let file = TempAsset::new("loaded");
        let mut ctx = ctx();
        ctx.world.spawn((Hp(1.0),));
        ctx.save_scene(&file.name).unwrap();
        ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(0.0, 0.0)));
        ctx.load_scene(&file.name).unwrap(); // the game, or the control endpoint
        ctx.edit(|_, _| ());
        assert_eq!(ctx.editor.doc.path.as_deref(), Some(file.name.as_str()));
        assert!(!ctx.editor.dirty());
    }
}
