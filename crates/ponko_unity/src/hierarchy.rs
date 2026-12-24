//! Scenes and prefabs flattened: every GameObject, nested prefab
//! instances expanded with their overrides applied.

use std::collections::{HashMap, HashSet};

use crate::fbx::{ModelFile, Part, PartMesh};
use crate::{Error, ObjRef, Project, UnityFile, UnityObject, Value};

pub(crate) const GAME_OBJECT: i32 = 1;
pub(crate) const TRANSFORM: i32 = 4;
pub(crate) const RECT_TRANSFORM: i32 = 224;
pub(crate) const MESH_RENDERER: i32 = 23;
pub(crate) const MESH_FILTER: i32 = 33;
pub(crate) const MESH_COLLIDER: i32 = 64;
pub(crate) const ANIMATOR: i32 = 95;
pub(crate) const SKINNED_MESH_RENDERER: i32 = 137;
/// Model files read with ufbx, by lowercase extension.
pub(crate) const MODEL_FILES: [&str; 2] = ["fbx", "obj"];
const PREFAB_INSTANCE: i32 = 1001;

/// A scene or prefab as plain GameObjects: what Unity shows in its
/// hierarchy, with every nested prefab expanded and its overrides applied.
///
/// ```
/// let text = "--- !u!1 &1\nGameObject:\n  m_Name: Lamp\n  m_IsActive: 1\n--- !u!4 &2\nTransform:\n  m_GameObject: {fileID: 1}\n  m_LocalPosition: {x: 1, y: 2, z: 3}\n  m_Father: {fileID: 0}\n";
/// let file = ponko_unity::UnityFile::parse(text).unwrap();
/// let scene = ponko_unity::Hierarchy::build(&file, &ponko_unity::Project::default()).unwrap();
/// assert_eq!(scene.objects[0].name, "Lamp");
/// assert_eq!(scene.objects[0].local_position(), [1.0, 2.0, 3.0]);
/// ```
#[derive(Debug, Clone, Default)]
pub struct Hierarchy {
    /// Every GameObject; parents before their children.
    pub objects: Vec<GameObject>,
}

/// One GameObject.
#[derive(Debug, Clone)]
pub struct GameObject {
    /// Its id in the file the hierarchy was built from (objects of nested
    /// prefabs get the ids Unity gives them there).
    pub id: i64,
    /// `m_Name`.
    pub name: String,
    /// `m_IsActive`.
    pub active: bool,
    /// `m_Layer`.
    pub layer: i32,
    /// Its parent's index in [`Hierarchy::objects`].
    pub parent: Option<usize>,
    /// Its components, the transform first, with overrides applied.
    pub components: Vec<UnityObject>,
    /// For the root of a model file's instance (FBX, OBJ, ...): the
    /// model's reference. The file's other objects are below it, with the
    /// scene's overrides applied; when the file can't be read, this object
    /// stands for the whole model and [`left_out`](Self::left_out) says why.
    pub model: Option<ObjRef>,
    /// For the root of a model instance: the overrides of objects that
    /// aren't in the model (`(target, property path, value)`).
    pub model_overrides: Vec<(ObjRef, String, Value)>,
    /// When it hangs from an object that isn't in the model it names: that
    /// object (its [`parent`](Self::parent) is then the model's root).
    pub model_attach: Option<ObjRef>,
    /// What a model file has here that doesn't come over, and why.
    pub left_out: Vec<String>,
}

impl GameObject {
    /// Its transform's fields (`Transform` or `RectTransform`).
    #[must_use]
    pub fn transform(&self) -> Option<&Value> {
        self.components
            .iter()
            .find(|c| c.class_id == TRANSFORM || c.class_id == RECT_TRANSFORM)
            .map(|c| &c.body)
    }

    /// Position relative to its parent, in Unity's space.
    #[must_use]
    pub fn local_position(&self) -> [f32; 3] {
        self.transform()
            .and_then(|t| t["m_LocalPosition"].vec3())
            .unwrap_or([0.0; 3])
    }

    /// Rotation relative to its parent (x, y, z, w), in Unity's space.
    #[must_use]
    pub fn local_rotation(&self) -> [f32; 4] {
        self.transform()
            .and_then(|t| t["m_LocalRotation"].vec4())
            .unwrap_or([0.0, 0.0, 0.0, 1.0])
    }

    /// Scale relative to its parent.
    #[must_use]
    pub fn local_scale(&self) -> [f32; 3] {
        self.transform()
            .and_then(|t| t["m_LocalScale"].vec3())
            .unwrap_or([1.0; 3])
    }

