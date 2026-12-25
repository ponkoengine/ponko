// The built-in terrain material (Graphics::create_terrain_material): up to 8
// ground layers, blended by a weight map, their textures lined up with the
// world so neighbouring tiles match.
//
//   custom_array0: each layer's color         custom_array1: their normal maps
//   custom_array2: the weights, layer 0's RGBA for ground layers 0-3, layer
//                  1's for 4-7, stretched over the weight area
//   custom[0]: layers, normal strength, has normal maps (1/0), which layers
//              are varied (bit i: layer i)
//   custom[1], custom[2]: 1 / each layer's size in world units
//   custom[3]: the weight area's corner (x, z), then 1 / its size (x, z)

// Where a layer's picture is read from at one place: from two places of it,
// `mixed` of the second.
struct GroundSpot {
    first: vec2<f32>,
    second: vec2<f32>,
    mixed: f32,
}

// The spot of a picture at `uv` (1 is one repeat). A varied one is moved
// about from patch to patch, a few repeats wide, so no grid shows from afar;
// it isn't turned, which normal maps and grain wouldn't stand.
fn ground_spot(uv: vec2<f32>, varied: bool) -> GroundSpot {
    if !varied {
        return GroundSpot(uv, uv, 0.0);
    }
    let level = ponko_weather_noise(uv, 1.6) * 9.0;
    let step = floor(level);
    let golden = vec2<f32>(0.754877, 0.569840);
    return GroundSpot(uv + fract(golden * step), uv + fract(golden * (step + 1.0)), level - step);
}

// The color of layer `i` at `spot`, whose `mixed` becomes how much of the
// second place shows: a narrow border that follows what is in the picture.
// Most ground is away from borders and reads one place only.
fn ground_color(spot: ptr<function, GroundSpot>, i: i32, gx: vec2<f32>, gy: vec2<f32>) -> vec3<f32> {
    let between = (*spot).mixed;
    if between <= 0.25 {
        (*spot).mixed = 0.0;
        return textureSampleGrad(custom_array0, material_sampler, (*spot).first, i, gx, gy).rgb;
    }
    if between >= 0.75 {
        (*spot).mixed = 1.0;
        return textureSampleGrad(custom_array0, material_sampler, (*spot).second, i, gx, gy).rgb;
    }
    let a = textureSampleGrad(custom_array0, material_sampler, (*spot).first, i, gx, gy).rgb;
    let b = textureSampleGrad(custom_array0, material_sampler, (*spot).second, i, gx, gy).rgb;
    let brighter = clamp(dot(b - a, vec3<f32>(0.5)), -0.1, 0.1);
    (*spot).mixed = smoothstep(0.35, 0.65, between + brighter);
    return mix(a, b, (*spot).mixed);
}

// The normal map of layer `i` at a `spot` that `ground_color` has seen.
fn ground_normal(spot: GroundSpot, i: i32, gx: vec2<f32>, gy: vec2<f32>) -> vec3<f32> {
    var m = vec3<f32>(0.0);
    if spot.mixed < 1.0 {
        m += ponko_normal_from_map(textureSampleGrad(custom_array1, material_sampler, spot.first, i, gx, gy).xyz) * (1.0 - spot.mixed);
    }
    if spot.mixed > 0.0 {
        m += ponko_normal_from_map(textureSampleGrad(custom_array1, material_sampler, spot.second, i, gx, gy).xyz) * spot.mixed;
    }
    return m;
}

