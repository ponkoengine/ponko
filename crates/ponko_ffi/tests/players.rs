//! Hosting, joining and leaving from a menu, and the list of players, from C.
mod common;
use common::*;
use ponko_ffi::*;
use std::ffi::{CStr, CString, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use PonkoNetStatus::*;
use PonkoStatus::*;

unsafe fn status(ctx: *mut PonkoCtx) -> (PonkoNetStatus, u32, String) {
    let (mut state, mut players, mut why, mut len) = (PONKO_NET_STATUS_OFFLINE, 9, [0; 256], 0);
    let said = unsafe { ponko_ctx_net_status(ctx, &mut state, &mut players, why.as_mut_ptr(), why.len(), &mut len) };
    assert_eq!(said, PONKO_OK, "{}", last_error());
    let why = unsafe { CStr::from_ptr(why.as_ptr()) }.to_str().unwrap().to_string();
    assert_eq!(why.len(), len);
    (state, players, why)
}

#[test]
fn a_menu_hosts_lists_its_player_and_leaves() {
    run_ctx(|ctx| unsafe {
        let mut options = ponko_host_options_default();
        options.name = c"Mara".as_ptr();
        options.port = 0;
        assert_eq!(ponko_ctx_net_host(ctx, &options), PONKO_OK, "{}", last_error());
        assert_eq!(status(ctx), (PONKO_NET_STATUS_ONLINE, 1, String::new()));
        let mut server = false;
        assert_eq!(ponko_ctx_net_is_server(ctx, &mut server), PONKO_OK);
        assert!(server);
        // No code without a lobby server.
        options.code = true;
        assert_eq!(ponko_ctx_net_host(ctx, &options), PONKO_INVALID_ARGUMENT);
        assert!(last_error().contains("lobby server"), "{}", last_error());
        assert_eq!(status(ctx).0, PONKO_NET_STATUS_FAILED);
        assert_eq!(ponko_ctx_net_leave(ctx), PONKO_OK);
        assert_eq!(status(ctx), (PONKO_NET_STATUS_OFFLINE, 0, String::new()));
        assert_eq!(ponko_ctx_net_is_server(ctx, &mut server), PONKO_OK);
        assert!(!server);
        // An address nobody can type wrong is on its way.
        assert_eq!(ponko_ctx_net_join(ctx, c"127.0.0.1".as_ptr(), c"Jo".as_ptr()), PONKO_OK);
        assert_eq!(status(ctx).0, PONKO_NET_STATUS_CONNECTING);
        assert_eq!(
            ponko_ctx_net_join(ctx, c" ".as_ptr(), c"Jo".as_ptr()),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(ponko_ctx_net_play_offline(ctx), PONKO_OK);
        assert_eq!(ponko_ctx_net_is_server(ctx, &mut server), PONKO_OK);
        assert!(server);
        let mut len = 9;
        assert_eq!(ponko_ctx_net_code(ctx, null_mut(), 0, &mut len), PONKO_OK);
        assert_eq!(len, 0);
        let (mut rows, mut count) = (null(), 9);
        assert_eq!(ponko_ctx_net_joined(ctx, &mut rows, &mut count), PONKO_OK);
        assert_eq!(ponko_ctx_net_left(ctx, &mut rows, &mut count), PONKO_OK);
        assert_eq!(count, 0);
        assert_eq!(ponko_ctx_net_players(ctx, null_mut(), 0, &mut count), PONKO_OK);
    });
}

/// Runs `each_tick` in a game of its own until it says it is done, declaring
/// a component to replicate first.
fn play(title: &CStr, each_tick: impl FnMut(*mut PonkoCtx, bool) -> bool) {
    struct Run<F> {
        each_tick: F,
        begun: Option<Instant>,
    }
    unsafe extern "C" fn setup(ctx: *mut PonkoCtx, _: *mut c_void) {
        unsafe {
            let mut unit = 0;
            assert_eq!(
                ponko_component_register(ponko_ctx_world(ctx), c"unit".as_ptr(), 4, 4, &mut unit),
                PONKO_OK
            );
            let field = PonkoReplicatedField {
                name: c"hp".as_ptr(),
                offset: 0,
                ty: PonkoReplicatedType::PONKO_REPLICATED_U32,
                quantize: PonkoFieldQuantize::PONKO_FIELD_EXACT,
                min: 0.0,
                max: 0.0,
                step: 0.0,
                bits: 0,
            };
            let unit = PonkoReplicatedComponent {
                name: c"unit".as_ptr(),
                component: unit,
                fields: &field,
                field_count: 1,
            };
            assert_eq!(ponko_ctx_replication(ctx, &unit, 1, 0, null()), PONKO_OK);
            let next = PonkoHostLeft::PONKO_HOST_LEFT_NEXT_PLAYER_HOSTS;
            assert_eq!(ponko_ctx_replication_when_the_host_leaves(ctx, next), PONKO_OK);
        }
    }
    unsafe extern "C" fn tick<F: FnMut(*mut PonkoCtx, bool) -> bool>(ctx: *mut PonkoCtx, user: *mut c_void) {
        let run = unsafe { &mut *user.cast::<Run<F>>() };
        let first = run.begun.is_none();
        let begun = *run.begun.get_or_insert_with(Instant::now);
        // A hang detector: the runs end as soon as they saw what they wait for.
        assert!(begun.elapsed() < Duration::from_secs(40), "waited too long");
        if (run.each_tick)(ctx, first) {
            assert_eq!(unsafe { ponko_ctx_quit(ctx) }, PONKO_OK);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    fn system<F: FnMut(*mut PonkoCtx, bool) -> bool>(_: &Run<F>) -> PonkoSystemFn {
        Some(tick::<F>)
    }
    let mut run = Run { each_tick, begun: None };
    let fun = system(&run);
    unsafe {
        let game = ponko_game_new(title.as_ptr(), 1, 1);
        let user = (&raw mut run).cast::<c_void>();
        assert_eq!(ponko_game_sim_system(game, c"tick".as_ptr(), 1, fun, user), PONKO_OK);
        let mut world = null_mut();
        assert_eq!(
            ponko_game_run_headless(game, 60_000, Some(setup), null_mut(), &mut world),
            PONKO_OK,
            "{}",
            last_error()
        );
        ponko_world_free(world);
    }
}

fn words(text: &[std::ffi::c_char]) -> String {
    unsafe { CStr::from_ptr(text.as_ptr()) }.to_str().unwrap().to_string()
}

#[test]
fn a_game_next_door_is_found_and_the_joiner_hosts_when_its_host_leaves() {
    // Nobody else's game has this name, also not a second run of this test.
    let title = CString::new(format!("c nearby {}", std::process::id())).unwrap();
    let everyone_in = Arc::new(AtomicBool::new(false));
    let (hosts, is_hosted) = mpsc::channel();
    let host = {
        let (title, everyone_in) = (title.clone(), everyone_in.clone());
        std::thread::spawn(move || {
            play(&title, |ctx, first| {
                if first {
                    let mut options = ponko_host_options_default();
                    options.name = c"Mara".as_ptr();
                    options.port = 0;
                    options.nearby = PonkoNearby::PONKO_NEARBY_SHOWN;
                    assert_eq!(
                        unsafe { ponko_ctx_net_host(ctx, &options) },
                        PONKO_OK,
                        "{}",
                        last_error()
                    );
                    hosts.send(()).unwrap();
                }
                everyone_in.load(Ordering::Relaxed)
            });
        })
    };
    is_hosted.recv().unwrap();
    let mut joined = false;
    play(&title, |ctx, first| unsafe {
        if first {
            assert_eq!(ponko_ctx_net_leave(ctx), PONKO_OK);
            assert_eq!(ponko_ctx_net_look_for_games(ctx, true), PONKO_OK, "{}", last_error());
        }
        if !joined {
            let (mut rows, mut count) = ([PonkoNearbyGame::default(); 4], 0);
            assert_eq!(
                ponko_ctx_net_games_nearby(ctx, rows.as_mut_ptr(), 4, &mut count),
                PONKO_OK
            );
            let Some(game) = rows[..count].first() else {
                return false;
            };
            assert_eq!(
                (words(&game.name).as_str(), game.players, game.max_players),
                ("Mara", 1, 4)
            );
            assert!(game.same_version && game.can_join);
            assert_eq!(ponko_ctx_net_join(ctx, game.address.as_ptr(), c"Jo".as_ptr()), PONKO_OK);
            assert_eq!(ponko_ctx_net_look_for_games(ctx, false), PONKO_OK);
            joined = true;
            return false;
        }
        let (state, players, why) = status(ctx);
        assert_ne!(state, PONKO_NET_STATUS_FAILED, "{why}");
        if players == 2 {
            everyone_in.store(true, Ordering::Relaxed);
        }
        let (mut changes, mut count) = (null(), 0);
        assert_eq!(ponko_ctx_net_host_changed(ctx, &mut changes, &mut count), PONKO_OK);
        if count == 0 {
            return false;
        }
        let changed = &*changes;
        assert_eq!((count, words(&changed.name).as_str()), (1, "Jo"));
        assert_ne!(changed.was, 0);
        assert_eq!(ponko_host_changed_id_now(changed, changed.was), 0);
        let mut server = false;
        assert_eq!(ponko_ctx_net_is_server(ctx, &mut server), PONKO_OK);
        assert!(server, "Jo hosts now");
        true
    });
    host.join().unwrap();
}
