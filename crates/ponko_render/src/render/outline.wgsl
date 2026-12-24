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
    return textureLoad(scene_depth_texture, at, sample);
}

// Whether the surface at `at` wants no lines (`MaterialDesc::outlined`):
// its alpha is a little above 1 (see `opaque_color`). At its border, where
// it shares a pixel with an empty background, only one beside it says so.
fn outline_left_out(at: vec2<i32>) -> bool {
    let last = vec2<i32>(textureDimensions(scene_color_texture)) - 1;
    let here = textureLoad(scene_color_texture, clamp(at, vec2<i32>(0), last), 0).a;
    if here >= 0.999 {
        return here > 1.01;
    }
    for (var i = 0; i < 9; i++) {
        let beside = vec2<i32>(i % 3 - 1, i / 3 - 1);
        if textureLoad(scene_color_texture, clamp(at + beside, vec2<i32>(0), last), 0).a > 1.01 {
            return true;
        }
    }
    return false;
}

// The angle between the way from depth `za` to `z` and on to `zb`, each `run`
// pixels long.
fn outline_bend(za: f32, z: f32, zb: f32, run: f32) -> f32 {
    let a = outline_place(za);
    let b = outline_place(zb);
    let c = outline_place(z);
    let there = atan2(c.x - a.x, min(a.y, c.y) * run);
    let on = atan2(b.x - c.x, min(b.y, c.y) * run);
    let bend = abs(on - there);
    // A cliff on one side only: not a fold, but the end of what is in front.
    if bend > 0.35 && max(abs(there), abs(on)) > 1.48 {
        return 3.1416;
    }
    return bend;
}

// Whether there is nothing to draw at `at`, from one sample a little farther
// out than a line reaches: most of a picture, which spares it the rest.
fn outline_flat(at: vec2<i32>, reach: i32, z: f32) -> bool {
    let last = vec2<i32>(textureDimensions(scene_depth_texture)) - 1;
    var most = 0.0;
    for (var i = 0; i < 4; i++) {
        let way = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1), vec2<i32>(1, -1))[i] * reach;
        let za = outline_depth(clamp(at - way, vec2<i32>(0), last), 0);
        let zb = outline_depth(clamp(at + way, vec2<i32>(0), last), 0);
        most = max(most, outline_bend(za, z, zb, length(vec2<f32>(way))));
    }
    return most < frame.outline[1].x * 0.7;
}

// How much of a line `at` gets along one direction, from the neighbours
// `reach` pixels away on both sides; y: the depth of the surface it belongs
// to, the nearest of the three.
fn outline_along(at: vec2<i32>, way: vec2<i32>, reach: f32, z: f32, sample: i32) -> vec2<f32> {
    let step = vec2<i32>(round(vec2<f32>(way) * reach));
    // Past the picture's border nothing is known.
    let size = vec2<i32>(textureDimensions(scene_depth_texture));
    if any(min(at - step, at + step) < vec2<i32>(0)) || any(max(at - step, at + step) >= size) {
        return vec2<f32>(0.0);
    }
    let za = outline_depth(at - step, sample);
    let zb = outline_depth(at + step, sample);
    let bend = outline_bend(za, z, zb, length(vec2<f32>(step)));
    let edge = frame.outline[1].x;
    let strength = smoothstep(edge, edge * 1.35, bend);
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
    if outline_flat(at, i32(ceil(reach)) + 1, outline_depth(at, 0)) {
        discard;
    }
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
    // Dark ink stays darker than what it is drawn on, at night too; a light
    // color is as it was chosen.
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    let ink = frame.outline[0].rgb;
    let brightness = dot(ink, luma);
    let under = dot(textureLoad(scene_color_texture, at, 0).rgb, luma);
    let darker = min(1.0, 0.3 * under / max(brightness, 1e-4));
    let color = fog_along(ink * mix(darker, 1.0, smoothstep(0.1, 0.3, brightness)), h.xyz / h.w, true);
    return vec4<f32>(color * drawn, drawn);
}
