
// ---- masks: after a composed sprite shader (`sprite_masks.rs`)

struct PonkoMask {
    // From a place in the world to one in the picture, 0 to 1.
    turn: vec4<f32>,
    // xy: added to that; z: the alpha it cuts at, 0 for none; w: 1 outside.
    shift: vec4<f32>,
    // The part of the texture: corner and size.
    uv: vec4<f32>,
    alpha: vec4<f32>,
};

struct PonkoMasks {
    list: array<PonkoMask, 4>,
    count: vec4<f32>,
};

@group(3) @binding(0) var<uniform> ponko_masks: PonkoMasks;
@group(3) @binding(1) var ponko_mask0: texture_2d<f32>;
@group(3) @binding(2) var ponko_mask1: texture_2d<f32>;
@group(3) @binding(3) var ponko_mask2: texture_2d<f32>;
@group(3) @binding(4) var ponko_mask3: texture_2d<f32>;
@group(3) @binding(5) var ponko_mask_sampler0: sampler;
@group(3) @binding(6) var ponko_mask_sampler1: sampler;
@group(3) @binding(7) var ponko_mask_sampler2: sampler;
@group(3) @binding(8) var ponko_mask_sampler3: sampler;

fn ponko_mask_place(m: PonkoMask, world: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(dot(m.turn.xy, world), dot(m.turn.zw, world)) + m.shift.xy;
}

// Where to read a texture of `texels` for `at` of the part `part`: never
// from beside the part.
fn ponko_mask_uv(at: vec2<f32>, part: vec4<f32>, texels: vec2<f32>) -> vec2<f32> {
    let half_texel = min(vec2<f32>(0.5) / texels, part.zw * 0.5);
    return clamp(part.xy + at * part.zw, part.xy + half_texel, part.xy + part.zw - half_texel);
}

// How much shows of a pixel at `at` where the picture's alpha is `a`. The
// picture's own edge is `soft` of it wide, a pixel of the screen.
fn ponko_mask_lets(m: PonkoMask, at: vec2<f32>, soft: vec2<f32>, a: f32) -> f32 {
    let edge = clamp((0.5 - abs(at - 0.5)) / max(soft, vec2<f32>(1e-6)) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    var there = a * m.alpha.x;
    if m.shift.z > 0.0 {
        there = step(m.shift.z, there);
    }
    there *= edge.x * edge.y;
    return mix(there, 1.0 - there, m.shift.w);
}

fn ponko_masks_at(world: vec2<f32>) -> f32 {
    let p0 = ponko_mask_place(ponko_masks.list[0], world);
    let p1 = ponko_mask_place(ponko_masks.list[1], world);
    let p2 = ponko_mask_place(ponko_masks.list[2], world);
    let p3 = ponko_mask_place(ponko_masks.list[3], world);
    let s0 = fwidth(p0);
    let s1 = fwidth(p1);
    let s2 = fwidth(p2);
    let s3 = fwidth(p3);
    let u0 = ponko_mask_uv(p0, ponko_masks.list[0].uv, vec2<f32>(textureDimensions(ponko_mask0)));
    var shown = ponko_mask_lets(ponko_masks.list[0], p0, s0, textureSampleLevel(ponko_mask0, ponko_mask_sampler0, u0, 0.0).a);
    if ponko_masks.count.x > 1.5 {
        let u1 = ponko_mask_uv(p1, ponko_masks.list[1].uv, vec2<f32>(textureDimensions(ponko_mask1)));
        shown *= ponko_mask_lets(ponko_masks.list[1], p1, s1, textureSampleLevel(ponko_mask1, ponko_mask_sampler1, u1, 0.0).a);
    }
    if ponko_masks.count.x > 2.5 {
        let u2 = ponko_mask_uv(p2, ponko_masks.list[2].uv, vec2<f32>(textureDimensions(ponko_mask2)));
        shown *= ponko_mask_lets(ponko_masks.list[2], p2, s2, textureSampleLevel(ponko_mask2, ponko_mask_sampler2, u2, 0.0).a);
    }
    if ponko_masks.count.x > 3.5 {
        let u3 = ponko_mask_uv(p3, ponko_masks.list[3].uv, vec2<f32>(textureDimensions(ponko_mask3)));
        shown *= ponko_mask_lets(ponko_masks.list[3], p3, s3, textureSampleLevel(ponko_mask3, ponko_mask_sampler3, u3, 0.0).a);
    }
    return shown;
}

@fragment
fn fs_masked(in: SpriteVertexOut) -> @location(0) vec4<f32> {
    let shown = ponko_masks_at(in.world);
    let c = fragment(ponko_pixel(in));
    return vec4<f32>(c.rgb, c.a * shown);
}

@fragment
fn fs_masked_multiply(in: SpriteVertexOut) -> @location(0) vec4<f32> {
    let shown = ponko_masks_at(in.world);
    let c = fragment(ponko_pixel(in));
    return vec4<f32>(c.rgb * c.a, c.a) * shown;
}

@fragment
fn fs_masked_premultiplied(in: SpriteVertexOut) -> @location(0) vec4<f32> {
    let shown = ponko_masks_at(in.world);
    return fragment(ponko_pixel(in)) * shown;
}
