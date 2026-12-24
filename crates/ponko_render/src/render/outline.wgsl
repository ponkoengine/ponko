// Lines round things and along their edges (`Post::outline`), drawn over the
// solid part of the frame before anything see-through, so glass, water and
// smoke cover them as they cover the things themselves.
//
// The depth image says where they go. Walking across a flat surface, depth
// changes evenly; at an edge it doesn't. So at each pixel the way to one
// neighbour and the way to the one opposite are taken as two short segments
// of the surface, and the angle between them is the angle of the edge: about
// 90 degrees and more where something ends in front of something farther,
// the real angle where two walls meet, and none on a flat floor, however
// slanted it is seen.

@vertex
fn vs_outline(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

// 1 / distance from the camera for a depth, or 0 for an orthographic camera.
fn outline_inverse(z: f32) -> f32 {
    return frame.inv_view_proj[2].w * z + frame.inv_view_proj[3].w;
}

// x: how far away the surface is along the camera's view; y: how wide a
// pixel is there.
fn outline_place(z: f32) -> vec2<f32> {
    let across = length(frame.inv_view_proj[0].xyz) * 2.0 * frame.screen.z;
    if abs(frame.inv_view_proj[2].w) < 1e-12 {
        return vec2<f32>(-z * length(frame.inv_view_proj[2].xyz), across);
    }
    let away = 1.0 / max(outline_inverse(z), 1e-9);
    return vec2<f32>(away, across * away);
}

fn outline_depth(at: vec2<i32>, sample: i32) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth_texture));
    return textureLoad(scene_depth_texture, clamp(at, vec2<i32>(0), size - 1), sample);
}

// Whether the surface at `at` wants no lines (`MaterialDesc::outlined`):
// its alpha is a little above 1 (see `opaque_color`).
fn outline_left_out(at: vec2<i32>) -> bool {
    let size = vec2<i32>(textureDimensions(scene_color_texture));
    return textureLoad(scene_color_texture, clamp(at, vec2<i32>(0), size - 1), 0).a > 1.01;
}

// How much of a line `at` gets along one direction, from the neighbours
// `reach` pixels away on both sides; y: the depth of the surface it belongs
// to, the nearest of the three.
fn outline_along(at: vec2<i32>, way: vec2<i32>, reach: f32, z: f32, sample: i32) -> vec2<f32> {
    let step = vec2<i32>(round(vec2<f32>(way) * reach));
    let za = outline_depth(at - step, sample);
    let zb = outline_depth(at + step, sample);
    let a = outline_place(za);
    let b = outline_place(zb);
    let c = outline_place(z);
    let run = length(vec2<f32>(step));
    let there = atan2(c.x - a.x, min(a.y, c.y) * run);
    let on = atan2(b.x - c.x, min(b.y, c.y) * run);
    let edge = frame.outline[1].x;
    let strength = smoothstep(edge, edge * 1.35, abs(on - there));
    if strength <= 0.0 {
        return vec2<f32>(0.0);
    }
    // Reversed depth: the nearest is the greatest.
    var owner = at;
    var nearest = z;
    if za > nearest {
        nearest = za;
        owner = at - step;
    }
    if zb > nearest {
        nearest = zb;
        owner = at + step;
    }
    if outline_left_out(owner) {
        return vec2<f32>(0.0);
    }
    return vec2<f32>(strength, nearest);
}

fn outline_ring(at: vec2<i32>, reach: f32, z: f32, sample: i32) -> vec2<f32> {
    var best = outline_along(at, vec2<i32>(1, 0), reach, z, sample);
    let down = outline_along(at, vec2<i32>(0, 1), reach, z, sample);
    let one = outline_along(at, vec2<i32>(1, 1), reach * 0.7071, z, sample);
    let two = outline_along(at, vec2<i32>(1, -1), reach * 0.7071, z, sample);
    if down.x > best.x { best = down; }
    if one.x > best.x { best = one; }
    if two.x > best.x { best = two; }
    return best;
}

@fragment
fn fs_outline(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    // Half the width on each side; the part of a pixel left over is a
    // fainter ring outside.
    let reach = max(frame.outline[0].w * 0.5, 0.5);
    let whole = floor(reach + 0.001);
    let rest = reach - whole;
    var drawn = 0.0;
    var nearest = 0.0;
    for (var i = 0; i < OUTLINE_SAMPLES; i++) {
        let z = outline_depth(at, i);
        var ring = vec2<f32>(0.0);
        if whole >= 1.0 {
            ring = outline_ring(at, whole, z, i);
        }
        if rest > 0.01 && ring.x < 1.0 {
            let outer = outline_ring(at, whole + 1.0, z, i);
            if outer.x * rest > ring.x {
                ring = vec2<f32>(outer.x * rest, outer.y);
            }
        }
        drawn += ring.x;
        nearest = max(nearest, ring.y);
    }
    drawn /= f32(OUTLINE_SAMPLES);
    if drawn <= 0.0 {
        discard;
    }
    // Far things would be nothing but lines.
    let away = outline_place(nearest).x;
    let far = frame.outline[1].y;
    if far > 0.0 {
        drawn *= 1.0 - smoothstep(far * 0.5, far, away);
    }
    let ndc = vec2<f32>(position.x * frame.screen.z * 2.0 - 1.0, 1.0 - position.y * frame.screen.w * 2.0);
    let h = frame.inv_view_proj * vec4<f32>(ndc, nearest, 1.0);
    let color = fog_along(frame.outline[0].rgb, h.xyz / h.w, true);
    return vec4<f32>(color * drawn, drawn);
}
