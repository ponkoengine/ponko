//! How long after a file is saved the running game shows it: a JSON file of
//! the game's rules is changed again and again, at another moment of the
//! engine's file check each time, in a game that runs 60 ticks a second.
//!
//! Run with: `cargo run --release -p ponko_bench --bin reload`
use std::time::{Duration, Instant};

use ponko::prelude::*;

/// Ten seconds.
const TICKS: u64 = 600;

#[derive(serde::Deserialize)]
struct Rules {
    speed: u32,
}

/// How long each change took to show.
#[derive(Default)]
struct Took(Vec<Duration>);

fn main() {
    let path = std::env::temp_dir().join(format!("ponko-reload-{}.json", std::process::id()));
    let file = path.to_str().expect("a plain path").to_string();
    let rules = path.clone();
    let write = move |speed: u32| std::fs::write(&rules, format!("{{\"speed\": {speed}}}")).expect("written");
    write(0);
    let frame = Duration::from_secs(1) / 60;
    let (mut saved, mut rest): (Option<Instant>, u32) = (None, 0);
    let mut world = Game::new("reload", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(frame)
        .sim_system(move |ctx: &mut Ctx| {
            // In step with the clock on the wall.
            std::thread::sleep(frame);
            let next = ctx.world.resource::<Took>().0.len() as u32 + 1;
            match saved {
                Some(at) if ctx.world.resource::<Rules>().speed == next => {
                    ctx.world.resource_mut::<Took>().0.push(at.elapsed());
                    saved = None;
                    // Another moment between two checks each time.
                    rest = next * 7 % 16;
                }
                Some(_) => {}
                None if rest > 0 => rest -= 1,
                None => {
                    write(next);
                    saved = Some(Instant::now());
                }
            }
        })
        .run_headless_with(TICKS, |ctx| {
            ctx.world.insert_resource(Took::default());
            ctx.assets.load_resource::<Rules>(&mut ctx.world, &file);
        });
    let _ = std::fs::remove_file(&path);
    let mut took = std::mem::take(&mut world.resource_mut::<Took>().0);
    took.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "a changed file shows after: median {:.0} ms, longest {:.0} ms ({} changes)",
        ms(took[took.len() / 2]),
        ms(took[took.len() - 1]),
        took.len()
    );
}
