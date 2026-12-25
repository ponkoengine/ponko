// A frame on its way into a clip: shown in the window as it is (`fs_same`)
// and shrunk to the clip's size (`fs_mean`, `fs_pick`). The images are sRGB,
// so everything here is in linear light.

@group(0) @binding(0) var frame: texture_2d<f32>;

struct Full {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    // One triangle covering the target.
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Full(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment
fn fs_same(in: Full) -> @location(0) vec4<f32> {
    return textureLoad(frame, vec2<i32>(in.at.xy), 0);
}

// The mean of the part of the frame that is under the pixel, each of the
// frame's pixels counting for as much of it as is.
@fragment
fn fs_mean(in: Full) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(frame));
    let part = vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y)) * size;
    let from_ = (in.uv * size) - part * 0.5;
    let to = from_ + part;
    let last = vec2<i32>(size) - 1;
    var sum = vec3<f32>(0.0);
    var all = 0.0;
    for (var y = floor(from_.y + 0.001); y < to.y - 0.001; y += 1.0) {
        let high = min(to.y, y + 1.0) - max(from_.y, y);
        for (var x = floor(from_.x + 0.001); x < to.x - 0.001; x += 1.0) {
            let much = high * (min(to.x, x + 1.0) - max(from_.x, x));
            sum += textureLoad(frame, clamp(vec2<i32>(vec2<f32>(x, y)), vec2<i32>(0), last), 0).rgb * much;
            all += much;
        }
    }
    return vec4<f32>(sum / max(all, 1e-6), 1.0);
}

// One of them, unchanged: pixel art keeps its colors.
@fragment
fn fs_pick(in: Full) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(frame));
    return vec4<f32>(textureLoad(frame, vec2<i32>(in.uv * size), 0).rgb, 1.0);
}
