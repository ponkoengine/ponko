// ponko: material inputs
// Blades of grass (`ponko::terrain::Grass`). An instance is a square metre
// of ground; its mesh holds the blades' corners, all of a blade's at its
// root, with where on the blade they are in `uv` (across, and down from the
// tip) and the blade's place in the order they thin out by and a random
// number in `uv1`. The instance's color is that of the ground under it, its
// custom value how dense the grass is at its four corners (0 to 0.9) and, in
// the whole numbers, which of its 4 x 4 pieces something lies on.
//
// custom[0]: root color, blade width     custom[1]: tip color, blade height
// custom[2]: distance, variation, share of the ground's color, picture (1)
// custom[3]: wind along x and z, gusts, how far the wind bends it
// custom_extra[0]: how far the wind has gone: now (xy), last frame (zw)
// custom_extra[1]: local to lasting coordinates (xy), middle of the trail (zw)

const SPREAD: f32 = 1.15;

fn vertex(v_in: Vertex) -> Vertex {
    var v = v_in;
    let root = v.position;
    let local = root.xz + ponko_render_origin().xz;
    let lasting = local + custom_extra[1].xy;
    let rank = v.uv1.x;
    let chance = v.uv1.y;
    let across = v.uv.x * 2.0 - 1.0;
    let t = 1.0 - v.uv.y;
    let is_picture = material.custom[2].w > 0.5;

    // How much of the blade is there: fewer the farther away, none at the end.
    let packed = ponko_instance_custom();
    let corners = fract(packed) / 0.9;
    let at = saturate(root.xz - v.origin.xz + 0.5);
    let dense = mix(mix(corners.x, corners.y, at.x), mix(corners.z, corners.w, at.x), at.y);
    let piece = min(vec2<u32>(at * 4.0), vec2<u32>(3u));
    let free = 1.0 - f32((u32(packed[piece.y]) >> piece.x) & 1u);
    let to_camera = frame.camera.xyz - root;
    let far = length(to_camera);
    let away = far / material.custom[2].x;
    let share = pow(1.0 + 4.0 * away, -1.6);
    let there = saturate((share * dense * SPREAD - rank) / (0.15 * share)) * (1.0 - smoothstep(0.72, 1.0, away)) * free;

    let normal = normalize(v.normal);
    let patches = noise2(lasting * 0.23);
    let uneven = material.custom[2].y;
    // Under snow only the upper part is left to see.
    let buried = 1.0 - 0.45 * ponko_weather_at(root).z;
    let height = material.custom[1].w * buried * there * (1.0 + uneven * (chance * 0.9 + patches * 0.9 - 0.9));
    let up = normalize(mix(normal, vec3<f32>(0.0, 1.0, 0.0), 0.6));

    // Which way it leans, and how far (as an angle): by itself, in the wind,
    // away from what walks there.
    let turn = chance * 6.2831853 * 7.0;
    let own = vec2<f32>(cos(turn), sin(turn));
    let wind = material.custom[3].xy;
    let speed = length(wind);
    let gone = select(custom_extra[0].xy, custom_extra[0].zw, drawing_last_frame());
    let gust = noise2((lasting - gone) * 0.11);
    let ripple = noise2((lasting - gone * 1.3) * 0.7 + 31.0);
    let gusts = material.custom[3].z;
    let time = motion_frame_time().x;
    let strength = 1.0 - exp(-speed * 0.09);
    let blown = mix(0.55, gust * gust * 1.5 + ripple * 0.25, gusts);
    var lean = own * select(0.45, 0.12, is_picture) * (0.4 + 0.6 * fract(chance * 13.0));
    if speed > 0.0 {
        let along = wind / speed;
        let shiver = sin(time * (5.0 + 3.0 * chance) + chance * 40.0) * 0.10 * strength;
        lean += (along * blown * 1.5 * strength + vec2<f32>(-along.y, along.x) * shiver + own * shiver) * material.custom[3].w;
    }
    let off = abs(local - custom_extra[1].zw);
    let near_trail = 1.0 - smoothstep(13.0, 15.5, max(off.x, off.y));
    var pressed = 0.0;
    if near_trail > 0.0 {
        let trail = textureSampleLevel(custom_array0, material_sampler, lasting / 32.0, 0, 0.0);
        let push = (trail.xy * 255.0 - 128.0) / 127.0;
        let much = min(length(push), 1.0);
        if much > 0.01 {
            // It stands up slowly at first.
            pressed = sin(much * 1.5707963) * near_trail;
            lean = lean * (1.0 - 0.9 * pressed) + push / much * pressed * 1.5;
        }
    }
    let bend = clamp(length(lean), 0.001, 1.5);
    let way = lean / max(length(lean), 0.001);
    let toward = normalize(vec3<f32>(way.x, 0.0, way.y) - up * dot(up, vec3<f32>(way.x, 0.0, way.y)));

    // Across the blade: turned some way of its own, and a little to the
    // camera, so that it is never only a line.
    let face = vec3<f32>(own.x, 0.0, own.y);
    var side = normalize(cross(up, face));
    let view = to_camera / max(far, 0.001);
    var seen = cross(up, view);
    if dot(seen, seen) > 0.0001 {
        seen = normalize(seen);
        seen *= select(1.0, -1.0, dot(seen, side) < 0.0);
        side = normalize(mix(side, seen, mix(0.45, 0.8, smoothstep(0.1, 0.5, away))));
    }
    // No thinner than a pixel, or it would flicker.
    let up_row = vec3<f32>(frame.view_proj[0].y, frame.view_proj[1].y, frame.view_proj[2].y);
    let pixel = 2.0 * far * frame.screen.w / max(length(up_row), 0.001);
    var width = material.custom[0].w * pow(share, -0.6) * (0.75 + 0.5 * fract(chance * 29.0));
    if !is_picture {
        width = max(width, pixel * 1.2);
    }
    width *= smoothstep(0.0, 0.3, there);
    let shape = select(1.0 - t * t * 0.85, 1.0, is_picture);

    let curve = bend * t;
    let over = (1.0 - cos(curve)) / bend;
    let high = sin(curve) / bend;
    // A little into the ground, which a hill's coarser far mesh may lie under.
    let sunk = 0.03 + 0.1 * away;
    v.position = root + (up * high + toward * over) * height - up * select(0.0, sunk, t == 0.0)
        + side * across * shape * width * 0.5;

    let along_blade = up * cos(curve) + toward * sin(curve);
    var blade = normalize(cross(side, along_blade));
    blade *= select(1.0, -1.0, dot(blade, view) < 0.0);
    blade = normalize(blade + side * across * 0.5);
    v.normal = normalize(mix(normal, blade, mix(0.42, 0.12, smoothstep(0.1, 0.7, away))));

    // For `surface`.
    let tone = 1.0 + uneven * ((fract(chance * 57.0) - 0.5) * 0.5 + (patches - 0.5) * 0.6 - pressed * 0.45);
    v.uv1 = vec2<f32>(tone, away);
    if is_picture {
        v.color = vec4<f32>(vec3<f32>(tone), 1.0);
    }
    return v;
}

