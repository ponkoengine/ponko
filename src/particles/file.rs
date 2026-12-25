//! Effects from files: a prefab of emitters, played by its name.

use std::rc::Rc;

use glam::Vec2;
#[cfg(feature = "3d")]
use glam::Vec3;
use ponko_ecs::Entity;

use super::Sealed;
use crate::ctx::Ctx;
use crate::d2;
#[cfg(feature = "3d")]
use crate::d3;
use crate::error::{Error, ErrorKind};
use crate::hierarchy::WorldHierarchy as _;
use crate::scene::Placement;

/// The emitters of an effect file, placed relative to its root.
pub(crate) struct EffectFile {
    /// How the file turns and scales its root.
    root2d: d2::Transform,
    #[cfg(feature = "3d")]
    root3d: d3::Transform,
    parts: Vec<Part>,
}

enum Part {
    Flat(d2::ParticleSettings, d2::Transform),
    #[cfg(feature = "3d")]
    Solid(d3::ParticleSettings, d3::Transform),
}

/// Where the emitters of the effect being played are relative to it.
#[derive(Clone, Copy)]
pub(super) enum Placed {
    Flat(Entity, d2::Transform),
    #[cfg(feature = "3d")]
    Solid(Entity, d3::Transform),
}

/// A direction in 2D or 3D, for
/// [`PlayedEffect::facing`](super::PlayedEffect::facing) of an effect from a
/// file: a `Vec2` or a `Vec3` turns into one.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum EffectDirection {
    /// Of a 2D effect.
    D2(Vec2),
    /// Of a 3D effect.
    #[cfg(feature = "3d")]
    D3(Vec3),
}

impl From<Vec2> for EffectDirection {
    fn from(way: Vec2) -> Self {
        Self::D2(way)
    }
}

#[cfg(feature = "3d")]
impl From<Vec3> for EffectDirection {
    fn from(way: Vec3) -> Self {
        Self::D3(way)
    }
}

/// # Effects
impl Ctx {
    /// Reads effect file `path` ahead, so that the first
    /// [`play_effect`](Self::play_effect) with it doesn't wait for its images.
    ///
    /// # Errors
    /// Those of [`spawn_prefab`](Self::spawn_prefab), and
    /// [`ErrorKind::Unsupported`] for a prefab without an emitter.
    pub fn load_effect(&mut self, path: &str) -> Result<(), Error> {
        let file = self.read_effect(path)?;
        self.effects.files.insert(path.to_string(), Some(file));
        Ok(())
    }

    fn read_effect(&mut self, path: &str) -> Result<Rc<EffectFile>, Error> {
        let (mut apart, root) = self.prefab_apart(path)?;
        // The root's own turn and size are kept apart: the parts, also those
        // that are attached, are placed relative to it.
        let root2d = apart.get::<d2::Transform>(root).copied().unwrap_or_default();
        #[cfg(feature = "3d")]
        let root3d = apart.get::<d3::Transform>(root).copied().unwrap_or_default();
        if let Some(at) = apart.get_mut::<d2::Transform>(root) {
            *at = d2::Transform::default();
        }
        #[cfg(feature = "3d")]
        if let Some(at) = apart.get_mut::<d3::Transform>(root) {
            *at = d3::Transform::default();
        }
        apart.update_hierarchy();
        let mut parts = Vec::new();
        let flat = apart.query_ref::<(Entity, &d2::ParticleEmitter, Option<&d2::Transform>)>();
        for (e, emitter, at) in flat.iter() {
            let at = at.copied().unwrap_or_default();
            parts.push((e, Part::Flat(emitter.settings().clone(), at)));
        }
        #[cfg(feature = "3d")]
        {
            let solid = apart.query_ref::<(Entity, &d3::ParticleEmitter, Option<&d3::Transform>)>();
            for (e, emitter, at) in solid.iter() {
                let at = at.copied().unwrap_or_default();
                parts.push((e, Part::Solid(emitter.settings().clone(), at)));
            }
        }
        // As they are in the file, however the world keeps them.
        parts.sort_by_key(|(e, _)| *e);
        if parts.is_empty() {
            return Err(Error::new(ErrorKind::Unsupported, "nothing in it gives off particles").with_path(path));
        }
        Ok(Rc::new(EffectFile {
            root2d: d2::Transform {
                position: Vec2::ZERO,
                ..root2d
            },
            #[cfg(feature = "3d")]
            root3d: d3::Transform {
                position: Vec3::ZERO,
                ..root3d
            },
            parts: parts.into_iter().map(|(_, part)| part).collect(),
        }))
    }

