//! Numbers spread over the selected entities: from the first to the last in
//! even steps, or any between two ends.

use eframe::egui::{self, RichText, Ui, Vec2};
use serde_json::Value;

use super::number::{self, Number, serial};
use super::{Field, transform, vector};
use crate::many::{self, How};
use crate::theme::{size, space, theme};

/// What was typed: the place in the list, the first and the last number.
#[derive(Clone, Copy)]
struct State {
    at: usize,
    ends: Option<(f64, f64)>,
}

/// The part of a field's menu that spreads its numbers; whether it did.
pub fn menu(ui: &mut Ui, field: &mut Field, value: &Value) -> bool {
    let turn = transform::is_turn(field);
    let count = match vector::length(field.schema) {
        Some(_) if turn => return false,
        Some(n) => n,
        None if matches!(field.kind(), "number" | "integer") && !super::layers::is_layers(field) => 0,
        None => return false,
    };
    let t = theme(ui);
    let id = ui.scope_id().with("spread");
    let mut state = ui
        .data(|d| d.get_temp::<State>(id))
        .unwrap_or(State { at: 0, ends: None });
    let mut done = false;
    ui.separator();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(space::S);
        let text = format!("Spread over {} entities", field.env.many);
        ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        if count > 0 {
            let names: Vec<String> = ["X", "Y", "Z", "W"]
                .iter()
                .take(count)
                .map(|n| (*n).to_string())
                .collect();
            if let Some(at) = super::choice::one_of(ui, &names, Some(state.at), "", &|_| String::new()) {
                state = State { at, ends: None };
            }
        }
        let (path, own) = if count > 0 {
            let path = many::join(&field.path, &(state.at + 1).to_string());
            (path, value.get(state.at))
        } else {
            (field.path.clone(), Some(value))
        };
        let number = if count > 0 {
            vector::number_at(field.schema, state.at)
        } else {
            let number = Number::of(field.schema, &Value::Null);
            if number::is_angle(field) {
                number.degrees()
            } else {
                number
            }
        };
        let own = number.out(own.and_then(Value::as_f64).unwrap_or(0.0));
        let ends = field.env.mixed.ends(&path);
        let ends = ends.map_or((own, own), |e| (number.out(e.least), number.out(e.most)));
        let (mut from, mut to) = state.ends.unwrap_or(ends);
        // As they are shown: nothing here is saved in radians.
        let plain = Number {
            least: number.out(number.least),
            most: number.out(number.most),
            range: None,
            angle: false,
            ..number.clone()
        };
        ui.horizontal(|ui| {
            let each = (ui.available_width() - 24.0) / 2.0;
            let mut changed = number::edit(ui, 0, each, &plain, field.env, &mut from);
            ui.add_sized(Vec2::new(14.0, space::ROW), egui::Label::new("–"));
            changed |= number::edit(ui, 1, each, &plain, field.env, &mut to);
            if changed {
                state.ends = Some((from, to));
            }
        });
        ui.horizontal(|ui| {
            let wide = (ui.available_width() - space::S) / 2.0;
            // A menu draws its buttons as plain words.
            let button = |ui: &mut Ui, text| {
                let text = RichText::new(text).size(size::SMALL);
                ui.add_sized([wide, space::ROW], egui::Button::new(text).fill(t.active))
            };
            let even = button(ui, "Even steps").on_hover_text("In the order of the hierarchy");
            let random = button(ui, "Random").on_hover_text("Click again for other numbers");
            let seed = random.clicked().then(seed);
            if even.clicked() || seed.is_some() {
                state.ends = Some((from, to));
                let random = seed;
                field.env.how.insert(
                    path,
                    How::Spread {
                        from,
                        to,
                        random,
                        number,
                    },
                );
                done = true;
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(id, state));
    done
}

/// Another one with every click, also after the editor was started again.
fn seed() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |t| t.as_nanos() as u64) ^ serial()
}
