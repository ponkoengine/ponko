// ponko: material inputs
fn surface(s: Surface) -> Surface {
    var out = s;
    out.albedo = textureLoad(custom_texture2, vec2i(0), 0).rgb;
    return out;
}
