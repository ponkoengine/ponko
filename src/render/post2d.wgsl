// The ready-made looks of 2D games (`Post2D`), after `post2d_prelude.wgsl`:
// bloom's chain of smaller pictures, and the last pass, which writes the
// window. There `material_texture0` is the glow and `material_texture1` the
// color table, both with a clamping sampler.

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// ---- bloom

// `picture` of the pass at `uv`, never from another camera's part.
fn part_color(uv: vec2<f32>) -> vec3<f32> {
    let half_texel = 0.5 / vec2<f32>(textureDimensions(screen_picture));
    let lo = material.part.xy + half_texel;
    let hi = material.part.xy + material.part.zw - half_texel;
    return textureSampleLevel(screen_picture, screen_sampler, clamp(uv, lo, hi), 0.0).rgb;
}

// 13 taps, as five overlapping 2x2 boxes: small lights don't flicker as they
// move over the pixels.
fn smaller(uv: vec2<f32>) -> vec3<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(screen_picture));
    var middle = part_color(uv + t * vec2<f32>(-1.0, -1.0));
    middle += part_color(uv + t * vec2<f32>(1.0, -1.0));
    middle += part_color(uv + t * vec2<f32>(-1.0, 1.0));
    middle += part_color(uv + t * vec2<f32>(1.0, 1.0));
    var sides = part_color(uv + t * vec2<f32>(-2.0, 0.0));
    sides += part_color(uv + t * vec2<f32>(2.0, 0.0));
    sides += part_color(uv + t * vec2<f32>(0.0, -2.0));
    sides += part_color(uv + t * vec2<f32>(0.0, 2.0));
    var corners = part_color(uv + t * vec2<f32>(-2.0, -2.0));
    corners += part_color(uv + t * vec2<f32>(2.0, -2.0));
    corners += part_color(uv + t * vec2<f32>(-2.0, 2.0));
    corners += part_color(uv + t * vec2<f32>(2.0, 2.0));
    return middle * 0.125 + sides * 0.0625 + corners * 0.03125 + part_color(uv) * 0.125;
}

fn part_uv(uv: vec2<f32>) -> vec2<f32> {
    return material.part.xy + uv * material.part.zw;
}

// The bright part of the picture, at half its size.
@fragment
fn fs_bright(in: PonkoFull) -> @location(0) vec4<f32> {
    let c = max(smaller(part_uv(in.uv)), vec3<f32>(0.0));
    let threshold = material.tube.x;
    let knee = max(threshold * 0.5, 1e-4);
    let brightness = max(c.r, max(c.g, c.b));
    var soft = clamp(brightness - threshold + knee, 0.0, 2.0 * knee);
    soft = soft * soft / (4.0 * knee);
    return vec4<f32>(c * max(soft, brightness - threshold) / max(brightness, 1e-4), 1.0);
}

@fragment
fn fs_smaller(in: PonkoFull) -> @location(0) vec4<f32> {
    return vec4<f32>(smaller(part_uv(in.uv)), 1.0);
}

// A 3x3 tent, mixed into the next larger picture by the pass's blending.
@fragment
fn fs_larger(in: PonkoFull) -> @location(0) vec4<f32> {
    let uv = part_uv(in.uv);
    let t = 1.0 / vec2<f32>(textureDimensions(screen_picture));
    var sum = part_color(uv) * 4.0;
    sum += part_color(uv + t * vec2<f32>(-1.0, 0.0)) * 2.0;
    sum += part_color(uv + t * vec2<f32>(1.0, 0.0)) * 2.0;
    sum += part_color(uv + t * vec2<f32>(0.0, -1.0)) * 2.0;
    sum += part_color(uv + t * vec2<f32>(0.0, 1.0)) * 2.0;
    sum += part_color(uv + t * vec2<f32>(-1.0, -1.0));
    sum += part_color(uv + t * vec2<f32>(1.0, -1.0));
    sum += part_color(uv + t * vec2<f32>(-1.0, 1.0));
    sum += part_color(uv + t * vec2<f32>(1.0, 1.0));
    return vec4<f32>(sum / 16.0, 1.0);
}

// ---- the last pass

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

// As the 3D frame's (`post.wgsl`): read with sRGB coordinates, linear color
// out, so a neutral table changes nothing.
fn color_table(c: vec3<f32>, n: f32) -> vec3<f32> {
    let s = clamp(to_srgb(c), vec3<f32>(0.0), vec3<f32>(1.0)) * (n - 1.0);
    let blue = floor(s.b);
    let next = min(blue + 1.0, n - 1.0);
    let size = vec2<f32>(n * n, n);
    let a = material_sample1((vec2<f32>(blue * n + s.r, s.g) + 0.5) / size).rgb;
    let b = material_sample1((vec2<f32>(next * n + s.r, s.g) + 0.5) / size).rgb;
    return mix(a, b, s.b - blue);
}

fn glowing(uv: vec2<f32>) -> vec4<f32> {
    var c = screen_color(uv);
    if material.look.x > 0.0 {
        let half_pixel = 0.5 * material.pixels.zw;
        let at = part_uv(clamp(uv, half_pixel, 1.0 - half_pixel));
        c = vec4<f32>(c.rgb + material_sample0(at).rgb * material.look.x * 2.0, c.a);
    }
    return c;
}

// The picture on a tube bent by `curve`: straight in the middle, pulled in
// toward the corners.
fn bent(uv: vec2<f32>, curve: f32) -> vec2<f32> {
    let p = uv * 2.0 - 1.0;
    // As far in pixels along both axes, whatever the window's shape.
    let size = material.pixels.xy;
    let by = curve * min(size.x, size.y) / size;
    return (p + p * p.yx * p.yx * by) * 0.5 + 0.5;
}

@fragment
fn fs_last(in: PonkoFull) -> @location(0) vec4<f32> {
    let lines = material.tube.y;
    let tube = lines > 0.0;
    var uv = in.uv;
    var glass = 1.0;
    if tube {
        uv = bent(in.uv, material.tube.w);
        // Black past the glass, its edge a pixel or two soft.
        let past = (abs(uv - 0.5) - 0.5) * material.pixels.xy;
        glass = 1.0 - smoothstep(-1.0, 1.0, max(past.x, past.y) + 1.0) * f32(material.tube.w > 0.0);
    }
    var out = glowing(uv);
    if tube && material.lens.x > 0.0 {
        // Red and blue land beside green, more so away from the middle.
        let height = material.pixels.y / 240.0;
        let shift = (uv - 0.5) * 2.0 * material.lens.x * height * material.pixels.zw;
        out.r = glowing(uv + shift).r;
        out.b = glowing(uv - shift).b;
    }
    var c = max(out.rgb, vec3<f32>(0.0));
    c = max(mix(vec3<f32>(luma(c)), c, material.look.z), vec3<f32>(0.0));
    if material.look.w > 0.0 {
        c = color_table(c, material.look.w);
    }
    if tube {
        // Lines too thin for the window's pixels would beat against them.
        let shown = min(lines, floor(material.pixels.y / 3.0));
        let wave = 0.5 + 0.5 * cos(6.2831853 * uv.y * shown);
        // A bright line is a wide one: it fills more of the gap.
        let dark = material.tube.z * (1.0 - 0.5 * clamp(luma(c), 0.0, 1.0));
        c *= (1.0 - dark * wave) * (1.0 + material.tube.z * 0.35) * glass;
    }
    let from_center = (in.uv - 0.5) * 2.0;
    c *= 1.0 - material.look.y * smoothstep(0.2, 1.8, dot(from_center, from_center));
    return vec4<f32>(c, out.a);
}
