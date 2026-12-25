//! How the fog looks on this machine: [`FogPicture`]. Nothing here is part of
//! the simulation.

use glam::{IVec2, Vec2, Vec4};
use ponko_ecs::{Entity, Or, With, World};

use super::{FogOfWar, HiddenInFog, Remembered, RememberedInFog, TILE, Team, tiles};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::gfx::Graphics;
use crate::hierarchy::WorldHierarchy as _;
use crate::texture::Texture;

/// Texels along a side of the picture at most: a longer map has several cells
/// in each.
const MOST_TEXELS: i32 = 2048;
/// Where the things that aren't seen are while a frame is drawn: so far away
/// that no camera, light or ear reaches them.
const AWAY: f32 = 1.0e7;

/// What [`FogPicture`] draws over the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogLook {
    /// The colour where the team has never been. Default black.
    pub unseen: Color,
    /// How bright it is where the team has been and doesn't look now, 0 to 1.
    /// Default 0.55. With 1 (and `saturation` 1) a place once seen stays as
    /// it is: a map that fills in.
    pub remembered: f32,
    /// How colourful it is there, 0 (gray) to 1. Default 0.35.
    pub saturation: f32,
    /// How long a place takes to light up or go dark, in seconds. Default
    /// 0.25.
    pub fade: f32,
    /// How soft the edges are: 1 (the default) round and blurred, 0 the
    /// cells as they are, for pixel art.
    pub softness: f32,
}

impl Default for FogLook {
    fn default() -> Self {
        Self {
            unseen: Color::BLACK,
            remembered: 0.55,
            saturation: 0.35,
            fade: 0.25,
            softness: 1.0,
        }
    }
}

/// Whose fog this machine draws, and how: a resource. Without one it is team
/// 0's, with the default [`FogLook`].
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, me: u8) {
/// use ponko::fog::{FogLook, FogPicture, Team};
/// let navy = FogLook { unseen: Color::hex(0x0A1020), ..default() };
/// ctx.world.insert_resource(FogPicture::of(Team(me)).with_look(navy));
/// # }
/// ```
///
/// It is over the whole world, in every camera (a minimap's too), under the
/// UI. It is this machine's alone: in lockstep and in a replicated game each
/// player has their own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogPicture {
    /// Whether there is fog on the screen. Default true. Without it everything
    /// is seen: for a replay, or a player who is out.
    pub on: bool,
    /// How it looks.
    pub look: FogLook,
    teams: u32,
}

/// What the engine keeps to draw the fog, whatever the game does with its
/// [`FogPicture`]: a resource.
#[derive(Debug, Default)]
struct Kept {
    drawn: Option<Box<Drawn>>,
    away: Vec<(Entity, Place)>,
}

impl Default for FogPicture {
    fn default() -> Self {
        Self::of(Team::default())
    }
}

impl FogPicture {
    /// What `team` sees.
    #[must_use]
    pub fn of(team: Team) -> Self {
        Self {
            on: true,
            look: FogLook::default(),
            teams: team.bit(),
        }
    }

    /// The same, and what `team` sees as well: allies who share their sight.
    #[must_use]
    pub fn and(self, team: Team) -> Self {
        Self {
            teams: self.teams | team.bit(),
            ..self
        }
    }

    /// The same with another look.
    #[must_use]
    pub fn with_look(self, look: FogLook) -> Self {
        Self { look, ..self }
    }

    /// Shows what `team` sees from now on, and nothing else.
    pub fn show(&mut self, team: Team) {
        self.teams = team.bit();
    }
}

/// Where something is that is away.
#[derive(Debug, Clone, Copy)]
enum Place {
    Flat(Vec2),
    #[cfg(feature = "3d")]
    Solid(glam::Vec3),
}

/// The teams on the screen, if there is fog on it.
fn watching(world: &World) -> Option<(&FogOfWar, u32)> {
    let fog = world.get_resource::<FogOfWar>()?;
    match world.get_resource::<FogPicture>() {
        Some(picture) => picture.on.then_some((fog, picture.teams)),
        None => Some((fog, Team::default().bit())),
    }
}

