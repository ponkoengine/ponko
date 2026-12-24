// Runs over the whole picture: colors less, darker corners and a grain.

/// How much color is left.
var<private> color: f32 = 0.35; // value 0 to 1
/// What the light parts are tinted with.
var<private> tint: vec3f = vec3f(1.0, 0.92, 0.78); // value color
/// How dark the corners are.
var<private> corners: f32 = 0.6; // value 0 to 1
/// How strong the grain is.
var<private> grain: f32 = 0.08; // value 0 to 0.5

fn effect(p: Pixel) -> vec3f {
    let grey = dot(p.color, vec3f(0.2126, 0.7152, 0.0722));
    var c = mix(vec3f(grey), p.color, color) * tint;
    let from_center = length(p.uv - 0.5) * 1.41;
    c *= 1.0 - corners * smoothstep(0.35, 1.0, from_center);
    let noise = hash2(floor(p.screen) + fract(frame.time.x) * 100.0) - 0.5;
    return max(c * (1.0 + noise * grain * 2.0), vec3f(0.0));
}
