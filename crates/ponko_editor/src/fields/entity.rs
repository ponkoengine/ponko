//! References to other entities of the level. A click goes to the one it
//! names; the target picks another in the view, the list by name, and one
//! can be dropped from the hierarchy.

use eframe::egui::{
    self, Align2, Context, CornerRadius, Id, Key, Modifiers, Popup, Rect, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use serde_json::{Value, json};

use super::pick::{self, List};
use super::{Ask, Field, FieldDef, field_text, optional};
use crate::document;
use crate::panels::hierarchy::Dragged;
use crate::theme::{self, size, space, theme};
use crate::{entities, icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 20,
        fits: |field, _| optional(field.schema).unwrap_or(field.schema)["format"] == "entity",
        own: false,
        show,
    }
}

/// An entity being picked in the view for a field.
#[derive(Clone)]
struct Picking {
    field: Id,
    name: String,
    got: Option<document::Id>,
}

fn state() -> Id {
    Id::unique("picking an entity")
}

/// What an entity is being picked for in the view, if one is. The view
/// answers with [`picked`].
pub fn picking(ctx: &Context) -> Option<String> {
    let picking = ctx.data(|d| d.get_temp::<Picking>(state()));
    picking.filter(|p| p.got.is_none()).map(|p| p.name)
}

