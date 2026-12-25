// The light inside the water, for the surface seen from below and the
// underwater effect.

// How much more of the sun's light the water sends along a ray toward `dir`
// than back up out of it: it scatters mostly forward, so it glows toward
// the sun (whose light bends down as it enters) and is darkest away from it.
fn water_sun_glow(dir: vec3<f32>) -> f32 {
    let toward = refract(-frame.sun_dir.xyz, vec3<f32>(0.0, 1.0, 0.0), 1.0 / 1.33);
    let g = 0.5;
    let scatter = (1.0 - g * g) / pow(1.0 + g * g + 2.0 * g * dot(dir, toward), 1.5);
    // As a share of what comes straight back.
    return scatter * (1.0 + g) * (1.0 + g) / (1.0 - g);
}

// From inside, the water looks this much brighter than from above, where
// the surface keeps half of its light (and an eye among the dark water has
// nothing bright to compare it with).
const WATER_INSIDE: f32 = 4.0;

// The light the water itself adds along `span` metres of a ray that starts
// `depth` metres under the surface and goes toward `dir`. `scatter` is the
// water's own colour as it looks from above, straight down; daylight dims
// with depth on its way down, so a ray that climbs runs into ever brighter
// water and one that sinks into ever darker.
fn water_glow(scatter: vec3<f32>, absorb: vec3<f32>, depth: f32, dir: vec3<f32>, span: f32) -> vec3<f32> {
    let day = frame.sky.rgb + frame.sun_color.rgb * max(frame.sun_dir.y, 0.0) * 0.3 * water_sun_glow(dir);
    // The sum over the ray of what each metre scatters, dimmed on its way
    // down to it and back to the eye.
    let rate = absorb * (1.0 - dir.y);
    let far = min(rate * span, vec3<f32>(60.0));
    let along = select((1.0 - exp(-far)) / max(rate, vec3<f32>(1e-6)), vec3<f32>(span), far < vec3<f32>(1e-3));
    return scatter * day * exp(-absorb * max(depth, 0.0)) * absorb * along * 2.0 * WATER_INSIDE;
}
