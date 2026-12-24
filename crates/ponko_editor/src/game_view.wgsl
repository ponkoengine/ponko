struct Look {
    corner: vec2f,
    size: vec2f,
    light: f32,
    round: f32,
    taps: f32,
}

@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smoothly: sampler;

// One triangle over the whole window; what is drawn of it is cut out.
@vertex
fn corner(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn pixel(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = at.xy - look.corner;
    let n = i32(look.taps);
    var sum = vec3f(0.0);
    for (var y = 0; y < n; y++) {
        for (var x = 0; x < n; x++) {
            let offset = (vec2f(f32(x), f32(y)) + 0.5) / look.taps - 0.5;
            sum += textureSampleLevel(picture, smoothly, (p + offset) / look.size, 0.0).rgb;
        }
    }
    // How far outside the rounded corners it is.
    let middle = look.size * 0.5;
    let q = abs(p - middle) - middle + look.round;
    let out = length(max(q, vec2f(0.0))) - look.round;
    let covers = select(1.0, clamp(0.5 - out, 0.0, 1.0), look.round > 0.0);
    return vec4f(sum / (look.taps * look.taps) * look.light * covers, covers);
}
