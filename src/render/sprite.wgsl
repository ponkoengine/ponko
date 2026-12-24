// Instanced sprite shader. One instance = one sprite; each instance draws a
// 6-vertex quad generated from the vertex index (no vertex buffer).

struct Camera {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) pivot: vec2<f32>,
    @location(3) rotation: f32,    // radians
    @location(4) color: vec4<f32>, // sRGB tint
    @location(5) uv: vec4<f32>,    // u0, v0, width, height
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    // The part of the texture the sprite shows; no size: a mesh's vertex.
    @location(2) @interpolate(flat) frame: vec4<f32>,
    // How dark a letter is, from 0 for white (and all that is no letter).
    @location(3) @interpolate(flat) ink: f32,
};

// The pivot of a letter's quad (`batch::LETTER`): 0, as near as matters.
const LETTER: f32 = 0.00006103515625;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

// Cosine and sine of a sprite's rotation: exact for quarter turns, which
// GPUs' `sin` and `cos` miss by enough to open a gap between turned tiles.
fn quarter_exact(rotation: f32) -> vec2<f32> {
    let turn = vec2<f32>(cos(rotation), sin(rotation));
    let quarters = rotation / 1.5707964;
    return select(turn, round(turn), abs(quarters - round(quarters)) < 1e-6);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    // Mesh vertices (zero size) draw from one vertex each, so `vi` runs
    // past the six corners: the corner then doesn't matter.
    let corner = corners[vi % 6u];

    let local = (corner - inst.pivot) * inst.size;
    let turn = quarter_exact(inst.rotation);
    let rotated = vec2<f32>(local.x * turn.x - local.y * turn.y, local.x * turn.y + local.y * turn.x);

    var out: VertexOut;
    out.clip = camera.view_proj * vec4<f32>(inst.pos + rotated, 0.0, 1.0);
    out.uv = inst.uv.xy + corner * inst.uv.zw;
    out.color = vec4<f32>(srgb_to_linear(inst.color.rgb), inst.color.a);
    out.frame = inst.uv;
    let light = dot(out.color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let letter = inst.pivot.x == LETTER && inst.size.x != 0.0;
    out.ink = select(0.0, 1.0 - sqrt(clamp(light, 0.0, 1.0)), letter);
    return out;
}

// Where to read the texture for a pixel at `uv` of a sprite that shows the
// part `frame` of it (u0, v0, width, height). A frame of a sheet has whole
// texels for edges: there it stays half a texel inside, so neither the
// rounding at the quad's edge nor smooth filtering takes the neighboring
// frame's color, and it undoes the rounding of `frame` to 1/65535. Edges
// between texels, a part without a size (one point) and a mesh's vertices
// (no part) are read as they are.
fn in_frame(uv: vec2<f32>, frame: vec4<f32>) -> vec2<f32> {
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

// Colors blend in linear light, where a pixel half covered by black still
// looks light: dark letters would come out thinner than white ones. Their
// edges cover more, the more the darker they are.
fn letter_cover(cover: f32, ink: f32) -> f32 {
    let open = 1.0 - cover;
    return mix(cover, 1.0 - open * open * open, ink);
}

fn sprite_color(in: VertexOut) -> vec4<f32> {
    let texel = textureSample(sprite_texture, sprite_sampler, in_frame(in.uv, in.frame));
    return vec4<f32>(texel.rgb, letter_cover(clamp(texel.a, 0.0, 1.0), in.ink));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    return sprite_color(in) * in.color;
}

// Blend modes (`BlendMode`): multiply premultiplies the color, so that
// transparent parts leave what's behind unchanged.
@fragment
fn fs_multiply(in: VertexOut) -> @location(0) vec4<f32> {
    let c = sprite_color(in) * in.color;
    return vec4<f32>(c.rgb * c.a, c.a);
}

// Premultiplied: the texture already is; the tint is premultiplied here.
@fragment
fn fs_premultiplied(in: VertexOut) -> @location(0) vec4<f32> {
    let tint = vec4<f32>(in.color.rgb * in.color.a, in.color.a);
    return sprite_color(in) * tint;
}
