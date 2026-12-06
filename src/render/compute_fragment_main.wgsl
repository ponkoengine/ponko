// The fragment entry points of a compute pass on a GPU without compute
// shaders (WebGL2): a full-screen triangle over a scratch copy of the
// target, one fragment per texel, each running the game's `compute` on
// the target as it was. The engine then draws the scratch copy back into
// the target (`compute_copy.wgsl`), so a pass reading what it writes
// sees the old values, as on the compute path.

@vertex
fn ponko_vs_compute_texels(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn ponko_fs_compute_texels(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(state_in));
    // A fragment's position is its texel's center, from the top left.
    let pixel = clamp(vec2<i32>(at.xy), vec2<i32>(0), size - 1);
    var c: Cell;
    c.value = textureLoad(state_in, pixel, 0);
    c.pixel = pixel;
    c.size = size;
    c.uv = (vec2<f32>(pixel) + 0.5) / vec2<f32>(size);
    return compute(c);
}
