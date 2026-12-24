//! Sprites and their materials as JSON, by the names of their files.

use std::sync::Arc;

use ponko_ecs::{Entity, World};
use ponko_macros::Describe;
use serde::Serialize;
use serde_json::Value;

use super::hash::{HashFn, entity_words};
use super::names::Names;
use super::parts::{Part, share};
use super::{ByFile, add_by_file, from_json, registry_mut, to_json};

::inventory::submit! { Part::Shared(share::<TextureNames>) }
::inventory::submit! { Part::Shared(share::<SpriteMaterialNames>) }

/// The asset names of textures loaded from files (`Graphics::load_texture`), so
/// sprites are saved as `"texture": "crab.png"`. A resource of the game's world.
pub(crate) type TextureNames = Names<crate::texture::Texture>;

/// The material files of sprite materials (`Ctx::load_sprite_material`).
pub(crate) type SpriteMaterialNames = Names<crate::render::SpriteMaterial>;

/// A [`SpriteMaterial`](crate::render::SpriteMaterial) as JSON.
#[derive(Describe, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SpriteMaterialJson {
    /// The material file.
    #[field(asset = "material")]
    file: String,
}

/// Reflects [`SpriteMaterial`](crate::render::SpriteMaterial) as
/// `"SpriteMaterial"`, by its file. One made in code isn't saved.
pub(crate) fn reflect_sprite_material(world: &mut World) {
    if world.get_resource::<SpriteMaterialNames>().is_none() {
        world.insert_resource(SpriteMaterialNames::default());
    }
    add_by_file(
        world,
        "SpriteMaterial",
        &ByFile::<_, SpriteMaterialJson>::new(
            |world, m: &crate::render::SpriteMaterial| {
                let file = world.get_resource::<SpriteMaterialNames>()?.name(m.id)?;
                Some(to_json(&SpriteMaterialJson { file }))
            },
            |world, value| {
                let SpriteMaterialJson { file } = from_json(value)?;
                let names = world.get_resource::<SpriteMaterialNames>();
                names.and_then(|t| t.get(&file)).ok_or_else(|| {
                    format!("material \"{file}\" isn't loaded: ctx.load_sprite_material(\"{file}\") first")
                })
            },
        ),
    );
}

/// A [`Sprite`](crate::d2::Sprite) as JSON: the texture by its file name.
#[derive(Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct SpriteJson {
    pub(super) texture: Option<String>,
    pub(super) color: crate::color::Color,
    pub(super) z: f32,
    pub(super) pivot: glam::Vec2,
    pub(super) region: Option<crate::camera::Rect>,
    /// Written only when set, so unflipped sprites save exactly as before;
    /// saves made before the flips existed load unflipped (`default`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) flip_x: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) flip_y: bool,
}

impl Default for SpriteJson {
    fn default() -> Self {
        Self {
            texture: None,
            color: crate::color::Color::WHITE,
            z: 0.0,
            pivot: glam::Vec2::splat(0.5),
            region: None,
            flip_x: false,
            flip_y: false,
        }
    }
}

/// `None` for a texture made in code: it has no file to name, so the sprite
/// isn't saved (the rest of the entity is).
fn sprite_json(world: &World, s: &crate::d2::Sprite) -> Option<Result<Value, String>> {
    let name = world.get_resource::<TextureNames>()?.name(s.texture.id)?;
    let json = SpriteJson {
        texture: Some(name),
        color: s.color,
        z: s.z,
        pivot: s.pivot,
        region: s.region,
        flip_x: s.flip_x,
        flip_y: s.flip_y,
    };
    Some(to_json(&json))
}

fn sprite_from_json(world: &World, value: Value) -> Result<crate::d2::Sprite, String> {
    let json: SpriteJson = from_json(value)?;
    let name = json
        .texture
        .ok_or("a sprite needs \"texture\": an image in assets/, like \"crab.png\"")?;
    let texture = world
        .get_resource::<TextureNames>()
        .and_then(|t| t.get(&name))
        .ok_or_else(|| format!("texture \"{name}\" isn't loaded: ctx.gfx.load_texture(\"{name}\") first"))?;
    Ok(crate::d2::Sprite {
        texture,
        color: json.color,
        z: json.z,
        pivot: json.pivot,
        region: json.region,
        flip_x: json.flip_x,
        flip_y: json.flip_y,
    })
}

/// Reflects [`Sprite`](crate::d2::Sprite) as `"Sprite"`, its texture saved by
/// file name (see [`TextureNames`]).
pub(crate) fn reflect_sprite(world: &mut World) {
    if world.get_resource::<TextureNames>().is_none() {
        world.insert_resource(TextureNames::default());
    }
    add_by_file(
        world,
        "Sprite",
        &ByFile::<_, SpriteJson>::new(sprite_json, sprite_from_json),
    );
    let reg = registry_mut(world);
    reg.hashers.entry("Sprite".into()).or_insert_with(of_sprites);
}

/// [`HashFn`] of sprites: the texture by id, then the rest field by field.
/// The image and the region of an animated one are its animation's: frames
/// write them, so what it plays is hashed instead.
fn of_sprites() -> HashFn {
    Arc::new(|world: &World, seed: u64| {
        let mut sum = 0u64;
        world
            .query_ref::<(
                Entity,
                &crate::d2::Sprite,
                Option<&crate::sheet::Animation>,
                Option<&crate::sheet::SpriteAnimator>,
            )>()
            .include_disabled()
            .for_each(|(e, s, strip, animator)| {
                if e.is_derived() {
                    return;
                }
                let mut h = entity_words(seed, e);
                // What animates it is hashed as the component it is.
                let region = if strip.is_none() && animator.is_none() {
                    h.word(u64::from(s.texture.id));
                    s.region
                } else {
                    None
                };
                h.value(&s.color);
                h.word(u64::from(s.z.to_bits()));
                h.value(&s.pivot);
                match region {
                    None => h.word(0),
                    Some(r) => {
                        h.word(1);
                        h.value(&r);
                    }
                }
                // Only flipped sprites add a word, so unflipped worlds hash as before.
                if s.flip_x || s.flip_y {
                    h.word(2 | u64::from(s.flip_x) << 2 | u64::from(s.flip_y) << 3);
                }
                sum = sum.wrapping_add(h.finish());
            });
        sum
    })
}
