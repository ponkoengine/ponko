// ponko: material inputs
@group(1) @binding(16) var<uniform> mine: vec4<f32>;
fn surface(s: Surface) -> Surface {
    var out = s;
    out.albedo = mine.rgb;
    return out;
}
