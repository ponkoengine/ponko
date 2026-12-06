
// ponko: material inputs
fn vertex(v: Vertex) -> Vertex {
    var out = v;
    out.position.y += sin(frame.time.x * custom_globals[1].x) * custom_extra[2].y;
    return out;
}