/// Whether the fog hides `e` by a component of its own.
fn hides_itself(world: &World, fog: &FogOfWar, teams: u32, e: Entity) -> bool {
    if let Some(memory) = world.get::<Remembered>(e) {
        return memory.teams & teams == 0 || fog.now_around(fog.origin + memory.at, memory.radius) & teams != 0;
    }
    let building = world.get::<RememberedInFog>(e);
    if building.is_none() && !world.has::<HiddenInFog>(e) {
        return false;
    }
    if world.get::<Team>(e).is_some_and(|team| team.bit() & teams != 0) {
        return false;
    }
    let Some(at) = place(world, fog, e) else { return false };
    fog.now_around(at, building.map_or(0.0, |b| b.radius)) & teams == 0
}

/// Where `e` is on the map; one that is away, where it really is.
fn place(world: &World, fog: &FogOfWar, e: Entity) -> Option<Vec2> {
    let away = world.get_resource::<Kept>().map_or(&[][..], |k| &k.away);
    let really = away.iter().find(|(other, _)| *other == e).map(|(_, place)| *place);
    #[cfg(feature = "3d")]
    if fog.on_ground {
        let at = match really {
            Some(Place::Solid(at)) => at,
            _ => world.get::<crate::d3::Transform>(e)?.position,
        };
        return Some(super::FogPlace::flat(at));
    }
    match really {
        Some(Place::Flat(at)) => Some(at),
        _ if fog.on_ground => None,
        _ => Some(world.get::<Transform2D>(e)?.position),
    }
}

/// Whether the fog on this machine's screen hides `e`, or what it hangs off.
pub(crate) fn hides(world: &World, e: Entity) -> bool {
    let Some((fog, teams)) = watching(world) else {
        return false;
    };
    std::iter::once(e)
        .chain(world.ancestors(e))
        .any(|e| hides_itself(world, fog, teams, e))
}

/// # Fog of war
impl Ctx {
    /// Whether the fog of war on this screen hides `e`, or what it hangs off:
    /// it is [`HiddenInFog`] or [`RememberedInFog`], and the team on the
    /// screen doesn't see it. For what a game draws itself, such as a bar over
    /// an enemy.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// fn name(ctx: &mut Ctx, enemy: Entity, at: Vec2) {
    ///     if !ctx.hidden_in_fog(enemy) {
    ///         ctx.gfx.draw_text("Thief", at, 16.0, Color::WHITE);
    ///     }
    /// }
    /// ```
    #[must_use]
    pub fn hidden_in_fog(&self, e: Entity) -> bool {
        hides(&self.world, e)
    }
}

/// Runs `run`, a part of the engine that draws, clicks or hears, while nothing
/// the fog hides is there. The game's own code never runs meanwhile.
pub(crate) fn without_hidden<T>(ctx: &mut Ctx, run: impl FnOnce(&mut Ctx) -> T) -> T {
    if ctx
        .world
        .get_resource::<Kept>()
        .is_some_and(|kept| !kept.away.is_empty())
    {
        // Within another: they are away already.
        return run(ctx);
    }
    put_away(&mut ctx.world);
    let done = run(ctx);
    bring_back(&mut ctx.world);
    done
}

/// Takes what isn't seen away until [`bring_back`]: moved far off, for every
/// way there is to draw, light, click or hear something.
fn put_away(world: &mut World) {
    if watching(world).is_none() {
        return;
    }
    let mut hidden: Vec<Entity> = world
        .query::<Entity>()
        .filter::<Or<(With<HiddenInFog>, With<RememberedInFog>, With<Remembered>)>>()
        .iter()
        .collect();
    if hidden.is_empty() {
        return;
    }
    if let Some((fog, teams)) = watching(world) {
        hidden.retain(|&e| hides_itself(world, fog, teams, e));
    }
    let mut away = world
        .get_resource_mut::<Kept>()
        .map_or_else(Vec::new, |kept| std::mem::take(&mut kept.away));
    for root in hidden {
        let own = away.len();
        let mut note = |world: &World, e: Entity| {
            if let Some(t) = world.get::<Transform2D>(e) {
                away.push((e, Place::Flat(t.position)));
            }
            #[cfg(feature = "3d")]
            if let Some(t) = world.get::<crate::d3::Transform>(e) {
                away.push((e, Place::Solid(t.position)));
            }
        };
        note(world, root);
        for e in world.descendants(root) {
            note(world, e);
        }
        for &(e, _) in &away[own..] {
            if let Some(t) = world.get_mut::<Transform2D>(e)
                && t.position.x < AWAY / 2.0
            {
                t.position += Vec2::splat(AWAY);
            }
            #[cfg(feature = "3d")]
            if let Some(t) = world.get_mut::<crate::d3::Transform>(e)
                && t.position.x < AWAY / 2.0
            {
                t.position += glam::Vec3::new(AWAY, -AWAY, 0.0);
            }
        }
    }
    match world.get_resource_mut::<Kept>() {
        Some(kept) => kept.away = away,
        None => world.insert_resource(Kept { away, drawn: None }),
    }
}

