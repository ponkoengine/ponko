//! Copy, cut and paste: entities with what hangs off them, taken out of
//! one world as their reflected components and spawned again in the same
//! world or another scene.
//!
//! A [`Clip`] is what Copy took. It reads and writes a small JSON document
//! (`"format": "ponko-clipboard"`), the text the editor puts on its
//! window's clipboard. Pasting is one
//! undo step, like [`Editor::duplicate_many`]. Nothing here depends on egui.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use glam::Vec2;
use ponko_ecs::Entity;
use serde_json::{Map, Value, json};

use super::{Editor, Offset3, Undo, ancestors, settle, snapshot, tree};
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};

/// The `format` of a clipboard document.
pub(crate) const FORMAT: &str = "ponko-clipboard";
/// The newest clipboard document this build reads and the one it writes.
pub(crate) const VERSION: u64 = 1;

/// The components that hang an entity off another one in the hierarchy.
/// A copied root that hung off something not copied leaves them out.
const LINKS: [&str; 4] = ["Attached", "Attached3D", "AttachToJoint", "SkinOf"];

/// The world a clip was copied from: this run of the program, and the
/// scene loaded in it (`Ctx::scene_loads`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Source {
    run: u64,
    loads: u64,
}

impl Source {
    fn of(ctx: &Ctx) -> Self {
        Self {
            run: run_id(),
            loads: ctx.scene_loads,
        }
    }
}

/// A number for this run of the program, so a clip read back from the
/// clipboard knows whether it came from this world.
fn run_id() -> u64 {
    static RUN: OnceLock<u64> = OnceLock::new();
    *RUN.get_or_init(|| {
        let now = web_time::SystemTime::now()
            .duration_since(web_time::SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        // Never 0, which a hand-written clip may hold.
        now | 1
    })
}

/// Entities copied: each one's reflected components, the ones to place
/// (the copied roots), and the entities of the world that were not taken.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Clip {
    /// Each copied entity, by the id it had, with its components; roots
    /// first.
    entities: Vec<(Entity, Value)>,
    /// The copied roots: the ones pasting places and returns.
    roots: Vec<Entity>,
    /// The other live entities of the world it came from. A component
    /// naming one of them names no entity when pasted into another world.
    outside: Vec<Entity>,
    source: Source,
}

impl Clip {
    /// Copies `selection` with what hangs off each (attachments, prefab
    /// parts, skins, joints: the tree [`Editor::delete_many`] takes). A
    /// selected entity below another selected one goes with that one. A
    /// root that hung off something not copied leaves its link out, so it
    /// pastes as a root where it was in the world.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing in `selection` is alive.
    pub fn copy(ctx: &Ctx, selection: &[Entity]) -> Result<Self, Error> {
        let world = &ctx.world;
        let alive: HashSet<Entity> = selection.iter().copied().filter(|&e| world.is_alive(e)).collect();
        let roots: Vec<Entity> = selection
            .iter()
            .copied()
            .filter(|e| alive.contains(e))
            .filter(|&e| !ancestors(world, e).iter().any(|a| alive.contains(a)))
            .fold(Vec::new(), |mut out, e| {
                if !out.contains(&e) {
                    out.push(e);
                }
                out
            });
        if roots.is_empty() {
            return Err(Error::new(ErrorKind::NotFound, "nothing selected to copy"));
        }
        let members = tree(world, &roots);
        let taken: HashSet<Entity> = members.iter().copied().collect();
        let mut entities = snapshot(world, &members)?;
        for (e, components) in &mut entities {
            if !roots.contains(e) {
                continue;
            }
            let hangs_outside = ancestors(world, *e).first().is_some_and(|p| !taken.contains(p));
            if hangs_outside && let Value::Object(components) = components {
                for link in LINKS {
                    components.remove(link);
                }
            }
        }
        let mut outside = Vec::new();
        for a in world.raw_ref().archetypes() {
            outside.extend(a.entities().iter().copied().filter(|e| !taken.contains(e)));
        }
        Ok(Self {
            entities,
            roots,
            outside,
            source: Source::of(ctx),
        })
    }

    /// How many entities were copied, roots and what hangs off them.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Whether it was copied from the world `ctx` holds now (this run of
    /// the program, and no scene loaded since).
    pub fn copied_in(&self, ctx: &Ctx) -> bool {
        self.source == Source::of(ctx)
    }