/// Gives the field what was picked for it; nothing for `None`.
pub fn picked(ctx: &Context, entity: Option<document::Id>) {
    ctx.data_mut(|d| {
        let picking = d.get_temp::<Picking>(state());
        match picking.filter(|_| entity.is_some()) {
            Some(picking) => {
                d.insert_temp(state(), Picking { got: entity, ..picking });
            }
            None => d.remove::<Picking>(state()),
        }
    });
    ctx.request_repaint();
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let t = theme(ui);
    let id = ui.scope_id().with("entity");
    let nobody = ponko::prelude::Entity::NOBODY.to_bits();
    let mixed = field.mixed();
    let own = value.as_u64().filter(|now| *now != nobody);
    let now = own.filter(|_| !mixed);
    let doc = field.env.doc;
    let there = now.and_then(|now| doc?.entity(now).cloned());
    let mut to = None;
    // Taken once: another field with the same state would take it too.
    let got = ui.data_mut(|d| {
        let got = d.get_temp::<Picking>(state()).filter(|p| p.field == id)?.got;
        if got.is_some() {
            d.remove::<Picking>(state());
        }
        got
    });
    if let Some(got) = got {
        to = Some(Some(got));
    }
    let is_picking = ui
        .data(|d| d.get_temp::<Picking>(state()))
        .is_some_and(|p| p.field == id);
    ui.spacing_mut().item_spacing.x = 2.0;
    // A row of a list is taken out whole.
    let clears = (now.is_some() || mixed) && field.name().parse::<usize>().is_err();
    let buttons = if clears { 2.0 } else { 1.0 };
    let width = ui.available_width() - buttons * (space::ROW + 4.0);
    let (rect, response) = super::field_button(ui, width.max(40.0), is_picking);
    let label = |id: document::Id| doc.map_or_else(|| format!("Entity {id}"), |doc| doc.label(id));
    let (icon, icon_color, text, color) = match (now, &there) {
        _ if is_picking => (icons::CROSSHAIR, t.accent, "Pick one…".to_string(), t.text),
        _ if mixed => (
            icons::CIRCLE_DASHED,
            t.text_faint,
            super::DIFFER.to_string(),
            t.text_dim,
        ),
        (None, _) => (icons::CIRCLE_DASHED, t.text_faint, "Nobody".to_string(), t.text_faint),
        (Some(now), Some(entity)) => {
            let (icon, look) = entities::icon(entity);
            (icon, look.color(&t), label(now), t.text)
        }
        (Some(now), None) if doc.is_none() => (icons::CUBE, t.text_dim, label(now), t.text),
        (Some(_), None) => (icons::WARNING, t.error, "One that is gone".to_string(), t.error),
    };
    let info = egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), &text);
    response.widget_info(|| info.clone());
    let at = pos2(rect.left() + 13.0, rect.center().y);
    ui.painter().text(
        at,
        Align2::CENTER_CENTER,
        icon,
        theme::regular(size::ICON - 1.0),
        icon_color,
    );
    let inside = Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), rect.max - Vec2::new(20.0, 0.0));
    field_text(ui, inside, &text, color);
    pick::caret(ui, rect);
    if ui.is_enabled() && response.dnd_hover_payload::<Dragged>().is_some() {
        let round = CornerRadius::same(space::ROUND);
        ui.painter()
            .rect_stroke(rect, round, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    }
    if let Some(dragged) = response.dnd_release_payload::<Dragged>() {
        to = dragged.0.last().map(|id| Some(*id)).or(to);
    }

    // The arrow opens the list; the name goes to what it names.
    let list_id = id.with("list");
    let on_arrow = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.x > rect.right() - 22.0);
    let by_key = response.has_focus() && ui.input(|i| i.key_pressed(Key::ArrowDown));
    if (response.clicked() && (there.is_none() || on_arrow)) || by_key {
        if is_picking {
            picked(ui.ctx(), None);
        }
        if doc.is_some() {
            Popup::open_id(ui.ctx(), list_id);
        }
    } else if response.clicked()
        && let Some(now) = now
    {
        field.env.asks.push(Ask::Go(now));
    }
    if Popup::is_id_open(ui.ctx(), list_id)
        && let Some(doc) = doc
    {
        let ids = doc.ids();
        let none = usize::from(now.is_some() || mixed);
        let picked = pick::list_at(
            ui,
            &response,
            list_id,
            List {
                count: ids.len() + none,
                now: now
                    .and_then(|now| ids.iter().position(|id| *id == now))
                    .map(|i| i + none),
                name: &|i| {
                    if i < none {
                        "Nobody".into()
                    } else {
                        doc.label(ids[i - none])
                    }
                },
                about: &|i| {
                    let up = i.checked_sub(none).and_then(|i| doc.entity(ids[i])?.parent());
                    up.map_or_else(String::new, |up| format!("in {}", doc.label(up)))
                },
                icon: Some(&mut |ui, i, at| {
                    let entity = i.checked_sub(none).and_then(|i| doc.entity(ids[i]));
                    let (icon, color) = entity.map_or((icons::CIRCLE_DASHED, t.text_faint), |entity| {
                        let (icon, look) = entities::icon(entity);
                        (icon, look.color(&t))
                    });
                    ui.painter().text(
                        at.center(),
                        Align2::CENTER_CENTER,
                        icon,
                        theme::regular(size::ICON),
                        color,
                    );
                }),
            },
        );
        to = picked.map(|i| i.checked_sub(none).map(|i| ids[i])).or(to);
    } else if there.is_some() && !Popup::is_any_open(ui.ctx()) {
        response.on_hover_text(format!("Click to go to {text}"));
    }
    if widgets::icon_button(ui, icons::CROSSHAIR, is_picking, "Pick one in the view").clicked() {
        let picking = Picking {
            field: id,
            name: document::words(field.name()),
            got: None,
        };
        ui.data_mut(|d| {
            if is_picking {
                d.remove::<Picking>(state());
            } else {
                d.insert_temp(state(), picking);
            }
        });
    }
    if clears && widgets::icon_button(ui, icons::X, false, "Name nobody").clicked() {
        to = Some(None);
    }
    if is_picking && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        picked(ui.ctx(), None);
    }
    let Some(to) = to.filter(|to| *to != now || mixed) else {
        return false;
    };
    *value = match to {
        Some(id) => json!(id),
        None if optional(field.schema).is_some() => Value::Null,
        None => json!(nobody),
    };
    true
}