/// Puts back what [`put_away`] moved, where nothing has moved it since.
fn bring_back(world: &mut World) {
    let Some(kept) = world.get_resource_mut::<Kept>().filter(|kept| !kept.away.is_empty()) else {
        return;
    };
    let mut away = std::mem::take(&mut kept.away);
    // Last first: one that was noted twice ends where its first note says.
    for (e, place) in away.drain(..).rev() {
        match place {
            Place::Flat(at) => {
                if let Some(t) = world.get_mut::<Transform2D>(e)
                    && t.position.x > AWAY / 2.0
                {
                    t.position = at;
                }
            }
            #[cfg(feature = "3d")]
            Place::Solid(at) => {
                if let Some(t) = world.get_mut::<crate::d3::Transform>(e)
                    && t.position.x > AWAY / 2.0
                {
                    t.position = at;
                }
            }
        }
    }
    world.resource_mut::<Kept>().away = away;
}

/// The fog on the GPU.
#[derive(Debug)]
struct Drawn {
    texture: Texture,
    effect: Effect,
    /// Cells along each side of the map's box, and of a texel.
    cells: IVec2,
    step: i32,
    texels: IVec2,
    teams: u32,
    /// The tiles as they were when they were last looked at.
    stamps: Vec<u64>,
    /// What each texel shows (looked at now, ever) and what it is to show.
    shown: Vec<[u8; 2]>,
    aim: Vec<[u8; 2]>,
    /// The texels on their way.
    moving: Vec<u32>,
    /// Tiles whose texels changed since the last upload.
    dirty: Vec<bool>,
    /// The part of a step of brightness that is still to come.
    rest: f32,
    pixels: Vec<u8>,
}

#[derive(Debug)]
enum Effect {
    Flat(crate::d2::Effect),
    #[cfg(feature = "3d")]
    Solid(crate::d3::Effect, crate::render::Material),
}

/// A brightness as the byte that is read as that brightness.
fn encoded(brightness: u8) -> u8 {
    static BYTES: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let bytes = BYTES.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            let s = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0).round() as u8
        })
    });
    bytes[usize::from(brightness)]
}

const SHARED: &str = include_str!("fog.wgsl");
const FLAT: &str = "
fn fog_texel(uv: vec2<f32>) -> vec2<f32> {
    return material_sample0(uv).rg;
}
fn effect(p: Pixel) -> vec4<f32> {
    let m = material.params;
    return vec4<f32>(fog_over(p.color.rgb, p.world, m[0], m[1], m[2], m[3]), p.color.a);
}
";
#[cfg(feature = "3d")]
const SOLID: &str = "
fn fog_texel(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(custom_texture0, material_sampler, uv, 0.0).rg;
}
fn effect(p: Pixel) -> vec3<f32> {
    if p.sky {
        return p.color;
    }
    let m = material.custom;
    return fog_over(p.color, p.world.xz, m[0], m[1], m[2], m[3]);
}
";

impl Drawn {
    fn new(gfx: &mut Graphics, fog: &FogOfWar) -> Self {
        let cells = fog.cells.size;
        let mut step = 1;
        while (cells.max_element() + step - 1) / step > MOST_TEXELS {
            step *= 2;
        }
        let texels = tiles(cells, step);
        let count = texels.element_product() as usize;
        let black = [0, 0, 0, 255].repeat(count);
        let texture = gfx.create_texture(texels.x as u32, texels.y as u32, &black);
        gfx.set_texture_filter(texture, crate::texture::TextureFilter::Linear);
        let flat = |gfx: &mut Graphics| Effect::Flat(gfx.create_effect2d("fog of war", &format!("{SHARED}{FLAT}")));
        #[cfg(feature = "3d")]
        let effect = if fog.on_ground {
            let desc = crate::render::MaterialDesc::default().with_custom_textures([Some(texture), None]);
            let material = gfx.create_material(desc);
            Effect::Solid(gfx.create_effect("fog of war", &format!("{SHARED}{SOLID}")), material)
        } else {
            flat(gfx)
        };
        #[cfg(not(feature = "3d"))]
        let effect = flat(gfx);
        let across = tiles(cells, TILE);
        Self {
            texture,
            effect,
            cells,
            step,
            texels,
            teams: 0,
            stamps: vec![0; across.element_product() as usize],
            shown: vec![[0; 2]; count],
            aim: vec![[0; 2]; count],
            moving: Vec::new(),
            dirty: vec![false; across.element_product() as usize],
            rest: 0.0,
            pixels: Vec::new(),
        }
    }

