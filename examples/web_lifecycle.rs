//! The browser fixture for what happens around a game's page: hiding and
//! showing it, and sound the browser paused. `web/smoke/lifecycle.mjs`
//! builds it with `web/build.sh web_lifecycle` and drives it.
//!
//! A quiet loop plays from the first click or key on. When the page is
//! hidden the game writes `suspended.txt`, as a game that saves then would.
//! **P** keeps the sound playing while the page is hidden. The state is on
//! the page for the runner (see `common/web_smoke.rs`).

use ponko::prelude::*;
use ponko::window::WindowEvent;

use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[path = "common/web_smoke.rs"]
mod smoke;

struct Fixture {
    smoke: smoke::Smoke,
    suspended: u32,
    resumed: u32,
    /// `suspended.txt` as the last run left it.
    suspended_at_start: Option<String>,
}

fn main() {
    let ticks = Arc::new(AtomicU64::new(0));
    let sim_ticks = ticks.clone();
    Game::new("Ponko: web lifecycle", 800, 600)
        .app_id("ponko-web-lifecycle")
        .sim_system(move |_ctx: &mut Ctx| {
            sim_ticks.fetch_add(1, Ordering::Relaxed);
        })
        .system(move |ctx: &mut Ctx| frame(ctx, ticks.load(Ordering::Relaxed)))
        .setup(|ctx| {
            let hum: Vec<f32> = (0..8000)
                .map(|i| (i as f32 * 200.0 / 8000.0 * std::f32::consts::TAU).sin() * 0.2)
                .collect();
            let hum = ctx.audio.create(8000, &hum);
            ctx.audio
                .play_ex(hum, SoundParams::default().with_volume(0.05).with_looping(true));
            let suspended_at_start = ctx.storage.read("suspended.txt").ok();
            ctx.world.insert_resource(Fixture {
                smoke: smoke::Smoke::new("web_lifecycle"),
                suspended: 0,
                resumed: 0,
                suspended_at_start: suspended_at_start.and_then(|b| String::from_utf8(b).ok()),
            });
        })
        .run();
}

fn frame(ctx: &mut Ctx, ticks: u64) {
    // Taken out while it runs, as it needs all of `ctx`.
    let mut f = ctx.world.remove_resource::<Fixture>().expect("made in setup");
    for event in ctx.events.read::<WindowEvent>() {
        match event {
            WindowEvent::Suspended => {
                f.suspended += 1;
                let text = format!("suspended {}", f.suspended);
                if let Err(e) = ctx.storage.write("suspended.txt", text.as_bytes()) {
                    eprintln!("not saved: {e}");
                }
            }
            WindowEvent::Resumed => f.resumed += 1,
            _ => {}
        }
    }
    if ctx.input.key_pressed(Key::P) {
        ctx.audio.set_play_while_hidden(true);
    }
    f.smoke.frame(
        ctx,
        ticks,
        json!({
            "suspended": f.suspended,
            "resumed": f.resumed,
            "audio_unlocked": ctx.audio.unlocked(),
            "suspended_at_start": f.suspended_at_start,
        }),
    );
    ctx.gfx.clear(Color::hex(0x1E2A38));
    ctx.gfx
        .draw_text(format_args!("{ticks}"), vec2(40.0, 40.0), 32.0, Color::WHITE);
    ctx.world.insert_resource(f);
}
