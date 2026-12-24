// Fog of war over a picture. The engine's 2D and 3D effects put their own
// `fog_texel(uv)` and `effect` around it. The texture has a texel for each
// cell: red where somebody looks now, green where somebody has looked.

// The texture at `at` (in texels), smooth over two cells: a B-spline of four
// by four texels, near four samples between them.
fn fog_smooth(at: vec2<f32>, size: vec2<f32>) -> vec2<f32> {
    let p = at - 0.5;
    let i = floor(p);
    let f = p - i;
    let g = 1.0 - f;
    let w0 = g * g * g / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let a = w0 + w1;
    let b = 1.0 - a;
    let lo = i - 0.5 + w1 / a;
    let hi = i + 1.5 + w3 / b;
    let last = size - 0.5;
    let near = clamp(lo, vec2<f32>(0.5), last) / size;
    let far = clamp(hi, vec2<f32>(0.5), last) / size;
    return a.y * (a.x * fog_texel(near) + b.x * fog_texel(vec2<f32>(far.x, near.y)))
        + b.y * (a.x * fog_texel(vec2<f32>(near.x, far.y)) + b.x * fog_texel(far));
}

// `axes` and `place.xy` take the world to texels, `place.zw` is how many there
// are, `unseen` is the color where nobody has been and how bright it is where
// nobody looks now, `look` how colorful that is and how soft the edges are.
fn fog_over(color: vec3<f32>, world: vec2<f32>, axes: vec4<f32>, place: vec4<f32>, unseen: vec4<f32>, look: vec4<f32>) -> vec3<f32> {
    let at = axes.xy * world.x + axes.zw * world.y + place.xy;
    let middle = floor(at) + 0.5;
    let known = smoothstep(vec2<f32>(0.15), vec2<f32>(0.85), fog_smooth(middle + (at - middle) * look.y, place.zw));
    let edge = min(at, place.zw - at);
    let on_map = smoothstep(-0.1, 0.0, min(edge.x, edge.y));
    let now = known.x;
    let seen = max(known.x, known.y) * on_map;
    let gray = vec3<f32>(dot(color, vec3<f32>(0.2126, 0.7152, 0.0722)));
    let before = mix(gray, color, look.x) * unseen.w;
    return mix(unseen.rgb, mix(before, color, now), seen);
}
