//! Draco compressed geometry in glTF files (`KHR_draco_mesh_compression`,
//! feature `gltf-draco`): what Blender's exporter and glTF-Pipeline write.
//!
//! [`decompress`] runs before the document is read: it writes each
//! primitive's triangles and vertices into one more buffer and points the
//! primitive's accessors at them, so the rest of the loader reads a file
//! like any other.

use serde_json::Value;

/// The extension's name.
pub(super) const EXTENSION: &str = "KHR_draco_mesh_compression";

/// The most bytes the Draco geometry of one file may decompress to: a guard
/// against a corrupt or hostile one asking for gigabytes.
#[cfg(feature = "gltf-draco")]
const MAX_BYTES: usize = 1 << 30;

/// Without the `gltf-draco` feature nothing is decompressed: a file that
/// requires it was refused before, and another has uncompressed accessors.
#[cfg(not(feature = "gltf-draco"))]
#[expect(clippy::unnecessary_wraps, reason = "as with the feature")]
pub(super) fn decompress(_: &str, _: &mut Value, _: &mut Vec<Vec<u8>>) -> Result<(), String> {
    Ok(())
}

/// Decompresses the primitives of `json` that need it into a new buffer at
/// the end of `buffers`. One whose accessors all have data of their own
/// keeps that.
///
/// # Errors
///
/// Compressed data that can't be read, saying which mesh's; `name` is the
/// file's.
#[cfg(feature = "gltf-draco")]
pub(super) fn decompress(name: &str, json: &mut Value, buffers: &mut Vec<Vec<u8>>) -> Result<(), String> {
    let mut out = Decompressed {
        buffer: buffers.len(),
        first_view: json["bufferViews"].as_array().map_or(0, Vec::len),
        ..Default::default()
    };
    let mut changes = Vec::new();
    for (m, mesh) in json["meshes"].as_array().into_iter().flatten().enumerate() {
        for (p, primitive) in mesh["primitives"].as_array().into_iter().flatten().enumerate() {
            let Some(ext) = primitive["extensions"].get(EXTENSION) else {
                continue;
            };
            let change = out
                .primitive(json, buffers, primitive, ext)
                .map_err(|e| format!("{name}: mesh {m}, primitive {p}: {e}"))?;
            if let Some(change) = change {
                changes.push((m, p, change));
            }
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    for (m, p, change) in changes {
        let accessors = json["accessors"].as_array_mut().ok_or("no accessors")?;
        for (accessor, written) in change.vertices {
            written.point(&mut accessors[accessor]);
        }
        let indices = change.indices.unwrap_or_else(|| {
            accessors.push(serde_json::json!({ "type": "SCALAR" }));
            accessors.len() - 1
        });
        change.triangles.point(&mut accessors[indices]);
        let primitive = &mut json["meshes"][m]["primitives"][p];
        primitive["indices"] = Value::from(indices);
        // Strips are decompressed to separate triangles, too.
        primitive["mode"] = Value::from(4);
    }
    let mut add = |list: &str, values: Vec<Value>| {
        if !json[list].is_array() {
            json[list] = Value::Array(Vec::new());
        }
        json[list].as_array_mut().expect("made just above").extend(values);
    };
    add("bufferViews", out.views);
    add("buffers", vec![serde_json::json!({ "byteLength": out.bytes.len() })]);
    buffers.push(out.bytes);
    Ok(())
}

/// Where one accessor's values were written.
#[cfg(feature = "gltf-draco")]
#[derive(Clone, Copy)]
struct Written {
    view: usize,
    count: usize,
    /// glTF's number for the type of a component.
    component: u32,
}

#[cfg(feature = "gltf-draco")]
impl Written {
    /// Makes `accessor` read these values.
    fn point(self, accessor: &mut Value) {
        accessor["bufferView"] = Value::from(self.view);
        accessor["byteOffset"] = Value::from(0);
        accessor["count"] = Value::from(self.count);
        accessor["componentType"] = Value::from(self.component);
    }
}

/// Decompressed geometry: its triangles, and its attributes with their Draco
/// id and number of components.
#[cfg(feature = "gltf-draco")]
type Geometry = (Written, Vec<(u32, u8, Written)>);

/// What reading a primitive's compressed data changes in it.
#[cfg(feature = "gltf-draco")]
struct Change {
    /// The accessors of its attributes.
    vertices: Vec<(usize, Written)>,
    /// The accessor of its indices, if it has one.
    indices: Option<usize>,
    triangles: Written,
}

/// The buffer decompressed geometry goes to.
#[cfg(feature = "gltf-draco")]
#[derive(Default)]
struct Decompressed {
    bytes: Vec<u8>,
    /// Which of the file's buffers it becomes.
    buffer: usize,
    /// How many buffer views the file has without these.
    first_view: usize,
    views: Vec<Value>,
    /// The compressed buffer views read already (primitives can share one):
    /// each with its triangles and its attributes by their Draco id.
    read: std::collections::HashMap<usize, Geometry>,
}

#[cfg(feature = "gltf-draco")]
impl Decompressed {
    /// Decompresses what `primitive` needs; `None` if it needs nothing.
    fn primitive(
        &mut self,
        json: &Value,
        buffers: &[Vec<u8>],
        primitive: &Value,
        ext: &Value,
    ) -> Result<Option<Change>, String> {
        let accessor = |value: &Value| -> Result<usize, String> {
            let i = value.as_u64().map_or(usize::MAX, |i| i as usize);
            let is_one = json["accessors"].get(i).is_some_and(Value::is_object);
            is_one
                .then_some(i)
                .ok_or_else(|| "it names an accessor that isn't there".to_string())
        };
        let has_data = |i: usize| json["accessors"][i].get("bufferView").is_some();
        let indices = primitive.get("indices").map(accessor).transpose()?;
        let mut named = Vec::new();
        let mut complete = indices.is_none_or(has_data);
        for (attribute, id) in ext["attributes"].as_object().into_iter().flatten() {
            let i = accessor(&primitive["attributes"][attribute.as_str()])
                .map_err(|_| format!("its Draco data has a {attribute} the primitive doesn't"))?;
            let id = id.as_u64().and_then(|id| u32::try_from(id).ok());
            named.push((
                attribute.as_str(),
                i,
                id.ok_or("a Draco attribute's id isn't a number")?,
            ));
            complete &= has_data(i);
        }
        if complete {
            return Ok(None);
        }

        let view = ext["bufferView"]
            .as_u64()
            .ok_or("its Draco extension names no buffer view")? as usize;
        if !self.read.contains_key(&view) {
            let source = view_bytes(json, buffers, view).ok_or("its Draco data is past the end of its buffer")?;
            let read = self.decode(source)?;
            self.read.insert(view, read);
        }
        let (triangles, attributes) = &self.read[&view];
        let vertices = named
            .into_iter()
            .map(|(attribute, i, id)| {
                let &(_, components, written) = attributes
                    .iter()
                    .find(|a| a.0 == id)
                    .ok_or_else(|| format!("its Draco data has no {attribute} (attribute {id})"))?;
                let wanted = match json["accessors"][i]["type"].as_str() {
                    Some("SCALAR") => 1,
                    Some("VEC2") => 2,
                    Some("VEC3") => 3,
                    Some("VEC4") => 4,
                    _ => 0,
                };
                if components != wanted {
                    return Err(format!(
                        "its Draco data has {components} numbers for each {attribute}, not {wanted}"
                    ));
                }
                Ok((i, written))
            })
            .collect::<Result<_, String>>()?;
        Ok(Some(Change {
            vertices,
            indices,
            triangles: *triangles,
        }))
    }

    /// Decompresses `source` and writes its triangles and all its attributes.
    fn decode(&mut self, source: &[u8]) -> Result<Geometry, String> {
        use draco_core::{DataType, DecodeLimits, MeshDecoder};
        let left = (MAX_BYTES - self.bytes.len().min(MAX_BYTES)) as u64;
        let limits = DecodeLimits::default()
            // An index is 4 bytes, and a vertex at least that.
            .with_max_faces(left / 12)
            .with_max_points(left / 4)
            .with_max_decoded_bytes(left);
        let corrupt = |e: draco_core::DracoError| format!("its Draco data can't be read: {e}");
        let mesh = MeshDecoder::new().decode_bytes(source, limits).map_err(corrupt)?;
        let points = mesh.num_points();
        let mut indices = Vec::with_capacity(mesh.num_faces() * 12);
        for corner in mesh.faces().iter().flatten() {
            if corner.0 as usize >= points {
                return Err(format!(
                    "its Draco data has a triangle on vertex {} of {points}",
                    corner.0
                ));
            }
            indices.extend(corner.0.to_le_bytes());
        }
        let triangles = self.write(&indices, 4, mesh.num_faces() * 3, 5125);
        let mut attributes = Vec::new();
        for i in 0..mesh.num_attributes() {
            let attribute = mesh.try_attribute(i).map_err(corrupt)?;
            let component = match attribute.data_type() {
                DataType::Int8 => 5120,
                DataType::Uint8 | DataType::Bool => 5121,
                DataType::Int16 => 5122,
                DataType::Uint16 => 5123,
                DataType::Uint32 => 5125,
                DataType::Float32 => 5126,
                // Not a type glTF has: no accessor can name it.
                _ => continue,
            };
            let bytes = attribute.read_packed_bytes(points).map_err(corrupt)?;
            let size = bytes.len() / points.max(1);
            let written = self.write(&bytes, size, points, component);
            attributes.push((attribute.unique_id(), attribute.num_components(), written));
        }
        Ok((triangles, attributes))
    }

    /// Writes `count` elements of `size` bytes as a buffer view, each 4-byte
    /// aligned as glTF asks of vertices.
    fn write(&mut self, bytes: &[u8], size: usize, count: usize, component: u32) -> Written {
        let stride = size.next_multiple_of(4);
        let at = self.bytes.len();
        if stride == size {
            self.bytes.extend_from_slice(bytes);
        } else {
            for element in bytes.chunks_exact(size) {
                self.bytes.extend_from_slice(element);
                self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
            }
        }
        let mut view = serde_json::json!({
            "buffer": self.buffer,
            "byteOffset": at,
            "byteLength": self.bytes.len() - at,
        });
        // Indices are packed; a view of them has no stride.
        if stride != size {
            view["byteStride"] = Value::from(stride);
        }
        self.views.push(view);
        Written {
            view: self.first_view + self.views.len() - 1,
            count,
            component,
        }
    }
}

/// The bytes of buffer view `view`.
#[cfg(feature = "gltf-draco")]
fn view_bytes<'a>(json: &Value, buffers: &'a [Vec<u8>], view: usize) -> Option<&'a [u8]> {
    let view = json["bufferViews"].get(view)?;
    let field = |key: &str| view[key].as_u64().map(|v| v as usize);
    let at = field("byteOffset").unwrap_or(0);
    buffers
        .get(field("buffer")?)?
        .get(at..at.checked_add(field("byteLength")?)?)
}
