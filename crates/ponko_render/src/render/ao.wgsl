// GTAO: horizon search in view-aligned slices and analytic cosine-weighted
// integration (Jimenez et al., Practical Realtime Strategies for Accurate
// Indirect Occlusion, 2016). Positions and normals reconstructed from depth,
// relative to the camera (see `Ao::prepare`): every matrix maps or yields
// positions with the camera at the origin.
struct Settings {
    inverse: mat4x4<f32>,
    projection: mat4x4<f32>,
    previous: mat4x4<f32>,
    temporal: vec4<f32>, // weight, rotation, half resolution, 1 with temporal accumulation
    camera: vec4<f32>, // xyz: the camera, the origin (0, 0, 0)
    params: vec4<f32>, // radius, intensity (0: no AO), slices, steps
    sun: vec4<f32>,    // xyz: toward the sun; w: contact shadow length (0: none)
};
@group(0) @binding(0) var depth: texture_depth_multisampled_2d;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var<uniform> settings: Settings;
@group(0) @binding(3) var history: texture_2d<f32>;
@group(0) @binding(4) var velocity: texture_2d<f32>;
// With screen-space reflections: their cone's spread, at half size, which
// the denoise copies into its alpha for the opaque pass (see ssr.wgsl).
// Without them a stand-in, and the RG8 target drops the alpha.
@group(0) @binding(5) var spread: texture_2d<f32>;
struct Full { @builtin(position) at: vec4<f32> };
@vertex fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    var out: Full;
    out.at = vec4<f32>(vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0, 0.0, 1.0);
    return out;
}
fn coordinate(p: vec2<i32>) -> vec2<i32> {
    return clamp(p, vec2<i32>(0), vec2<i32>(textureDimensions(depth)) - 1);
}
fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    return select(fallback, v / max(length(v), 0.00001), dot(v, v) > 0.00000001);
}
// The unit normal of the plane through steps `a` and `b`, whatever their
// length (see `surface_at`), or `fallback` where either step is empty (a
// neighbour clamped to the pixel itself at the edge of the screen) or the
// two are parallel.
fn plane_normal(a: vec3<f32>, b: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    // The floor is relative to the steps' lengths (the sine of the angle
    // between them under 1e-6): millimetre steps have a cross product of
    // about 1e-6, its square 1e-12, far above what f32 keeps.
    let c = cross(a, b);
    let cc = dot(c, c);
    if cc <= 1e-12 * dot(a, a) * dot(b, b) { return fallback; }
    return c * inverseSqrt(cc);
}
fn z_at(p: vec2<i32>) -> f32 { return textureLoad(depth, coordinate(p), 0); }
// The depth is reverse-Z: 1 at the near plane, 0 at the far plane and the
// sky. Next to the far plane counts as sky too (as far as 1 - 1e-6 did
// with standard depth).
fn is_sky(z: f32) -> bool { return z <= 0.000001; }
// The nearest of a pixel's samples (the greatest reverse-Z depth). Only
// velocity dilation needs all MSAA samples; keep horizon tracing cheap.
fn motion_depth(p: vec2<i32>) -> f32 {
    var z = 0.0;
    for (var sample = 0; sample < i32(textureNumSamples(depth)); sample++) {
        z = max(z, textureLoad(depth, coordinate(p), sample));
    }
    return z;
}
fn position_at_depth(p: vec2<i32>, z: f32) -> vec3<f32> {
    let uv = (vec2<f32>(coordinate(p)) + 0.5) / vec2<f32>(textureDimensions(depth));
    let h = settings.inverse * vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), z, 1.0);
    return h.xyz / h.w;
}
fn position(p: vec2<i32>) -> vec3<f32> { return position_at_depth(p, z_at(p)); }
// How far in front of the camera (clip w) pixel `p` is.
fn view_distance(p: vec2<i32>) -> f32 {
    let uv = (vec2<f32>(coordinate(p)) + 0.5) / vec2<f32>(textureDimensions(depth));
    let h = settings.inverse * vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), z_at(p), 1.0);
    return 1.0 / max(abs(h.w), 1e-20);
}
// How much the distance in front of the camera changes over one pixel at
// `p`, on the side of each axis that changes least (so a silhouette next to
// the pixel doesn't count). Temporal antialiasing moves each frame's pixels
// by a fraction of one: on a surface seen at a grazing angle far away, the
// distance under a pixel changes by this much from frame to frame.
fn distance_slope(p: vec2<i32>) -> f32 {
    let w = view_distance(p);
    let x = min(abs(view_distance(p + vec2<i32>(1, 0)) - w), abs(view_distance(p - vec2<i32>(1, 0)) - w));
    let y = min(abs(view_distance(p + vec2<i32>(0, 1)) - w), abs(view_distance(p - vec2<i32>(0, 1)) - w));
    return max(x, y);
}
// The surface at pixel `p` (at `center`): its normal, facing the camera
// (`view`), from the less discontinuous neighbour on either side of each
// axis, and how far apart neighbouring pixels lie on it (the larger axis).
struct Surface { normal: vec3<f32>, footprint: f32 };
fn surface_at(p: vec2<i32>, center: vec3<f32>, view: vec3<f32>) -> Surface {
    let left = center - position(p - vec2<i32>(1, 0));
    let right = position(p + vec2<i32>(1, 0)) - center;
    let up = center - position(p - vec2<i32>(0, 1));
    let down = position(p + vec2<i32>(0, 1)) - center;
    // On the screen's edge the neighbour beyond it is the pixel itself (an
    // empty step): the step on the other side is the only one there is.
    let last = vec2<i32>(textureDimensions(depth)) - 1;
    let dx = select(left, right, p.x <= 0 || (p.x < last.x && dot(right, right) < dot(left, left)));
    let dy = select(up, down, p.y <= 0 || (p.y < last.y && dot(down, down) < dot(up, up)));
    // No absolute floor: at full resolution next to the camera, neighbouring
    // pixels lie a millimetre or less apart and the cross product of the two
    // steps fell under `safe_normalize`'s floor, which turned every nearby
    // surface toward the camera and read open ground as occluded.
    let normal = plane_normal(dx, dy, view);
    return Surface(normal * select(-1.0, 1.0, dot(normal, view) >= 0.0), sqrt(max(dot(dx, dx), dot(dy, dy))));
}
// Steps of the march toward the sun for contact shadows.
const CONTACT_STEPS: i32 = 12;