    fn free(self, gfx: &mut Graphics) {
        match self.effect {
            Effect::Flat(effect) => gfx.free(effect),
            #[cfg(feature = "3d")]
            Effect::Solid(effect, material) => {
                gfx.free(effect);
                gfx.free(material);
            }
        }
        gfx.free(self.texture);
    }

    fn fits(&self, fog: &FogOfWar) -> bool {
        let flat = matches!(self.effect, Effect::Flat(_));
        self.cells == fog.cells.size && flat != fog.on_ground
    }

    /// Looks for what changed, and goes on fading.
    fn follow(&mut self, fog: &FogOfWar, teams: u32, fade: f32, dt: f32) {
        // Another team's fog, or the first, is there at once.
        let at_once = std::mem::replace(&mut self.teams, teams) != teams || fade <= 0.0;
        let across = tiles(self.cells, TILE);
        for (tile, &stamp) in fog.cells.stamps.iter().enumerate() {
            if self.stamps[tile] == stamp && !at_once {
                continue;
            }
            self.stamps[tile] = stamp;
            let from = IVec2::new(tile as i32 % across.x, tile as i32 / across.x) * TILE;
            self.look_at(fog, from, teams);
        }
        self.rest += if at_once {
            255.0
        } else {
            (dt / fade).clamp(0.0, 1.0) * 255.0
        };
        let by = self.rest as u8;
        self.rest = if by == 255 { 0.0 } else { self.rest - f32::from(by) };
        if by == 0 {
            return;
        }
        let tile = TILE / self.step;
        let (shown, aim, dirty, wide) = (&mut self.shown, &self.aim, &mut self.dirty, self.texels.x);
        self.moving.retain(|&i| {
            let (now, to) = (&mut shown[i as usize], aim[i as usize]);
            for (now, to) in now.iter_mut().zip(to) {
                *now = to.clamp(now.saturating_sub(by), now.saturating_add(by));
            }
            let at = IVec2::new(i as i32 % wide, i as i32 / wide) / tile;
            dirty[(at.y * across.x + at.x) as usize] = true;
            *now != to
        });
    }

    /// What the texels of a tile are to show.
    fn look_at(&mut self, fog: &FogOfWar, from: IVec2, teams: u32) {
        let step = self.step;
        let to = (from + TILE).min(self.cells);
        for y in (from.y..to.y).step_by(step as usize) {
            for x in (from.x..to.x).step_by(step as usize) {
                let (mut now, mut seen) = (0, 0);
                for cy in y..(y + step).min(to.y) {
                    let row = (cy * self.cells.x) as usize;
                    for i in row + x as usize..row + (x + step).min(to.x) as usize {
                        now |= fog.cells.now[i];
                        seen |= fog.cells.seen[i];
                    }
                }
                let i = (y / step * self.texels.x + x / step) as usize;
                let aim = [now, seen].map(|bits| if bits & teams != 0 { u8::MAX } else { 0 });
                if self.aim[i] != aim {
                    if self.aim[i] == self.shown[i] {
                        self.moving.push(i as u32);
                    }
                    self.aim[i] = aim;
                }
            }
        }
    }

