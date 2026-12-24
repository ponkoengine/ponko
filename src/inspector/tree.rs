//! The tree of entities: every entity under what it hangs off, to select,
//! hide and disable.

use egui::{RichText, ScrollArea, TextEdit, Ui};
use ponko_ecs::Entity;

use super::{Panels, ROW_HEIGHT};
use crate::ctx::Ctx;
use crate::editor;
use crate::hierarchy::{Disabled, Hidden};
use crate::reflect::WorldReflect;

/// Worlds bigger than this open with the tree closed: making it walks every
/// entity each frame it's open.
pub(super) const OPEN_UP_TO: usize = 2000;

/// What the tree puts before a prefab instance's name (a glyph egui's
/// built-in fonts have).
const PREFAB_MARK: char = '◊';

/// What a row is called: its `EntityName`, its name in a glTF file, its
/// model's file, else its components (without the transform and links).
fn label(ctx: &Ctx, e: Entity) -> String {
    if let Some(name) = ctx.world.get::<crate::hierarchy::EntityName>(e)
        && !name.0.is_empty()
    {
        return name.0.clone();
    }
    // A glTF scene's node: its name in the file.
    #[cfg(feature = "3d")]
    if let Some(node) = ctx.world.get::<crate::d3::GltfNode>(e)
        && !node.name.is_empty()
    {
        return node.name.clone();
    }
    if let Ok(model) = ctx.world.get_json(e, "Model")
        && let Some(mesh) = model["mesh"].as_str()
    {
        let file = mesh.rsplit('/').next().unwrap_or(mesh);
        return file.to_string();
    }
    let names: Vec<String> = ctx
        .world
        .components_of(e)
        .map(|ids| {
            ids.iter()
                .map(|&id| crate::reflect::name_of(&ctx.world, id))
                .filter(|n| {
                    !matches!(
                        n.as_str(),
                        "Transform2D"
                            | "Transform3D"
                            | "Attached"
                            | "Attached3D"
                            | "PrefabParts"
                            | "PrefabInstance"
                            | "FromLevel"
                            | "Children"
                            | "EntityName"
                            | "Hidden"
                            | "Disabled"
                    )
                })
                .take(3)
                .collect()
        })
        .unwrap_or_default();
    if names.is_empty() {
        "entity".into()
    } else {
        names.join(", ")
    }
}

impl Panels {
    /// The tree, with a search field. A click selects (Shift or Ctrl adds).
    pub(super) fn tree(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        ui.add(
            TextEdit::singleline(&mut self.tree_search)
                .id_salt("inspector-tree-search")
                .hint_text("Search name or component"),
        );
        let query = self.tree_search.trim().to_lowercase();
        // Each entity with how far it is indented.
        let mut depth: std::collections::HashMap<Entity, usize> = std::collections::HashMap::new();
        let mut rows = editor::hierarchy(&ctx.world);
        for n in &rows {
            let d = n.parent.and_then(|(p, _)| depth.get(&p)).map_or(0, |d| d + 1);
            depth.insert(n.entity, d);
        }
        if !query.is_empty() {
            rows.retain(|n| {
                let name = format!(
                    "{} {}",
                    label(ctx, n.entity),
                    super::components_label(&ctx.world, n.entity)
                );
                name.to_lowercase().contains(&query)
            });
        }
        let mut clicked = None;
        let mut switched = None;
        ScrollArea::vertical()
            .id_salt("inspector-tree")
            .max_height(260.0)
            .auto_shrink([false, true])
            .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
                for n in &rows[range] {
                    let e = n.entity;
                    let hidden = ctx.world.get::<Hidden>(e).copied();
                    let disabled = ctx.world.get::<Disabled>(e).copied();
                    let mark = if n.prefab {
                        format!("{PREFAB_MARK} ")
                    } else {
                        String::new()
                    };
                    let mut text = RichText::new(format!("{mark}{}  #{}", label(ctx, e), e.to_bits()));
                    if hidden.is_some() || disabled.is_some() {
                        text = text.weak();
                    }
                    ui.horizontal(|ui| {
                        let mut shown = !hidden.is_some_and(|h| h.itself);
                        let tip = "Shown. Off: not drawn, with what hangs off it, but still simulated";
                        if ui.checkbox(&mut shown, "").on_hover_text(tip).changed() {
                            switched = Some((e, "Hidden", !shown));
                        }
                        let mut enabled = !disabled.is_some_and(|d| d.itself);
                        let tip = "Enabled. Off: out of the game with what hangs off it, until it is enabled";
                        if ui.checkbox(&mut enabled, "").on_hover_text(tip).changed() {
                            switched = Some((e, "Disabled", !enabled));
                        }
                        ui.add_space(depth[&e] as f32 * 14.0);
                        let selected = self.selected == Some(e) || self.others.contains(&e);
                        if ui.selectable_label(selected, text).clicked() {
                            clicked = Some(e);
                        }
                    });
                }
            });
        if clicked.is_some() {
            let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
            self.select(clicked, add);
        }
        if let Some((e, name, on)) = switched {
            let done = ctx.edit(|ed, ctx| ed.switch(ctx, &[e], name, on));
            self.report(done);
        }
    }
}
