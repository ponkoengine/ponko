// Depth of field, appended to post.wgsl (its post settings, its frame
// `source` and its full-screen triangle). Two passes at the scene's
// resolution. The second is the blur: each pixel averages a disc of samples
// around it (a golden angle spiral), taking each sample only as far as that
// sample's own blur reaches, so sharp things don't smear and blurred ones
// spread over what is behind them. After Dennis Gustafsson's "Bokeh depth
// of field in a single pass", with a fixed number of samples. Those are
// points far apart in a wide disc, and each would leave its own copy of an
// edge or a bright spot: the first pass is the same blur no wider than
// the gaps between them, so together they cover the disc.

@group(2) @binding(1) var scene_depth_texture: texture_depth_multisampled_2d;

const DOF_TAPS: i32 = 24;
const GOLDEN_ANGLE: f32 = 2.39996323;

// How far in front of the camera (along its view) the pixel at `at` is
// (inside the scene, whose depth is as big as the frame).
fn dof_distance(at: vec2<i32>) -> f32 {
    let d = textureLoad(scene_depth_texture, at, 0);
    let near = post.camera.x;
    let far = post.camera.y;
    // Reverse-Z: 1 at the near plane, 0 at the far one.
    return near * far / max(near + d * (far - near), 1e-6);
}

// The distance in focus at the pixel centre `at` of a scene `size` big:
// the focus distance, or with a tilted plane of focus (a tilt-shift lens)
// where the plane crosses that pixel's line of sight. Past where the plane
// runs off to infinity it stays at 50 times the focus distance.
fn dof_focus(at: vec2<f32>, size: vec2<f32>) -> f32 {
    let ndc = vec2<f32>(2.0 * at.x / size.x - 1.0, 1.0 - 2.0 * at.y / size.y);
    return post.dof.x / max(1.0 - dot(ndc, post.dof_tilt.xy), 0.02);
}

// The blur radius, in pixels, of something `distance` away where the
// distance in focus is `focus`: none within the sharp range around it
// (which grows with the focus along a tilted plane), then growing as
// through a lens to the largest blur at twice the focus distance (and at
// two thirds of it).
fn dof_radius(distance: f32, focus: f32, largest: f32) -> f32 {
    let range = select(post.dof.y, post.dof.y * focus / post.dof.x, post.dof.x > 0.0);
    let off = max(abs(distance - focus) - range, 0.0);
    return largest * min(2.0 * off / max(distance, 1e-3), 1.0);
}

// The pixel's mean over the disc its surroundings blur over it, from `taps`
// samples: no blur reaches farther than `share` of the largest.
fn dof_gather(pixel: vec2<f32>, share: f32, taps: i32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(source));
    let full = post.dof.z * size.y;
    let largest = full * share;
    let at = vec2<i32>(pixel);
    let center = textureLoad(source, at, 0);
    let center_distance = dof_distance(at);
    let center_radius = min(dof_radius(center_distance, dof_focus(pixel, size), full), largest);
    // About the distance between neighbouring samples: the blend between
    // "this sample reaches here" and "it doesn't" goes that far either way.
    let spacing = max(largest / sqrt(f32(max(taps, 1))), 1.0);
    // Coverage (alpha) is blurred with the color, so a blurred edge still
    // holds the background's share for the tone mapping pass.
    var sum = center;
    var total = 1.0;
    for (var i = 0; i < taps; i++) {
        let r = largest * sqrt((f32(i) + 0.5) / f32(taps));
        let angle = f32(i) * GOLDEN_ANGLE;
        // Color and depth from the same texel: a filtered color would mix
        // in a neighbour at another depth (a halo around sharp edges).
        let p = clamp(vec2<i32>(floor(pixel + vec2<f32>(cos(angle), sin(angle)) * r)), vec2<i32>(0), vec2<i32>(size) - 1);
        let color = textureLoad(source, p, 0);
        let distance = dof_distance(p);
        var radius = min(dof_radius(distance, dof_focus(vec2<f32>(p) + 0.5, size), full), largest);
        // Something behind this pixel blurs over it no further than this
        // pixel's own blur: a sharp thing in front keeps its edge.
        if distance > center_distance {
            radius = min(radius, center_radius * 2.0);
        }
        let reach = smoothstep(r - spacing, r + spacing, radius);
        sum += mix(sum / total, color, reach);
        total += 1.0;
    }
    return sum / total;
}

@fragment
fn fs_soften(in: Full) -> @location(0) vec4<f32> {
    // A sample for each pixel of the disc, up to as many as the blur takes
    // (none in a disc within the pixel).
    let share = 1.2 / sqrt(f32(DOF_TAPS));
    let widest = share * post.dof.z * f32(textureDimensions(source).y);
    let taps = select(0, min(i32(ceil(3.2 * widest * widest)), DOF_TAPS), widest > 0.7);
    return dof_gather(in.at.xy, share, taps);
}

@fragment
fn fs_depth_of_field(in: Full) -> @location(0) vec4<f32> {
    return dof_gather(in.at.xy, 1.0, DOF_TAPS);
}
