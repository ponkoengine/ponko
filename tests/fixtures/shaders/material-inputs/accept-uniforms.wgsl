// ponko: material inputs
fn vertex(v: Vertex) -> Vertex {
    var out = v;
    out.position += custom_globals[15].xyz * custom_extra[0].w;
    return out;
}
fn surface(s: Surface) -> Surface {
    var out = s;
    out.albedo *= custom_extra[11].rgb * custom_globals[0].rgb;
    return out;
}
