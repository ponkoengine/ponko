//! `live.look`: what a tool shows of a running game, in one answer: the
//! rows of the entity tree in its sight, the entity it looks at, and the
//! numbers it draws. The editor's Running page asks ten times a second, so
//! an answer has to cost next to nothing, also with thousands of bullets
//! around: only what is in sight is written out.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use glam::Vec2;
use ponko_ecs::{ComponentId, Entity, World};
use serde_json::{Value, json};

use super::usize_param;
use crate::ctx::Ctx;
use crate::ecs::{Sprite, Transform2D};
use crate::hierarchy::{EntityName, PrefabInstance};
use crate::reflect::{WorldReflect, name_of};
use crate::scene::PrefabParts;

/// What a tool on the control endpoint asked of the game's window.
#[derive(Debug, Default)]
pub(crate) struct Live {
    /// The next click in the window picks.
    pub(crate) picking: bool,
    /// How often something was picked, and what last.
    picks: u64,
    picked: Option<Entity>,
}

/// The most rows an answer has.
const MOST_ROWS: usize = 500;

pub(super) fn look(ctx: &mut Ctx, params: &Value) -> Result<Value, String> {
    if let Some(picking) = params["pick"].as_bool() {
        ctx.live.picking = picking;
    }
    if !params["pick_at"].is_null() {
        let at = serde_json::from_value(params["pick_at"].clone()).map_err(|_| "`pick_at` must be [x, y]")?;
        Live::pick(ctx, Vec2::from_array(at));
    }
    let mut answer = json!({
        "tick": ctx.time.sim_tick(),
        "paused": ctx.time.is_paused(),
        "speed": ctx.time.speed(),
        // Without a window there are no frames.
        "fps": if ctx.headless { None } else { Some(ctx.time.fps()) },
        "level": ctx.scene_file,
        "loads": ctx.scene_loads,
        "network": network(ctx),
        "picking": ctx.live.picking,
        "picks": ctx.live.picks,
        "picked": ctx.live.picked.map(Entity::to_bits),
    });
    if params["rows"].is_object() {
        let asked = &params["rows"];
        let mut rows = Rows {
            first: usize_param(asked, "first", 0)?,
            most: usize_param(asked, "count", 100)?.min(MOST_ROWS),
            open: asked["open"].as_array().into_iter().flatten().collect(),
            total: 0,
            out: Vec::new(),
        };
        let search = asked["search"].as_str().unwrap_or("").trim().to_lowercase();
        if search.is_empty() {
            tree(ctx, &mut rows);
        } else {
            found(ctx, &search, &mut rows);
        }
        answer["first"] = json!(rows.first);
        answer["total"] = json!(rows.total);
        answer["rows"] = Value::Array(rows.out);
    }
    if let Some(id) = params["entity"].as_u64() {
        answer["entity"] = entity(ctx, Entity::from_bits(id));
    }
    if let Some(watch) = params["watch"].as_array() {
        answer["watched"] = watch.iter().map(|asked| watched(&ctx.world, asked)).collect();
    }
    Ok(answer)
}

/// Why a change here may not last, or isn't allowed.
fn network(ctx: &Ctx) -> Option<&'static str> {
    if ctx.session_active() {
        Some("lockstep")
    } else if ctx.net.replication.role() == crate::net::ReplicationRole::Client {
        Some("client")
    } else {
        None
    }
}

/// Every entity of `world`, in order.
pub(crate) fn all(world: &World) -> Vec<Entity> {
    let archetypes = world.raw_ref().archetypes().iter();
    let mut all: Vec<Entity> = archetypes.flat_map(|a| a.entities().iter().copied()).collect();
    all.sort_unstable();
    all
}

// The tree ---------------------------------------------------------------

struct Rows<'a> {
    first: usize,
    most: usize,
    /// The entities (by id) and groups (by name) whose contents are listed.
    open: HashSet<&'a Value>,
    total: usize,
    out: Vec<Value>,
}

