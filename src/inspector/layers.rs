//! The inspector's **Collision layers** section: a checkbox for every pair
//! of the game's [`CollisionLayers`], as a grid. A tick is applied to the
//! running game; the code that keeps it is a click away.

use std::fmt::Write;

use egui::epaint::TextShape;
use egui::{Align2, Grid, RichText, Sense, TextStyle, Ui, vec2};

use crate::collision::CollisionLayers;
use crate::ctx::Ctx;

/// The size of a checkbox's cell.
const CELL: f32 = 18.0;

/// Draws the section into `ui` and applies what was ticked in it.
pub(super) fn panel(ui: &mut Ui, ctx: &mut Ctx) {
    let layers = ctx.world.get_resource::<CollisionLayers>();
    let Some(layers) = layers.filter(|layers| layers.names().count() > 1) else {
        ui.label(RichText::new("none: Game::collision_layers names them").weak());
        return;
    };
    let names: Vec<&str> = layers.names().collect();
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let headings: Vec<_> = names
        .iter()
        .map(|name| ui.painter().layout_no_wrap((*name).to_owned(), font.clone(), color))
        .collect();
    let height = headings.iter().fold(0.0, |h: f32, text| h.max(text.size().x));
    let mut flipped = None;
    Grid::new("collision-layers")
        .spacing(vec2(4.0, 2.0))
        .min_col_width(CELL)
        .show(ui, |ui| {
            ui.label("");
            // The last layer first, so each row ends where it meets itself.
            for text in headings.iter().rev() {
                let (rect, response) = ui.allocate_exact_size(vec2(CELL, height), Sense::hover());
                let turned = TextShape::new(rect.left_bottom(), text.clone(), color)
                    .with_angle_and_anchor(-std::f32::consts::FRAC_PI_2, Align2::LEFT_TOP);
                ui.painter().add(turned);
                response.on_hover_text(text.text());
            }
            ui.end_row();
            for (row, a) in names.iter().enumerate() {
                ui.label(*a);
                for b in names[row..].iter().rev() {
                    let mut touch = layers.touch(a, b);
                    let ticked = ui.checkbox(&mut touch, "").on_hover_text(match touch {
                        true => format!("{a} and {b} touch"),
                        false => format!("{a} and {b} pass through each other"),
                    });
                    if ticked.changed() {
                        flipped = Some((a.to_string(), b.to_string(), touch));
                    }
                }
                ui.end_row();
            }
        });
    ui.horizontal(|ui| {
        let copy = ui.button("Copy as code");
        if copy
            .on_hover_text("A tick changes the running game only: paste this into Game::collision_layers to keep it")
            .clicked()
        {
            ui.copy_text(code(layers));
        }
    });
    if let Some((a, b, touch)) = flipped {
        // Both names come from the table.
        let _ = ctx.world.resource_mut::<CollisionLayers>().set_touch(&a, &b, touch);
    }
}

/// The table as the Rust that makes it.
fn code(layers: &CollisionLayers) -> String {
    let names: Vec<&str> = layers.names().collect();
    let declared: Vec<String> = names[1..].iter().map(|n| format!("{n:?}")).collect();
    let mut out = format!("CollisionLayers::new([{}])", declared.join(", "));
    for (i, a) in names.iter().enumerate() {
        for b in &names[i..] {
            if !layers.touch(a, b) {
                let _ = write!(out, "\n    .ignore({a:?}, {b:?})");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflect::WorldReflect;

    /// One frame of the section; the texts in it and where they are.
    fn frame(egui: &egui::Context, ctx: &mut Ctx, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| panel(ui, ctx));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for shape in &out.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                texts.push((text.galley.text().to_owned(), text.pos));
            }
        }
        texts
    }

    #[test]
    fn a_tick_in_the_grid_changes_the_pair() {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::new(600.0, 600.0));
        ctx.world.insert_resource(CollisionLayers::new(["bullet", "enemy"]));
        let egui = egui::Context::default();
        frame(&egui, &mut ctx, vec![]);
        let texts = frame(&egui, &mut ctx, vec![]);
        // The heading of a layer is drawn first, then its row.
        let of = |name: &str, nth: usize| texts.iter().filter(|(t, _)| t == name).nth(nth).unwrap().1;
        let at = egui::pos2(of("enemy", 0).x + CELL / 2.0, of("bullet", 1).y + 8.0);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&egui, &mut ctx, vec![egui::Event::PointerMoved(at)]);
        frame(&egui, &mut ctx, vec![press(true)]);
        frame(&egui, &mut ctx, vec![press(false)]);
        let layers = ctx.world.resource::<CollisionLayers>();
        assert!(!layers.touch("bullet", "enemy"), "{texts:?}");
        assert!(layers.touch("bullet", "bullet") && layers.touch("default", "enemy"));
        assert_eq!(
            code(layers),
            "CollisionLayers::new([\"bullet\", \"enemy\"])\n    .ignore(\"bullet\", \"enemy\")"
        );
    }

    #[test]
    fn a_layers_field_offers_the_games_names() {
        let mut ctx = Ctx::new(1.0 / 60.0, glam::Vec2::new(600.0, 600.0));
        ctx.world.insert_resource(CollisionLayers::new(["bullet", "enemy"]));
        #[cfg(feature = "physics")]
        {
            use crate::reflect::WorldReflect as _;
            ctx.world.reflect::<crate::d2::Collider>();
            let schema = crate::reflect::component_schema(&ctx.world, "Collider");
            let names = super::super::choices(&schema["properties"]["layer"]);
            assert_eq!(names, ["default", "bullet", "enemy"], "{schema}");
        }
    }
}
