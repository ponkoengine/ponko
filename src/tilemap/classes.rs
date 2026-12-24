//! What a level's objects become, by their class:
//! [`Game::level_class`](crate::game::Game::level_class).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::Arc;

use ponko_ecs::{Entity, InsertParts};
use serde_json::Value;

use super::{Level, LevelObject};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};

type Make = dyn Fn(&mut LevelEntity, &ClassObject) + Send + Sync;

/// The functions of `Game::level_class`, in the order they were added.
#[derive(Default, Clone)]
pub(crate) struct LevelClasses {
    makers: Vec<(String, Arc<Make>)>,
    /// Classes already reported as unknown, and other messages already said.
    reported: BTreeSet<String>,
}

impl LevelClasses {
    pub(crate) fn add(&mut self, class: String, make: impl Fn(&mut LevelEntity, &ClassObject) + Send + Sync + 'static) {
        self.makers.push((class, Arc::new(make)));
    }

    pub(super) fn knows(&self, class: &str) -> bool {
        self.makers.iter().any(|(c, _)| c == class)
    }

    /// Says once per class that a level's objects have one nobody gave a
    /// meaning. A game that registers no class reads them its own way.
    pub(super) fn report_unknown(&mut self, unknown: &BTreeMap<&str, usize>) {
        if self.makers.is_empty() {
            return;
        }
        for (&class, &count) in unknown {
            if !self.reported.insert(class.to_string()) {
                continue;
            }
            ponko_base::say!(Warn, "{}", unknown_message(class, count, &self.names()));
        }
    }

    /// Says something about a level, once however often the level spawns.
    pub(crate) fn say_once(&mut self, message: String) {
        if !self.reported.contains(&message) {
            ponko_base::say!(Warn, "{message}");
            self.reported.insert(message);
        }
    }

    fn names(&self) -> Vec<&str> {
        self.makers.iter().map(|(c, _)| c.as_str()).collect()
    }
}

fn unknown_message(class: &str, count: usize, known: &[&str]) -> String {
    let objects = if count == 1 { "object" } else { "objects" };
    let have = if count == 1 { "has" } else { "have" };
    let close: Vec<String> = crate::suggest::suggestions(class, known)
        .iter()
        .map(|c| format!("`{c}`"))
        .collect();
    let hint = if close.is_empty() {
        "`Game::level_class` gives a class its components".to_string()
    } else {
        format!("did you mean {}?", close.join(" or "))
    };
    format!("{count} {objects} of class `{class}` {have} no meaning; {hint}")
}

impl Ctx {
    /// Runs the functions registered for `object`'s class on its entity.
    pub(super) fn apply_level_class(
        &mut self,
        entity: Entity,
        level: &Level,
        object: &LevelObject,
    ) -> Result<(), Error> {
        for i in 0..self.level_classes.makers.len() {
            let (class, make) = &self.level_classes.makers[i];
            if *class != object.class {
                continue;
            }
            let make = Arc::clone(make);
            let placed = ClassObject {
                object,
                problem: RefCell::default(),
            };
            make(&mut LevelEntity { ctx: self, entity }, &placed);
            if let Some(problem) = placed.problem.into_inner() {
                let file = level.files.first().unwrap_or(&level.name);
                // An LDtk project has several levels.
                let which = level
                    .ldtk
                    .as_ref()
                    .map_or(String::new(), |_| format!(" {}", level.name));
                let mut name = format!("level {file}{which}: object {}", object.id);
                if !object.name.is_empty() {
                    name.push_str(&format!(" {:?}", object.name));
                }
                if let Some(iid) = object.properties.str("iid") {
                    name.push_str(&format!(" (iid {iid})"));
                }
                return Err(Error::new(
                    ErrorKind::Decode,
                    format!("{name} of class `{}`: {problem}", object.class),
                ));
            }
        }
        Ok(())
    }
}

/// The entity of a level's object, in a function of
/// [`Game::level_class`](crate::game::Game::level_class).
pub struct LevelEntity<'a> {
    ctx: &'a mut Ctx,
    entity: Entity,
}

