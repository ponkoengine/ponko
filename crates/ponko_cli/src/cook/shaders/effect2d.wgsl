// The engine's code before a 2D game's screen effect (`fn effect(p: Pixel) ->
// vec4<f32>`) and before the engine's own (`post2d.wgsl`).

struct EffectMaterial {
    // `ScreenEffect2D::params`.
    params: array<vec4<f32>, 4>,
    // This camera's part of the picture, 0..1: x, y, width, height.
    part: vec4<f32>,
    // Its size in pixels, and one over it.
    pixels: vec4<f32>,
    // From 0..1 over the part to the world: the x and the y axis.
    axes: vec4<f32>,
    // The world at its top-left corner, the seconds since the start, and
    // physical pixels per window pixel.
    origin: vec4<f32>,
    // From the world back to 0..1 over the part.
    back: vec4<f32>,
    // Bloom, vignette, saturation, and the steps of the color table (0: none).
    look: vec4<f32>,
    // Bloom's threshold; the tube's lines, how dark they are and its curve.
    tube: vec4<f32>,
    // The tube's color fringe.
    lens: vec4<f32>,
};

@group(0) @binding(0) var<uniform> material: EffectMaterial;
@group(0) @binding(1) var screen_picture: texture_2d<f32>;
@group(0) @binding(2) var screen_sampler: sampler;
@group(1) @binding(0) var material_texture0: texture_2d<f32>;
@group(1) @binding(1) var material_texture1: texture_2d<f32>;
@group(1) @binding(2) var material_sampler: sampler;

// A pixel of a camera's finished picture, as an effect gets it.
struct Pixel {
    color: vec4<f32>,   // the picture here so far; linear, brighter than 1 where it glows
    uv: vec2<f32>,      // 0 to 1 across the camera's part of the screen, from its top left
    screen: vec2<f32>,  // the pixel's center, in pixels from that corner
    size: vec2<f32>,    // the size of that part, in pixels
    world: vec2<f32>,   // where in the world this is
    time: f32,          // seconds since the game started
};

// The picture so far at `uv` (0 to 1 across the camera's part), smoothly
// between pixels; the border's color outside. Works anywhere, also in
// branches and loops.
fn screen_color(uv: vec2<f32>) -> vec4<f32> {
    let half_pixel = 0.5 * material.pixels.zw;
    let at = clamp(uv, half_pixel, 1.0 - half_pixel);
    return textureSampleLevel(screen_picture, screen_sampler, material.part.xy + at * material.part.zw, 0.0);
}

// Where in the world `uv` is, and back.
fn uv_to_world(uv: vec2<f32>) -> vec2<f32> {
    return material.origin.xy + uv.x * material.axes.xy + uv.y * material.axes.zw;
}

fn world_to_uv(world: vec2<f32>) -> vec2<f32> {
    let offset = world - material.origin.xy;
    return offset.x * material.back.xy + offset.y * material.back.zw;
}

// The effect's first texture at `uv`, repeating (white if it has none).
fn material_sample0(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(material_texture0, material_sampler, uv, 0.0);
}

// The effect's second texture at `uv`, repeating (white if it has none).
fn material_sample1(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(material_texture1, material_sampler, uv, 0.0);
}

struct PonkoFull {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the pass's viewport: a camera's part.
@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> PonkoFull {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: PonkoFull;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}
//@@ponko-game@@
@fragment
fn fs_effect(in: PonkoFull) -> @location(0) vec4<f32> {
    let color = screen_color(in.uv);
    return effect(Pixel(color, in.uv, in.uv * material.pixels.xy, material.pixels.xy, uv_to_world(in.uv), material.origin.z));
}
