//! Nav grids and flow fields through the C API.
mod common;
use ponko_ffi::*;
use std::mem::MaybeUninit;
use std::ptr::{null, null_mut};

use PonkoFlowStatus::*;
use PonkoStatus::*;

fn v(x: f32, y: f32) -> PonkoVec2 {
    PonkoVec2 { x, y }
}

fn costs(nav: *mut PonkoNavGrid) -> &'static mut [u8] {
    let (mut p, mut len) = (null_mut(), 0);
    assert_eq!(unsafe { ponko_nav_costs(nav, &mut p, &mut len) }, PONKO_OK);
    unsafe { std::slice::from_raw_parts_mut(p, len) }
}

/// The same lookup ponko.hpp's `flow_view::direction_at` does inline.
fn view_direction(view: &PonkoFlowView, p: PonkoVec2) -> PonkoVec2 {
    let cx = ((p.x - view.origin.x) / view.cell_size).floor();
    let cy = ((p.y - view.origin.y) / view.cell_size).floor();
    if view.cells.is_null() || cx < 0.0 || cy < 0.0 || cx >= view.width as f32 || cy >= view.height as f32 {
        return PonkoVec2::default();
    }
    let i = (cy as usize + 1) * view.stride + cx as usize + 1;
    unsafe { *view.directions.add(*view.cells.add(i) as usize) }
}

#[test]
fn fields_lead_around_walls_written_through_the_cost_pointer() {
    let nav = ponko_nav_new(10, 10, 2.0);
    // A wall across row 5 with a gap at x = 9.
    let c = costs(nav);
    assert_eq!(c.len(), 100);
    for x in 0..9 {
        c[5 * 10 + x] = PONKO_NAV_WALL;
    }
    let flow = ponko_flow_new();
    let goal = v(1.0, 19.0);
    unsafe {
        assert_eq!(ponko_flow_compute(flow, nav, &goal, 1), PONKO_OK);
        // Above the wall, everyone heads for the gap on the right.
        assert!(ponko_flow_direction(flow, v(15.0, 7.0)).x > 0.0, "toward the gap");
        assert_eq!(
            ponko_flow_direction(flow, v(1.0, 11.0)),
            v(0.0, 1.0),
            "whoever was pushed on the wall gets off it"
        );
        let mut d = 0.0;
        assert_eq!(ponko_flow_distance(flow, goal, &mut d), PONKO_OK);
        assert_eq!(d, 0.0);
        assert_eq!(ponko_flow_distance(flow, v(1.0, 1.0), &mut d), PONKO_OK);
        assert!(d > 18.0, "longer than the 18 units straight down: {d}");
        ponko_flow_free(flow);
        ponko_nav_free(nav);
    }
}

#[test]
fn views_match_the_direction_function_everywhere() {
    let nav = ponko_nav_new(16, 9, 4.0);
    unsafe { assert_eq!(ponko_nav_set_origin(nav, v(-32.0, 10.0)), PONKO_OK) };
    let c = costs(nav);
    for (i, cost) in c.iter_mut().enumerate() {
        *cost = match i % 7 {
            0 => PONKO_NAV_WALL,
            1 => 5,
            _ => 1,
        };
    }
    let flow = ponko_flow_new();
    let goals = [v(-30.0, 12.0), v(30.0, 44.0)];
    unsafe { assert_eq!(ponko_flow_compute(flow, nav, goals.as_ptr(), 2), PONKO_OK) };
    let mut view = MaybeUninit::uninit();
    unsafe { assert_eq!(ponko_flow_view(flow, view.as_mut_ptr()), PONKO_OK) };
    let view = unsafe { view.assume_init() };
    assert_eq!((view.width, view.height, view.cell_size), (16, 9, 4.0));
    let mut moving = 0;
    for y in -2..40 {
        for x in -12..40 {
            let p = v(-32.0 + x as f32 * 2.0 + 0.5, 10.0 + y as f32 * 1.0 + 0.25);
            let d = unsafe { ponko_flow_direction(flow, p) };
            assert_eq!(view_direction(&view, p), d, "at {p:?}");
            moving += (d != PonkoVec2::default()) as usize;
        }
    }
    assert!(moving > 100, "most points have somewhere to go: {moving}");
    unsafe {
        ponko_flow_free(flow);
        ponko_nav_free(nav);
    }
}

