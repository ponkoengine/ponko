// Draws a compute pass's scratch copy back into its render target, where
// the pass ran as a fragment shader (GPUs without compute shaders:
// WebGL2). A draw into a float render target is what every WebGL2 device
// running the 3D renderer does already; a texture-to-texture copy of float
// texels needs more of the GL driver. One fragment per texel, both the
// same size.

@group(0) @binding(0) var computed: texture_2d<f32>;

@vertex
fn vs_copy(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs_copy(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(computed, vec2<i32>(at.xy), 0);
}
