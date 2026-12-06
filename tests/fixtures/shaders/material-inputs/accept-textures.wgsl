// ponko: material inputs + textures
fn surface(s: Surface) -> Surface {
    var out = s;
    let a = textureSample(custom_texture2, material_sampler, s.uv).rgb;
    let b = textureLoad(custom_texture3, vec2i(0), 0).rgb;
    let c = textureSample(custom_array3, material_sampler, s.uv, 0).rgb;
    out.albedo = (a + b + c) * custom_extra[11].rgb + custom_globals[15].rgb;
    return out;
}