    /// Its first component of this class (23 MeshRenderer, 33 MeshFilter, ...).
    #[must_use]
    pub fn component(&self, class_id: i32) -> Option<&UnityObject> {
        self.components.iter().find(|c| c.class_id == class_id)
    }
}

/// Every object of a file with its prefab instances expanded, by id.
#[derive(Clone, Default)]
struct Flat {
    objects: Vec<Obj>,
    by_id: HashMap<i64, usize>,
    /// Ids a model's overrides use for its root when they aren't the ones
    /// this importer gives it, with the root's.
    aliases: HashMap<i64, i64>,
    /// About how many bytes its objects take (see [`weight`]).
    weight: usize,
}

/// The most a flattened scene's objects may take, in [`weight`] bytes
/// (less in this crate's tests, to reach it quickly).
const MAX_WEIGHT: usize = if cfg!(test) { 1 << 22 } else { 1 << 30 };
/// The deepest prefabs may nest in each other.
const MAX_NESTING: usize = 64;

/// About how many bytes a value takes.
fn weight(v: &Value) -> usize {
    std::mem::size_of::<Value>()
        + match v {
            Value::Null => 0,
            Value::Scalar(s) => s.len(),
            Value::Map(entries) => entries
                .iter()
                .map(|(k, v)| std::mem::size_of::<String>() + k.len() + weight(v))
                .sum(),
            Value::Seq(items) => items.iter().map(weight).sum(),
            Value::Bytes(b) => b.len(),
            Value::Numbers(n) => n.len() * std::mem::size_of::<f64>(),
        }
}

#[derive(Clone)]
struct Obj {
    object: UnityObject,
    model: Option<ObjRef>,
    model_overrides: Vec<(ObjRef, String, Value)>,
    /// For a transform under an object its model doesn't have: that object.
    model_attach: Option<ObjRef>,
    left_out: Vec<String>,
}

impl Obj {
    fn new(object: UnityObject) -> Self {
        Self {
            object,
            model: None,
            model_overrides: Vec::new(),
            model_attach: None,
            left_out: Vec::new(),
        }
    }
}

/// The prefabs and model files read so far, flattened, by GUID.
#[derive(Default)]
struct Cache {
    prefabs: HashMap<String, Flat>,
    models: HashMap<String, Model>,
}

/// A model file flattened as a prefab of it would be.
#[derive(Clone)]
struct Model {
    flat: Flat,
    /// The ids of its root's GameObject and transform.
    root: (i64, i64),
}

impl Flat {
    fn insert(&mut self, obj: Obj) {
        self.weight = self.weight.saturating_add(weight(&obj.object.body));
        let id = obj.object.file_id;
        if let Some(&i) = self.by_id.get(&id) {
            self.objects[i] = obj;
        } else {
            self.by_id.insert(id, self.objects.len());
            self.objects.push(obj);
        }
    }

    /// `id`, or the one it stands for.
    fn real(&self, id: i64) -> i64 {
        self.aliases.get(&id).copied().unwrap_or(id)
    }

    fn get_mut(&mut self, id: i64) -> Option<&mut Obj> {
        self.by_id.get(&self.real(id)).map(|&i| &mut self.objects[i])
    }

    /// The objects and components that go when `removed` do: an object
    /// takes everything below it along.
    fn with_everything_below(&self, removed: impl Iterator<Item = i64>) -> HashSet<i64> {
        let mut gone: HashSet<i64> = removed.map(|id| self.real(id)).collect();
        // What hangs from each object: its components, and the objects of
        // the transforms below its own.
        let mut below: HashMap<i64, Vec<i64>> = HashMap::new();
        for o in &self.objects {
            let body = &o.object.body;
            let id = o.object.file_id;
            let Some(owner) = body["m_GameObject"].obj_ref() else {
                continue;
            };
            below.entry(owner.file_id).or_default().push(id);
            if matches!(o.object.class_id, TRANSFORM | RECT_TRANSFORM)
                && let Some(father) = body["m_Father"].obj_ref()
                && !father.is_none()
            {
                below.entry(father.file_id).or_default().push(owner.file_id);
            }
        }
        let mut open: Vec<i64> = gone.iter().copied().collect();
        while let Some(id) = open.pop() {
            for &id in below.get(&id).into_iter().flatten() {
                if gone.insert(id) {
                    open.push(id);
                }
            }
        }
        gone
    }
}

/// The id Unity gives object `inner` of the prefab that instance
/// `instance` places.
fn nested_id(instance: i64, inner: i64) -> i64 {
    (instance ^ inner) & i64::MAX
}

