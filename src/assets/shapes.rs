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
/// `shape:glow` is a round dot that fades out towards its edge, for
/// particles: fire, smoke, dust, sparks.
pub const BUILT_IN_TEXTURES: [&str; 4] = ["shape:square", "shape:circle", "shape:triangle", "shape:glow"];

/// The built-in meshes [`load_mesh`](crate::gfx::Graphics::load_mesh) reads:
/// white and matt, one unit across (the capsule two units tall), centered on
/// the origin.
pub const BUILT_IN_MESHES: [&str; 6] = [
    "shape:cube",
    "shape:sphere",
    "shape:plane",
    "shape:cylinder",
    "shape:cone",
    "shape:capsule",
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
    let side = SIDE as f32;
    // How far inside the shape a point is, in pixels.
    let inside: fn(f32, f32, f32) -> f32 = match shape {
        "square" => |_, _, side| side,
        "circle" => |x, y, side| side / 2.0 - (x - side / 2.0).hypot(y - side / 2.0),
        // Not covered or not, but less and less: 1 in the middle, 0 at the edge.
        "glow" => |x, y, side| {
            let out = ((x - side / 2.0).hypot(y - side / 2.0) * 2.0 / side).min(1.0);
            let left = 1.0 - out * out;
            left * left - 0.5
        },
        // From the middle of the top edge to the bottom corners.
        "triangle" => |x, y, side| (y / 2.0 - (x - side / 2.0).abs()) * 2.0 / 5f32.sqrt(),
        _ => return None,
    };
    let image = image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let covered = (inside(x as f32 + 0.5, y as f32 + 0.5, side) + 0.5).clamp(0.0, 1.0);
        image::Rgba([255, 255, 255, (covered * 255.0).round() as u8])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

#[cfg(feature = "3d")]
mod meshes {
    use glam::{Vec2, Vec3};
    use serde_json::json;

    use crate::render::MeshData;

    /// Slices around the round shapes.
    const AROUND: u32 = 32;

    pub(super) fn mesh(shape: &str) -> Option<MeshData> {
        let half = 0.5;
        Some(match shape {
            "cube" => MeshData::cube(1.0),
            "sphere" => MeshData::sphere(half, AROUND),
            "plane" => MeshData::plane(1.0),
            "cylinder" => {
                let (top, bottom) = (Vec2::new(half, half), Vec2::new(half, -half));
                turned(&[
                    (Vec2::new(0.0, half), Vec2::Y),
                    (top, Vec2::Y),
                    (top, Vec2::X),
                    (bottom, Vec2::X),
                    (bottom, Vec2::NEG_Y),
                    (Vec2::new(0.0, -half), Vec2::NEG_Y),
                ])
            }
            "cone" => {
                let slope = Vec2::new(1.0, half).normalize();
                let edge = Vec2::new(half, -half);
                turned(&[
                    (Vec2::new(0.0, half), slope),
                    (edge, slope),
                    (edge, Vec2::NEG_Y),
                    (Vec2::new(0.0, -half), Vec2::NEG_Y),
                ])
            }
            "capsule" => {
                let steps = AROUND / 4;
                let arc = |from: f32, center: f32| {
                    (0..=steps).map(move |i| {
                        let angle = from - i as f32 / steps as f32 * std::f32::consts::FRAC_PI_2;
                        let normal = Vec2::new(angle.cos(), angle.sin());
                        (normal * half + Vec2::Y * center, normal)
                    })
                };
                let profile: Vec<_> = arc(std::f32::consts::FRAC_PI_2, half).chain(arc(0.0, -half)).collect();
                turned(&profile)
            }
            _ => return None,
        })
    }

    /// The surface `profile` sweeps turning around the Y axis: points
    /// (distance from the axis, height) with their normals, top to bottom.
    fn turned(profile: &[(Vec2, Vec2)]) -> MeshData {
        let mut mesh = MeshData::default();
        let last = (profile.len() - 1) as f32;
        for (row, (at, normal)) in profile.iter().enumerate() {
            for step in 0..=AROUND {
                let u = step as f32 / AROUND as f32;
                let (sin, cos) = (u * std::f32::consts::TAU).sin_cos();
                mesh.positions.push(Vec3::new(at.x * cos, at.y, -at.x * sin));
                mesh.normals.push(Vec3::new(normal.x * cos, normal.y, -normal.x * sin));
                mesh.uvs.push(Vec2::new(u, row as f32 / last));
            }
        }
        let row = AROUND + 1;
        for (ring, pair) in (0..).zip(profile.windows(2)) {
            if pair[0].0 == pair[1].0 {
                continue; // One edge with two normals.
            }
            for step in 0..AROUND {
                let a = ring * row + step;
                let b = a + row;
                if pair[0].0.x > 1e-6 {
                    mesh.indices.extend([a, b, a + 1]);
                }
                if pair[1].0.x > 1e-6 {
                    mesh.indices.extend([a + 1, b, b + 1]);
                }
            }
        }
        mesh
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
