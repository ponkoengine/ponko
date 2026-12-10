//! Repeated background saves of a world (single-file and by region) hold
//! no more memory after each one than after the first few: the capture's
//! memory is reused, nothing piles up. Its own process (and a single test),
//! so nothing else allocates while it counts.

use ponko::perf::{CountingAllocator, net_alloc_bytes};
use ponko::prelude::*;
use ponko::reflect::SaveFormat;
use ponko::storage::SaveRegion;
use serde::{Deserialize, Serialize};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[derive(Component, Clone, Serialize, Deserialize)]
struct Health(i32);

#[derive(Component, Clone, Serialize, Deserialize)]
struct Name(String);

#[test]
fn repeated_saves_hold_no_more_memory() {
    let dir = std::env::temp_dir().join(format!("ponko-capture-alloc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Game::new("t", 1, 1).data_dir(&dir).run_headless(0, |ctx| {
        ctx.storage.set_save_format(SaveFormat::Binary);
        ctx.world.reflect::<Health>();
        ctx.world.reflect::<Name>();
        for i in 0..20_000 {
            ctx.world
                .spawn((Health(i), Name(format!("n{i}")), SaveRegion((i % 16) as u64)));
        }
        let round = |ctx: &mut Ctx, i: i32| {
            // The game changes a few values between saves.
            ctx.world.query::<&mut Health>().iter().take(100).for_each(|h| h.0 += i);
            ctx.storage
                .save_world_in_background(&ctx.world, "single")
                .unwrap()
                .wait()
                .unwrap();
            ctx.storage
                .save_world_by_region(&ctx.world, "regions")
                .unwrap()
                .wait()
                .unwrap();
        };
        for i in 0..3 {
            round(ctx, i);
        }
        let settled = net_alloc_bytes();
        for i in 3..13 {
            round(ctx, i);
        }
        let grown = net_alloc_bytes() - settled;
        // 10 more saves of a world whose capture holds about 1 MiB: what is
        // left over must not be a capture's worth per save.
        assert!(grown < 256 * 1024, "10 more saves left {grown} more bytes allocated");
    });
    let _ = std::fs::remove_dir_all(dir);
}