impl Hierarchy {
    /// Flattens a scene or prefab. Prefab instances are loaded through
    /// `project` (by GUID), and instances of model files (FBX, OBJ) become
    /// the objects Unity makes of the file (see [`GameObject::model`]).
    ///
    /// # Errors
    ///
    /// If a nested prefab can't be loaded, or prefabs nest in a loop.
    pub fn build(file: &UnityFile, project: &Project) -> Result<Self, Error> {
        let mut cache = Cache::default();
        let flat = flatten(file, project, &mut cache, &mut Vec::new())?;
        Ok(Self::from_flat(&flat))
    }

    /// Loads the scene or prefab with this GUID and flattens it.
    ///
    /// # Errors
    ///
    /// See [`Hierarchy::build`].
    pub fn load(project: &Project, guid: &str) -> Result<Self, Error> {
        Self::build(&project.load(guid)?, project)
    }

    fn from_flat(flat: &Flat) -> Self {
        // Components by the GameObject they're on.
        let mut components: HashMap<i64, Vec<&Obj>> = HashMap::new();
        for o in &flat.objects {
            if o.object.class_id != GAME_OBJECT
                && let Some(go) = o.object.body["m_GameObject"].obj_ref()
                && !go.is_none()
            {
                components.entry(go.file_id).or_default().push(o);
            }
        }
        let mut gos: Vec<&Obj> = flat
            .objects
            .iter()
            .filter(|o| o.object.class_id == GAME_OBJECT && !o.object.stripped)
            .collect();
        // Which GameObject owns each transform, and each one's parent.
        let mut owner_of_transform = HashMap::new();
        for go in &gos {
            for c in components.get(&go.object.file_id).into_iter().flatten() {
                if matches!(c.object.class_id, TRANSFORM | RECT_TRANSFORM) {
                    owner_of_transform.insert(c.object.file_id, go.object.file_id);
                }
            }
        }
        let parent_of = |go: i64| -> Option<i64> {
            let t = components
                .get(&go)?
                .iter()
                .find(|c| matches!(c.object.class_id, TRANSFORM | RECT_TRANSFORM))?;
            let father = t.object.body["m_Father"].obj_ref()?;
            owner_of_transform.get(&father.file_id).copied()
        };
        // Parents first: sort by depth, keeping file order otherwise.
        let depth = |mut go: i64| {
            let mut d = 0;
            while let Some(p) = parent_of(go) {
                d += 1;
                go = p;
                if d > 1000 {
                    break; // a loop in broken data
                }
            }
            d
        };
        gos.sort_by_key(|o| depth(o.object.file_id));
        let transform_of = |go: i64| {
            components
                .get(&go)?
                .iter()
                .find(|c| matches!(c.object.class_id, TRANSFORM | RECT_TRANSFORM))
                .copied()
        };
        let index: HashMap<i64, usize> = gos.iter().enumerate().map(|(i, o)| (o.object.file_id, i)).collect();
        let objects = gos
            .iter()
            .map(|o| {
                let b = &o.object.body;
                let mut comps: Vec<UnityObject> = components
                    .get(&o.object.file_id)
                    .into_iter()
                    .flatten()
                    .map(|c| c.object.clone())
                    .collect();
                comps.sort_by_key(|c| !matches!(c.class_id, TRANSFORM | RECT_TRANSFORM));
                GameObject {
                    id: o.object.file_id,
                    name: b["m_Name"].as_str().unwrap_or_default().to_owned(),
                    active: b["m_IsActive"].as_bool().unwrap_or(true),
                    layer: b["m_Layer"].as_i64().unwrap_or(0) as i32,
                    parent: parent_of(o.object.file_id).and_then(|p| index.get(&p).copied()),
                    components: comps,
                    model: o.model.clone(),
                    model_overrides: o.model_overrides.clone(),
                    model_attach: transform_of(o.object.file_id).and_then(|t| t.model_attach.clone()),
                    left_out: o.left_out.clone(),
                }
            })
            .collect();
        Self { objects }
    }
}

