//! A hand of cards through the C API, in headless runs: parts of a picture,
//! fans, turns around a pivot, flips, flights and glides.
use ponko_ffi::*;
use std::ffi::{CStr, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

use PonkoStatus::*;
use PonkoUiEventKind::*;

type Ctx = *mut PonkoCtx;

const SCREEN: PonkoVec2 = PonkoVec2 { x: 800.0, y: 600.0 };
const AWAY: PonkoVec2 = PonkoVec2 { x: 790.0, y: 590.0 };
const S: u64 = PONKO_UI_SCREEN;

struct Scenario {
    body: unsafe fn(Ctx),
    failure: Option<String>,
}

unsafe extern "C" fn trampoline(ctx: Ctx, user: *mut c_void) {
    let scenario = unsafe { &mut *user.cast::<Scenario>() };
    let body = scenario.body;
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| unsafe { body(ctx) })) {
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()));
        scenario.failure = Some(message.unwrap_or_else(|| "panicked".into()));
    }
}

/// Runs `body` once as a sim system of a headless game and reports its failure.
fn run(body: unsafe fn(Ctx)) {
    let mut scenario = Scenario { body, failure: None };
    unsafe {
        let game = ponko_game_new(c"cards".as_ptr(), 1, 1);
        let user = (&mut scenario as *mut Scenario).cast();
        ok(ponko_game_sim_system(game, c"s".as_ptr(), 1, Some(trampoline), user));
        let mut world = null_mut();
        ok(ponko_game_run_headless(game, 1, None, null_mut(), &mut world));
        ponko_world_free(world);
    }
    if let Some(failure) = scenario.failure {
        panic!("{failure}");
    }
}

#[track_caller]
fn ok(status: PonkoStatus) {
    let why = unsafe { CStr::from_ptr(ponko_last_error()) };
    assert_eq!(status, PONKO_OK, "{}", why.to_string_lossy());
}

unsafe fn id_of(status: impl FnOnce(*mut u64) -> PonkoStatus) -> u64 {
    let mut id = PONKO_UI_NONE;
    ok(status(&mut id));
    id
}

/// One frame `dt` seconds after the last, with the pointer at `pointer`.
unsafe fn frame(ctx: Ctx, dt: f32, pointer: PonkoVec2) {
    let mut i: PonkoUiInputEx = unsafe { std::mem::zeroed() };
    (i.struct_size, i.version) = (size_of::<PonkoUiInputEx>() as u32, PONKO_UI_INPUT_EX_VERSION);
    ok(unsafe { ponko_ui_input_ex_default(&mut i) });
    i.dt = dt;
    i.input.pointer = pointer;
    ok(unsafe { ponko_ctx_ui_frame_ex(ctx, S, SCREEN, &i) });
}

unsafe fn drawn(ctx: Ctx, id: u64) -> PonkoUiDrawn {
    let mut d = PonkoUiDrawn::default();
    ok(unsafe { ponko_ctx_ui_drawn(ctx, S, id, &mut d) });
    d
}

unsafe fn events(ctx: Ctx) -> Vec<(PonkoUiEventKind, u64)> {
    let mut all = Vec::new();
    let mut e: PonkoUiEventEx = unsafe { std::mem::zeroed() };
    (e.struct_size, e.version) = (size_of::<PonkoUiEventEx>() as u32, PONKO_UI_EVENT_EX_VERSION);
    while unsafe { ponko_ctx_ui_next_event_ex(ctx, S, &mut e) } == PONKO_OK {
        all.push((e.kind, e.id));
    }
    all
}

/// A screen with two panels, the hand at the left and the table at the right.
unsafe fn table(ctx: Ctx) -> (u64, u64) {
    unsafe {
        let root = id_of(|o| ponko_ctx_ui_add_panel(ctx, S, PONKO_UI_NONE, &ponko_ui_layout_fill(), o));
        let place = |x: f32| {
            let mut l = ponko_ui_layout_fixed(200.0, 300.0);
            (l.pin, l.offset) = (PonkoUiPin::PONKO_UI_PIN_TOP_LEFT as u32, PonkoVec2 { x, y: 0.0 });
            l
        };
        let hand = id_of(|o| ponko_ctx_ui_add_panel(ctx, S, root, &place(0.0), o));
        let table = id_of(|o| ponko_ctx_ui_add_panel(ctx, S, root, &place(500.0), o));
        ok(ponko_ctx_ui_push_screen_with_mode(ctx, S, root, 0));
        (hand, table)
    }
}

fn center(r: PonkoRect) -> PonkoVec2 {
    PonkoVec2 {
        x: (r.min.x + r.max.x) / 2.0,
        y: (r.min.y + r.max.y) / 2.0,
    }
}

const TEXTURE: PonkoTexture = PonkoTexture {
    id: 0,
    width: 64,
    height: 32,
};

