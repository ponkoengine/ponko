// A sprite shader: an outline around the opaque part of the sprite. It is
// drawn inside the sprite's own rectangle, so the image needs a
// transparent margin at least as wide.

/// The outline's color.
var<private> outline: vec4f = vec4f(1.0, 0.93, 0.5, 1.0); // value color
/// How wide it is, in texels of the image.
var<private> width: f32 = 1.0; // value 0 to 8

fn fragment(p: SpritePixel) -> vec4<f32> {
    if p.texture.a > 0.5 {
        return p.color;
    }
    // How opaque the sprite is anywhere within the width, in 8 directions.
    let reach = sprite_texel() * width;
    var near = 0.0;
    for (var i = 0; i < 8; i++) {
        let angle = f32(i) * 0.7853982;
        near = max(near, sprite_sample(p.uv + vec2<f32>(cos(angle), sin(angle)) * reach).a);
    }
    return vec4<f32>(outline.rgb, outline.a * near * p.tint.a);
}