fn flatten(file: &UnityFile, project: &Project, cache: &mut Cache, loading: &mut Vec<String>) -> Result<Flat, Error> {
    let mut flat = Flat::default();
    for o in &file.objects {
        if o.class_id != PREFAB_INSTANCE && !o.stripped {
            flat.insert(Obj::new(o.clone()));
        }
    }
    // The roots of the model instances: their GameObject and transform.
    let mut models = HashMap::new();
    for instance in file.of_class(PREFAB_INSTANCE) {
        if let Some(root) = expand(instance, project, cache, loading, &mut flat)? {
            models.insert(instance.file_id, root);
        }
    }
    // A stripped object stands for one placed by a prefab instance:
    // references to it point at that object's copy.
    let mut aliases = HashMap::new();
    let mut inner_targets = HashMap::new();
    for o in file.objects.iter().filter(|o| o.stripped) {
        if let (Some(source), Some(instance)) = (
            o.body["m_CorrespondingSourceObject"].obj_ref(),
            o.body["m_PrefabInstance"].obj_ref(),
        ) {
            let mut real = flat.real(nested_id(instance.file_id, source.file_id));
            // An object the model doesn't have: its root stands in, and
            // what hangs there keeps the object in `model_attach`.
            if let Some(&(object, transform)) = models.get(&instance.file_id)
                && !flat.by_id.contains_key(&real)
            {
                inner_targets.insert(o.file_id, source.clone());
                real = if o.class_id == GAME_OBJECT { object } else { transform };
            }
            if real != o.file_id {
                aliases.insert(o.file_id, real);
            }
        }
    }
    for o in &mut flat.objects {
        if let Some(father) = o.object.body["m_Father"].obj_ref()
            && let Some(inner) = inner_targets.get(&father.file_id)
        {
            o.model_attach = Some(inner.clone());
        }
    }
    if !aliases.is_empty() {
        for o in &mut flat.objects {
            rename(&mut o.object.body, &aliases);
        }
    }
    Ok(flat)
}

/// Swaps local references to stripped stand-ins for the objects they
/// stand for.
fn rename(v: &mut Value, aliases: &HashMap<i64, i64>) {
    match v {
        Value::Map(entries) => {
            let local = entries.iter().all(|(k, _)| k != "guid");
            for (k, c) in entries.iter_mut() {
                if k == "fileID" && local {
                    if let Value::Scalar(s) = c
                        && let Some(real) = s.parse::<i64>().ok().and_then(|id| aliases.get(&id))
                    {
                        *s = real.to_string();
                    }
                } else {
                    rename(c, aliases);
                }
            }
        }
        Value::Seq(items) => items.iter_mut().for_each(|c| rename(c, aliases)),
        _ => {}
    }
}

/// Overrides Unity writes that mean nothing here, on any object.
const HARMLESS: [&str; 10] = [
    "m_LocalEulerAnglesHint",
    "m_RootOrder",
    "m_StaticEditorFlags",
    "m_ConstrainProportionsScale",
    "m_ScaleInLightmap",
    "m_ReceiveGI",
    "m_LightmapParameters",
    "m_NavMeshLayer",
    "m_TagString",
    "m_Icon",
];

