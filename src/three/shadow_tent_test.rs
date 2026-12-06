//! The tent filters' weights (`ShadowFilter::Tent5` and `Tent7`), as the
//! mesh shader's `ponko_cascade_tent` folds them into bilinear lookups, checked
//! against the analytic tent: each texel's weight is the tent's area over
//! that texel, and a straight shadow edge comes out as the tent's integral.
//! `tent_lookups` is the shader's arithmetic, line for line, in Rust; the
//! GPU tests (`shadow_filter_render_test.rs`) measure what the shader draws.
use super::{ShadowFilter, TENT5_RADIUS, TENT7_RADIUS};

/// The shader's `ponko_tent_below`: the share of a tent `r` texels in radius left
/// of `x`.
fn tent_below(x: f32, r: f32) -> f32 {
    let t = x.clamp(-r, r);
    if t < 0.0 {
        (t + r) * (t + r) / (2.0 * r * r)
    } else {
        1.0 - (r - t) * (r - t) / (2.0 * r * r)
    }
}

/// One axis of the shader's `ponko_cascade_tent` for a point `f` (0 to 1) past
/// the center of texel 0: each lookup's position in texels (from texel 0's
/// center; a bilinear lookup between texels `floor(p)` and `floor(p) + 1`)
/// and weight.
fn tent_lookups(f: f32, pairs: i32) -> Vec<(f32, f32)> {
    let r = pairs as f32 - 0.5;
    (0..pairs)
        .map(|p| {
            let k = (2 * p + 1 - pairs) as f32;
            let lo = tent_below(k - 0.5 - f, r);
            let mid = tent_below(k + 0.5 - f, r);
            let hi = tent_below(k + 1.5 - f, r);
            let w = hi - lo;
            let t = (hi - mid) / w.max(1e-6);
            (k + t, w)
        })
        .collect()
}

/// The weight each texel gets from `lookups`, as bilinear filtering spreads
/// a lookup over the two texels it falls between; texel `k` at index
/// `k + reach`.
fn texel_weights(lookups: &[(f32, f32)], reach: i32) -> Vec<f64> {
    let mut weights = vec![0.0; (2 * reach + 2) as usize];
    for &(at, w) in lookups {
        let k = at.floor();
        let t = f64::from(at - k);
        let i = (k as i32 + reach) as usize;
        weights[i] += f64::from(w) * (1.0 - t);
        weights[i + 1] += f64::from(w) * t;
    }
    weights
}

/// The analytic tent's area over texel `k` (from `k - 0.5` to `k + 0.5`)
/// for a point `f` past texel 0's center: the tent `(r - |x|) / r²`
/// integrated numerically (Simpson's rule, exact for its straight pieces
/// away from the kink, which the fine steps make negligible).
fn analytic_weight(k: i32, f: f64, r: f64) -> f64 {
    let tent = |x: f64| ((r - (x - f).abs()) / (r * r)).max(0.0);
    let (a, b) = (f64::from(k) - 0.5, f64::from(k) + 0.5);
    let n = 2000;
    let h = (b - a) / f64::from(n);
    let mut sum = tent(a) + tent(b);
    for i in 1..n {
        sum += tent(a + h * f64::from(i)) * if i % 2 == 1 { 4.0 } else { 2.0 };
    }
    sum * h / 3.0
}

/// The filters' radii and lookup pairs per axis.
const TENTS: [(ShadowFilter, f32, i32); 2] = [
    (ShadowFilter::Tent5, TENT5_RADIUS, 3),
    (ShadowFilter::Tent7, TENT7_RADIUS, 4),
];