    /// Hands the texels that changed to the GPU, tiles beside each other at
    /// once.
    fn upload(&mut self, gfx: &mut Graphics) {
        let across = tiles(self.cells, TILE).x as usize;
        let tile = TILE / self.step;
        for (row, tiles) in self.dirty.chunks_mut(across).enumerate() {
            let mut x = 0;
            while x < across {
                if !std::mem::take(&mut tiles[x]) {
                    x += 1;
                    continue;
                }
                let first = x;
                while x < across && (x == first || std::mem::take(&mut tiles[x])) {
                    x += 1;
                }
                let lo = IVec2::new(first as i32, row as i32) * tile;
                let hi = (IVec2::new(x as i32, row as i32 + 1) * tile).min(self.texels);
                self.pixels.clear();
                for y in lo.y..hi.y {
                    let line = (y * self.texels.x) as usize;
                    for &[now, seen] in &self.shown[line + lo.x as usize..line + hi.x as usize] {
                        self.pixels.extend([encoded(now), encoded(seen), 0, 255]);
                    }
                }
                let size = (hi - lo).as_uvec2();
                gfx.update_texture_region(self.texture, lo.x as u32, lo.y as u32, size.x, size.y, &self.pixels);
            }
        }
    }
}

/// The values the shader reads.
fn values(fog: &FogOfWar, look: &FogLook, step: i32) -> [Vec4; 4] {
    let [zero, x, y] = fog.axes();
    let all = x.perp_dot(y) * step as f32;
    let (a, b) = (Vec2::new(y.y, -x.y) / all, Vec2::new(-y.x, x.x) / all);
    let from = Vec2::splat(0.5 / step as f32) - a * zero.x - b * zero.y;
    let size = fog.cells.size.as_vec2() / step as f32;
    let [r, g, bl, _] = look.unseen.to_linear().map(|v| v as f32);
    // As bright as it looks, not as much light.
    let light = look.remembered.max(0.0).powf(2.2);
    [
        Vec4::new(a.x, a.y, b.x, b.y),
        Vec4::new(from.x, from.y, size.x, size.y),
        Vec4::new(r, g, bl, light),
        Vec4::new(look.saturation, look.softness.clamp(0.0, 1.0), 0.0, 0.0),
    ]
}

/// Lays the fog over the frame that is about to be drawn; whether it did.
pub(crate) fn show(ctx: &mut Ctx) -> bool {
    if ctx.gfx.renderer.is_none() || watching(&ctx.world).is_none() {
        return false;
    }
    let dt = ctx.time.frame_dt();
    let picture = ctx.world.get_resource::<FogPicture>().copied().unwrap_or_default();
    let mut kept = ctx.world.remove_resource::<Kept>().unwrap_or_default();
    let fog = ctx.world.resource::<FogOfWar>();
    if kept.drawn.as_ref().is_some_and(|d| !d.fits(fog))
        && let Some(old) = kept.drawn.take()
    {
        old.free(&mut ctx.gfx);
    }
    let drawn = kept
        .drawn
        .get_or_insert_with(|| Box::new(Drawn::new(&mut ctx.gfx, fog)));
    drawn.follow(fog, picture.teams, picture.look.fade, dt);
    drawn.upload(&mut ctx.gfx);
    let params = values(fog, &picture.look, drawn.step);
    match drawn.effect {
        Effect::Flat(effect) => {
            let over = crate::d2::ScreenEffect {
                params,
                ..crate::d2::ScreenEffect::new(effect).with_texture(0, drawn.texture)
            };
            ctx.gfx.post2d.effects.insert(0, over);
        }
        #[cfg(feature = "3d")]
        Effect::Solid(effect, material) => {
            let desc = crate::render::MaterialDesc::default()
                .with_custom_textures([Some(drawn.texture), None])
                .with_custom(params);
            ctx.gfx.update_material(material, desc);
            let over = crate::d3::ScreenEffect::new(effect).with_material(material);
            let passes = &mut ctx.scene3d.passes;
            passes.effects.insert(0, over);
            // One with a background of its own shows a thing, not the world.
            for camera in passes.target_cameras.iter_mut().filter(|c| c.clear.is_none()) {
                camera.effects.insert(0, over);
            }
        }
    }
    ctx.world.insert_resource(kept);
    true
}

/// After the frame: takes the fog out of the game's lists again.
pub(crate) fn shown(ctx: &mut Ctx) {
    let Some(drawn) = ctx.world.get_resource::<Kept>().and_then(|k| k.drawn.as_deref()) else {
        return;
    };
    match drawn.effect {
        Effect::Flat(effect) => ctx.gfx.post2d.effects.retain(|e| e.effect != effect),
        #[cfg(feature = "3d")]
        Effect::Solid(effect, _) => {
            let passes = &mut ctx.scene3d.passes;
            passes.effects.retain(|e| e.effect != effect);
            for camera in &mut passes.target_cameras {
                camera.effects.retain(|e| e.effect != effect);
            }
        }
    }
}
