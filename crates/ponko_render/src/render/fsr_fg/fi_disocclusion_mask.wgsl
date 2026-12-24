// Frame interpolation 6, at the render size: for each pixel of the
// generated frame, whether what it shows was hidden in the last frame (x)
// or is hidden in this one (y), from the estimated depths
// (ffx_frameinterpolation_disocclusion_mask.h).

@group(0) @binding(2) var<storage, read> game_x: array<u32>;
@group(0) @binding(3) var<storage, read> game_y: array<u32>;
@group(0) @binding(4) var vector_pyramid: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> interpolated_depth: array<u32>;
@group(0) @binding(6) var<storage, read> reconstructed_previous_depth: array<u32>;
@group(0) @binding(7) var dilated_depth: texture_2d<f32>;
@group(0) @binding(8) var disocclusion: texture_storage_2d<rgba8unorm, write>;

fn load_estimated_depth(which: u32, p: vec2<i32>) -> f32 {
    let size = render_size();
    if !is_on_screen(p, size) {
        return 0.0;
    }
    if which == 0u {
        return bitcast<f32>(reconstructed_previous_depth[buffer_index(p, size)]);
    }
    return textureLoad(dilated_depth, p, 0).x;
}

fn depth_clip(which: u32, uv: vec2<f32>, current_depth: f32) -> f32 {
    let size = render_size();
    let current_view = device_to_view_depth(current_depth);
    let b = bilinear(uv, size);
    var hits = 0.0;
    var weight_sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = b.base + OFFSETS[i];
        if is_on_screen(at, size) {
            let w = b.weights[i];
            if w > EPSILON {
                let prev_depth = load_estimated_depth(which, at);
                let prev_view = device_to_view_depth(prev_depth);
                let diff = current_view - prev_view;
                if diff > 0.0 {
                    let plane = min(prev_depth, current_depth);
                    let centre = view_space_position(vec2<i32>(vec2<f32>(size) * 0.5), size, plane);
                    let corner = view_space_position(vec2<i32>(0), size, plane);
                    let half_width = length(vec2<f32>(size));
                    let threshold = min(current_view, prev_view);
                    let k_fov = length(corner) / length(centre);
                    let required = 1.37e-05 * k_fov * half_width * threshold;
                    hits += f32(required / diff >= 1.0) * w;
                    weight_sum += w;
                }
            }
        }
    }
    return select(0.0, saturate(1.0 - hits / weight_sum), weight_sum > 0.0);
}

@compute @workgroup_size(8, 8, 1)
fn cs_disocclusion_mask(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let size = render_size();
    if !is_on_screen(p, size) {
        return;
    }
    let d = bitcast<f32>(interpolated_depth[buffer_index(p, size)]);
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(size);
    let game = load_inpainted_game_field_mv(uv);
    let to_previous = 1.0 - depth_clip(0u, uv + game.motion, d);
    let to_current = 1.0 - depth_clip(1u, uv - game.motion, d);
    var mask = vec2<f32>(vec2<bool>(to_previous >= EPSILON, to_current >= EPSILON));
    let src_motion = game.motion * 2.0;
    let previous_at = vec2<i32>((uv + src_motion) * vec2<f32>(size));
    mask.x = saturate(mask.x + f32(!is_on_screen(previous_at, size)));
    let current_at = vec2<i32>((uv - src_motion) * vec2<f32>(size));
    mask.y = saturate(mask.y + f32(!is_on_screen(current_at, size)));
    textureStore(disocclusion, p, vec4<f32>(mask, 0.0, 0.0));
}