/// Adds the objects that prefab instance `instance` places to `flat`. For
/// a model file's instance, the ids of its root's GameObject and transform.
fn expand(
    instance: &UnityObject,
    project: &Project,
    cache: &mut Cache,
    loading: &mut Vec<String>,
    flat: &mut Flat,
) -> Result<Option<(i64, i64)>, Error> {
    let b = &instance.body;
    let modification = &b["m_Modification"];
    let source = b["m_SourcePrefab"]
        .obj_ref()
        .and_then(|r| r.guid)
        .ok_or_else(|| Error::invalid(format!("prefab instance {} has no source prefab", instance.file_id)))?;
    let parent = modification["m_TransformParent"].obj_ref().unwrap_or(ObjRef {
        file_id: 0,
        guid: None,
        kind: None,
    });
    let modifications: Vec<(ObjRef, String, Value)> = modification["m_Modifications"]
        .as_seq()
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            let target = m["target"].obj_ref()?;
            let path = m["propertyPath"].as_str()?.to_owned();
            let value = match m["objectReference"].obj_ref() {
                Some(r) if !r.is_none() => m["objectReference"].clone(),
                _ => m["value"].clone(),
            };
            Some((target, path, value))
        })
        .collect();
    // What the modifications may do: a bounded amount per modification.
    let mut steps = 4096 + 256 * modifications.len();
    let is_prefab = project
        .path_of(&source)
        .and_then(|p| p.extension())
        .is_some_and(|e| e == "prefab");
    let (placed, model_root) = if is_prefab {
        // Its own flattened objects, overridden, then re-keyed.
        if loading.contains(&source) {
            return Err(Error::invalid(format!("prefabs nest in a loop through {source}")));
        }
        if loading.len() >= MAX_NESTING {
            return Err(Error::invalid(format!(
                "prefabs nest more than {MAX_NESTING} deep (at {source})"
            )));
        }
        if !cache.prefabs.contains_key(&source) {
            loading.push(source.clone());
            let file = project.load(&source)?;
            let f = flatten(&file, project, cache, loading)?;
            loading.pop();
            cache.prefabs.insert(source.clone(), f);
        }
        (&cache.prefabs[&source], None)
    } else {
        let model = cache
            .models
            .entry(source.clone())
            .or_insert_with(|| model(project, &source));
        (&model.flat, Some(model.root))
    };
    // Each instance copies its prefab's objects: prefabs placing many
    // instances of prefabs placing many instances... grow exponentially.
    // Checked before the copy.
    if flat.weight.saturating_add(placed.weight) > MAX_WEIGHT {
        return Err(Error::invalid(format!(
            "prefab instance {}: the objects placed come to more than {} MiB (prefabs placed too many times?)",
            instance.file_id,
            MAX_WEIGHT >> 20
        )));
    }
    let mut inner = placed.clone();
    if let Some((object, transform)) = model_root {
        // The scene may know the root by ids of another Unity version. Unity
        // always writes the root's place first, and `m_Name` for the root only.
        let targets = |path: &str| -> Vec<i64> {
            let of_path = modifications.iter().filter(|(_, p, _)| p == path);
            of_path.map(|(target, ..)| target.file_id).collect()
        };
        let (places, names) = (targets("m_LocalPosition.x"), targets("m_Name"));
        let unknown = |id: &i64| !inner.by_id.contains_key(id);
        let place = places.first().copied().filter(unknown);
        let name = names.first().copied().filter(|id| names.len() == 1 && unknown(id));
        inner.aliases.extend(place.map(|id| (id, transform)));
        inner.aliases.extend(name.map(|id| (id, object)));
    }
    let mut missed = Vec::new();
    for (target, path, value) in &modifications {
        if let Some(o) = inner.get_mut(target.file_id) {
            set_path(&mut o.object.body, path, value.clone(), &mut steps)?;
        } else if model_root.is_some() && !HARMLESS.iter().any(|h| path.starts_with(h)) {
            missed.push((target.clone(), path.clone(), value.clone()));
        }
    }
    if let Some(root) = model_root.and_then(|(object, _)| inner.get_mut(object)) {
        root.model = b["m_SourcePrefab"].obj_ref();
        root.model_overrides = missed;
    }
    let removed = inner.with_everything_below(
        ["m_RemovedComponents", "m_RemovedGameObjects"]
            .iter()
            .flat_map(|k| modification[*k].as_seq().unwrap_or_default())
            .filter_map(|r| r.obj_ref().map(|r| r.file_id)),
    );
    let roots: HashSet<i64> = inner
        .objects
        .iter()
        .filter(|o| {
            matches!(o.object.class_id, TRANSFORM | RECT_TRANSFORM)
                && o.object.body["m_Father"].obj_ref().is_none_or(|f| f.is_none())
        })
        .map(|o| o.object.file_id)
        .collect();
    let ids: HashSet<i64> = inner.by_id.keys().copied().collect();
    let nested = |id: i64| nested_id(instance.file_id, id);
    flat.aliases
        .extend(inner.aliases.iter().map(|(&from, &to)| (nested(from), nested(to))));
    // One step per object here; linear in what was placed.
    let mut unbounded = usize::MAX;
    for mut o in inner.objects {
        if removed.contains(&o.object.file_id) {
            continue;
        }
        let was_root = roots.contains(&o.object.file_id);
        remap(&mut o.object.body, &ids, instance.file_id);
        if was_root {
            set_path(&mut o.object.body, "m_Father", id_ref(parent.file_id), &mut unbounded)?;
        }
        o.object.file_id = nested(o.object.file_id);
        o.object.stripped = false;
        flat.insert(o);
    }
    Ok(model_root.map(|(object, transform)| (nested(object), nested(transform))))
}

/// The model file with this GUID as the objects Unity makes of it. When it
/// can't be read, one object stands for it and says why.
fn model(project: &Project, guid: &str) -> Model {
    let Some(path) = project.path_of(guid) else {
        return stand_in("", "a model that isn't in the project".into());
    };
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if !MODEL_FILES.contains(&ext.as_str()) {
        return stand_in(
            &name,
            format!("an instance of a .{ext} file (only FBX and OBJ are read)"),
        );
    }
    match ModelFile::open(path).and_then(|file| Ok((file.parts()?, file.has_animator()))) {
        Ok((parts, animator)) => model_objects(guid, &name, &parts, animator),
        Err(e) => {
            let shown = path.strip_prefix(project.root()).unwrap_or(path);
            let why = format!("a model that can't be read: {}: {}", shown.display(), e.message());
            stand_in(&name, why)
        }
    }
}

