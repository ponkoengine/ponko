//! The inspector's *Network* part: a bad connection on purpose, and what a
//! player feels of it.

use egui::{RichText, Slider, Ui};

use crate::ctx::Ctx;
use crate::net::{LinkQuality, NetStatus};

/// Shown once the game is connected, or has been told to play a bad line.
pub(crate) fn network(ui: &mut Ui, ctx: &mut Ctx) {
    let status = ctx.net.status();
    let link = ctx.net.simulated_link();
    if status == NetStatus::Offline && link.is_none() {
        return;
    }
    egui::CollapsingHeader::new("Network").show(ui, |ui| {
        ui.label(match status {
            NetStatus::Offline => "not connected".to_string(),
            NetStatus::Connecting => "connecting".to_string(),
            NetStatus::Online { players } => format!("{players} players"),
            NetStatus::Failed(why) => why,
        });
        let mut chosen = link;
        ui.horizontal(|ui| {
            ui.label("Connection");
            let name = match link {
                None => "as it is",
                Some(l) => LinkQuality::PRESETS
                    .iter()
                    .find(|p| p.1 == l)
                    .map_or("your own", |p| p.0),
            };
            egui::ComboBox::from_id_salt("inspector-link")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, "as it is");
                    for (name, preset) in LinkQuality::PRESETS {
                        ui.selectable_value(&mut chosen, Some(preset), name);
                    }
                });
        });
        let (mut delay, mut jitter, loss) = chosen.unwrap_or_default().numbers();
        let mut percent = loss * 100.0;
        let moved = [
            ui.add(Slider::new(&mut delay, 0.0..=500.0).suffix(" ms").text("delay")),
            ui.add(Slider::new(&mut jitter, 0.0..=300.0).suffix(" ms").text("jitter")),
            ui.add(Slider::new(&mut percent, 0.0..=30.0).suffix(" %").text("lost")),
        ];
        if moved.iter().any(egui::Response::changed) {
            let own = LinkQuality::new().delay_ms(delay.round()).jitter_ms(jitter.round());
            chosen = Some(own.loss(percent / 100.0));
        }
        if chosen != link {
            ctx.net.simulate_link(chosen);
        }
        let feel = ctx.net.feel();
        egui::Grid::new("inspector-net").num_columns(2).show(ui, |ui| {
            for (what, value, tip) in [
                ("round trip", format!("{} ms", feel.ping_ms), "To the host and back"),
                (
                    "others drawn",
                    format!("{} ms late", feel.others_late_ms),
                    "How long ago the others were where you see them",
                ),
                (
                    "corrections",
                    format!("{:.1} a second", feel.corrections_per_second),
                    "How often the server put your own things elsewhere than predicted",
                ),
            ] {
                ui.label(RichText::new(what).weak()).on_hover_text(tip);
                ui.label(value);
                ui.end_row();
            }
        });
    });
}