    /// Whether it came from `ctx`'s world and one of the copied roots is
    /// still there (a copy, not a cut): a paste then goes to the side.
    pub fn originals_in(&self, ctx: &Ctx) -> bool {
        self.copied_in(ctx) && self.roots.iter().any(|&r| ctx.world.is_alive(r))
    }

    /// The clipboard document: what the window's clipboard gets.
    pub fn to_text(&self) -> String {
        let entities: Vec<Value> = self
            .entities
            .iter()
            .map(|(e, components)| json!({ "id": e.to_bits(), "components": components }))
            .collect();
        let doc = json!({
            "format": FORMAT,
            "version": VERSION,
            "run": self.source.run,
            "loads": self.source.loads,
            "roots": self.roots.iter().map(|e| e.to_bits()).collect::<Vec<_>>(),
            "entities": entities,
            "outside": self.outside.iter().map(|e| e.to_bits()).collect::<Vec<_>>(),
        });
        doc.to_string()
    }

    /// Reads a clipboard document ([`to_text`](Self::to_text)).
    ///
    /// # Errors
    ///
    /// `Json` for text that isn't JSON; `Invalid` for JSON that isn't a
    /// clipboard document, or one written by a newer editor.
    pub fn from_text(text: &str) -> Result<Self, Error> {
        let not_entities = || {
            Error::new(
                ErrorKind::Invalid,
                "the clipboard doesn't hold entities copied in the editor",
            )
        };
        let doc: Value = serde_json::from_str(text.trim()).map_err(|_| not_entities())?;
        if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(not_entities());
        }
        let version = doc.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version == 0 || version > VERSION {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "the clipboard holds entities in version {version} of the clipboard format; this editor reads up to {VERSION}"
                ),
            ));
        }
        let ids = |key: &str| -> Result<Vec<Entity>, Error> {
            doc.get(key)
                .and_then(Value::as_array)
                .ok_or_else(not_entities)?
                .iter()
                .map(|v| v.as_u64().map(Entity::from_bits).ok_or_else(not_entities))
                .collect()
        };
        let roots = ids("roots")?;
        let outside = ids("outside")?;
        let mut entities = Vec::new();
        for item in doc.get("entities").and_then(Value::as_array).ok_or_else(not_entities)? {
            let id = item.get("id").and_then(Value::as_u64).ok_or_else(not_entities)?;
            let components = item
                .get("components")
                .filter(|c| c.is_object())
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            entities.push((Entity::from_bits(id), components));
        }
        let copied: HashSet<Entity> = entities.iter().map(|(e, _)| *e).collect();
        if roots.is_empty() || roots.iter().any(|r| !copied.contains(r)) {
            return Err(not_entities());
        }
        Ok(Self {
            entities,
            roots,
            outside,
            source: Source {
                run: doc.get("run").and_then(Value::as_u64).unwrap_or(0),
                loads: doc.get("loads").and_then(Value::as_u64).unwrap_or(0),
            },
        })
    }
}

impl Editor {
    /// Spawns what `clip` holds as new entities, as one undo step, and
    /// returns the copies of its roots. References between the copied
    /// entities name the copies. A reference to an entity that wasn't
    /// copied keeps naming it in the world the clip came from, and names no
    /// entity in another one. The roots move by `offset` (2D) or `offset3`
    /// (3D) from where they were.
    ///
    /// # Errors
    ///
    /// As [`Editor::duplicate_many`]: a component this game doesn't
    /// reflect, or an asset that doesn't load. Nothing is spawned then.
    pub fn paste(&mut self, ctx: &mut Ctx, clip: &Clip, offset: Vec2, offset3: Offset3) -> Result<Vec<Entity>, Error> {
        let mut remap = HashMap::new();
        if !clip.copied_in(ctx) {
            // An id no live entity has: spawned and despawned, its slot's
            // next entity has another generation.
            let gone = ctx.world.spawn((super::Restoring,));
            ctx.world.despawn(gone);
            for &e in &clip.outside {
                remap.insert(e, gone);
            }
        }
        let map = super::respawn(ctx, &clip.entities, remap)?;
        let copies: Vec<Entity> = clip.roots.iter().map(|r| map[r]).collect();
        for &copy in &copies {
            if let Some(t) = ctx.world.get_mut::<crate::d2::Transform>(copy) {
                t.position += offset;
            }
            #[cfg(feature = "3d")]
            if let Some(&t) = ctx.world.get::<crate::d3::Transform>(copy) {
                let moved = crate::d3::Transform {
                    position: t.position + offset3.0,
                    ..t
                };
                super::place_world3d(&mut ctx.world, copy, moved);
            }
        }
        let _ = offset3;
        settle(&mut ctx.world);
        let spawned: Vec<Entity> = clip.entities.iter().map(|(old, _)| map[old]).collect();
        #[cfg(feature = "3d")]
        if let Err(e) = crate::three::give_terrain_tiles(ctx, &spawned) {
            for &copy in &spawned {
                ctx.world.despawn(copy);
            }
            return Err(e);
        }
        self.record(Undo::Spawned(spawned));
        Ok(copies)
    }

