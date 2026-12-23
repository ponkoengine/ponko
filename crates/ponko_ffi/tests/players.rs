//! Hosting, joining and leaving from a menu, and the list of players, from C.
mod common;
use common::*;
use ponko_ffi::*;
use std::ffi::CStr;
use std::ptr::{null, null_mut};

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
