//! Components with so many fields that they are shown in parts, each under
//! a heading of its own that opens and closes.

use eframe::egui::{self, Align2, Popup, Sense, Stroke, Ui, Vec2, pos2};
use serde_json::Value;

use super::{Ask, Field, object};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

struct Group {
    name: &'static str,
    fields: &'static [&'static str],
    /// Whether it is open until somebody closes it.
    open: bool,
}

const PARTICLES: [Group; 6] = [
    Group {
        name: "How Many",
        fields: &["rate", "burst", "burst_every", "lifetime", "max_particles"],
        open: true,
    },
    Group {
        name: "Where and Which Way",
        fields: &[
            "shape",
            "direction",
            "speed",
            "speed_over_life",
            "gravity",
            "drag",
            "turbulence",
        ],
        open: true,
    },
    Group {
        name: "Look",
        fields: &[
            "texture",
            "mesh",
            "color_over_life",
            "colors",
            "blend",
            "material",
            "sheet",
            "softness",
            "z",
        ],
        open: true,
    },
    Group {
        name: "Size and Turn",
        fields: &["size", "size_over_life", "stretch", "rotation", "spin"],
        open: true,
    },
    Group {
        name: "When",
        fields: &["looping", "duration", "delay", "prewarm"],
        open: true,
    },
    Group {
        name: "More",
        fields: &["space", "seed", "then_despawn"],
        open: false,
    },
];

const WATER: [Group; 4] = [
    Group {
        name: "Look",
        fields: &[
            "scatter",
            "absorption",
            "bottom_shows",
            "foam",
            "shore_foam",
            "refraction",
            "reflection",
        ],
        open: true,
    },
    Group {
        name: "Place and Current",
        fields: &["follow_camera", "center", "size", "level", "flow", "flow_map"],
        open: false,
    },
    Group {
        name: "Each Wave",
        fields: &["waves"],
        open: false,
    },
    Group {
        name: "More",
        fields: &[
            "quality",
            "ripples",
            "ripple_area",
            "wind_ripple_strength",
            "underwater",
        ],
        open: false,
    },
];

/// The groups of what is at `path` of a component.
fn of(component: &str, path: &str) -> Option<&'static [Group]> {
    match (component, path) {
        ("Water", "desc") => Some(&WATER),
        (emitter, "") if crate::effects::EMITTERS.contains(&emitter) => Some(&PARTICLES),
        _ => None,
    }
}

/// Shows the fields called `names` of `value` in their groups, if the
/// component has some; whether one changed.
pub fn rows(ui: &mut Ui, field: &mut Field, value: &mut Value, names: &[String]) -> Option<bool> {
    let groups = of(field.component, &field.path).filter(|_| field.env.search.is_empty())?;
    let mut changed = false;
    let known = |name: &String| groups.iter().any(|group| group.fields.contains(&name.as_str()));
    for (i, group) in groups.iter().enumerate() {
        let mut own: Vec<&String> = Vec::new();
        for name in group.fields {
            own.extend(names.iter().filter(|n| n == name));
        }
        // What was added since goes to the rest.
        if i + 1 == groups.len() {
            own.extend(names.iter().filter(|name| !known(name)));
        }
        if own.is_empty() {
            continue;
        }
        if heading(ui, field, group, &own) {
            for name in own {
                changed |= object::row(ui, field, value, name);
            }
        }
    }
    Some(changed)
}

/// The heading of a group; whether it is open.
fn heading(ui: &mut Ui, field: &mut Field, group: &Group, names: &[&String]) -> bool {
    let t = theme(ui);
    let mut own = field.part(&format!("@{}", group.name), &Value::Null);
    let mut open = own.is_open(group.open);
    ui.add_space(space::XS);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW), Sense::click());
    let info = || egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, group.name);
    response.widget_info(info);
    let color = if response.hovered() || response.has_focus() {
        t.text
    } else {
        t.text_dim
    };
    let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    let middle = rect.center().y;
    let painter = ui.painter();
    let small = theme::regular(size::SMALL);
    painter.text(
        pos2(rect.left() + 7.0, middle),
        Align2::CENTER_CENTER,
        caret,
        small,
        t.text_faint,
    );
    let font = theme::medium(size::SMALL);
    let at = pos2(rect.left() + 16.0, middle);
    let text = painter.text(at, Align2::LEFT_CENTER, group.name, font, color);
    painter.hline(text.right() + 8.0..=rect.right(), middle, Stroke::new(1.0, t.line));
    if response.clicked() {
        open = !open;
        own.set_open(open);
    }
    Popup::context_menu(&response).width(220.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if widgets::menu_item(ui, icons::COPY, &format!("Copy {}", group.name), None, true).clicked() {
            let component = field.component.to_string();
            field.env.picked = names.iter().map(|name| (component.clone(), (*name).clone())).collect();
            field.env.asks.push(Ask::Copy);
            ui.close();
        }
    });
    open
}