impl LevelEntity<'_> {
    /// Adds a component, or several in a tuple, replacing those of the same
    /// type.
    pub fn insert(&mut self, components: impl InsertParts) -> &mut Self {
        components.insert_into(&mut self.ctx.world, self.entity);
        self
    }

    /// The entity.
    #[must_use]
    pub fn id(&self) -> Entity {
        self.entity
    }

    /// Everything else, to load a texture or read a resource. Entities you
    /// spawn with it are yours: [`Ctx::despawn_level`] leaves them, unless
    /// they hang on this one
    /// ([`set_parent`](crate::hierarchy::WorldHierarchy::set_parent)).
    pub fn ctx(&mut self) -> &mut Ctx {
        self.ctx
    }
}

/// The object as the level editor has it, in a function of
/// [`Game::level_class`](crate::game::Game::level_class).
///
/// It is a [`LevelObject`] (`object.size`, `object.name`, ...) whose methods
/// read the custom properties the class needs. A property that is missing or
/// has another type fails the level: the error names the level, the object
/// and the property. For a property that may be missing, ask
/// [`properties`](LevelObject::properties):
/// `object.properties.i64("value").unwrap_or(1)`.
pub struct ClassObject<'a> {
    object: &'a LevelObject,
    /// The first property that wasn't there.
    problem: RefCell<Option<String>>,
}

impl Deref for ClassObject<'_> {
    type Target = LevelObject;

    fn deref(&self) -> &LevelObject {
        self.object
    }
}

impl ClassObject<'_> {
    /// A text property (also a file, an enum value or a color, as text).
    #[must_use]
    pub fn text(&self, property: &str) -> String {
        self.need(property, "text", self.properties.str(property).map(str::to_string))
    }

    /// A number property.
    #[must_use]
    pub fn f32(&self, property: &str) -> f32 {
        self.need(property, "a number", self.properties.f32(property))
    }

    /// A whole-number property.
    #[must_use]
    pub fn i64(&self, property: &str) -> i64 {
        self.need(property, "a whole number", self.properties.i64(property))
    }

    /// A boolean property.
    #[must_use]
    pub fn bool(&self, property: &str) -> bool {
        self.need(property, "true or false", self.properties.bool(property))
    }

    /// A color property.
    #[must_use]
    pub fn color(&self, property: &str) -> Color {
        self.need(property, "a color", self.properties.color(property))
    }

    fn need<T: Fallback>(&self, property: &str, wanted: &str, value: Option<T>) -> T {
        value.unwrap_or_else(|| {
            let problem = match self.properties.get(property) {
                None | Some(Value::Null) => format!("the property `{property}` is missing (it should be {wanted})"),
                Some(other) => format!("the property `{property}` is {other}, not {wanted}"),
            };
            self.problem.borrow_mut().get_or_insert(problem);
            T::FALLBACK
        })
    }
}

/// What a property reads as when it isn't there; the level fails then.
trait Fallback {
    const FALLBACK: Self;
}
impl Fallback for String {
    const FALLBACK: Self = String::new();
}
impl Fallback for f32 {
    const FALLBACK: Self = 0.0;
}
impl Fallback for i64 {
    const FALLBACK: Self = 0;
}
impl Fallback for bool {
    const FALLBACK: Self = false;
}
impl Fallback for Color {
    const FALLBACK: Self = Color::WHITE;
}

#[cfg(test)]
mod tests {
    use super::unknown_message;

    #[test]
    fn a_class_nobody_registered_is_reported_with_the_near_name() {
        assert_eq!(
            unknown_message("Coim", 3, &["Coin", "Door"]),
            "3 objects of class `Coim` have no meaning; did you mean `Coin`?"
        );
        assert_eq!(
            unknown_message("Boss", 1, &["Coin"]),
            "1 object of class `Boss` has no meaning; `Game::level_class` gives a class its components"
        );
    }
}
