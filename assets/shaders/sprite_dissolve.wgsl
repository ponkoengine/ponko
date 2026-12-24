// A sprite shader: the sprite burns away with a glowing edge.

/// How far it has burned: 0 is whole, 1 is gone.
var<private> burned: f32 = 0.0; // value 0 to 1
/// What the edge glows in.
var<private> glow: vec3f = vec3f(1.0, 0.72, 0.35); // value color
/// Clouds of grey: it burns first where they are dark.
var noise: texture_2d<f32>; // value

fn fragment(p: SpritePixel) -> vec4<f32> {
    let left = sample(noise, p.local).r - burned;
    if left < 0.0 {
        discard;
    }
    // Pixels just above the burn line glow.
    let edge = (1.0 - smoothstep(0.0, 0.08, left)) * step(0.001, burned);
    return vec4<f32>(mix(p.color.rgb, glow, edge), p.color.a);
}
