//! Reflects the sprite-sheet [`Animation`] as `"Animation"`: its sheet (the
//! image by file name, like a sprite's, and the frame size), which frames
//! it plays and how far it got, so prefabs, scenes and saves hold it.

use glam::Vec2;
use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::hash::{self, Words};
use super::{ByFile, Registry, TextureNames, add_by_file};
use crate::import::ClipFiles;
use crate::sheet::{Animation, Place, SpriteAnimator, SpriteSheet};
use crate::texture::Texture;
use ponko_base::floats::{from_json, read_json, to_json};

// A character's skeleton comes back with its files.
#[cfg(feature = "3d")]
::inventory::submit! {
    super::parts::Part::MadeAgain {
        component: World::component_id::<crate::anim::Skeleton>,
        by: World::component_id::<crate::anim::CharacterAnimator>,
    }
}

/// The reflected name.
pub(crate) const NAME: &str = "Animation";

/// An [`Animation`] as JSON. A file needs `texture`, `frame_size` and
/// `fps`; the rest has defaults: the sheet's grid (`columns`, `len`) from the
/// image's size, the frames from `first` to the end of the sheet, looping,
/// from the start. Saves write every field.
#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct AnimationJson {
    /// The image with the frames in a grid.
    #[field(asset = "image")]
    texture: String,
    /// How big one frame is.
    #[field(range = 1.0.., unit = "px")]
    frame_size: Vec2,
    /// Frames in a row; worked out from the image if left out.
    #[field(range = 1.0..)]
    #[serde(default)]
    columns: Option<u32>,
    /// Frames in the whole image; worked out from it if left out.
    #[field(range = 1.0..)]
    #[serde(default)]
    len: Option<u32>,
    /// The first frame to play, counted from 0.
    #[serde(default)]
    first: Option<u32>,
    /// How many to play, from the first; all of them if left out.
    #[field(range = 1.0..)]
    #[serde(default)]
    frames: Option<u32>,
    /// How fast it plays.
    #[field(range = 0.0..=60.0, unit = "frames/s")]
    fps: f32,
    /// Start over at the end, instead of stopping on the last frame.
    #[serde(default)]
    looping: Option<bool>,
    /// How far it has played.
    #[field(unit = "s")]
    #[serde(default)]
    time: Option<f32>,
}

impl AnimationJson {
    /// What can be checked without the image: every number in range.
    fn check(&self) -> Result<(), String> {
        if !(self.frame_size.is_finite() && self.frame_size.min_element() > 0.0) {
            return Err(format!(
                "frame_size must be positive, not {:?}",
                self.frame_size.to_array()
            ));
        }
        for (what, n) in [("columns", self.columns), ("len", self.len), ("frames", self.frames)] {
            if n == Some(0) {
                return Err(format!("{what} must be at least 1"));
            }
        }
        if !self.fps.is_finite() {
            return Err("fps must be a number".into());
        }
        if !self.time.unwrap_or(0.0).is_finite() {
            return Err("time must be a number".into());
        }
        Ok(())
    }

    fn into_animation(self, texture: Texture) -> Result<Animation, String> {
        self.check()?;
        // The grid `SpriteSheet::new` cuts, without its panic for frames
        // bigger than the image: such a sheet shows its first frame.
        let fit = |side: u32, frame: f32| ((side as f32 / frame) as u32).max(1);
        let columns = self.columns.unwrap_or_else(|| fit(texture.width(), self.frame_size.x));
        let len = self
            .len
            .unwrap_or_else(|| columns.saturating_mul(fit(texture.height(), self.frame_size.y)));
        let first = self.first.unwrap_or(0);
        Ok(Animation {
            sheet: SpriteSheet {
                texture,
                frame_size: self.frame_size,
                columns,
                len,
            },
            first,
            frames: self.frames.unwrap_or_else(|| len.saturating_sub(first).max(1)),
            fps: self.fps,
            looping: self.looping.unwrap_or(true),
            time: self.time.unwrap_or(0.0),
        })
    }
}

/// `None` for a sheet whose image was made in code: it has no file to
/// name, so the animation isn't saved (the rest of the entity is).
fn animation_json(world: &World, a: &Animation) -> Option<Result<Value, String>> {
    let texture = world.get_resource::<TextureNames>()?.name(a.sheet.texture.id)?;
    let json = AnimationJson {
        texture,
        frame_size: a.sheet.frame_size,
        columns: Some(a.sheet.columns),
        len: Some(a.sheet.len),
        first: Some(a.first),
        frames: Some(a.frames),
        fps: a.fps,
        looping: Some(a.looping),
        time: Some(a.time),
    };
    Some(to_json(&json))
}

