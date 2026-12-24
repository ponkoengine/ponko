//! The light, sky and picture of a level on its stage: its `LevelLook` as
//! the engine shows it, whole, for the panel; and what the view does to it
//! for working in it.

use ponko::d2;
use ponko::prelude::*;
use serde_json::{Map, Value};

use crate::options::{Options, Shading};

/// The resource of a level that says how it looks.
pub const LOOK: &str = "LevelLook";

/// The light a level is shown in.
pub struct Mood {
    /// What the level says of it.
    said: Option<Value>,
    /// The colour of the view, behind levels without one of their own.
    behind: Color,
    /// It must be shown again: a file of it changed, or it was never shown.
    stale: bool,
    /// The look with every value it leaves out, and that of the look it is
    /// based on: what each value is unless the level says another.
    pub whole: Value,
    pub base: Value,
    background: Option<Color>,
    light_2d: Option<Color>,
    /// What is wrong in it.
    pub problems: Vec<String>,
}

impl Default for Mood {
    fn default() -> Self {
        Self {
            said: None,
            behind: Color::BLACK,
            stale: true,
            whole: Value::Null,
            base: Value::Null,
            background: None,
            light_2d: None,
            problems: Vec::new(),
        }
    }
}

/// A look as the level's file has it.
pub fn write(look: &LevelLook) -> Value {
    let mut json: Value = serde_json::from_str(&look.to_file()).unwrap_or_default();
    if let Some(map) = json.as_object_mut() {
        map.remove("format");
        map.remove("version");
    }
    json
}

impl Mood {
    /// Takes in what the level says now; whether that is something new.
    pub fn want(&mut self, look: Option<&Value>) -> bool {
        let new = self.said.as_ref() != look;
        if new {
            self.said = look.cloned();
            self.stale = true;
        }
        new
    }

    /// Whether the level says itself how it looks.
    pub const fn is_own(&self) -> bool {
        self.said.is_some()
    }

    /// A file changed that may be one of the look's; whether it matters.
    pub const fn file_changed(&mut self) -> bool {
        self.stale |= self.said.is_some();
        self.said.is_some()
    }

    /// Shows it, if something about it changed since the last time.
    pub fn show(&mut self, ctx: &mut Ctx, behind: Color) {
        if !self.stale && self.behind == behind {
            return;
        }
        (self.stale, self.behind) = (false, behind);
        self.problems.clear();
        let look = self
            .said
            .as_ref()
            .and_then(|said| match serde_json::from_value::<LevelLook>(said.clone()) {
                Ok(look) => Some(look),
                Err(why) => {
                    self.problems.push(why.to_string());
                    None
                }
            });
        // As without one first: what is set then is what a look leaves out.
        ctx.show_look(LevelLook::default(), 0.0);
        ctx.gfx.clear(behind);
        ctx.gfx.set_ambient_light2d(None);
        let look = look.unwrap_or_default();
        let mut under = LevelLook::default();
        under.based_on.clone_from(&look.based_on);
        let mut full = |look: &LevelLook| {
            let mut whole = ctx.fill_look(look);
            // The view's own colour isn't the level's.
            whole.background = whole.background.filter(|c| *c != behind).or(look.background);
            whole
        };
        let whole = full(&look);
        (self.background, self.light_2d) = (whole.background, whole.light_2d);
        self.base = write(&full(&under));
        self.whole = write(&whole);
        if self.said.is_some() {
            ctx.show_look(look, 0.0);
            self.problems.extend(ctx.look_problems().iter().cloned());
        }
    }

