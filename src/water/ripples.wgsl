// Contact ripples (the water kit's compute pass): one step of the damped
// wave equation on a grid. A frame runs as many steps as the simulation's
// clock went by (see `Water::run_ripples`). Red: the height; green: how far it
// rose in the last step (small, so half floats hold it finely, where the
// difference of two heights would lose most of it).
// custom[0]: the field's -x, -z corner, its side in metres, and how much of
// a texel a wave crosses in a step, squared; custom[1] to [3]: contacts (x,
// z, radius, strength), radius 0 for none; the texture transform's offset:
// how many texels the field's square moved since the last step.

// How much of its speed the water keeps each step (`ripples::DAMPING`).
const RIPPLE_DAMPING: f32 = 0.985;

// What the field held where texel `pixel` is now: still water past its old
// edges.
fn ripple_before(c: Cell, pixel: vec2<i32>) -> vec2<f32> {
    let moved = vec2<i32>(vec2<f32>(material.uv_transform[0].z, material.uv_transform[1].z));
    let source = pixel + moved;
    if any(source < vec2<i32>(0)) || any(source >= c.size) {
        return vec2<f32>(0.0);
    }
    return cell_at(source).xy;
}

fn compute(c: Cell) -> vec4<f32> {
    let region = material.custom[0];
    let here = ripple_before(c, c.pixel);
    // The outermost texels hold still.
    let edge = min(min(c.pixel.x, c.pixel.y), min(c.size.x - 1 - c.pixel.x, c.size.y - 1 - c.pixel.y));
    if edge < 1 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let around = ripple_before(c, c.pixel + vec2<i32>(1, 0)).x + ripple_before(c, c.pixel - vec2<i32>(1, 0)).x
        + ripple_before(c, c.pixel + vec2<i32>(0, 1)).x + ripple_before(c, c.pixel - vec2<i32>(0, 1)).x;
    let rise = here.y * RIPPLE_DAMPING + (around - 4.0 * here.x) * region.w;
    // A contact pushes the water down, at rest.
    var pushed = 0.0;
    let world = region.xy + c.uv * region.z;
    for (var i = 1; i < 4; i++) {
        let contact = material.custom[i];
        if contact.z > 0.0 {
            let d = distance(world, contact.xy) / contact.z;
            pushed += contact.w * max(1.0 - d * d, 0.0);
        }
    }
    return vec4<f32>(here.x + rise - pushed, rise, 0.0, 1.0);
}