fn animation_from_json(world: &World, value: Value) -> Result<Animation, String> {
    let json: AnimationJson = from_json(value)?;
    let texture = world
        .get_resource::<TextureNames>()
        .and_then(|t| t.get(&json.texture))
        .ok_or_else(|| {
            let name = &json.texture;
            format!("texture \"{name}\" isn't loaded: ctx.gfx.load_texture(\"{name}\") first")
        })?;
    json.into_animation(texture)
}

fn check(value: &Value) -> Result<(), String> {
    read_json::<AnimationJson>(value)?.check()
}

/// What an animation plays, without how far it is: frames advance that.
fn hash_words(a: &Animation, h: &mut Words) {
    h.value(&(
        a.sheet.texture.id,
        a.sheet.frame_size,
        (a.sheet.columns, a.sheet.len, a.first, a.frames),
        a.fps,
        a.looping,
    ));
}

/// Reflects [`CharacterAnimator`](crate::anim::CharacterAnimator), hashed
/// without what frames advance.
#[cfg(feature = "3d")]
pub(crate) fn reflect_character(world: &mut World) {
    use crate::anim::CharacterAnimator;
    super::WorldReflect::reflect::<CharacterAnimator>(world);
    world.resource_mut::<Registry>().hashers.insert(
        "CharacterAnimator".into(),
        hash::of_played::<CharacterAnimator>(|a, h| h.value(&a.asked())),
    );
}

/// Reflects [`Animation`] as `"Animation"`.
pub(crate) fn reflect_animation(world: &mut World) {
    if world.get_resource::<TextureNames>().is_none() {
        world.insert_resource(TextureNames::default());
    }
    let mut how = ByFile::<_, AnimationJson>::new(animation_json, animation_from_json);
    how.check = check;
    add_by_file(world, NAME, &how);
    world
        .resource_mut::<Registry>()
        .hashers
        .insert(NAME.into(), hash::of_played::<Animation>(hash_words));
    reflect_animator(world);
}

/// The reflected name.
pub(crate) const ANIMATOR: &str = "SpriteAnimator";

