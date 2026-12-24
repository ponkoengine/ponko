//! Clicking and dragging things in the world from C.
#[path = "common/mod.rs"]
mod common;
use common::{last_error, run_ctx, run_game};
use ponko_ffi::*;
use std::ffi::c_void;
use std::ptr::null;

use PonkoStatus::*;

#[derive(Default)]
struct Table {
    transform: u32,
    card: u64,
    slot: u64,
    /// Frames the card was under the mouse, and in the hand.
    hovered: Vec<u64>,
    dragged: Vec<u64>,
    clicks: Vec<(u64, u32)>,
    drops: Vec<(u64, u64, f32, f32)>,
}

fn v2(x: f32, y: f32) -> PonkoVec2 {
    PonkoVec2 { x, y }
}

fn v3(x: f32, y: f32, z: f32) -> PonkoVec3 {
    PonkoVec3 { x, y, z }
}

const CARD: PonkoClickable = PonkoClickable {
    size: PonkoVec3 {
        x: 40.0,
        y: 40.0,
        z: 0.0,
    },
    pixels: false,
};
const HAND: PonkoDraggable = PonkoDraggable {
    normal: PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 },
    raise: 10.0,
};

/// Something at `at` that the pointer can hit.
unsafe fn put(ctx: *mut PonkoCtx, transform: u32, at: PonkoVec2) -> u64 {
    let at = PonkoTransform2D {
        position: at,
        ..Default::default()
    };
    let value = PonkoValue {
        component: transform,
        data: (&raw const at).cast(),
        size: size_of::<PonkoTransform2D>(),
    };
    let mut entity = 0;
    unsafe {
        assert_eq!(ponko_spawn(ponko_ctx_world(ctx), &value, 1, &mut entity), PONKO_OK);
        assert_eq!(ponko_ctx_set_clickable(ctx, entity, &CARD), PONKO_OK);
    }
    entity
}

unsafe extern "C" fn play(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let t = &mut *user.cast::<Table>();
        let frame = ponko_ctx_frame(ctx);
        let (mut over, mut held) = (0, 0);
        assert_eq!(ponko_ctx_hovered(ctx, &mut over, &mut held), PONKO_OK);
        t.hovered.extend((over == t.card).then_some(frame));
        t.dragged.extend((held == t.card).then_some(frame));
        let mut clicks = [PonkoClick {
            entity: 0,
            button: 9,
            screen: v2(0.0, 0.0),
            point: v3(0.0, 0.0, 0.0),
        }; 4];
        let mut count = 0;
        assert_eq!(ponko_ctx_clicks(ctx, clicks.as_mut_ptr(), 4, &mut count), PONKO_OK);
        t.clicks
            .extend(clicks[..count].iter().map(|click| (click.entity, click.button)));
        let zero = v3(0.0, 0.0, 0.0);
        let mut drops = [PonkoDrop {
            entity: 0,
            onto: 0,
            start: zero,
            end: zero,
        }; 4];
        assert_eq!(ponko_ctx_drops(ctx, drops.as_mut_ptr(), 4, &mut count), PONKO_OK);
        t.drops
            .extend(drops[..count].iter().map(|d| (d.entity, d.onto, d.start.x, d.end.x)));
    }
}

/// A click on the card, then a drag of it onto the slot.
unsafe extern "C" fn feed(ctx: *mut PonkoCtx, user: *mut c_void) {
    unsafe {
        let t = &mut *user.cast::<Table>();
        let left = |down| ponko_ctx_feed_input(ctx, 1, 0, 0, down);
        let status = match ponko_ctx_frame(ctx) {
            2 => ponko_ctx_feed_mouse_move(ctx, v2(100.0, 100.0)),
            4 | 8 => left(1.0),
            5 | 14 => left(0.0),
            10 => ponko_ctx_feed_mouse_move(ctx, v2(200.0, 100.0)),
            12 => ponko_ctx_feed_mouse_move(ctx, v2(300.0, 100.0)),
            // Neither: the pointer passes it by from here on.
            18 => {
                assert_eq!(ponko_ctx_set_draggable(ctx, t.card, null()), PONKO_OK);
                ponko_ctx_set_clickable(ctx, t.card, null())
            }
            _ => PONKO_OK,
        };
        assert_eq!(status, PONKO_OK, "{}", last_error());
    }
}

#[test]
fn a_card_is_clicked_and_dragged_onto_a_slot() {
    let mut table = Table::default();
    let user = (&raw mut table).cast::<c_void>();
    unsafe {
        let game = ponko_game_new(c"cards".as_ptr(), 640, 360);
        assert_eq!(ponko_game_hot_reload(game, false), PONKO_OK);
        assert_eq!(ponko_game_headless_frames(game, true), PONKO_OK);
        assert_eq!(ponko_game_system(game, c"play".as_ptr(), Some(play), user), PONKO_OK);
        assert_eq!(
            ponko_game_add_system(game, PonkoPhase::PONKO_PHASE_INPUT as u32, null(), 1, Some(feed), user),
            PONKO_OK
        );
        let world = run_game(game, 24, |ctx| {
            let t = &mut *user.cast::<Table>();
            assert_eq!(
                ponko_transform_component(ponko_ctx_world(ctx), &mut t.transform),
                PONKO_OK
            );
            t.slot = put(ctx, t.transform, v2(300.0, 100.0));
            t.card = put(ctx, t.transform, v2(100.0, 100.0));
            assert_eq!(ponko_ctx_set_draggable(ctx, t.card, &HAND), PONKO_OK);
        });
        ponko_world_free(world);
    }
    assert_eq!(table.clicks, [(table.card, 0)], "one click with the left button");
    assert_eq!(table.drops, [(table.card, table.slot, 100.0, 300.0)]);
    assert!(!table.dragged.is_empty());
    let last = *table.hovered.last().expect("the mouse was over the card");
    assert!((14..=19).contains(&last), "not hit once it isn't clickable: {last}");
}

#[test]
fn a_despawned_entity_cannot_be_made_clickable() {
    run_ctx(|ctx| unsafe {
        let mut transform = 0;
        let world = ponko_ctx_world(ctx);
        assert_eq!(ponko_transform_component(world, &mut transform), PONKO_OK);
        let gone = put(ctx, transform, v2(0.0, 0.0));
        assert_eq!(ponko_despawn(ponko_ctx_world(ctx), gone), PONKO_OK);
        assert_eq!(ponko_ctx_set_clickable(ctx, gone, &CARD), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_ctx_set_draggable(ctx, gone, null()), PONKO_INVALID_ARGUMENT);
        assert!(last_error().contains("the entity is gone"), "{}", last_error());
    });
}
