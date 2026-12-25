//! What the engine's components are for, in one line, and where the list
//! of components to add puts them.

use crate::document::words;
use crate::icons;
use crate::schema::Component;
use crate::view::Kind;

/// Which entities a component is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    Flat,
    Solid,
    Any,
}

impl For {
    pub fn fits(self, kind: Kind) -> bool {
        match self {
            Self::Flat => kind == Kind::Flat,
            Self::Solid => kind == Kind::Solid,
            Self::Any => true,
        }
    }
}

pub struct About {
    pub name: &'static str,
    pub group: &'static str,
    pub on: For,
    pub help: &'static str,
    /// Added with it where they are missing: what it doesn't work without,
    /// or is hardly ever without.
    pub with: &'static [&'static str],
}

/// The groups in the order they are listed.
pub const GROUPS: [&str; 8] = [
    "This game",
    "Look",
    "Light",
    "Physics",
    "Movement",
    "Particles",
    "Behaviour",
    "More",
];

const fn about(
    name: &'static str,
    group: &'static str,
    on: For,
    help: &'static str,
    with: &'static [&'static str],
) -> About {
    About {
        name,
        group,
        on,
        help,
        with,
    }
}

use For::{Any, Flat, Solid};

#[rustfmt::skip]
pub const ALL: &[About] = &[
    about("Sprite", "Look", Flat, "Shows a picture", &[]),
    about("Animation", "Look", Flat, "Plays one strip of a sprite sheet over and over: a torch, a coin", &["Sprite"]),
    about("SpriteSlice", "Look", Flat, "Makes it longer without stretching its edges: a platform, a sign", &["Sprite"]),
    about("SpriteMask", "Look", Flat, "Its picture decides where others are seen: a window, a spotlight", &["Sprite"]),
    about("MaskedBy", "Look", Flat, "Only seen inside of a mask, or outside of it", &["Sprite"]),
    about("Backdrop", "Look", Flat, "Scrolls slower than the camera and fills the view: a sky, hills", &["Sprite"]),
    about("Parallax", "Look", Flat, "Moves slower or faster than the camera, as if far away or near", &[]),
    about("SpriteAnimator", "Look", Flat, "Plays the clips of a sprite by name: idle, run, jump", &[]),
    about("SpriteMaterial", "Look", Flat, "Draws the picture with a shader: glowing, dissolving", &["Sprite"]),
    about("Skeleton2D", "Look", Flat, "Moves pictures with bones", &[]),
    about("Text2D", "Look", Flat, "Text among the pictures: a sign, a name over a door", &[]),
    about("Model", "Look", Solid, "Shows a 3D model", &[]),
    about("ModelMaterial", "Look", Solid, "Paints the whole model with another material", &["Model"]),
    about("ModelMaterials", "Look", Solid, "Paints parts of the model with other materials", &["Model"]),
    about("Decal3D", "Look", Solid, "Lays a picture over what it touches: dirt, a sign, a puddle", &[]),
    about("ReceivesDecals", "Look", Solid, "Which decals show on the model", &["Model"]),
    about("LodGroup", "Look", Solid, "Simpler models when it is far away", &[]),
    about("LodHysteresis", "Look", Solid, "Keeps its simpler models from flickering back and forth", &["LodGroup"]),
    about("LodFadeTime", "Look", Solid, "Fades from one level of detail to the next", &["LodGroup"]),
    about("SkinOf", "Look", Solid, "Moves with the skeleton of another entity: clothes, hair", &["Model"]),
    about("TileMapFile", "Look", Flat, "Shows a map of tiles, which Tab paints in the view", &[]),
    about("TerrainFile", "Look", Solid, "Shows the ground of a terrain file", &[]),
    about("ScatterFile", "Look", Solid, "Forests, rocks or plants where they are painted; Tab paints them in the view", &[]),
    about("BlockMap", "Look", Solid, "Rooms, walls and ramps of blocks, solid too; Tab builds them in the view", &[]),
    about("Water", "Look", Solid, "A lake, a river or the sea, with waves", &[]),
    about("Grass", "Look", Solid, "Grass or flowers on a terrain, where a layer is painted, or on a flat patch", &[]),
    about("PushesGrass", "Look", Solid, "Bends the grass it walks through", &[]),
    about("FogSight", "Behaviour", Any, "Sees this far in the fog of war", &[]),
    about("FogTeam", "Behaviour", Any, "Whose eyes it is in the fog of war", &[]),
    about("HiddenInFog", "Behaviour", Any, "Only shown while the player's team sees it: an enemy", &[]),
    about("RememberedInFog", "Behaviour", Any, "Shown as the player's team saw it last: a building", &[]),
    about("RenderLayers", "Look", Any, "Which cameras see it", &[]),
    about("PointLight2D", "Light", Flat, "Shines to all sides: a lamp, a fire", &[]),
    about("SpotLight2D", "Light", Flat, "Shines in a cone: a torch, a headlight", &[]),
    about("DirectionalLight2D", "Light", Flat, "Shines everywhere from one side: the sun", &[]),
    about("Occluder2D", "Light", Flat, "Stops light and casts a shadow", &[]),
    about("PointLight3D", "Light", Solid, "Shines to all sides: a lamp, a fire", &[]),
    about("SpotLight3D", "Light", Solid, "Shines in a cone: a torch, a headlight", &[]),
    about("ShadowMesh", "Light", Solid, "Casts the shadow of another, simpler model, or none", &["Model"]),
    about("Unbaked", "Light", Solid, "Moves: isn't in the level's baked light", &["Model"]),
    about("ShadowOnly", "Light", Solid, "Can't be seen, but casts its shadow", &["Model"]),
    about("ReflectionProbe3D", "Light", Solid, "What shiny things around it mirror", &[]),
    about("ReflectionRefresh3D", "Light", Solid, "Keeps the mirrored picture up to date", &["ReflectionProbe3D"]),
    about("RigidBody", "Physics", Flat, "Falls and gets pushed; comes with a collider", &["Collider"]),
    about("Collider", "Physics", Flat, "Things bump into it, or trigger it", &[]),
    about("Velocity", "Physics", Flat, "How fast the body moves", &["RigidBody", "Collider"]),
    about("Surface", "Physics", Any, "What it is made of, for steps, shots and how slippery it is: wood, metal, ice", &[]),
    about("Joint2D", "Physics", Flat, "Holds two bodies together: a hinge, a rope, a slider", &[]),
    about("RigidBody3D", "Physics", Solid, "Falls and gets pushed; comes with a collider", &["Collider3D"]),
    about("Collider3D", "Physics", Solid, "Things bump into it, or trigger it", &[]),
    about("Velocity3D", "Physics", Solid, "How fast the body moves", &["RigidBody3D", "Collider3D"]),
    about("ContactModifier3D", "Physics", Solid, "A platform to jump up through, or a belt that carries what is on it", &["Collider3D"]),
    about("HitZones", "Physics", Solid, "Where shots hit it: head, torso, arms, legs", &[]),
    about("Buoyancy", "Physics", Solid, "The body floats on water", &["RigidBody3D", "Collider3D"]),
    about("Joint3D", "Physics", Solid, "Holds two bodies together: a hinge, a rope, a slider", &[]),
    about("TerrainCollider", "Physics", Solid, "Makes the ground of a terrain file solid", &["TerrainFile"]),
    about("ColliderFocus", "Physics", Solid, "Keeps the colliders around it loaded, in a circle", &[]),
    about("SquareColliderFocus", "Physics", Solid, "Keeps the colliders around it loaded, in a square", &[]),
    about("Character2D", "Movement", Flat, "Walks, jumps, climbs steps and slopes, and falls", &["Collider"]),
    about("Character3D", "Movement", Solid, "Walks, climbs steps and slopes, and falls", &[]),
    about("CharacterAnimator", "Movement", Solid, "Plays the clips of its model by name: idle, walk, jump", &["Model"]),
    about("Car", "Movement", Solid, "A car that drives: throttle, brakes, steering; comes with all it needs", &[]),
    about("WheelModel", "Movement", Solid, "Turns as a wheel of the car it is attached to", &[]),
    about("Vehicle3D", "Movement", Solid, "Drives on wheels; comes with a body and a collider", &["RigidBody3D", "Collider3D"]),
    about("MovingPlatform", "Movement", Any, "Goes along its points and back: a platform, a lift", &[]),
    about("NavAgent2D", "Movement", Flat, "Finds its way to a place around walls", &[]),
    about("NavLink2D", "Movement", Flat, "A door, a ladder, a ferry: agents go from one end to the other", &[]),
    about("Path", "Movement", Any, "A line to go along: a guard's beat, a train's track; Tab draws on", &[]),
    about("PathFollower", "Movement", Any, "Goes along a path, always at the same speed", &[]),
    about("SmoothMotion", "Movement", Any, "Moves smoothly when the game's code moves it", &[]),
    about("RealTime", "Movement", Any, "Goes on while the game is paused: its animation, its particles", &[]),
    about("Tweens", "Movement", Any, "What moves, turns, grows or fades by itself at the moment", &[]),
    about("Timelines", "Movement", Any, "Animations made of keys, and when they play: a door, a lift, a cutscene", &[]),
    about("CameraShot", "Movement", Any, "A place for the camera in a cutscene; a timeline goes to it", &[]),
    about("CameraTarget", "Movement", Any, "The camera follows it", &[]),
    about("CameraArea2D", "Movement", Flat, "A room: the camera stays in it while who it follows is there", &[]),
    about("AttachToJoint", "Movement", Solid, "Follows a joint of another entity: a sword in a hand", &[]),
    about("HeldItem", "Movement", Solid, "Stays before the camera: what the player holds", &["Model"]),
    about("ParticleEmitter2D", "Particles", Flat, "Smoke, sparks, rain, dust", &[]),
    about("ParticleEmitter3D", "Particles", Solid, "Smoke, sparks, rain, dust", &[]),
    about("AudioSource2D", "Look", Flat, "Plays a sound from where it is", &[]),
    about("AudioSource3D", "Look", Solid, "Plays a sound from where it is", &[]),
    about("SoundRoom", "Look", Any, "How a room echoes, and which mix is on in it", &[]),
    about("Text3D", "Look", Solid, "Text in the world: a sign, a name over a door", &[]),
    about("Brain", "Behaviour", Any, "Acts by itself, as a behaviour tree says", &["Blackboard"]),
    about("Blackboard", "Behaviour", Any, "What the entity knows, for its behaviour tree", &[]),
    about("Bag", "Behaviour", Any, "Holds things in slots: a chest, what a player carries", &[]),
    about("Usable", "Behaviour", Any, "Can be used by whoever is near: a door, a chest, a lever", &[]),
    about("Uses", "Behaviour", Any, "Finds what is near and can be used, for a player", &[]),
    about("Clickable", "Behaviour", Any, "Can be pointed at and clicked, with the mouse or a finger", &[]),
    about("Draggable", "Behaviour", Any, "Can be picked up and moved by the player", &["Clickable"]),
    about("Lifetime", "Behaviour", Any, "Goes away by itself after a while", &[]),
    about("Shared", "Behaviour", Any, "The same for every player: the server decides about it", &[]),
    about("Transform2D", "More", Flat, "Where it is in a 2D level", &[]),
    about("Transform3D", "More", Solid, "Where it is in a 3D level", &[]),
];

