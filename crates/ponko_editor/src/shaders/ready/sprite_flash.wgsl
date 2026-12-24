// A sprite lights up when it is hit: set `hit` to 1 and let it fall to 0.

/// What it lights up in.
var<private> flash: vec3f = vec3f(1.0, 1.0, 1.0); // value color
/// How much it is lit up.
var<private> hit: f32 = 0.6; // value 0 to 1

fn fragment(p: SpritePixel) -> vec4f {
    return vec4f(mix(p.color.rgb, flash, hit), p.color.a);
}
