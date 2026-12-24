//! Built-in shapes: textures and meshes the engine makes itself, loaded by
//! name like any asset file, so a new project has something to place and
//! its saved scenes can name them (`"mesh": "shape:cube"`).
//!
//! They are found after the game's own sources and before its files, as
//! the bytes of a PNG or a GLB made on the spot, so every way of loading
//! (blocking, in a group, streamed) reads them.

/// What the names of built-in shapes start with.
const PREFIX: &str = "shape:";

/// The id they are listed under as an asset source.
pub(super) const SOURCE: &str = "built-in shapes";

/// The built-in textures [`load_texture`](crate::gfx::Graphics::load_texture)
/// reads: white, 128 pixels a side, to be tinted and scaled by the sprite.
/// The others are for particles: `shape:glow` is a round dot that fades out
/// towards its edge, `shape:smoke` a billowing puff, `shape:flame` a lick of
/// fire, `shape:spark` a streak that points up, `shape:star` a twinkle with
/// four points and `shape:ring` a shock wave.
pub const BUILT_IN_TEXTURES: [&str; 9] = [
    "shape:square",
    "shape:circle",
    "shape:triangle",
    "shape:glow",
    "shape:smoke",
    "shape:flame",
    "shape:spark",
    "shape:star",
    "shape:ring",
];

/// The built-in meshes [`load_mesh`](crate::gfx::Graphics::load_mesh) reads:
/// white and matt, one unit across (the capsule two units tall), centered on
/// the origin.
pub const BUILT_IN_MESHES: [&str; 7] = [
    "shape:cube",
    "shape:sphere",
    "shape:plane",
    "shape:cylinder",
    "shape:cone",
    "shape:capsule",
    "shape:torus",
];

/// Whether `name` names a built-in shape.
pub(super) fn is(name: &str) -> bool {
    name.starts_with(PREFIX)
        && (BUILT_IN_TEXTURES.contains(&name) || (cfg!(feature = "3d") && BUILT_IN_MESHES.contains(&name)))
}

/// The file of built-in shape `name`: a PNG or a GLB.
pub(super) fn read(name: &str) -> Option<Vec<u8>> {
    if !is(name) {
        return None;
    }
    let shape = name.strip_prefix(PREFIX)?;
    #[cfg(feature = "3d")]
    if let Some(mesh) = meshes::mesh(shape) {
        return Some(meshes::glb(&mesh));
    }
    texture(shape)
}

/// Pixels a side of the textures.
const SIDE: u32 = 128;