fn surface(s_in: Surface) -> Surface {
    var s = s_in;
    let t = saturate(1.0 - s.uv.y);
    let tone = s.uv1.x;
    let away = s.uv1.y;
    if s.normal.y < 0.0 {
        s.normal = -s.normal; // both sides are lit from above
    }
    var tip = t;
    if material.custom[2].w < 0.5 {
        let own = mix(material.custom[0].rgb, material.custom[1].rgb, t);
        // Far away only the ground's color is left, so its end doesn't show.
        let match_ground = material.custom[2].z;
        let ground = mix(match_ground * (1.0 - 0.4 * t), min(match_ground * 10.0, 1.0), smoothstep(0.3, 0.9, away));
        let lit = mix(own, s.color.rgb * mix(0.75 + 0.6 * t, 1.0, smoothstep(0.2, 0.8, away)), ground);
        // The blades around shade the lower end.
        let shaded = mix(mix(0.45, 1.0, t), 0.95, smoothstep(0.1, 0.7, away));
        s.albedo = lit * tone * shaded;
        s.occlusion *= mix(mix(0.4, 1.0, t), 0.95, smoothstep(0.1, 0.7, away));
    } else {
        tip = 0.7;
    }
    let weather = ponko_weather_at(s.world);
    s.albedo *= 1.0 - 0.25 * weather.y;
    s.roughness = mix(s.roughness, s.roughness * 0.6, weather.y); // rough while dry
    // Snow lies on the tips. Far away it lies as on the ground, in patches
    // that grow together (`ponko_weathered`), so the grass ends unseen there.
    let end = smoothstep(0.3, 0.9, away);
    var snow = weather.z * smoothstep(0.25, 0.9, t) * 0.85;
    if weather.z > 0.0 && end > 0.0 {
        let lumps = 0.65 * ponko_weather_noise(s.world.xz, 1.7) + 0.35 * ponko_weather_noise(s.world.xz, 0.37);
        snow = mix(snow, smoothstep(lumps * 0.8, lumps * 0.8 + 0.2, weather.z), end);
    }
    s.albedo = mix(s.albedo, vec3<f32>(0.86, 0.89, 0.93), snow);
    s.occlusion = mix(s.occlusion, 1.0, snow * end);
    ponko_set_translucency(s.albedo * 0.55 * tip * (1.0 - 0.5 * smoothstep(0.3, 1.0, away)));
    return s;
}