// 1 where something on screen blocks the sun within `settings.sun.w` of
// `center` (pixel `p`), else 0: a march toward the sun, each step tested
// against the depth there. Only what's in front of a step by no more than
// the march length counts, so a wall far behind doesn't shade a point.
fn contact_shadow(p: vec2<i32>, center: vec3<f32>) -> f32 {
    let length = settings.sun.w;
    let size = vec2<f32>(textureDimensions(depth));
    let eye = distance(center, settings.camera.xyz);
    // The depth buffer's precision falls with distance: so does trust.
    let bias = 0.02 + eye * 0.002;
    let jitter = fract(52.9829189 * fract(dot(vec2<f32>(p), vec2<f32>(0.06711056, 0.00583715))));
    for (var i = 0; i < CONTACT_STEPS; i++) {
        let at = center + settings.sun.xyz * length * (f32(i) + jitter + 0.5) / f32(CONTACT_STEPS);
        let clip = settings.projection * vec4<f32>(at, 1.0);
        if clip.w <= 0.0 { break; }
        let uv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
        if any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) { break; }
        let q = vec2<i32>(uv * size);
        if is_sky(z_at(q)) { continue; }
        let gap = distance(at, settings.camera.xyz) - distance(position(q), settings.camera.xyz);
        if gap > bias && gap < length {
            return 1.0;
        }
    }
    return 0.0;
}

// A 4x4 ordered (Bayer) pattern of sixteenths, one per traced pixel: it
// offsets each pixel's slice turn so neighbouring
// pixels sample different turns and the bilateral filter averages them.
// Turning every pixel in lockstep made the whole frame's estimate depend on
// the turn: on grazing ground far away, the open field read darker on some
// of the 8 turns and the occlusion pulsed every 8 frames.
fn interleave(p: vec2<i32>) -> f32 {
    let a = p & vec2<i32>(1);
    let b = (p >> vec2<u32>(1u)) & vec2<i32>(1);
    let coarse = 2 * (b.x ^ b.y) + b.y;
    let fine = 2 * (a.x ^ a.y) + a.y;
    return f32(4 * fine + coarse) / 16.0;
}