fn texture(shape: &str) -> Option<Vec<u8>> {
    /// How much of a pixel is covered whose middle is `inside` pixels inside.
    fn edge(inside: f32) -> f32 {
        inside + 0.5
    }
    // How much a point is covered, from -1 to 1 to each side, y down.
    let half = SIDE as f32 / 2.0;
    let covered = |x: f32, y: f32| {
        let out = x.hypot(y);
        // 1 in the middle, 0 at the edge, softly.
        let round = |out: f32| (1.0 - out.min(1.0).powi(2)).powi(2);
        Some(match shape {
            "square" => 1.0,
            "circle" => edge((1.0 - out) * half),
            // From the middle of the top edge to the bottom corners.
            "triangle" => edge(((y + 1.0) / 2.0 - x.abs()) * half * 2.0 / 5f32.sqrt()),
            "glow" => round(out),
            "smoke" => {
                let billows = clouds(x * 2.2 + 7.3, y * 2.2 + 1.9);
                // The edge is ragged too, and nothing reaches the image's.
                let body = round((out + (0.5 - billows) * 0.7).max(out * 0.98));
                body * (0.45 + 0.9 * billows)
            }
            "flame" => {
                // Wide and full below, a wisp at the top.
                let up = (1.0 - y) / 2.0;
                let wide = (0.75 * (1.0 - up).powf(0.8) * (up * 7.0).min(1.0).sqrt()).max(1e-3);
                let sway = 0.12 * (up * 5.0).sin() * up;
                round((x - sway).abs() / wide) * (up * 5.0).min(1.0) * (1.0 - up).powf(0.35)
            }
            "spark" => {
                // Bright in front, where the motion goes, thinning out behind.
                let front = (1.0 - y) / 2.0;
                round(x.abs() / (0.12 + 0.5 * front.powi(2))) * front.powi(2) * ((1.0 - front) * 6.0).min(1.0)
            }
            "star" => {
                let ray = |along: f32, across: f32| round(across.abs() / (0.09 * (1.0 - along.abs()).max(1e-3)));
                let rays = (ray(x, y) * (1.0 - x.abs())).max(ray(y, x) * (1.0 - y.abs()));
                rays.max(round(out / 0.45))
            }
            "ring" => round((out - 0.8).abs() / 0.2) * edge((1.0 - out) * half).clamp(0.0, 1.0),
            _ => return None,
        })
    };
    covered(0.0, 0.0)?;
    let image = image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let at = |pixel: u32| (pixel as f32 + 0.5) / half - 1.0;
        let covered = covered(at(x), at(y)).unwrap_or(0.0).clamp(0.0, 1.0);
        image::Rgba([255, 255, 255, (covered * 255.0).round() as u8])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Clouds at a place, from 0 to 1: rough values on a grid, smoothed, in four
/// sizes on top of each other.
fn clouds(x: f32, y: f32) -> f32 {
    fn rough(x: i32, y: i32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    }
    let smooth = |x: f32, y: f32| {
        let (ix, iy) = (x.floor() as i32, y.floor() as i32);
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let (fx, fy) = (ease(x - x.floor()), ease(y - y.floor()));
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let row = |y: i32| mix(rough(ix, y), rough(ix + 1, y), fx);
        mix(row(iy), row(iy + 1), fy)
    };
    let (mut sum, mut part, mut size) = (0.0, 0.5, 1.0);
    for _ in 0..4 {
        sum += part * smooth(x * size, y * size);
        (part, size) = (part / 2.0, size * 2.0);
    }
    sum / 0.9375
}

#[cfg(feature = "3d")]
mod meshes {
    use glam::Vec3;
    use serde_json::json;

    use crate::render::MeshData;

    pub(super) fn mesh(shape: &str) -> Option<MeshData> {
        Some(match shape {
            "cube" => MeshData::cube(1.0),
            "sphere" => MeshData::sphere(0.5, 32),
            "plane" => MeshData::plane(1.0),
            "cylinder" => MeshData::cylinder(1.0, 0.5),
            "cone" => MeshData::cone(1.0, 0.5),
            "capsule" => MeshData::capsule(2.0, 0.5),
            "torus" => MeshData::torus(0.375, 0.125),
            _ => return None,
        })
    }

    /// `mesh` as a GLB file with a white, matt material.
    pub(super) fn glb(mesh: &MeshData) -> Vec<u8> {
        let mut data: Vec<u8> = Vec::new();
        let mut views = Vec::new();
        let mut view = |bytes: Vec<u8>| {
            views.push(json!({ "buffer": 0, "byteOffset": data.len(), "byteLength": bytes.len() }));
            data.extend(bytes);
        };
        let floats = |values: &mut dyn Iterator<Item = f32>| values.flat_map(f32::to_le_bytes).collect::<Vec<u8>>();
        view(floats(&mut mesh.positions.iter().flat_map(|p| p.to_array())));
        view(floats(&mut mesh.normals.iter().flat_map(|n| n.to_array())));
        view(floats(&mut mesh.uvs.iter().flat_map(|t| t.to_array())));
        view(mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect());
        let low = mesh.positions.iter().copied().fold(Vec3::INFINITY, Vec3::min);
        let high = mesh.positions.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
        let (corners, float, uint) = (mesh.positions.len(), 5126, 5125);
        let json = json!({
            "asset": { "version": "2.0", "generator": "ponko" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "materials": [{ "pbrMetallicRoughness": { "metallicFactor": 0.0, "roughnessFactor": 0.8 } }],
            "meshes": [{ "primitives": [{
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 }, "indices": 3, "material": 0,
            }] }],
            "accessors": [
                { "bufferView": 0, "componentType": float, "count": corners, "type": "VEC3",
                  "min": low.to_array(), "max": high.to_array() },
                { "bufferView": 1, "componentType": float, "count": corners, "type": "VEC3" },
                { "bufferView": 2, "componentType": float, "count": corners, "type": "VEC2" },
                { "bufferView": 3, "componentType": uint, "count": mesh.indices.len(), "type": "SCALAR" },
            ],
            "bufferViews": views,
            "buffers": [{ "byteLength": data.len() }],
        });
        let mut text = json.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        data.resize(data.len().next_multiple_of(4), 0);
        let total = 12 + 8 + text.len() + 8 + data.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend(b"glTF");
        for number in [2, total as u32, text.len() as u32] {
            glb.extend(number.to_le_bytes());
        }
        glb.extend(b"JSON");
        glb.extend(text);
        glb.extend((data.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(data);
        glb
    }
}
