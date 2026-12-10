// ANCHOR: instance_palette
// Paints each copy's parts from a small palette. The mesh's vertex colours
// mark the parts (red: the body, green: the trim), and each copy's custom
// value picks their colours (x: the body's entry, y: the trim's).
fn surface(s: Surface) -> Surface {
    var palette = array<vec3<f32>, 4>(
        vec3<f32>(0.80, 0.10, 0.10), // red
        vec3<f32>(0.10, 0.30, 0.80), // blue
        vec3<f32>(0.90, 0.75, 0.20), // yellow
        vec3<f32>(0.95, 0.95, 0.95), // white
    );
    let pick = ponko_instance_custom();
    let body = palette[u32(pick.x) % 4u];
    let trim = palette[u32(pick.y) % 4u];
    var out = s;
    // `s.color` is the tint times the vertex colour: red and green weigh
    // the body's and the trim's colours.
    out.albedo = body * s.color.r + trim * s.color.g;
    return out;
}
// ANCHOR_END: instance_palette