fn surface(s: Surface) -> Surface {
    var out = s;
    let count = i32(material.custom[0].x);
    // The weights, clamped half a texel in so the edges don't wrap around.
    let half = 0.5 / vec2<f32>(textureDimensions(custom_array2));
    // Where the surface is in the world (camera-relative rendering draws
    // from `ponko_render_origin()`): the weights and textures are fixed there.
    let world = s.world + ponko_render_origin();
    let area = clamp((world.xz - material.custom[3].xy) * material.custom[3].zw, half, 1.0 - half);
    let last = i32(textureNumLayers(custom_array2)) - 1;
    let low = textureSample(custom_array2, material_sampler, area, 0);
    let high = textureSample(custom_array2, material_sampler, area, min(1, last));
    var weights = array<f32, 8>(low.x, low.y, low.z, low.w, high.x, high.y, high.z, high.w);
    let c1 = material.custom[1];
    let c2 = material.custom[2];
    let scales = array<f32, 8>(c1.x, c1.y, c1.z, c1.w, c2.x, c2.y, c2.z, c2.w);
    var total = 0.0;
    for (var i = 0; i < 8; i++) {
        if i >= count {
            weights[i] = 0.0;
        }
        total += weights[i];
    }
    if total <= 0.0 {
        weights[0] = 1.0; // nothing painted: the first layer
        total = 1.0;
    }
    let normals = material.custom[0].z > 0.5;
    let varied = u32(material.custom[0].w);
    // Triplanar: steep ground takes its textures from the sides (along X
    // and along Z) as well as from above, so cliffs don't stretch them.
    // Flat ground skips the side samples; the gradients are taken here,
    // outside the branches, so the skipped ones don't upset mip choice.
    let n = s.normal;
    var tri = pow(abs(n), vec3<f32>(4.0));
    tri /= tri.x + tri.y + tri.z;
    let dx = dpdx(s.world);
    let dy = dpdy(s.world);
    let flip = select(vec2<f32>(-1.0), vec2<f32>(1.0), n.xz >= vec2<f32>(0.0));
    var albedo = vec3<f32>(0.0);
    // The normal maps' tilt, in world space, added to the ground's normal.
    var tilt = vec3<f32>(0.0);
    var up = 0.0;
    for (var i = 0; i < count; i++) {
        let w = weights[i] / total;
        if w <= 0.0 {
            continue;
        }
        let k = scales[i];
        let vary = ((varied >> u32(i)) & 1u) == 1u;
        // From above: u along +X, the image's up along -Z.
        if tri.y > 0.02 {
            let gx = dx.xz * k;
            let gy = dy.xz * k;
            var spot = ground_spot(world.xz * k, vary);
            albedo += ground_color(&spot, i, gx, gy) * (w * tri.y);
            if normals {
                let m = ground_normal(spot, i, gx, gy);
                tilt += vec3<f32>(m.x, 0.0, -m.y) * (w * tri.y);
                up += m.z * w * tri.y;
            }
        }
        // From the side facing X: u along Z (mirrored on the -X side), up along +Y.
        if tri.x > 0.02 {
            var spot = ground_spot(vec2<f32>(world.z * flip.x, -world.y) * k, vary);
            let gx = vec2<f32>(dx.z * flip.x, -dx.y) * k;
            let gy = vec2<f32>(dy.z * flip.x, -dy.y) * k;
            albedo += ground_color(&spot, i, gx, gy) * (w * tri.x);
            if normals {
                let m = ground_normal(spot, i, gx, gy);
                tilt += vec3<f32>(0.0, m.y, m.x * flip.x) * (w * tri.x);
                up += m.z * w * tri.x;
            }
        }
        // From the side facing Z: u along X (mirrored on the +Z side), up along +Y.
        if tri.z > 0.02 {
            var spot = ground_spot(vec2<f32>(-world.x * flip.y, -world.y) * k, vary);
            let gx = vec2<f32>(-dx.x * flip.y, -dx.y) * k;
            let gy = vec2<f32>(-dy.x * flip.y, -dy.y) * k;
            albedo += ground_color(&spot, i, gx, gy) * (w * tri.z);
            if normals {
                let m = ground_normal(spot, i, gx, gy);
                tilt += vec3<f32>(-m.x * flip.y, m.y, 0.0) * (w * tri.z);
                up += m.z * w * tri.z;
            }
        }
    }
    // The skipped samples' share, so the colors still add up.
    let kept = select(0.0, tri.y, tri.y > 0.02) + select(0.0, tri.x, tri.x > 0.02) + select(0.0, tri.z, tri.z > 0.02);
    out.albedo = s.albedo * albedo / max(kept, 1e-4);
    if normals {
        // The tilt along the surface only, scaled by the strength.
        let along = (tilt - n * dot(tilt, n)) / max(kept, 1e-4);
        out.normal = normalize(n * max(up / max(kept, 1e-4), 1e-3) + along * material.custom[0].y);
    }
    // Rain darkens earth and grass but soaks in: they don't mirror the sky
    // as `ponko_weathered` makes a street or a floor do after this.
    let wet = ponko_weather_on(s.world, n).y * material.uv_transform[1].w;
    if wet > 0.0 {
        let shine = mix(0.45, 0.15, smoothstep(0.3, 0.85, n.y));
        out.roughness *= mix(1.0, 0.75, wet) / mix(1.0, shine, wet); // rough while dry
    }
    return out;
}
