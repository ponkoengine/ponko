//! Turns in 3D, saved as quaternions, shown as degrees around X, Y and Z;
//! and scales, with a chain that keeps their proportions.

use eframe::egui::{self, Align2, Id, Sense, Ui, Vec2};
use glam::EulerRot;
use ponko::prelude::Quat;
use serde_json::Value;

use super::number::Number;
use super::vector::{axes, is_pair, length, number_at, read, write};
use super::{Field, FieldDef};
use crate::icons;
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 20,
        fits: |field, _| length(field.schema) == Some(4) && (field.name().ends_with("rotation") || field.schema["x-ponko-angle"] == true),
        own: false,
        show: turn,
    }
}

inventory::submit! {
    FieldDef {
        priority: 20,
        fits: |field, _| matches!(field.name(), "scale" | "size") && !is_pair(field.schema) && matches!(length(field.schema), Some(2 | 3)),
        own: false,
        show: scale,
    }
}

fn quat([x, y, z]: [f32; 3]) -> Quat {
    let [x, y, z] = [x, y, z].map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

/// The plainest angles that make the turn `q`: many do.
fn angles(q: Quat) -> [f32; 3] {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    let neat = |a: f32| {
        let a = (a.to_degrees() * 1000.0).round() / 1000.0;
        // -180 is 180, and 0 has no sign.
        if a <= -180.0 { a + 360.0 } else { a + 0.0 }
    };
    let mut plain = [x, y, z].map(neat);
    // Looking straight up or down, turning and leaning are the same: all of
    // it is turning.
    if (plain[0].abs() - 90.0).abs() < 0.1 {
        let forward = if plain[0] > 0.0 {
            plain[1] - plain[2]
        } else {
            plain[1] + plain[2]
        };
        let turned = [plain[0].signum() * 90.0, neat(forward.to_radians()), 0.0];
        if quat(turned).dot(q).abs() > 0.999_999 {
            plain = turned;
        }
    }
    let half = std::f32::consts::PI;
    let other = [half - x, y + half, z + half].map(|a| {
        let a = neat(a);
        if a > 180.0 { a - 360.0 } else { a }
    });
    let far = |a: &[f32; 3]| a.iter().map(|a| a.abs()).sum::<f32>();
    if far(&other) + 1.0 < far(&plain) { other } else { plain }
}

fn turn(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let q = read(value, 4).iter().map(|v| *v as f32).collect::<Vec<_>>();
    let now = Quat::from_xyzw(q[0], q[1], q[2], q[3]);
    let now = if now.length_squared() < 1e-6 {
        Quat::IDENTITY
    } else {
        now.normalize()
    };
    // The angles typed last are kept while they still make this turn, so
    // that they don't jump to others.
    let id = ui.scope_id().with("angles");
    let typed = ui.data(|d| d.get_temp::<[f32; 3]>(id));
    let shown = typed.filter(|a| quat(*a).dot(now).abs() > 0.999_999);
    let mut shown = shown.unwrap_or_else(|| angles(now)).map(f64::from);
    // Four numbers make one turn: they differ together.
    let mixed = (0..4).any(|i| field.mixed(Some(i)));
    let degrees = |_| Number {
        unit: "°".into(),
        mixed,
        ..Number::default()
    };
    let width = ui.available_width();
    let changed = axes(ui, field.env, &degrees, &mut shown, width);
    if changed {
        let shown = shown.map(|a| a as f32);
        ui.data_mut(|d| d.insert_temp(id, shown));
        let to = quat(shown).to_array().map(f64::from);
        write(value, false, &[], &to);
    }
    changed
}

fn scale(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let schema = field.schema;
    let before = read(value, length(schema).unwrap_or(2));
    let mut values = before.clone();
    ui.spacing_mut().item_spacing.x = space::S;
    let width = ui.available_width() - 18.0 - space::S;
    let mixed: Vec<bool> = (0..values.len()).map(|i| field.mixed(Some(i))).collect();
    let numbers = |i: usize| Number {
        mixed: mixed[i],
        ..number_at(schema, i)
    };
    let changed = axes(ui, field.env, &numbers, &mut values, width);
    let chain = chain(ui, &mut field.env.kept.proportions);
    // A drag is counted from where it began: at 0 nothing is left to
    // multiply.
    let kept: Id = chain.id.with("began");
    if changed {
        if let Some(i) = (0..values.len()).find(|&i| values[i] != before[i])
            && field.env.kept.proportions
        {
            let going = ui.input(|input| input.pointer.any_down()) || ui.ctx().text_edit_focused();
            let began = ui
                .data(|d| d.get_temp::<Vec<f64>>(kept))
                .filter(|b| going && b.len() == before.len());
            let began = began.unwrap_or_else(|| before.clone());
            if began[i] != 0.0 {
                let by = values[i] / began[i];
                for (j, value) in values.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                    *value = began[j] * by;
                }
            }
            ui.data_mut(|d| d.insert_temp(kept, began));
        }
        write(value, false, &before, &values);
    } else if !ui.input(|input| input.pointer.any_down()) && !ui.ctx().text_edit_focused() {
        ui.data_mut(|d| d.remove::<Vec<f64>>(kept));
    }
    changed
}

fn chain(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(18.0, space::ROW), Sense::click());
    if response.clicked() {
        *on = !*on;
    }
    let info = egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, "Keep the proportions");
    response.widget_info(|| info.clone());
    let icon = if *on { icons::LINK } else { icons::LINK_BREAK };
    let color = match (*on, response.hovered() || response.has_focus()) {
        (true, _) => t.accent,
        (false, true) => t.text,
        _ => t.text_faint,
    };
    let font = theme::regular(size::BODY + 1.0);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, icon, font, color);
    let hint = if *on {
        "Keeps the proportions: one number changes all"
    } else {
        "Each number changes alone"
    };
    response.on_hover_text(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_reads_as_it_was_typed_after_it_was_saved() {
        for typed in [
            [0.0, 90.0, 0.0],
            [0.0, 180.0, 0.0],
            [90.0, 0.0, 0.0],
            [-90.0, 0.0, 0.0],
            [90.0, 45.0, 0.0],
            [-90.0, 45.0, 0.0],
            [0.0, 0.0, 180.0],
            [180.0, 0.0, 0.0],
            [30.0, 0.0, 0.0],
            [10.0, -20.0, 30.0],
            [0.0, 0.0, 0.0],
        ] {
            let mut saved = Value::Null;
            write(&mut saved, false, &[], &quat(typed).to_array().map(f64::from));
            let text = saved.to_string();
            let back = read(&serde_json::from_str(&text).unwrap(), 4);
            let q = Quat::from_xyzw(back[0] as f32, back[1] as f32, back[2] as f32, back[3] as f32);
            let again = angles(q.normalize());
            let near = again.iter().zip(typed).all(|(a, b)| (a - b).abs() < 0.05);
            assert!(near, "{typed:?} came back as {again:?}");
        }
    }
}