/// What is known about the engine's component `name`.
pub fn of(name: &str) -> Option<&'static About> {
    ALL.iter().find(|a| a.name == name)
}

pub fn group(component: &Component) -> &'static str {
    match of(&component.name) {
        Some(about) => about.group,
        None if component.from_game => "This game",
        None => "More",
    }
}

/// One line about a component; the first sentence of what its code says
/// for one of the game's.
pub fn help(component: &Component) -> String {
    if let Some(about) = of(&component.name) {
        return about.help.to_string();
    }
    let schema = component.schema.as_ref();
    let text = schema.and_then(|s| s["description"].as_str()).unwrap_or("");
    first_sentence(text)
}

/// What a component is called on screen.
pub fn title(name: &str) -> String {
    words(
        name.strip_suffix("2D")
            .or_else(|| name.strip_suffix("3D"))
            .unwrap_or(name),
    )
}

pub fn icon(name: &str, from_game: bool) -> &'static str {
    let has = |part: &str| name.contains(part);
    match name {
        "Transform2D" | "Transform3D" => icons::ARROWS_OUT_CARDINAL,
        "Sprite" => icons::IMAGE,
        "Model" => icons::CUBE,
        "Text2D" | "Text3D" => icons::TEXT_T,
        "Path" | "PathFollower" => icons::PATH,
        "Timelines" => icons::FILM_STRIP,
        "CameraShot" => icons::VIDEO_CAMERA,
        "BlockMap" => icons::WALL,
        "CameraArea2D" => icons::FRAME_CORNERS,
        "NavLink2D" => icons::DOOR_OPEN,
        _ if from_game => icons::GAME_CONTROLLER,
        _ if has("Light") => icons::LIGHTBULB,
        _ if has("Particle") => icons::SPARKLE,
        _ if has("Collider") => icons::BOUNDING_BOX,
        _ if has("Animat") => icons::FILM_STRIP,
        _ if has("Material") => icons::PALETTE,
        _ if has("Sound") || has("Audio") => icons::SPEAKER_HIGH,
        _ if has("Joint") || has("Attach") => icons::LINK,
        _ if has("RigidBody") || has("Velocity") => icons::GAUGE,
        _ if has("Layers") => icons::STACK,
        _ => icons::PUZZLE_PIECE,
    }
}