impl Rows<'_> {
    fn push(&mut self, row: impl FnOnce() -> Value) {
        if self.total >= self.first && self.out.len() < self.most {
            self.out.push(row());
        }
        self.total += 1;
    }

    /// `n` rows that nobody is shown, if they are all out of sight.
    fn skip(&mut self, n: usize) -> bool {
        let out = self.total + n <= self.first || self.out.len() >= self.most;
        if out {
            self.total += n;
        }
        out
    }
}

/// What hangs off what.
type Children = HashMap<Entity, Vec<Entity>>;

/// Things of one name that the game made.
struct Group<'w> {
    name: Cow<'w, str>,
    members: Vec<Entity>,
}

fn tree(ctx: &Ctx, rows: &mut Rows) {
    let world = &ctx.world;
    let owners = owners(world);
    let mut children = Children::new();
    let mut level: Vec<Entity> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut known: HashMap<Cow<str>, usize> = HashMap::new();
    for archetype in world.raw_ref().archetypes() {
        let Some(&some) = archetype.entities().first() else {
            continue;
        };
        // All in an archetype have the same components.
        let hangs = !owners.is_empty() || crate::editor::parent_of(world, some, &owners).is_some();
        let named = world.has::<EntityName>(some);
        // Those without a name are all in one group, looked up once.
        let mut unnamed: Option<usize> = None;
        for &e in archetype.entities() {
            if hangs
                && let Some((parent, _)) = crate::editor::parent_of(world, e, &owners)
                && parent != e
                && world.is_alive(parent)
            {
                children.entry(parent).or_default().push(e);
                continue;
            }
            if ctx.loaded.binary_search(&e).is_ok() {
                level.push(e);
                continue;
            }
            let own = named
                .then(|| world.get::<EntityName>(e))
                .flatten()
                .map(EntityName::as_str);
            let own = own.filter(|name| !name.is_empty());
            let i = own.is_none().then_some(unnamed).flatten().unwrap_or_else(|| {
                let name: Cow<str> = own.map_or_else(|| kind(world, archetype.component_ids()).into(), Cow::Borrowed);
                let i = *known.entry(name).or_insert_with_key(|name| {
                    let (name, members) = (name.clone(), Vec::new());
                    groups.push(Group { name, members });
                    groups.len() - 1
                });
                if own.is_none() {
                    unnamed = Some(i);
                }
                i
            });
            groups[i].members.push(e);
        }
    }
    level.sort_unstable();
    for &e in &level {
        branch(world, &children, rows, e, 0);
    }
    if groups.is_empty() {
        return;
    }
    let made: usize = groups.iter().map(|g| g.members.len()).sum();
    rows.push(|| json!({ "made": made }));
    for group in &mut groups {
        group.members.sort_unstable();
    }
    groups.sort_by_key(|g| g.members[0]);
    for group in &groups {
        if let [only] = group.members[..] {
            branch(world, &children, rows, only, 0);
            continue;
        }
        let open = rows.open.contains(&json!(group.name));
        rows.push(|| json!({ "group": group.name, "count": group.members.len(), "open": open }));
        if !open {
            continue;
        }
        let flat = children.is_empty();
        let mut rest = &group.members[..];
        if flat {
            // Straight to those in sight.
            let before = rows.first.saturating_sub(rows.total).min(rest.len());
            rows.total += before;
            rest = &rest[before..];
        }
        for (i, &e) in rest.iter().enumerate() {
            if flat && rows.skip(rest.len() - i) {
                break;
            }
            branch(world, &children, rows, e, 1);
        }
    }
}

/// The row of `e`, and those under it if it is open.
fn branch(world: &World, children: &Children, rows: &mut Rows, e: Entity, depth: usize) {
    // A stack of its own: nothing keeps a game from hanging a thousand
    // things off each other.
    let mut open = vec![(e, depth)];
    let mut seen = HashSet::new();
    while let Some((e, depth)) = open.pop() {
        let under = children.get(&e);
        let is_open = under.is_some() && rows.open.contains(&json!(e.to_bits()));
        rows.push(|| {
            let mut row = row(world, e, depth);
            row["under"] = json!(under.map_or(0, Vec::len));
            row["open"] = json!(is_open);
            row
        });
        if is_open && seen.insert(e) {
            open.extend(under.into_iter().flatten().rev().map(|&e| (e, depth + 1)));
        }
    }
}

