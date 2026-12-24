// A figure of light, with lines that run through it and a flicker now and then.
// Its material has to be see-through ("Blend").

/// The color of the light.
var<private> light: vec3f = vec3f(0.25, 0.85, 1.0); // value color
/// How brightly it shines.
var<private> strength: f32 = 1.6; // value 0 to 8
/// How many lines a metre has.
var<private> lines: f32 = 28.0; // value 2 to 80
/// How fast they run.
var<private> speed: f32 = 0.6; // value -3 to 3
/// How much it flickers.
var<private> flicker: f32 = 0.25; // value 0 to 1

fn surface(value: Surface) -> Surface {
    var s = value;
    let time = frame.time.x;
    let line = 0.5 + 0.5 * sin((s.world.y * lines - time * speed * 10.0) * 6.283 * 0.5);
    // The rim shines most, as if one saw through the middle.
    let rim = pow(1.0 - abs(dot(s.normal, s.view)), 2.0);
    let shaky = 1.0 - flicker * step(0.8, noise2(vec2f(time * 9.0, 3.0)));
    let bright = (0.25 + 0.35 * line + 1.2 * rim) * shaky;
    s.albedo = vec3f(0.0);
    s.emissive = light * bright * strength;
    s.alpha = clamp(bright * 0.8, 0.05, 1.0);
    s.unlit = true;
    return s;
}