/// One object for a model that can't be expanded.
fn stand_in(name: &str, why: String) -> Model {
    let mut flat = Flat::default();
    flat.insert(Obj {
        left_out: vec![why],
        ..Obj::new(game_object(1, name))
    });
    flat.insert(Obj::new(transform(2, 1, 0, glam::Mat4::IDENTITY)));
    Model { flat, root: (1, 2) }
}

/// A model file's `parts` as GameObjects with their components.
fn model_objects(guid: &str, name: &str, parts: &[Part], animator: bool) -> Model {
    let asset = |id: i64, kind: i32| {
        if id == 0 {
            return id_ref(0);
        }
        Value::Map(vec![
            ("fileID".into(), Value::Scalar(id.to_string())),
            ("guid".into(), Value::Scalar(guid.to_owned())),
            ("type".into(), Value::Scalar(kind.to_string())),
        ])
    };
    let names: HashSet<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    let mut flat = Flat::default();
    for (i, part) in parts.iter().enumerate() {
        let object = part.ids[&GAME_OBJECT];
        let father = part.parent.map_or(0, |p| parts[p].ids[&TRANSFORM]);
        let mut left_out = Vec::new();
        if part.light {
            left_out.push("a light in a model file".to_owned());
        }
        if part.camera {
            left_out.push("a camera in a model file".to_owned());
        }
        let mesh = part.mesh.as_ref().filter(|_| {
            let far = is_far_level(&part.name, &names);
            if far {
                left_out.push("a far level of detail (LOD 1+) in a model file".to_owned());
            }
            !far
        });
        let part_name = if i == 0 { name } else { &part.name };
        flat.insert(Obj {
            left_out,
            ..Obj::new(game_object(object, part_name))
        });
        flat.insert(Obj::new(transform(part.ids[&TRANSFORM], object, father, part.local)));
        let mut component = |class_id: i32, type_name: &str, fields: Vec<(&str, Value)>| {
            let mut body = vec![("m_GameObject".to_owned(), id_ref(object))];
            body.extend(fields.into_iter().map(|(k, v)| (k.to_owned(), v)));
            flat.insert(Obj::new(UnityObject {
                class_id,
                file_id: part.ids[&class_id],
                stripped: false,
                type_name: type_name.into(),
                body: Value::Map(body),
            }));
        };
        if i == 0 && animator {
            // Its avatar's id in every model file.
            component(ANIMATOR, "Animator", vec![("m_Avatar", asset(9_000_000, 3))]);
        }
        if let Some(mesh) = mesh {
            mesh_components(mesh, parts, &asset, &mut component);
        }
    }
    let root = &parts[0].ids;
    Model {
        flat,
        root: (root[&GAME_OBJECT], root[&TRANSFORM]),
    }
}

/// The components that draw `mesh` and collide with it.
fn mesh_components(
    mesh: &PartMesh,
    parts: &[Part],
    asset: &impl Fn(i64, i32) -> Value,
    component: &mut impl FnMut(i32, &str, Vec<(&str, Value)>),
) {
    let mut renderer = vec![
        ("m_Enabled", Value::Scalar(i32::from(mesh.visible).to_string())),
        ("m_CastShadows", Value::Scalar("1".into())),
        (
            "m_Materials",
            Value::Seq(mesh.materials.iter().map(|&m| asset(m, 3)).collect()),
        ),
    ];
    if mesh.bones.is_empty() {
        component(MESH_FILTER, "MeshFilter", vec![("m_Mesh", asset(mesh.id, 3))]);
        component(MESH_RENDERER, "MeshRenderer", renderer);
    } else {
        let bone = |i: usize| id_ref(parts[i].ids[&TRANSFORM]);
        renderer.push(("m_Mesh", asset(mesh.id, 3)));
        renderer.push(("m_Bones", Value::Seq(mesh.bones.iter().map(|&b| bone(b)).collect())));
        // Parents come first: the topmost bone.
        renderer.push(("m_RootBone", mesh.bones.iter().min().map_or(id_ref(0), |&b| bone(b))));
        component(SKINNED_MESH_RENDERER, "SkinnedMeshRenderer", renderer);
    }
    if mesh.collider {
        let fields = vec![("m_Enabled", Value::Scalar("1".into())), ("m_Mesh", asset(mesh.id, 3))];
        component(MESH_COLLIDER, "MeshCollider", fields);
    }
}

/// Whether a model's object is a far level of detail by its name
/// (`Rock_LOD1` next to `Rock_LOD0`), which Unity makes a LOD group of.
fn is_far_level(name: &str, names: &HashSet<&str>) -> bool {
    name.rsplit_once("_LOD").is_some_and(|(base, level)| {
        level.parse::<u32>().is_ok_and(|l| l > 0) && names.contains(format!("{base}_LOD0").as_str())
    })
}