fn row(world: &World, e: Entity, depth: usize) -> Value {
    let ids = world.components_of(e).unwrap_or_default();
    let names: Vec<String> = ids.iter().map(|&id| name_of(world, id)).collect();
    json!({ "entity": e.to_bits(), "name": name(world, e, ids), "depth": depth, "components": names })
}

fn found(ctx: &Ctx, search: &str, rows: &mut Rows) {
    let world = &ctx.world;
    let words: Vec<&str> = search.split_whitespace().collect();
    let mut all: Vec<Entity> = Vec::new();
    for archetype in world.raw_ref().archetypes() {
        let kind = kind(world, archetype.component_ids()).to_lowercase();
        let fits = |name: &str| words.iter().all(|word| name.contains(word));
        for &e in archetype.entities() {
            let own = world.get::<EntityName>(e).filter(|name| !name.as_str().is_empty());
            let fits = own.map_or_else(|| fits(&kind), |name| fits(&name.as_str().to_lowercase()));
            if fits {
                all.push(e);
            }
        }
    }
    all.sort_unstable();
    for e in all {
        rows.push(|| {
            let mut row = row(world, e, 0);
            row["under"] = json!(0);
            row
        });
    }
}

fn name(world: &World, e: Entity, ids: &[ComponentId]) -> String {
    let own = world.get::<EntityName>(e).map(EntityName::as_str);
    own.filter(|name| !name.is_empty())
        .map_or_else(|| kind(world, ids), str::to_string)
}

/// What to call something without a name: by the component that says most
/// about it, which is one of the game's own if it has any.
fn kind(world: &World, ids: &[ComponentId]) -> String {
    const DULL: [&str; 15] = [
        "Transform2D",
        "Transform3D",
        "Attached",
        "Attached3D",
        "Children",
        "PrefabParts",
        "PrefabInstance",
        "FromLevel",
        "EntityName",
        "SmoothMotion",
        "RealTime",
        "Tweens",
        "Hidden",
        "Disabled",
        "Lifetime",
    ];
    let of_engine = |id: &&ComponentId| world.component_info(**id).name().starts_with("ponko");
    let own = ids.iter().find(|id| !of_engine(id)).map(|&id| name_of(world, id));
    let shown = || {
        let mut names = ids.iter().map(|&id| name_of(world, id));
        names.find(|name| !DULL.contains(&name.as_str()))
    };
    own.or_else(shown).unwrap_or_else(|| "Entity".into())
}

/// Each part of a prefab, to the root it was spawned with.
fn owners(world: &World) -> HashMap<Entity, Entity> {
    let mut owners = HashMap::new();
    for archetype in world.raw_ref().archetypes() {
        let roots = archetype.entities();
        if !roots.first().is_some_and(|&e| world.has::<PrefabParts>(e)) {
            continue;
        }
        for &root in roots {
            let parts = world.get::<PrefabParts>(root);
            for &part in parts.iter().flat_map(|parts| &parts.0) {
                owners.entry(part).or_insert(root);
            }
        }
    }
    owners
}

// One entity -------------------------------------------------------------

fn entity(ctx: &Ctx, e: Entity) -> Value {
    let world = &ctx.world;
    let Some(ids) = world.components_of(e) else {
        return json!({ "id": e.to_bits(), "alive": false });
    };
    let mut components = serde_json::Map::new();
    let mut closed = Vec::new();
    for &id in ids {
        let component = name_of(world, id);
        match world.get_json(e, &component) {
            Ok(value) => drop(components.insert(component, value)),
            Err(_) => closed.push(component),
        }
    }
    closed.sort_unstable();
    json!({
        "id": e.to_bits(),
        "alive": true,
        "name": name(world, e, ids),
        "components": components,
        "closed": closed,
        "from": origin(ctx, e),
        "replicated": world.has::<crate::net::Replicated>(e) || world.has::<crate::net::Replica>(e),
        "corners": corners(ctx, e),
    })
}

