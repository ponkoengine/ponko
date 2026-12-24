// The screen wipe's look: how much of the window's pixel is covered.
// params[0]: shape (0 fade, 1 circle, 2 side, 3 image), cover, softness, 1 while opening
// params[1]: a circle's middle and radius (pixels), or a side's direction
// params[2]: the window's size, the image's size
fn ponko_covered(at: f32, end: f32, soft: f32) -> f32 {
    let look = material.params[0];
    // The covered part grows from 0 up to `end`; opening, the open part does.
    let closing = mix(-soft, end + soft, look.y);
    let opening = mix(end + soft, -soft, look.y);
    let edge = select(closing, opening, look.w > 0.5);
    let past = smoothstep(edge - soft, edge + soft, at);
    return select(1.0 - past, past, look.w > 0.5);
}

fn fragment(p: SpritePixel) -> vec4<f32> {
    let look = material.params[0];
    let window = material.params[2].xy;
    let shape = i32(look.x + 0.5);
    var a = 0.0;
    if shape == 1 {
        let circle = material.params[1];
        let edge = mix(circle.z + look.z, -look.z, look.y);
        a = smoothstep(edge - look.z, edge + look.z, distance(p.world, circle.xy));
    } else if shape == 2 {
        let dir = material.params[1].xy;
        let across = dot(abs(dir), window);
        a = ponko_covered(dot(p.world - window * 0.5, dir) + across * 0.5, across, look.z);
    } else if shape == 3 {
        let image = material.params[2].zw;
        let fill = max(window.x / image.x, window.y / image.y);
        let uv = 0.5 + (p.world - window * 0.5) / (image * fill);
        let brightness = dot(material_sample0(uv).rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        a = ponko_covered(pow(clamp(brightness, 0.0, 1.0), 1.0 / 2.2), 1.0, look.z);
    } else {
        // Even to the eye: colors are blended as light.
        let light = dot(p.tint.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        a = mix(1.0 - pow(1.0 - look.y, 2.2), pow(look.y, 2.2), light);
    }
    return vec4<f32>(p.tint.rgb, p.tint.a * clamp(a, 0.0, 1.0));
}