fn game_object(file_id: i64, name: &str) -> UnityObject {
    UnityObject {
        class_id: GAME_OBJECT,
        file_id,
        stripped: false,
        type_name: "GameObject".into(),
        body: Value::Map(vec![
            ("m_Name".into(), Value::Scalar(name.to_owned())),
            ("m_IsActive".into(), Value::Scalar("1".into())),
        ]),
    }
}

fn transform(file_id: i64, object: i64, father: i64, local: glam::Mat4) -> UnityObject {
    let (scale, rotation, position) = local.to_scale_rotation_translation();
    UnityObject {
        class_id: TRANSFORM,
        file_id,
        stripped: false,
        type_name: "Transform".into(),
        body: Value::Map(vec![
            ("m_GameObject".into(), id_ref(object)),
            (
                "m_LocalRotation".into(),
                xyzw(rotation.x, rotation.y, rotation.z, rotation.w),
            ),
            (
                "m_LocalPosition".into(),
                xyzw(position.x, position.y, position.z, f32::NAN),
            ),
            ("m_LocalScale".into(), xyzw(scale.x, scale.y, scale.z, f32::NAN)),
            ("m_Father".into(), id_ref(father)),
        ]),
    }
}

fn id_ref(id: i64) -> Value {
    Value::Map(vec![("fileID".into(), Value::Scalar(id.to_string()))])
}

fn xyzw(x: f32, y: f32, z: f32, w: f32) -> Value {
    let mut entries = vec![
        ("x".into(), Value::Scalar(x.to_string())),
        ("y".into(), Value::Scalar(y.to_string())),
        ("z".into(), Value::Scalar(z.to_string())),
    ];
    if !w.is_nan() {
        entries.push(("w".into(), Value::Scalar(w.to_string())));
    }
    Value::Map(entries)
}

/// Re-keys references within a nested prefab's objects to their ids in
/// the outer file.
fn remap(v: &mut Value, ids: &HashSet<i64>, instance: i64) {
    match v {
        Value::Map(entries) => {
            let local = entries.iter().all(|(k, _)| k != "guid");
            for (k, c) in entries.iter_mut() {
                if k == "fileID" && local {
                    if let Value::Scalar(s) = c
                        && let Ok(id) = s.parse::<i64>()
                        && ids.contains(&id)
                    {
                        *s = nested_id(instance, id).to_string();
                    }
                } else {
                    remap(c, ids, instance);
                }
            }
        }
        Value::Seq(items) => items.iter_mut().for_each(|c| remap(c, ids, instance)),
        _ => {}
    }
}

/// The most parts a property path may have: Unity's have a handful, and
/// each makes a level of nesting.
const MAX_PATH_PARTS: usize = 64;

