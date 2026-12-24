//! A game's own settings, a type of its code that the project file has the
//! values of ([`Game::project_settings`]).

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::Game;
use crate::ctx::Ctx;
use crate::reflect::{Form, from_json, schema_item, to_json};

/// Puts the values of the file into the resource; the keys it can't, and why.
type Read = fn(&mut Ctx, &Map<String, Value>) -> Vec<(String, String)>;

/// The type, and what was made of it.
#[derive(Clone)]
pub(crate) struct OwnSettings {
    name: fn() -> &'static str,
    form: Form,
    read: Read,
    now: fn(&Ctx) -> Value,
    /// As they were read.
    made: Value,
}

impl Game {
    /// Settings of the game's own, such as how many lives there are, that are
    /// changed without code: `T` is a resource with what `"game"` in the
    /// [project file](Self::from_project) says, and its `Default` for the
    /// rest. The editor's project settings have a page for them, made of its
    /// fields with their help and ranges.
    ///
    /// The resource is there before the game's setups. It is read again when
    /// the file is saved while a debug build runs.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::reflect::Describe;
    ///
    /// #[derive(Describe, serde::Serialize, serde::Deserialize)]
    /// #[serde(default)]
    /// struct Rules {
    ///     /// How often a crab may be hit.
    ///     #[field(range = 1..=9)]
    ///     lives: u32,
    /// }
    /// impl Default for Rules {
    ///     fn default() -> Self { Self { lives: 3 } }
    /// }
    ///
    /// // assets/project.json: { .., "game": { "lives": 5 } }
    /// # let project = ponko::project!("assets/coin_dash/project.json");
    /// Game::from_project(project).project_settings::<Rules>().run_headless_with(0, |ctx| {
    ///     let lives = ctx.world.resource::<Rules>().lives;
    ///     # assert_eq!(lives, 3);
    /// });
    /// ```
    pub fn project_settings<T>(mut self) -> Self
    where
        T: Default + Serialize + DeserializeOwned + Send + Sync + 'static,
    {
        self.own_settings = Some(OwnSettings {
            name: std::any::type_name::<T>,
            form: Form::of::<T>(),
            read: read::<T>,
            now: |ctx| {
                let there = ctx.world.get_resource::<T>();
                there.and_then(|t| to_json(t).ok()).unwrap_or_default()
            },
            made: Value::Null,
        });
        self
    }
}

/// Makes the resource; the settings that are wrong, and why.
fn read<T>(ctx: &mut Ctx, said: &Map<String, Value>) -> Vec<(String, String)>
where
    T: Default + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    let mut settings = T::default();
    let mut wrong = Vec::new();
    // One after the other, so that a wrong one leaves the others.
    for (key, value) in said {
        let before = to_json(&settings).unwrap_or_else(|_| json!({}));
        let with = |value: Value| {
            let mut all = before.clone();
            all[key.as_str()] = value;
            from_json::<T>(all)
        };
        // A part of a part has the rest of it as it was.
        let read = with(value.clone()).or_else(|why| with(over(&before[key.as_str()], value)).map_err(|_| why));
        match read {
            Ok(read) => {
                let known = to_json(&read).is_ok_and(|all| value.is_null() || all.get(key).is_some());
                if known {
                    settings = read;
                } else {
                    wrong.push((key.clone(), "the game has no such setting".to_string()));
                }
            }
            Err(why) => wrong.push((key.clone(), why.to_string())),
        }
    }
    ctx.world.insert_resource(settings);
    wrong
}

/// `under` with what `value` says.
fn over(under: &Value, value: &Value) -> Value {
    match (under, value) {
        (Value::Object(under), Value::Object(value)) => {
            let mut all = under.clone();
            for (key, value) in value {
                let one = under.get(key).map_or_else(|| value.clone(), |under| over(under, value));
                all.insert(key.clone(), one);
            }
            Value::Object(all)
        }
        _ => value.clone(),
    }
}

impl OwnSettings {
    /// What tools are told of the type.
    pub(crate) fn schema(&self) -> Value {
        let name = (self.name)();
        schema_item(name.rsplit("::").next().unwrap_or(name), None, Some(self.form))
    }
}

impl Ctx {
    /// Makes the resource from what the project file says; what is wrong in
    /// it.
    pub(super) fn read_own_settings(&mut self, said: Option<&Map<String, Value>>) -> Vec<(String, String)> {
        let Some(mut own) = self.own_settings.take() else {
            return Vec::new();
        };
        let wrong = (own.read)(self, said.unwrap_or(&Map::new()));
        own.made = (own.now)(self);
        self.own_settings = Some(own);
        wrong
    }

    /// The ones that code has changed since, as `game.lives`.
    pub(super) fn own_settings_from_code(&self) -> Vec<(String, Value)> {
        let Some(own) = &self.own_settings else {
            return Vec::new();
        };
        let now = (own.now)(self);
        let fields = now.as_object().into_iter().flatten();
        let other = fields.filter(|(key, value)| own.made.get(key.as_str()) != Some(value));
        other
            .map(|(key, value)| (format!("game.{key}"), value.clone()))
            .collect()
    }
}
