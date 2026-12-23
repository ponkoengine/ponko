//! The menu beside the arena: a name, Host, Join with a code or an address,
//! Leave, and who plays.

use ponko::net::{HostOptions, NetStatus};
use ponko::prelude::*;
use ponko::ui::{UiId, UiLayout};

// ANCHOR: menu
/// The status text, the two fields and the three buttons.
struct Menu([UiId; 6]);

pub fn build(ctx: &mut Ctx) {
    let ui = &mut ctx.ui;
    let root = ui.root().layout(UiLayout::column(220.0).padding(12.0).gap(8.0)).id();
    let status = ui.label(root, "").layout(UiLayout::row(150.0)).id();
    let [name, to] = [("Your name", "Mara"), ("Code or address", "127.0.0.1")].map(|(what, text)| {
        ui.label(root, what).layout(UiLayout::row(18.0));
        let field = ui.text_input(root).layout(UiLayout::row(30.0)).text(text);
        field.accessible_name(what).id()
    });
    let [host, join, leave] =
        ["Host", "Join", "Leave"].map(|text| ui.button(root, text).layout(UiLayout::row(30.0)).id());
    ui.push_modeless(root);
    ctx.world.insert_resource(Menu([status, name, to, host, join, leave]));
}

pub fn run(ctx: &mut Ctx) {
    let [status, name, to, host, join, leave] = ctx.world.resource::<Menu>().0;
    while let Some(event) = ctx.ui.next_event() {
        let [name, to] = [name, to].map(|field| ctx.ui.text(field).unwrap_or_default().to_string());
        match event.clicked() {
            // A call that fails says why in `status()` too.
            Some(id) if id == host => drop(ctx.net.host(HostOptions::new().name(name).players(8))),
            Some(id) if id == join => drop(ctx.net.join(&to, &name)),
            Some(id) if id == leave => ctx.net.leave(),
            _ => {}
        }
    }
    let mut text = match ctx.net.status() {
        // The keys steer while you play: no button or field holds them, or
        // the arrows would walk to Leave and Space would press it.
        NetStatus::Online { .. } => {
            ctx.ui.clear_focus();
            ctx.net.code().map(|c| format!("Code: {c}")).unwrap_or_default()
        }
        NetStatus::Failed(why) => why,
        NetStatus::Connecting => "Connecting...".into(),
        _ => String::new(),
    };
    for p in ctx.net.players() {
        text += &format!("\n{}  {} ms", p.name, p.ping_ms);
    }
    ctx.ui.set_text(status, text);
}
// ANCHOR_END: menu