    /// Makes the light of the next frame what `options` ask for; what to
    /// give back to [`after`](Self::after).
    pub fn before(&self, ctx: &mut Ctx, options: &Options, solid: bool, night: bool, lamp: bool) -> Usual {
        ctx.gfx.clear(self.background.unwrap_or(self.behind));
        // With lamps in a 2D level, what they don't reach would be black.
        let lamps = ctx.world.query::<&d2::PointLight>().count()
            + ctx.world.query::<&d2::SpotLight>().count()
            + ctx.world.query::<&d2::DirectionalLight>().count();
        let dim = (lamps > 0).then_some(Color::rgb(0.45, 0.45, 0.5));
        ctx.gfx.set_ambient_light2d(self.light_2d.or(dim));
        let scene = &mut ctx.scene3d;
        let usual = (scene.lighting, scene.sky, scene.post);
        if solid && options.shading == Shading::Unlit {
            scene.lighting.sun_intensity = 0.0;
            scene.lighting.ambient_intensity = 1.6;
            scene.lighting.ambient_saturation = 0.0;
            scene.sky.atmosphere = false;
            scene.sky.sky_color = Color::rgb(0.6, 0.6, 0.6);
            scene.sky.equator_color = None;
            scene.sky.ground_color = scene.sky.sky_color;
            scene.sky.land_color = scene.sky.sky_color;
            (scene.sky.fog_density, scene.sky.fog_start, scene.sky.fog_end) = (0.0, 0.0, 0.0);
            scene.post.exposure = 0.0;
            scene.post.auto_exposure.enabled = false;
            ctx.gfx.clear(self.behind);
        } else if !options.sun {
            scene.lighting.sun_intensity = 0.0;
        }
        if lamp {
            scene.lighting.ambient_intensity = scene.lighting.ambient_intensity.max(1.2);
            scene.lighting.ambient_saturation = 0.0;
            scene.sky.sky_color = Color::rgb(0.75, 0.75, 0.75);
            scene.sky.equator_color = Some(Color::rgb(0.5, 0.5, 0.5));
            scene.sky.ground_color = Color::rgb(0.3, 0.3, 0.3);
            scene.post.exposure = scene.post.exposure.max(0.0);
            scene.post.auto_exposure.enabled = false;
        }
        if night && self.said.is_none() {
            scene.sky.atmosphere = false;
            (scene.sky.fog_density, scene.sky.fog_start, scene.sky.fog_end) = (0.0, 0.0, 0.0);
            ctx.gfx.clear(self.behind);
        }
        usual
    }

    /// Puts back what [`before`](Self::before) changed.
    pub const fn after(ctx: &mut Ctx, usual: Usual) {
        let scene = &mut ctx.scene3d;
        (scene.lighting, scene.sky, scene.post) = usual;
    }
}

/// The light as it is without the view's own wishes.
pub type Usual = (ponko::render::Lighting, ponko::render::Sky, ponko::d3::Post);

/// `said` with `value` for the setting at `part` and `name` (an empty part
/// is the look itself), or without it if that is what `base` has.
pub fn with(said: &Value, base: &Value, part: &str, name: &str, value: &Value) -> Value {
    let mut out = said.as_object().cloned().unwrap_or_default();
    let usual = if part.is_empty() {
        &base[name]
    } else {
        &base[part][name]
    };
    let same = !crate::fields::differs(usual, value);
    let put = |map: &mut Map<String, Value>| {
        if same {
            map.remove(name);
        } else {
            map.insert(name.to_string(), value.clone());
        }
    };
    if part.is_empty() {
        put(&mut out);
    } else {
        let mut inner = out.get(part).and_then(Value::as_object).cloned().unwrap_or_default();
        put(&mut inner);
        if inner.is_empty() {
            out.remove(part);
        } else {
            out.insert(part.to_string(), Value::Object(inner));
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_level_says_only_what_is_other_than_in_its_look() {
        let base = json!({ "sun": { "height": 45.0, "strength": 3.0 }, "background": null });
        let said = json!({ "based_on": "look:sunny_day" });
        let low = with(&said, &base, "sun", "height", &json!(10));
        assert_eq!(low, json!({ "based_on": "look:sunny_day", "sun": { "height": 10 } }));
        assert_eq!(with(&low, &base, "sun", "height", &json!(45)), said);
        let red = with(&said, &base, "", "background", &json!("#ff0000"));
        assert_eq!(red["background"], "#ff0000");
        assert_eq!(with(&red, &base, "", "background", &Value::Null), said);
    }
}
