//! What the engine and the game warned about, the newest first.

use egui::{Color32, RichText, Ui};
use ponko_base::messages::{Level, Message, clear, with_all};

pub(super) fn panel(ui: &mut Ui) {
    let bad = with_all(|all| all.iter().filter(|m| m.level >= Level::Warn).count());
    let title = if bad == 0 {
        "Messages".to_string()
    } else {
        format!("Messages ({bad})")
    };
    egui::CollapsingHeader::new(title)
        .id_salt("messages")
        .default_open(false)
        .show(ui, |ui| {
            let messages: Vec<Message> = with_all(|all| all.iter().rev().cloned().collect());
            if messages.is_empty() {
                ui.weak("Nothing yet.");
                return;
            }
            if ui.button("Clear").clicked() {
                clear();
            }
            for message in &messages {
                row(ui, message);
            }
        });
}

fn row(ui: &mut Ui, message: &Message) {
    let color = match message.level {
        Level::Info => Color32::GRAY,
        Level::Done => Color32::from_rgb(90, 200, 115),
        Level::Warn => Color32::from_rgb(255, 184, 50),
        Level::Error => Color32::from_rgb(245, 85, 75),
    };
    let ago = message.at.elapsed().as_secs();
    let often = if message.count > 1 {
        format!(" ×{}", message.count)
    } else {
        String::new()
    };
    ui.label(RichText::new(format!("{}{often}", message.text)).color(color))
        .on_hover_text(format!("{ago} s ago"));
    if let Some(place) = message.place()
        && ui.small_button(&place).on_hover_text("Copy").clicked()
    {
        ui.copy_text(place);
    }
}
