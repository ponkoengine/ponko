// Camera motion blur, appended to post.wgsl (its post settings, its frame
// `source` and its full-screen triangle). One gather pass at the scene's
// resolution: each pixel's point of the scene is put back where the camera
// saw it last frame (from its depth, `post.motion`), and the pixel averages
// the frame along that path on the screen, centered on itself, as a shutter
// open for `post.blur.x` of the frame would. What is held in the hand goes
// along with the camera: it stays sharp, and smears over nothing.

@group(2) @binding(1) var scene_depth_texture: texture_depth_multisampled_2d;

const BLUR_TAPS: i32 = 12;

// Whether something in the hand is seen at pixel `at`.
fn held(at: vec2<i32>) -> bool {
    let last = vec2<i32>(textureDimensions(scene_depth_texture)) - 1;
    return post.blur.z > 0.0 && textureLoad(scene_depth_texture, clamp(at, vec2<i32>(0), last), 0) >= post.blur.z;
}

@fragment
fn fs_motion_blur(in: Full) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(source));
    let at = vec2<i32>(in.at.xy);
    let center = textureLoad(source, at, 0);
    let depth_size = vec2<i32>(textureDimensions(scene_depth_texture));
    if held(at) {
        return center;
    }
    let d = textureLoad(scene_depth_texture, clamp(at, vec2<i32>(0), depth_size - 1), 0);
    // This pixel in clip space, and where the camera saw it last frame.
    let ndc = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    // The sky (depth 0, the far plane, or infinitely far without one) is
    // taken just in front of it, so it blurs as the camera turns.
    let past = post.motion * vec4<f32>(ndc, max(d, 1e-5), 1.0);
    if past.w <= 1e-6 {
        return center;
    }
    let past_uv = vec2<f32>(past.x / past.w * 0.5 + 0.5, 0.5 - past.y / past.w * 0.5);
    // The path on screen, in pixels, scaled by the shutter and held to the
    // longest smear.
    var path = (in.uv - past_uv) * size * post.blur.x;
    let longest = post.blur.y * size.y;
    let length_px = length(path);
    if length_px < 0.5 {
        return center;
    }
    if length_px > longest {
        path *= longest / length_px;
    }
    // Coverage (alpha) is smeared with the color, so a smeared edge still
    // holds the background's share for the tone mapping pass.
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < BLUR_TAPS; i++) {
        let t = (f32(i) + 0.5) / f32(BLUR_TAPS) - 0.5;
        let p = clamp(vec2<i32>(floor(in.at.xy + path * t)), vec2<i32>(0), vec2<i32>(size) - 1);
        if held(p) {
            sum += center;
        } else {
            sum += textureLoad(source, p, 0);
        }
    }
    return sum / f32(BLUR_TAPS);
}
