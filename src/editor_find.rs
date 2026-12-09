//! Finding things in the editor: entities in the hierarchy by name or
//! component, and component names for **Add component**.
//!
//! A query is words separated by spaces, matched without regard to case;
//! every word must be found. An entity matches a word that is part of its
//! name (its `EntityName`, or the label the hierarchy shows) or of one of
//! its components' names. Nothing here depends on egui.

use std::collections::HashSet;

use ponko_ecs::{Entity, World};

use super::Node;

/// The words of `query`, lowercase. Empty: everything matches.
fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// The names `e` is found by: its `EntityName` and its components' short
/// names, lowercase.
fn names_of(world: &World, e: Entity, label: &str) -> Vec<String> {
    let mut names = vec![label.to_lowercase()];
    if let Some(name) = world.get::<crate::hierarchy::EntityName>(e) {
        names.push(name.0.to_lowercase());
    }
    if let Some(ids) = world.components_of(e) {
        names.extend(
            ids.iter()
                .map(|&id| crate::reflect::short_name(world.component_info(id).name()).to_lowercase()),
        );
    }
    names
}

/// Whether entity `e` (shown as `label`) matches `query`.
pub(crate) fn entity_matches(world: &World, e: Entity, label: &str, query: &str) -> bool {
    let words = words(query);
    if words.is_empty() {
        return true;
    }
    let names = names_of(world, e, label);
    words.iter().all(|w| names.iter().any(|n| n.contains(w.as_str())))
}

/// The hierarchy's rows (`nodes`, from [`super::hierarchy`]) that match
/// `query`, with the rows above each kept so the tree still reads, in the
/// hierarchy's order; and the matching entities alone. `label` is what a
/// row shows for an entity.
pub(crate) fn filter_hierarchy(
    world: &World,
    nodes: &[Node],
    query: &str,
    label: impl Fn(Entity) -> String,
) -> (Vec<usize>, Vec<Entity>) {
    if words(query).is_empty() {
        return ((0..nodes.len()).collect(), Vec::new());
    }
    let matches: Vec<Entity> = nodes
        .iter()
        .map(|n| n.entity)
        .filter(|&e| entity_matches(world, e, &label(e), query))
        .collect();
    let mut shown: HashSet<Entity> = matches.iter().copied().collect();
    let parent: std::collections::HashMap<Entity, Entity> = nodes
        .iter()
        .filter_map(|n| n.parent.map(|(p, _)| (n.entity, p)))
        .collect();
    for &m in &matches {
        let mut at = m;
        // Stops at a root, or at a loop (already shown).
        while let Some(&p) = parent.get(&at) {
            if !shown.insert(p) {
                break;
            }
            at = p;
        }
    }
    let rows = (0..nodes.len()).filter(|&i| shown.contains(&nodes[i].entity)).collect();
    (rows, matches)
}

/// The names of `names` that match `query`: those that start with it
/// first, then the others that contain it, each in alphabetical order.
pub(crate) fn components_matching<'a>(names: impl IntoIterator<Item = &'a String>, query: &str) -> Vec<&'a String> {
    let words = words(query);
    let mut found: Vec<(bool, &String)> = names
        .into_iter()
        .filter_map(|n| {
            let lower = n.to_lowercase();
            if !words.iter().all(|w| lower.contains(w.as_str())) {
                return None;
            }
            let starts = words.first().is_some_and(|w| lower.starts_with(w.as_str()));
            Some((!starts, n))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, n)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::Ctx;
    use glam::vec2;

    fn named(ctx: &mut Ctx, name: &str, parent: Option<Entity>) -> Entity {
        let e = match parent {
            Some(p) => ctx.edit(|ed, ctx| ed.spawn_child(ctx, p)).unwrap(),
            None => ctx.edit(|ed, ctx| ed.spawn_empty(ctx, vec2(0.0, 0.0))),
        };
        ctx.edit(|ed, ctx| ed.rename(ctx, e, name)).unwrap();
        e
    }

    fn shown(ctx: &Ctx, query: &str) -> (Vec<Entity>, Vec<Entity>) {
        let nodes = super::super::hierarchy(&ctx.world);
        let (rows, matches) = filter_hierarchy(&ctx.world, &nodes, query, |_| String::new());
        (rows.into_iter().map(|i| nodes[i].entity).collect(), matches)
    }

    #[test]
    fn a_search_keeps_the_rows_above_a_match_in_the_hierarchys_order() {
        let mut ctx = Ctx::new(1.0 / 60.0, vec2(800.0, 600.0));
        let boss = named(&mut ctx, "Crab king", None);
        let arm = named(&mut ctx, "Arm", Some(boss));
        let claw = named(&mut ctx, "Claw", Some(arm));
        let rock = named(&mut ctx, "Rock", None);
        let (rows, matches) = shown(&ctx, "claw");
        assert_eq!(rows, [boss, arm, claw]);
        assert_eq!(matches, [claw]);
        let (rows, matches) = shown(&ctx, "  ");
        assert_eq!(rows.len(), 4, "an empty search shows every row");
        assert!(matches.is_empty());
        assert_eq!(shown(&ctx, "ROCK").1, [rock], "without regard to case");
        // Every word must match, in the name or a component's name.
        assert_eq!(shown(&ctx, "transform2d rock").1, [rock]);
        assert!(shown(&ctx, "rock claw").1.is_empty());
        assert!(shown(&ctx, "nothing").0.is_empty());
    }

    #[test]
    fn component_names_that_start_with_the_search_come_first() {
        let names: Vec<String> = ["Sprite", "Body", "SpriteAnimation", "RigidBody", "Health"]
            .map(String::from)
            .to_vec();
        let found = |q| components_matching(&names, q).into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(found("body"), ["Body", "RigidBody"]);
        assert_eq!(found("SPR"), ["Sprite", "SpriteAnimation"]);
        assert_eq!(found("ani sprite"), ["SpriteAnimation"]);
        assert_eq!(found("").len(), 5, "everything, alphabetical");
        assert_eq!(found("")[0], "Body");
        assert!(found("zz").is_empty());
    }
}