/// What comes along with component `name` on an entity that doesn't have it.
pub fn with(name: &str) -> &'static [&'static str] {
    of(name).map_or(&[], |about| about.with)
}

/// Whether a component is for entities of `kind`; the game's own are for all.
pub fn fits(component: &Component, kind: Kind) -> bool {
    of(&component.name).is_none_or(|about| about.on.fits(kind))
}

fn first_sentence(text: &str) -> String {
    let text = text.split("\n\n").next().unwrap_or("").replace('\n', " ");
    let end = text.find(". ").map_or(text.len(), |at| at + 1);
    text[..end].trim().trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_of_the_engine_is_listed_with_a_line_of_help() {
        let list = crate::stage::components();
        let names = list["components"].as_array().unwrap().iter();
        let names: Vec<&str> = names.map(|c| c["name"].as_str().unwrap()).collect();
        let internal = |name: &str| crate::schema::INTERNAL.contains(&name);
        let lost: Vec<_> = names.iter().filter(|n| !internal(n) && of(n).is_none()).collect();
        assert!(
            lost.is_empty(),
            "new engine components {lost:?}: add a line for each to ALL in about.rs, or its name to INTERNAL in \
             schema.rs if the inspector shouldn't show it"
        );
        for about in ALL {
            assert!(names.contains(&about.name), "{} is gone", about.name);
            assert!(GROUPS.contains(&about.group), "{} has no group", about.name);
            for other in about.with {
                assert!(of(other).is_some(), "{} comes with {other}", about.name);
            }
        }
    }

    #[test]
    fn help_is_one_sentence() {
        assert_eq!(
            first_sentence("How a crab\nwalks. Sideways.\n\nMore."),
            "How a crab walks"
        );
        assert_eq!(first_sentence(""), "");
    }
}
