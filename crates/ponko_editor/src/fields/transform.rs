//! Turns in 3D, saved as quaternions, shown as degrees around X, Y and Z;
//! and scales, with a lock that keeps their proportions.

use eframe::egui::{Id, Ui};
use glam::EulerRot;
use ponko::prelude::Quat;
use serde_json::Value;

use super::vector::{axes, read, write};
use super::{Field, FieldDef};
use crate::theme::space;
use crate::{icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 20,
        fits: |field, _| field.name() == "rotation" && super::vector::length(field.schema) == Some(4),
        tall: false,
        show: turn,
    }
}

inventory::submit! {
    FieldDef {
        priority: 20,
        fits: |field, _| field.name() == "scale" && super::vector::length(field.schema).is_some_and(|n| n < 4),
        tall: false,
        show: scale,
    }
}

fn turn(ui: &mut Ui, _: &mut Field, value: &mut Value) -> bool {
    let q = read(value, 4);
    let now = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    // Many angles make the same turn. The ones typed last are kept while
    // they still make this one, so they don't jump to others.
    let id = ui.scope_id().with("angles");
    let typed = ui.data(|d| d.get_temp::<[f32; 3]>(id));
    let make = |a: [f32; 3]| {
        let [x, y, z] = a.map(f32::to_radians);
        Quat::from_euler(EulerRot::YXZ, y, x, z)
    };
    let mut angles = typed
        .filter(|a| make(*a).dot(now).abs() > 0.999_999)
        .unwrap_or_else(|| {
            let (y, x, z) = now.to_euler(EulerRot::YXZ);
            // Without the noise in the last digits: 45, not 44.999996.
            [x, y, z].map(|a| (a.to_degrees() * 1000.0).round() / 1000.0 + 0.0)
        });
    let changed = axes(ui, &mut angles, |_| 0.5, "°");
    if changed {
        ui.data_mut(|d| d.insert_temp(id, angles));
        let to = make(angles).to_array();
        write(value, &[], &to);
    }
    changed
}

fn scale(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let before = read(value, super::vector::length(field.schema).unwrap_or(2));
    let id = Id::unique("scale lock");
    let mut locked = ui.data(|d| d.get_temp(id).unwrap_or(false));
    let mut values = before.clone();
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = space::XS;
    let lock = if locked { icons::LINK } else { icons::LINK_BREAK };
    ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| {
        if widgets::icon_button(ui, lock, locked, "Keep the proportions").clicked() {
            locked = !locked;
            ui.data_mut(|d| d.insert_temp(id, locked));
        }
        let rest = ui.available_size();
        ui.allocate_ui_with_layout(
            rest,
            eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
            |ui| {
                changed = axes(ui, &mut values, |_| 0.01, "");
            },
        );
    });
    if changed {
        let edited = (0..values.len()).find(|&i| values[i] != before[i]);
        if let Some(i) = edited.filter(|&i| locked && before[i] != 0.0) {
            let factor = values[i] / before[i];
            for (j, value) in values.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                *value = before[j] * factor;
            }
        }
        write(value, &before, &values);
    }
    changed
}