    /// Copies `selection` (see [`Clip::copy`]), then deletes it with what
    /// hangs off it as one undo step.
    ///
    /// # Errors
    ///
    /// As [`Clip::copy`] and [`Editor::delete_many`]; nothing is deleted
    /// then.
    pub fn cut(&mut self, ctx: &mut Ctx, selection: &[Entity]) -> Result<Clip, Error> {
        let clip = Clip::copy(ctx, selection)?;
        self.delete_many(ctx, &clip.roots)?;
        Ok(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d2::Transform as T2;
    use crate::editor::DocKind;
    use crate::reflect::WorldReflect;
    use glam::vec2;
    use ponko_ecs::Component;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Debug, Component)]
    #[serde(default)]
    struct Hp(f32);

    /// Names another entity, as a game's own component may.
    #[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
    struct Target(Entity);

    fn ctx() -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        ctx.world.reflect::<Hp>();
        ctx.world.reflect::<Target>();
        ctx
    }

    /// An asset file name unique to this test run, removed when dropped.
    struct TempAsset {
        name: String,
        file: std::path::PathBuf,
    }

    impl TempAsset {
        fn new(what: &str) -> Self {
            let name = format!("ponko-test-clip-{what}-{}.json", std::process::id());
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join(&name);
            Self { name, file }
        }
        fn text(&self) -> String {
            std::fs::read_to_string(&self.file).unwrap()
        }
    }

    impl Drop for TempAsset {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.file);
        }
    }

    fn at(ctx: &Ctx, e: Entity) -> Vec2 {
        ctx.world.get::<T2>(e).unwrap().position
    }

    /// A parent with a child attached to it, and a lone entity.
    fn level(ctx: &mut Ctx) -> (Entity, Entity, Entity) {
        let parent = ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(100.0, 50.0)));
        ctx.edit(|ed, ctx| ed.set(ctx, parent, "Hp", json!(7.0))).unwrap();
        let child = ctx.edit(|ed, ctx| ed.spawn_child(ctx, parent)).unwrap();
        ctx.edit(|ed, ctx| ed.set(ctx, child, "Target", json!(parent.to_bits())))
            .unwrap();
        let lone = ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(-40.0, 0.0)));
        (parent, child, lone)
    }

    #[test]
    fn a_copy_pasted_into_another_scene_saves_and_loads_back_with_its_links() {
        let first = TempAsset::new("from");
        let second = TempAsset::new("into");
        let mut ctx = ctx();
        let (parent, _child, _lone) = level(&mut ctx);
        ctx.edit(|ed, ctx| ed.save_as(ctx, &first.name, DocKind::Scene))
            .unwrap();
        let clip = Clip::copy(&ctx, &[parent]).unwrap();
        assert_eq!(clip.len(), 2, "the child goes with its parent");
        // Through the text the window's clipboard holds.
        let clip = Clip::from_text(&clip.to_text()).unwrap();

        ctx.edit(|ed, ctx| ed.new_scene(ctx)).unwrap();
        ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(0.0, 0.0)));
        ctx.edit(|ed, ctx| ed.save_as(ctx, &second.name, DocKind::Scene))
            .unwrap();
        assert!(!clip.originals_in(&ctx), "another scene");
        let pasted = ctx
            .edit(|ed, ctx| ed.paste(ctx, &clip, Vec2::ZERO, Offset3::ZERO))
            .unwrap();
        assert_eq!(pasted.len(), 1);
        let copy = pasted[0];
        assert_eq!(at(&ctx, copy), vec2(100.0, 50.0), "where it was");
        assert_eq!(ctx.world.get::<Hp>(copy), Some(&Hp(7.0)));
        let kid = super::super::hierarchy(&ctx.world)
            .into_iter()
            .find(|n| n.parent.map(|p| p.0) == Some(copy))
            .expect("the child hangs off the copy")
            .entity;
        assert_eq!(ctx.world.get::<Target>(kid), Some(&Target(copy)), "names the copy");
        assert!(ctx.editor.dirty());

        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        let saved = ctx.world.save().unwrap();
        ctx.edit(|ed, ctx| ed.open(ctx, &second.name)).unwrap();
        assert_eq!(
            ctx.world.save().unwrap()["entities"],
            saved["entities"],
            "loads back the same"
        );
        assert_eq!(ctx.world.query::<&Hp>().iter().count(), 1);
    }

    #[test]
    fn undoing_a_paste_gives_back_the_exact_file() {
        let file = TempAsset::new("paste-undo");
        let mut ctx = ctx();
        let (parent, _, lone) = level(&mut ctx);
        ctx.edit(|ed, ctx| ed.save_as(ctx, &file.name, DocKind::Scene)).unwrap();
        let before = file.text();
        let clip = Clip::copy(&ctx, &[parent, lone]).unwrap();
        assert!(clip.originals_in(&ctx));
        let pasted = ctx
            .edit(|ed, ctx| ed.paste(ctx, &clip, vec2(16.0, 16.0), Offset3::ZERO))
            .unwrap();
        assert_eq!(pasted.len(), 2);
        assert_eq!(at(&ctx, pasted[1]), vec2(-24.0, 16.0), "to the side of the original");
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        assert_ne!(file.text(), before);
        assert!(ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap(), "one step");
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        assert_eq!(file.text(), before);
        // And redo makes it again.
        ctx.edit(|ed, ctx| ed.redo(ctx)).unwrap();
        assert_eq!(ctx.world.query::<&Hp>().iter().count(), 2);
    }

    #[test]
    fn cut_is_one_undo_step_and_undo_gives_back_the_file_but_for_ids() {
        let file = TempAsset::new("cut");
        let mut ctx = ctx();
        let (parent, _, lone) = level(&mut ctx);
        ctx.edit(|ed, ctx| ed.save_as(ctx, &file.name, DocKind::Scene)).unwrap();
        let before = file.text();
        let clip = ctx.edit(|ed, ctx| ed.cut(ctx, &[parent])).unwrap();
        assert_eq!(ctx.world.len(), 1, "the parent and its child are gone");
        assert!(ctx.world.is_alive(lone));
        assert!(!clip.originals_in(&ctx), "cut: nothing left to go beside");
        ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap();
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        // Undoing a delete spawns new entities: the same file but for the
        // ids (as Delete's undo).
        assert_eq!(but_ids(&file.text()), but_ids(&before));

        // Cut, paste: the same place, and two undos give the file back.
        let clip = ctx
            .edit(|ed, ctx| {
                let parent = super::super::hierarchy(&ctx.world)
                    .into_iter()
                    .map(|n| n.entity)
                    .find(|&e| ctx.world.get::<Hp>(e).is_some())
                    .unwrap();
                ed.cut(ctx, &[parent])
            })
            .unwrap();
        let pasted = ctx
            .edit(|ed, ctx| ed.paste(ctx, &clip, Vec2::ZERO, Offset3::ZERO))
            .unwrap();
        assert_eq!(at(&ctx, pasted[0]), vec2(100.0, 50.0));
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        let pasted_file = file.text();
        ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap();
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        let cut_file = file.text();
        ctx.edit(|ed, ctx| ed.redo(ctx)).unwrap();
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        // Redo spawns them again: new ids too.
        assert_eq!(but_ids(&file.text()), but_ids(&pasted_file), "redo of the paste");
        ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap();
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        assert_eq!(file.text(), cut_file, "undo of the paste: the exact file");
        ctx.edit(|ed, ctx| ed.undo(ctx)).unwrap();
        ctx.edit(|ed, ctx| ed.save(ctx)).unwrap();
        assert_eq!(but_ids(&file.text()), but_ids(&before));
    }

    /// A saved scene with its entity ids renumbered in an order that
    /// doesn't depend on them: what stays when only the ids changed.
    fn but_ids(text: &str) -> Vec<String> {
        let doc: Value = serde_json::from_str(text).unwrap();
        let entities = doc["entities"].as_array().unwrap();
        let ids: Vec<u64> = entities.iter().map(|e| e["entity"].as_u64().unwrap()).collect();
        fn mask(v: &Value, ids: &[u64], to: &dyn Fn(u64) -> Value) -> Value {
            match v {
                Value::Number(n) if n.as_u64().is_some_and(|n| ids.contains(&n)) => to(n.as_u64().unwrap()),
                Value::Array(a) => Value::Array(a.iter().map(|v| mask(v, ids, to)).collect()),
                Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), mask(v, ids, to))).collect()),
                v => v.clone(),
            }
        }
        // Order by what each holds with every id hidden, then name the
        // ids by that order.
        let mut order: Vec<(String, u64)> = entities
            .iter()
            .map(|e| {
                (
                    mask(&e["components"], &ids, &|_| json!("id")).to_string(),
                    e["entity"].as_u64().unwrap(),
                )
            })
            .collect();
        order.sort();
        let rank = |id: u64| order.iter().position(|(_, e)| *e == id).unwrap();
        let mut out: Vec<String> = entities
            .iter()
            .map(|e| mask(&e["components"], &ids, &|id| json!(format!("#{}", rank(id)))).to_string())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_copied_child_pastes_as_a_root_where_it_was() {
        let mut ctx = ctx();
        let (parent, child, _) = level(&mut ctx);
        let where_ = at(&ctx, child);
        let clip = Clip::copy(&ctx, &[child]).unwrap();
        let copy = ctx
            .edit(|ed, ctx| ed.paste(ctx, &clip, Vec2::ZERO, Offset3::ZERO))
            .unwrap()[0];
        assert!(ctx.world.get::<crate::attach::Attached>(copy).is_none());
        assert_eq!(at(&ctx, copy), where_);
        // Its reference to the parent, which wasn't copied, still names it
        // here, in the world it was copied from.
        assert_eq!(ctx.world.get::<Target>(copy), Some(&Target(parent)));
    }

    #[test]
    fn a_reference_to_an_entity_not_copied_names_none_in_another_scene() {
        let mut ctx = ctx();
        let (_, child, _) = level(&mut ctx);
        let clip = Clip::copy(&ctx, &[child]).unwrap();
        ctx.edit(|ed, ctx| ed.new_scene(ctx)).unwrap();
        // Fill the new world so the old ids are taken by other entities.
        for i in 0..4 {
            ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(i as f32, 0.0)));
        }
        let copy = ctx
            .edit(|ed, ctx| ed.paste(ctx, &clip, Vec2::ZERO, Offset3::ZERO))
            .unwrap()[0];
        let target = ctx.world.get::<Target>(copy).unwrap().0;
        assert!(!ctx.world.is_alive(target), "{target:?} must name no entity");
    }

    #[test]
    fn selecting_a_parent_and_its_child_copies_the_child_once() {
        let mut ctx = ctx();
        let (parent, child, _) = level(&mut ctx);
        let clip = Clip::copy(&ctx, &[child, parent]).unwrap();
        assert_eq!(clip.len(), 2);
        let n = ctx.world.len();
        let pasted = ctx
            .edit(|ed, ctx| ed.paste(ctx, &clip, Vec2::ZERO, Offset3::ZERO))
            .unwrap();
        assert_eq!(pasted.len(), 1, "the child goes with its parent");
        assert_eq!(ctx.world.len(), n + 2);
    }

    #[test]
    fn text_that_is_not_a_clip_or_is_newer_is_refused() {
        assert!(Clip::from_text("hello").is_err());
        assert!(Clip::from_text(r#"{"format":"ponko-world"}"#).is_err());
        let newer = format!(
            r#"{{"format":"{FORMAT}","version":{},"roots":[],"entities":[],"outside":[]}}"#,
            VERSION + 1
        );
        let err = Clip::from_text(&newer).unwrap_err().to_string();
        assert!(err.contains("reads up to"), "{err}");
    }

    #[test]
    fn copying_nothing_alive_is_refused() {
        let mut ctx = ctx();
        let e = ctx.world.spawn((T2::default(),));
        ctx.world.despawn(e);
        assert!(Clip::copy(&ctx, &[e]).is_err());
        assert!(Clip::copy(&ctx, &[]).is_err());
    }
}
