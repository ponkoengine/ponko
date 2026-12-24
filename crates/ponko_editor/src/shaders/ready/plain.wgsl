// A surface to begin with: change it and watch the preview.

/// The color of the surface.
var<private> color: vec3f = vec3f(0.36, 0.62, 0.86); // value color
/// How large the pattern is.
var<private> pattern_size: f32 = 4.0; // value 1 to 20
/// How strongly the pattern shows.
var<private> pattern: f32 = 0.35; // value 0 to 1

fn surface(value: Surface) -> Surface {
    var s = value;
    // Soft spots, darker and lighter, across the surface.
    let spots = fbm2(s.uv * pattern_size);
    s.albedo = value.albedo * color * mix(1.0, spots * 1.6, pattern);
    s.roughness = 0.6;
    return s;
}