#[test]
fn unreachable_points_report_not_found() {
    let nav = ponko_nav_new(4, 1, 1.0);
    costs(nav)[1] = PONKO_NAV_WALL;
    let flow = ponko_flow_new();
    let goal = v(3.5, 0.5);
    let mut d = 7.0;
    unsafe {
        // As near as possible, and it says so.
        assert_eq!(ponko_flow_compute(flow, nav, &goal, 1), PONKO_OK);
        assert_eq!(ponko_flow_status(flow, v(0.5, 0.5)), PONKO_FLOW_AS_NEAR_AS_POSSIBLE);
        assert_eq!(ponko_flow_status(flow, v(2.5, 0.5)), PONKO_FLOW_MOVING);
        assert_eq!(ponko_flow_status(flow, v(3.5, 0.5)), PONKO_FLOW_ARRIVED);
        assert_eq!(ponko_flow_status(flow, v(9.5, 0.5)), PONKO_FLOW_NO_WAY);
        assert_eq!(ponko_flow_compute_exact(flow, nav, &goal, 1), PONKO_OK);
        assert_eq!(ponko_flow_distance(flow, v(0.5, 0.5), &mut d), PONKO_NOT_FOUND);
        assert_eq!(d, 7.0, "untouched");
        // No goals at all: nothing is reachable.
        assert_eq!(ponko_flow_compute(flow, nav, null(), 0), PONKO_OK);
        assert_eq!(ponko_flow_distance(flow, v(3.5, 0.5), &mut d), PONKO_NOT_FOUND);
        ponko_flow_free(flow);
        ponko_nav_free(nav);
    }
}

#[test]
fn bad_arguments_are_rejected() {
    assert!(ponko_nav_new(0, 4, 1.0).is_null());
    assert!(ponko_nav_new(4, 4, -1.0).is_null());
    assert!(ponko_nav_new(4, 4, f32::NAN).is_null());
    assert!(ponko_nav_new(1 << 15, 1 << 14, 1.0).is_null(), "more than 2^28 cells");
    let nav = ponko_nav_new(4, 4, 1.0);
    let flow = ponko_flow_new();
    let mut d = 0.0;
    unsafe {
        assert_eq!(ponko_flow_compute(flow, nav, null(), 3), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_flow_compute(null_mut(), nav, null(), 0), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_flow_compute(flow, null(), null(), 0), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_nav_costs(nav, null_mut(), null_mut()), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_flow_view(null(), null_mut()), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_flow_distance(null(), v(0.0, 0.0), &mut d), PONKO_INVALID_ARGUMENT);
        ponko_flow_free(flow);
        ponko_nav_free(nav);
    }
}

#[test]
#[cfg(feature = "physics")]
fn the_grid_of_a_level_has_its_walls() {
    common::run_ctx(|ctx| unsafe {
        let w = ponko_ctx_world(ctx);
        let (mut place, mut body, mut shape) = (0, 0, 0);
        assert_eq!(ponko_transform_component(w, &mut place), PONKO_OK);
        assert_eq!(ponko_rigid_body_component(w, &mut body), PONKO_OK);
        assert_eq!(ponko_collider_component(w, &mut shape), PONKO_OK);
        let at = PonkoTransform2D {
            position: v(100.0, 60.0),
            ..Default::default()
        };
        let fixed = ponko_rigid_body(PonkoBodyKind::PONKO_BODY_FIXED as u32);
        let wall = ponko_collider_rect(v(16.0, 120.0));
        let parts = [value(place, &at), value(body, &fixed), value(shape, &wall)];
        assert_eq!(ponko_spawn(w, parts.as_ptr(), 3, &mut 0), PONKO_OK);
        let area = PonkoRect {
            min: v(0.0, 0.0),
            max: v(200.0, 164.0),
        };
        let mut nav = null_mut();
        assert_eq!(ponko_ctx_bake_nav_grid(ctx, area, 8.0, 5.0, &mut nav), PONKO_OK);
        let (mut width, mut height) = (0, 0);
        assert_eq!(ponko_nav_size(nav, &mut width, &mut height), PONKO_OK);
        assert_eq!((width, height), (25, 21));
        let (mut costs, mut len) = (null_mut(), 0);
        assert_eq!(ponko_nav_costs(nav, &mut costs, &mut len), PONKO_OK);
        let cost = |x: usize, y: usize| *costs.add(y * 25 + x);
        assert_eq!((cost(12, 7), cost(6, 7), cost(12, 19)), (PONKO_NAV_WALL, 1, 1));
        ponko_nav_free(nav);

        for (area, cell, radius) in [
            (PonkoRect::default(), 8.0, 5.0),
            (area, 0.0, 5.0),
            (area, 1e-6, 5.0),
            (area, 8.0, -1.0),
        ] {
            let mut none = null_mut();
            assert_eq!(
                ponko_ctx_bake_nav_grid(ctx, area, cell, radius, &mut none),
                PONKO_INVALID_ARGUMENT
            );
            assert!(none.is_null());
        }
    });
}

#[cfg(feature = "physics")]
fn value<T>(component: u32, v: &T) -> PonkoValue {
    PonkoValue {
        component,
        data: (v as *const T).cast(),
        size: size_of::<T>(),
    }
}
