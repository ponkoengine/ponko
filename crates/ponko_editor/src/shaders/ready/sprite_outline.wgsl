// A line around a sprite, for what is chosen or can be picked up.
// The picture needs a little empty room around the figure.

/// The color of the line.
var<private> line: vec3f = vec3f(1.0, 0.85, 0.25); // value color
/// How wide the line is, in pixels of the picture.
var<private> width: f32 = 1.0; // value 0 to 4

fn fragment(p: SpritePixel) -> vec4f {
    let step = sprite_texel() * width;
    // Is there something of the figure beside this pixel?
    var beside = 0.0;
    for (var i = 0; i < 8; i++) {
        let angle = f32(i) * 0.785398;
        beside = max(beside, sprite_sample(p.uv + vec2f(cos(angle), sin(angle)) * step).a);
    }
    let on_line = beside * (1.0 - p.texture.a);
    return mix(p.color, vec4f(line, p.tint.a), smoothstep(0.3, 0.6, on_line));
}