/// Sets a field by Unity's property path: `m_LocalPosition.x`,
/// `m_Materials.Array.data[1]`, `m_Materials.Array.size`. Each path part,
/// each map entry looked through and each array slot added takes a step
/// from `steps`; out of steps, it's an error (so a modification's work is
/// bounded by `steps`, not by the sizes it names or the maps it searches).
pub(crate) fn set_path(v: &mut Value, path: &str, value: Value, steps: &mut usize) -> Result<(), Error> {
    let too_much = || Error::invalid(format!("property path {path:?}: more work than the file's size allows"));
    let mut take = |n: usize| -> Result<(), Error> {
        *steps = steps.checked_sub(n).ok_or_else(too_much)?;
        Ok(())
    };
    if path.split('.').count() > MAX_PATH_PARTS {
        return Err(Error::invalid(format!(
            "property path {path:?}: more than {MAX_PATH_PARTS} parts"
        )));
    }
    let mut parts = path.split('.').peekable();
    let mut at = v;
    while let Some(part) = parts.next() {
        take(1)?;
        if part == "Array" {
            let Some(next) = parts.next() else { return Ok(()) };
            if !matches!(at, Value::Seq(_)) {
                *at = Value::Seq(Vec::new());
            }
            let Value::Seq(items) = at else { unreachable!() };
            if next == "size" {
                if let Some(n) = value.as_i64() {
                    let n = usize::try_from(n).unwrap_or(0);
                    take(n.saturating_sub(items.len()))?;
                    items.resize(n, Value::Null);
                }
                return Ok(());
            }
            let Some(i) = next
                .strip_prefix("data[")
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.parse::<usize>().ok())
            else {
                return Ok(());
            };
            if items.len() <= i {
                take(i + 1 - items.len())?;
                items.resize(i + 1, Value::Null);
            }
            at = &mut items[i];
            if parts.peek().is_none() {
                *at = value;
                return Ok(());
            }
            continue;
        }
        if !matches!(at, Value::Map(_)) {
            *at = Value::Map(Vec::new());
        }
        let Value::Map(entries) = at else { unreachable!() };
        let found = entries.iter().position(|(k, _)| k == part);
        take(found.map_or(entries.len(), |i| i + 1))?;
        let i = match found {
            Some(i) => i,
            None => {
                entries.push((part.to_owned(), Value::Null));
                entries.len() - 1
            }
        };
        if parts.peek().is_none() {
            entries[i].1 = value;
            return Ok(());
        }
        at = &mut entries[i].1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Value {
        Value::Scalar(x.into())
    }

    #[test]
    fn property_paths_set_fields_and_arrays() {
        let mut v = Value::Map(vec![("m_LocalPosition".into(), xyzw(1.0, 2.0, 3.0, f32::NAN))]);
        let steps = &mut 1000;
        set_path(&mut v, "m_LocalPosition.y", s("9"), steps).unwrap();
        assert_eq!(v["m_LocalPosition"].vec3(), Some([1.0, 9.0, 3.0]));
        set_path(&mut v, "m_Materials.Array.data[1]", s("b"), steps).unwrap();
        assert_eq!(v["m_Materials"].as_seq().unwrap().len(), 2);
        assert_eq!(v["m_Materials"][1].as_str(), Some("b"));
        set_path(&mut v, "m_Materials.Array.size", s("1"), steps).unwrap();
        assert_eq!(v["m_Materials"].as_seq().unwrap().len(), 1);
        set_path(&mut v, "m_New.inner", s("x"), steps).unwrap();
        assert_eq!(v["m_New"]["inner"].as_str(), Some("x"));
    }

    /// Prefabs placing 16 instances of prefabs placing 16 instances ...
    /// of one object would expand to billions of objects from a few small
    /// files: it stops at a bound.
    #[test]
    fn prefabs_placed_exponentially_often_stop_at_a_bound() {
        let dir = std::env::temp_dir().join(format!("ponko_unity_fanout_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Assets")).unwrap();
        let name = "n".repeat(1000);
        let leaf = format!("%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: {name}\n");
        std::fs::write(dir.join("Assets/P0.prefab"), leaf).unwrap();
        std::fs::write(dir.join("Assets/P0.prefab.meta"), "guid: p0\n").unwrap();
        for level in 1..8 {
            let mut text = String::from("%YAML 1.1\n");
            for k in 0..16 {
                text.push_str(&format!(
                    "--- !u!1001 &{}\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications: []\n  m_SourcePrefab: {{fileID: 1, guid: p{}, type: 3}}\n",
                    // Ids in their own bits per level, so none collide.
                    (k + 1_i64) << (5 * level + 4),
                    level - 1
                ));
            }
            std::fs::write(dir.join(format!("Assets/P{level}.prefab")), text).unwrap();
            std::fs::write(
                dir.join(format!("Assets/P{level}.prefab.meta")),
                format!("guid: p{level}\n"),
            )
            .unwrap();
        }
        let project = crate::Project::open(&dir).unwrap();
        let small = Hierarchy::load(&project, "p2").map(|h| h.objects.len());
        let started = std::time::Instant::now();
        let err = Hierarchy::load(&project, "p7").err();
        let took = started.elapsed();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(small, Ok(256));
        // Expanding every placement would take far longer than 10 s; the
        // refusal is a count, milliseconds even on a busy machine.
        assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
        assert!(err.unwrap().message().contains("placed too many times"));
    }

    /// A size or index from a modification can't make a huge array, and a
    /// path can't nest without end.
    #[test]
    fn property_paths_are_bounded_by_their_steps() {
        let mut v = Value::Map(Vec::new());
        let steps = &mut 1000;
        assert!(set_path(&mut v, "m_List.Array.size", s("1000000000000"), steps).is_err());
        assert!(set_path(&mut v, "m_List.Array.data[999999999999]", s("x"), &mut 1000).is_err());
        assert!(set_path(&mut v, &"a.".repeat(100_000), s("x"), &mut (usize::MAX - 1)).is_err());
        let mut fine = 1000;
        set_path(&mut v, "m_List.Array.size", s("100"), &mut fine).unwrap();
        assert_eq!(v["m_List"].as_seq().unwrap().len(), 100);
    }

    #[test]
    fn nested_ids_follow_unitys_rule() {
        assert_eq!(nested_id(0b1100, 0b1010), 0b0110);
        assert!(nested_id(-1, 5) >= 0, "the sign bit is cleared");
    }
}
