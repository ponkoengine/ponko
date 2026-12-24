// Drawn like a comic: light in flat steps and a dark line around the shape.

/// The color of the line.
var<private> line: vec3f = vec3f(0.08, 0.06, 0.12); // value color
/// How wide the line is.
var<private> width: f32 = 0.35; // value 0 to 0.8
/// How many steps the light has.
var<private> steps: i32 = 3; // value 2 to 6
/// How dark the side away from the sun is.
var<private> darkness: f32 = 0.45; // value 0 to 1

fn surface(value: Surface) -> Surface {
    var s = value;
    // Bright toward the sun, in steps.
    let bright = clamp(dot(s.normal, normalize(frame.sun_dir.xyz)) * 0.5 + 0.5, 0.0, 1.0);
    let stepped = ceil(bright * f32(steps)) / f32(steps);
    let lit = s.albedo * mix(darkness, 1.0, stepped);

    // The line is where one looks along the surface.
    let facing = abs(dot(s.normal, s.view));
    let on_line = 1.0 - smoothstep(width - 0.05, width + 0.02, facing);

    s.albedo = mix(lit, line, on_line);
    s.unlit = true;
    return s;
}