/// A [`SpriteAnimator`] as JSON: only the file is needed. How far it is comes
/// from saves.
#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct AnimatorJson {
    /// An image cut into clips, or an Aseprite file.
    #[field(asset = "sprite")]
    file: String,
    /// The layer to show, of an Aseprite file with split layers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layer: Option<String>,
    /// What plays; the first clip if left out.
    #[serde(default)]
    clip: Option<String>,
    /// How fast: 1 as the clips say, 0 stands still.
    #[field(range = 0.0..)]
    #[serde(default)]
    speed: Option<f32>,
    /// The clip that plays when this one is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<String>,
    /// How far it has played.
    #[field(read_only)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<PlaceJson>,
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct PlaceJson {
    /// Frames of the clip that are over.
    step: u32,
    /// For how long this one shows.
    #[field(unit = "ms")]
    time: f64,
    /// It holds its last frame.
    finished: bool,
    /// What the game asked for, if that isn't what plays any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked: Option<Asked>,
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The clip.
    clip: String,
    /// The one after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

/// `None` for clips made in code: no file to name.
fn animator_json(_: &World, a: &SpriteAnimator) -> Option<Result<Value, String>> {
    let (file, layer) = a.clips().source();
    let (next, at) = a.place();
    let asked = a.asked();
    let at = (!at.new).then(|| PlaceJson {
        step: at.step,
        time: at.into,
        finished: at.finished,
        asked: (asked != (a.clip(), next)).then(|| Asked {
            clip: asked.0.into(),
            next: asked.1.map(Into::into),
        }),
    });
    Some(to_json(&AnimatorJson {
        file: file?.to_string(),
        layer: layer.map(|l| l.to_string()),
        clip: Some(a.clip().into()),
        speed: Some(a.speed),
        next: next.map(Into::into),
        at,
    }))
}

fn animator_from_json(world: &World, value: Value) -> Result<SpriteAnimator, String> {
    let json: AnimatorJson = from_json(value)?;
    let files = world.get_resource::<ClipFiles>();
    let clips = files
        .and_then(|f| f.get(&json.file, json.layer.as_deref()))
        .ok_or_else(|| {
            let name = &json.file;
            format!("the sprite sheet \"{name}\" isn't loaded: ctx.gfx.load_sprite_clips(\"{name}\") first")
        })?;
    let mut animator = SpriteAnimator::start(clips, json.clip.as_deref()).with_speed(json.speed.unwrap_or(1.0));
    let asked = json.at.as_ref().and_then(|at| at.asked.as_ref());
    let asked = asked.map(|a| (a.clip.as_str(), a.next.as_deref()));
    let at = json.at.as_ref().map_or(Place::START, |at| Place {
        step: at.step,
        into: at.time,
        new: false,
        finished: at.finished,
    });
    animator.resume(json.next.as_deref(), asked, at);
    Ok(animator)
}

/// What the game asked it to play. What plays goes on by itself with the
/// frames.
fn hash_animator(a: &SpriteAnimator, h: &mut Words) {
    let (file, layer) = a.clips().source();
    h.value(&(file.as_deref(), layer.as_deref(), a.asked(), a.speed));
}

fn reflect_animator(world: &mut World) {
    if world.get_resource::<ClipFiles>().is_none() {
        world.insert_resource(ClipFiles::default());
    }
    let how = ByFile::<_, AnimatorJson>::new(animator_json, animator_from_json);
    add_by_file(world, ANIMATOR, &how);
    world
        .resource_mut::<Registry>()
        .hashers
        .insert(ANIMATOR.into(), hash::of_played::<SpriteAnimator>(hash_animator));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflect::WorldReflect;
    use crate::reflect::shape::shape_of;
    use serde_json::json;

    /// A world with `strip.png`, 64 x 32: 4 x 2 frames of 16 x 16.
    fn world() -> (World, Texture) {
        let mut world = World::new();
        reflect_animation(&mut world);
        let texture = Texture::new(3, 64, 32);
        world.resource::<TextureNames>().add(texture.id, "strip.png", texture);
        (world, texture)
    }

    #[test]
    fn animations_round_trip_with_their_place_in_the_sheet() {
        let (mut world, texture) = world();
        let mut walk = Animation::new(SpriteSheet::new(texture, 16, 16), 2..6, 12.0).once();
        walk.time = 0.2;
        let e = world.spawn((walk.clone(),));
        let json = world.get_json(e, NAME).expect("reflected");
        assert_eq!(json["texture"], "strip.png");
        assert_eq!(json["time"], json!(0.2f32));
        let copy = world.spawn_json(json!({ NAME: json })).expect("spawns");
        let copy = world.get::<Animation>(copy).unwrap();
        assert_eq!(copy, &walk);
        assert_eq!(copy.current_frame(), walk.current_frame());
    }

    #[test]
    fn a_file_needs_only_the_image_the_frame_size_and_the_speed() {
        let (mut world, texture) = world();
        let e = world
            .spawn_json(json!({ NAME: { "texture": "strip.png", "frame_size": [16, 16], "fps": 8 } }))
            .expect("spawns");
        let a = world.get::<Animation>(e).unwrap();
        assert_eq!(a, &Animation::new(SpriteSheet::new(texture, 16, 16), 0..8, 8.0));
        let e = world
            .spawn_json(json!({ NAME: { "texture": "strip.png", "frame_size": [16, 16], "fps": 8, "first": 6 } }))
            .expect("spawns");
        assert_eq!(world.get::<Animation>(e).unwrap().frames, 2, "to the end of the sheet");
    }

    #[test]
    fn bad_animation_json_is_an_error_not_a_panic() {
        let (mut world, _) = world();
        let base = json!({ "texture": "strip.png", "frame_size": [16, 16], "fps": 8 });
        for patch in [
            json!({ "frame_size": [0, 16] }),
            json!({ "frames": 0 }),
            json!({ "columns": 0 }),
            json!({ "len": 0 }),
            json!({ "texture": "missing.png" }),
            json!({ "speed": 3 }),
        ] {
            let mut bad = base.clone();
            super::super::merge(&mut bad, patch.clone());
            assert!(world.spawn_json(json!({ NAME: bad })).is_err(), "{patch}");
        }
        let mut no_fps = base;
        no_fps.as_object_mut().unwrap().remove("fps");
        assert!(check(&no_fps).is_err());
        // Frames bigger than the image don't panic: one frame.
        let e = world
            .spawn_json(json!({ NAME: { "texture": "strip.png", "frame_size": [100, 100], "fps": 8 } }))
            .expect("spawns");
        assert_eq!(world.get::<Animation>(e).unwrap().sheet.len, 1);
    }

    #[test]
    fn animations_of_images_made_in_code_are_not_saved() {
        let (mut world, _) = world();
        let unnamed = Texture::new(9, 16, 16);
        let e = world.spawn((Animation::new(SpriteSheet::new(unnamed, 16, 16), 0..1, 1.0),));
        assert!(world.get_json(e, NAME).is_err());
    }

    #[test]
    fn the_schema_matches_the_json() {
        let (mut world, texture) = world();
        let e = world.spawn((Animation::new(SpriteSheet::new(texture, 16, 16), 0..4, 6.0),));
        super::super::asset_shapes::tests::validate(&shape_of::<AnimationJson>(), &world.get_json(e, NAME).unwrap());
    }
}
