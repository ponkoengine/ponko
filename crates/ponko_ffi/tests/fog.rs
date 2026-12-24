//! Fog of war through the C API: walls, doors, teams, and what is hidden.
mod common;
use common::last_error;
use ponko_ffi::*;
use std::ptr::{null, null_mut};

use PonkoStatus::*;

fn at(x: f32, y: f32) -> PonkoVec2 {
    PonkoVec2 { x, y }
}

fn sees(ctx: *mut PonkoCtx, team: u32, place: PonkoVec2) -> (bool, bool) {
    let (mut visible, mut explored) = (false, false);
    // SAFETY: a live context and writable outputs.
    let status = unsafe { ponko_ctx_fog_at(ctx, team, place, &mut visible, &mut explored) };
    assert_eq!(status, PONKO_OK);
    (visible, explored)
}

const EYES: PonkoSight = PonkoSight {
    range: 10.0,
    cone: 360.0,
    above: 0,
    team: 1,
};

/// The places looked at in each tick: beside the eyes, and behind the door.
unsafe extern "C" fn look(ctx: *mut PonkoCtx, _: *mut std::ffi::c_void) {
    // SAFETY: the context of a running system.
    unsafe {
        let tick = ponko_ctx_sim_tick(ctx);
        let (near, behind) = (sees(ctx, 1, at(3.5, 3.5)), sees(ctx, 1, at(12.5, 4.5)));
        match tick {
            0 => assert_eq!(
                (near, behind),
                ((false, false), (false, false)),
                "nobody has looked yet"
            ),
            1 => {
                assert_eq!((near, behind), ((true, true), (false, false)));
                assert_eq!(sees(ctx, 0, at(3.5, 3.5)), (false, false), "another team");
                assert_eq!(ponko_ctx_fog_set_wall(ctx, 8, 4, false), PONKO_OK);
            }
            2 => {
                assert_eq!(behind, (true, true), "through the door");
                assert_eq!(ponko_ctx_fog_set_wall(ctx, 8, 4, true), PONKO_OK);
            }
            3 => assert_eq!(behind, (false, true), "seen before"),
            _ => {}
        }
    }
}

#[test]
fn eyes_see_up_to_walls_and_through_an_open_door() {
    let game = common::new_game();
    // SAFETY: a live game and world, freed once; arrays of the stated sizes.
    unsafe {
        assert_eq!(
            ponko_game_sim_system(game, c"look".as_ptr(), 1, Some(look), null_mut()),
            PONKO_OK
        );
        let world = common::run_game(game, 5, |ctx| {
            assert_eq!(ponko_ctx_fog_set_wall(ctx, 0, 0, true), PONKO_INVALID_ARGUMENT);
            assert!(last_error().contains("ponko_ctx_fog_start"));
            assert_eq!(sees(ctx, 0, at(1.0, 1.0)), (true, true), "no fog");
            // A wall down the middle of 16 by 8 cells.
            let walls: Vec<u8> = (0..16 * 8).map(|i| u8::from(i % 16 == 8)).collect();
            assert_eq!(
                ponko_ctx_fog_start(ctx, 16, 8, 1.0, at(0.0, 0.0), false, walls.as_ptr(), null()),
                PONKO_OK
            );
            let world = ponko_ctx_world(ctx);
            let (mut e, mut component) = (0, 0);
            assert_eq!(ponko_transform_component(world, &mut component), PONKO_OK);
            let there = PonkoTransform2D {
                position: at(4.5, 4.5),
                ..Default::default()
            };
            let value = PonkoValue {
                component,
                data: (&raw const there).cast(),
                size: size_of::<PonkoTransform2D>(),
            };
            assert_eq!(ponko_spawn(world, &value, 1, &mut e), PONKO_OK);
            assert_eq!(ponko_ctx_fog_set_sight(ctx, e, &EYES), PONKO_OK);
            let wrong = PonkoSight { team: 32, ..EYES };
            assert_eq!(ponko_ctx_fog_set_sight(ctx, e, &wrong), PONKO_INVALID_ARGUMENT);
            assert_eq!(ponko_ctx_fog_hide(ctx, e, 1, true), PONKO_OK);
            let mut hidden = false;
            assert_eq!(ponko_ctx_hidden_in_fog(ctx, e, &mut hidden), PONKO_OK);
            assert!(hidden, "team 0 is on the screen, and sees nothing");
            assert_eq!(ponko_ctx_fog_remember(ctx, e, 1, 2.0), PONKO_OK);
            assert_eq!(ponko_ctx_fog_hide(ctx, e, 1, false), PONKO_OK);
            assert_eq!(ponko_ctx_fog_remember(ctx, e, 1, -1.0), PONKO_OK);
            assert_eq!(ponko_ctx_fog_hide(ctx, 1 << 40, 1, true), PONKO_INVALID_ARGUMENT);
        });
        ponko_world_free(world);
    }
}

#[test]
fn a_map_that_fills_in_and_a_picture_of_two_teams() {
    common::run_ctx(|ctx| {
        // SAFETY: a live context, and arrays of the stated sizes.
        unsafe {
            let levels: Vec<u8> = (0..64).map(|i| i / 8).collect();
            let start = |cell| ponko_ctx_fog_start(ctx, 8, 8, cell, at(-8.0, -8.0), true, null(), levels.as_ptr());
            assert_eq!(start(0.0), PONKO_INVALID_ARGUMENT);
            assert_eq!(start(2.0), PONKO_OK);
            assert_eq!(ponko_ctx_fog_reveal(ctx, 3, at(-7.0, -7.0), 3.0), PONKO_OK);
            assert_eq!(sees(ctx, 3, at(-7.0, -7.0)), (false, true));
            assert_eq!(sees(ctx, 3, at(7.0, 7.0)), (false, false));
            let look = PonkoFogLook {
                remembered: 1.0,
                saturation: 1.0,
                ..ponko_fog_look_default()
            };
            assert_eq!(ponko_ctx_fog_show(ctx, [3, 4].as_ptr(), 2, &look), PONKO_OK);
            assert_eq!(ponko_ctx_fog_show(ctx, null(), 0, null()), PONKO_OK);
            assert_eq!(
                ponko_ctx_fog_show(ctx, [32].as_ptr(), 1, null()),
                PONKO_INVALID_ARGUMENT
            );
            assert_eq!(ponko_ctx_fog_stop(ctx), PONKO_OK);
            assert_eq!(sees(ctx, 3, at(7.0, 7.0)), (true, true));
        }
    });
}