#[test]
fn tent_lookups_weight_each_texel_by_the_tents_area_over_it() {
    for (filter, r, pairs) in TENTS {
        assert_eq!(
            r,
            pairs as f32 - 0.5,
            "{filter:?}'s radius is its pairs' less half a texel"
        );
        // A lookup per pair both ways: 9 for 5x5, 16 for 7x7.
        assert_eq!(pairs * pairs, if filter == ShadowFilter::Tent5 { 9 } else { 16 });
        let reach = pairs - 1;
        for step in 0..=64 {
            let f = step as f32 / 64.0;
            let lookups = tent_lookups(f, pairs);
            for &(at, _) in &lookups {
                assert!(
                    at >= -reach as f32 && at <= (reach + 1) as f32,
                    "{filter:?} at {f}: a lookup at {at} stays within the texels it weighs"
                );
            }
            let weights = texel_weights(&lookups, reach);
            let total: f64 = weights.iter().sum();
            assert!(
                (total - 1.0).abs() < 1e-5,
                "{filter:?} at {f}: the weights add up to 1, {total}"
            );
            for (i, &w) in weights.iter().enumerate() {
                let k = i as i32 - reach;
                let exact = analytic_weight(k, f64::from(f), f64::from(r));
                assert!(
                    (w - exact).abs() < 1e-5,
                    "{filter:?} at {f}: texel {k} weighs {w}, the tent's area over it is {exact}"
                );
            }
            // Nothing of the tent falls outside the texels looked up.
            let outside = analytic_weight(-reach - 1, f64::from(f), f64::from(r))
                + analytic_weight(reach + 2, f64::from(f), f64::from(r));
            assert!(outside < 1e-9, "{filter:?} at {f}: {outside} of the tent left out");
        }
    }
}

#[test]
fn a_tent_filtered_edge_is_as_wide_as_the_tent_makes_it() {
    // A straight edge between texels -1 and 0 (texels 0 and up in shadow),
    // the point swept across it: the light let through is the tent's
    // weight left of the edge, so it falls from 90 % to 10 % over the
    // tent's 10 %-90 % width, 2 (1 - √0.2) r: 2.76 and 3.87 texels. The
    // book's table gives 2.6 and 3.7 (2.56 standard deviations of
    // `r²/6`, the normal approximation): within 7 % of it.
    for (filter, r, pairs) in TENTS {
        let reach = pairs - 1;
        let light = |u: f32| {
            let base = u.floor();
            let weights = texel_weights(&tent_lookups(u - base, pairs), reach);
            weights
                .iter()
                .enumerate()
                .filter(|&(i, _)| (i as i32 - reach) + (base as i32) < 0)
                .map(|(_, w)| w)
                .sum::<f64>()
        };
        let mut start = None;
        let mut end = None;
        let steps = 20000;
        for s in 0..=steps {
            let u = -6.0 + 12.0 * s as f32 / steps as f32;
            let v = light(u);
            if start.is_none() && v < 0.9 {
                start = Some(u);
            }
            if end.is_none() && v < 0.1 {
                end = Some(u);
            }
        }
        let width = end.unwrap() - start.unwrap();
        let exact = 2.0 * (1.0 - 0.2f32.sqrt()) * r;
        assert!(
            (width - exact).abs() < 0.01,
            "{filter:?}: {width} texels, analytically {exact}"
        );
        let normal = 2.56 * (r * r / 6.0).sqrt();
        assert!(
            (width / normal - 1.0).abs() < 0.07,
            "{filter:?}: {width} texels, {normal} by the table's approximation"
        );
        assert!(
            ((light(-0.5) - 0.5).abs()) < 1e-5,
            "{filter:?}: half the light at the edge itself"
        );
    }
}

#[test]
fn the_tents_move_the_lookup_out_by_their_radius() {
    assert_eq!(ShadowFilter::Tent5.normal_offset(), 2.5);
    assert_eq!(ShadowFilter::Tent7.normal_offset(), 3.5);
    // The other filters keep theirs, so their pictures don't change.
    for filter in [
        ShadowFilter::Sharp,
        ShadowFilter::Soft,
        ShadowFilter::Softest,
        ShadowFilter::ContactHardening,
    ] {
        assert_eq!(filter.normal_offset(), 1.5, "{filter:?}");
    }
}