    /// The effect `path`, read when it is played for the first time and
    /// after its file changed. Says once what is wrong with it.
    fn effect_file(&mut self, path: &str) -> Option<Rc<EffectFile>> {
        if let Some(file) = self.effects.files.get(path) {
            return file.clone();
        }
        let began = web_time::Instant::now();
        let file = match self.read_effect(path) {
            Ok(file) => {
                ponko_base::messages::repaired(path, began);
                Some(file)
            }
            Err(e) => {
                ponko_base::say!(Error in path, "the effect {path:?} can't be played: {e}");
                None
            }
        };
        self.effects.files.insert(path.to_string(), file.clone());
        file
    }
}

impl super::EffectSettings for str {}

impl Sealed for str {
    type At = Placement;
    type Direction = EffectDirection;

    #[track_caller]
    fn spawn(&self, ctx: &mut Ctx, at: Placement) -> Entity {
        ctx.effects.placed.clear();
        let Some(file) = ctx.effect_file(self) else {
            return Entity::NOBODY;
        };
        for part in &file.parts {
            let placed = match (part, at) {
                (Part::Flat(settings, offset), Placement::Position2(_) | Placement::D2(_)) => {
                    // The file's own turn and size stay with a mere position.
                    let offset = match at {
                        Placement::Position2(_) => file.root2d.to_world(offset),
                        _ => *offset,
                    };
                    Placed::Flat(settings.spawn(ctx, offset), offset)
                }
                #[cfg(feature = "3d")]
                (Part::Solid(settings, offset), Placement::Position3(_) | Placement::D3(_)) => {
                    let offset = match at {
                        Placement::Position3(_) => crate::attach::compose3d(&file.root3d, offset),
                        _ => *offset,
                    };
                    Placed::Solid(settings.spawn(ctx, offset), offset)
                }
                #[cfg(feature = "3d")]
                _ => {
                    let (is, needs) = match part {
                        Part::Flat(..) => ("2D", "a Vec2 or a d2::Transform"),
                        Part::Solid(..) => ("3D", "a Vec3 or a d3::Transform"),
                    };
                    let e = format!("the effect {self:?} is {is}: play it at {needs}");
                    if ctx.effects.said.insert(self.to_string()) {
                        ponko_base::say!(Warn, "{e}");
                    }
                    continue;
                }
            };
            ctx.effects.placed.push(placed);
        }
        Self::place(ctx, Entity::NOBODY, at, None);
        match ctx.effects.placed.first() {
            Some(Placed::Flat(e, _)) => *e,
            #[cfg(feature = "3d")]
            Some(Placed::Solid(e, _)) => *e,
            None => Entity::NOBODY,
        }
    }

    fn turned(at: Placement, direction: EffectDirection) -> Placement {
        match (at, direction) {
            (Placement::Position2(p), EffectDirection::D2(way)) => {
                Placement::D2(d2::ParticleSettings::turned(d2::Transform::at(p), way))
            }
            (Placement::D2(t), EffectDirection::D2(way)) => Placement::D2(d2::ParticleSettings::turned(t, way)),
            #[cfg(feature = "3d")]
            (Placement::Position3(p), EffectDirection::D3(way)) => {
                Placement::D3(d3::ParticleSettings::turned(d3::Transform::at(p), way))
            }
            #[cfg(feature = "3d")]
            (Placement::D3(t), EffectDirection::D3(way)) => Placement::D3(d3::ParticleSettings::turned(t, way)),
            #[cfg(feature = "3d")]
            _ => at,
        }
    }

    /// Places all emitters of the effect played last.
    fn place(ctx: &mut Ctx, _: Entity, at: Placement, to: Option<Entity>) {
        let placed = std::mem::take(&mut ctx.effects.placed);
        for part in &placed {
            match (*part, at) {
                (Placed::Flat(e, offset), Placement::Position2(_) | Placement::D2(_)) => {
                    let at = match at {
                        Placement::Position2(p) => d2::Transform::at(p),
                        Placement::D2(at) => at,
                        #[cfg(feature = "3d")]
                        _ => continue,
                    };
                    d2::ParticleSettings::place(ctx, e, at.to_world(&offset), to);
                }
                #[cfg(feature = "3d")]
                (Placed::Solid(e, offset), Placement::Position3(_) | Placement::D3(_)) => {
                    let at = match at {
                        Placement::Position3(p) => d3::Transform::at(p),
                        Placement::D3(at) => at,
                        _ => continue,
                    };
                    d3::ParticleSettings::place(ctx, e, crate::attach::compose3d(&at, &offset), to);
                }
                #[cfg(feature = "3d")]
                _ => {}
            }
        }
        ctx.effects.placed = placed;
    }
}