@fragment fn fs_ao(in: Full) -> @location(0) vec4<f32> {
    let p = coordinate(vec2<i32>(in.at.xy * select(1.0, 2.0, settings.temporal.z > 0.0)));
    if is_sky(z_at(p)) { return vec4<f32>(0.0); }
    let center = position(p);
    var contact = 0.0;
    if settings.sun.w > 0.0 && settings.temporal.z == 0.0 {
        contact = contact_shadow(p, center);
    }
    if settings.params.y <= 0.0 {
        return vec4<f32>(0.0, contact, 0.0, 1.0);
    }
    let view = normalize(settings.camera.xyz - center);
    let normal = surface_at(p, center, view).normal;
    let radius = settings.params.x;
    // Projection of a world-space radius at this pixel (perspective).
    let clip = settings.projection * vec4<f32>(center, 1.0);
    let pixel_radius = clamp(radius * length(vec3<f32>(settings.projection[0].y, settings.projection[1].y, settings.projection[2].y)) * f32(textureDimensions(depth).y) / max(abs(clip.w), 0.01) * 0.5, 1.0, 256.0);
    var visibility = 0.0;
    // The slices' visibility if nothing occluded them: the estimate is the
    // ratio of the two, so open ground reads as open whichever way a few
    // slices point (dividing by the slice count read grazing ground as
    // occluded on some turns and not on others).
    var open = 0.0;
    // Neighbouring pixels look along other slices and, in a still image, at
    // other distances: the filter averages them, so a few samples a pixel
    // leave no bands beside a wall. At half resolution it reads the four
    // pixels around: a pattern of four.
    let traced_at = vec2<i32>(in.at.xy);
    let still = settings.temporal.w == 0.0;
    var turn = interleave(traced_at);
    if still && settings.temporal.z > 0.0 { turn = floor(turn * 4.0) * 0.25; }
    turn = fract(settings.temporal.y + turn);
    let quad = traced_at & vec2<i32>(1);
    let nearer = select(0.0, f32(quad.x + 2 * quad.y) * 0.25 - 0.375, still);
    for (var slice = 0u; slice < u32(settings.params.z); slice++) {
        let phi = (f32(slice) + 0.5 + turn) * 3.14159265 / settings.params.z;
        let direction = vec2<f32>(cos(phi), sin(phi));
        // The surface's direction along the slice, from the pixel two away;
        // where that one is off the screen, from the pixel two away the
        // other way (the same line through this one).
        let reach = vec2<i32>(round(direction * 2.0));
        let ahead = p + reach;
        let side = select(-1, 1, all(ahead >= vec2<i32>(0)) && all(ahead < vec2<i32>(textureDimensions(depth))));
        let along = (position(p + reach * side) - center) * f32(side);
        let fallback = safe_normalize(cross(view, vec3<f32>(0.0, 1.0, 0.0)), vec3<f32>(1.0, 0.0, 0.0));
        let tangent = safe_normalize(along - view * dot(along, view), fallback);
        let axis = normalize(cross(tangent, view));
        let projected = normal - axis * dot(normal, axis);
        let projected_length = max(length(projected), 0.0001);
        let cos_n = clamp(dot(projected / projected_length, view), -1.0, 1.0);
        let angle_n = acos(cos_n) * sign(dot(projected, tangent));
        var horizons = vec2<f32>(-1.0);
        for (var side = 0u; side < 2u; side++) {
            let sign_side = select(-1.0, 1.0, side == 1u);
            // A local max, not horizons[side]: FXC (D3D) can't write a vector
            // through a dynamic index without unrolling the dynamic loop below.
            var best = -1.0;
            for (var step = 1u; step <= u32(settings.params.w); step++) {
                let offset = direction * sign_side * max(1.0, pixel_radius * pow((f32(step) - nearer) / settings.params.w, 2.0));
                let at = p + vec2<i32>(round(offset));
                if any(at < vec2<i32>(0)) || any(at >= vec2<i32>(textureDimensions(depth))) { continue; }
                let z = z_at(at);
                if is_sky(z) { continue; }
                let delta = position_at_depth(at, z) - center;
                let dist = length(delta);
                if dist < 0.001 || dist > radius { continue; }
                // Fade distant occluders back to the open hemisphere.
                let horizon = dot(delta / dist, view) - 0.02 * radius / max(dist, 0.01);
                let falloff = 1.0 - smoothstep(radius * 0.5, radius, dist);
                best = max(best, mix(-1.0, horizon, falloff));
            }
            if side == 0u { horizons.x = best; } else { horizons.y = best; }
        }
        let h1 = angle_n + clamp(-acos(clamp(horizons.x, -1.0, 1.0)) - angle_n, -1.5707963, 1.5707963);
        let h2 = angle_n + clamp(acos(clamp(horizons.y, -1.0, 1.0)) - angle_n, -1.5707963, 1.5707963);
        visibility += projected_length * 0.25 * (2.0 * cos_n + 2.0 * (h1 + h2) * sin(angle_n) - cos(2.0 * h1 - angle_n) - cos(2.0 * h2 - angle_n));
        open += projected_length * (cos_n + angle_n * sin(angle_n));
    }
    let ao = pow(clamp(visibility / max(open, 0.0001), 0.0, 1.0), settings.params.y);
    return vec4<f32>(1.0 - ao, contact, 0.0, 1.0);
}
// The position the AO image's pixel `q` was traced at (`scale` 2 at half
// resolution, else 1) and in w, 1 where it isn't sky (0 there).
fn traced(q: vec2<i32>) -> vec4<f32> {
    let scale = select(1, 2, settings.temporal.z > 0.0);
    let at = coordinate(q * scale + vec2<i32>(scale / 2));
    let z = z_at(at);
    return vec4<f32>(position_at_depth(at, z), select(1.0, 0.0, is_sky(z)));
}
// `candidate` where `valid` and shorter than `best` (or `best` is unset).
fn shorter(best: vec3<f32>, candidate: vec3<f32>, valid: bool) -> vec3<f32> {
    let better = dot(best, best) == 0.0 || dot(candidate, candidate) < dot(best, best);
    return select(best, candidate, valid && better);
}
// The bilateral weight of the AO image's pixel `q` (traced at `tap`, see
// `traced`) for output pixel `p` at `center`. Neighbours count by their
// distance on screen, by their distance off this pixel's plane, and by
// their distance along it only as far as the pixels themselves lie apart:
// on ground seen at a grazing angle far away, the next pixel up is metres
// along the ground, and weighting by that distance alone left the far
// field unfiltered (and the interleaved turns unaveraged).
fn neighbour_weight(p: vec2<i32>, q: vec2<i32>, scale: i32, tap: vec4<f32>, center: vec3<f32>, surface: Surface, near: f32) -> f32 {
    let at = coordinate(q * scale + vec2<i32>(scale / 2));
    let screen = vec2<f32>(at - p) / f32(scale);
    return exp(-dot(screen, screen) * 0.25) * surface_weight(tap, scale, center, surface, near);
}
// The part of it that is about the surface, not the place on screen.
fn surface_weight(tap: vec4<f32>, scale: i32, center: vec3<f32>, surface: Surface, near: f32) -> f32 {
    if tap.w == 0.0 { return 0.0; }
    let delta = tap.xyz - center;
    let off_plane = dot(delta, surface.normal);
    let along = max(near, f32(scale * scale) * surface.footprint * surface.footprint);
    return exp(-off_plane * off_plane / near - dot(delta, delta) / along);
}
// Half resolution without accumulation: a still image has only this frame to
// average the pattern of four (see `fs_ao`). Each traced pixel and the eight
// around it, weighted 1 2 1 along each axis, count each of the four alike.
// Stretched to full size (`resolve_ao`), that is a filter over the sixteen
// traced pixels around each pixel, for a third of the depth reads.
@fragment fn fs_average(in: Full) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.at.xy);
    let middle = traced(p);
    if middle.w == 0.0 { return vec4<f32>(0.0); }
    let center = middle.xyz;
    let limit = vec2<i32>(textureDimensions(image)) - 1;
    var taps: array<vec4<f32>, 9>;
    for (var i = 0; i < 9; i++) {
        let q = p + vec2<i32>(i % 3, i / 3) - 1;
        // Off the image: no tap.
        if all(q >= vec2<i32>(0)) && all(q <= limit) { taps[i] = traced(q); }
    }
    // The less discontinuous step along each axis, as `surface_at`.
    var dx = vec3<f32>(0.0);
    var dy = vec3<f32>(0.0);
    dx = shorter(dx, center - taps[3].xyz, taps[3].w > 0.0);
    dx = shorter(dx, taps[5].xyz - center, taps[5].w > 0.0);
    dy = shorter(dy, center - taps[1].xyz, taps[1].w > 0.0);
    dy = shorter(dy, taps[7].xyz - center, taps[7].w > 0.0);
    let view = normalize(settings.camera.xyz - center);
    var surface = Surface(view, 0.0);
    if dot(dx, dx) > 0.0 && dot(dy, dy) > 0.0 {
        // Two pixels apart: the footprint of one.
        surface = Surface(plane_normal(dx, dy, view), 0.5 * sqrt(max(dot(dx, dx), dot(dy, dy))));
    }
    let near = max(settings.params.x * settings.params.x * 0.01, 0.000001);
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0; i < 9; i++) {
        let step = vec2<i32>(i % 3, i / 3) - 1;
        let w = f32((2 - abs(step.x)) * (2 - abs(step.y))) * surface_weight(taps[i], 2, center, surface, near);
        // An empty tap weighs nothing, wherever it is read.
        sum += textureLoad(image, clamp(p + step, vec2<i32>(0), limit), 0).r * w;
        total += w;
    }
    return vec4<f32>(sum / max(total, 0.00001), 0.0, 0.0, 1.0);
}
// Blue 1 marks screen-space reflections in the target's second level, alpha
// is their cone's spread (an RG8 target drops both; see ssr.rs).
struct Resolved { @location(0) color: vec4<f32>, @location(1) history: vec4<f32> };
fn resolve_ao(in: Full) -> Resolved {
    let p = vec2<i32>(in.at.xy);
    if is_sky(z_at(p)) { return Resolved(vec4<f32>(0.0, 0.0, 1.0, 0.0), vec4<f32>(0.0)); }
    let center = position(p);
    let view = normalize(settings.camera.xyz - center);
    let near = max(settings.params.x * settings.params.x * 0.01, 0.000001);
    var sum = vec2<f32>(0.0);
    var total = 0.0;
    if settings.temporal.z > 0.0 {
        // Half resolution: the four traced pixels around `p`, two pixels
        // apart, which also give the surface (no more depth reads).
        // On the first and last row and column the four stay inside the
        // image (no pair collapses into one pixel, which left no step to
        // rebuild the surface from); the weights follow their real places.
        let limit = vec2<i32>(textureDimensions(image)) - 1;
        let base = clamp(vec2<i32>(floor((vec2<f32>(p) + 0.5) / 2.0 - 0.5)), vec2<i32>(0), max(limit - 1, vec2<i32>(0)));
        let q00 = clamp(base, vec2<i32>(0), limit);
        let q10 = clamp(base + vec2<i32>(1, 0), vec2<i32>(0), limit);
        let q01 = clamp(base + vec2<i32>(0, 1), vec2<i32>(0), limit);
        let q11 = clamp(base + vec2<i32>(1, 1), vec2<i32>(0), limit);
        let t00 = traced(q00);
        let t10 = traced(q10);
        let t01 = traced(q01);
        let t11 = traced(q11);
        // The less discontinuous open pair along each axis, as surface_at.
        var dx = vec3<f32>(0.0);
        var dy = vec3<f32>(0.0);
        dx = shorter(dx, t10.xyz - t00.xyz, t00.w * t10.w > 0.0);
        dx = shorter(dx, t11.xyz - t01.xyz, t01.w * t11.w > 0.0);
        dy = shorter(dy, t01.xyz - t00.xyz, t00.w * t01.w > 0.0);
        dy = shorter(dy, t11.xyz - t10.xyz, t10.w * t11.w > 0.0);
        var surface = Surface(view, 0.0);
        if dot(dx, dx) > 0.0 && dot(dy, dy) > 0.0 {
            let normal = plane_normal(dx, dy, view);
            // Two pixels apart: the footprint of one.
            surface = Surface(normal * select(-1.0, 1.0, dot(normal, view) >= 0.0), 0.5 * sqrt(max(dot(dx, dx), dot(dy, dy))));
        }
        var w = vec4<f32>(0.0);
        if settings.temporal.w == 0.0 {
            // A still image: `fs_average` has evened out the pattern of four
            // already, and between its pixels the image runs straight.
            let middle = (vec2<f32>(p) + 0.5) / 2.0 - 0.5;
            let far = clamp(middle - vec2<f32>(base), vec2<f32>(0.0), vec2<f32>(1.0));
            // Not quite 0 for the farther ones: where the nearest pixels are
            // of another surface, they are all there is.
            let x = max(vec2<f32>(1.0 - far.x, far.x), vec2<f32>(0.001));
            let y = max(vec2<f32>(1.0 - far.y, far.y), vec2<f32>(0.001));
            w = vec4<f32>(x.x * y.x, x.y * y.x, x.x * y.y, x.y * y.y) * vec4<f32>(
                surface_weight(t00, 2, center, surface, near),
                surface_weight(t10, 2, center, surface, near),
                surface_weight(t01, 2, center, surface, near),
                surface_weight(t11, 2, center, surface, near),
            );
        } else {
            w = vec4<f32>(
                neighbour_weight(p, q00, 2, t00, center, surface, near),
                neighbour_weight(p, q10, 2, t10, center, surface, near),
                neighbour_weight(p, q01, 2, t01, center, surface, near),
                neighbour_weight(p, q11, 2, t11, center, surface, near),
            );
        }
        sum = textureLoad(image, q00, 0).rg * w.x + textureLoad(image, q10, 0).rg * w.y
            + textureLoad(image, q01, 0).rg * w.z + textureLoad(image, q11, 0).rg * w.w;
        total = w.x + w.y + w.z + w.w;
    } else {
        let surface = surface_at(p, center, view);
        let size = vec2<i32>(textureDimensions(image));
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                let q = p + vec2<i32>(x, y);
                // Off the screen: no tap (a clamped one would count the
                // edge pixel again, as if it lay closer).
                if any(q < vec2<i32>(0)) || any(q >= size) { continue; }
                let w = neighbour_weight(p, q, 1, traced(q), center, surface, near);
                sum += textureLoad(image, q, 0).rg * w;
                total += w;
            }
        }
    }
    var value = sum / max(total, 0.00001);
    // Half-resolution tracing never softens the contact-shadow channel.
    if settings.temporal.z > 0.0 && settings.sun.w > 0.0 { value.y = contact_shadow(p, center); }
    if settings.temporal.x > 0.0 {
        let clip = settings.previous * vec4<f32>(center, 1.0);
        var nearest = p;
        var nearest_z = motion_depth(p);
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let q = coordinate(p + vec2<i32>(x,y));
                let z = motion_depth(q);
                if z > nearest_z { nearest_z = z; nearest = q; }
            }
        }
        let near_clip = settings.previous * vec4<f32>(position_at_depth(nearest, nearest_z), 1.0);
        let near_uv = near_clip.xy / near_clip.w * vec2<f32>(0.5, -0.5) + 0.5;
        let size = vec2<f32>(textureDimensions(depth));
        let camera_motion = near_uv - (vec2<f32>(nearest) + 0.5) / size;
        let uv = (vec2<f32>(p) + 0.5) / size + camera_motion + textureLoad(velocity, nearest, 0).xy;
        if near_clip.w > 0.0 && clip.w > 0.0 && all(uv >= vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)) {
            let old = textureLoad(history, vec2<i32>(uv * vec2<f32>(textureDimensions(history))), 0);
            // The previous frame stored its distance along the view (clip w,
            // linear, unlike the reverse-Z depth); reject newly exposed
            // surfaces and sky. The allowance grows with the surface's
            // slope across a pixel, or the jitter of temporal antialiasing
            // rejects the history of distant, grazing ground every frame and
            // the rotating sample pattern shows as a pulse.
            let allowance = max(max(0.001, abs(clip.w) * 0.002), distance_slope(p) * 1.5);
            if old.w > 0.0 && abs(old.z - clip.w) < allowance {
                value.x = mix(value.x, clamp(old.x, value.x - 0.15, value.x + 0.15), settings.temporal.x);
            }
        }
    }
    let depth_value = (settings.projection * vec4<f32>(center, 1.0)).w;
    let cone = textureLoad(spread, min(p / 2, vec2<i32>(textureDimensions(spread)) - 1), 0).r;
    return Resolved(vec4<f32>(value, 1.0, cone), vec4<f32>(value, depth_value, 1.0));
}

@fragment fn fs_denoise(in: Full) -> Resolved { return resolve_ao(in); }
@fragment fn fs_spatial(in: Full) -> @location(0) vec4<f32> { return resolve_ao(in).color; }