fn card_size() -> PonkoUiLayout {
    ponko_ui_layout_fixed(100.0, 50.0)
}

#[test]
fn a_card_turns_over_and_says_when_it_is_seen_from_the_side() {
    run(|ctx| unsafe {
        let (hand, _) = table(ctx);
        let card = id_of(|o| ponko_ctx_ui_add_image(ctx, S, hand, TEXTURE, &card_size(), o));
        let sheet = PonkoSpriteSheet {
            texture: TEXTURE,
            frame_size: PonkoVec2 { x: 16.0, y: 16.0 },
            columns: 4,
            len: 8,
        };
        ok(ponko_ctx_ui_set_image(ctx, S, card, &ponko_ui_sheet_image(sheet, 0)));
        frame(ctx, 0.0, AWAY);
        ok(ponko_ctx_ui_flip(ctx, S, card, 0.4, &ponko_ui_sheet_image(sheet, 5)));
        frame(ctx, 0.1, AWAY);
        assert_eq!(events(ctx), []);
        let r = drawn(ctx, card).rect;
        assert!(r.max.x - r.min.x < 90.0, "gets narrow: {r:?}");
        frame(ctx, 0.1, AWAY);
        assert_eq!(events(ctx), [(PONKO_UI_EVENT_TURNED, card)]);
        frame(ctx, 0.3, AWAY);
        assert_eq!(events(ctx), [(PONKO_UI_EVENT_ANIMATION_DONE, card)]);
        let r = drawn(ctx, card).rect;
        assert!((r.max.x - r.min.x - 100.0).abs() < 0.01, "wide again: {r:?}");

        // At once with reduced motion, and with no picture to show.
        ok(ponko_ctx_ui_set_reduced_motion(ctx, S, true));
        ok(ponko_ctx_ui_flip(ctx, S, card, 0.4, null()));
        assert_eq!(
            events(ctx),
            [(PONKO_UI_EVENT_TURNED, card), (PONKO_UI_EVENT_ANIMATION_DONE, card)]
        );

        // A region that is empty or no number is refused.
        for bad in [f32::NAN, 0.0] {
            let mut image = ponko_ui_sheet_image(sheet, 5);
            image.region.max.x = bad;
            assert_eq!(ponko_ctx_ui_set_image(ctx, S, card, &image), PONKO_INVALID_ARGUMENT);
            assert_eq!(ponko_ctx_ui_flip(ctx, S, card, 0.1, &image), PONKO_INVALID_ARGUMENT);
        }
        assert_eq!(ponko_ctx_ui_set_image(ctx, S, card, null()), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_ctx_ui_flip(ctx, S, 4242, 0.1, null()), PONKO_NOT_FOUND);
    });
}

#[test]
fn a_card_flies_to_the_table_and_the_others_close_the_gap() {
    run(|ctx| unsafe {
        let (hand, table) = table(ctx);
        let cards = [0, 1].map(|_| id_of(|o| ponko_ctx_ui_add_image(ctx, S, hand, TEXTURE, &card_size(), o)));
        ok(ponko_ctx_ui_set_glides(ctx, S, hand, 0.2));
        let mut seconds = 0.0;
        ok(ponko_ctx_ui_glides(ctx, S, hand, &mut seconds));
        assert_eq!(seconds, 0.2);
        frame(ctx, 0.0, AWAY);
        let (first, second) = (drawn(ctx, cards[0]).rect, drawn(ctx, cards[1]).rect);

        ok(ponko_ctx_ui_fly_to(ctx, S, cards[0], table, 0.5));
        frame(ctx, 0.0, AWAY);
        assert_eq!(drawn(ctx, cards[0]).rect, first, "starts where it was");
        assert_eq!(drawn(ctx, cards[1]).rect, second, "so does the one that glides");
        frame(ctx, 0.25, AWAY);
        assert_eq!(drawn(ctx, cards[1]).rect, first, "in the gap");
        frame(ctx, 0.3, AWAY);
        assert_eq!(events(ctx), [(PONKO_UI_EVENT_ANIMATION_DONE, cards[0])]);
        assert!(drawn(ctx, cards[0]).rect.min.x >= 500.0);
        assert_eq!(
            ponko_ctx_ui_fly_to(ctx, S, table, cards[0], 0.5),
            PONKO_INVALID_ARGUMENT
        );

        // Who is where, and a buffer that is too short.
        let (mut ids, mut count) = ([PONKO_UI_NONE; 4], 0);
        ok(ponko_ctx_ui_children(ctx, S, table, ids.as_mut_ptr(), 4, &mut count));
        assert_eq!((ids[0], count), (cards[0], 1));
        ok(ponko_ctx_ui_set_parent(ctx, S, cards[1], table));
        ids = [PONKO_UI_NONE; 4];
        ok(ponko_ctx_ui_children(ctx, S, table, ids.as_mut_ptr(), 1, &mut count));
        assert_eq!((ids[0], ids[1], count), (cards[0], PONKO_UI_NONE, 2));
        ok(ponko_ctx_ui_children(ctx, S, hand, null_mut(), 0, &mut count));
        assert_eq!(count, 0);
    });
}