/// Where `e` is in the window: the four corners of its sprite, one after the
/// other, or the eight of the box around its model, each number's bits saying
/// which side of x, y and z it is on. `null` for what isn't in front of the
/// camera, and for what isn't drawn.
fn corners(ctx: &Ctx, e: Entity) -> Value {
    let world = &ctx.world;
    if let (Some(t), Some(sprite)) = (world.get::<Transform2D>(e), world.get::<Sprite>(e)) {
        let covers = ctx.gfx.sprite_box(sprite, world.get::<crate::d2::SpriteSlice>(e));
        let (min, max) = (covers.min, covers.max);
        let around = [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)];
        let place = |corner: Vec2| t.position + Vec2::from_angle(t.rotation).rotate(corner * t.scale);
        return json!(around.map(|corner| ctx.camera.world_to_screen(place(corner)).to_array()));
    }
    #[cfg(feature = "3d")]
    if let (Some(t), Some(model)) = (
        world.get::<crate::d3::Transform>(e),
        world.get::<crate::render::Model>(e),
    ) && let Some((min, max)) = ctx.gfx.assets3d.live_box(model.mesh.id)
    {
        let matrix = t.matrix();
        let corner = |i: usize| {
            let side = |bit: usize, min: f32, max: f32| if i & bit == 0 { min } else { max };
            let at = glam::Vec3::new(side(1, min.x, max.x), side(2, min.y, max.y), side(4, min.z, max.z));
            let at = matrix.transform_point3(at);
            ctx.scene3d.camera.world_to_screen(at).map(|at| at.to_array())
        };
        return json!(std::array::from_fn::<_, 8, _>(corner));
    }
    Value::Null
}

/// The file `e` was loaded from, and what it is called there.
fn origin(ctx: &Ctx, e: Entity) -> Value {
    let world = &ctx.world;
    let in_level = ctx.loaded.binary_search(&e).is_ok();
    let mut from = json!({ "level": ctx.scene_file.as_ref().filter(|_| in_level) });
    let of = |root: Entity| world.get::<PrefabInstance>(root);
    // A part that is an instance itself is the outer one's part first.
    if let Some(&root) = owners(world).get(&e)
        && let (Some(prefab), Some(parts)) = (of(root), world.get::<PrefabParts>(root))
    {
        let at = parts.0.iter().position(|&part| part == e);
        from["prefab"] = json!(prefab.path);
        from["part"] = json!(at.and_then(|at| prefab.parts.get(at)));
        from["root"] = json!(root.to_bits());
    } else if let Some(prefab) = of(e) {
        from["prefab"] = json!(prefab.path);
        from["root"] = json!(e.to_bits());
    }
    from
}

/// The number at `[entity, component, path]`, or null.
fn watched(world: &World, asked: &Value) -> Value {
    let read = || {
        let e = Entity::from_bits(asked[0].as_u64()?);
        let component = world.get_json(e, asked[1].as_str()?).ok()?;
        let path = asked[2].as_str()?;
        let steps = path.split('.').filter(|step| !step.is_empty());
        let value = steps.fold(&component, |value, step| match step.parse::<usize>() {
            Ok(i) if value.is_array() => &value[i],
            _ => &value[step],
        });
        value
            .as_f64()
            .or_else(|| value.as_bool().map(|on| f64::from(u8::from(on))))
    };
    json!(read())
}

// Picking ----------------------------------------------------------------

impl Live {
    /// Looks at what is under window point `at`, and stops the game there.
    pub(crate) fn pick(ctx: &mut Ctx, at: Vec2) {
        ctx.live.picked = under(ctx, at);
        ctx.live.picks += 1;
        ctx.live.picking = false;
        ctx.time.pause();
    }
}

/// What is drawn at window point `at`: the frontmost sprite, else in 3D the
/// first thing in the way.
fn under(ctx: &mut Ctx, at: Vec2) -> Option<Entity> {
    if let Some((e, _)) = ctx.top_sprite(at, true, None) {
        return Some(e);
    }
    #[cfg(feature = "3d")]
    {
        let ray = crate::edit3d::Ray::from_screen(ctx.scene3d.camera_at(at), at);
        let (world, assets) = (&ctx.world, &ctx.gfx.assets3d);
        crate::edit3d::pick_if(world, assets, &ray, |e| world.has::<crate::render::Model>(e)).map(|hit| hit.entity)
    }
    #[cfg(not(feature = "3d"))]
    None
}
