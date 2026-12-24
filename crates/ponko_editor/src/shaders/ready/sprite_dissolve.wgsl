// A sprite burns away: turn up `gone` in the game, from 0 to 1.

/// How much of it is gone.
var<private> gone: f32 = 0.4; // value 0 to 1
/// How many pieces it goes in, across.
var<private> pieces: f32 = 16.0; // value 2 to 64
/// How wide the glowing edge is.
var<private> edge: f32 = 0.12; // value 0 to 0.4
/// What the edge glows in.
var<private> glow: vec3f = vec3f(1.0, 0.5, 0.1); // value color

// A number between 0 and 1 for every piece, always the same.
fn moment(piece: vec2f) -> f32 {
    return fract(sin(dot(piece, vec2f(12.9898, 78.233))) * 43758.5453);
}

fn fragment(p: SpritePixel) -> vec4f {
    let left = moment(floor(p.local * pieces)) - gone * (1.0 + edge);
    if gone > 0.0 && left < 0.0 {
        return vec4f(0.0);
    }
    let burning = step(left, edge) * step(0.0001, gone);
    return vec4f(mix(p.color.rgb, glow * 2.0, burning), p.color.a);
}
