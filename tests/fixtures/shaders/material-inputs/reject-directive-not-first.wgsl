// Wet ground.
// ponko: material inputs
fn surface(s: Surface) -> Surface {
    var out = s;
    out.albedo *= custom_extra[0].rgb;
    return out;
}
