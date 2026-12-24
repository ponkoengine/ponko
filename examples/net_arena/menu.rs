//! The menu beside the arena: a name, Host, Join with a code or an address,
//! the games on the local network to click on, Leave, and who plays.

use ponko::net::{HostOptions, NetStatus};
use ponko::prelude::*;
use ponko::ui::{UiId, UiLayout};

// ANCHOR: menu
/// The status text, the two fields and the three buttons, and a button for
/// each of the first games on the local network.
struct Menu([UiId; 6], [UiId; 3]);

pub fn build(ctx: &mut Ctx) {
    let ui = &mut ctx.ui;
    let root = ui.root().layout(UiLayout::column(220.0).padding(12.0).gap(8.0)).id();
    let status = ui.label(root, "").layout(UiLayout::row(120.0)).id();
    let [name, to] = [("Your name", "Mara"), ("Code or address", "127.0.0.1")].map(|(what, text)| {
        ui.label(root, what).layout(UiLayout::row(18.0));
        let field = ui.text_input(root).layout(UiLayout::row(30.0)).text(text);
        field.accessible_name(what).id()
    });
    let [host, join, leave] =
        ["Host", "Join", "Leave"].map(|text| ui.button(root, text).layout(UiLayout::row(30.0)).id());
    ui.label(root, "On your network").layout(UiLayout::row(18.0));
    let nearby = [(); 3].map(|()| ui.button(root, "").layout(UiLayout::row(30.0)).id());
    ui.push_modeless(root);
    ctx.world
        .insert_resource(Menu([status, name, to, host, join, leave], nearby));
}

pub fn run(ctx: &mut Ctx) {
    let Menu([status, name, to, host, join, leave], nearby) = *ctx.world.resource::<Menu>();
    let games = ctx.net.games_nearby().to_vec();
    while let Some(event) = ctx.ui.next_event() {
        let [name, to] = [name, to].map(|field| ctx.ui.text(field).unwrap_or_default().to_string());
        match event.clicked() {
            // A call that fails says why in `status()` too.
            Some(id) if id == host => drop(ctx.net.host(HostOptions::new().name(name).players(8))),
            Some(id) if id == join => drop(ctx.net.join(&to, &name)),
            Some(id) if id == leave => ctx.net.leave(),
            Some(id) => {
                let row = nearby.iter().position(|&button| button == id);
                if let Some(game) = row.and_then(|row| games.get(row)) {
                    let _ = ctx.net.join(&game.address, &name);
                }
            }
            None => {}
        }
    }
    let idle = matches!(ctx.net.status(), NetStatus::Offline | NetStatus::Failed(_));
    let _ = ctx.net.look_for_games(idle);
    for (row, &button) in nearby.iter().enumerate() {
        let game = games.get(row);
        let line = game.map(|g| format!("{}  {}/{}", g.name, g.players, g.max_players));
        ctx.ui.set_text(button, line.unwrap_or_default());
        ctx.ui.set_enabled(button, game.is_some_and(|g| g.can_join()));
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