#[test]
fn a_turned_card_is_hovered_where_it_is_drawn() {
    run(|ctx| unsafe {
        let (hand, _) = table(ctx);
        let card = id_of(|o| ponko_ctx_ui_add_button(ctx, S, hand, c"Ace".as_ptr(), &card_size(), o));
        let hovered = || id_of(|o| ponko_ctx_ui_hovered(ctx, S, o));
        frame(ctx, 0.0, AWAY);
        assert_ne!(hovered(), card);
        let r = drawn(ctx, card).rect;
        let left = PonkoVec2 {
            x: r.min.x + 5.0,
            y: center(r).y,
        };
        frame(ctx, 0.1, left);
        assert_eq!(hovered(), card);

        // Upright around its middle: its left end is not there any more.
        ok(ponko_ctx_ui_set_rotation(ctx, S, card, std::f32::consts::FRAC_PI_2));
        let mut angle = 0.0;
        ok(ponko_ctx_ui_rotation(ctx, S, card, &mut angle));
        assert_eq!(angle, std::f32::consts::FRAC_PI_2);
        frame(ctx, 0.1, left);
        assert_eq!(hovered(), hand);
        assert!((drawn(ctx, card).rotation - angle).abs() < 1e-4);
        let turned = center(drawn(ctx, card).rect);
        assert!((turned.x - center(r).x).abs() < 0.01);

        // Around its top left corner it goes to the left of it.
        let corner = PonkoVec2 { x: 0.0, y: 0.0 };
        ok(ponko_ctx_ui_set_pivot(ctx, S, card, corner));
        let mut pivot = PonkoVec2 { x: 9.0, y: 9.0 };
        ok(ponko_ctx_ui_pivot(ctx, S, card, &mut pivot));
        assert_eq!(pivot, corner);
        frame(ctx, 0.5, AWAY);
        assert!((drawn(ctx, card).rect.max.x - r.min.x).abs() < 0.01);
        let nowhere = PonkoVec2 { x: f32::NAN, y: 0.0 };
        assert_eq!(ponko_ctx_ui_set_pivot(ctx, S, card, nowhere), PONKO_INVALID_ARGUMENT);
    });
}

#[test]
fn turns_and_stretches_play_as_tweens() {
    run(|ctx| unsafe {
        let (hand, _) = table(ctx);
        let card = id_of(|o| ponko_ctx_ui_add_image(ctx, S, hand, TEXTURE, &card_size(), o));
        frame(ctx, 0.0, AWAY);
        let linear = ponko_ui_ease(PonkoUiEaseName::PONKO_UI_EASE_LINEAR as u32);
        let mut turn = ponko_ui_tween_defaults(PonkoUiProperty::PONKO_UI_PROPERTY_ROTATION as u32);
        (turn.seconds, turn.ease, turn.to.number) = (0.2, linear, 1.0);
        ok(ponko_ctx_ui_animate(ctx, S, card, &turn));
        frame(ctx, 0.1, AWAY);
        assert!((drawn(ctx, card).rotation - 0.5).abs() < 1e-3);
        (turn.seconds, turn.to.number) = (0.0, 0.0);
        ok(ponko_ctx_ui_animate(ctx, S, card, &turn));
        let mut wide = ponko_ui_tween_defaults(PonkoUiProperty::PONKO_UI_PROPERTY_STRETCH as u32);
        (wide.seconds, wide.ease, wide.to.point) = (0.2, linear, PonkoVec2 { x: 2.0, y: 1.0 });
        ok(ponko_ctx_ui_animate(ctx, S, card, &wide));
        frame(ctx, 0.1, AWAY);
        let r = drawn(ctx, card).rect;
        assert!((r.max.x - r.min.x - 150.0).abs() < 0.1 && (r.max.y - r.min.y - 50.0).abs() < 0.1);
    });
}

#[test]
fn a_fan_is_even_and_the_same_as_in_rust() {
    let mut places = [PonkoUiFanPlace::default(); 5];
    ok(unsafe { ponko_ui_fan(5, 0.08, 900.0, places.as_mut_ptr()) });
    assert_eq!(places[2], PonkoUiFanPlace::default(), "the middle one is upright");
    for (place, (at, turn)) in places.iter().zip(ponko::ui::fan(5, 0.08, 900.0)) {
        assert_eq!((place.offset.x, place.offset.y, place.rotation), (at.x, at.y, turn));
    }
    ok(unsafe { ponko_ui_fan(0, 0.08, 900.0, null_mut()) });
    assert_eq!(unsafe { ponko_ui_fan(1, 0.0, 1.0, null_mut()) }, PONKO_INVALID_ARGUMENT);
}
