//! Turns in 3D, saved as quaternions, shown as degrees around X, Y and Z;
//! and scales, with a chain that keeps their proportions.

use eframe::egui::{self, Align2, Id, Sense, Ui, Vec2};
use glam::EulerRot;
use ponko::prelude::Quat;
use serde_json::Value;

use super::number::{Number, serial};
use super::sums::Op;
use super::vector::{axes, is_pair, length, place, read, write};
use super::{Field, FieldDef};
use crate::icons;
use crate::json::nums;
use crate::many::{Go, How};
use crate::theme::{self, size, space, theme};

inventory::submit! {
    FieldDef {
        priority: 20,
        fits: |field, _| is_turn(field),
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

/// Whether a field is a turn in 3D.
pub fn is_turn(field: &Field) -> bool {
    length(field.schema) == Some(4) && (field.name().ends_with("rotation") || field.schema["x-ponko-angle"] == true)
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

fn read_turn(q: [f64; 4]) -> Quat {
    let q = Quat::from_array(q.map(|v| v as f32));
    if q.length_squared() < 1e-6 {
        Quat::IDENTITY
    } else {
        q.normalize()
    }
}

/// The saved turn `own` with its degrees around axis `at` changed.
pub fn turned(own: [f64; 4], at: usize, op: Op) -> Value {
    let mut shown = angles(read_turn(own));
    if let Some(angle) = shown.get_mut(at) {
        *angle = op.of(f64::from(*angle)) as f32;
    }
    nums(&quat(shown).to_array())
}

/// Around which axes two saved turns differ.
pub fn turns_apart(a: &Value, b: &Value) -> [bool; 3] {
    let of = |value: &Value| {
        let list = read(value, 4);
        angles(read_turn([list[0], list[1], list[2], list[3]]))
    };
    let (a, b) = (of(a), of(b));
    [0, 1, 2].map(|i| (a[i] - b[i]).abs() > 0.05)
}

/// Where it is kept that turns differ around axis `i`: the four numbers
/// they are saved as say nothing about that.
pub fn turn_path(path: &str, i: usize) -> String {
    format!("{path}.around {}", i + 1)
}

fn turn(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let q = read(value, 4);
    let now = read_turn([q[0], q[1], q[2], q[3]]);
    // The angles typed last are kept while they still make this turn, so
    // that they don't jump to others.
    let id = ui.scope_id().with("angles");
    let typed = ui.data(|d| d.get_temp::<[f32; 3]>(id));
    let shown = typed.filter(|a| quat(*a).dot(now).abs() > 0.999_999);
    let mut shown = shown.unwrap_or_else(|| angles(now)).map(f64::from);
    let degrees = |i: usize| {
        Number {
            unit: "°".into(),
            ..Number::default()
        }
        .at(field.env, turn_path(&field.path, i))
    };
    let numbers = [0, 1, 2].map(degrees);
    let before = shown;
    let width = ui.available_width();
    let changed = axes(ui, field.env, &|i| numbers[i].clone(), &mut shown, width);
    if changed {
        // Around one axis: the others stay everyone's own.
        for i in 0..3 {
            let each = field.env.how.remove(&turn_path(&field.path, i));
            let (op, go) = match each {
                Some(How::Each { op, go, .. }) => (op, go),
                _ if shown[i] != before[i] => (
                    Op::To(shown[i]),
                    Go {
                        id: serial(),
                        stops: true,
                    },
                ),
                _ => continue,
            };
            if field.env.many > 1 {
                field.env.how.insert(field.path.clone(), How::Turn { at: i, op, go });
            }
        }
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
    let places: Vec<Number> = (0..values.len()).map(|i| place(field, i)).collect();
    let numbers = |i: usize| places[i].clone();
    let changed = axes(ui, field.env, &numbers, &mut values, width);
    let chain = chain(ui, &mut field.env.kept.proportions);
    // A drag is counted from where it began: at 0 nothing is left to
    // multiply.
    let kept: Id = chain.id.with("began");
    if changed {
        let path = |i: usize| places[i].path.clone().unwrap_or_default();
        let each = (0..values.len()).find(|&i| field.env.how.contains_key(&path(i)));
        let one = (0..values.len()).find(|&i| values[i] != before[i]);
        if let Some(i) = each.or(one)
            && field.env.kept.proportions
        {
            let going = ui.input(|input| input.pointer.any_down()) || ui.ctx().text_edit_focused();
            let kept_before = ui
                .data(|d| d.get_temp::<(Vec<f64>, u64)>(kept))
                .filter(|(b, _)| going && b.len() == before.len());
            let (began, id) = kept_before.unwrap_or_else(|| (before.clone(), serial()));
            if field.env.many > 1 {
                let (op, go) = match field.env.how.remove(&path(i)) {
                    Some(How::Each { op, go, .. }) => (op, go),
                    _ => (Op::To(places[i].out(values[i])), Go { id, stops: true }),
                };
                let number = places[i].clone();
                let how = How::Together { at: i, op, number, go };
                field.env.how.insert(field.path.clone(), how);
            }
            if began[i] != 0.0 {
                let by = values[i] / began[i];
                for (j, value) in values.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                    *value = began[j] * by;
                }
            }
            ui.data_mut(|d| d.insert_temp(kept, (began, id)));
        }
        write(value, places[0].whole, &before, &values);
    } else if !ui.input(|input| input.pointer.any_down()) && !ui.ctx().text_edit_focused() {
        ui.data_mut(|d| d.remove::<(Vec<f64>, u64)>(kept));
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
    fn each_is_turned_around_one_axis_and_keeps_the_others() {
        let own = quat([10.0, 20.0, 30.0]);
        let to = turned(own.to_array().map(f64::from), 1, Op::Add(15.0));
        let mut saved = Value::Null;
        write(&mut saved, false, &[], &own.to_array().map(f64::from));
        assert_eq!(turns_apart(&saved, &to), [false, true, false]);
        assert!((angles(Quat::from_array([0, 1, 2, 3].map(|i| read(&to, 4)[i] as f32)))[1] - 35.0).abs() < 0.01);
    }

    #[test]
    fn a_size_in_whole_numbers_stays_whole_when_it_keeps_its_proportions() {
        let mut saved = serde_json::json!([1280, 720]);
        write(&mut saved, true, &[1280.0, 720.0], &[1000.0, 562.5]);
        assert_eq!(saved, serde_json::json!([1000, 563]));
    }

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
