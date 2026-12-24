// The engine's code before a sprite shader's `fragment` hook: bindings,
// the hook's input and helpers. Group 0 is the camera, group 1 the sprite's
// own texture, group 2 the material.

struct Camera {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

// `SpriteMaterialDesc::params`.
struct SpriteMaterial {
    params: array<vec4<f32>, 4>,
};

@group(2) @binding(0) var<uniform> material: SpriteMaterial;
@group(2) @binding(1) var material_texture0: texture_2d<f32>;
@group(2) @binding(2) var material_texture1: texture_2d<f32>;
@group(2) @binding(3) var material_sampler: sampler;

// One pixel of a sprite, as the `fragment` hook sees it. Colors are linear,
// with straight (not premultiplied) alpha.
struct SpritePixel {
    // What the built-in shader draws: `texture * tint`.
    color: vec4<f32>,
    // The sprite's texture at `uv`.
    texture: vec4<f32>,
    // The sprite's tint (`Sprite::color`, `DrawParams::color`).
    tint: vec4<f32>,
    // Where in the sprite's texture this pixel is (0..1 over the texture).
    uv: vec2<f32>,
    // Where in the sprite this pixel is: (0, 0) top-left, (1, 1) bottom-right.
    local: vec2<f32>,
    // Where this pixel is in world units (window pixels for screen draws).
    world: vec2<f32>,
};

// The sprite's texture at `uv`; works anywhere, also in branches and loops.
fn sprite_sample(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(sprite_texture, sprite_sampler, uv, 0.0);
}

// The size of one texel of the sprite's texture, in `uv` units.
fn sprite_texel() -> vec2<f32> {
    return 1.0 / vec2<f32>(textureDimensions(sprite_texture));
}

// The material's first extra texture at `uv` (white if it has none).
fn material_sample0(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(material_texture0, material_sampler, uv, 0.0);
}

// The material's second extra texture at `uv` (white if it has none).
fn material_sample1(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(material_texture1, material_sampler, uv, 0.0);
}

// ---- the game's sprite shader
//@@ponko-game@@
// ---- the engine's entry points

struct SpriteInstance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) pivot: vec2<f32>,
    @location(3) rotation: f32,
    @location(4) color: vec4<f32>,
    @location(5) uv: vec4<f32>,
};

struct SpriteVertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) local: vec2<f32>,
    @location(3) world: vec2<f32>,
    // The part of the texture the sprite shows; no size: a mesh's vertex.
    @location(4) @interpolate(flat) frame: vec4<f32>,
};

fn ponko_srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

// Cosine and sine of a sprite's rotation: exact for quarter turns, which
// GPUs' `sin` and `cos` miss by enough to open a gap between turned tiles.
fn ponko_quarter_exact(rotation: f32) -> vec2<f32> {
    let turn = vec2<f32>(cos(rotation), sin(rotation));
    let quarters = rotation / 1.5707964;
    return select(turn, round(turn), abs(quarters - round(quarters)) < 1e-6);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: SpriteInstance) -> SpriteVertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    // Mesh vertices (zero size) draw from one vertex each, so `vi` runs
    // past the six corners: the corner then doesn't matter.
    let corner = corners[vi % 6u];
    let local = (corner - inst.pivot) * inst.size;
    let turn = ponko_quarter_exact(inst.rotation);
    let world = inst.pos + vec2<f32>(local.x * turn.x - local.y * turn.y, local.x * turn.y + local.y * turn.x);
    var out: SpriteVertexOut;
    out.clip = camera.view_proj * vec4<f32>(world, 0.0, 1.0);
    out.uv = inst.uv.xy + corner * inst.uv.zw;
    out.color = vec4<f32>(ponko_srgb_to_linear(inst.color.rgb), inst.color.a);
    // A mesh vertex carries where it is in the mesh's bounds as its pivot.
    out.local = select(corner, inst.pivot, all(inst.size == vec2<f32>(0.0)));
    out.world = world;
    out.frame = inst.uv;
    return out;
}

// Where to read the texture for a pixel at `uv` of a sprite that shows the
// part `frame` of it (u0, v0, width, height). A frame of a sheet has whole
// texels for edges: there it stays half a texel inside, so neither the
// rounding at the quad's edge nor smooth filtering takes the neighboring
// frame's color, and it undoes the rounding of `frame` to 1/65535. Edges
// between texels, a part without a size (one point) and a mesh's vertices
// (no part) are read as they are.
fn ponko_in_frame(uv: vec2<f32>, frame: vec4<f32>) -> vec2<f32> {
    let texels = vec2<f32>(textureDimensions(sprite_texture));
    let lo = frame.xy * texels;
    let hi = (frame.xy + frame.zw) * texels;
    let whole_lo = round(lo);
    let whole_hi = round(hi);
    // Rounding moved the edges by up to one 65535th of the texture.
    let rounding = texels / 60000.0 + 0.001;
    let is_lo = abs(lo - whole_lo) <= rounding;
    let is_hi = abs(hi - whole_hi) <= rounding;
    let from_lo = select(lo, whole_lo, is_lo);
    let from_hi = select(hi, whole_hi, is_hi);
    let along = (uv * texels - lo) / max(hi - lo, vec2<f32>(1e-6));
    let at = from_lo + along * (from_hi - from_lo);
    let inside = min(max(at, select(at, whole_lo + 0.5, is_lo)), select(at, whole_hi - 0.5, is_hi));
    return select(inside / texels, uv, frame.zw == vec2<f32>(0.0));
}

fn ponko_pixel(in: SpriteVertexOut) -> SpritePixel {
    let uv = ponko_in_frame(in.uv, in.frame);
    let texel = textureSample(sprite_texture, sprite_sampler, uv);
    return SpritePixel(texel * in.color, texel, in.color, uv, in.local, in.world);
}

// Alpha, additive and premultiplied blending take the hook's color as it is.
@fragment
fn fs_main(in: SpriteVertexOut) -> @location(0) vec4<f32> {
    return fragment(ponko_pixel(in));
}

// Multiply blending: the color premultiplied, so transparent parts leave
// what's behind unchanged.
@fragment
fn fs_multiply(in: SpriteVertexOut) -> @location(0) vec4<f32> {
    let c = fragment(ponko_pixel(in));
    return vec4<f32>(c.rgb * c.a, c.a);
}
